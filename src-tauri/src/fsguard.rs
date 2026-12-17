use crate::error::{Error, Result};
use std::path::{Component, Path};

pub(crate) fn is_link(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// The game rejects folders behind a junction or symlink, so the launcher does
/// not read or write through them either.
pub fn ensure_plain(root: &Path, target: &Path) -> Result<()> {
    match std::fs::symlink_metadata(root) {
        Ok(meta) if is_link(&meta) => {
            return Err(Error::new(format!(
                "{} is a junction or symbolic link. ReRevved does not accept that, so the launcher will not read or write through it.",
                root.display()
            )))
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(Error::io(format!("Cannot inspect {}", root.display()), e)),
    }
    let relative = target.strip_prefix(root).map_err(|_| {
        Error::new(format!("{} is outside the game folder.", target.display()))
    })?;
    if relative.components().any(|part| {
        matches!(part, Component::ParentDir | Component::RootDir | Component::Prefix(_))
    }) {
        return Err(Error::new(format!(
            "{} is outside the game folder.",
            target.display()
        )));
    }
    let mut current = root.to_path_buf();
    for part in relative.components() {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if is_link(&meta) => {
                return Err(Error::new(format!(
                    "{} is a junction or symbolic link. ReRevved does not accept that, so the launcher will not read or write through it.",
                    current.display()
                )))
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => {
                return Err(Error::io(
                    format!("Cannot inspect {}", current.display()),
                    e,
                ))
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_missing_paths_pass() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a")).unwrap();
        assert!(ensure_plain(dir.path(), &dir.path().join("a").join("b").join("c.toml")).is_ok());
        assert!(ensure_plain(dir.path(), dir.path()).is_ok());
    }

    #[test]
    fn target_outside_the_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        assert!(ensure_plain(dir.path(), other.path()).is_err());
        assert!(ensure_plain(dir.path(), &dir.path().join("..").join("outside")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_component_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("real")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("real"), dir.path().join("link")).unwrap();
        assert!(ensure_plain(dir.path(), &dir.path().join("link").join("x")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        let link = dir.path().join("link");
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(ensure_plain(&link, &link.join("userdata")).is_err());
    }
}
