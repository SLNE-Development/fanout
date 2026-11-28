// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod claude;
mod error;
mod hub;
mod session;

fn main() {
    let state = hub::AppState::new().expect("HTTP-Client konnte nicht erstellt werden");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            hub::hub_probe,
            hub::login,
            hub::logout,
            hub::session,
            hub::api,
            hub::api_bytes,
            hub::upload,
            hub::cancel_upload,
            hub::save_download,
            hub::cache_media,
            hub::register_local_file,
            hub::file_size,
            claude::claude_setup_status,
            claude::claude_desktop_install,
        ])
        .run(tauri::generate_context!())
        .expect("Fanout Studio konnte nicht gestartet werden");
}
