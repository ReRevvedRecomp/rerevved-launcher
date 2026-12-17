use crate::error::{Error, Result};
use crate::folder::{GameFolder, GAME_EXE};
use crate::fsguard;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Environment the launcher never uses. A stale value would silently move the
/// game's profile or user data away from what the launcher edits.
pub const SCRUBBED_ENV: [&str; 2] = ["REX_PROFILE", "REX_USER_DATA_ROOT"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameState {
    Running,
    Stopped,
    Unknown,
}

#[cfg(windows)]
fn normalize(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    let plain = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text
    };
    plain.to_lowercase()
}

#[cfg(not(windows))]
fn normalize(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `None` when the path cannot be resolved, which callers must not treat as
/// "different".
fn canonical_key(path: &Path) -> Option<String> {
    std::fs::canonicalize(path).ok().map(|p| normalize(&p))
}

/// An image that cannot be read or resolved might be this folder's game.
fn decide(images: &[Option<PathBuf>], wanted: &Path) -> GameState {
    if images.is_empty() {
        return GameState::Stopped;
    }
    let wanted = canonical_key(wanted);
    let mut unknown = false;
    for image in images {
        match (image.as_deref().and_then(canonical_key), &wanted) {
            (Some(image), Some(wanted)) if image == *wanted => return GameState::Running,
            (Some(_), Some(_)) => {}
            _ => unknown = true,
        }
    }
    if unknown {
        GameState::Unknown
    } else {
        GameState::Stopped
    }
}

/// Copies of the game in other folders do not count.
pub fn game_state(folder: &GameFolder) -> GameState {
    program_state(GAME_EXE, &folder.game_exe())
}

pub fn program_state(exe_name: &str, wanted: &Path) -> GameState {
    match running_images(exe_name) {
        Some(images) => decide(&images, wanted),
        None => GameState::Unknown,
    }
}

#[cfg(windows)]
fn running_images(exe_name: &str) -> Option<Vec<Option<PathBuf>>> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let mut images = Vec::new();
    let mut complete = true;

    // SAFETY: plain Win32 calls on handles opened and closed in this block.
    // `entry` is zeroed with dwSize set as the API requires.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        if !more {
            CloseHandle(snapshot);
            return None;
        }
        while more {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if name.eq_ignore_ascii_case(exe_name) {
                let mut image = None;
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                if !process.is_null() {
                    let mut buffer = vec![0u16; 32768];
                    let mut size = buffer.len() as u32;
                    if QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) != 0 {
                        image = Some(PathBuf::from(OsString::from_wide(&buffer[..size as usize])));
                    }
                    CloseHandle(process);
                }
                images.push(image);
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
            if !more && GetLastError() != ERROR_NO_MORE_FILES {
                complete = false;
            }
        }
        CloseHandle(snapshot);
        if !complete {
            return None;
        }
    }
    Some(images)
}

#[cfg(target_os = "linux")]
fn running_images(exe_name: &str) -> Option<Vec<Option<PathBuf>>> {
    let entries = std::fs::read_dir("/proc").ok()?;
    let mut images = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(_) = name
            .to_str()
            .filter(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        let proc = entry.path();
        let image = std::fs::read_link(proc.join("exe")).ok();
        let comm = std::fs::read_to_string(proc.join("comm")).ok();
        let by_image = image.as_deref().is_some_and(|path| image_name_is(path, exe_name));
        let by_name = comm.as_deref().is_some_and(|name| name.trim_end() == exe_name);
        if by_image || by_name {
            // A target process whose image cannot be read is deliberately kept
            // as unknown. Callers must not treat an inspection failure as safe.
            images.push(image);
        }
    }
    Some(images)
}

#[cfg(target_os = "macos")]
fn running_images(exe_name: &str) -> Option<Vec<Option<PathBuf>>> {
    use std::ffi::OsString;
    use std::os::raw::c_void;
    use std::os::unix::ffi::OsStringExt;

    const PROC_ALL_PIDS: u32 = 1;
    const PATH_BUFFER_SIZE: usize = 4096;

    #[link(name = "proc")]
    extern "C" {
        fn proc_listpids(
            kind: u32,
            type_info: u32,
            buffer: *mut c_void,
            buffersize: i32,
        ) -> i32;
        fn proc_pidpath(pid: i32, buffer: *mut c_void, buffersize: u32) -> i32;
        fn proc_name(pid: i32, buffer: *mut c_void, buffersize: u32) -> i32;
    }

    let mut bytes = 4096usize;
    let pids = loop {
        let mut pids = vec![0i32; bytes / std::mem::size_of::<i32>()];
        // SAFETY: libproc writes at most the requested byte count.
        let written = unsafe {
            proc_listpids(
                PROC_ALL_PIDS,
                0,
                pids.as_mut_ptr().cast(),
                i32::try_from(bytes).ok()?,
            )
        };
        if written <= 0 {
            return None;
        }
        if (written as usize) < bytes {
            pids.truncate(written as usize / std::mem::size_of::<i32>());
            break pids;
        }
        bytes = bytes.checked_mul(2)?;
    };

    let mut images = Vec::new();
    for pid in pids.into_iter().filter(|pid| *pid > 0) {
        let mut buffer = [0u8; PATH_BUFFER_SIZE];
        // SAFETY: libproc writes a NUL-terminated path into this buffer.
        let length = unsafe {
            proc_pidpath(
                pid,
                buffer.as_mut_ptr().cast(),
                u32::try_from(buffer.len()).ok()?,
            )
        };
        if length <= 0 {
            let mut name_buffer = [0u8; 256];
            // SAFETY: libproc writes a NUL-terminated process name here.
            let name_length = unsafe {
                proc_name(
                    pid,
                    name_buffer.as_mut_ptr().cast(),
                    u32::try_from(name_buffer.len()).ok()?,
                )
            };
            if name_length <= 0 {
                continue;
            }
            let name_length = usize::try_from(name_length)
                .ok()?
                .min(name_buffer.len());
            let name_length = name_buffer[..name_length]
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(name_length);
            if name_buffer[..name_length].eq(exe_name.as_bytes()) {
                images.push(None);
            }
            continue;
        }
        let length = usize::try_from(length)
            .ok()?
            .min(buffer.len());
        let length = buffer[..length]
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(length);
        let image = PathBuf::from(OsString::from_vec(buffer[..length].to_vec()));
        if image_name_is(&image, exe_name) {
            images.push(Some(image));
        }
    }
    Some(images)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn running_images(_exe_name: &str) -> Option<Vec<Option<PathBuf>>> {
    None
}

#[cfg(unix)]
fn image_name_is(path: &Path, exe_name: &str) -> bool {
    path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name == exe_name)
}

fn game_command(folder: &GameFolder, args: &[String]) -> Command {
    let mut command = Command::new(folder.game_exe());
    command
        .args(args)
        .current_dir(folder.root())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for name in SCRUBBED_ENV {
        command.env_remove(name);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    command
}

/// Its own process group with no console lets the game outlive the launcher.
pub fn spawn_game(folder: &GameFolder, args: &[String]) -> Result<()> {
    fsguard::ensure_plain(folder.root(), &folder.game_exe())?;
    game_command(folder, args)
        .spawn()
        .map(drop)
        .map_err(|e| Error::io(format!("Cannot start {GAME_EXE}"), e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[cfg(windows)]
    #[test]
    fn normalize_reduces_verbatim_forms_to_ordinary_ones() {
        let cases = [
            (r"C:\Games\ReRevved\rerevved.exe", r"c:\games\rerevved\rerevved.exe"),
            (r"\\?\C:\Games\ReRevved\REREVVED.EXE", r"c:\games\rerevved\rerevved.exe"),
            ("C:/Games/ReRevved/rerevved.exe", r"c:\games\rerevved\rerevved.exe"),
            (r"\\?\UNC\Server\Share\Game\rerevved.exe", r"\\server\share\game\rerevved.exe"),
            (r"\\Server\Share\Game\rerevved.exe", r"\\server\share\game\rerevved.exe"),
        ];
        for (input, expected) in cases {
            assert_eq!(normalize(Path::new(input)), expected, "{input}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn normalize_preserves_case_and_separators_on_unix() {
        assert_eq!(normalize(Path::new("/Games/ReRevved/rerevved")), "/Games/ReRevved/rerevved");
    }

    fn game_dir(dir: &Path, name: &str) -> PathBuf {
        let folder = dir.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let exe = folder.join(GAME_EXE);
        std::fs::write(&exe, "").unwrap();
        exe
    }

    #[cfg(unix)]
    #[test]
    fn process_scan_finds_this_executable() {
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap();
        assert_eq!(program_state(name, &exe), GameState::Running);
    }

    #[test]
    fn decide_distinguishes_running_stopped_and_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let here = game_dir(dir.path(), "a");
        let elsewhere = game_dir(dir.path(), "b");
        let gone = dir.path().join("c").join(GAME_EXE);
        let upper = PathBuf::from(here.to_string_lossy().to_uppercase());

        assert_eq!(decide(&[], &here), GameState::Stopped);
        assert_eq!(decide(&[Some(elsewhere.clone())], &here), GameState::Stopped);
        assert_eq!(decide(&[Some(elsewhere.clone()), Some(here.clone())], &here), GameState::Running);
        if cfg!(windows) {
            assert_eq!(decide(&[Some(upper)], &here), GameState::Running);
        }
        assert_eq!(decide(&[None], &here), GameState::Unknown);
        assert_eq!(decide(&[Some(elsewhere.clone()), None], &here), GameState::Unknown);
        assert_eq!(decide(&[None, Some(here.clone())], &here), GameState::Running);
        // An image path that no longer resolves is unknown, never "different".
        assert_eq!(decide(&[Some(gone.clone())], &here), GameState::Unknown);
        // So is a missing game exe while a rerevved.exe runs somewhere.
        assert_eq!(decide(&[Some(elsewhere)], &gone), GameState::Unknown);
        assert_eq!(decide(&[], &gone), GameState::Stopped);
    }

    #[test]
    fn a_folder_without_a_running_game_is_stopped() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(game_state(&GameFolder::new(dir.path())), GameState::Stopped);
    }

    #[test]
    fn spawn_environment_drops_profile_and_data_root_overrides() {
        let folder = GameFolder::new("C:/game");
        let command = game_command(&folder, &["--profile=a".to_string()]);
        let envs: Vec<_> = command.get_envs().collect();
        for name in SCRUBBED_ENV {
            assert!(
                envs.iter().any(|(k, v)| *k == OsStr::new(name) && v.is_none()),
                "{name} not removed"
            );
        }
        assert_eq!(envs.len(), SCRUBBED_ENV.len());
        assert_eq!(command.get_current_dir(), Some(Path::new("C:/game")));
    }

    #[test]
    fn spawning_a_missing_exe_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let err = spawn_game(&GameFolder::new(dir.path()), &[]).unwrap_err();
        assert!(err.to_string().contains(GAME_EXE));
    }
}
