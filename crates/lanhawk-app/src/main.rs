//! Lanhawk desktop app. M0: window with the design-system shell.
//! Tray, helper IPC client and notifications arrive in M1.

// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("failed to run Lanhawk");
}
