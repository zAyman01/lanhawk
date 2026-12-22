//! Toasts for new and untrusted devices, plus replay of alerts the helper
//! raised while the app was closed.

use crate::backend::AppBackend;
use lanhawk_core::{Alert, AlertKind, Device, DeviceId, Event, Settings};
use lanhawk_ipc::{Command, Reply};
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

/// Replayed alerts beyond this many collapse into one summary toast.
const REPLAY_MAX: usize = 3;

/// Title and body of the toast for one alert.
pub fn alert_text(alert: &Alert, device: &Device) -> (String, String) {
    let title = match alert.kind {
        AlertKind::NewDevice => "New device on your network",
        AlertKind::UntrustedOnline => "Untrusted device online",
    };
    let name = device
        .label
        .clone()
        .or_else(|| device.hostname.clone())
        .or_else(|| device.vendor.clone())
        .unwrap_or_else(|| device.mac.to_string());
    let body = match device.ip {
        Some(ip) => format!("{name} ({ip})"),
        None => name,
    };
    (title.to_owned(), body)
}

/// Live alerts toast at most this many per window; the rest are summed
/// into one "+N more alerts" toast when the window ends.
const TOAST_MAX: u32 = REPLAY_MAX as u32;
const TOAST_WINDOW_MS: i64 = 10_000;

#[derive(Debug, Default)]
pub struct ToastLimiter {
    window_start: Option<i64>,
    shown: u32,
    suppressed: u32,
}

impl ToastLimiter {
    /// True if a toast at `now_ms` may show.
    pub fn admit(&mut self, now_ms: i64) -> bool {
        if self
            .window_start
            .is_none_or(|s| now_ms - s >= TOAST_WINDOW_MS)
        {
            self.window_start = Some(now_ms);
            self.shown = 0;
        }
        if self.shown < TOAST_MAX {
            self.shown += 1;
            true
        } else {
            self.suppressed += 1;
            false
        }
    }

    pub fn take_suppressed(&mut self) -> u32 {
        std::mem::take(&mut self.suppressed)
    }
}

fn toast(app: &AppHandle, title: &str, body: &str) {
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        tracing::warn!(error = %e, "toast failed");
    }
}

pub fn notify(app: &AppHandle, alert: &Alert, device: &Device) {
    let (title, body) = alert_text(alert, device);
    toast(app, &title, &body);
}

/// Devices seen in the event stream, so a live alert can name its device.
/// The engine always emits the device event before its alert.
#[derive(Debug, Default)]
pub struct DeviceCache(Mutex<HashMap<DeviceId, Device>>);

impl DeviceCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<DeviceId, Device>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn replace(&self, devices: Vec<Device>) {
        *self.lock() = devices.into_iter().map(|d| (d.id, d)).collect();
    }

    /// Records device events; returns the alert to toast, with its device.
    pub fn observe(&self, e: &Event) -> Option<(Alert, Option<Device>)> {
        let mut map = self.lock();
        match e {
            Event::DeviceSeen(d) | Event::NewDevice(d) | Event::DeviceUpdated(d) => {
                map.insert(d.id, d.clone());
                None
            }
            Event::DevicesMerged { from, .. } => {
                map.remove(from);
                None
            }
            Event::Alert(a) => Some((a.clone(), map.get(&a.device).cloned())),
            Event::DeviceLost { .. }
            | Event::Sample(_)
            | Event::SpeedTestProgress(_)
            | Event::SpeedTestDone(_)
            | Event::UsageTick(_)
            | Event::DeviceUsageTick(_)
            | Event::RouterStatus(_) => None,
        }
    }
}

/// Whether the user wants toasts of this kind.
fn wanted(s: &Settings, kind: AlertKind) -> bool {
    match kind {
        AlertKind::NewDevice => s.notify_new_device,
        AlertKind::UntrustedOnline => s.notify_untrusted,
    }
}

async fn settings(backend: &AppBackend) -> Settings {
    match backend.request(Command::GetSettings).await {
        Ok(Reply::Settings(s)) => s,
        _ => Settings::default(),
    }
}

async fn list_devices(backend: &AppBackend) -> Vec<Device> {
    match backend.request(Command::ListDevices).await {
        Ok(Reply::Devices(d)) => d,
        _ => vec![],
    }
}

/// False when the helper could not record it.
async fn mark_shown(backend: &AppBackend, ids: Vec<i64>) -> bool {
    match backend.request(Command::MarkAlertsShown { ids }).await {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(error = %e, "marking alerts shown failed");
            false
        }
    }
}

/// Toasts a live alert event and marks it shown (a no-op in fallback mode).
pub async fn on_event(backend: &AppBackend, app: &AppHandle, e: &Event) {
    let Some((alert, device)) = backend.devices().observe(e) else {
        return;
    };
    if !wanted(&settings(backend).await, alert.kind) {
        mark_shown(backend, vec![alert.id]).await;
        return;
    }
    let device = match device {
        Some(d) => Some(d),
        None => list_devices(backend)
            .await
            .into_iter()
            .find(|d| d.id == alert.device),
    };
    if let Some(d) = device {
        let limiter = backend.toasts();
        let (show, first_held) = {
            let mut l = limiter.lock().unwrap_or_else(|p| p.into_inner());
            let show = l.admit(lanhawk_core::Timestamp::now().0);
            (show, !show && l.suppressed == 1)
        };
        if show {
            notify(app, &alert, &d);
        } else if first_held {
            // One summary per burst, once the window has passed.
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(TOAST_WINDOW_MS as u64)).await;
                let n = limiter
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .take_suppressed();
                if n > 0 {
                    toast(&app, "Lanhawk", &format!("+{n} more alerts"));
                }
            });
        }
    }
    mark_shown(backend, vec![alert.id]).await;
}

/// Fetches and marks unshown alerts batch by batch until none are left.
/// Returns the first [`REPLAY_MAX`] wanted alerts and how many were wanted.
/// Stops on the first failed request so an unreachable helper cannot loop it
/// forever.
async fn drain_unshown<F, FF, M, MF>(
    mut fetch: F,
    mut mark: M,
    want: impl Fn(AlertKind) -> bool,
) -> (Vec<Alert>, usize)
where
    F: FnMut() -> FF,
    FF: std::future::Future<Output = Option<Vec<Alert>>>,
    M: FnMut(Vec<i64>) -> MF,
    MF: std::future::Future<Output = bool>,
{
    let mut first = Vec::new();
    let mut total = 0;
    while let Some(batch) = fetch().await {
        if batch.is_empty() {
            break;
        }
        let toasts = batch.iter().filter(|a| want(a.kind));
        total += toasts.clone().count();
        first.extend(toasts.take(REPLAY_MAX - first.len()).cloned());
        if !mark(batch.iter().map(|a| a.id).collect()).await {
            break;
        }
    }
    (first, total)
}

/// After connecting: toast what was raised while the app was closed.
pub async fn replay(backend: &AppBackend, app: &AppHandle) {
    let devices = list_devices(backend).await;
    backend.devices().replace(devices.clone());
    let fetch = || async {
        match backend.request(Command::UnshownAlerts).await {
            Ok(Reply::Alerts(a)) => Some(a),
            _ => None,
        }
    };
    let mark = |ids: Vec<i64>| mark_shown(backend, ids);
    let prefs = settings(backend).await;
    let (first, total) = drain_unshown(fetch, mark, |k| wanted(&prefs, k)).await;
    let by_id: HashMap<DeviceId, &Device> = devices.iter().map(|d| (d.id, d)).collect();
    for a in &first {
        if let Some(d) = by_id.get(&a.device) {
            notify(app, a, d);
        }
    }
    if total > first.len() {
        toast(
            app,
            "Lanhawk",
            &format!("+{} more alerts", total - first.len()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::*;
    use std::net::{IpAddr, Ipv4Addr};

    fn device() -> Device {
        Device {
            id: DeviceId(3),
            mac: "da:00:00:00:00:09".parse().unwrap(),
            private_mac: true,
            ip: Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 44))),
            hostname: None,
            vendor: None,
            device_type: DeviceType::Unknown,
            first_seen: Timestamp(0),
            last_seen: Timestamp(0),
            online: true,
            label: None,
            pinned: false,
            trusted: false,
            merged_into: None,
        }
    }

    fn alert(kind: AlertKind) -> Alert {
        Alert {
            id: 1,
            ts: Timestamp(0),
            device: DeviceId(3),
            kind,
            shown: false,
        }
    }

    #[test]
    fn alert_body_prefers_label() {
        let mut d = device();
        let new = alert(AlertKind::NewDevice);
        assert_eq!(
            alert_text(&new, &d),
            (
                "New device on your network".to_owned(),
                "da:00:00:00:00:09 (192.168.1.44)".to_owned()
            )
        );
        d.vendor = Some("Apple, Inc.".into());
        assert_eq!(alert_text(&new, &d).1, "Apple, Inc. (192.168.1.44)");
        d.hostname = Some("pixel-8".into());
        assert_eq!(alert_text(&new, &d).1, "pixel-8 (192.168.1.44)");
        d.label = Some("Sam's phone".into());
        let (title, body) = alert_text(&alert(AlertKind::UntrustedOnline), &d);
        assert_eq!(title, "Untrusted device online");
        assert_eq!(body, "Sam's phone (192.168.1.44)");
    }

    #[test]
    fn live_toasts_capped_per_window() {
        let mut l = ToastLimiter::default();
        assert!(l.admit(0) && l.admit(100) && l.admit(200));
        assert!(!l.admit(300));
        assert!(!l.admit(400));
        assert_eq!(l.take_suppressed(), 2);
        assert_eq!(l.take_suppressed(), 0);
        assert!(l.admit(TOAST_WINDOW_MS));
    }

    #[test]
    fn alert_body_without_ip() {
        let mut d = device();
        d.ip = None;
        assert_eq!(
            alert_text(&alert(AlertKind::NewDevice), &d).1,
            "da:00:00:00:00:09"
        );
    }

    #[test]
    fn drain_marks_every_batch_and_keeps_first_alerts() {
        let pending = std::cell::RefCell::new((1..=1200).collect::<Vec<i64>>());
        let fetch = || {
            let p = pending.borrow();
            let batch: Vec<Alert> = p
                .iter()
                .take(500)
                .map(|&id| Alert {
                    id,
                    ..alert(AlertKind::NewDevice)
                })
                .collect();
            std::future::ready(Some(batch))
        };
        let mark = |ids: Vec<i64>| {
            pending.borrow_mut().retain(|id| !ids.contains(id));
            std::future::ready(true)
        };
        let (first, total) = tauri::async_runtime::block_on(drain_unshown(fetch, mark, |_| true));
        assert_eq!(total, 1200);
        assert_eq!(
            first.iter().map(|a| a.id).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert!(pending.borrow().is_empty());
    }

    #[test]
    fn muted_kinds_are_marked_but_not_toasted() {
        let off = Settings {
            notify_new_device: false,
            ..Settings::default()
        };
        assert!(!wanted(&off, AlertKind::NewDevice));
        assert!(wanted(&off, AlertKind::UntrustedOnline));
        let left = std::cell::Cell::new(true);
        let fetch = || {
            let batch = if left.get() {
                vec![
                    alert(AlertKind::NewDevice),
                    alert(AlertKind::UntrustedOnline),
                ]
            } else {
                vec![]
            };
            std::future::ready(Some(batch))
        };
        let mark = |ids: Vec<i64>| {
            assert_eq!(ids.len(), 2);
            left.set(false);
            std::future::ready(true)
        };
        let (first, total) =
            tauri::async_runtime::block_on(drain_unshown(fetch, mark, |k| wanted(&off, k)));
        assert_eq!((first.len(), total), (1, 1));
        assert_eq!(first[0].kind, AlertKind::UntrustedOnline);
    }

    #[test]
    fn drain_stops_when_marking_fails() {
        let fetch = || std::future::ready(Some(vec![alert(AlertKind::NewDevice)]));
        let mark = |_ids: Vec<i64>| std::future::ready(false);
        let (_, total) = tauri::async_runtime::block_on(drain_unshown(fetch, mark, |_| true));
        assert_eq!(total, 1);
    }
}
