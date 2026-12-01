use crate::error::{Error, Result};
use crate::folder::{GameFolder, GAME_EXE};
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

#[cfg(not(windows))]
fn running_images(_exe_name: &str) -> Option<Vec<Option<PathBuf>>> {
    Some(Vec::new())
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
    game_command(folder, args)
        .spawn()
        .map(drop)
        .map_err(|e| Error::io(format!("Cannot start {GAME_EXE}"), e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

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

    fn game_dir(dir: &Path, name: &str) -> PathBuf {
        let folder = dir.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let exe = folder.join("rerevved.exe");
        std::fs::write(&exe, "").unwrap();
        exe
    }

    #[test]
    fn decide_distinguishes_running_stopped_and_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let here = game_dir(dir.path(), "a");
        let elsewhere = game_dir(dir.path(), "b");
        let gone = dir.path().join("c").join("rerevved.exe");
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
        assert!(err.to_string().contains("rerevved.exe"));
    }
}
