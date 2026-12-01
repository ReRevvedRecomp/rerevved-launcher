//! A fake release server and game folder for the updater tests.

use super::http::{Http, Reply};
use super::manifest;
use super::stage::sha256_bytes;
use crate::error::{Error, Result};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

pub type Files = Vec<(String, Vec<u8>)>;

pub struct Fake {
    pub version: String,
    pub files: Files,
    pub inner: Vec<u8>,
    pub asset: String,
    pub zip: Vec<u8>,
}

fn list(files: &Files) -> Vec<serde_json::Value> {
    let mut sorted: Vec<_> = files.iter().collect();
    sorted.sort();
    sorted
        .iter()
        .map(|(p, b)| json!({"path": p, "size": b.len(), "sha256": sha256_bytes(b)}))
        .collect()
}

pub fn zip_of(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored);
    for (name, data) in entries {
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

pub fn release(version: &str, files: &[(&str, &str)]) -> Fake {
    build(version, files, |_, _| {})
}

/// Like `release`, but `tweak` may change the archive entries (name, bytes
/// under the root folder) and the root name before the zip is written.
pub fn build(
    version: &str,
    files: &[(&str, &str)],
    tweak: impl FnOnce(&str, &mut Vec<(String, Vec<u8>)>),
) -> Fake {
    let root = format!("rerevved-v{version}-windows-x64");
    let files: Files = files
        .iter()
        .map(|(p, c)| (p.to_string(), c.as_bytes().to_vec()))
        .collect();
    let inner = serde_json::to_vec_pretty(&json!({
        "schema": 1, "version": version, "platform": "windows-x64", "files": list(&files)
    }))
    .unwrap();
    let mut entries: Vec<(String, Vec<u8>)> = files
        .iter()
        .map(|(p, b)| (format!("{root}/{p}"), b.clone()))
        .collect();
    entries.push((format!("{root}/rerevved-release.json"), inner.clone()));
    tweak(&root, &mut entries);
    let zip = zip_of(&entries);
    let asset = serde_json::to_string(&json!({
        "schema": 1, "version": version, "platform": "windows-x64",
        "files": list(&files),
        "archive": {"name": format!("{root}.zip"), "size": zip.len(), "sha256": sha256_bytes(&zip)},
        "root": root,
        "notes_url": format!("https://github.com/ReRevvedRecomp/rerevved/releases/tag/v{version}"),
        "notes": format!("- Changes in {version}"),
    }))
    .unwrap();
    Fake {
        version: version.to_string(),
        files,
        inner,
        asset,
        zip,
    }
}

pub fn archive_url(version: &str) -> String {
    format!(
        "https://github.com/ReRevvedRecomp/rerevved/releases/download/v{version}/rerevved-v{version}-windows-x64.zip"
    )
}

#[derive(Default)]
pub struct FakeHttp {
    routes: Mutex<HashMap<String, (Vec<u8>, String)>>,
    pub offline: AtomicBool,
    pub gets: AtomicUsize,
}

impl FakeHttp {
    fn put(&self, url: String, bytes: &[u8]) {
        let etag = format!("\"{}\"", &sha256_bytes(bytes)[..12]);
        self.routes.lock().unwrap().insert(url, (bytes.to_vec(), etag));
    }

    pub fn serve(&self, fake: &Fake) {
        self.serve_as_latest(fake);
        self.put(manifest::versioned_asset_url(&fake.version.parse().unwrap()), fake.asset.as_bytes());
        self.put(archive_url(&fake.version), &fake.zip);
    }

    pub fn serve_as_latest(&self, fake: &Fake) {
        self.put(manifest::LATEST_ASSET_URL.to_string(), fake.asset.as_bytes());
    }

    pub fn serve_latest_text(&self, text: &str) {
        self.put(manifest::LATEST_ASSET_URL.to_string(), text.as_bytes());
    }

    pub fn replace_archive(&self, version: &str, bytes: &[u8]) {
        self.put(archive_url(version), bytes);
    }

    pub fn go_offline(&self) {
        self.offline.store(true, Ordering::SeqCst);
    }

    pub fn get_count(&self) -> usize {
        self.gets.load(Ordering::SeqCst)
    }

    fn route(&self, url: &str) -> Result<(Vec<u8>, String)> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(Error::new("Cannot reach GitHub: offline"));
        }
        self.routes
            .lock()
            .unwrap()
            .get(url)
            .cloned()
            .ok_or_else(|| Error::new("GitHub has no such release file."))
    }
}

impl Http for FakeHttp {
    fn get(&self, url: &str, etag: Option<&str>) -> Result<Reply> {
        self.gets.fetch_add(1, Ordering::SeqCst);
        let (bytes, current) = self.route(url)?;
        if etag == Some(current.as_str()) {
            return Ok(Reply::NotModified);
        }
        Ok(Reply::Body {
            bytes,
            etag: Some(current),
        })
    }

    fn download(
        &self,
        url: &str,
        dest: &Path,
        max_bytes: u64,
        progress: &mut dyn FnMut(u64),
    ) -> Result<()> {
        let (bytes, _) = self.route(url)?;
        if bytes.len() as u64 > max_bytes {
            return Err(Error::new("The download is larger than announced."));
        }
        std::fs::write(dest, &bytes).map_err(|e| Error::io("write", e))?;
        progress(bytes.len() as u64);
        Ok(())
    }
}

pub fn install(dir: &Path, fake: &Fake) {
    for (path, bytes) in &fake.files {
        let target = dir.join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, bytes).unwrap();
    }
    std::fs::write(dir.join("rerevved-release.json"), &fake.inner).unwrap();
}

pub fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current).unwrap().flatten() {
            let path = entry.path();
            let rel = path.strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/");
            if rel == ".update" {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else {
                out.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    out
}
