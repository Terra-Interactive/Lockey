#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assoc;
mod commands;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::launch_target,
            commands::inspect_path,
            commands::pick_folder,
            commands::pick_sealed,
            commands::lock_folder,
            commands::peek,
            commands::unlock,
            commands::show_in_explorer,
            commands::association_status,
            commands::set_association,
        ])
        .run(tauri::generate_context!())
        .expect("Lockey failed to start");
}
