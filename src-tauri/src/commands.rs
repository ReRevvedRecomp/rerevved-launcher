use crate::busy::Busy;
use crate::error::Error;
use crate::folder::{FolderInfo, GameFolder, GAME_EXE};
use crate::launch::{self, Invite, LaunchRequest};
use crate::process::{self, GameState};
use crate::profiles::{self, ProfileList};
use crate::settings::{self, SettingsView, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Longest an update check started by the launcher itself can hold `Busy`.
pub(crate) const PLAYER_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

pub(crate) type CommandResult<T> = std::result::Result<T, String>;

pub(crate) fn folder() -> CommandResult<GameFolder> {
    GameFolder::from_current_exe().map_err(|e| e.to_string())
}

pub(crate) fn text(e: Error) -> String {
    e.to_string()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    folder: FolderInfo,
    running: bool,
    running_unknown: bool,
    profiles: ProfileList,
    windows_tools: bool,
    native_rendering_available: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsState {
    running: bool,
    running_unknown: bool,
    profile: String,
    #[serde(flatten)]
    view: SettingsView,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchOptions {
    host: bool,
    invite_code: Option<String>,
    game_data_root: Option<String>,
    log_level: Option<String>,
    renderer: Option<String>,
    native_diagnostics: bool,
}

fn native_rendering_available(folder: &GameFolder) -> bool {
    cfg!(windows) && folder.root().join("native-shaders").join("pack.toml").is_file()
}

pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_state() -> CommandResult<State> {
    blocking(read_state).await
}

fn read_state() -> CommandResult<State> {
    let folder = folder()?;
    let game = process::game_state(&folder);
    Ok(State {
        folder: folder.info(),
        running: game == GameState::Running,
        running_unknown: game == GameState::Unknown,
        profiles: profiles::list(&folder).map_err(text)?,
        windows_tools: cfg!(windows),
        native_rendering_available: native_rendering_available(&folder),
    })
}

#[tauri::command]
pub async fn select_profile(id: String) -> CommandResult<ProfileList> {
    blocking(move || {
        let _busy = Busy::acquire_waiting(PLAYER_WAIT).map_err(text)?;
        let folder = folder()?;
        profiles::select(&folder, &id).map_err(text)?;
        profiles::list(&folder).map_err(text)
    })
    .await
}

#[tauri::command]
pub async fn create_profile(id: String, copy: bool) -> CommandResult<ProfileList> {
    blocking(move || {
        let _busy = Busy::acquire_waiting(PLAYER_WAIT).map_err(text)?;
        let folder = folder()?;
        profiles::create(&folder, id.trim(), copy).map_err(text)?;
        profiles::list(&folder).map_err(text)
    })
    .await
}

#[tauri::command]
pub async fn get_settings() -> CommandResult<SettingsState> {
    blocking(read_settings).await
}

fn read_settings() -> CommandResult<SettingsState> {
    let folder = folder()?;
    let profile = profiles::list(&folder).map_err(text)?.selected;
    profiles::ensure_copied(&folder, &profile).map_err(text)?;
    let path = settings::config_path(&folder, &profile).map_err(text)?;
    let game = process::game_state(&folder);
    Ok(SettingsState {
        running: game == GameState::Running,
        running_unknown: game == GameState::Unknown,
        view: settings::read(&path).map_err(text)?,
        profile,
    })
}

#[tauri::command]
pub async fn save_settings(
    profile: String,
    updates: BTreeMap<String, Value>,
) -> CommandResult<SettingsState> {
    blocking(move || {
        let _busy = Busy::acquire_waiting(PLAYER_WAIT).map_err(text)?;
        write_settings(profile, updates)
    })
    .await
}

fn write_settings(profile: String, updates: BTreeMap<String, Value>) -> CommandResult<SettingsState> {
    let folder = folder()?;
    let selected = profiles::list(&folder).map_err(text)?.selected;
    if profile != selected {
        return Err(
            "The selected profile changed since these settings were shown. Reopen Settings and try again."
                .to_string(),
        );
    }
    profiles::ensure_copied(&folder, &selected).map_err(text)?;
    let path = settings::config_path(&folder, &selected).map_err(text)?;
    settings::save(&path, &updates, process::game_state(&folder)).map_err(text)?;
    read_settings()
}

#[tauri::command]
pub async fn launch_game(app: tauri::AppHandle, options: LaunchOptions) -> CommandResult<()> {
    blocking(move || start_game(&app, options)).await
}

fn start_game(app: &tauri::AppHandle, options: LaunchOptions) -> CommandResult<()> {
    let _busy = Busy::acquire_waiting(PLAYER_WAIT).map_err(text)?;
    if let Some(reason) = crate::update::launch_blocked() {
        return Err(reason);
    }
    let folder = folder()?;
    if !folder.game_exe_is_plain_file() {
        return Err(format!("{GAME_EXE} was not found beside the launcher."));
    }
    if options.renderer.as_deref() == Some("native") && !native_rendering_available(&folder) {
        return Err(
            "Native Rendering requires the Windows game package with the native shader pack."
                .to_string(),
        );
    }
    match process::game_state(&folder) {
        GameState::Running => return Err("ReRevved is already running.".to_string()),
        GameState::Unknown => {
            return Err(
                "The launcher cannot tell whether ReRevved is already running. Close other copies of ReRevved, or start the game directly."
                    .to_string(),
            )
        }
        GameState::Stopped => {}
    }
    let root = match options
        .game_data_root
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => {
            let resolved = folder.resolve(raw).map_err(text)?;
            if !resolved.is_dir() {
                return Err(format!("The game folder \"{}\" does not exist.", resolved.display()));
            }
            Some(resolved.to_string_lossy().into_owned())
        }
        None => None,
    };
    let invite = options
        .invite_code
        .as_deref()
        .map(launch::classify_invite)
        .transpose()
        .map_err(text)?;
    let profile = profiles::list(&folder).map_err(text)?.selected;
    let copy_from_default = profiles::needs_copy(&folder, &profile).map_err(text)?;
    if copy_from_default && matches!(invite, Some(Invite::Friends(_))) {
        return Err(format!(
            "Play profile \"{profile}\" once first, then join with the Friends' Code. Its first start copies your Default settings and saves."
        ));
    }
    let request = LaunchRequest {
        profile: profile.clone(),
        host: options.host,
        invite: invite.clone(),
        copy_from_default,
        game_data_root: root,
        log_level: options.log_level,
        renderer: options.renderer,
        native_diagnostics: options.native_diagnostics,
    };
    let args = launch::build_args(&request).map_err(text)?;
    if let Some(Invite::Friends(code)) = &invite {
        let path = settings::config_path(&folder, &profile).map_err(text)?;
        settings::set_friends_code(&path, code, process::game_state(&folder)).map_err(text)?;
    }
    process::spawn_game(&folder, &args).map_err(text)?;
    app.exit(0);
    Ok(())
}
