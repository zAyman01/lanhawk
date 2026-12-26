//! Toasts for new devices, outages and the data plan, plus replay of alerts
//! the helper raised while the app was closed.

use crate::backend::AppBackend;
use crate::tray;
use lanhawk_core::{
    Alert, AlertKind, Device, DeviceId, Event, GatewayInfo, Network, Outage, OutageScope, Settings,
    Timestamp,
};
use lanhawk_ipc::{Command, Reply};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

/// Replayed alerts beyond this many collapse into one summary toast.
const REPLAY_MAX: usize = 3;

/// Title and body of the toast for one alert. `None` when it is about a
/// device that is gone.
pub fn alert_text(alert: &Alert, device: Option<&Device>) -> Option<(String, String)> {
    let (title, body) = match alert.kind {
        AlertKind::NewDevice => ("New device on your network", describe(device?)),
        AlertKind::UntrustedOnline => ("Untrusted device online", describe(device?)),
        AlertKind::InternetDown => (
            "No internet connection",
            "Lanhawk tells you when it is back.".to_owned(),
        ),
        AlertKind::InternetBack => (
            "The internet is back",
            format!("It was down for {}.", length(alert.value.unwrap_or(0))),
        ),
        AlertKind::DataLimit => match alert.value {
            Some(percent) if percent < 100 => {
                return Some((
                    format!("{percent}% of your data plan is used"),
                    "Open Lanhawk to see what used it.".to_owned(),
                ));
            }
            _ => (
                "Your data plan is used up",
                "You reached the limit you set in Lanhawk.".to_owned(),
            ),
        },
    };
    Some((title.to_owned(), body))
}

/// A device by its best name, with its address.
fn describe(device: &Device) -> String {
    let name = device
        .label
        .clone()
        .or_else(|| device.hostname.clone())
        .or_else(|| device.vendor.clone())
        .unwrap_or_else(|| device.mac.to_string());
    match device.ip {
        Some(ip) => format!("{name} ({ip})"),
        None => name,
    }
}

/// A length of time in words, to the minute.
fn length(ms: i64) -> String {
    let count = |n: i64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    let minutes = (ms + 30_000) / 60_000;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "less than a minute".to_owned(),
        (0, m) => count(m, "minute"),
        (h, 0) => count(h, "hour"),
        (h, m) => format!("{} {}", count(h, "hour"), count(m, "minute")),
    }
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

/// What the event stream has told so far: it names the device of a live alert
/// and says how things stand for the tray. The engine always emits the device
/// event before its alert.
#[derive(Debug, Default)]
pub struct Known {
    facts: Mutex<Facts>,
    /// The networks a toast has asked about since the app started.
    asked: Mutex<HashSet<GatewayInfo>>,
}

#[derive(Debug, Default)]
struct Facts {
    devices: HashMap<DeviceId, Device>,
    outage: Option<OutageScope>,
    networks: Vec<Network>,
}

/// How things stand, for the tray icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Standing {
    pub online: usize,
    pub outage: Option<OutageScope>,
    /// This PC is on a network that the user has not allowed to scan.
    pub not_scanned: bool,
}

impl Known {
    fn lock(&self) -> std::sync::MutexGuard<'_, Facts> {
        self.facts.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Starts over from what a query returned.
    pub fn replace(&self, devices: Vec<Device>, outages: &[Outage], networks: Vec<Network>) {
        *self.lock() = Facts {
            devices: devices.into_iter().map(|d| (d.id, d)).collect(),
            outage: outages.iter().find(|o| o.end.is_none()).map(|o| o.scope),
            networks,
        };
    }

    pub fn standing(&self) -> Standing {
        let facts = self.lock();
        let networks = &facts.networks;
        Standing {
            online: facts.devices.values().filter(|d| d.online).count(),
            outage: facts.outage,
            not_scanned: !networks.is_empty() && networks.iter().all(|n| n.scan != Some(true)),
        }
    }

    /// True once for each network that waits for the user's answer.
    fn must_ask(&self) -> bool {
        let facts = self.lock();
        let mut asked = self.asked.lock().unwrap_or_else(|p| p.into_inner());
        let open = facts.networks.iter().filter(|n| n.scan.is_none());
        // Counted, so that every one of them is remembered.
        open.filter(|n| asked.insert(n.gateway)).count() > 0
    }

    /// Records an event; returns the alert to toast, with its device.
    pub fn observe(&self, e: &Event) -> Option<(Alert, Option<Device>)> {
        let mut facts = self.lock();
        match e {
            Event::DeviceSeen(d) | Event::NewDevice(d) | Event::DeviceUpdated(d) => {
                facts.devices.insert(d.id, d.clone());
            }
            Event::DeviceLost { id, .. } => {
                if let Some(d) = facts.devices.get_mut(id) {
                    d.online = false;
                }
            }
            Event::DevicesMerged { from: id, .. } | Event::DeviceForgotten { id } => {
                facts.devices.remove(id);
            }
            Event::Outage(o) => facts.outage = o.end.is_none().then_some(o.scope),
            Event::Networks(n) => facts.networks.clone_from(n),
            Event::Alert(a) => {
                let device = a.device.and_then(|id| facts.devices.get(&id).cloned());
                return Some((a.clone(), device));
            }
            Event::Sample(_)
            | Event::SpeedTestProgress(_)
            | Event::SpeedTestDone(_)
            | Event::UsageTick(_)
            | Event::DeviceUsageTick(_)
            | Event::InternetTick(_)
            | Event::DataPlan(_)
            | Event::RouterStatus(_) => {}
        }
        None
    }
}

/// Lanhawk waits for the user, who does not see the question in the window.
pub fn ask_about_network(known: &Known, app: &AppHandle) {
    if !tray::window_shown(app) && known.must_ask() {
        toast(
            app,
            "Is this your network?",
            "Lanhawk has not scanned it. Open Lanhawk to answer.",
        );
    }
}

/// Whether the user wants toasts of this kind.
fn wanted(s: &Settings, kind: AlertKind) -> bool {
    match kind {
        AlertKind::NewDevice => s.notify_new_device,
        AlertKind::UntrustedOnline => s.notify_untrusted,
        AlertKind::InternetDown | AlertKind::InternetBack => s.notify_internet,
        AlertKind::DataLimit => s.notify_data_limit,
    }
}

/// Whether an alert is still news when the app starts later. An outage that
/// came and went is not: the Activity page lists it.
fn lasting(kind: AlertKind) -> bool {
    match kind {
        AlertKind::NewDevice | AlertKind::UntrustedOnline | AlertKind::DataLimit => true,
        AlertKind::InternetDown | AlertKind::InternetBack => false,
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

/// The outage going on now, if any.
async fn outages_now(backend: &AppBackend) -> Vec<Outage> {
    let now = Timestamp::now();
    match backend
        .request(Command::Outages { from: now, to: now })
        .await
    {
        Ok(Reply::Outages(o)) => o,
        _ => vec![],
    }
}

async fn list_networks(backend: &AppBackend) -> Vec<Network> {
    match backend.request(Command::Networks).await {
        Ok(Reply::Networks(n)) => n,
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
    let Some((alert, device)) = backend.known().observe(e) else {
        return;
    };
    if !wanted(&settings(backend).await, alert.kind) {
        mark_shown(backend, vec![alert.id]).await;
        return;
    }
    let device = match (device, alert.device) {
        (None, Some(id)) => {
            let devices = list_devices(backend).await;
            devices.into_iter().find(|d| d.id == id)
        }
        (device, _) => device,
    };
    if let Some((title, body)) = alert_text(&alert, device.as_ref()) {
        let limiter = backend.toasts();
        let (show, first_held) = {
            let mut l = limiter.lock().unwrap_or_else(|p| p.into_inner());
            let show = l.admit(Timestamp::now().0);
            (show, !show && l.suppressed == 1)
        };
        if show {
            toast(app, &title, &body);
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

/// Asks how things stand. Needed after connecting, and whenever events were
/// missed: the end of an outage could be among them.
pub async fn learn(backend: &AppBackend) -> Vec<Device> {
    let devices = list_devices(backend).await;
    let outages = outages_now(backend).await;
    let mut networks = list_networks(backend).await;
    if backend.settle(&networks).await {
        networks = list_networks(backend).await;
    }
    backend.known().replace(devices.clone(), &outages, networks);
    devices
}

/// After connecting: learn how things stand, and toast what was raised while
/// the app was closed.
pub async fn replay(backend: &AppBackend, app: &AppHandle) {
    let devices = learn(backend).await;
    let fetch = || async {
        match backend.request(Command::UnshownAlerts).await {
            Ok(Reply::Alerts(a)) => Some(a),
            _ => None,
        }
    };
    let mark = |ids: Vec<i64>| mark_shown(backend, ids);
    let prefs = settings(backend).await;
    let want = |k| lasting(k) && wanted(&prefs, k);
    let (first, total) = drain_unshown(fetch, mark, want).await;
    for a in &first {
        let device = devices.iter().find(|d| Some(d.id) == a.device);
        if let Some((title, body)) = alert_text(a, device) {
            toast(app, &title, &body);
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
            type_by_user: false,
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
            device: Some(DeviceId(3)),
            kind,
            value: None,
            shown: false,
        }
    }

    fn network_alert(kind: AlertKind, value: Option<i64>) -> Alert {
        Alert {
            device: None,
            value,
            ..alert(kind)
        }
    }

    #[test]
    fn alert_body_prefers_label() {
        let mut d = device();
        let new = alert(AlertKind::NewDevice);
        let body = |d: &Device| alert_text(&new, Some(d)).unwrap().1;
        assert_eq!(
            alert_text(&new, Some(&d)).unwrap().0,
            "New device on your network"
        );
        assert_eq!(body(&d), "da:00:00:00:00:09 (192.168.1.44)");
        d.vendor = Some("Apple, Inc.".into());
        assert_eq!(body(&d), "Apple, Inc. (192.168.1.44)");
        d.hostname = Some("pixel-8".into());
        assert_eq!(body(&d), "pixel-8 (192.168.1.44)");
        d.label = Some("Sam's phone".into());
        assert_eq!(body(&d), "Sam's phone (192.168.1.44)");
        d.ip = None;
        assert_eq!(body(&d), "Sam's phone");
        let untrusted = alert_text(&alert(AlertKind::UntrustedOnline), Some(&d)).unwrap();
        assert_eq!(untrusted.0, "Untrusted device online");
        assert_eq!(alert_text(&new, None), None);
    }

    #[test]
    fn alerts_about_the_network_need_no_device() {
        let text = |kind, value| alert_text(&network_alert(kind, value), None).unwrap();
        assert_eq!(
            text(AlertKind::InternetDown, None).0,
            "No internet connection"
        );
        assert_eq!(
            text(AlertKind::InternetBack, Some(754_000)).1,
            "It was down for 13 minutes."
        );
        assert_eq!(
            text(AlertKind::DataLimit, Some(80)).0,
            "80% of your data plan is used"
        );
        assert_eq!(
            text(AlertKind::DataLimit, Some(100)).0,
            "Your data plan is used up"
        );
    }

    #[test]
    fn length_in_words() {
        const MIN: i64 = 60_000;
        for (ms, want) in [
            (25_000, "less than a minute"),
            (35_000, "1 minute"),
            (2 * MIN, "2 minutes"),
            (60 * MIN, "1 hour"),
            (121 * MIN, "2 hours 1 minute"),
        ] {
            assert_eq!(length(ms), want);
        }
    }

    #[test]
    fn a_network_without_an_answer_is_asked_about_once() {
        let known = Known::default();
        let network = |last, scan| Network {
            gateway: GatewayInfo {
                ip: Ipv4Addr::new(192, 168, 1, 1),
                mac: Mac([2, 0, 0, 0, 0, last]),
            },
            adapters: vec!["Wi-Fi".into()],
            scan,
        };
        let on = |networks: &[Network]| {
            known.observe(&Event::Networks(networks.to_vec()));
            (known.must_ask(), known.standing().not_scanned)
        };
        assert_eq!(on(&[]), (false, false));
        assert_eq!(on(&[network(1, None)]), (true, true));
        assert_eq!(on(&[network(1, None)]), (false, true));
        assert_eq!(on(&[network(1, Some(false))]), (false, true));
        assert_eq!(on(&[network(1, Some(true))]), (false, false));
        // A second network next to an allowed one.
        let both = [network(1, Some(true)), network(2, None)];
        assert_eq!(on(&both), (true, false));
        known.replace(vec![], &[], vec![]);
        assert_eq!(on(&both), (false, false));
    }

    #[test]
    fn known_follows_devices_and_outages() {
        let known = Known::default();
        let outage = |end| Outage {
            id: 1,
            start: Timestamp(5),
            end,
            scope: OutageScope::Router,
        };
        let standing = || {
            let now = known.standing();
            (now.online, now.outage)
        };
        known.replace(vec![device()], &[outage(Some(Timestamp(9)))], vec![]);
        assert_eq!(standing(), (1, None));
        known.replace(vec![device()], &[outage(None)], vec![]);
        assert_eq!(standing(), (1, Some(OutageScope::Router)));

        known.observe(&Event::Outage(outage(Some(Timestamp(9)))));
        let second = Device {
            id: DeviceId(4),
            ..device()
        };
        known.observe(&Event::NewDevice(second));
        assert_eq!(standing(), (2, None));

        let (id, at) = (DeviceId(4), Timestamp(10));
        known.observe(&Event::DeviceLost { id, at });
        assert_eq!(standing().0, 1);

        let named = |known: &Known| {
            let seen = known.observe(&Event::Alert(alert(AlertKind::NewDevice)));
            seen.unwrap().1.map(|d| d.id)
        };
        assert_eq!(named(&known), Some(DeviceId(3)));
        known.observe(&Event::DeviceForgotten { id: DeviceId(3) });
        assert_eq!(named(&known), None);
    }

    #[test]
    fn an_outage_whose_end_was_missed_is_forgotten() {
        let backend = AppBackend::new();
        backend.known().observe(&Event::Outage(Outage {
            id: 1,
            start: Timestamp(5),
            end: None,
            scope: OutageScope::Internet,
        }));
        assert_eq!(
            backend.known().standing().outage,
            Some(OutageScope::Internet)
        );
        tauri::async_runtime::block_on(learn(&backend));
        assert_eq!(backend.known().standing().outage, None);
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
    fn each_switch_mutes_its_own_alerts() {
        use AlertKind::*;
        let all = [
            NewDevice,
            UntrustedOnline,
            InternetDown,
            InternetBack,
            DataLimit,
        ];
        let muted = |change: fn(&mut Settings)| {
            let mut s = Settings::default();
            assert!(all.iter().all(|&k| wanted(&s, k)));
            change(&mut s);
            all.into_iter()
                .filter(|&k| !wanted(&s, k))
                .collect::<Vec<_>>()
        };
        assert_eq!(muted(|s| s.notify_new_device = false), [NewDevice]);
        assert_eq!(muted(|s| s.notify_untrusted = false), [UntrustedOnline]);
        assert_eq!(
            muted(|s| s.notify_internet = false),
            [InternetDown, InternetBack]
        );
        assert_eq!(muted(|s| s.notify_data_limit = false), [DataLimit]);
    }

    #[test]
    fn a_past_outage_is_no_news_at_the_next_start() {
        for (kind, news) in [
            (AlertKind::NewDevice, true),
            (AlertKind::UntrustedOnline, true),
            (AlertKind::DataLimit, true),
            (AlertKind::InternetDown, false),
            (AlertKind::InternetBack, false),
        ] {
            assert_eq!(lasting(kind), news, "{kind:?}");
        }
    }

    #[test]
    fn muted_kinds_are_marked_but_not_toasted() {
        let off = Settings {
            notify_new_device: false,
            ..Settings::default()
        };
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
