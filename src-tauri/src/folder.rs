use crate::error::{Error, Result};
use crate::fsguard;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};

#[cfg(windows)]
pub const GAME_EXE: &str = "rerevved.exe";
#[cfg(not(windows))]
pub const GAME_EXE: &str = "rerevved";
pub const RELEASE_MANIFEST: &str = "rerevved-release.json";

#[derive(Debug, Clone)]
pub struct GameFolder {
    root: PathBuf,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FolderInfo {
    pub path: String,
    pub game_present: bool,
    pub version: Option<String>,
    pub manifest_problem: Option<String>,
}

#[derive(Deserialize)]
struct ReleaseManifest {
    schema: Option<u32>,
    version: Option<String>,
}

impl GameFolder {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        GameFolder { root: root.into() }
    }

    pub fn from_current_exe() -> Result<Self> {
        // On Linux /proc/self/exe follows the running launcher into the
        // backup directory when an update replaces it. Keep the launch path.
        static EXE: std::sync::LazyLock<std::io::Result<PathBuf>> =
            std::sync::LazyLock::new(std::env::current_exe);
        let exe = EXE.as_deref()
            .map_err(|e| Error::new(format!("Cannot locate the launcher executable: {e}")))?;
        let root = exe
            .parent()
            .ok_or_else(|| Error::new("The launcher executable has no parent folder"))?;
        Ok(Self::new(root))
    }

    /// The desktop notification plugin can miss simultaneous launches and
    /// separate D-Bus sessions. Only one process may recover a given journal.
    #[cfg(unix)]
    pub fn lock_installation(&self) -> Result<fs::File> {
        let dir = fs::File::open(self.root())
            .map_err(|e| Error::io("Cannot open the game folder", e))?;
        dir.try_lock().map_err(|e| {
            Error::new(format!("Cannot lock the game folder. Close other launchers and try again. {e}"))
        })?;
        Ok(dir)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn game_exe(&self) -> PathBuf {
        self.root.join(GAME_EXE)
    }

    pub fn user_data(&self) -> PathBuf {
        self.root.join("userdata")
    }

    pub fn launcher_config(&self) -> PathBuf {
        self.user_data().join("launcher.toml")
    }

    /// Paths relative to a drive (`C:content`) or to the root (`\content`)
    /// depend on the working directory, so they are refused.
    pub fn resolve(&self, path: &str) -> Result<PathBuf> {
        let path = Path::new(path);
        if path.is_absolute() {
            return Ok(path.to_path_buf());
        }
        let has_prefix = matches!(path.components().next(), Some(Component::Prefix(_)));
        if path.has_root() || has_prefix {
            return Err(Error::new(format!(
                "\"{}\" is not a complete path. Use a full path such as D:\\Games\\CivRev, or a folder name relative to the game folder.",
                path.display()
            )));
        }
        Ok(self.root.join(path))
    }

    pub fn info(&self) -> FolderInfo {
        let (version, manifest_problem) = self.read_version();
        FolderInfo {
            path: self.root.display().to_string(),
            game_present: self.game_exe_is_plain_file(),
            version,
            manifest_problem,
        }
    }

    pub fn game_exe_is_plain_file(&self) -> bool {
        match fs::symlink_metadata(self.game_exe()) {
            Ok(meta) => meta.is_file() && !fsguard::is_link(&meta),
            Err(_) => false,
        }
    }

    fn read_version(&self) -> (Option<String>, Option<String>) {
        let path = self.root.join(RELEASE_MANIFEST);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (None, None),
            Err(e) => return (None, Some(format!("Cannot read {RELEASE_MANIFEST}: {e}"))),
        };
        let manifest: ReleaseManifest = match serde_json::from_str(&text) {
            Ok(manifest) => manifest,
            Err(e) => return (None, Some(format!("{RELEASE_MANIFEST} is not valid: {e}"))),
        };
        match (manifest.schema, manifest.version) {
            (Some(1), Some(version)) if !version.trim().is_empty() => {
                (Some(version.trim().to_string()), None)
            }
            (Some(1), _) => (None, Some(format!("{RELEASE_MANIFEST} has no version"))),
            (Some(n), _) => (
                None,
                Some(format!("{RELEASE_MANIFEST} uses unsupported schema {n}")),
            ),
            (None, _) => (None, Some(format!("{RELEASE_MANIFEST} has no schema"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_with(files: &[(&str, &str)]) -> (tempfile::TempDir, GameFolder) {
        let dir = tempfile::tempdir().unwrap();
        for (name, body) in files {
            fs::write(dir.path().join(name), body).unwrap();
        }
        let folder = GameFolder::new(dir.path());
        (dir, folder)
    }

    #[test]
    fn exe_and_manifest_present() {
        let (_dir, folder) = folder_with(&[
            (GAME_EXE, ""),
            (
                RELEASE_MANIFEST,
                r#"{"schema":1,"version":"0.5.2","platform":"windows-x64","files":[]}"#,
            ),
        ]);
        let info = folder.info();
        assert!(info.game_present);
        assert_eq!(info.version.as_deref(), Some("0.5.2"));
        assert_eq!(info.manifest_problem, None);
    }

    #[test]
    fn absent_manifest_is_unknown_version_not_an_error() {
        let (_dir, folder) = folder_with(&[(GAME_EXE, "")]);
        let info = folder.info();
        assert!(info.game_present);
        assert_eq!(info.version, None);
        assert_eq!(info.manifest_problem, None);
    }

    #[cfg(unix)]
    #[test]
    fn installation_lock_excludes_a_second_writer_until_exit() {
        let (dir, folder) = folder_with(&[]);
        let guard = folder.lock_installation().unwrap();
        let other = GameFolder::new(dir.path());
        assert!(other.lock_installation().is_err());
        drop(guard);
        assert!(other.lock_installation().is_ok());
    }

    #[test]
    fn missing_exe_is_reported() {
        let (_dir, folder) = folder_with(&[]);
        assert!(!folder.info().game_present);
    }

    #[test]
    fn exe_must_be_a_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(GAME_EXE)).unwrap();
        assert!(!GameFolder::new(dir.path()).info().game_present);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_exe_is_not_a_game_install() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        fs::write(&real, "").unwrap();
        std::os::unix::fs::symlink(&real, dir.path().join(GAME_EXE)).unwrap();
        assert!(!GameFolder::new(dir.path()).info().game_present);
    }

    #[test]
    fn bad_manifests_give_unknown_version_and_a_problem() {
        for body in [
            "not json",
            r#"{"version":"1.0.0"}"#,
            r#"{"schema":2,"version":"1.0.0"}"#,
            r#"{"schema":1}"#,
            r#"{"schema":1,"version":"  "}"#,
        ] {
            let (_dir, folder) = folder_with(&[(GAME_EXE, ""), (RELEASE_MANIFEST, body)]);
            let info = folder.info();
            assert_eq!(info.version, None, "{body}");
            assert!(info.manifest_problem.is_some(), "{body}");
        }
    }

    #[test]
    fn relative_paths_resolve_against_the_game_folder() {
        let dir = tempfile::tempdir().unwrap();
        let folder = GameFolder::new(dir.path());
        assert_eq!(folder.resolve("content").unwrap(), dir.path().join("content"));
        assert_eq!(
            folder.resolve("sub/inner").unwrap(),
            dir.path().join("sub").join("inner")
        );
        let absolute = std::env::current_dir().unwrap();
        assert_eq!(folder.resolve(absolute.to_str().unwrap()).unwrap(), absolute);
    }

    #[cfg(windows)]
    #[test]
    fn drive_relative_and_root_relative_paths_are_refused() {
        let folder = GameFolder::new("C:/game");
        for path in ["C:content", "c:", r"\content", "/content", r"\"] {
            let err = folder.resolve(path).unwrap_err();
            assert!(err.to_string().contains("not a complete path"), "{path}");
        }
        assert_eq!(folder.resolve(r"C:\content").unwrap(), PathBuf::from(r"C:\content"));
        assert_eq!(
            folder.resolve(r"\\server\share\x").unwrap(),
            PathBuf::from(r"\\server\share\x")
        );
    }

    #[test]
    fn derived_paths() {
        let folder = GameFolder::new("C:/game");
        assert_eq!(folder.game_exe(), Path::new("C:/game").join(GAME_EXE));
        assert_eq!(
            folder.launcher_config(),
            Path::new("C:/game").join("userdata").join("launcher.toml")
        );
    }
}
