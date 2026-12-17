use crate::busy::Busy;
use crate::commands::{blocking, folder, text, CommandResult};
use crate::folder::GameFolder;
#[cfg(windows)]
use crate::hostscript::{self, Script};
use crate::logs::{self, Exported, LastRun};
#[cfg(windows)]
use crate::probe::{self, NetworkCheck, REXGLUE_EXE};
use crate::process;
#[cfg(windows)]
use crate::process::GameState;
use crate::profiles;
use crate::settings;
use crate::tomlfile::TomlFile;
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogsView {
    last_run: Option<LastRun>,
    redacted: bool,
}

fn selected_profile(folder: &GameFolder) -> CommandResult<String> {
    Ok(profiles::list(folder).map_err(text)?.selected)
}

/// The probe and scripts use the game's online port, and the probe removes its
/// router mapping when it ends. Neither may start while this folder's game or
/// rexglue.exe might be running.
#[cfg(windows)]
fn require_idle(folder: &GameFolder, doing: &str) -> CommandResult<()> {
    let rexglue = folder.root().join(REXGLUE_EXE);
    // Judged by running processes alone: a rexglue.exe whose image cannot be
    // read counts as unknown even when this folder has no rexglue.exe.
    let server = process::program_state(REXGLUE_EXE, &rexglue);
    match (process::game_state(folder), server) {
        (GameState::Running, _) => Err(format!("ReRevved is running. Close it before {doing}.")),
        (_, GameState::Running) => Err(format!(
            "rexglue.exe from this folder is running, for example a hosting script's online server. Close its window before {doing}."
        )),
        (GameState::Unknown, _) | (_, GameState::Unknown) => Err(format!(
            "The launcher cannot tell whether ReRevved or its online server is running. Close other copies of ReRevved before {doing}."
        )),
        (GameState::Stopped, GameState::Stopped) => Ok(()),
    }
}

fn config_doc(folder: &GameFolder, profile: &str) -> CommandResult<Option<toml_edit::DocumentMut>> {
    let path = settings::config_path(folder, profile).map_err(text)?;
    Ok(TomlFile::load(&path).ok().map(|file| file.doc))
}

/// An unreadable settings file means the default port, as for the game.
#[cfg(windows)]
fn configured_port(folder: &GameFolder, profile: &str) -> CommandResult<u16> {
    Ok(config_doc(folder, profile)?
        .map_or(probe::DEFAULT_PORT, |doc| probe::port_from_config(&doc)))
}

#[cfg(windows)]
#[tauri::command]
pub async fn check_network() -> CommandResult<NetworkCheck> {
    blocking(|| {
        let _busy = Busy::acquire_waiting(crate::commands::PLAYER_WAIT).map_err(text)?;
        let folder = folder()?;
        require_idle(&folder, "checking the network")?;
        let port = configured_port(&folder, &selected_profile(&folder)?)?;
        Ok(probe::run(&folder, port))
    })
    .await
}

#[cfg(windows)]
#[tauri::command]
pub async fn host_with_script(app: tauri::AppHandle, manual: bool) -> CommandResult<()> {
    blocking(move || {
        let _busy = Busy::acquire_waiting(crate::commands::PLAYER_WAIT).map_err(text)?;
        let folder = folder()?;
        require_idle(&folder, "hosting with a script")?;
        let script = if manual { Script::Manual } else { Script::Online };
        let profile = selected_profile(&folder)?;
        let port = configured_port(&folder, &profile)?;
        hostscript::start(&folder, script, port, &profile).map_err(text)?;
        app.exit(0);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn export_logs() -> CommandResult<Exported> {
    blocking(|| {
        let _busy = Busy::acquire_waiting(crate::commands::PLAYER_WAIT).map_err(text)?;
        let folder = folder()?;
        logs::export(&folder, &selected_profile(&folder)?).map_err(text)
    })
    .await
}

#[tauri::command]
pub async fn get_last_run() -> CommandResult<LogsView> {
    blocking(|| {
        let folder = folder()?;
        let profile = selected_profile(&folder)?;
        // Anything the launcher cannot read counts as possibly not redacted.
        let doc = config_doc(&folder, &profile).ok().flatten();
        let redacted = logs::redaction_in_effect(
            std::env::var_os(logs::REDACT_ENV).as_deref(),
            doc.as_ref(),
        );
        let last_run =
            logs::last_run(&folder, &profile, process::game_state(&folder)).map_err(text)?;
        Ok(LogsView { last_run, redacted })
    })
    .await
}
