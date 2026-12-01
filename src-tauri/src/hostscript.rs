use crate::error::{Error, Result};
use crate::folder::GameFolder;
use crate::fsguard;
use crate::probe::DEFAULT_PORT;
use crate::process::SCRUBBED_ENV;
use crate::profiles::{self, DEFAULT_PROFILE};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Online,
    Manual,
}

impl Script {
    pub fn file_name(self) -> &'static str {
        match self {
            Script::Online => "host-online.cmd",
            Script::Manual => "host-manual.cmd",
        }
    }
}

/// A program from the Windows folder, so the launcher never runs a file of the
/// same name placed beside it in the game folder.
pub fn windows_program(relative: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join(relative)
}

/// UNC paths, in either the plain or the verbatim form, which cmd.exe refuses
/// as a working folder.
fn is_network_path(path: &Path) -> bool {
    let text = path.to_string_lossy().to_lowercase();
    if text.starts_with(r"\\?\unc\") {
        return true;
    }
    text.starts_with(r"\\") && !text.starts_with(r"\\?\") && !text.starts_with(r"\\.\")
}

/// The port is a number, so no text from the player reaches the command line.
/// The scripts pass no profile argument, so the profile travels as `REX_PROFILE`.
pub fn script_command(folder: &GameFolder, script: Script, port: u16, profile: &str) -> Command {
    let mut command = Command::new(windows_program(r"System32\cmd.exe"));
    command
        .args(["/d", "/c"])
        .arg(format!(r".\{}", script.file_name()))
        .current_dir(folder.root());
    if script == Script::Online && port != DEFAULT_PORT {
        command.arg("-Port").arg(port.to_string());
    }
    for name in SCRUBBED_ENV {
        command.env_remove(name);
    }
    if profile != DEFAULT_PROFILE {
        command.env("REX_PROFILE", profile);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        command.creation_flags(CREATE_NEW_CONSOLE);
    }
    command
}

pub fn start(folder: &GameFolder, script: Script, port: u16, profile: &str) -> Result<()> {
    if is_network_path(folder.root()) {
        return Err(Error::new(
            "The game folder is on a network share, and Windows will not run the scripts from there. Copy the game to a local drive and run the launcher from that copy.",
        ));
    }
    if profile != DEFAULT_PROFILE {
        profiles::validate_id(profile)?;
        if profiles::needs_copy(folder, profile)? {
            return Err(Error::new(format!(
                "Play profile \"{profile}\" once first. Its first start copies your Default settings, and the script starts the game without that step."
            )));
        }
    }
    let path = folder.root().join(script.file_name());
    fsguard::ensure_plain(folder.root(), &path)?;
    if !path.is_file() {
        return Err(Error::new(format!(
            "{} was not found beside the launcher. Extract the whole game package into this folder.",
            script.file_name()
        )));
    }
    script_command(folder, script, port, profile)
        .spawn()
        .map(drop)
        .map_err(|e| Error::io(format!("Cannot start {}", script.file_name()), e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn args(command: &Command) -> Vec<String> {
        command.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    fn env<'a>(command: &'a Command, name: &str) -> Option<Option<&'a OsStr>> {
        command.get_envs().find(|(k, _)| *k == OsStr::new(name)).map(|(_, v)| v)
    }

    #[test]
    fn online_script_runs_from_the_game_folder_with_a_fixed_name() {
        let folder = GameFolder::new("C:/game folder");
        let command = script_command(&folder, Script::Online, DEFAULT_PORT, DEFAULT_PROFILE);
        assert_eq!(args(&command), ["/d", "/c", r".\host-online.cmd"]);
        assert_eq!(command.get_current_dir(), Some(Path::new("C:/game folder")));
        assert!(Path::new(command.get_program()).ends_with("cmd.exe"));
    }

    #[test]
    fn manual_script_never_gets_a_port() {
        let folder = GameFolder::new("C:/game");
        let command = script_command(&folder, Script::Manual, 30200, DEFAULT_PROFILE);
        assert_eq!(args(&command), ["/d", "/c", r".\host-manual.cmd"]);
    }

    #[test]
    fn a_nondefault_port_is_passed_as_a_number_only() {
        let folder = GameFolder::new("C:/game");
        let command = script_command(&folder, Script::Online, 30200, DEFAULT_PROFILE);
        assert_eq!(args(&command), ["/d", "/c", r".\host-online.cmd", "-Port", "30200"]);
    }

    #[test]
    fn a_named_profile_is_set_and_default_clears_it() {
        let folder = GameFolder::new("C:/game");
        let named = script_command(&folder, Script::Online, DEFAULT_PORT, "alpha");
        assert_eq!(env(&named, "REX_PROFILE"), Some(Some(OsStr::new("alpha"))));
        assert_eq!(env(&named, "REX_USER_DATA_ROOT"), Some(None));
        assert_eq!(args(&named), ["/d", "/c", r".\host-online.cmd"]);
        let default = script_command(&folder, Script::Online, DEFAULT_PORT, DEFAULT_PROFILE);
        assert_eq!(env(&default, "REX_PROFILE"), Some(None));
        assert_eq!(env(&default, "REX_USER_DATA_ROOT"), Some(None));
    }

    #[test]
    fn network_folders_are_recognised_and_refused() {
        for path in [r"\\server\share\game", r"\\?\UNC\server\share\game", r"\\?\unc\server\share\game"] {
            assert!(is_network_path(Path::new(path)), "{path}");
        }
        for path in [r"C:\game", r"\\?\C:\game", "C:/game", "relative"] {
            assert!(!is_network_path(Path::new(path)), "{path}");
        }
        let folder = GameFolder::new(r"\\server\share\game");
        let err = start(&folder, Script::Online, DEFAULT_PORT, DEFAULT_PROFILE).unwrap_err();
        assert!(err.to_string().contains("Copy the game to a local drive"));
    }

    #[test]
    fn a_profile_that_was_never_played_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let folder = GameFolder::new(dir.path());
        std::fs::write(dir.path().join("host-online.cmd"), "").unwrap();
        profiles::create(&folder, "alpha", true).unwrap();
        let err = start(&folder, Script::Online, DEFAULT_PORT, "alpha").unwrap_err();
        assert!(err.to_string().starts_with("Play profile \"alpha\" once first"));
    }

    #[test]
    fn a_missing_script_is_a_plain_error() {
        let dir = tempfile::tempdir().unwrap();
        let folder = GameFolder::new(dir.path());
        let err = start(&folder, Script::Online, DEFAULT_PORT, DEFAULT_PROFILE).unwrap_err();
        assert!(err.to_string().contains("host-online.cmd was not found"));
    }
}
