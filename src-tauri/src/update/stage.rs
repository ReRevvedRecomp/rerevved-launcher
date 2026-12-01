use super::http::Http;
use super::manifest::{self, FileEntry, Release};
use super::swap;
use crate::error::{Error, Result};
use crate::folder::RELEASE_MANIFEST;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

const MAX_MANIFEST_BYTES: u64 = 8 * 1024 * 1024;

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
pub fn sha256_bytes(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn sha256_file(path: &Path) -> Result<(u64, String)> {
    let mut file =
        File::open(path).map_err(|e| Error::io(format!("Cannot read {}", path.display()), e))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        let n = file
            .read(&mut buffer)
            .map_err(|e| Error::io(format!("Cannot read {}", path.display()), e))?;
        if n == 0 {
            return Ok((total, hex(&hasher.finalize())));
        }
        hasher.update(&buffer[..n]);
        total += n as u64;
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1024.0 * 1024.0))
}

pub fn download_archive(
    http: &dyn Http,
    release: &Release,
    dest: &Path,
    progress: &dyn Fn(&str),
) -> Result<()> {
    let expected = &release.archive;
    let total = megabytes(expected.size);
    // Whatever sits at the .part path, a link included, is removed itself.
    let result = swap::remove_leaf(dest)
        .and_then(|_| {
            http.download(&release.archive_url(), dest, expected.size, &mut |done| {
                progress(&format!("Downloading {} of {total} MB", megabytes(done)));
            })
        })
        .and_then(|_| {
            progress("Checking the download");
            let (size, sha) = sha256_file(dest)?;
            if size != expected.size || sha != expected.sha256 {
                return Err(Error::new(
                    "The downloaded file does not match the release manifest, so it was discarded. Try again later.",
                ));
            }
            Ok(())
        });
    if result.is_err() {
        let _ = fs::remove_file(dest);
    }
    result
}

fn file_map(files: &[FileEntry]) -> BTreeMap<&str, (u64, &str)> {
    files
        .iter()
        .map(|f| (f.path.as_str(), (f.size, f.sha256.as_str())))
        .collect()
}

/// `staged` must be absent or empty.
pub fn extract(archive: &Path, release: &Release, staged: &Path, progress: &dyn Fn(&str)) -> Result<()> {
    let file = File::open(archive)
        .map_err(|e| Error::io(format!("Cannot read {}", archive.display()), e))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| Error::new(format!("The downloaded archive is not a valid zip file: {e}")))?;
    let prefix = format!("{}/", release.root);
    let expected = file_map(&release.manifest.files);
    let mut seen: HashSet<String> = HashSet::new();
    let mut manifest_bytes: Option<Vec<u8>> = None;
    let count = zip.len();

    for index in 0..count {
        if index % 50 == 0 {
            progress(&format!("Unpacking file {} of {count}", index + 1));
        }
        let mut entry = zip
            .by_index(index)
            .map_err(|e| Error::new(format!("The downloaded archive is damaged: {e}")))?;
        let name = entry
            .name()
            .map_err(|e| Error::new(format!("The downloaded archive has a bad file name: {e}")))?
            .into_owned();
        let rel = name.strip_prefix(&prefix).ok_or_else(|| {
            Error::new(format!("The archive holds \"{name}\" outside its release folder."))
        })?;
        if entry.is_dir() {
            if !rel.is_empty() {
                manifest::check_path(rel.trim_end_matches('/'))?;
            }
            continue;
        }
        if !entry.is_file() {
            return Err(Error::new(format!("The archive holds \"{name}\", which is not a regular file.")));
        }
        manifest::check_path(rel)?;
        if !seen.insert(rel.to_string()) {
            return Err(Error::new(format!("The archive holds \"{rel}\" twice.")));
        }
        if rel == RELEASE_MANIFEST {
            let mut bytes = Vec::new();
            (&mut entry)
                .take(MAX_MANIFEST_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| Error::new(format!("The downloaded archive is damaged: {e}")))?;
            if bytes.len() as u64 > MAX_MANIFEST_BYTES {
                return Err(Error::new("The archive's own manifest is too large."));
            }
            manifest_bytes = Some(bytes);
            continue;
        }
        let &(size, sha) = expected.get(rel).ok_or_else(|| {
            Error::new(format!("The archive holds \"{rel}\", which the release does not list."))
        })?;
        let dest = staged.join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| Error::io(format!("Cannot create {}", parent.display()), e))?;
        }
        let mut out = File::create_new(&dest)
            .map_err(|e| Error::io(format!("Cannot create {}", dest.display()), e))?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 256 * 1024];
        let mut limited = (&mut entry).take(size + 1);
        let mut written = 0u64;
        loop {
            let n = limited
                .read(&mut buffer)
                .map_err(|e| Error::new(format!("The downloaded archive is damaged: {e}")))?;
            if n == 0 {
                break;
            }
            hasher.update(&buffer[..n]);
            out.write_all(&buffer[..n])
                .map_err(|e| Error::io(format!("Cannot write {}", dest.display()), e))?;
            written += n as u64;
        }
        out.sync_all()
            .map_err(|e| Error::io(format!("Cannot write {}", dest.display()), e))?;
        if written != size || hex(&hasher.finalize()) != sha {
            return Err(Error::new(format!(
                "\"{rel}\" in the archive does not match the release manifest."
            )));
        }
    }

    let manifest_bytes = manifest_bytes
        .ok_or_else(|| Error::new(format!("The archive has no {RELEASE_MANIFEST}.")))?;
    let text = std::str::from_utf8(&manifest_bytes)
        .map_err(|_| Error::new(format!("The archive's {RELEASE_MANIFEST} is not text.")))?;
    let inner = manifest::parse_installed(text)?;
    if inner.version != release.manifest.version || file_map(&inner.files) != expected {
        return Err(Error::new(format!(
            "The archive's {RELEASE_MANIFEST} does not match the release manifest."
        )));
    }
    for path in expected.keys() {
        if !seen.contains(*path) {
            return Err(Error::new(format!("The archive is missing \"{path}\".")));
        }
    }
    let staged_manifest = staged.join(RELEASE_MANIFEST);
    let io = |e| Error::io("Cannot stage the release manifest", e);
    let mut out = File::create_new(&staged_manifest).map_err(io)?;
    out.write_all(&manifest_bytes).map_err(io)?;
    out.sync_all().map_err(io)?;
    check_staged(staged, &expected)
}

fn check_staged(staged: &Path, expected: &BTreeMap<&str, (u64, &str)>) -> Result<()> {
    let mut found: HashMap<String, u64> = HashMap::new();
    let mut stack = vec![staged.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir)
            .map_err(|e| Error::io(format!("Cannot read {}", dir.display()), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| Error::io("Cannot read the staged files", e))?;
            let meta = entry
                .metadata()
                .map_err(|e| Error::io("Cannot read the staged files", e))?;
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                let rel = entry
                    .path()
                    .strip_prefix(staged)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .map_err(|_| Error::new("A staged file is outside the staging folder."))?;
                found.insert(rel, meta.len());
            }
        }
    }
    if found.remove(RELEASE_MANIFEST).is_none() {
        return Err(Error::new("The staged release has no manifest."));
    }
    let same = found.len() == expected.len()
        && expected
            .iter()
            .all(|(path, (size, _))| found.get(*path) == Some(size));
    if same {
        Ok(())
    } else {
        Err(Error::new("The staged files do not match the release manifest."))
    }
}
