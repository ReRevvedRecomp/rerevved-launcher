#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use tauri::Manager;

mod busy;
mod commands;
mod error;
mod folder;
mod fsguard;
#[cfg(windows)]
mod hostscript;
mod launch;
mod logs;
mod online_commands;
#[cfg(windows)]
mod probe;
mod process;
mod profiles;
mod settings;
mod tomlfile;
mod update;
mod update_commands;
mod window_commands;

fn focus_existing_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn main() {
    update_commands::wait_for_previous_instance();
    // The plugin that keeps one launcher running must be registered first.
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_existing_window(app);
        }))
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::select_profile,
            commands::create_profile,
            commands::get_settings,
            commands::save_settings,
            commands::launch_game,
            update_commands::update_status,
            update_commands::update_progress,
            update_commands::update_check,
            update_commands::update_apply,
            update_commands::update_revert,
            update_commands::update_verify,
            update_commands::update_repair,
            update_commands::open_release_notes,
            update_commands::restart_launcher,
            #[cfg(windows)]
            online_commands::check_network,
            #[cfg(windows)]
            online_commands::host_with_script,
            online_commands::export_logs,
            online_commands::get_last_run,
            window_commands::window_minimize,
            window_commands::window_close,
            window_commands::window_start_drag,
        ])
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                window_commands::lock_down_webview(&window);
            }
            #[cfg(unix)]
            {
                let folder = folder::GameFolder::from_current_exe()?;
                let lock = match folder.lock_installation() {
                    Ok(lock) => lock,
                    Err(error) => {
                        eprintln!("{error}");
                        std::process::exit(1);
                    }
                };
                app.manage(lock);
            }
            update_commands::run_startup();
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to run the launcher");
}
