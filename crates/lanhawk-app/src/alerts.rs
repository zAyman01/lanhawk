//! Toasts for new and untrusted devices, plus replay of alerts the helper
//! raised while the app was closed.

use crate::backend::AppBackend;
use lanhawk_core::{Alert, AlertKind, Device, DeviceId, Event};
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
            Event::DeviceLost { .. } => None,
        }
    }
}

async fn list_devices(backend: &AppBackend) -> Vec<Device> {
    match backend.request(Command::ListDevices).await {
        Ok(Reply::Devices(d)) => d,
        _ => vec![],
    }
}

async fn mark_shown(backend: &AppBackend, ids: Vec<i64>) {
    if let Err(e) = backend.request(Command::MarkAlertsShown { ids }).await {
        tracing::warn!(error = %e, "marking alerts shown failed");
    }
}

/// Toasts a live alert event and marks it shown (a no-op in fallback mode).
pub async fn on_event(backend: &AppBackend, app: &AppHandle, e: &Event) {
    let Some((alert, device)) = backend.devices().observe(e) else {
        return;
    };
    let device = match device {
        Some(d) => Some(d),
        None => list_devices(backend)
            .await
            .into_iter()
            .find(|d| d.id == alert.device),
    };
    if let Some(d) = device {
        notify(app, &alert, &d);
    }
    mark_shown(backend, vec![alert.id]).await;
}

/// After connecting: toast what was raised while the app was closed.
pub async fn replay(backend: &AppBackend, app: &AppHandle) {
    let devices = list_devices(backend).await;
    backend.devices().replace(devices.clone());
    let alerts = match backend.request(Command::UnshownAlerts).await {
        Ok(Reply::Alerts(a)) if !a.is_empty() => a,
        _ => return,
    };
    let by_id: HashMap<DeviceId, &Device> = devices.iter().map(|d| (d.id, d)).collect();
    for a in alerts.iter().take(REPLAY_MAX) {
        if let Some(d) = by_id.get(&a.device) {
            notify(app, a, d);
        }
    }
    if alerts.len() > REPLAY_MAX {
        toast(
            app,
            "Lanhawk",
            &format!("+{} more alerts", alerts.len() - REPLAY_MAX),
        );
    }
    mark_shown(backend, alerts.iter().map(|a| a.id).collect()).await;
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
    fn alert_body_without_ip() {
        let mut d = device();
        d.ip = None;
        assert_eq!(
            alert_text(&alert(AlertKind::NewDevice), &d).1,
            "da:00:00:00:00:09"
        );
    }
}
