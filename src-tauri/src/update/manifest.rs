use crate::error::{Error, Result};
use crate::folder::RELEASE_MANIFEST;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashSet;

#[cfg(all(windows, target_arch = "x86_64"))]
pub const PLATFORM: &str = "windows-x64";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub const PLATFORM: &str = "linux-x64";
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const PLATFORM: &str = "macos-arm64";
#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
)))]
pub const PLATFORM: &str = "unsupported";

#[cfg(all(windows, target_arch = "x86_64"))]
pub const ASSET_NAME: &str = "rerevved-release-windows-x64.json";
#[cfg(all(windows, target_arch = "x86_64"))]
pub const LATEST_ASSET_URL: &str = "https://github.com/ReRevvedRecomp/rerevved/releases/latest/download/rerevved-release-windows-x64.json";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub const ASSET_NAME: &str = "rerevved-release-linux-x64.json";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub const LATEST_ASSET_URL: &str = "https://github.com/ReRevvedRecomp/rerevved/releases/latest/download/rerevved-release-linux-x64.json";
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const ASSET_NAME: &str = "rerevved-release-macos-arm64.json";
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const LATEST_ASSET_URL: &str = "https://github.com/ReRevvedRecomp/rerevved/releases/latest/download/rerevved-release-macos-arm64.json";
#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
)))]
pub const ASSET_NAME: &str = "rerevved-release-unsupported.json";
#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
)))]
pub const LATEST_ASSET_URL: &str = "https://github.com/ReRevvedRecomp/rerevved/releases/latest/download/rerevved-release-unsupported.json";
pub const RECORD_FILE: &str = "rerevved-update-record.json";
pub const NOTES_PREFIX: &str = "https://github.com/ReRevvedRecomp/rerevved/";
const DOWNLOAD_PREFIX: &str = "https://github.com/ReRevvedRecomp/rerevved/releases/download/";

const PROTECTED_ROOTS: [&str; 3] = ["userdata", "game", ".update"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveInfo {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub version: Version,
    pub files: Vec<FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub manifest: Manifest,
    pub archive: ArchiveInfo,
    pub root: String,
    pub notes_url: String,
    pub notes: Option<String>,
}

#[derive(Deserialize)]
struct Raw {
    schema: Option<u32>,
    version: Option<String>,
    platform: Option<String>,
    files: Option<Vec<FileEntry>>,
    archive: Option<ArchiveInfo>,
    root: Option<String>,
    notes_url: Option<String>,
    notes: Option<String>,
}

impl Release {
    pub fn archive_url(&self) -> String {
        format!(
            "{DOWNLOAD_PREFIX}v{}/{}",
            self.manifest.version, self.archive.name
        )
    }
}

pub fn versioned_asset_url(version: &Version) -> String {
    format!("{DOWNLOAD_PREFIX}v{version}/{ASSET_NAME}")
}

fn parse_raw(text: &str, what: &str) -> Result<Raw> {
    let raw: Raw = serde_json::from_str(text)
        .map_err(|e| Error::new(format!("{what} is not valid JSON: {e}")))?;
    match raw.schema {
        Some(1) => {}
        Some(n) => return Err(Error::new(format!("{what} uses unsupported schema {n}."))),
        None => return Err(Error::new(format!("{what} has no schema."))),
    }
    match raw.platform.as_deref() {
        Some(PLATFORM) => {}
        Some(other) => {
            return Err(Error::new(format!(
                "{what} is for platform \"{other}\", not {PLATFORM}."
            )))
        }
        None => return Err(Error::new(format!("{what} has no platform."))),
    }
    Ok(raw)
}

fn manifest_of(raw: &Raw, what: &str) -> Result<Manifest> {
    let version = raw
        .version
        .as_deref()
        .ok_or_else(|| Error::new(format!("{what} has no version.")))?;
    let version = Version::parse(version.trim())
        .map_err(|_| Error::new(format!("{what} has an invalid version \"{version}\".")))?;
    let files = raw
        .files
        .clone()
        .ok_or_else(|| Error::new(format!("{what} has no file list.")))?;
    let files = validate_files(files)?;
    Ok(Manifest { version, files })
}

pub fn parse_installed(text: &str) -> Result<Manifest> {
    let raw = parse_raw(text, RELEASE_MANIFEST)?;
    manifest_of(&raw, RELEASE_MANIFEST)
}

pub fn parse_release(text: &str) -> Result<Release> {
    let what = "The release manifest";
    let raw = parse_raw(text, what)?;
    let manifest = manifest_of(&raw, what)?;
    let mut archive = raw
        .archive
        .ok_or_else(|| Error::new(format!("{what} has no archive.")))?;
    check_segment(&archive.name, "archive name")?;
    let archive_name = archive.name.to_ascii_lowercase();
    let extension = if cfg!(windows) { ".zip" } else { ".tar.gz" };
    let valid_archive = archive_name.ends_with(&format!("-{PLATFORM}{extension}"));
    if !valid_archive {
        let format = if cfg!(windows) { "zip" } else { "tar.gz" };
        return Err(Error::new(format!(
            "The release archive is not a {format} file."
        )));
    }
    archive.sha256 = normalize_hash(&archive.sha256)?;
    let root = raw
        .root
        .ok_or_else(|| Error::new(format!("{what} has no root folder.")))?;
    check_segment(&root, "root folder")?;
    let notes_url = raw
        .notes_url
        .ok_or_else(|| Error::new(format!("{what} has no notes_url.")))?;
    check_notes_url(&notes_url)?;
    let notes = raw
        .notes
        .map(|text| text.replace("\r\n", "\n").trim().to_string())
        .filter(|text| !text.is_empty());
    Ok(Release {
        manifest,
        archive,
        root,
        notes_url,
        notes,
    })
}

/// Only an https GitHub URL under the title's repository is ever opened:
/// host exactly github.com, no userinfo, port, query, fragment, escape or
/// backslash, and no dot segments.
pub fn check_notes_url(url: &str) -> Result<()> {
    let bad = || Error::new(format!("The release notes link is not under {NOTES_PREFIX}."));
    let rest = url.strip_prefix("https://").ok_or_else(bad)?;
    let (host, path) = rest.split_once('/').ok_or_else(bad)?;
    let tail = path.strip_prefix("ReRevvedRecomp/rerevved/").ok_or_else(bad)?;
    let clean = host == "github.com"
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~/+".contains(&b))
        && tail.split('/').all(|s| !s.is_empty() && s != "." && s != "..");
    if clean {
        Ok(())
    } else {
        Err(bad())
    }
}

fn normalize_hash(hash: &str) -> Result<String> {
    if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(hash.to_ascii_lowercase())
    } else {
        Err(Error::new(format!("\"{hash}\" is not a SHA-256 value.")))
    }
}

fn check_segment(name: &str, what: &str) -> Result<()> {
    if name.contains('/') {
        return Err(Error::new(format!("The {what} \"{name}\" is not a plain name.")));
    }
    check_path(name)
}

/// A release path is relative, uses `/`, and names nothing the OS would map
/// elsewhere: no drive, no `..`, no backslash, no trailing dot or space.
pub fn check_path(path: &str) -> Result<()> {
    let bad = |why: &str| Error::new(format!("Unsafe path \"{path}\": {why}."));
    if path.is_empty() {
        return Err(bad("empty"));
    }
    if path.starts_with('/') {
        return Err(bad("absolute"));
    }
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(bad("empty or relative segment"));
        }
        if part.ends_with('.') || part.ends_with(' ') {
            return Err(bad("segment ends with a dot or space"));
        }
        if !part.is_ascii()
            || part
                .chars()
                .any(|c| c.is_control() || matches!(c, '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return Err(bad("forbidden character"));
        }
        // NTFS short names (PROGRA~1) and device names reach other files.
        if part.as_bytes().windows(2).any(|w| w[0] == b'~' && w[1].is_ascii_digit()) {
            return Err(bad("looks like a short file name"));
        }
        let stem = part.split('.').next().unwrap_or("").to_ascii_lowercase();
        let numbered = |prefix: &str| {
            stem.strip_prefix(prefix)
                .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
        };
        if matches!(stem.as_str(), "con" | "prn" | "aux" | "nul") || numbered("com") || numbered("lpt") {
            return Err(bad("reserved device name"));
        }
    }
    Ok(())
}

/// Fails for the folders the updater never writes. Unlike `validate_files`
/// it accepts the manifest and record names, which the journal moves.
pub(crate) fn check_unprotected(path: &str) -> Result<()> {
    let first = path.split('/').next().unwrap_or("");
    if PROTECTED_ROOTS.iter().any(|p| first.eq_ignore_ascii_case(p)) {
        return Err(Error::new(format!("\"{path}\" is in a protected folder.")));
    }
    Ok(())
}

pub(crate) fn validate_files(files: Vec<FileEntry>) -> Result<Vec<FileEntry>> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(files.len());
    for mut file in files {
        check_path(&file.path)?;
        let first = file.path.split('/').next().unwrap_or("");
        if PROTECTED_ROOTS
            .iter()
            .any(|p| first.eq_ignore_ascii_case(p))
            || file.path.eq_ignore_ascii_case(RELEASE_MANIFEST)
            || file.path.eq_ignore_ascii_case(RECORD_FILE)
        {
            return Err(Error::new(format!(
                "The release lists \"{}\", which the updater never writes.",
                file.path
            )));
        }
        if !seen.insert(file.path.to_lowercase()) {
            return Err(Error::new(format!(
                "The release lists \"{}\" more than once.",
                file.path
            )));
        }
        file.sha256 = normalize_hash(&file.sha256)?;
        out.push(file);
    }
    Ok(out)
}

/// Build metadata does not count.
pub fn is_newer_stable(candidate: &Version, installed: &Version) -> bool {
    candidate.pre.is_empty() && candidate.cmp_precedence(installed) == Ordering::Greater
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn root() -> String {
        format!("rerevved-v1.2.3-{PLATFORM}")
    }

    fn archive() -> String {
        if cfg!(windows) {
            format!("{}.zip", root())
        } else {
            format!("{}.tar.gz", root())
        }
    }

    fn asset(files: &str) -> String {
        let root = root();
        let archive = archive();
        format!(
            r#"{{"schema":1,"version":"1.2.3","platform":"{PLATFORM}","files":{files},
"archive":{{"name":"{archive}","size":10,"sha256":"{HASH}"}},
"root":"{root}",
"notes_url":"https://github.com/ReRevvedRecomp/rerevved/releases/tag/v1.2.3"}}"#
        )
    }

    fn files(paths: &[&str]) -> String {
        let items: Vec<String> = paths
            .iter()
            .map(|p| format!(r#"{{"path":"{p}","size":1,"sha256":"{HASH}"}}"#))
            .collect();
        format!("[{}]", items.join(","))
    }

    fn rejects(text: &str) {
        assert!(parse_release(text).is_err(), "{text}");
    }

    #[test]
    fn a_good_asset_parses() {
        let release = parse_release(&asset(&files(&["rerevved.exe", "mods/a/b.lua"]))).unwrap();
        assert_eq!(release.manifest.version, Version::new(1, 2, 3));
        assert_eq!(release.manifest.files.len(), 2);
        assert_eq!(release.notes, None);
        assert_eq!(
            release.archive_url(),
            format!(
                "https://github.com/ReRevvedRecomp/rerevved/releases/download/v1.2.3/{}",
                archive()
            )
        );
    }

    #[test]
    fn schema_and_platform_are_checked() {
        let good = asset(&files(&["a"]));
        rejects(&good.replace(r#""schema":1"#, r#""schema":2"#));
        rejects(&good.replace(r#""schema":1,"#, ""));
        let wrong = if PLATFORM == "windows-x64" {
            "linux-x64"
        } else {
            "windows-x64"
        };
        rejects(&good.replace(
            &format!(r#""platform":"{PLATFORM}""#),
            &format!(r#""platform":"{wrong}""#),
        ));
        rejects(&good.replace(&format!(r#""platform":"{PLATFORM}","#), ""));
        rejects("not json");
    }

    #[test]
    fn unsafe_and_duplicate_paths_are_rejected() {
        for path in [
            "/abs",
            "C:/x",
            "c:x",
            "a/../b",
            "../b",
            "a\\\\b",
            "a//b",
            "a/./b",
            "",
            "trail.",
            "a/b ",
            "a/b:stream",
            "caf\\u00e9/x",
            "userdata/x",
            "UserData/x",
            "USERDA~1/x",
            "mods/PROGRA~1.lua",
            "mods/con.txt",
            "mods/NUL",
            "AUX",
            "mods/com1.lua",
            "mods/LPT9.txt",
            "a/b.",
            "Game/x",
            ".UPDATE/x",
            "rerevved-update-record.json",
            "GAME/x.bin",
            ".update/x",
            "rerevved-release.json",
        ] {
            rejects(&asset(&files(&[path])));
        }
        rejects(&asset(&files(&["Mods/a.lua", "mods/A.lua"])));
        rejects(&asset(&files(&["a", "a"])));
    }

    #[test]
    fn archive_and_root_names_must_be_plain() {
        let good = asset(&files(&["a"]));
        rejects(&good.replace(&archive(), "../x.zip"));
        let wrong_extension = if cfg!(windows) { "x.tar.gz" } else { "x.zip" };
        rejects(&good.replace(&archive(), wrong_extension));
        rejects(&good.replace(
            &format!(r#""root":"{}""#, root()),
            r#""root":"a/b""#,
        ));
        rejects(&good.replace(&format!(r#""root":"{}","#, root()), ""));
        rejects(&good.replace(&format!(r#""size":10,"sha256":"{HASH}""#), r#""size":10,"sha256":"zz""#));
    }

    #[test]
    fn notes_url_must_stay_under_the_title_repository() {
        let good = asset(&files(&["a"]));
        let url = "https://github.com/ReRevvedRecomp/rerevved/releases/tag/v1.2.3";
        for bad in [
            "http://github.com/ReRevvedRecomp/rerevved/releases/tag/v1.2.3",
            "https://github.com/ReRevvedRecomp/rerevved-evil/x",
            "https://github.com/ReRevvedRecomp/rerevved/",
            "https://github.com.evil.example/ReRevvedRecomp/rerevved/x",
            "https://example.com/",
            "https://github.com/ReRevvedRecomp/rerevved/../other",
            "https://github.com/ReRevvedRecomp/rerevved/x y",
            "file:///c:/windows/system32/calc.exe",
            "https://github.com/ReRevvedRecomp/rerevved/releases/%2e%2e/%2e%2e/x",
            "https://github.com/ReRevvedRecomp/rerevved/releases\\x",
            "https://user@github.com/ReRevvedRecomp/rerevved/x",
            "https://github.com:443/ReRevvedRecomp/rerevved/x",
            "https://github.com/ReRevvedRecomp/rerevved/x?y=1",
            "https://github.com/ReRevvedRecomp/rerevved/x#top",
            "https://github.com/ReRevvedRecomp/rerevved/./x",
            "https://github.com/rerevvedrecomp/rerevved/x",
            "https://github.com//ReRevvedRecomp/rerevved/x",
        ] {
            rejects(&good.replace(url, bad));
        }
        rejects(&good.replace(&format!(r#""notes_url":"{url}""#), r#""x":0"#));
    }

    #[test]
    fn notes_are_optional_text() {
        let good = asset(&files(&["a"]));
        let with = |notes: &str| {
            let text = good.replacen('{', &format!(r#"{{"notes":{notes},"#), 1);
            parse_release(&text).unwrap().notes
        };
        assert_eq!(with(r#""- One\r\n- Two\n""#).as_deref(), Some("- One\n- Two"));
        assert_eq!(with(r#"" \n ""#), None);
        assert_eq!(with("null"), None);
        rejects(&good.replacen('{', r#"{"notes":["x"],"#, 1));
    }

    #[test]
    fn installed_manifest_needs_no_archive() {
        let text = format!(
            r#"{{"schema":1,"version":"0.5.2","platform":"{PLATFORM}","files":{}}}"#,
            files(&["a"])
        );
        assert_eq!(parse_installed(&text).unwrap().version, Version::new(0, 5, 2));
        assert!(parse_installed(&text.replace("0.5.2", "latest")).is_err());
    }

    #[test]
    fn versions_compare_by_semver_not_text_or_order() {
        let v = |s: &str| Version::parse(s).unwrap();
        assert!(is_newer_stable(&v("0.10.0"), &v("0.9.0")));
        assert!(is_newer_stable(&v("1.0.0"), &v("0.99.99")));
        assert!(!is_newer_stable(&v("1.0.0"), &v("1.0.0")));
        assert!(!is_newer_stable(&v("1.0.0"), &v("1.0.1")));
        assert!(!is_newer_stable(&v("1.0.0+b2"), &v("1.0.0+b1")));
        assert!(!is_newer_stable(&v("2.0.0-rc.1"), &v("1.0.0")));
        assert!(is_newer_stable(&v("1.0.0"), &v("1.0.0-rc.1")));
    }
}
