#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assoc;
mod commands;

use tauri::{
    Manager,
    window::{Effect, EffectsBuilder},
};

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // Paint Mica right away so the transparent window never shows the
            // desktop raw; the UI re-applies it with the user's theme on load.
            if let Some(win) = app.get_webview_window("main")
                && assoc::supports_mica()
            {
                let _ = win.set_effects(EffectsBuilder::new().effect(Effect::Mica).build());
            }
            Ok(())
        })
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
            commands::supports_transparency,
            commands::apply_appearance,
            commands::open_link,
        ])
        .run(tauri::generate_context!())
        .expect("Lockey failed to start");
}
