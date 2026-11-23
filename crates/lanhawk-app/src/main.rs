//! Lanhawk desktop app: window, helper connection (or fallback live mode),
//! and the commands the UI calls.

// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
mod commands;
mod fallback;

use tauri::Manager;

fn main() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("LANHAWK_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    tauri::Builder::default()
        .setup(|app| {
            let backend = backend::AppBackend::new();
            app.manage(backend.clone());
            tauri::async_runtime::spawn(backend.run(app.handle().clone()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::helper_state,
            commands::list_devices,
            commands::device_presence,
            commands::set_label,
            commands::set_pinned,
            commands::set_trusted,
            commands::merge_devices,
            commands::repair_helper,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run Lanhawk");
}
