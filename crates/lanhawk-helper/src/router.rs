//! Watches the default gateway: detects what it is, keeps one adapter
//! connected, and turns its counters into per-device usage (spec 3.2, 4.4).

use crate::handlers::SharedEngine;
use crate::secrets::{Entry, KeyPair, Secrets};
use async_trait::async_trait;
use lanhawk_core::{
    AdapterKind, DetectedAdapter, DeviceUsageTick, Event, Mac, RouterCredentials, RouterHint,
    RouterStatus, Settings, Timestamp, WanCounters, WanRate,
};
use lanhawk_ipc::IpcError;
use lanhawk_router::{GatewayInfo, Login, RouterAdapter, RouterError, RouterReading, choose};
use lanhawk_store::StoreError;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;
use tokio::sync::{Notify, broadcast};
use tokio::time::{Instant, timeout};

/// Device counters are read this often (spec 4.4).
pub const POLL_EVERY: Duration = Duration::from_secs(60);
const POLL_TIMEOUT: Duration = Duration::from_secs(20);
/// A router that offers nothing, or keeps failing, is looked at again.
const REDETECT_EVERY: Duration = Duration::from_secs(30 * 60);

const NO_ROUTER: &str = "no router found on this network yet";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Shared between the IPC handlers and the router task. Never held across
/// network I/O.
#[derive(Debug)]
pub struct RouterControl {
    status: Mutex<RouterStatus>,
    gateway: Mutex<Option<GatewayInfo>>,
    secrets: Mutex<Secrets>,
    /// Something changed: detect and connect again.
    wake: Notify,
    events: broadcast::Sender<Event>,
}

impl RouterControl {
    pub fn new(data_dir: &Path, events: broadcast::Sender<Event>) -> Arc<RouterControl> {
        Arc::new(RouterControl {
            status: Mutex::default(),
            gateway: Mutex::default(),
            secrets: Mutex::new(Secrets::load(data_dir)),
            wake: Notify::new(),
            events,
        })
    }

    pub fn status(&self) -> RouterStatus {
        lock(&self.status).clone()
    }

    /// Looks at the router again soon.
    pub fn detect(&self) {
        self.wake.notify_one();
    }

    fn router_mac(&self) -> Result<Mac, IpcError> {
        lock(&self.gateway)
            .map(|g| g.mac)
            .ok_or_else(|| IpcError::Invalid(NO_ROUTER.into()))
    }

    fn save(&self, router: Mac, change: impl FnOnce(&mut Entry)) -> Result<(), IpcError> {
        lock(&self.secrets).update(router, change).map_err(|e| {
            tracing::error!(error = %e, "saving router login failed");
            IpcError::Internal
        })
    }

    /// Saving a login also accepts whatever host key the router shows next.
    pub fn set_credentials(&self, c: RouterCredentials) -> Result<(), IpcError> {
        let router = self.router_mac()?;
        if matches!(c, RouterCredentials::SshKey { .. })
            && lock(&self.secrets).get(router).key.is_none()
        {
            return Err(IpcError::Invalid("create a key first".into()));
        }
        self.save(router, |e| {
            e.credentials = Some(c);
            e.host_key = None;
        })?;
        self.detect();
        Ok(())
    }

    pub fn clear_credentials(&self) -> Result<(), IpcError> {
        self.save(self.router_mac()?, |e| *e = Entry::default())?;
        self.detect();
        Ok(())
    }

    /// The public key for this router; made once, then always the same.
    pub fn public_key(&self) -> Result<String, IpcError> {
        let router = self.router_mac()?;
        if let Some(k) = lock(&self.secrets).get(router).key {
            return Ok(k.public);
        }
        let (private, public) = lanhawk_router::openwrt::generate_key().map_err(|e| {
            tracing::error!(error = %e, "creating an SSH key failed");
            IpcError::Internal
        })?;
        let key = KeyPair {
            private,
            public: public.clone(),
        };
        self.save(router, |e| e.key = Some(key))?;
        Ok(public)
    }

    /// Changes the status and tells the app when that made a difference.
    fn publish(&self, change: impl FnOnce(&mut RouterStatus)) {
        let mut status = lock(&self.status);
        let before = status.clone();
        change(&mut status);
        if *status != before {
            let _ = self
                .events
                .send(Event::RouterStatus(Box::new(status.clone())));
        }
    }
}

/// The router side, replaceable in tests.
#[async_trait]
pub trait Network: Send + Sync {
    async fn detect(&self, gw: &GatewayInfo) -> Vec<DetectedAdapter>;
    fn create(
        &self,
        kind: AdapterKind,
        gw: &GatewayInfo,
        login: Option<Login>,
    ) -> Result<Box<dyn RouterAdapter>, RouterError>;
}

#[derive(Debug)]
pub struct Lan;

#[async_trait]
impl Network for Lan {
    async fn detect(&self, gw: &GatewayInfo) -> Vec<DetectedAdapter> {
        lanhawk_router::detect(gw).await
    }

    fn create(
        &self,
        kind: AdapterKind,
        gw: &GatewayInfo,
        login: Option<Login>,
    ) -> Result<Box<dyn RouterAdapter>, RouterError> {
        lanhawk_router::create(kind, gw, login)
    }
}

/// The adapter in use for the current gateway.
struct Active {
    adapter: Box<dyn RouterAdapter>,
    /// The login it was made with, to notice a change during a poll.
    login: Option<RouterCredentials>,
    wants_login: bool,
}

pub struct Watcher<N> {
    ctl: Arc<RouterControl>,
    net: N,
    engine: SharedEngine,
    settings: Arc<RwLock<Settings>>,
    gateway: Option<GatewayInfo>,
    /// `None` after a permanent error: only a change by the user helps.
    active: Option<Active>,
    detected_at: Option<Instant>,
    failing: bool,
    wan: Option<(Instant, WanCounters)>,
}

impl<N: Network> Watcher<N> {
    pub fn new(
        ctl: Arc<RouterControl>,
        net: N,
        engine: SharedEngine,
        settings: Arc<RwLock<Settings>>,
    ) -> Self {
        Watcher {
            ctl,
            net,
            engine,
            settings,
            gateway: None,
            active: None,
            detected_at: None,
            failing: false,
            wan: None,
        }
    }

    /// One round: detect if needed, then one poll. `again` forces detection.
    pub async fn step(&mut self, gateway: Option<GatewayInfo>, again: bool) {
        let changed = self.gateway != gateway;
        if changed {
            self.gateway = gateway;
            *lock(&self.ctl.gateway) = gateway;
            self.active = None;
            self.detected_at = None;
            self.ctl.publish(|s| {
                *s = RouterStatus {
                    gateway: gateway.map(|g| g.ip.into()),
                    ..RouterStatus::default()
                }
            });
        }
        let Some(gw) = gateway else { return };
        let idle = self
            .active
            .as_ref()
            .is_some_and(|a| self.failing || a.adapter.kind() == AdapterKind::Passive);
        let due = match self.detected_at {
            None => true,
            Some(t) => again || (idle && t.elapsed() >= REDETECT_EVERY),
        };
        if due {
            self.connect(&gw).await;
        }
        self.poll(&gw).await;
    }

    async fn connect(&mut self, gw: &GatewayInfo) {
        self.ctl.publish(|s| s.checking = true);
        let detected = self.net.detect(gw).await;
        self.detected_at = Some(Instant::now());
        self.failing = false;
        self.wan = None;
        // Read after detection: a login saved meanwhile counts.
        let login = lock(&self.ctl.secrets).get(gw.mac).login();
        let forced = self
            .settings
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .router_adapter;
        let saved = login.as_ref().map(|l| l.credentials.adapter());
        let choice = choose(&detected, saved, forced);
        tracing::info!(adapter = ?choice.kind, found = detected.len(), "router checked");
        let credentials = login.as_ref().map(|l| l.credentials.clone());
        let created = self.net.create(choice.kind, gw, login);
        let error = created.as_ref().err().map(ToString::to_string);
        self.active = created.ok().map(|adapter| Active {
            adapter,
            login: credentials,
            wants_login: choice.wants_login,
        });
        self.ctl.publish(|s| {
            *s = RouterStatus {
                gateway: s.gateway,
                // The first poll follows at once and ends the check.
                checking: error.is_none(),
                adapter: choice.kind,
                detected,
                login: saved,
                hint: choice.wants_login.then_some(RouterHint::AddLogin),
                error,
                ..RouterStatus::default()
            }
        });
    }

    async fn poll(&mut self, gw: &GatewayInfo) {
        let Some(active) = &mut self.active else {
            return;
        };
        let result = timeout(POLL_TIMEOUT, active.adapter.poll())
            .await
            .unwrap_or_else(|_| Err(RouterError::Unreachable("timed out".into())));
        match result {
            Ok(reading) => {
                self.pin_host_key(gw);
                self.failing = false;
                self.apply(gw, reading).await;
            }
            Err(e) => {
                tracing::warn!(error = %e, "router poll failed");
                self.failing = true;
                self.wan = None;
                // Repeated failed logins could lock this PC out.
                if e.is_permanent() {
                    self.active = None;
                }
                self.ctl.publish(|s| {
                    s.checking = false;
                    s.error = Some(e.to_string());
                    s.wan = None;
                });
            }
        }
    }

    /// Saves the host key of a first login, unless the login changed since.
    fn pin_host_key(&self, gw: &GatewayInfo) {
        let Some(active) = &self.active else { return };
        let Some(seen) = active.adapter.host_key() else {
            return;
        };
        let mut secrets = lock(&self.ctl.secrets);
        let saved = secrets.get(gw.mac);
        if saved.credentials != active.login || saved.host_key.as_ref() == Some(&seen) {
            return;
        }
        if let Err(e) = secrets.update(gw.mac, |s| s.host_key = Some(seen)) {
            tracing::error!(error = %e, "saving the router's host key failed");
        }
    }

    fn wan_rate(&mut self, now: Option<WanCounters>) -> Option<WanRate> {
        let at = Instant::now();
        let last = std::mem::replace(&mut self.wan, now.map(|c| (at, c)));
        let ((t0, a), b) = (last?, now?);
        let secs = at.duration_since(t0).as_secs_f64();
        if secs < 1.0 {
            return None;
        }
        // A counter that went down restarted or wrapped: no rate this time.
        let bps = |from: u64, to: u64| Some(to.checked_sub(from)? as f64 * 8.0 / secs);
        Some(WanRate {
            down_bps: bps(a.rx, b.rx)?,
            up_bps: bps(a.tx, b.tx)?,
        })
    }

    async fn apply(&mut self, gw: &GatewayInfo, r: RouterReading) {
        let wan = self.wan_rate(r.wan);
        let now = Timestamp::now();
        let capabilities = r.capabilities();
        let clients = r
            .clients
            .as_ref()
            .map(|c| u32::try_from(c.len()).unwrap_or(u32::MAX));
        let hint = if self.active.as_ref().is_some_and(|a| a.wants_login) {
            Some(RouterHint::AddLogin)
        } else {
            r.hint
        };
        let model = r.model.clone();
        if r.clients.is_some() || r.traffic.is_some() {
            let (engine, router) = (self.engine.clone(), gw.mac);
            let saved = tokio::task::spawn_blocking(move || record(&engine, router, r, now)).await;
            match saved {
                Ok(Ok(events)) => {
                    for e in events {
                        let _ = self.ctl.events.send(e);
                    }
                }
                Ok(Err(e)) => tracing::error!(error = %e, "saving router data failed"),
                Err(e) => tracing::error!(error = %e, "router save task panicked"),
            }
        }
        self.ctl.publish(|s| {
            s.checking = false;
            s.error = None;
            s.capabilities = capabilities;
            s.model = model;
            s.clients = clients;
            s.wan = wan;
            s.hint = hint;
            s.polled_at = Some(now);
        });
    }
}

fn record(
    engine: &SharedEngine,
    router: Mac,
    r: RouterReading,
    now: Timestamp,
) -> Result<Vec<Event>, StoreError> {
    let mut eng = engine.lock().unwrap_or_else(|p| p.into_inner());
    let store = eng.registry_mut();
    let mut events = Vec::new();
    for d in store.fill_hostnames(&r.clients.unwrap_or_default())? {
        events.push(Event::DeviceUpdated(d));
    }
    if let Some(traffic) = r.traffic {
        let zoned = jiff::ZonedDateTime::now();
        let hours = store.record_router_traffic(router, &traffic, now, |from| {
            lanhawk_usage::split_hours(from, &zoned)
        })?;
        events.extend(hours.into_iter().map(|h| {
            Event::DeviceUsageTick(DeviceUsageTick {
                at: now,
                hour: h.hour,
                devices: h.devices,
            })
        }));
    }
    Ok(events)
}

/// Polls until `shutdown` turns true. `gateways` lists the default gateways.
#[cfg(windows)]
pub async fn run<N: Network>(
    mut watcher: Watcher<N>,
    gateways: impl Fn() -> Vec<std::net::IpAddr> + Send,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let ctl = watcher.ctl.clone();
    let mut tick = tokio::time::interval(POLL_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let again = tokio::select! {
            _ = tick.tick() => false,
            () = ctl.wake.notified() => true,
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    return;
                }
                continue;
            }
        };
        let addresses = gateways();
        // One lost ARP reply is not a network change: keep a router that is
        // still the default gateway.
        let gateway = match find_gateway(addresses.clone()).await {
            None => watcher
                .gateway
                .filter(|g| addresses.contains(&std::net::IpAddr::V4(g.ip))),
            found => found,
        };
        tokio::select! {
            () = watcher.step(gateway, again) => {}
            _ = shutdown.wait_for(|stop| *stop) => return,
        }
    }
}

/// The first IPv4 gateway that answers ARP. Its MAC tells networks apart.
#[cfg(windows)]
async fn find_gateway(gateways: Vec<std::net::IpAddr>) -> Option<GatewayInfo> {
    use std::net::{IpAddr, Ipv4Addr};
    tokio::task::spawn_blocking(move || {
        gateways.into_iter().find_map(|ip| {
            let IpAddr::V4(ip) = ip else { return None };
            let mac = lanhawk_scan::win::iphlp::send_arp(ip, Ipv4Addr::UNSPECIFIED)?;
            Some(GatewayInfo { ip, mac })
        })
    })
    .await
    .unwrap_or_default()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use lanhawk_core::{
        DeviceType, Observation, ObservationSource, RouterClient, Secret, TrafficCounter,
    };
    use lanhawk_scan::DiscoveryEngine;
    use lanhawk_store::Store;
    use std::collections::VecDeque;
    use std::net::Ipv4Addr;

    const PHONE: Mac = Mac([2, 0, 0, 0, 0, 9]);

    fn gw(last: u8) -> GatewayInfo {
        GatewayInfo {
            ip: Ipv4Addr::new(192, 168, 1, 1),
            mac: Mac([2, 0, 0, 0, 1, last]),
        }
    }

    type Poll = Result<RouterReading, RouterError>;

    type OfferedLogins = Arc<Mutex<Vec<(Mac, Option<Login>)>>>;

    /// Looks like OpenWrt on every network; records logins it was offered.
    #[derive(Clone, Default)]
    struct Fake {
        logins: OfferedLogins,
        polls: Arc<Mutex<VecDeque<Poll>>>,
        polled: Arc<Mutex<u32>>,
    }

    struct FakeAdapter(AdapterKind, Fake);

    #[async_trait]
    impl RouterAdapter for FakeAdapter {
        fn kind(&self) -> AdapterKind {
            self.0
        }
        fn host_key(&self) -> Option<String> {
            (self.0 == AdapterKind::Openwrt).then(|| "SHA256:fake".into())
        }
        async fn poll(&mut self) -> Poll {
            *lock(&self.1.polled) += 1;
            lock(&self.1.polls)
                .pop_front()
                .unwrap_or(Ok(RouterReading::default()))
        }
    }

    #[async_trait]
    impl Network for Fake {
        async fn detect(&self, _: &GatewayInfo) -> Vec<DetectedAdapter> {
            vec![DetectedAdapter {
                kind: AdapterKind::Openwrt,
                confidence: 0.9,
                needs_credentials: true,
                detail: None,
            }]
        }
        fn create(
            &self,
            kind: AdapterKind,
            gw: &GatewayInfo,
            login: Option<Login>,
        ) -> Result<Box<dyn RouterAdapter>, RouterError> {
            lock(&self.logins).push((gw.mac, login));
            Ok(Box::new(FakeAdapter(kind, self.clone())))
        }
    }

    struct Rig {
        w: Watcher<Fake>,
        ctl: Arc<RouterControl>,
        fake: Fake,
        engine: SharedEngine,
        events: broadcast::Receiver<Event>,
        _dir: tempfile::TempDir,
    }

    fn rig() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let (tx, events) = broadcast::channel(64);
        let ctl = RouterControl::new(dir.path(), tx);
        let engine: SharedEngine = Arc::new(Mutex::new(DiscoveryEngine::new(
            Store::open_in_memory().unwrap(),
        )));
        let fake = Fake::default();
        Rig {
            w: Watcher::new(ctl.clone(), fake.clone(), engine.clone(), Arc::default()),
            ctl,
            fake,
            engine,
            events,
            _dir: dir,
        }
    }

    fn login() -> RouterCredentials {
        RouterCredentials::SshPassword {
            username: "root".into(),
            password: Secret("test-only".into()),
            port: 22,
        }
    }

    #[tokio::test]
    async fn no_gateway_refuses_logins() {
        let mut r = rig();
        r.w.step(None, false).await;
        assert!(matches!(
            r.ctl.set_credentials(login()),
            Err(IpcError::Invalid(_))
        ));
        assert_eq!(r.ctl.status(), RouterStatus::default());
    }

    #[tokio::test]
    async fn credentials_bound_to_gateway() {
        let mut r = rig();
        r.w.step(Some(gw(1)), false).await;
        let s = r.ctl.status();
        assert_eq!(s.adapter, AdapterKind::Passive);
        assert_eq!(s.hint, Some(RouterHint::AddLogin));
        assert!(!s.checking);
        r.ctl.set_credentials(login()).unwrap();
        r.w.step(Some(gw(1)), true).await;
        assert_eq!(r.ctl.status().login, Some(AdapterKind::Openwrt));
        // Same address and same looks, another router.
        r.w.step(Some(gw(2)), false).await;
        assert_eq!(r.ctl.status().login, None);
        let seen = lock(&r.fake.logins).clone();
        let offered: Vec<_> = seen.iter().map(|(m, l)| (*m, l.is_some())).collect();
        assert_eq!(
            offered,
            [(gw(1).mac, false), (gw(1).mac, true), (gw(2).mac, false)]
        );
        // Back home: the login and the pinned host key are still there.
        r.w.step(Some(gw(1)), false).await;
        let last = lock(&r.fake.logins).last().unwrap().1.clone().unwrap();
        assert_eq!(last.host_key.as_deref(), Some("SHA256:fake"));
    }

    #[tokio::test]
    async fn auth_failure_stops_retrying() {
        let mut r = rig();
        r.w.step(Some(gw(1)), false).await;
        r.ctl.set_credentials(login()).unwrap();
        lock(&r.fake.polls).push_back(Err(RouterError::AuthFailed));
        let before = *lock(&r.fake.polled);
        r.w.step(Some(gw(1)), true).await;
        for _ in 0..5 {
            r.w.step(Some(gw(1)), false).await;
        }
        assert_eq!(*lock(&r.fake.polled), before + 1);
        let s = r.ctl.status();
        assert_eq!(
            s.error.as_deref(),
            Some("The router did not accept this login.")
        );
        assert!(!s.checking);
        // Saving a login again tries again.
        r.ctl.set_credentials(login()).unwrap();
        r.w.step(Some(gw(1)), true).await;
        assert_eq!(r.ctl.status().error, None);
    }

    #[tokio::test]
    async fn temporary_failure_keeps_polling() {
        let mut r = rig();
        lock(&r.fake.polls).push_back(Err(RouterError::Unreachable("x".into())));
        r.w.step(Some(gw(1)), false).await;
        assert!(r.ctl.status().error.is_some());
        r.w.step(Some(gw(1)), false).await;
        assert_eq!(r.ctl.status().error, None);
        assert_eq!(*lock(&r.fake.polled), 2);
    }

    #[tokio::test]
    async fn traffic_becomes_device_ticks_and_names() {
        let mut r = rig();
        let id = lock(&r.engine)
            .registry_mut()
            .observe(
                &Observation {
                    mac: PHONE,
                    ip: "192.168.1.9".parse().unwrap(),
                    hostname: None,
                    vendor: None,
                    type_hint: None,
                    source: ObservationSource::Arp,
                },
                DeviceType::Unknown,
                Timestamp::now(),
            )
            .unwrap()
            .device
            .id;
        let reading = |rx| RouterReading {
            clients: Some(vec![RouterClient {
                mac: PHONE,
                ip: None,
                name: Some("pixel".into()),
            }]),
            traffic: Some(vec![TrafficCounter {
                mac: PHONE,
                rx,
                tx: 0,
            }]),
            ..RouterReading::default()
        };
        lock(&r.fake.polls).extend([Ok(reading(100)), Ok(reading(350))]);
        r.w.step(Some(gw(1)), false).await;
        r.w.step(Some(gw(1)), false).await;
        let mut moved = 0;
        let mut named = false;
        while let Ok(e) = r.events.try_recv() {
            match e {
                Event::DeviceUsageTick(t) => {
                    assert!(t.devices.iter().all(|d| d.device_id == id));
                    moved += t.devices.iter().map(|d| d.bytes_in).sum::<u64>();
                }
                Event::DeviceUpdated(d) => named |= d.hostname.as_deref() == Some("pixel"),
                _ => {}
            }
        }
        assert_eq!(moved, 250);
        assert!(named);
        let s = r.ctl.status();
        assert!(s.capabilities.client_traffic && s.capabilities.list_clients);
        assert_eq!(s.clients, Some(1));
    }

    #[tokio::test]
    async fn key_is_created_once_and_required_for_key_login() {
        let mut r = rig();
        r.w.step(Some(gw(1)), false).await;
        let key_login = RouterCredentials::SshKey {
            username: "root".into(),
            port: 22,
        };
        assert!(r.ctl.set_credentials(key_login.clone()).is_err());
        let public = r.ctl.public_key().unwrap();
        assert!(public.starts_with("ssh-ed25519 "));
        assert_eq!(r.ctl.public_key().unwrap(), public);
        r.ctl.set_credentials(key_login).unwrap();
        r.ctl.clear_credentials().unwrap();
        assert_ne!(r.ctl.public_key().unwrap(), public);
    }

    #[tokio::test(start_paused = true)]
    async fn wan_rate_from_two_readings() {
        let mut r = rig();
        let c = |rx, tx| Some(WanCounters { rx, tx });
        assert_eq!(r.w.wan_rate(c(1_000, 0)), None);
        tokio::time::advance(Duration::from_secs(10)).await;
        let rate = r.w.wan_rate(c(2_000, 500)).unwrap();
        assert_eq!((rate.down_bps, rate.up_bps), (800.0, 400.0));
        tokio::time::advance(Duration::from_secs(10)).await;
        assert_eq!(r.w.wan_rate(c(5, 600)), None);
    }
}
