use crate::error::{Error, Result};
use crate::folder::GameFolder;
use crate::fsguard;
use crate::tomlfile::TomlFile;
use serde::Serialize;
use std::collections::BTreeSet;
use std::fs;
use toml_edit::{value, Array, Item};

pub const DEFAULT_PROFILE: &str = "default";

const MAX_LEN: usize = 32;
const DEVICE_NAMES: [&str; 4] = ["con", "prn", "aux", "nul"];

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ProfileList {
    /// The default profile is always implied.
    pub names: Vec<String>,
    pub selected: String,
}

fn is_device_name(id: &str) -> bool {
    if DEVICE_NAMES.contains(&id) {
        return true;
    }
    ["com", "lpt"].iter().any(|prefix| {
        id.strip_prefix(prefix)
            .is_some_and(|digit| matches!(digit.as_bytes(), [b'1'..=b'9']))
    })
}

/// Follows the storage profile contract in the ReRevved runtime docs.
pub fn validate_id(id: &str) -> Result<()> {
    if id.is_empty() || id.len() > MAX_LEN {
        return Err(Error::new("A profile name is 1 to 32 characters long."));
    }
    let mut chars = id.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest_ok = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if !first_ok || !rest_ok {
        return Err(Error::new(
            "Use lowercase letters and digits to start, then lowercase letters, digits, _ or -.",
        ));
    }
    if id == DEFAULT_PROFILE || is_device_name(id) {
        return Err(Error::new(format!("\"{id}\" is a reserved profile name.")));
    }
    Ok(())
}

/// Every read or write of `launcher.toml` and the profile folder listing goes
/// through here so a junctioned `userdata` is refused as the game refuses it.
fn guarded_config(folder: &GameFolder) -> Result<std::path::PathBuf> {
    let path = folder.launcher_config();
    fsguard::ensure_plain(folder.root(), &path)?;
    Ok(path)
}

const NAMES_KEY: &str = "profiles";
const COPY_KEY: &str = "copy_from_default";

fn string_list(doc: &toml_edit::DocumentMut, key: &str) -> Vec<String> {
    doc.get(key)
        .and_then(Item::as_array)
        .map(|array| {
            array
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn set_string_list(doc: &mut toml_edit::DocumentMut, key: &str, names: &[String]) {
    let mut array = Array::new();
    for name in names {
        array.push(name.as_str());
    }
    doc[key] = value(array);
}

fn remembered(folder: &GameFolder) -> Result<(Vec<String>, Option<String>)> {
    let doc = TomlFile::load(&guarded_config(folder)?)?.doc;
    let names = string_list(&doc, NAMES_KEY);
    let selected = doc
        .get("selected_profile")
        .and_then(Item::as_str)
        .map(str::to_string);
    Ok((names, selected))
}

/// A missing profiles folder is an empty list. Any other failure to read it or
/// an entry is an error rather than a silently shorter list.
fn on_disk(folder: &GameFolder) -> Result<Vec<String>> {
    let dir = folder.user_data().join("profiles");
    fsguard::ensure_plain(folder.root(), &dir)?;
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::io(format!("Cannot list {}", dir.display()), e)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(format!("Cannot list {}", dir.display()), e))?;
        let kind = entry
            .file_type()
            .map_err(|e| Error::io(format!("Cannot inspect {}", entry.path().display()), e))?;
        if kind.is_dir() {
            if let Ok(name) = entry.file_name().into_string() {
                names.push(name);
            }
        }
    }
    Ok(names)
}

pub fn list(folder: &GameFolder) -> Result<ProfileList> {
    let (created, selected) = remembered(folder)?;
    let names: BTreeSet<String> = created
        .into_iter()
        .chain(on_disk(folder)?)
        .filter(|name| validate_id(name).is_ok())
        .collect();
    let selected = selected
        .filter(|name| names.contains(name))
        .unwrap_or_else(|| DEFAULT_PROFILE.to_string());
    Ok(ProfileList {
        names: names.into_iter().collect(),
        selected,
    })
}

fn write_state(folder: &GameFolder, names: Option<&[String]>, selected: &str) -> Result<()> {
    let path = guarded_config(folder)?;
    let mut file = TomlFile::load(&path)?;
    if let Some(names) = names {
        set_string_list(&mut file.doc, NAMES_KEY, names);
    }
    file.doc["selected_profile"] = value(selected);
    file.store(&path)
}

pub fn select(folder: &GameFolder, id: &str) -> Result<()> {
    if id != DEFAULT_PROFILE {
        validate_id(id)?;
        if !list(folder)?.names.iter().any(|name| name == id) {
            return Err(Error::new(format!("Profile \"{id}\" does not exist.")));
        }
    }
    write_state(folder, None, id)
}

pub fn create(folder: &GameFolder, id: &str, copy: bool) -> Result<()> {
    validate_id(id)?;
    let existing = list(folder)?;
    if existing.names.iter().any(|name| name == id) {
        return Err(Error::new(format!("Profile \"{id}\" already exists.")));
    }
    let path = guarded_config(folder)?;
    let mut file = TomlFile::load(&path)?;
    let mut created = string_list(&file.doc, NAMES_KEY);
    created.push(id.to_string());
    set_string_list(&mut file.doc, NAMES_KEY, &created);
    let mut pending: Vec<String> =
        string_list(&file.doc, COPY_KEY).into_iter().filter(|name| name != id).collect();
    if copy {
        pending.push(id.to_string());
    }
    set_string_list(&mut file.doc, COPY_KEY, &pending);
    file.doc["selected_profile"] = value(id);
    file.store(&path)
}

/// True while a profile created with the copy option has no folder yet. The
/// SDK copies only into an absent profile and refuses to start otherwise, so
/// the flag is passed exactly then. A first start that fails before the copy
/// leaves the request in place for the next one.
pub fn needs_copy(folder: &GameFolder, id: &str) -> Result<bool> {
    if id == DEFAULT_PROFILE {
        return Ok(false);
    }
    validate_id(id)?;
    let doc = TomlFile::load(&guarded_config(folder)?)?.doc;
    if !string_list(&doc, COPY_KEY).iter().any(|name| name == id) {
        return Ok(false);
    }
    let dir = folder.user_data().join("profiles").join(id);
    fsguard::ensure_plain(folder.root(), &dir)?;
    match fs::symlink_metadata(&dir) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(Error::io(format!("Cannot inspect {}", dir.display()), e)),
    }
}

/// Refuses a settings write that would create the folder of a profile still
/// waiting to copy on its first launch, which would make the SDK skip the copy.
pub fn ensure_copied(folder: &GameFolder, id: &str) -> Result<()> {
    if needs_copy(folder, id)? {
        return Err(Error::new(format!(
            "Play profile \"{id}\" once first. Its first start copies your Default settings and saves."
        )));
    }
    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> (tempfile::TempDir, GameFolder) {
        let dir = tempfile::tempdir().unwrap();
        let folder = GameFolder::new(dir.path());
        (dir, folder)
    }

    // Rules: rerevved docs/rexglue-runtime.md "Storage profiles".
    #[test]
    fn accepts_names_the_title_accepts() {
        for id in [
            "a",
            "0",
            "alpha",
            "second",
            "p1",
            "a_b-c",
            "9lives",
            "x-",
            "abcdefghijklmnopqrstuvwxyz012345",
            "com10",
            "console",
            "com",
            "lpt",
        ] {
            assert!(validate_id(id).is_ok(), "{id}");
        }
    }

    #[test]
    fn rejects_names_the_title_rejects() {
        for id in [
            "",
            "Alpha",
            "ALPHA",
            "_a",
            "-a",
            "a b",
            "a.b",
            "a/b",
            "a\\b",
            "..",
            "a\"b",
            "caf\u{e9}",
            "abcdefghijklmnopqrstuvwxyz0123456",
            "default",
            "con",
            "prn",
            "aux",
            "nul",
            "com1",
            "com9",
            "lpt1",
            "lpt9",
        ] {
            assert!(validate_id(id).is_err(), "{id}");
        }
    }

    #[test]
    fn default_selected_when_nothing_exists() {
        let (_dir, folder) = folder();
        let list = list(&folder).unwrap();
        assert_eq!(list.names, Vec::<String>::new());
        assert_eq!(list.selected, "default");
        assert!(!folder.launcher_config().exists());
    }

    #[test]
    fn lists_valid_profile_folders_only() {
        let (_dir, folder) = folder();
        let profiles = folder.user_data().join("profiles");
        for name in ["beta", "alpha", "Bad Name", "default"] {
            fs::create_dir_all(profiles.join(name)).unwrap();
        }
        fs::write(profiles.join("stray-file"), "").unwrap();
        assert_eq!(list(&folder).unwrap().names, ["alpha", "beta"]);
    }

    #[test]
    fn unreadable_profiles_folder_is_an_error_not_an_empty_list() {
        let (_dir, folder) = folder();
        fs::create_dir_all(folder.user_data()).unwrap();
        fs::write(folder.user_data().join("profiles"), "not a folder").unwrap();
        assert!(list(&folder).is_err());
        assert!(create(&folder, "alpha", false).is_err());
        assert!(!folder.launcher_config().exists());
    }

    #[test]
    fn create_remembers_selects_and_survives_unknown_keys() {
        let (_dir, folder) = folder();
        create(&folder, "second", false).unwrap();
        let text = fs::read_to_string(folder.launcher_config()).unwrap();
        assert!(text.contains("selected_profile = \"second\""), "{text}");
        let state = list(&folder).unwrap();
        assert_eq!(state.names, ["second"]);
        assert_eq!(state.selected, "second");

        let mut with_extra = String::from("# kept\nfuture_key = 3\n");
        with_extra.push_str(&text);
        fs::write(folder.launcher_config(), with_extra).unwrap();
        select(&folder, "default").unwrap();
        let text = fs::read_to_string(folder.launcher_config()).unwrap();
        assert!(text.contains("# kept\nfuture_key = 3\n"), "{text}");
        assert_eq!(list(&folder).unwrap().selected, "default");
    }

    #[test]
    fn create_rejects_bad_and_duplicate_names() {
        let (_dir, folder) = folder();
        assert!(create(&folder, "Bad", false).is_err());
        assert!(create(&folder, "default", false).is_err());
        create(&folder, "one", false).unwrap();
        assert!(create(&folder, "one", false).is_err());
        fs::create_dir_all(folder.user_data().join("profiles").join("two")).unwrap();
        assert!(create(&folder, "two", false).is_err());
    }

    #[test]
    fn select_requires_an_existing_profile() {
        let (_dir, folder) = folder();
        assert!(select(&folder, "ghost").is_err());
        assert!(select(&folder, "../x").is_err());
        select(&folder, "default").unwrap();
    }

    #[test]
    fn copy_is_requested_only_until_the_profile_folder_exists() {
        let (_dir, folder) = folder();
        create(&folder, "copied", true).unwrap();
        create(&folder, "blank", false).unwrap();
        assert!(needs_copy(&folder, "copied").unwrap());
        assert!(!needs_copy(&folder, "blank").unwrap());
        assert!(!needs_copy(&folder, "default").unwrap());
        assert!(ensure_copied(&folder, "copied").is_err());
        ensure_copied(&folder, "blank").unwrap();

        fs::create_dir_all(folder.user_data().join("profiles").join("copied")).unwrap();
        assert!(!needs_copy(&folder, "copied").unwrap());
        ensure_copied(&folder, "copied").unwrap();
        assert_eq!(list(&folder).unwrap().names, ["blank", "copied"]);
    }

    #[test]
    fn stale_selection_falls_back_to_default() {
        let (_dir, folder) = folder();
        create(&folder, "gone", false).unwrap();
        fs::write(
            folder.launcher_config(),
            "selected_profile = \"vanished\"\nprofiles = []\n",
        )
        .unwrap();
        assert_eq!(list(&folder).unwrap().selected, "default");
    }
}
