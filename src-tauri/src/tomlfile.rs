use crate::error::{Error, Result};
use std::fs;
use std::io::Write;
use std::path::Path;
use toml_edit::DocumentMut;

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// A TOML document plus the file conventions to write back: a UTF-8 BOM and
/// CRLF line endings are kept when the original had them.
pub struct TomlFile {
    pub doc: DocumentMut,
    bom: bool,
    crlf: bool,
}

impl TomlFile {
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(TomlFile { doc: DocumentMut::new(), bom: false, crlf: false })
            }
            Err(e) => return Err(Error::io(format!("Cannot read {}", path.display()), e)),
        };
        let bom = bytes.starts_with(BOM);
        let body = if bom { &bytes[BOM.len()..] } else { &bytes[..] };
        let text = std::str::from_utf8(body)
            .map_err(|_| Error::new(format!("{} is not valid UTF-8 text", path.display())))?;
        let doc = text
            .parse::<DocumentMut>()
            .map_err(|e| Error::new(format!("{} is not valid TOML: {e}", path.display())))?;
        Ok(TomlFile { doc, bom, crlf: text.contains("\r\n") })
    }

    fn render(&self) -> Vec<u8> {
        let mut text = self.doc.to_string();
        if self.crlf {
            text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        }
        let mut bytes = Vec::with_capacity(text.len() + BOM.len());
        if self.bom {
            bytes.extend_from_slice(BOM);
        }
        bytes.extend_from_slice(text.as_bytes());
        bytes
    }

    pub fn store(&self, path: &Path) -> Result<()> {
        let parent = path
            .parent()
            .ok_or_else(|| Error::new(format!("{} has no parent folder", path.display())))?;
        fs::create_dir_all(parent)
            .map_err(|e| Error::io(format!("Cannot create {}", parent.display()), e))?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)
            .map_err(|e| Error::io(format!("Cannot write in {}", parent.display()), e))?;
        temp.write_all(&self.render())
            .and_then(|()| temp.flush())
            .map_err(|e| Error::io(format!("Cannot write {}", path.display()), e))?;
        temp.persist(path)
            .map_err(|e| Error::io(format!("Cannot replace {}", path.display()), e.error))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use toml_edit::value;

    #[test]
    fn keeps_bom_and_crlf() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.toml");
        fs::write(&path, b"\xEF\xBB\xBF# note\r\nkeep = 1\r\n\r\n[t]\r\nx = 2\r\n").unwrap();
        let mut file = TomlFile::load(&path).unwrap();
        file.doc["added"] = value("v");
        file.doc["keep"] = value(5);
        file.store(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(bytes.starts_with(BOM));
        let text = String::from_utf8(bytes[BOM.len()..].to_vec()).unwrap();
        assert_eq!(text, "# note\r\nkeep = 5\r\nadded = \"v\"\r\n\r\n[t]\r\nx = 2\r\n");
    }

    #[test]
    fn plain_lf_files_stay_lf_without_bom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.toml");
        fs::write(&path, "a = 1\n").unwrap();
        let mut file = TomlFile::load(&path).unwrap();
        file.doc["b"] = value(2);
        file.store(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"a = 1\nb = 2\n");
    }

    #[test]
    fn new_files_are_created_with_parents_and_leave_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x").join("y").join("a.toml");
        let mut file = TomlFile::load(&path).unwrap();
        assert!(!path.exists());
        file.doc["a"] = value(1);
        file.store(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "a = 1\n");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn invalid_utf8_and_invalid_toml_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.toml");
        fs::write(&path, b"a = \"\xFF\"").unwrap();
        assert!(TomlFile::load(&path).is_err());
        fs::write(&path, "a = = 1").unwrap();
        assert!(TomlFile::load(&path).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn store_replaces_a_symlink_without_writing_through_it() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.toml");
        let path = dir.path().join("a.toml");
        fs::write(&real, "keep = 1\n").unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();

        let mut file = TomlFile::load(&path).unwrap();
        file.doc["keep"] = value(2);
        file.store(&path).unwrap();

        assert_eq!(fs::read_to_string(&real).unwrap(), "keep = 1\n");
        assert_eq!(fs::read_to_string(&path).unwrap(), "keep = 2\n");
        assert!(!fs::symlink_metadata(&path).unwrap().file_type().is_symlink());
    }
}
