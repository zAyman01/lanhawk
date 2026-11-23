//! Wi-Fi panel data. Read in the app, not the helper: Windows only gives
//! Wi-Fi details to a signed-in user's app with location permission.

use crate::backend::AppBackend;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::time::{Instant, MissedTickBehavior, interval};

/// Payload: `lanhawk_wifi::WifiStatus`.
pub const WIFI: &str = "lanhawk://wifi";

const READ_EVERY: Duration = Duration::from_secs(2);
/// A scan costs the adapter airtime, so it is rarer than reads.
const SCAN_EVERY: Duration = Duration::from_secs(30);

/// Emits the Wi-Fi status every 2 s while the UI is live.
pub async fn watch(app: AppHandle, backend: Arc<AppBackend>) {
    let mut live = backend.live_watch();
    loop {
        while !*live.borrow_and_update() {
            if live.changed().await.is_err() {
                return;
            }
        }
        // The first read after turning live scans, so the nearby list fills.
        let mut last_scan: Option<Instant> = None;
        let mut tick = interval(READ_EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    let scan = last_scan.is_none_or(|t| t.elapsed() >= SCAN_EVERY);
                    if scan {
                        last_scan = Some(Instant::now());
                    }
                    match tokio::task::spawn_blocking(move || lanhawk_wifi::win::snapshot(scan)).await {
                        Ok(status) => {
                            let _ = app.emit(WIFI, &status);
                        }
                        Err(e) => tracing::error!(error = %e, "wifi read panicked"),
                    }
                }
                r = live.changed() => {
                    if r.is_err() {
                        return;
                    }
                    if !*live.borrow_and_update() {
                        break;
                    }
                }
            }
        }
    }
}
