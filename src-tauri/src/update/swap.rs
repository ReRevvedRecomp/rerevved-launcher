//! Every step is a rename inside the game folder. The journal moves through
//! `planned` (written before anything changes), `moving`, then either
//! `committed` or `rolled_back`. A crash at any point leaves the old set
//! (rolled back at the next start) or the new set (cleanup finished at the next
//! start). Which renames already happened is read back from the disk, so undo
//! runs only from `planned` or `moving`: once `rolled_back` is on disk the
//! staged copies may already be gone, and only cleanup is replayed.

use crate::error::{Error, Result};
use super::manifest;
use crate::fsguard;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const UPDATE_DIR: &str = ".update";

#[derive(Debug, Clone)]
pub struct Layout {
    root: PathBuf,
}

impl Layout {
    pub fn new(root: &Path) -> Self {
        Layout {
            root: root.to_path_buf(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn update(&self) -> PathBuf {
        self.root.join(UPDATE_DIR)
    }

    pub fn journal(&self) -> PathBuf {
        self.update().join("journal.json")
    }

    pub fn trash(&self) -> PathBuf {
        self.update().join("trash")
    }

    pub fn previous(&self) -> PathBuf {
        self.update().join("previous")
    }

    pub fn staged(&self) -> PathBuf {
        self.update().join("staged")
    }

    pub fn discard(&self) -> PathBuf {
        self.update().join("discard")
    }

    pub fn abs(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    pub fn plain(&self, path: &Path) -> Result<()> {
        fsguard::ensure_plain(&self.root, path)
    }
}

pub fn check_dirs(layout: &Layout) -> Result<()> {
    for dir in [
        layout.update(),
        layout.trash(),
        layout.previous(),
        layout.staged(),
        layout.discard(),
    ] {
        layout.plain(&dir)?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    /// Move the file now at `path` into the backup folder first.
    pub backup: bool,
    /// Then move the source folder's copy to `path`.
    pub install: bool,
    /// An undo trusts the backup only while it matches this hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_sha256: Option<String>,
}

impl Entry {
    pub fn new(path: &str, backup: bool, install: bool) -> Self {
        Entry {
            path: path.to_string(),
            backup,
            install,
            saved_sha256: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Planned,
    Moving,
    Committed,
    RolledBack,
    /// An undo found a backup missing or changed. Nothing more is moved.
    Failed,
}

/// Folder names are relative to the game folder and use `/`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub operation: String,
    pub source_dir: String,
    pub backup_dir: String,
    pub entries: Vec<Entry>,
    pub commit_trash: Vec<String>,
    pub rollback_trash: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Journal {
    state: State,
    #[serde(default)]
    failure: Option<String>,
    #[serde(flatten)]
    plan: Plan,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Recovery {
    Nothing,
    RolledBack,
    Finished,
}

#[derive(Default)]
pub struct Fuse {
    count: usize,
    #[cfg(test)]
    crash_at: Option<usize>,
    #[cfg(test)]
    fail_at: Option<usize>,
    #[cfg(test)]
    pub crashed: bool,
    #[cfg(test)]
    hook: Option<(usize, Box<dyn Fn()>)>,
}

impl Fuse {
    #[cfg(test)]
    pub fn at_step(mut self, step: usize, action: impl Fn() + 'static) -> Self {
        self.hook = Some((step, Box::new(action)));
        self
    }

    #[cfg(test)]
    pub fn crash_at(step: usize) -> Self {
        Fuse {
            crash_at: Some(step),
            ..Fuse::default()
        }
    }

    #[cfg(test)]
    pub fn fail_at(step: usize) -> Self {
        Fuse {
            fail_at: Some(step),
            ..Fuse::default()
        }
    }

    #[cfg(test)]
    pub fn then_crash_at(mut self, step: usize) -> Self {
        self.crash_at = Some(step);
        self
    }

    #[cfg(test)]
    pub fn steps(&self) -> usize {
        self.count
    }

    fn tick(&mut self) -> Result<()> {
        #[cfg(test)]
        {
            if let Some((step, action)) = &self.hook {
                if *step == self.count {
                    action();
                }
            }
            if self.crash_at == Some(self.count) {
                self.crashed = true;
                return Err(Error::new("simulated crash"));
            }
            if self.fail_at == Some(self.count) {
                self.fail_at = None;
                self.count += 1;
                return Err(Error::new("simulated failure"));
            }
        }
        self.count += 1;
        Ok(())
    }

    fn crashed(&self) -> bool {
        #[cfg(test)]
        return self.crashed;
        #[cfg(not(test))]
        false
    }
}

fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// A rename that is on disk when it returns, and never replaces a file.
#[cfg(windows)]
fn move_through(from: &Path, to: &Path, replace: bool) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };
    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(Some(0)).collect() };
    let flags = MOVEFILE_WRITE_THROUGH | if replace { MOVEFILE_REPLACE_EXISTING } else { 0 };
    // SAFETY: both buffers are NUL-terminated and live for the call.
    let ok = unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), flags) };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(unix)]
fn move_through(from: &Path, to: &Path, replace: bool) -> std::io::Result<()> {
    if replace {
        return fs::rename(from, to);
    }
    atomic_rename_no_replace(from, to)
}

#[cfg(target_os = "linux")]
fn atomic_rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let from = CString::new(from.as_os_str().as_bytes()).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "source path contains NUL")
    })?;
    let to = CString::new(to.as_os_str().as_bytes()).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "target path contains NUL")
    })?;
    // SAFETY: both C strings are NUL-terminated and live for the call; the
    // flags make the rename fail if another process already created `to`.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(target_os = "macos")]
fn atomic_rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let from = CString::new(from.as_os_str().as_bytes()).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "source path contains NUL")
    })?;
    let to = CString::new(to.as_os_str().as_bytes()).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "target path contains NUL")
    })?;
    // SAFETY: both C strings are NUL-terminated and live for the call; the
    // exclusive flag makes the rename fail if another process already created
    // `to`.
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn atomic_rename_no_replace(_from: &Path, _to: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "atomic no-replace rename is not supported on this platform",
    ))
}

#[cfg(not(any(windows, unix)))]
fn move_through(from: &Path, to: &Path, replace: bool) -> std::io::Result<()> {
    if replace {
        fs::rename(from, to)
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "atomic no-replace rename is not supported on this platform",
        ))
    }
}

fn make_parent(to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| Error::io(format!("Cannot create {}", parent.display()), e))?;
    }
    Ok(())
}

fn rename(from: &Path, to: &Path) -> Result<()> {
    make_parent(to)?;
    move_through(from, to, false).map_err(|e| {
        Error::io(
            format!(
                "Cannot move {} to {}. A program may be using the file",
                from.display(),
                to.display()
            ),
            e,
        )
    })
}

fn write_journal(layout: &Layout, journal: &Journal) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(journal)
        .map_err(|e| Error::new(format!("Cannot write the update journal: {e}")))?;
    let tmp = layout.update().join("journal.json.tmp");
    let io = |e| Error::io("Cannot write the update journal", e);
    fs::create_dir_all(layout.update()).map_err(io)?;
    remove_leaf(&tmp)?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(io)?;
    std::io::Write::write_all(&mut file, &bytes).map_err(io)?;
    file.sync_all().map_err(io)?;
    drop(file);
    move_through(&tmp, &layout.journal(), true).map_err(io)
}

/// A journal or its temp file that is a link or not a regular file is a
/// failed state: it is reported and nothing is read, moved or deleted.
fn plain_file_or_absent(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !fsguard::is_link(&meta) => Ok(true),
        Ok(_) => Err(Error::new(format!(
            "{} is a link or not a regular file, so the update journal cannot be used.",
            path.display()
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(Error::io(format!("Cannot inspect {}", path.display()), e)),
    }
}

fn read_journal(layout: &Layout) -> Result<Option<Journal>> {
    plain_file_or_absent(&layout.update().join("journal.json.tmp"))?;
    if !plain_file_or_absent(&layout.journal())? {
        return Ok(None);
    }
    let text = match fs::read_to_string(layout.journal()) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::io("Cannot read the update journal", e)),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| Error::new(format!("The update journal is damaged: {e}")))
}

/// On a failure every completed move is undone before the error returns.
pub fn run(
    layout: &Layout,
    plan: Plan,
    fuse: &mut Fuse,
    guard: &dyn Fn() -> Result<()>,
) -> Result<()> {
    check_dirs(layout)?;
    for entry in &plan.entries {
        for dir in [&plan.source_dir, &plan.backup_dir, ""] {
            let rel = if dir.is_empty() {
                entry.path.clone()
            } else {
                format!("{dir}/{}", entry.path)
            };
            layout.plain(&layout.abs(&rel))?;
        }
    }
    let mut journal = Journal {
        state: State::Planned,
        failure: None,
        plan,
    };
    fuse.tick()?;
    write_journal(layout, &journal)?;
    if let Err(e) = guard() {
        return Err(abort(layout, &journal, fuse, e));
    }
    journal.state = State::Moving;
    let moving = fuse.tick().and_then(|_| write_journal(layout, &journal));
    if let Err(e) = moving {
        return Err(abort(layout, &journal, fuse, e));
    }
    if let Err(e) = forward(layout, &journal.plan, fuse) {
        return Err(abort(layout, &journal, fuse, e));
    }
    journal.state = State::Committed;
    let committed = fuse.tick().and_then(|_| write_journal(layout, &journal));
    if let Err(e) = committed {
        return Err(abort(layout, &journal, fuse, e));
    }
    finish(layout, &journal.plan, fuse)
}

fn abort(layout: &Layout, journal: &Journal, fuse: &mut Fuse, error: Error) -> Error {
    if fuse.crashed() {
        return error;
    }
    match rollback(layout, journal, fuse) {
        Ok(()) => error,
        Err(_) if fuse.crashed() => error,
        Err(undo) => Error::new(format!(
            "{error} The changes could not all be undone ({undo}). The launcher will try again the next time it starts."
        )),
    }
}

fn forward(layout: &Layout, plan: &Plan, fuse: &mut Fuse) -> Result<()> {
    for entry in &plan.entries {
        let target = layout.abs(&entry.path);
        let saved = layout.abs(&format!("{}/{}", plan.backup_dir, entry.path));
        let source = layout.abs(&format!("{}/{}", plan.source_dir, entry.path));
        // Folders first, so the two renames of one file follow each other
        // with nothing in between.
        make_parent(&saved)?;
        make_parent(&target)?;
        if entry.backup {
            fuse.tick()?;
            rename(&target, &saved)?;
        }
        if entry.install {
            fuse.tick()?;
            rename(&source, &target)?;
        }
    }
    Ok(())
}

/// Puts every moved file back, records that on disk, then cleans up. Only
/// valid while the journal is `planned` or `moving`. A new file is moved back
/// to staging only while its backup is safe. When a backup is gone or changed
/// the journal becomes `failed` and nothing more moves, so `rolled_back` is
/// never written unless every entry was restored.
fn rollback(layout: &Layout, journal: &Journal, fuse: &mut Fuse) -> Result<()> {
    let plan = &journal.plan;
    let mut transient = Vec::new();
    let mut fatal = Vec::new();
    for entry in plan.entries.iter().rev() {
        fuse.tick()?;
        let target = layout.abs(&entry.path);
        let saved = layout.abs(&format!("{}/{}", plan.backup_dir, entry.path));
        let source = layout.abs(&format!("{}/{}", plan.source_dir, entry.path));
        if entry.install && !exists(&source) && exists(&target) {
            if entry.backup {
                if let Err(e) = backup_is_safe(&saved, entry) {
                    fatal.push(e.to_string());
                    continue;
                }
            }
            if let Err(e) = rename(&target, &source) {
                transient.push(e.to_string());
                continue;
            }
        }
        if entry.backup {
            if exists(&saved) {
                if let Err(e) = backup_is_safe(&saved, entry) {
                    fatal.push(e.to_string());
                } else if exists(&target) {
                    fatal.push(format!("{} was replaced by another program", target.display()));
                } else if let Err(e) = rename(&saved, &target) {
                    transient.push(e.to_string());
                }
            } else if !exists(&target) {
                fatal.push(format!("{} is missing and its backup is gone", target.display()));
            }
        }
    }
    if !fatal.is_empty() {
        let message = fatal.join("; ");
        write_journal(
            layout,
            &Journal {
                state: State::Failed,
                failure: Some(message.clone()),
                plan: plan.clone(),
            },
        )?;
        return Err(Error::new(message));
    }
    if !transient.is_empty() {
        return Err(Error::new(transient.join("; ")));
    }
    fuse.tick()?;
    write_journal(
        layout,
        &Journal {
            state: State::RolledBack,
            failure: None,
            plan: plan.clone(),
        },
    )?;
    cleanup_rolled_back(layout, plan, fuse)
}

fn backup_is_safe(saved: &Path, entry: &Entry) -> Result<()> {
    let intact = match (&entry.saved_sha256, fs::symlink_metadata(saved)) {
        (_, Err(_)) => false,
        (None, Ok(meta)) => meta.is_file(),
        (Some(expected), Ok(meta)) => {
            meta.is_file() && super::stage::sha256_file(saved).is_ok_and(|(_, sha)| &sha == expected)
        }
    };
    if intact {
        Ok(())
    } else {
        Err(Error::new(format!(
            "The saved copy of {} is missing or changed",
            entry.path
        )))
    }
}

fn cleanup_rolled_back(layout: &Layout, plan: &Plan, fuse: &mut Fuse) -> Result<()> {
    let mut refusal = None;
    for rel in &plan.rollback_trash {
        fuse.tick()?;
        if let Err(e) = clear(layout, rel) {
            refusal.get_or_insert(e);
        }
    }
    fuse.tick()?;
    let _ = fs::remove_file(layout.journal());
    let purged = purge_trash(layout);
    match refusal {
        Some(e) => Err(e),
        None => purged,
    }
}

fn finish(layout: &Layout, plan: &Plan, fuse: &mut Fuse) -> Result<()> {
    for rel in &plan.commit_trash {
        fuse.tick()?;
        let _ = clear(layout, rel);
    }
    fuse.tick()?;
    let _ = fs::remove_file(layout.journal());
    let _ = purge_trash(layout);
    Ok(())
}

/// Moves `rel` into `.update/trash` so the path is free at once even when
/// something inside is locked. `purge_trash` deletes what it can.
pub fn trash(layout: &Layout, rel: &str) -> Result<()> {
    let path = layout.abs(rel);
    if !exists(&path) {
        return Ok(());
    }
    layout.plain(&path)?;
    let dir = layout.trash();
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let moved = fs::create_dir_all(&dir)
        .and_then(|_| move_through(&path, &dir.join(format!("{unique}-{name}")), false));
    match moved {
        Ok(()) => Ok(()),
        Err(_) => remove_tree(&path),
    }
}

pub fn clear(layout: &Layout, rel: &str) -> Result<()> {
    trash(layout, rel)?;
    purge_trash(layout)
}

/// Deletes a tree without following links. A link is refused, because the
/// updater creates none, and locked files stay.
fn remove_tree(path: &Path) -> Result<()> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    if fsguard::is_link(&meta) {
        return Err(Error::new(format!(
            "{} is a junction or symbolic link, so the launcher will not delete through it.",
            path.display()
        )));
    }
    if !meta.is_dir() {
        if fs::remove_file(path).is_err() {
            let mut permissions = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            let _ = fs::set_permissions(path, permissions);
            let _ = fs::remove_file(path);
        }
        return Ok(());
    }
    let mut refusal = None;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            if let Err(e) = remove_tree(&entry.path()) {
                refusal.get_or_insert(e);
            }
        }
    }
    if let Some(e) = refusal {
        return Err(e);
    }
    let _ = fs::remove_dir(path);
    Ok(())
}

/// Removes a single leftover such as a `.part` file. A link in its place is
/// removed itself, never followed. A folder is refused.
pub fn remove_leaf(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Err(_) => Ok(()),
        Ok(meta) if fsguard::is_link(&meta) => fs::remove_file(path)
            .or_else(|_| fs::remove_dir(path))
            .map_err(|e| Error::io(format!("Cannot remove {}", path.display()), e)),
        Ok(meta) if meta.is_file() => fs::remove_file(path)
            .map_err(|e| Error::io(format!("Cannot remove {}", path.display()), e)),
        Ok(_) => Err(Error::new(format!(
            "{} is a folder where a file was expected.",
            path.display()
        ))),
    }
}

pub fn purge_trash(layout: &Layout) -> Result<()> {
    layout.plain(&layout.trash())?;
    let Ok(entries) = fs::read_dir(layout.trash()) else {
        return Ok(());
    };
    let mut refusal = None;
    for entry in entries.flatten() {
        if let Err(e) = remove_tree(&entry.path()) {
            refusal.get_or_insert(e);
        }
    }
    refusal.map_or(Ok(()), Err)
}

pub fn blocking_reason(layout: &Layout) -> Option<String> {
    if let Err(e) = check_dirs(layout) {
        return Some(e.to_string());
    }
    match fs::symlink_metadata(layout.journal()) {
        Ok(_) => Some(
            "An update did not finish. Restart the launcher so it can finish or undo it before the game starts."
                .to_string(),
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(format!("Cannot inspect the update journal: {e}")),
    }
}

/// A journal file is waiting in a folder that passes the checks.
pub fn journal_pending(layout: &Layout) -> bool {
    check_dirs(layout).is_ok() && fs::symlink_metadata(layout.journal()).is_ok()
}

/// A journal is waiting, or the folder fails the checks.
pub fn unfinished(layout: &Layout) -> bool {
    blocking_reason(layout).is_some()
}

/// Checks a journal read from disk before recovery moves anything: every
/// folder and path lies where this updater puts them, and none passes
/// through a junction or symbolic link.
fn validate(layout: &Layout, plan: &Plan) -> Result<()> {
    let bad = |what: &str| Error::new(format!("The update journal cannot be trusted ({what})."));
    let previous = ".update/previous/";
    let under = |rel: &str| {
        rel.strip_prefix(previous)
            .is_some_and(|name| !name.contains('/') && manifest::check_path(name).is_ok())
    };
    if plan.source_dir != ".update/staged" && !under(&plan.source_dir) {
        return Err(bad("source folder"));
    }
    if plan.backup_dir != ".update/discard" && !under(&plan.backup_dir) {
        return Err(bad("backup folder"));
    }
    for rel in plan.commit_trash.iter().chain(&plan.rollback_trash) {
        let known = [".update/staged", ".update/discard", ".update/previous"].contains(&rel.as_str());
        if !known && !under(rel) {
            return Err(bad("cleanup folder"));
        }
        layout.plain(&layout.abs(rel))?;
    }
    for dir in [&plan.source_dir, &plan.backup_dir] {
        layout.plain(&layout.abs(dir))?;
    }
    for entry in &plan.entries {
        manifest::check_path(&entry.path).map_err(|_| bad("file path"))?;
        manifest::check_unprotected(&entry.path).map_err(|_| bad("file path"))?;
        for dir in [None, Some(&plan.source_dir), Some(&plan.backup_dir)] {
            let rel = match dir {
                Some(dir) => format!("{dir}/{}", entry.path),
                None => entry.path.clone(),
            };
            layout.plain(&layout.abs(&rel))?;
        }
    }
    Ok(())
}

pub fn recover(layout: &Layout) -> Result<Recovery> {
    check_dirs(layout)?;
    let mut fuse = Fuse::default();
    let outcome = match read_journal(layout)? {
        None => {
            let _ = trash(layout, &format!("{UPDATE_DIR}/staged"));
            let _ = trash(layout, &format!("{UPDATE_DIR}/discard"));
            if let Ok(entries) = fs::read_dir(layout.update()) {
                for entry in entries.flatten() {
                    if entry.file_name().to_string_lossy().ends_with(".part") {
                        let _ = remove_leaf(&entry.path());
                    }
                }
            }
            Recovery::Nothing
        }
        Some(journal) => {
            validate(layout, &journal.plan)?;
            match journal.state {
                State::Planned | State::Moving => {
                    rollback(layout, &journal, &mut fuse)?;
                    Recovery::RolledBack
                }
                State::RolledBack => {
                    cleanup_rolled_back(layout, &journal.plan, &mut fuse)?;
                    Recovery::RolledBack
                }
                State::Committed => {
                    finish(layout, &journal.plan, &mut fuse)?;
                    Recovery::Finished
                }
                State::Failed => {
                    return Err(Error::new(format!(
                        "An update could not be undone, and its files are kept in the .update folder: {}",
                        journal.failure.as_deref().unwrap_or("a saved file is missing")
                    )))
                }
            }
        }
    };
    purge_trash(layout)?;
    Ok(outcome)
}

#[cfg(all(test, unix))]
mod tests {
    use super::move_through;

    #[test]
    fn a_non_replacing_move_keeps_an_existing_target() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let target = dir.path().join("target");
        std::fs::write(&source, "new").unwrap();
        std::fs::write(&target, "old").unwrap();

        assert!(move_through(&source, &target, false).is_err());
        assert_eq!(std::fs::read(&source).unwrap(), b"new");
        assert_eq!(std::fs::read(&target).unwrap(), b"old");
    }
}
