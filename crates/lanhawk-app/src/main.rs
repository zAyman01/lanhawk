//! Lanhawk desktop app: window, helper connection (or fallback live mode),
//! and the commands the UI calls.

// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alerts;
mod backend;
mod commands;
mod fallback;
mod icon;
mod instance;
mod shell;
mod tray;
mod update;
mod wifi;

use tauri::Manager;

fn main() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("LANHAWK_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    let update_failed = std::env::args().any(|a| a == update::UPDATE_FAILED_ARG);
    let at_sign_in = !update_failed && std::env::args().any(|a| a == tray::MINIMIZED_ARG);
    let Some(instance) = instance::claim(at_sign_in) else {
        return;
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![tray::MINIMIZED_ARG]),
        ))
        .on_window_event(|window, event| {
            // Closing hides to the tray; Quit in the tray menu exits.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                // A hidden WebView may not report itself hidden, so live
                // probing and Wi-Fi reads stop here; showing the window again
                // lets the UI turn them back on.
                window
                    .state::<std::sync::Arc<backend::AppBackend>>()
                    .set_live(false);
                tray::save_memory(window.app_handle(), true);
                tray::notify_hidden_once(window.app_handle());
            }
        })
        .setup(move |app| {
            let updates = update::Updates::new(update_failed);
            app.manage(updates.clone());
            let release = instance.listen(app.handle().clone());
            app.manage(release);
            tray::build(app.handle())?;
            tray::init_autostart(app.handle());
            tray::configure_webview(app.handle());
            // The window starts hidden (tauri.conf.json).
            if at_sign_in {
                tray::save_memory(app.handle(), true);
            } else {
                tray::show_main(app.handle());
            }
            let backend = backend::AppBackend::new();
            app.manage(backend.clone());
            tauri::async_runtime::spawn(backend.clone().run(app.handle().clone()));
            tauri::async_runtime::spawn(wifi::watch(app.handle().clone(), backend.clone()));
            tauri::async_runtime::spawn(updates.run(app.handle().clone(), backend));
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
            commands::set_device_type,
            commands::forget_device,
            commands::wake_device,
            commands::alerts,
            commands::outages,
            commands::repair_helper,
            commands::set_live,
            commands::samples_range,
            commands::sample_rollups,
            commands::start_speed_test,
            commands::cancel_speed_test,
            commands::speed_tests,
            commands::get_settings,
            commands::set_settings,
            commands::wifi_snapshot,
            commands::open_location_settings,
            commands::usage_summary,
            commands::usage_series,
            commands::usage_app,
            commands::app_icon,
            commands::internet_usage,
            commands::data_plan,
            commands::set_data_used,
            commands::networks,
            commands::answer_network,
            commands::router_status,
            commands::open_router_page,
            commands::set_router_credentials,
            commands::clear_router_credentials,
            commands::generate_router_key,
            commands::detect_router,
            commands::device_usage_summary,
            commands::device_usage_series,
            commands::device_usage,
            commands::get_autostart,
            commands::set_autostart,
            commands::update_status,
            commands::check_update,
            commands::install_update,
            commands::open_release_page,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run Lanhawk");
}
