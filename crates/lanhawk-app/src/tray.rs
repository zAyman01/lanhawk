//! Tray icon, window show/hide, and first-run autostart.

use crate::alerts::Standing;
use crate::backend::HelperState;
use lanhawk_core::OutageScope;
use std::sync::Mutex;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    ICoreWebView2_19,
};
use windows::core::Interface;

/// No payload: the window was shown again; the UI re-asserts live mode.
pub const SHOWN: &str = "lanhawk://shown";

pub const MINIMIZED_ARG: &str = "--minimized";
const AUTOSTART_MARKER: &str = "autostart_initialized";
const TRAY_NOTICE_MARKER: &str = "tray_notice_shown";
pub const TRAY_ID: &str = "main";
/// The drawing made for small sizes; the window icon would blur when shrunk.
const ICON: tauri::image::Image<'_> = tauri::include_image!("icons/32x32.png");

/// Lanhawk sits in the tray most of the time, so the hidden window gives back
/// the memory it can. Its scripts go on, and events still reach them.
pub fn save_memory(app: &AppHandle, hidden: bool) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    let asked = w.with_webview(move |view| {
        let level = if hidden {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        };
        // SAFETY: Tauri calls this on the thread that owns the web view.
        let set = unsafe {
            view.controller()
                .CoreWebView2()
                .and_then(|v| v.cast::<ICoreWebView2_19>())
                .and_then(|v| v.SetMemoryUsageTargetLevel(level))
        };
        if let Err(e) = set {
            tracing::debug!(error = %e, "this WebView2 cannot save memory");
        }
    });
    if let Err(e) = asked {
        tracing::debug!(error = %e, "web view not reached");
    }
}

/// Whether the user can see the window.
pub fn window_shown(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
}

pub fn show_main(app: &AppHandle) {
    save_memory(app, false);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    let _ = app.emit(SHOWN, ());
}

/// Disables WebView2 DevTools in release builds while preserving zoom hotkeys.
pub fn configure_webview(app: &AppHandle) {
    #[cfg(not(debug_assertions))]
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.with_webview(|view| {
            // SAFETY: Tauri invokes this on the WebView2 owner thread.
            let res = unsafe {
                view.controller()
                    .CoreWebView2()
                    .and_then(|v| v.Settings())
                    .and_then(|s| s.SetAreDevToolsEnabled(false))
            };
            if let Err(e) = res {
                tracing::debug!(error = %e, "could not disable WebView2 DevTools");
            }
        });
    }
    #[cfg(debug_assertions)]
    let _ = app;
}

/// Shows a one-time notice the first time closing the window hides to tray.
pub fn notify_hidden_once(app: &AppHandle) {
    use tauri_plugin_notification::NotificationExt;
    let Ok(dir) = app.path().app_local_data_dir() else {
        return;
    };
    let marker = dir.join(TRAY_NOTICE_MARKER);
    if marker.exists() {
        return;
    }
    let _ = std::fs::create_dir_all(&dir);
    if std::fs::write(&marker, b"").is_ok() {
        let _ = app
            .notification()
            .builder()
            .title("Lanhawk stays in the tray")
            .body("It keeps watching in the background. Right-click the tray icon to quit.")
            .show();
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Lanhawk", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = if lanhawk_core::updates_enabled() {
        let check =
            MenuItem::with_id(app, "check_update", "Check for updates", true, None::<&str>)?;
        Menu::with_items(app, &[&open, &check, &quit])?
    } else {
        Menu::with_items(app, &[&open, &quit])?
    };
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(ICON)
        .tooltip("Lanhawk")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => show_main(app),
            "check_update" => {
                let handle = app.clone();
                let updates = app
                    .state::<std::sync::Arc<crate::update::Updates>>()
                    .inner()
                    .clone();
                tauri::async_runtime::spawn(async move {
                    updates.check_from_tray(&handle).await;
                });
            }
            // The helper service keeps running; only the app exits.
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

/// How things stand, for the tray icon.
pub fn tooltip(helper: &HelperState, now: Standing) -> String {
    let standing = match now.outage {
        Some(OutageScope::Internet) => "no internet connection".to_owned(),
        Some(OutageScope::Router) => "the router does not answer".to_owned(),
        None if now.not_scanned => "this network is not scanned".to_owned(),
        // Nothing seen yet.
        None if now.online == 0 => return "Lanhawk".to_owned(),
        None if now.online == 1 => "1 device online".to_owned(),
        None => format!("{} devices online", now.online),
    };
    match helper {
        HelperState::Fallback { .. } => {
            format!("Lanhawk: {standing}\nBackground service is not connected")
        }
        HelperState::Connected { .. } | HelperState::Connecting => format!("Lanhawk: {standing}"),
    }
}

/// Changes the tooltip if it differs from the one shown.
pub fn set_tooltip(app: &AppHandle, text: String) {
    static SHOWN_TEXT: Mutex<String> = Mutex::new(String::new());
    let mut shown = SHOWN_TEXT.lock().unwrap_or_else(|p| p.into_inner());
    if *shown == text {
        return;
    }
    if let Some(tray) = app.tray_by_id(TRAY_ID)
        && let Err(e) = tray.set_tooltip(Some(&text))
    {
        tracing::warn!(error = %e, "tray tooltip not set");
    }
    *shown = text;
}

/// Turns autostart on once, on first run. A marker file records that, so a
/// user who later turns it off is not overridden. Release builds only: a dev
/// build must not register itself to start with Windows.
pub fn init_autostart(app: &AppHandle) {
    use tauri_plugin_autostart::ManagerExt;
    if cfg!(debug_assertions) {
        return;
    }
    let Ok(dir) = app.path().app_local_data_dir() else {
        return;
    };
    let marker = dir.join(AUTOSTART_MARKER);
    if marker.exists() {
        return;
    }
    match app.autolaunch().enable() {
        Ok(()) => {
            let _ = std::fs::create_dir_all(&dir);
            if let Err(e) = std::fs::write(&marker, b"") {
                tracing::warn!(error = %e, "could not write autostart marker");
            }
        }
        Err(e) => tracing::warn!(error = %e, "could not enable autostart"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::FallbackReason;

    #[test]
    fn tooltip_says_how_things_stand() {
        let connected = HelperState::Connected {
            helper_version: "0.1.0".into(),
        };
        let not_scanned = false;
        let say = |online, outage| {
            let now = Standing {
                online,
                outage,
                not_scanned,
            };
            tooltip(&connected, now)
        };
        let not_scanned = |outage| {
            let now = Standing {
                online: 3,
                outage,
                not_scanned: true,
            };
            tooltip(&connected, now)
        };
        assert_eq!(not_scanned(None), "Lanhawk: this network is not scanned");
        assert_eq!(
            not_scanned(Some(OutageScope::Internet)),
            "Lanhawk: no internet connection"
        );
        assert_eq!(say(0, None), "Lanhawk");
        assert_eq!(say(1, None), "Lanhawk: 1 device online");
        assert_eq!(say(12, None), "Lanhawk: 12 devices online");
        assert_eq!(
            say(12, Some(OutageScope::Internet)),
            "Lanhawk: no internet connection"
        );
        assert_eq!(
            say(12, Some(OutageScope::Router)),
            "Lanhawk: the router does not answer"
        );
        let fallback = HelperState::Fallback {
            reason: FallbackReason::NotRunning,
        };
        assert_eq!(
            tooltip(
                &fallback,
                Standing {
                    online: 2,
                    ..Standing::default()
                }
            ),
            "Lanhawk: 2 devices online\nBackground service is not connected"
        );
    }
}
