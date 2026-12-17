use crate::error::{Error, Result};
use crate::folder::GameFolder;
use crate::fsguard;
use crate::process::GameState;
use crate::settings;
use serde::Serialize;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use std::process::Command;

const EXPORT_DIR: &str = "log-export";
const LOG_PREFIX: &str = "rerevved_";
pub const EXPORT_COUNT: usize = 3;
pub const REDACT_KEY: &str = "log_redact_user_folder";
const PHASE_MARKER: &[u8] = b"Phase: ";
const MAX_PHASE_CHARS: usize = 60;

fn logs_dir(folder: &GameFolder, profile: &str) -> Result<PathBuf> {
    let config = settings::config_path(folder, profile)?;
    let dir = config
        .parent()
        .ok_or_else(|| Error::new("The profile folder cannot be found."))?
        .join("logs");
    fsguard::ensure_plain(folder.root(), &dir)?;
    Ok(dir)
}

/// Within a session the live file is newest, then rotated fragments 1, 2, ...
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LogName {
    session: u32,
    fragment: u32,
}

/// The spelling the game writes: the SDK names a launch `rerevved_{:03}.log`
/// (three digits, then the plain number from 1000 on) and spdlog names a rotated
/// piece `rerevved_NNN.K.log` with K a plain number from 1.
fn parse_name(name: &str) -> Option<LogName> {
    let body = name.strip_prefix(LOG_PREFIX)?.strip_suffix(".log")?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let plain = |text: &str| digits(text) && !text.starts_with('0');
    let session = |text: &str| {
        let canonical = digits(text) && (text.len() == 3 || (text.len() > 3 && plain(text)));
        canonical.then(|| text.parse::<u32>().ok()).flatten().filter(|n| *n > 0)
    };
    match body.split_once('.') {
        None => Some(LogName { session: session(body)?, fragment: 0 }),
        Some((text, fragment)) if plain(fragment) => {
            Some(LogName { session: session(text)?, fragment: fragment.parse().ok()? })
        }
        Some(_) => None,
    }
}

/// Opens a file only when it is a regular file with a single name: a hard link
/// could be a second name for a file outside the logs folder.
fn open_plain(path: &Path) -> Result<File> {
    let named = |what: &str| {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Error::new(format!("Cannot use the log {name}: {what}."))
    };
    let kind = fs::symlink_metadata(path)
        .map_err(|e| named(&format!("it cannot be inspected ({e})")))?;
    if !kind.is_file() {
        return Err(named("it is not a regular file"));
    }
    let file = File::open(path).map_err(|e| named(&format!("it cannot be opened ({e})")))?;
    let opened = file.metadata().map_err(|e| named(&format!("it cannot be inspected ({e})")))?;
    if !opened.is_file() {
        return Err(named("it is not a regular file"));
    }
    match link_count(&file) {
        Some(1) => Ok(file),
        Some(_) => Err(named("it has more than one hard link")),
        None => Err(named("its links cannot be inspected")),
    }
}

#[cfg(windows)]
fn link_count(file: &File) -> Option<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    // SAFETY: the handle belongs to `file`, and the struct is only written to.
    unsafe {
        let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        (GetFileInformationByHandle(file.as_raw_handle(), &mut info) != 0)
            .then_some(info.nNumberOfLinks)
    }
}

#[cfg(not(windows))]
fn link_count(file: &File) -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    file.metadata().ok().map(|m| m.nlink() as u32)
}

/// Sessions rank by the newest modification time among their files, so a stray
/// old fragment cannot outrank a newer launch.
fn newest(dir: &Path, count: usize) -> Result<Vec<(PathBuf, File)>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::io(format!("Cannot list {}", dir.display()), e)),
    };
    let mut sessions: std::collections::BTreeMap<u32, (Option<SystemTime>, Vec<(u32, PathBuf)>)> =
        std::collections::BTreeMap::new();
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(format!("Cannot list {}", dir.display()), e))?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        let Some(parsed) = parse_name(&name) else { continue };
        let modified = entry.metadata().and_then(|m| m.modified()).ok();
        let session = sessions.entry(parsed.session).or_default();
        session.0 = session.0.max(modified);
        session.1.push((parsed.fragment, entry.path()));
    }
    let mut ranked: Vec<_> = sessions.into_iter().collect();
    ranked.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(b.0.cmp(&a.0)));
    let mut chosen = Vec::new();
    'sessions: for (_, (_, mut files)) in ranked {
        files.sort();
        for (_, path) in files {
            if chosen.len() == count {
                break 'sessions;
            }
            chosen.push(path);
        }
    }
    chosen.into_iter().map(|path| open_plain(&path).map(|file| (path, file))).collect()
}

fn local_stamp() -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        // SAFETY: GetLocalTime only writes the zeroed struct.
        let t = unsafe {
            let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
            GetLocalTime(&mut t);
            t
        };
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        )
    }
    #[cfg(not(windows))]
    {
        let secs = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
        // Days since 1970-01-01 to a civil date (UTC).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        format!(
            "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
            rest / 3600,
            rest % 3600 / 60,
            rest % 60
        )
    }
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Exported {
    pub path: String,
    pub files: usize,
}

fn export_at(folder: &GameFolder, profile: &str, stamp: &str) -> Result<(Exported, PathBuf)> {
    let dir = logs_dir(folder, profile)?;
    let mut logs = newest(&dir, EXPORT_COUNT)?;
    if logs.is_empty() {
        return Err(Error::new(
            "There are no log files to export yet. Start ReRevved once, then try again.",
        ));
    }
    let out_dir = folder.root().join(EXPORT_DIR);
    let target = out_dir.join(format!("rerevved-logs-{stamp}.zip"));
    fsguard::ensure_plain(folder.root(), &target)?;
    fs::create_dir_all(&out_dir)
        .map_err(|e| Error::io(format!("Cannot create {}", out_dir.display()), e))?;

    let mut temp = tempfile::NamedTempFile::new_in(&out_dir)
        .map_err(|e| Error::io(format!("Cannot write in {}", out_dir.display()), e))?;
    let mut zip = zip::ZipWriter::new(temp.as_file_mut());
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (log, source) in &mut logs {
        fsguard::ensure_plain(folder.root(), log)?;
        let name = log.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        zip.start_file(name, options)
            .map_err(|e| Error::new(format!("Cannot write the zip file: {e}")))?;
        std::io::copy(source, &mut zip)
            .map_err(|e| Error::io(format!("Cannot add {} to the zip file", log.display()), e))?;
    }
    zip.finish().map_err(|e| Error::new(format!("Cannot finish the zip file: {e}")))?;
    temp.persist_noclobber(&target).map_err(|e| {
        Error::io(format!("Cannot create {}", target.display()), e.error)
    })?;
    let exported = Exported { path: target.display().to_string(), files: logs.len() };
    Ok((exported, target))
}

pub fn export(folder: &GameFolder, profile: &str) -> Result<Exported> {
    let (exported, target) = export_at(folder, profile, &local_stamp())?;
    reveal(&target)
        .map_err(|e| Error::new(format!("The logs are in {}. Cannot open the export folder: {e}", exported.path)))?;
    Ok(exported)
}

#[cfg(windows)]
pub fn reveal_command(path: &Path) -> Command {
    use crate::hostscript::windows_program;
    let mut command = Command::new(windows_program("explorer.exe"));
    command.arg("/select,").arg(path);
    command
}

#[cfg(unix)]
pub fn reveal_command(path: &Path) -> Command {
    #[cfg(target_os = "macos")]
    let mut command = Command::new("/usr/bin/open");
    #[cfg(not(target_os = "macos"))]
    let mut command = Command::new("/usr/bin/xdg-open");
    command.arg(path.parent().unwrap_or(path));
    command
}

fn reveal(path: &Path) -> std::io::Result<()> {
    reveal_command(path).spawn().map(drop)
}

fn last_phase(path: &Path, file: File) -> Result<Option<String>> {
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    let mut phase = None;
    loop {
        line.clear();
        let read = reader
            .read_until(b'\n', &mut line)
            .map_err(|e| Error::io(format!("Cannot read {}", path.display()), e))?;
        if read == 0 {
            break;
        }
        if let Some(at) = line.windows(PHASE_MARKER.len()).position(|w| w == PHASE_MARKER) {
            let text = String::from_utf8_lossy(&line[at + PHASE_MARKER.len()..]);
            let text: String = text
                .trim()
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .take(MAX_PHASE_CHARS)
                .collect();
            if !text.is_empty() {
                phase = Some(text);
            }
        }
    }
    Ok(phase)
}

#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Normal,
    Unfinished,
    Running,
    Unknown,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LastRun {
    pub status: RunStatus,
    pub phase: Option<String>,
    pub log: String,
    pub text: String,
}

/// The `Phase:` values the game writes (`support_log::EnterPhase`): `guest
/// launched`, `new game`, `new network game`, `new Game of the Week`,
/// `loaded game case=<case>` and `shutting down`, the last on every normal end.
fn classify(phase: &str) -> RunStatus {
    match phase {
        "shutting down" => RunStatus::Normal,
        "guest launched" | "new game" | "new network game" | "new Game of the Week" => {
            RunStatus::Unfinished
        }
        _ if phase.starts_with("loaded game case=") => RunStatus::Unfinished,
        _ => RunStatus::Unknown,
    }
}

fn describe(status: RunStatus, phase: Option<&str>) -> String {
    match (status, phase) {
        (RunStatus::Normal, _) => "The last run ended normally.".to_string(),
        (RunStatus::Unfinished, Some(p)) => format!(
            "The last run stopped before it shut down (last phase: {p}). It may have crashed, frozen or been closed from outside."
        ),
        (RunStatus::Running, _) => "ReRevved is running.".to_string(),
        (_, Some(p)) => format!("The last run's final phase was \"{p}\"."),
        (_, None) => "The last log has no phase line.".to_string(),
    }
}

/// While a game runs or cannot be seen, the newest log of the selected profile
/// may or may not be its log, so no phase is read from it.
fn last_run_with(
    dir: impl FnOnce() -> Result<PathBuf>,
    game: GameState,
) -> Result<Option<LastRun>> {
    let unseen = |status, text: &str| {
        Ok(Some(LastRun { status, phase: None, log: String::new(), text: text.to_string() }))
    };
    match game {
        GameState::Unknown => {
            return unseen(
                RunStatus::Unknown,
                "The launcher cannot tell whether ReRevved is running, so the last run is not shown.",
            )
        }
        GameState::Running => return unseen(RunStatus::Running, "ReRevved is running."),
        GameState::Stopped => {}
    }
    let Some((log, file)) = newest(&dir()?, 1)?.into_iter().next() else {
        return Ok(None);
    };
    let name = log.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let phase = last_phase(&log, file)?;
    let status = phase.as_deref().map_or(RunStatus::Unknown, classify);
    Ok(Some(LastRun { status, text: describe(status, phase.as_deref()), phase, log: name }))
}

pub fn last_run(folder: &GameFolder, profile: &str, game: GameState) -> Result<Option<LastRun>> {
    last_run_with(|| logs_dir(folder, profile), game)
}

#[cfg(test)]
fn last_run_in(dir: &Path, game: GameState) -> Result<Option<LastRun>> {
    last_run_with(|| Ok(dir.to_path_buf()), game)
}

/// The environment value the game reads for `log_redact_user_folder`: it
/// outranks the settings file, and the game inherits the launcher's
/// environment. The SDK treats only `true`, `1` and `yes` as true.
pub const REDACT_ENV: &str = "REX_LOG_REDACT_USER_FOLDER";

pub fn redaction_in_effect(
    env: Option<&std::ffi::OsStr>,
    doc: Option<&toml_edit::DocumentMut>,
) -> bool {
    match env {
        Some(value) => matches!(value.to_str(), Some("true" | "1" | "yes")),
        None => doc.is_some_and(redacts_user_folder),
    }
}

/// The game redacts by default, so only an absent key or a plain `true` counts
/// as on.
pub fn redacts_user_folder(doc: &toml_edit::DocumentMut) -> bool {
    if settings::nonplain_names(doc).contains(REDACT_KEY) {
        return false;
    }
    doc.get(REDACT_KEY).is_none_or(|item| item.as_bool() == Some(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn write(dir: &Path, name: &str, body: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(name), body).unwrap();
    }

    fn names(found: &[(PathBuf, File)]) -> Vec<String> {
        found.iter().map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    fn age(dir: &Path, name: &str, secs: u64) {
        let file = fs::OpenOptions::new().write(true).open(dir.join(name)).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs)).unwrap();
    }

    #[test]
    fn only_the_games_exact_log_names_are_accepted() {
        let ok = [
            ("rerevved_001.log", 1, 0),
            ("rerevved_999.log", 999, 0),
            ("rerevved_1000.log", 1000, 0),
            ("rerevved_12345.log", 12345, 0),
            ("rerevved_007.1.log", 7, 1),
            ("rerevved_007.12.log", 7, 12),
            ("rerevved_1000.3.log", 1000, 3),
        ];
        for (name, session, fragment) in ok {
            let parsed = parse_name(name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!((parsed.session, parsed.fragment), (session, fragment), "{name}");
        }
        for name in [
            "rerevved_9.log", "rerevved_09.log", "rerevved_0001.log", "rerevved_01000.log",
            "rerevved_000.log", "rerevved_007.01.log", "rerevved_9.1.log", "rerevved_007.0.log",
            "rerevved_.log", "rerevved_001.LOG", "Rerevved_001.log", "rerevved_001.log.bak",
            "rerevved_001..log", "rerevved_001.1.2.log", "rerevved_a.log", "rerevved_1a.log",
            "rerevved_001.x.log", "crash.log", "other_001.log", "rerevved_99999999999.log",
            "notes.txt", "rerevved_-01.log", "rerevved_+01.log", "rerevved_001 .log",
        ] {
            assert!(parse_name(name).is_none(), "{name}");
        }
    }

    #[test]
    fn newest_logs_follow_the_game_numbering() {
        let dir = tempfile::tempdir().unwrap();
        for (i, name) in
            ["rerevved_001.log", "rerevved_002.log", "rerevved_999.log", "rerevved_1000.log"]
                .into_iter()
                .enumerate()
        {
            write(dir.path(), name, "x");
            age(dir.path(), name, 100 + i as u64);
        }
        for name in ["notes.txt", "rerevved_999.log.bak", "extra.LOG", "crash.log", "rerevved_9.log"] {
            write(dir.path(), name, "x");
        }
        let top = newest(dir.path(), 3).unwrap();
        assert_eq!(names(&top), ["rerevved_1000.log", "rerevved_999.log", "rerevved_002.log"]);
        assert_eq!(newest(dir.path(), 10).unwrap().len(), 4);
        assert_eq!(newest(dir.path(), 1).unwrap().len(), 1);
        assert!(newest(&dir.path().join("missing"), 3).unwrap().is_empty());
    }

    #[test]
    fn a_session_is_taken_with_its_fragments_before_older_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let files = [
            ("rerevved_001.log", 10),
            ("rerevved_002.log", 20),
            ("rerevved_002.1.log", 19),
            ("rerevved_003.log", 40),
            ("rerevved_003.1.log", 35),
            ("rerevved_003.2.log", 30),
            ("rerevved_003.10.log", 25),
            ("rerevved_004.log", 50),
        ];
        for (name, secs) in files {
            write(dir.path(), name, "x");
            age(dir.path(), name, secs);
        }
        assert_eq!(
            names(&newest(dir.path(), 6).unwrap()),
            [
                "rerevved_004.log", "rerevved_003.log", "rerevved_003.1.log",
                "rerevved_003.2.log", "rerevved_003.10.log", "rerevved_002.log",
            ]
        );
        assert_eq!(
            names(&newest(dir.path(), 3).unwrap()),
            ["rerevved_004.log", "rerevved_003.log", "rerevved_003.1.log"]
        );
    }

    #[test]
    fn an_orphaned_old_fragment_does_not_outrank_a_newer_session() {
        let dir = tempfile::tempdir().unwrap();
        for (name, secs) in [
            ("rerevved_009.2.log", 5),
            ("rerevved_003.log", 90),
            ("rerevved_003.1.log", 80),
            ("rerevved_002.log", 70),
        ] {
            write(dir.path(), name, "x");
            age(dir.path(), name, secs);
        }
        assert_eq!(
            names(&newest(dir.path(), 4).unwrap()),
            ["rerevved_003.log", "rerevved_003.1.log", "rerevved_002.log", "rerevved_009.2.log"]
        );
        // A session with a recently rotated fragment is the newest one.
        age(dir.path(), "rerevved_002.log", 200);
        assert_eq!(names(&newest(dir.path(), 1).unwrap()), ["rerevved_002.log"]);
    }

    #[test]
    fn a_chosen_log_that_is_not_plain_is_an_error_naming_it() {
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "secret.txt", "secret");

        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "rerevved_001.log", "x");
        if fs::hard_link(outside.path().join("secret.txt"), dir.path().join("rerevved_002.log"))
            .is_ok()
        {
            age(dir.path(), "rerevved_001.log", 100);
            age(dir.path(), "rerevved_002.log", 200);
            let err = newest(dir.path(), 1).unwrap_err().to_string();
            assert!(err.contains("rerevved_002.log") && err.contains("hard link"), "{err}");
            // A hard link outside the chosen files does not matter.
            age(dir.path(), "rerevved_001.log", 900);
            assert_eq!(names(&newest(dir.path(), 1).unwrap()), ["rerevved_001.log"]);
        }

        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("rerevved_005.log")).unwrap();
        let err = newest(dir.path(), 1).unwrap_err().to_string();
        assert!(err.contains("rerevved_005.log") && err.contains("not a regular file"), "{err}");
    }

    fn game_with_logs(files: &[(&str, &str)]) -> (tempfile::TempDir, GameFolder) {
        let dir = tempfile::tempdir().unwrap();
        for (name, body) in files {
            write(&dir.path().join("userdata").join("logs"), name, body);
        }
        let folder = GameFolder::new(dir.path());
        (dir, folder)
    }

    #[test]
    fn export_zips_only_the_newest_logs() {
        let (dir, folder) = game_with_logs(&[
            ("rerevved_001.log", "one"),
            ("rerevved_002.log", "two"),
            ("rerevved_003.log", "three"),
            ("rerevved_004.log", "four"),
        ]);
        write(&dir.path().join("userdata"), "rerevved.toml", "secret = 1");
        write(&dir.path().join("userdata").join("logs"), "screenshot.png", "png");

        let (exported, target) = export_at(&folder, "default", "20260102-030405").unwrap();
        assert_eq!(exported.files, 3);
        assert_eq!(
            target,
            dir.path().join("log-export").join("rerevved-logs-20260102-030405.zip")
        );
        let mut archive = zip::ZipArchive::new(File::open(&target).unwrap()).unwrap();
        let mut found = Vec::new();
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).unwrap();
            let mut body = String::new();
            entry.read_to_string(&mut body).unwrap();
            found.push((entry.name().unwrap().to_string(), body));
        }
        found.sort();
        assert_eq!(
            found,
            [
                ("rerevved_002.log".to_string(), "two".to_string()),
                ("rerevved_003.log".to_string(), "three".to_string()),
                ("rerevved_004.log".to_string(), "four".to_string()),
            ]
        );
        let leftovers: Vec<_> = fs::read_dir(dir.path().join("log-export"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, ["rerevved-logs-20260102-030405.zip"]);
    }

    #[test]
    fn export_reads_the_selected_profiles_logs() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("userdata").join("logs"), "rerevved_001.log", "default");
        let alpha = dir.path().join("userdata").join("profiles").join("alpha").join("logs");
        write(&alpha, "rerevved_007.log", "alpha");
        let folder = GameFolder::new(dir.path());
        let (_, target) = export_at(&folder, "alpha", "20260102-030405").unwrap();
        let mut archive = zip::ZipArchive::new(File::open(target).unwrap()).unwrap();
        assert_eq!(archive.len(), 1);
        assert_eq!(archive.by_index(0).unwrap().name().unwrap(), "rerevved_007.log");
    }

    #[test]
    fn export_without_logs_is_a_plain_error_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let folder = GameFolder::new(dir.path());
        let err = export_at(&folder, "default", "20260102-030405").unwrap_err();
        assert!(err.to_string().starts_with("There are no log files"));
        assert!(!dir.path().join("log-export").exists());
    }

    #[test]
    fn export_never_replaces_an_existing_zip() {
        let (dir, folder) = game_with_logs(&[("rerevved_001.log", "one")]);
        write(&dir.path().join("log-export"), "rerevved-logs-20260102-030405.zip", "keep");
        assert!(export_at(&folder, "default", "20260102-030405").is_err());
        let kept = fs::read_to_string(
            dir.path().join("log-export").join("rerevved-logs-20260102-030405.zip"),
        )
        .unwrap();
        assert_eq!(kept, "keep");
    }

    #[test]
    fn stamp_has_the_documented_shape() {
        let stamp = local_stamp();
        let bytes = stamp.as_bytes();
        assert_eq!(bytes.len(), 15, "{stamp}");
        assert_eq!(bytes[8], b'-');
        assert!(bytes.iter().enumerate().all(|(i, b)| i == 8 || b.is_ascii_digit()));
    }

    #[cfg(windows)]
    #[test]
    fn reveal_selects_the_file_in_explorer() {
        let command = reveal_command(Path::new(r"C:\game\log-export\a.zip"));
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["/select,", r"C:\game\log-export\a.zip"]);
        assert!(Path::new(command.get_program()).ends_with("explorer.exe"));
    }

    #[cfg(unix)]
    #[test]
    fn reveal_opens_only_the_export_folder() {
        let path = Path::new("/game/log-export/a.zip");
        let command = reveal_command(path);
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["/game/log-export"]);
        #[cfg(target_os = "macos")]
        assert_eq!(command.get_program(), Path::new("/usr/bin/open"));
        #[cfg(not(target_os = "macos"))]
        assert_eq!(command.get_program(), Path::new("/usr/bin/xdg-open"));
    }

    fn phase_of(body: &str) -> Option<String> {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.log", body);
        last_phase(&dir.path().join("a.log"), File::open(dir.path().join("a.log")).unwrap()).unwrap()
    }

    #[test]
    fn the_last_phase_line_wins() {
        let body = "[2026-01-01 10:00:00.000] [info] [app] Phase: guest launched\r\n\
                    [2026-01-01 10:00:01.000] [info] [app] Turn 3\r\n\
                    [2026-01-01 10:00:02.000] [info] [app] Phase: new game\r\n\
                    [2026-01-01 10:09:00.000] [info] [app] Phase: shutting down\r\n\
                    [2026-01-01 10:09:01.000] [info] [app] Mods: 0 active\r\n";
        assert_eq!(phase_of(body).as_deref(), Some("shutting down"));
        assert_eq!(phase_of("no markers\nPhase:\nPhase: \n"), None);
        assert_eq!(phase_of(""), None);
        assert_eq!(
            phase_of("x Phase: loaded game case=save").as_deref(),
            Some("loaded game case=save")
        );
        let long = format!("Phase: {}", "z".repeat(500));
        assert_eq!(phase_of(&long).unwrap().len(), MAX_PHASE_CHARS);
        let invalid = [b"Phase: ok\xFF\xFE\n".as_slice()].concat();
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.log"), invalid).unwrap();
        let file = File::open(dir.path().join("a.log")).unwrap();
        assert!(last_phase(&dir.path().join("a.log"), file).unwrap().unwrap().starts_with("ok"));
    }

    #[test]
    fn phase_values_map_to_run_status() {
        assert_eq!(classify("shutting down"), RunStatus::Normal);
        for phase in ["guest launched", "new game", "new network game", "new Game of the Week", "loaded game case=save"] {
            assert_eq!(classify(phase), RunStatus::Unfinished, "{phase}");
        }
        for phase in ["something new", "", "Shutting down", "loaded game"] {
            assert_eq!(classify(phase), RunStatus::Unknown, "{phase}");
        }
    }

    #[test]
    fn last_run_reads_the_newest_log_only() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "rerevved_001.log", "Phase: shutting down\n");
        write(dir.path(), "rerevved_002.log", "Phase: guest launched\n");
        let run = last_run_in(dir.path(), GameState::Stopped).unwrap().unwrap();
        assert_eq!(run.status, RunStatus::Unfinished);
        assert_eq!(run.log, "rerevved_002.log");
        assert_eq!(run.phase.as_deref(), Some("guest launched"));
        assert!(run.text.contains("guest launched"));

        write(dir.path(), "rerevved_003.log", "Phase: shutting down\n");
        let run = last_run_in(dir.path(), GameState::Stopped).unwrap().unwrap();
        assert_eq!(run.status, RunStatus::Normal);
        assert_eq!(run.text, "The last run ended normally.");

        let run = last_run_in(dir.path(), GameState::Running).unwrap().unwrap();
        assert_eq!(run.status, RunStatus::Running);
    }

    #[test]
    fn an_unknown_game_state_hides_the_last_run_even_without_a_log() {
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            let run = last_run_in(dir.path(), GameState::Unknown).unwrap().unwrap();
            assert_eq!(run.status, RunStatus::Unknown);
            assert_eq!(run.phase, None);
            assert!(run.text.contains("cannot tell"));
            write(dir.path(), "rerevved_001.log", "Phase: shutting down\n");
        }
    }

    #[test]
    fn a_running_game_does_not_inherit_a_phase_from_the_selected_profile() {
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            let run = last_run_in(dir.path(), GameState::Running).unwrap().unwrap();
            assert_eq!(run.status, RunStatus::Running);
            assert_eq!(run.phase, None);
            assert_eq!(run.text, "ReRevved is running.");
            write(dir.path(), "rerevved_001.log", "Phase: guest launched\n");
        }
    }

    #[test]
    fn the_launchers_environment_decides_redaction_when_it_is_set() {
        use std::ffi::OsStr;
        let off = "log_redact_user_folder = false".parse::<toml_edit::DocumentMut>().unwrap();
        let on = toml_edit::DocumentMut::new();
        for value in ["true", "1", "yes"] {
            assert!(redaction_in_effect(Some(OsStr::new(value)), Some(&off)), "{value}");
        }
        for value in ["false", "0", "no", "", "TRUE", "True", " true", "on", "2"] {
            assert!(!redaction_in_effect(Some(OsStr::new(value)), Some(&on)), "{value:?}");
        }
        assert!(redaction_in_effect(None, Some(&on)));
        assert!(!redaction_in_effect(None, Some(&off)));
        assert!(!redaction_in_effect(None, None));
    }

    #[test]
    fn redaction_counts_as_on_only_for_an_absent_key_or_a_plain_true() {
        let doc = |t: &str| t.parse::<toml_edit::DocumentMut>().unwrap();
        for on in ["", "other = 1", "log_redact_user_folder = true", "[log.levels]\nkrnl = \"debug\""] {
            assert!(redacts_user_folder(&doc(on)), "{on}");
        }
        for off in [
            "log_redact_user_folder = false",
            "log_redact_user_folder = \"true\"",
            "log_redact_user_folder = 1",
            "[log]\nredact_user_folder = true",
            "[log]\nredact_user_folder = false",
            "log.redact_user_folder = true",
            "log = { redact_user_folder = true }",
            "log_redact_user_folder = true\n[log]\nredact_user_folder = false",
            "[log_redact_user_folder]\nx = 1",
        ] {
            assert!(!redacts_user_folder(&doc(off)), "{off}");
        }
    }

    #[test]
    fn unknown_phase_and_missing_log_are_neutral() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(last_run_in(&dir.path().join("none"), GameState::Stopped).unwrap(), None);
        write(dir.path(), "rerevved_001.log", "Phase: brand new value\n");
        let run = last_run_in(dir.path(), GameState::Stopped).unwrap().unwrap();
        assert_eq!(run.status, RunStatus::Unknown);
        assert!(run.text.contains("brand new value"));
        write(dir.path(), "rerevved_002.log", "nothing here\n");
        let run = last_run_in(dir.path(), GameState::Stopped).unwrap().unwrap();
        assert_eq!(run.status, RunStatus::Unknown);
        assert_eq!(run.phase, None);
    }
}
