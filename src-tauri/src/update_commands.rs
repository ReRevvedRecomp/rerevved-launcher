use crate::busy::Busy;
use crate::error::Error;
use crate::fsguard;
use crate::folder::GameFolder;
use crate::process;
use crate::update::{self, http::Ureq, manifest, Info, Outcome, Report, Updater};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

type CommandResult<T> = std::result::Result<T, String>;

static PROGRESS: Mutex<String> = Mutex::new(String::new());
/// Lives as long as the process, so Restart still shows after a tab switch.
static RESTART_NEEDED: AtomicBool = AtomicBool::new(false);
static STARTUP_NOTE: Mutex<Option<String>> = Mutex::new(None);

fn set_progress(text: &str) {
    if let Ok(mut current) = PROGRESS.lock() {
        *current = text.to_string();
    }
}

fn text(e: Error) -> String {
    e.to_string()
}

/// Finishes an update the last run left incomplete. A running game defers it
/// and the Updates page retries on its next poll.
fn settle(_busy: &Busy) {
    let Ok(folder) = GameFolder::from_current_exe() else {
        return;
    };
    let note = update::startup(&folder, process::game_state(&folder));
    if let Ok(mut slot) = STARTUP_NOTE.lock() {
        *slot = note;
    }
}

/// Takes `Busy` before the window can ask for anything.
pub fn run_startup() {
    if let Ok(busy) = Busy::acquire() {
        tauri::async_runtime::spawn_blocking(move || settle(&busy));
    }
}

fn startup_note() -> Option<String> {
    STARTUP_NOTE.lock().ok().and_then(|n| n.clone())
}

fn with_updater<T>(job: impl FnOnce(&Updater) -> crate::error::Result<T>) -> CommandResult<T> {
    let _busy = Busy::acquire().map_err(text)?;
    let folder = GameFolder::from_current_exe().map_err(text)?;
    let http = Ureq::new();
    let game = || process::game_state(&folder);
    let result = job(&Updater {
        folder: &folder,
        http: &http,
        progress: &set_progress,
        game: &game,
    })
    .map_err(text);
    set_progress("");
    result
}

async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(job)
        .await
        .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub struct Progress {
    text: String,
}

#[tauri::command]
pub fn update_progress() -> Progress {
    Progress {
        text: PROGRESS.lock().map(|t| t.clone()).unwrap_or_default(),
    }
}

/// Reads local state only. It holds `Busy` so it never sees a recovery midway.
#[tauri::command]
pub async fn update_status() -> CommandResult<Info> {
    blocking(|| {
        let Ok(busy) = Busy::acquire() else {
            return Ok(Info {
                busy: true,
                restart_needed: RESTART_NEEDED.load(Ordering::SeqCst),
                ..Info::default()
            });
        };
        let restart_needed = RESTART_NEEDED.load(Ordering::SeqCst);
        let folder = GameFolder::from_current_exe().map_err(text)?;
        if update::needs_settling(&folder) {
            settle(&busy);
        }
        let http = Ureq::new();
        let game = || process::game_state(&folder);
        let mut info = Updater {
            folder: &folder,
            http: &http,
            progress: &|_| {},
            game: &game,
        }
        .status();
        info.restart_needed = restart_needed;
        if info.note.is_none() {
            info.note = startup_note();
        }
        Ok(info)
    })
    .await
}

/// Runs inside `with_updater`, so the flag is set before `Busy` is released.
fn remember_restart(outcome: Outcome) -> crate::error::Result<Outcome> {
    if outcome.restart {
        RESTART_NEEDED.store(true, Ordering::SeqCst);
    }
    Ok(outcome)
}

#[tauri::command]
pub async fn update_check() -> CommandResult<Info> {
    blocking(|| {
        with_updater(|u| Ok(u.check())).map(|mut info| {
            if info.note.is_none() {
                info.note = startup_note();
            }
            info
        })
    })
    .await
}

#[tauri::command]
pub async fn update_apply() -> CommandResult<Outcome> {
    blocking(|| with_updater(|u| u.apply().and_then(remember_restart))).await
}

#[tauri::command]
pub async fn update_revert() -> CommandResult<Outcome> {
    blocking(|| with_updater(|u| u.revert().and_then(remember_restart))).await
}

#[tauri::command]
pub async fn update_verify() -> CommandResult<Report> {
    blocking(|| with_updater(|u| u.verify())).await
}

#[tauri::command]
pub async fn update_repair() -> CommandResult<Outcome> {
    blocking(|| with_updater(|u| u.repair().and_then(remember_restart))).await
}

#[tauri::command]
pub fn open_release_notes() -> CommandResult<()> {
    let folder = GameFolder::from_current_exe().map_err(text)?;
    let game = || process::game_state(&folder);
    let url = Updater {
        folder: &folder,
        http: &Ureq::new(),
        progress: &|_| {},
        game: &game,
    }
    .cached_notes_url()
    .ok_or_else(|| "There are no release notes to open yet.".to_string())?;
    manifest::check_notes_url(&url).map_err(text)?;
    open_url(&url).map_err(text)
}

#[cfg(windows)]
fn open_url(url: &str) -> crate::error::Result<()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    // SAFETY: both strings are NUL-terminated and outlive the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            wide("open").as_ptr(),
            wide(url).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize > 32 {
        Ok(())
    } else {
        Err(Error::new("Windows could not open the release notes."))
    }
}

#[cfg(not(windows))]
fn open_url(url: &str) -> crate::error::Result<()> {
    #[cfg(target_os = "macos")]
    const OPEN: &str = "/usr/bin/open";
    #[cfg(target_os = "linux")]
    const OPEN: &str = "/usr/bin/xdg-open";
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = url;
        return Err(Error::new("Opening links is not supported on this platform."));
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    std::process::Command::new(OPEN)
        .arg(url)
        .spawn()
        .map(drop)
        .map_err(|e| Error::io("Cannot open the release notes", e))
}

/// The new process waits for this one to exit, or the instance check would
/// send it back to this window.
#[tauri::command]
pub fn restart_launcher(app: tauri::AppHandle) -> CommandResult<()> {
    let _busy = Busy::acquire().map_err(text)?;
    let folder = GameFolder::from_current_exe().map_err(text)?;
    let exe = folder.root().join(update::LAUNCHER_EXE);
    fsguard::ensure_plain(folder.root(), &exe).map_err(text)?;
    if !matches!(std::fs::symlink_metadata(&exe), Ok(meta) if meta.is_file()) {
        return Err(format!("{} was not found in the game folder.", update::LAUNCHER_EXE));
    }
    let mut command = std::process::Command::new(exe);
    command
        .arg(format!("{RESTART_ARG}{}", std::process::id()))
        .current_dir(folder.root());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    command
        .spawn()
        .map_err(|e| format!("Cannot start the launcher: {e}"))?;
    app.exit(0);
    Ok(())
}

const RESTART_ARG: &str = "--restarted-from=";

/// Waits for the launcher that restarted this one to exit before registering
/// as the only instance.
pub fn wait_for_previous_instance() {
    let pid = std::env::args()
        .find_map(|a| a.strip_prefix(RESTART_ARG).and_then(|p| p.parse::<u32>().ok()));
    if let Some(pid) = pid {
        if !wait_for_exit(pid) {
            tell_still_running();
            std::process::exit(1);
        }
    }
}

/// `true` once the process has ended or cannot be found.
#[cfg(windows)]
fn wait_for_exit(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

    // SAFETY: the handle is opened, waited on with a bounded timeout and closed here.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return true;
        }
        let result = WaitForSingleObject(handle, 120_000);
        CloseHandle(handle);
        result != WAIT_TIMEOUT
    }
}

#[cfg(all(not(windows), unix))]
fn wait_for_exit(pid: u32) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        if !process_exists(pid) {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[cfg(unix)]
fn process_exists(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    // SAFETY: kill with signal zero only probes the process and changes no
    // process state.
    let result = unsafe { libc::kill(pid, 0) };
    if result == 0 {
        true
    } else {
        std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }
}

#[cfg(all(not(windows), not(unix)))]
fn wait_for_exit(_pid: u32) -> bool {
    false
}

#[cfg(windows)]
fn tell_still_running() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide("The previous launcher is still running, so the new one cannot start. Close it from the Task Manager, then start the launcher again.").as_ptr(),
            wide("ReRevved Launcher").as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
fn tell_still_running() {}
