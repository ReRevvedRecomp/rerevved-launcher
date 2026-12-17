use crate::error::{Error, Result};
use crate::folder::GameFolder;
use crate::fsguard;
use crate::profiles::{self, DEFAULT_PROFILE};
use crate::process::GameState;
use crate::tomlfile::TomlFile;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Value as TomlValue};

const CONFIG_FILE: &str = "rerevved.toml";

type Choices<T> = &'static [(T, &'static str)];

#[derive(Clone, Copy)]
enum Kind {
    Bool { default: bool },
    Text { default: &'static str, choices: Choices<&'static str> },
    Int { default: i64, choices: Choices<i64> },
}

struct Spec {
    key: &'static str,
    label: &'static str,
    kind: Kind,
}

/// Values mirror the choices the game offers in F1, and it rejects others.
const SPECS: [Spec; 11] = [
    Spec {
        key: "fullscreen",
        label: "Fullscreen",
        kind: Kind::Bool { default: true },
    },
    Spec {
        key: "monitor",
        label: "Monitor",
        kind: Kind::Int {
            default: 0,
            choices: &[
                (0, "Default"),
                (1, "1"),
                (2, "2"),
                (3, "3"),
                (4, "4"),
                (5, "5"),
                (6, "6"),
                (7, "7"),
                (8, "8"),
                (9, "9"),
                (10, "10"),
                (11, "11"),
                (12, "12"),
                (13, "13"),
                (14, "14"),
                (15, "15"),
                (16, "16"),
            ],
        },
    },
    Spec {
        key: "window_size",
        label: "Window Size",
        kind: Kind::Text {
            default: "",
            choices: &[
                ("", "Default"),
                ("1280x720", "1280x720"),
                ("1600x900", "1600x900"),
                ("1920x1080", "1920x1080"),
                ("2560x1440", "2560x1440"),
                ("3840x2160", "3840x2160"),
                ("maximized", "Maximized"),
            ],
        },
    },
    Spec {
        key: "display_aspect",
        label: "Aspect Ratio",
        kind: Kind::Text {
            default: "original",
            choices: &[
                ("original", "16:9"),
                ("16:10", "16:10"),
                ("4:3", "4:3"),
                ("auto", "Ultrawide"),
                ("21:9", "21:9"),
                ("32:9", "32:9"),
            ],
        },
    },
    Spec {
        key: "resolution_scale",
        label: "Render Resolution",
        kind: Kind::Int {
            default: 1,
            choices: &[(0, "Auto"), (1, "1280x720"), (2, "2560x1440"), (3, "3840x2160")],
        },
    },
    Spec {
        key: "vsync",
        label: "VSync",
        kind: Kind::Bool { default: true },
    },
    Spec {
        key: "present_effect",
        label: "Upscaling",
        kind: Kind::Text {
            default: "bilinear",
            choices: &[
                ("bilinear", "Bilinear"),
                ("cas", "CAS"),
                ("fsr", "FSR"),
                ("fsr2", "FSR 2"),
                ("fsr3", "FSR 3"),
            ],
        },
    },
    Spec {
        key: "swap_post_effect",
        label: "Anti-Aliasing",
        kind: Kind::Text {
            default: "none",
            choices: &[("none", "Off"), ("fxaa", "FXAA"), ("fxaa_extreme", "FXAA (Extreme)")],
        },
    },
    Spec {
        key: "game_language",
        label: "Language",
        kind: Kind::Int {
            default: 1,
            choices: &[
                (1, "English"),
                (3, "Deutsch"),
                (4, "Fran\u{e7}ais"),
                (5, "Espa\u{f1}ol"),
                (6, "Italiano"),
            ],
        },
    },
    Spec {
        key: "button_icons",
        label: "Button Icons",
        kind: Kind::Text {
            default: "auto",
            choices: &[
                ("auto", "Auto"),
                ("xbox", "Xbox"),
                ("playstation", "PlayStation"),
                ("keyboard", "Keyboard"),
            ],
        },
    },
    Spec {
        key: "skip_intro_movie",
        label: "Skip Intro",
        kind: Kind::Bool { default: false },
    },
];

/// Keys the launcher edits in the config file and therefore never passes as arguments.
#[cfg(test)]
pub fn curated_keys() -> impl Iterator<Item = &'static str> {
    SPECS.iter().map(|spec| spec.key)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
    Text(String),
}

#[derive(Debug, Serialize)]
pub struct ChoiceView {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingView {
    pub key: &'static str,
    pub label: &'static str,
    pub choices: Vec<ChoiceView>,
    pub value: Value,
    pub default: Value,
    pub set_in_file: bool,
    pub editable: bool,
    pub note: Option<String>,
    pub raw: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub config_path: String,
    pub file_exists: bool,
    pub items: Vec<SettingView>,
}

/// The game refuses a user data or profile folder that is a junction or
/// symlink, so the launcher neither reads nor writes through one.
pub fn config_path(folder: &GameFolder, profile: &str) -> Result<PathBuf> {
    let mut path = folder.user_data();
    if profile != DEFAULT_PROFILE {
        profiles::validate_id(profile)?;
        path = path.join("profiles").join(profile);
    }
    let path = path.join(CONFIG_FILE);
    fsguard::ensure_plain(folder.root(), &path)?;
    Ok(path)
}

/// Names held as a table, an inline table or a dotted key. The game joins
/// nested names with `_`, so `window.size` is `window_size`.
pub(crate) fn nonplain_names(doc: &DocumentMut) -> BTreeSet<String> {
    fn visit_item(name: String, item: &Item, out: &mut BTreeSet<String>) {
        out.insert(name.clone());
        match item {
            Item::Table(table) => {
                for (key, child) in table.iter() {
                    visit_item(format!("{name}_{key}"), child, out);
                }
            }
            Item::Value(value) => visit_value(&name, value, out),
            _ => {}
        }
    }
    fn visit_value(name: &str, value: &TomlValue, out: &mut BTreeSet<String>) {
        if let TomlValue::InlineTable(table) = value {
            for (key, child) in table.iter() {
                let child_name = format!("{name}_{key}");
                out.insert(child_name.clone());
                visit_value(&child_name, child, out);
            }
        }
    }

    let mut names = BTreeSet::new();
    for (key, item) in doc.iter() {
        let plain = matches!(item, Item::Value(v) if !v.is_inline_table());
        if !plain {
            visit_item(key.to_string(), item, &mut names);
        }
    }
    names
}

fn nonplain_keys(doc: &DocumentMut) -> BTreeSet<&'static str> {
    let names = nonplain_names(doc);
    SPECS
        .iter()
        .map(|spec| spec.key)
        .filter(|key| names.contains(*key))
        .collect()
}

struct Lock {
    note: String,
    raw: Option<String>,
}

fn raw_text(value: &TomlValue) -> String {
    let mut bare = value.clone();
    bare.decor_mut().clear();
    bare.to_string()
}

fn is_offered(kind: Kind, value: &Value) -> bool {
    match (kind, value) {
        (Kind::Bool { .. }, Value::Bool(_)) => true,
        (Kind::Text { choices, .. }, Value::Text(text)) => choices.iter().any(|(v, _)| *v == text),
        (Kind::Int { choices, .. }, Value::Text(text)) => text
            .parse::<i64>()
            .is_ok_and(|n| choices.iter().any(|(v, _)| *v == n)),
        _ => false,
    }
}

/// Overwriting these could destroy intent the launcher cannot represent.
fn locks(doc: &DocumentMut) -> BTreeMap<&'static str, Lock> {
    let mut result = BTreeMap::new();
    for key in nonplain_keys(doc) {
        result.insert(
            key,
            Lock {
                note: "Written as a table or dotted key in the file.".to_string(),
                raw: None,
            },
        );
    }
    for spec in &SPECS {
        let Some(value) = doc.get(spec.key).and_then(Item::as_value) else {
            continue;
        };
        if result.contains_key(spec.key) {
            continue;
        }
        let problem = match stored_value(spec.kind, doc.get(spec.key)) {
            None => Some("The value has the wrong type."),
            Some(stored) if !is_offered(spec.kind, &stored) => {
                Some("The value is not one the game offers.")
            }
            Some(_) => None,
        };
        if let Some(problem) = problem {
            result.insert(
                spec.key,
                Lock { note: problem.to_string(), raw: Some(raw_text(value)) },
            );
        }
    }
    result
}

fn default_value(kind: Kind) -> Value {
    match kind {
        Kind::Bool { default } => Value::Bool(default),
        Kind::Text { default, .. } => Value::Text(default.to_string()),
        Kind::Int { default, .. } => Value::Text(default.to_string()),
    }
}

fn choice_views(kind: Kind) -> Vec<ChoiceView> {
    match kind {
        Kind::Bool { .. } => Vec::new(),
        Kind::Text { choices, .. } => choices
            .iter()
            .map(|(v, l)| ChoiceView { value: v.to_string(), label: l.to_string() })
            .collect(),
        Kind::Int { choices, .. } => choices
            .iter()
            .map(|(v, l)| ChoiceView { value: v.to_string(), label: l.to_string() })
            .collect(),
    }
}

fn stored_value(kind: Kind, item: Option<&Item>) -> Option<Value> {
    let value = item?.as_value()?;
    match kind {
        Kind::Bool { .. } => value.as_bool().map(Value::Bool),
        Kind::Text { .. } => value.as_str().map(|s| Value::Text(s.to_string())),
        Kind::Int { .. } => value.as_integer().map(|n| Value::Text(n.to_string())),
    }
}

pub fn read(path: &Path) -> Result<SettingsView> {
    let doc = TomlFile::load(path)?.doc;
    let locked = locks(&doc);
    let items = SPECS
        .iter()
        .map(|spec| {
            let lock = locked.get(spec.key);
            let stored = if lock.is_some() {
                None
            } else {
                stored_value(spec.kind, doc.get(spec.key))
            };
            SettingView {
                key: spec.key,
                label: spec.label,
                choices: choice_views(spec.kind),
                set_in_file: stored.is_some(),
                value: stored.unwrap_or_else(|| default_value(spec.kind)),
                default: default_value(spec.kind),
                editable: lock.is_none(),
                note: lock.map(|l| l.note.clone()),
                raw: lock.and_then(|l| l.raw.clone()),
            }
        })
        .collect();
    Ok(SettingsView {
        config_path: path.display().to_string(),
        file_exists: path.is_file(),
        items,
    })
}

fn toml_value(spec: &Spec, update: &Value) -> Result<toml_edit::Value> {
    let invalid = || Error::new(format!("{} cannot be set to that value.", spec.label));
    match (spec.kind, update) {
        (Kind::Bool { .. }, Value::Bool(b)) => Ok((*b).into()),
        (Kind::Text { choices, .. }, Value::Text(text)) => choices
            .iter()
            .find(|(v, _)| *v == text.as_str())
            .map(|(v, _)| (*v).into())
            .ok_or_else(invalid),
        (Kind::Int { choices, .. }, Value::Text(text)) => text
            .parse::<i64>()
            .ok()
            .filter(|n| choices.iter().any(|(v, _)| v == n))
            .map(Into::into)
            .ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

/// Replaces a value in place so the key keeps its position and trailing comment.
fn assign(doc: &mut DocumentMut, key: &str, mut new_value: toml_edit::Value) {
    if let Some(existing) = doc.get_mut(key).and_then(Item::as_value_mut) {
        *new_value.decor_mut() = existing.decor().clone();
        *existing = new_value;
    } else {
        doc[key] = Item::Value(new_value);
    }
}

fn ensure_closed(game: GameState) -> Result<()> {
    match game {
        GameState::Running => Err(Error::new(
            "ReRevved is running. Close it before saving settings. They apply on the next launch.",
        )),
        GameState::Unknown => Err(Error::new(
            "Cannot tell whether ReRevved is running, so settings are not saved. Close the game and try again.",
        )),
        GameState::Stopped => Ok(()),
    }
}

/// Writes only the given settings. Nothing is written unless every update is
/// valid and editable, and a missing file is created only when there is an
/// update to store.
pub fn save(path: &Path, updates: &BTreeMap<String, Value>, game: GameState) -> Result<()> {
    ensure_closed(game)?;
    if updates.is_empty() {
        return Ok(());
    }
    let mut changes = Vec::new();
    for (key, update) in updates {
        let spec = SPECS
            .iter()
            .find(|spec| spec.key == key)
            .ok_or_else(|| Error::new(format!("\"{key}\" is not a launcher setting.")))?;
        changes.push((spec.key, toml_value(spec, update)?));
    }
    let mut file = TomlFile::load(path)?;
    let locked = locks(&file.doc);
    if let Some((key, _)) = changes.iter().find(|(key, _)| locked.contains_key(key)) {
        let lock = &locked[key];
        let current = lock.raw.as_ref().map(|r| format!(" It is {r}.")).unwrap_or_default();
        return Err(Error::new(format!(
            "\"{key}\" was left unchanged. {}{current} The launcher will not overwrite it. Edit {} by hand.",
            lock.note,
            path.display()
        )));
    }
    for (key, new_value) in changes {
        assign(&mut file.doc, key, new_value);
    }
    file.store(path)
}

const INVITE_KEY: &str = "system_link_invite";
const LAN_KEY: &str = "system_link_lan_enabled";
const SERVER_KEY: &str = "system_link_server_address";

/// The game ignores the code while Direct LAN is on or a server address is set,
/// so those cases are refused before writing.
pub fn set_friends_code(path: &Path, code: &str, game: GameState) -> Result<()> {
    ensure_closed(game)?;
    let mut file = TomlFile::load(path)?;
    let doc = &file.doc;
    let nonplain = nonplain_names(doc);
    for key in [INVITE_KEY, LAN_KEY, SERVER_KEY] {
        if nonplain.contains(key) {
            return Err(Error::new(format!(
                "\"{key}\" is set as a table or dotted key in {}. The launcher will not change it. Edit that file by hand.",
                path.display()
            )));
        }
    }
    let plain = |key: &str| doc.get(key).and_then(Item::as_value);
    if plain(LAN_KEY).and_then(TomlValue::as_bool) == Some(true) {
        return Err(Error::new("Turn off Direct LAN in F1 > Online first."));
    }
    if plain(SERVER_KEY)
        .and_then(TomlValue::as_str)
        .is_some_and(|address| !address.is_empty())
    {
        return Err(Error::new("Clear the server address in F1 > Online first."));
    }
    if plain(INVITE_KEY).is_some_and(|existing| existing.as_str().is_none()) {
        return Err(Error::new(format!(
            "\"{INVITE_KEY}\" in {} is not text. The launcher will not overwrite it. Edit that file by hand.",
            path.display()
        )));
    }
    assign(&mut file.doc, INVITE_KEY, code.into());
    file.store(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const SAMPLE: &str = "# ReRevved settings\n\
fullscreen = true # keep me\n\
\n\
# window block\n\
window_size = \"1280x720\"\n\
mystery_future_key = [1, 2, 3]\n\
skip_intro_movie = false\n\
\n\
[log.levels]\n\
krnl = \"debug\"\n";

    fn one(key: &str, value: Value) -> BTreeMap<String, Value> {
        BTreeMap::from([(key.to_string(), value)])
    }

    fn text(s: &str) -> Value {
        Value::Text(s.to_string())
    }

    fn temp_config(body: Option<&str>) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("userdata").join("rerevved.toml");
        if let Some(body) = body {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, body).unwrap();
        }
        (dir, path)
    }

    #[test]
    fn round_trip_keeps_comments_order_and_unknown_keys() {
        let (_dir, path) = temp_config(Some(SAMPLE));
        save(&path, &one("fullscreen", Value::Bool(false)), GameState::Stopped).unwrap();
        save(&path, &one("window_size", text("1920x1080")), GameState::Stopped).unwrap();
        let expected = SAMPLE
            .replace("fullscreen = true", "fullscreen = false")
            .replace("\"1280x720\"", "\"1920x1080\"");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }

    #[test]
    fn untouched_file_is_byte_identical_after_noop_save() {
        let (_dir, path) = temp_config(Some(SAMPLE));
        save(&path, &BTreeMap::new(), GameState::Stopped).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), SAMPLE);
    }

    #[test]
    fn new_keys_are_added_before_tables_and_keep_the_rest() {
        let (_dir, path) = temp_config(Some(SAMPLE));
        save(&path, &one("button_icons", text("keyboard")), GameState::Stopped).unwrap();
        let out = fs::read_to_string(&path).unwrap();
        let doc: DocumentMut = out.parse().unwrap();
        assert_eq!(doc["button_icons"].as_str(), Some("keyboard"));
        assert!(out.find("button_icons").unwrap() < out.find("[log.levels]").unwrap());
        assert!(out.contains("# ReRevved settings\n"));
        assert!(out.contains("mystery_future_key = [1, 2, 3]"));
        assert!(out.ends_with("krnl = \"debug\"\n"));
    }

    #[test]
    fn each_curated_setting_writes_the_right_key_and_type() {
        let cases: [(&str, Value, &str); 11] = [
            ("fullscreen", Value::Bool(false), "fullscreen = false"),
            ("window_size", text("maximized"), "window_size = \"maximized\""),
            ("monitor", text("2"), "monitor = 2"),
            ("display_aspect", text("auto"), "display_aspect = \"auto\""),
            ("resolution_scale", text("0"), "resolution_scale = 0"),
            ("vsync", Value::Bool(false), "vsync = false"),
            ("present_effect", text("fsr2"), "present_effect = \"fsr2\""),
            ("swap_post_effect", text("fxaa_extreme"), "swap_post_effect = \"fxaa_extreme\""),
            ("game_language", text("4"), "game_language = 4"),
            ("button_icons", text("playstation"), "button_icons = \"playstation\""),
            ("skip_intro_movie", Value::Bool(true), "skip_intro_movie = true"),
        ];
        assert_eq!(cases.len(), curated_keys().count());
        for (key, value, line) in cases {
            let (_dir, path) = temp_config(None);
            save(&path, &one(key, value), GameState::Stopped).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), format!("{line}\n"), "{key}");
        }
    }

    #[test]
    fn written_values_read_back() {
        let (_dir, path) = temp_config(None);
        let updates = BTreeMap::from([
            ("monitor".to_string(), text("3")),
            ("game_language".to_string(), text("6")),
            ("fullscreen".to_string(), Value::Bool(false)),
        ]);
        save(&path, &updates, GameState::Stopped).unwrap();
        let view = read(&path).unwrap();
        let get = |key: &str| view.items.iter().find(|i| i.key == key).unwrap();
        assert_eq!(get("monitor").value, text("3"));
        assert_eq!(get("game_language").value, text("6"));
        assert_eq!(get("fullscreen").value, Value::Bool(false));
        assert!(get("fullscreen").set_in_file);
        assert!(!get("window_size").set_in_file);
        assert_eq!(get("window_size").value, text(""));
    }

    #[test]
    fn invalid_updates_are_refused_without_writing() {
        let (_dir, path) = temp_config(Some(SAMPLE));
        let bad = [
            ("fullscreen", text("yes")),
            ("window_size", text("800x600")),
            ("monitor", text("17")),
            ("monitor", text("two")),
            ("game_language", text("2")),
            ("button_icons", Value::Bool(true)),
            ("log_level", text("trace")),
            ("game_data_root", text("D:/x")),
        ];
        for (key, value) in bad {
            let mixed = BTreeMap::from([
                ("skip_intro_movie".to_string(), Value::Bool(true)),
                (key.to_string(), value),
            ]);
            assert!(save(&path, &mixed, GameState::Stopped).is_err(), "{key}");
            assert_eq!(fs::read_to_string(&path).unwrap(), SAMPLE, "{key}");
        }
    }

    #[test]
    fn refused_while_game_runs() {
        let (_dir, path) = temp_config(Some(SAMPLE));
        let err = save(&path, &one("fullscreen", Value::Bool(false)), GameState::Running).unwrap_err();
        assert!(err.to_string().contains("is running"));
        let err = save(&path, &one("fullscreen", Value::Bool(false)), GameState::Unknown).unwrap_err();
        assert!(err.to_string().contains("Cannot tell"));
        assert_eq!(fs::read_to_string(&path).unwrap(), SAMPLE);
    }

    #[test]
    fn missing_file_is_created_only_on_save() {
        let (_dir, path) = temp_config(None);
        let view = read(&path).unwrap();
        assert!(!view.file_exists);
        assert!(!path.exists());
        assert!(view.items.iter().all(|i| !i.set_in_file && i.value == i.default));
        save(&path, &BTreeMap::new(), GameState::Stopped).unwrap();
        assert!(!path.exists());
        save(&path, &one("skip_intro_movie", Value::Bool(true)), GameState::Stopped).unwrap();
        assert!(path.is_file());
    }

    #[test]
    fn wrong_typed_or_unoffered_values_are_locked_with_their_raw_text() {
        let body = "fullscreen = \"false\" # hand edit\nwindow_size = \"1366x768\"\nmonitor = \"x\"\ngame_language = 2\nskip_intro_movie = true\n";
        let (_dir, path) = temp_config(Some(body));
        let view = read(&path).unwrap();
        let get = |key: &str| view.items.iter().find(|i| i.key == key).unwrap();
        for (key, raw) in [
            ("fullscreen", "\"false\""),
            ("window_size", "\"1366x768\""),
            ("monitor", "\"x\""),
            ("game_language", "2"),
        ] {
            let item = get(key);
            assert!(!item.editable, "{key}");
            assert!(!item.set_in_file, "{key}");
            assert_eq!(item.raw.as_deref(), Some(raw), "{key}");
            assert!(item.note.is_some(), "{key}");
        }
        let ok = get("skip_intro_movie");
        assert!(ok.editable && ok.set_in_file && ok.raw.is_none());

        let attempts = [
            ("fullscreen", Value::Bool(false)),
            ("window_size", text("maximized")),
            ("monitor", text("1")),
            ("game_language", text("1")),
        ];
        for (key, value) in attempts {
            let err = save(&path, &one(key, value), GameState::Stopped).unwrap_err();
            assert!(err.to_string().contains(key), "{key}: {err}");
            assert_eq!(fs::read_to_string(&path).unwrap(), body, "{key}");
        }
        save(&path, &one("skip_intro_movie", Value::Bool(false)), GameState::Stopped).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("skip_intro_movie = false"));
    }

    #[test]
    fn malformed_toml_is_an_error_and_is_not_overwritten() {
        let (_dir, path) = temp_config(Some("fullscreen = = oops\n"));
        assert!(read(&path).is_err());
        assert!(save(&path, &one("skip_intro_movie", Value::Bool(true)), GameState::Stopped).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "fullscreen = = oops\n");
    }

    #[test]
    fn config_path_follows_the_storage_profile_layout() {
        let folder = GameFolder::new("C:/game");
        let base = Path::new("C:/game").join("userdata");
        assert_eq!(config_path(&folder, "default").unwrap(), base.join("rerevved.toml"));
        assert_eq!(
            config_path(&folder, "alpha").unwrap(),
            base.join("profiles").join("alpha").join("rerevved.toml")
        );
        assert!(config_path(&folder, "../escape").is_err());
    }

    #[test]
    fn table_dotted_and_inline_forms_are_locked_and_never_modified() {
        let forms = [
            ("window.size = \"1920x1080\"
", "window_size"),
            ("[window]
size = \"1920x1080\"
", "window_size"),
            ("[fullscreen]
value = true
", "fullscreen"),
            ("display = { aspect = \"auto\" }
", "display_aspect"),
            ("skip = { intro = { movie = true } }
", "skip_intro_movie"),
            ("fullscreen = { on = true }
", "fullscreen"),
            ("window_size = \"maximized\"
window.size = \"1920x1080\"
", "window_size"),
        ];
        for (body, key) in forms {
            let (_dir, path) = temp_config(Some(body));
            let value = if key == "fullscreen" || key == "skip_intro_movie" {
                Value::Bool(true)
            } else if key == "window_size" {
                text("maximized")
            } else {
                text("auto")
            };
            let err = save(&path, &one(key, value), GameState::Stopped).unwrap_err();
            assert!(err.to_string().contains(key), "{body}: {err}");
            assert_eq!(fs::read_to_string(&path).unwrap(), body, "{body}");

            let view = read(&path).unwrap();
            let item = view.items.iter().find(|i| i.key == key).unwrap();
            assert!(!item.editable, "{body}");
            assert!(!item.set_in_file, "{body}");
            assert_eq!(item.value, item.default, "{body}");
        }
    }

    #[test]
    fn locked_key_blocks_the_whole_save_but_other_keys_stay_editable() {
        let body = "window.size = \"1920x1080\"
fullscreen = true
";
        let (_dir, path) = temp_config(Some(body));
        let mixed = BTreeMap::from([
            ("fullscreen".to_string(), Value::Bool(false)),
            ("window_size".to_string(), text("maximized")),
        ]);
        assert!(save(&path, &mixed, GameState::Stopped).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), body);
        assert!(read(&path).unwrap().items.iter().find(|i| i.key == "fullscreen").unwrap().editable);
        save(&path, &one("fullscreen", Value::Bool(false)), GameState::Stopped).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "window.size = \"1920x1080\"
fullscreen = false
"
        );
    }

    #[test]
    fn unrelated_tables_do_not_lock_anything() {
        let (_dir, path) = temp_config(Some(SAMPLE));
        assert!(read(&path).unwrap().items.iter().all(|i| i.editable));
    }

    #[test]
    fn bom_and_crlf_survive_a_save() {
        let (_dir, path) = temp_config(None);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "\u{feff}fullscreen = true # c\r\nother = 1\r\n").unwrap();
        save(&path, &one("fullscreen", Value::Bool(false)), GameState::Stopped).unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            "\u{feff}fullscreen = false # c\r\nother = 1\r\n".as_bytes()
        );
    }

    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");
    }

    #[cfg(windows)]
    #[test]
    fn junctions_anywhere_on_the_path_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        fs::create_dir_all(real.join("profiles").join("alpha")).unwrap();

        let folder_in = |name: &str| {
            let game = dir.path().join(name);
            fs::create_dir_all(&game).unwrap();
            (game.clone(), GameFolder::new(&game))
        };

        let (game, folder) = folder_in("g1");
        assert!(config_path(&folder, "default").is_ok());
        assert!(profiles::list(&folder).is_ok());
        junction(&game.join("userdata"), &real);
        assert!(config_path(&folder, "default").is_err());
        assert!(config_path(&folder, "alpha").is_err());
        // launcher.toml lives under userdata, so these refuse too.
        assert!(profiles::list(&folder).is_err());
        assert!(profiles::create(&folder, "beta", true).is_err());
        assert!(profiles::select(&folder, "default").is_err());
        assert!(!real.join("launcher.toml").exists());

        let (game, folder) = folder_in("g2");
        fs::create_dir_all(game.join("userdata")).unwrap();
        junction(&game.join("userdata").join("profiles"), &real.join("profiles"));
        assert!(config_path(&folder, "alpha").is_err());
        assert!(config_path(&folder, "default").is_ok());
        assert!(profiles::list(&folder).is_err());

        let (game, folder) = folder_in("g3");
        fs::create_dir_all(game.join("userdata").join("profiles")).unwrap();
        junction(&game.join("userdata").join("profiles").join("alpha"), &real);
        assert!(config_path(&folder, "alpha").is_err());
        assert!(config_path(&folder, "default").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_anywhere_on_the_path_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        let game = dir.path().join("game");
        fs::create_dir_all(real.join("profiles").join("alpha")).unwrap();
        fs::create_dir(&game).unwrap();
        std::os::unix::fs::symlink(&real, game.join("userdata")).unwrap();
        let folder = GameFolder::new(&game);
        assert!(config_path(&folder, "default").is_err());
        assert!(config_path(&folder, "alpha").is_err());
        assert!(profiles::list(&folder).is_err());
        assert!(profiles::create(&folder, "beta", true).is_err());

        let game = dir.path().join("game2");
        fs::create_dir_all(game.join("userdata")).unwrap();
        std::os::unix::fs::symlink(
            real.join("profiles"),
            game.join("userdata").join("profiles"),
        )
        .unwrap();
        let folder = GameFolder::new(&game);
        assert!(config_path(&folder, "alpha").is_err());
        assert!(profiles::list(&folder).is_err());
    }

    #[test]
    fn friends_code_round_trip_keeps_comments_and_other_keys() {
        let body = "# mine\nfullscreen = true\nsystem_link_invite = \"RXR1-old\" # old code\nsystem_link_lan_enabled = false\nsystem_link_server_address = \"\"\n\n[log.levels]\nkrnl = \"debug\"\n";
        let (_dir, path) = temp_config(Some(body));
        set_friends_code(&path, "RXR1-new-code", GameState::Stopped).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            body.replace("\"RXR1-old\"", "\"RXR1-new-code\"")
        );
    }

    #[test]
    fn friends_code_is_added_to_a_new_or_bare_file_with_bom_and_crlf_kept() {
        let (_dir, path) = temp_config(None);
        set_friends_code(&path, "RXR1-abc", GameState::Stopped).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "system_link_invite = \"RXR1-abc\"\n");

        fs::write(&path, "\u{feff}a = 1\r\n").unwrap();
        set_friends_code(&path, "RXR1-def", GameState::Stopped).unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            "\u{feff}a = 1\r\nsystem_link_invite = \"RXR1-def\"\r\n".as_bytes()
        );
    }

    #[test]
    fn friends_code_is_refused_while_the_game_runs_or_is_unknown() {
        let (_dir, path) = temp_config(Some(SAMPLE));
        for game in [GameState::Running, GameState::Unknown] {
            assert!(set_friends_code(&path, "RXR1-abc", game).is_err());
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), SAMPLE);
    }

    #[test]
    fn friends_code_is_refused_for_lan_server_and_odd_forms_without_touching_the_file() {
        let cases = [
            ("system_link_lan_enabled = true\n", "Turn off Direct LAN in F1 > Online first."),
            (
                "system_link_server_address = \"play.example.org:30100\"\n",
                "Clear the server address in F1 > Online first.",
            ),
            ("system_link.lan_enabled = false\n", "system_link_lan_enabled"),
            ("[system_link_invite]\nx = 1\n", "system_link_invite"),
            ("system_link_invite = 5\n", "system_link_invite"),
        ];
        for (body, message) in cases {
            let (_dir, path) = temp_config(Some(body));
            let err = set_friends_code(&path, "RXR1-abc", GameState::Stopped).unwrap_err();
            assert!(err.to_string().contains(message), "{body}: {err}");
            assert_eq!(fs::read_to_string(&path).unwrap(), body, "{body}");
        }
    }
}
