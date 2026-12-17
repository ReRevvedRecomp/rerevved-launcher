//! The updater never touches `userdata/`, `game/` or files named in neither
//! the old nor the new manifest.

pub mod http;
pub mod manifest;
mod stage;
pub mod swap;

#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tests;

use crate::error::{Error, Result};
use crate::folder::{GameFolder, RELEASE_MANIFEST};
use crate::fsguard;
use crate::process::GameState;
use http::{Http, Reply};
use manifest::{FileEntry, Manifest, Release, RECORD_FILE};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use swap::{Entry, Fuse, Layout, Plan};

#[cfg(windows)]
pub const LAUNCHER_EXE: &str = "rerevved-launcher.exe";
#[cfg(unix)]
pub const LAUNCHER_EXE: &str = "rerevved-launcher";
#[cfg(not(any(windows, unix)))]
pub const LAUNCHER_EXE: &str = "rerevved-launcher";

static RECOVERY_FAILED: Mutex<Option<String>> = Mutex::new(None);

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub installed: Option<String>,
    pub cannot_update: Option<String>,
    pub latest: Option<String>,
    /// Set only when `latest` is a newer stable release.
    pub available: Option<String>,
    pub notes_url: Option<String>,
    pub notes: Option<String>,
    pub note: Option<String>,
    pub previous: Option<String>,
    pub busy: bool,
    pub restart_needed: bool,
    pub pending: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub version: String,
    pub message: String,
    pub restart: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub checked: usize,
    pub missing: Vec<String>,
    pub changed: Vec<String>,
}

impl Report {
    fn bad(&self) -> Vec<String> {
        self.missing.iter().chain(&self.changed).cloned().collect()
    }
}

/// Keeps the hash each saved file really had, so a revert can check its backups
/// before it moves anything.
#[derive(Serialize, Deserialize, Default)]
struct Record {
    saved: Vec<FileEntry>,
    absent: Vec<String>,
    manifest: Option<FileEntry>,
}

struct Previous {
    version: Version,
    manifest: Manifest,
    record: Record,
}

#[derive(Serialize, Deserialize)]
struct Cache {
    etag: Option<String>,
    manifest: String,
}

pub struct Updater<'a> {
    pub folder: &'a GameFolder,
    pub http: &'a dyn Http,
    pub progress: &'a dyn Fn(&str),
    /// Asked again right before the first move of a swap.
    pub game: &'a dyn Fn() -> GameState,
}

/// Runs before anything else touches the game folder, and only while the game
/// is closed.
pub fn startup(folder: &GameFolder, game: GameState) -> Option<String> {
    let layout = Layout::new(folder.root());
    let note = match swap::check_dirs(&layout) {
        Err(e) => Err(e),
        Ok(()) if game != GameState::Stopped && swap::unfinished(&layout) => {
            return Some(
                "An unfinished update will be settled when ReRevved is closed. Close it and reopen the launcher."
                    .to_string(),
            )
        }
        Ok(()) => swap::recover(&layout).map(|outcome| match outcome {
            swap::Recovery::Nothing => None,
            swap::Recovery::RolledBack => Some(
                "An update that did not finish was undone. The previous version is in place."
                    .to_string(),
            ),
            swap::Recovery::Finished => Some("An interrupted update was completed.".to_string()),
        }),
    };
    let mut failed = RECOVERY_FAILED.lock().unwrap_or_else(|e| e.into_inner());
    match note {
        Ok(note) => {
            *failed = None;
            note
        }
        Err(e) => {
            let text = format!("An earlier update could not be finished: {e}");
            *failed = Some(text.clone());
            Some(text)
        }
    }
}

pub fn needs_settling(folder: &GameFolder) -> bool {
    swap::unfinished(&Layout::new(folder.root()))
}

/// Anything that cannot be checked blocks the launch too.
pub fn launch_blocked() -> Option<String> {
    let failed = RECOVERY_FAILED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if failed.is_some() {
        return failed;
    }
    match GameFolder::from_current_exe() {
        Ok(folder) => launch_blocked_in(&folder),
        Err(e) => Some(e.to_string()),
    }
}

fn launch_blocked_in(folder: &GameFolder) -> Option<String> {
    swap::blocking_reason(&Layout::new(folder.root()))
}

fn idle(game: GameState) -> Result<()> {
    match game {
        GameState::Stopped => Ok(()),
        GameState::Running => Err(Error::new("Close ReRevved before changing its files.")),
        GameState::Unknown => Err(Error::new(
            "The launcher cannot tell whether ReRevved is running. Close other copies of ReRevved and try again.",
        )),
    }
}

fn is_file(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(Error::new(format!("{} is not a plain file.", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(Error::io(format!("Cannot inspect {}", path.display()), e)),
    }
}

fn same(entry: &FileEntry, other: &FileEntry) -> bool {
    entry.size == other.size && entry.sha256 == other.sha256
}

fn matches_hash(path: &Path, file: &FileEntry) -> Result<bool> {
    Ok(stage::sha256_file(path)? == (file.size, file.sha256.clone()))
}

fn by_lowercase(files: &[FileEntry]) -> HashMap<String, &FileEntry> {
    files.iter().map(|f| (f.path.to_lowercase(), f)).collect()
}

fn is_self(path: &str) -> bool {
    path == LAUNCHER_EXE
}

#[cfg(unix)]
fn needs_execute_bit(path: &str) -> bool {
    matches!(path, "rerevved" | LAUNCHER_EXE)
}

#[cfg(not(unix))]
fn needs_execute_bit(_path: &str) -> bool {
    false
}

fn has_execute_bit(path: &Path) -> Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        return fs::symlink_metadata(path)
            .map(|meta| meta.permissions().mode() & 0o100 != 0)
            .map_err(|e| Error::io(format!("Cannot inspect {}", path.display()), e));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(true)
    }
}

fn restore_owner_execute(path: &Path, rel: &str) -> Result<()> {
    #[cfg(unix)]
    {
        if needs_execute_bit(rel) {
            use std::os::unix::fs::PermissionsExt;
            let meta = fs::symlink_metadata(path)
                .map_err(|e| Error::io(format!("Cannot inspect {}", path.display()), e))?;
            if !meta.is_file() {
                return Err(Error::new(format!("{} is not a plain file.", path.display())));
            }
            let mode = meta.permissions().mode();
            if mode & 0o100 == 0 {
                fs::set_permissions(path, fs::Permissions::from_mode(mode | 0o100)).map_err(|e| {
                    Error::io(format!("Cannot make {} executable", path.display()), e)
                })?;
            }
        }
    }
    let _ = (path, rel);
    Ok(())
}

fn reject_case_only_transition(old: &Manifest, new: &Manifest, operation: &str) -> Result<()> {
    let old_files = by_lowercase(&old.files);
    for file in &new.files {
        if let Some(previous) = old_files.get(&file.path.to_lowercase()) {
            if previous.path != file.path {
                return Err(Error::new(format!(
                    "Cannot {operation} files \"{}\" and \"{}\" that differ only by case.",
                    previous.path, file.path
                )));
            }
        }
    }
    Ok(())
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let io = |e| Error::io(format!("Cannot write {}", path.display()), e);
    let mut file = fs::File::create_new(path).map_err(io)?;
    file.write_all(bytes).map_err(io)?;
    file.sync_all().map_err(io)
}

fn disk_entry(path: &str, target: &Path) -> Result<FileEntry> {
    let (size, sha256) = stage::sha256_file(target)?;
    Ok(FileEntry {
        path: path.to_string(),
        size,
        sha256,
    })
}

fn backed_up(path: &str, target: &Path, install: bool) -> Result<Entry> {
    let present = is_file(target)?;
    let mut entry = Entry::new(path, present, install);
    if present {
        entry.saved_sha256 = Some(stage::sha256_file(target)?.1);
    }
    Ok(entry)
}

impl Updater<'_> {
    fn say(&self, text: &str) {
        (self.progress)(text);
    }

    fn layout(&self) -> Layout {
        Layout::new(self.folder.root())
    }

    fn dirs_ok(&self) -> Result<Layout> {
        let layout = self.layout();
        swap::check_dirs(&layout)?;
        Ok(layout)
    }

    /// The error text is shown to the player as the reason the folder cannot be
    /// updated.
    fn installed(&self) -> Result<Manifest> {
        let path = self.folder.root().join(RELEASE_MANIFEST);
        fsguard::ensure_plain(self.folder.root(), &path)?;
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::new(format!(
                    "This folder has no {RELEASE_MANIFEST}, so the launcher cannot update it. Download the latest ReRevved zip from GitHub once and replace this folder with it by hand. Updates work from there."
                )))
            }
            Err(e) => return Err(Error::io(format!("Cannot read {RELEASE_MANIFEST}"), e)),
        };
        manifest::parse_installed(&text).map_err(|e| {
            Error::new(format!(
                "{e} The launcher cannot update this folder. Replace it with a fresh ReRevved zip by hand."
            ))
        })
    }

    fn read_cache(&self) -> Option<(Release, Cache)> {
        let layout = self.dirs_ok().ok()?;
        let text = fs::read_to_string(layout.update().join("latest.json")).ok()?;
        let cache: Cache = serde_json::from_str(&text).ok()?;
        let release = manifest::parse_release(&cache.manifest).ok()?;
        Some((release, cache))
    }

    /// Losing this write only costs a refetch.
    fn write_cache(&self, manifest: &str, etag: Option<&str>) {
        let Ok(layout) = self.dirs_ok() else {
            return;
        };
        let cache = Cache {
            etag: etag.map(str::to_string),
            manifest: manifest.to_string(),
        };
        let Ok(bytes) = serde_json::to_vec(&cache) else {
            return;
        };
        let tmp = layout.update().join("latest.json.tmp");
        if fs::create_dir_all(layout.update()).is_ok()
            && swap::remove_leaf(&tmp).is_ok()
            && write_synced(&tmp, &bytes).is_ok()
        {
            let _ = fs::rename(&tmp, layout.update().join("latest.json"));
        }
    }

    fn fetch_latest(&self) -> (Option<Release>, Option<String>) {
        let cached = self.read_cache();
        let etag = cached.as_ref().and_then(|(_, c)| c.etag.as_deref());
        let fetched = self
            .http
            .get(manifest::LATEST_ASSET_URL, etag)
            .and_then(|reply| match reply {
                Reply::NotModified => cached
                    .as_ref()
                    .map(|(release, _)| release.clone())
                    .ok_or_else(|| Error::new("GitHub reported no change but nothing is cached")),
                Reply::Body { bytes, etag } => {
                    let text = String::from_utf8(bytes)
                        .map_err(|_| Error::new("The release manifest is not text"))?;
                    let release = manifest::parse_release(&text)?;
                    self.write_cache(&text, etag.as_deref());
                    Ok(release)
                }
            });
        match (fetched, cached) {
            (Ok(release), _) => (Some(release), None),
            (Err(e), Some((release, _))) => (
                Some(release),
                Some(format!(
                    "Could not check for updates ({}). Showing the last result.",
                    e.to_string().trim_end_matches('.')
                )),
            ),
            (Err(e), None) => (None, Some(format!("Could not check for updates: {e}"))),
        }
    }

    fn read_record(dir: &Path) -> Option<Record> {
        let text = fs::read_to_string(dir.join(RECORD_FILE)).ok()?;
        let mut record: Record = serde_json::from_str(&text).ok()?;
        record.saved = manifest::validate_files(record.saved).ok()?;
        record.absent.iter().all(|p| manifest::check_path(p).is_ok()).then_some(record)
    }

    /// A stale older folder never beats a newer one.
    fn previous(&self, installed: &Version) -> Option<Previous> {
        let layout = self.dirs_ok().ok()?;
        let entries = fs::read_dir(layout.previous()).ok()?;
        entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let version = Version::parse(&name).ok()?;
                for path in [
                    entry.path(),
                    entry.path().join(RELEASE_MANIFEST),
                    entry.path().join(RECORD_FILE),
                ] {
                    layout.plain(&path).ok()?;
                }
                let text = fs::read_to_string(entry.path().join(RELEASE_MANIFEST)).ok()?;
                let manifest = manifest::parse_installed(&text).ok()?;
                let record = Self::read_record(&entry.path())?;
                (manifest.version == version && version.cmp_precedence(installed).is_lt())
                    .then_some(Previous { version, manifest, record })
            })
            .max_by(|a, b| a.version.cmp_precedence(&b.version))
    }

    pub fn cached_notes_url(&self) -> Option<String> {
        self.read_cache().map(|(release, _)| release.notes_url)
    }

    pub fn status(&self) -> Info {
        if swap::journal_pending(&self.layout()) {
            return Info {
                pending: true,
                ..Info::default()
            };
        }
        let note = self.dirs_ok().err().map(|e| e.to_string());
        match self.installed() {
            Ok(installed) => Info {
                installed: Some(installed.version.to_string()),
                previous: self.previous(&installed.version).map(|p| p.version.to_string()),
                note,
                ..Info::default()
            },
            Err(e) => Info {
                cannot_update: Some(e.to_string()),
                note,
                ..Info::default()
            },
        }
    }

    pub fn check(&self) -> Info {
        let mut info = self.status();
        let Some(installed) = info.installed.as_deref().and_then(|v| Version::parse(v).ok()) else {
            return info;
        };
        let (release, note) = self.fetch_latest();
        info.note = note.or(info.note);
        if let Some(release) = release {
            let version = &release.manifest.version;
            info.latest = Some(version.to_string());
            info.notes_url = Some(release.notes_url.clone());
            info.notes = release.notes.clone();
            if manifest::is_newer_stable(version, &installed) {
                info.available = Some(version.to_string());
            }
        }
        info
    }

    fn prepare(&self) -> Result<Layout> {
        idle((self.game)())?;
        let layout = self.dirs_ok()?;
        if swap::unfinished(&layout) {
            return Err(Error::new(
                "An earlier update did not finish. Restart the launcher so it can finish or undo it.",
            ));
        }
        fs::create_dir_all(layout.update())
            .map_err(|e| Error::io("Cannot create the update folder", e))?;
        swap::clear(&layout, ".update/discard")?;
        Ok(layout)
    }

    fn stage(&self, layout: &Layout, release: &Release) -> Result<()> {
        swap::clear(layout, ".update/staged")?;
        let part = layout.update().join(format!("{}.part", release.archive.name));
        let result = stage::download_archive(self.http, release, &part, self.progress).and_then(|_| {
            fs::create_dir_all(layout.staged())
                .map_err(|e| Error::io("Cannot create the staging folder", e))?;
            stage::extract(&part, release, &layout.staged(), self.progress)
        });
        let _ = swap::remove_leaf(&part);
        if result.is_err() {
            let _ = swap::clear(layout, ".update/staged");
        }
        result
    }

    fn run_swap(&self, layout: &Layout, plan: Plan, fuse: &mut Fuse) -> Result<()> {
        swap::run(layout, plan, fuse, &|| idle((self.game)()))
    }

    pub fn apply(&self) -> Result<Outcome> {
        self.apply_with(&mut Fuse::default())
    }

    fn apply_with(&self, fuse: &mut Fuse) -> Result<Outcome> {
        let installed = self.installed()?;
        let layout = self.prepare()?;
        let (release, note) = self.fetch_latest();
        let release = release.ok_or_else(|| Error::new(note.unwrap_or_default()))?;
        if !manifest::is_newer_stable(&release.manifest.version, &installed.version) {
            return Err(Error::new("ReRevved is already up to date."));
        }
        reject_case_only_transition(&installed, &release.manifest, "update")?;
        let old_name = installed.version.to_string();
        let backup_rel = format!(".update/previous/{old_name}");
        // The revert point is a new folder. A leftover of the same name cannot
        // be a valid one, because it would be this very version.
        swap::clear(&layout, &backup_rel)?;
        if layout.abs(&backup_rel).exists() {
            return Err(Error::new(
                "An old revert folder could not be cleared. Close programs that use files in the .update folder and try again.",
            ));
        }
        self.stage(&layout, &release)?;
        self.say("Installing");
        // Until the swap starts, a failure only has staged files to clean up.
        let ready = self
            .update_entries(&layout, &installed, &release.manifest)
            .and_then(|(entries, record)| {
                let backup_dir = layout.abs(&backup_rel);
                fs::create_dir_all(layout.previous())
                    .and_then(|_| fs::create_dir(&backup_dir))
                    .map_err(|e| Error::io("Cannot create the revert folder", e))?;
                let bytes = serde_json::to_vec_pretty(&record)
                    .map_err(|e| Error::new(format!("Cannot write the revert record: {e}")))?;
                write_synced(&backup_dir.join(RECORD_FILE), &bytes)?;
                Ok(entries)
            });
        let entries = match ready {
            Ok(entries) => entries,
            Err(e) => {
                let _ = swap::clear(&layout, ".update/staged");
                let _ = swap::clear(&layout, &backup_rel);
                return Err(e);
            }
        };
        let restart = entries.iter().any(|e| e.install && is_self(&e.path));

        let older: Vec<String> = fs::read_dir(layout.previous())
            .map(|dir| {
                dir.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|name| !name.eq_ignore_ascii_case(&old_name))
                    .map(|name| format!(".update/previous/{name}"))
                    .collect()
            })
            .unwrap_or_default();
        let plan = Plan {
            operation: "update".into(),
            source_dir: ".update/staged".into(),
            backup_dir: backup_rel.clone(),
            entries,
            commit_trash: [vec![".update/staged".to_string()], older].concat(),
            rollback_trash: vec![".update/staged".into(), backup_rel],
        };
        self.run_swap(&layout, plan, fuse)?;
        let version = release.manifest.version.to_string();
        Ok(Outcome {
            message: format!("Updated to {version}. Restart the launcher to use the new version."),
            version,
            restart,
        })
    }

    /// Refuses before any move when the release would overwrite a file the
    /// player put there.
    fn update_entries(
        &self,
        layout: &Layout,
        old: &Manifest,
        new: &Manifest,
    ) -> Result<(Vec<Entry>, Record)> {
        let old_files = by_lowercase(&old.files);
        let new_names: HashSet<String> = new.files.iter().map(|f| f.path.to_lowercase()).collect();
        let mut entries = Vec::new();
        let mut self_entries = Vec::new();
        let mut record = Record::default();
        let total = new.files.len();

        for (n, file) in new.files.iter().enumerate() {
            if n % 20 == 0 {
                self.say(&format!("Checking file {} of {total}", n + 1));
            }
            let target = layout.abs(&file.path);
            fsguard::ensure_plain(layout.root(), &target)?;
            let present = is_file(&target)?;
            let known = old_files.get(&file.path.to_lowercase());
            if present && known.is_none() && !is_self(&file.path) {
                return Err(Error::new(format!(
                    "\"{}\" already exists in the game folder and is not part of this release. Move it out of the game folder, then update.",
                    file.path
                )));
            }
            let unchanged = known.is_some_and(|o| same(o, file));
            let mut backup = false;
            if present {
                let disk = disk_entry(&file.path, &target)?;
                if unchanged
                    && same(&disk, file)
                    && (!needs_execute_bit(&file.path) || has_execute_bit(&target)?)
                {
                    continue;
                }
                backup = true;
                record.saved.push(disk);
            } else {
                record.absent.push(file.path.clone());
            }
            let mut entry = Entry::new(&file.path, backup, true);
            entry.saved_sha256 = record.saved.last().filter(|_| backup).map(|f| f.sha256.clone());
            if is_self(&file.path) {
                self_entries.push(entry);
            } else {
                entries.push(entry);
            }
        }

        let dropped: Vec<&FileEntry> = old
            .files
            .iter()
            .filter(|f| !new_names.contains(&f.path.to_lowercase()))
            .collect();
        for (n, file) in dropped.iter().enumerate() {
            self.say(&format!("Checking retired file {} of {}", n + 1, dropped.len()));
            // The running launcher is never retired, even when the release
            // stops listing it.
            if is_self(&file.path) {
                continue;
            }
            let target = layout.abs(&file.path);
            fsguard::ensure_plain(layout.root(), &target)?;
            // A file the player edited stays where it is.
            if is_file(&target)? && matches_hash(&target, file)? {
                record.saved.push((*file).clone());
                let mut entry = Entry::new(&file.path, true, false);
                entry.saved_sha256 = Some(file.sha256.clone());
                entries.push(entry);
            }
        }
        // The launcher's own exe goes last before the manifest: its two
        // renames follow each other directly.
        entries.append(&mut self_entries);
        let manifest_target = layout.abs(RELEASE_MANIFEST);
        let has_manifest = is_file(&manifest_target)?;
        if has_manifest {
            record.manifest = Some(disk_entry(RELEASE_MANIFEST, &manifest_target)?);
        }
        let mut manifest_entry = Entry::new(RELEASE_MANIFEST, has_manifest, true);
        manifest_entry.saved_sha256 = record.manifest.as_ref().map(|f| f.sha256.clone());
        entries.push(manifest_entry);
        Ok((entries, record))
    }

    pub fn revert(&self) -> Result<Outcome> {
        self.revert_with(&mut Fuse::default())
    }

    fn revert_with(&self, fuse: &mut Fuse) -> Result<Outcome> {
        let current = self.installed()?;
        let layout = self.prepare()?;
        let previous = self
            .previous(&current.version)
            .ok_or_else(|| Error::new("There is no earlier version to go back to."))?;
        reject_case_only_transition(&previous.manifest, &current, "revert")?;
        let source_rel = format!(".update/previous/{}", previous.version);
        let source = layout.abs(&source_rel);
        let damaged = |path: &str| {
            Error::new(format!(
                "The saved copy of \"{path}\" is missing or damaged, so the previous version cannot be restored."
            ))
        };

        // Every backup must be there and intact before anything moves.
        self.say("Checking the saved files");
        let record = &previous.record;
        let mut entries = Vec::new();
        let saved_names: HashSet<String> = record.saved.iter().map(|f| f.path.to_lowercase()).collect();
        let absent: HashSet<String> = record.absent.iter().map(|p| p.to_lowercase()).collect();
        let current_files = by_lowercase(&current.files);
        for file in &record.saved {
            let saved = source.join(&file.path);
            layout.plain(&saved)?;
            if !is_file(&saved)? || !matches_hash(&saved, file)? {
                return Err(damaged(&file.path));
            }
            restore_owner_execute(&saved, &file.path)?;
        }
        let manifest_saved = source.join(RELEASE_MANIFEST);
        layout.plain(&manifest_saved)?;
        match &record.manifest {
            Some(expected) if is_file(&manifest_saved)? && matches_hash(&manifest_saved, expected)? => {}
            _ => return Err(damaged(RELEASE_MANIFEST)),
        }
        for file in &previous.manifest.files {
            let key = file.path.to_lowercase();
            let accounted = saved_names.contains(&key)
                || absent.contains(&key)
                || match current_files.get(&key) {
                    // Unchanged by the update, or dropped and kept in place.
                    Some(c) => same(c, file),
                    None => true,
                };
            if !accounted {
                return Err(damaged(&file.path));
            }
        }

        for file in &record.saved {
            if !previous.manifest.files.iter().any(|f| f.path.eq_ignore_ascii_case(&file.path)) {
                continue;
            }
            let target = layout.abs(&file.path);
            fsguard::ensure_plain(layout.root(), &target)?;
            entries.push(backed_up(&file.path, &target, true)?);
        }
        // Files the newer release added, or that were absent before it,
        // go away again unless the player edited them.
        let previous_names: HashSet<String> = previous
            .manifest
            .files
            .iter()
            .map(|f| f.path.to_lowercase())
            .collect();
        for file in &current.files {
            let key = file.path.to_lowercase();
            let added = !previous_names.contains(&key);
            let was_absent = absent.contains(&key);
            if !(added || was_absent) || saved_names.contains(&key) || is_self(&file.path) {
                continue;
            }
            let target = layout.abs(&file.path);
            fsguard::ensure_plain(layout.root(), &target)?;
            if is_file(&target)? && matches_hash(&target, file)? {
                entries.push(backed_up(&file.path, &target, false)?);
            }
        }
        let (self_entries, mut entries): (Vec<_>, Vec<_>) =
            entries.into_iter().partition(|e| is_self(&e.path));
        entries.extend(self_entries);
        let restart = entries.iter().any(|e| e.install && is_self(&e.path));
        entries.push(backed_up(RELEASE_MANIFEST, &layout.abs(RELEASE_MANIFEST), true)?);
        self.say("Restoring the previous version");
        let plan = Plan {
            operation: "revert".into(),
            source_dir: source_rel,
            backup_dir: ".update/discard".into(),
            entries,
            commit_trash: vec![".update/previous".into(), ".update/discard".into()],
            rollback_trash: vec![".update/discard".into()],
        };
        self.run_swap(&layout, plan, fuse)?;
        let version = previous.version.to_string();
        Ok(Outcome {
            message: format!("Went back to {version}. Restart the launcher to use that version."),
            version,
            restart,
        })
    }

    pub fn verify(&self) -> Result<Report> {
        let installed = self.installed()?;
        let total = installed.files.len();
        let mut report = Report {
            checked: total,
            missing: Vec::new(),
            changed: Vec::new(),
        };
        for (n, file) in installed.files.iter().enumerate() {
            if n % 20 == 0 {
                self.say(&format!("Checking file {} of {total}", n + 1));
            }
            let target = self.folder.root().join(&file.path);
            fsguard::ensure_plain(self.folder.root(), &target)?;
            match fs::symlink_metadata(&target) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    report.missing.push(file.path.clone())
                }
                Err(e) => return Err(Error::io(format!("Cannot inspect {}", target.display()), e)),
                Ok(meta)
                    if !meta.is_file()
                        || meta.len() != file.size
                        || (needs_execute_bit(&file.path) && !has_execute_bit(&target)?) =>
                {
                    report.changed.push(file.path.clone())
                }
                Ok(_) => {
                    if stage::sha256_file(&target)?.1 != file.sha256 {
                        report.changed.push(file.path.clone());
                    }
                }
            }
        }
        Ok(report)
    }

    pub fn repair(&self) -> Result<Outcome> {
        self.repair_with(&mut Fuse::default())
    }

    fn repair_with(&self, fuse: &mut Fuse) -> Result<Outcome> {
        let installed = self.installed()?;
        let layout = self.prepare()?;
        let bad = self.verify()?.bad();
        if bad.is_empty() {
            return Ok(Outcome {
                version: installed.version.to_string(),
                message: "All files are intact.".into(),
                restart: false,
            });
        }
        self.say("Looking up this version");
        let text = match self.http.get(&manifest::versioned_asset_url(&installed.version), None)? {
            Reply::Body { bytes, .. } => String::from_utf8(bytes)
                .map_err(|_| Error::new("The release manifest is not text"))?,
            Reply::NotModified => return Err(Error::new("GitHub sent no release manifest.")),
        };
        let release = manifest::parse_release(&text)?;
        let a = by_lowercase(&release.manifest.files);
        let b = by_lowercase(&installed.files);
        let matches = release.manifest.version == installed.version
            && a.len() == b.len()
            && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| w.path == v.path && same(v, w)));
        if !matches {
            return Err(Error::new(
                "The published release of this version differs from the installed manifest, so it cannot be used for repair.",
            ));
        }
        self.stage(&layout, &release)?;
        self.say("Restoring files");
        let mut entries = Vec::new();
        for path in &bad {
            let target = layout.abs(path);
            entries.push(backed_up(path, &target, true)?);
        }
        let restart = entries.iter().any(|e| is_self(&e.path));
        let plan = Plan {
            operation: "repair".into(),
            source_dir: ".update/staged".into(),
            backup_dir: ".update/discard".into(),
            entries,
            commit_trash: vec![".update/staged".into(), ".update/discard".into()],
            rollback_trash: vec![".update/staged".into(), ".update/discard".into()],
        };
        self.run_swap(&layout, plan, fuse)?;
        Ok(Outcome {
            version: installed.version.to_string(),
            message: format!("Restored {} file(s).", bad.len()),
            restart,
        })
    }
}
