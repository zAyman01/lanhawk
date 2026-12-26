//! Watches the default gateway: detects what it is, keeps one adapter
//! connected, and turns its counters into usage per device and for the whole
//! network (spec 3.2, 4.4).

use crate::engine::{SharedEngine, with_engine};
use crate::secrets::{Entry, KeyPair, Secrets};
use async_trait::async_trait;
use lanhawk_core::{
    AdapterKind, DeviceUsageTick, Event, Mac, RouterClient, RouterCredentials, RouterHint,
    RouterStatus, Settings, Timestamp, TrafficCounter, WanCounters, WanRate,
};
use lanhawk_ipc::IpcError;
use lanhawk_router::{
    Detection, GatewayInfo, Login, RouterAdapter, RouterError, RouterReading, choose,
};
#[cfg(windows)]
use lanhawk_scan::win::NetworkGate;
use lanhawk_store::{Store, StoreError};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;
use tokio::sync::{Notify, broadcast};
use tokio::time::{Instant, timeout};

/// Device counters are read this often (spec 4.4).
pub const POLL_EVERY: Duration = Duration::from_secs(60);
const POLL_TIMEOUT: Duration = Duration::from_secs(20);
const SIGN_OUT_TIMEOUT: Duration = Duration::from_secs(3);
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
        let (private, public) = lanhawk_router::ssh::generate_key().map_err(|e| {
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

/// Runs code that reads what a router answered. That can be anything, so a
/// panic there ends only this one round (`None`), not the watcher.
async fn contained<T>(work: impl Future<Output = T>) -> Option<T> {
    let mut work = std::pin::pin!(work);
    std::future::poll_fn(|cx| {
        let step = std::panic::AssertUnwindSafe(|| work.as_mut().poll(cx));
        match std::panic::catch_unwind(step) {
            Ok(p) => p.map(Some),
            Err(_) => std::task::Poll::Ready(None),
        }
    })
    .await
}

/// The router side, replaceable in tests.
#[async_trait]
pub trait Network: Send + Sync {
    async fn detect(&self, gw: &GatewayInfo) -> Detection;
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
    async fn detect(&self, gw: &GatewayInfo) -> Detection {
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
            // Not signed out: another router has that address now.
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

    /// Signs out of the router. Some let only one user in at a time.
    async fn close(&mut self) {
        if let Some(mut active) = self.active.take()
            && timeout(SIGN_OUT_TIMEOUT, active.adapter.close())
                .await
                .is_err()
        {
            tracing::debug!("signing out of the router timed out");
        }
    }

    async fn connect(&mut self, gw: &GatewayInfo) {
        self.ctl.publish(|s| s.checking = true);
        self.close().await;
        let found = contained(self.net.detect(gw)).await.unwrap_or_default();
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
        let choice = choose(&found.adapters, saved, forced);
        tracing::info!(
            adapter = ?choice.kind,
            maker = found.maker.as_deref(),
            found = found.adapters.len(),
            "router checked"
        );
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
                detected: found.adapters,
                maker: found.maker,
                admin_page: found.admin_page,
                snmp_public: found.snmp_public,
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
        let result = match timeout(POLL_TIMEOUT, contained(active.adapter.poll())).await {
            Ok(Some(r)) => r,
            Ok(None) => Err(RouterError::Protocol("Lanhawk could not read it".into())),
            Err(_) => Err(RouterError::Unreachable("timed out".into())),
        };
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
        let ((t0, before), now) = (last?, now?);
        let secs = at.duration_since(t0).as_secs_f64();
        if secs < 1.0 {
            return None;
        }
        now.rate_since(&before, secs)
    }

    async fn apply(&mut self, gw: &GatewayInfo, r: RouterReading) {
        let rate = self.wan_rate(r.wan);
        let now = Timestamp::now();
        let capabilities = r.capabilities();
        let online = r.clients.as_ref().map(|c| {
            let online = c.iter().filter(|c| c.online).count();
            u32::try_from(online).unwrap_or(u32::MAX)
        });
        let hint = if self.active.as_ref().is_some_and(|a| a.wants_login) {
            Some(RouterHint::AddLogin)
        } else {
            r.hint
        };
        let counted = Counted {
            clients: r.clients.unwrap_or_default(),
            traffic: r.traffic,
            wan: r.wan,
        };
        let router = gw.mac;
        let news = with_engine(&self.engine, "saving router data", move |eng| {
            record(eng.registry_mut(), router, counted, now)
        })
        .await;
        for e in news.unwrap_or_default() {
            let _ = self.ctl.events.send(e);
        }
        self.ctl.publish(|s| {
            s.checking = false;
            s.error = None;
            s.capabilities = capabilities;
            s.model = r.model;
            s.firmware = r.firmware;
            s.uptime_secs = r.uptime_secs;
            s.external_ip = r.external_ip;
            s.port_forwards = r.port_forwards;
            s.clients = online;
            s.wan = rate;
            s.hint = hint;
            s.polled_at = Some(now);
        });
    }
}

/// The part of a reading that goes into the store.
struct Counted {
    clients: Vec<RouterClient>,
    traffic: Option<Vec<TrafficCounter>>,
    wan: Option<WanCounters>,
}

fn record(
    store: &mut Store,
    router: Mac,
    r: Counted,
    now: Timestamp,
) -> Result<Vec<Event>, StoreError> {
    let zoned = jiff::ZonedDateTime::now();
    let split = |from| lanhawk_usage::split_hours(from, &zoned);
    let named = store.fill_hostnames(&r.clients, lanhawk_scan::typeguess::by_hostname)?;
    let mut events: Vec<Event> = named.into_iter().map(Event::DeviceUpdated).collect();
    if let Some(traffic) = r.traffic {
        let hours = store.record_router_traffic(router, &traffic, now, split)?;
        events.extend(hours.into_iter().map(|h| {
            Event::DeviceUsageTick(DeviceUsageTick {
                at: now,
                hour: h.hour,
                devices: h.devices,
            })
        }));
    }
    if let Some(wan) = r.wan {
        let hours = store.record_router_internet(router, wan, now, split)?;
        events.extend(hours.into_iter().map(Event::InternetTick));
    }
    Ok(events)
}

/// Ends when the router of `gateway` may no longer be asked.
#[cfg(windows)]
async fn refused(gate: &NetworkGate, gateway: Option<GatewayInfo>) {
    let mut networks = gate.subscribe();
    while gate.router(gateway) == Some(gateway) {
        if networks.changed().await.is_err() {
            return;
        }
    }
}

/// Polls the router of a network that may be scanned, until `shutdown` turns
/// true. The gate wakes it when that network changes.
#[cfg(windows)]
pub async fn run<N: Network>(
    mut watcher: Watcher<N>,
    gate: Arc<NetworkGate>,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let ctl = watcher.ctl.clone();
    let mut networks = gate.subscribe();
    let mut tick = tokio::time::interval(POLL_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Kept while it is not certain which router is there.
    let mut again = false;
    loop {
        let due = tokio::select! {
            _ = tick.tick() => true,
            () = ctl.wake.notified() => {
                again = true;
                true
            }
            Ok(()) = networks.changed() => false,
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
                continue;
            }
        };
        let Some(gateway) = gate.router(watcher.gateway) else {
            continue;
        };
        if gateway != watcher.gateway {
            // The user said no; that router is still there.
            if watcher.gateway.is_some_and(|g| gate.is_here(g)) {
                watcher.close().await;
            }
        } else if !due && !again {
            continue;
        }
        tokio::select! {
            () = watcher.step(gateway, again) => again = false,
            // Whatever it was doing is not finished: start over later.
            () = refused(&gate, gateway) => watcher.detected_at = None,
            _ = shutdown.wait_for(|stop| *stop) => break,
        }
    }
    watcher.close().await;
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use lanhawk_core::{
        AdminPage, DataSource, DetectedAdapter, DeviceId, Observation, ObservationSource,
        PortForward, PortProtocol, Secret, TypeGuess,
    };
    use lanhawk_scan::DiscoveryEngine;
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
        signed_out: Arc<Mutex<u32>>,
        /// How long each poll takes.
        slow: Arc<Mutex<Duration>>,
        /// "detect" or "poll" panics once.
        panic_in: Arc<Mutex<&'static str>>,
    }

    impl Fake {
        fn maybe_panic(&self, place: &str) {
            let hit = *lock(&self.panic_in) == place;
            if hit {
                *lock(&self.panic_in) = "";
                panic!("a strange answer");
            }
        }
    }

    struct FakeAdapter(AdapterKind, Fake);

    #[async_trait]
    impl RouterAdapter for FakeAdapter {
        fn kind(&self) -> AdapterKind {
            self.0
        }
        fn host_key(&self) -> Option<String> {
            (self.0 == AdapterKind::Ssh).then(|| "SHA256:fake".into())
        }
        async fn poll(&mut self) -> Poll {
            self.1.maybe_panic("poll");
            let slow = *lock(&self.1.slow);
            tokio::time::sleep(slow).await;
            *lock(&self.1.polled) += 1;
            lock(&self.1.polls)
                .pop_front()
                .unwrap_or(Ok(RouterReading::default()))
        }
        async fn close(&mut self) {
            *lock(&self.1.signed_out) += 1;
        }
    }

    #[async_trait]
    impl Network for Fake {
        async fn detect(&self, _: &GatewayInfo) -> Detection {
            self.maybe_panic("detect");
            Detection {
                adapters: vec![DetectedAdapter {
                    kind: AdapterKind::Ssh,
                    confidence: 0.9,
                    needs_credentials: true,
                    detail: None,
                }],
                maker: Some("Example".into()),
                admin_page: Some(AdminPage::Http),
                snmp_public: true,
            }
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
        login_as("root")
    }

    fn login_as(username: &str) -> RouterCredentials {
        RouterCredentials::SshPassword {
            username: username.into(),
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
        assert_eq!(s.maker.as_deref(), Some("Example"));
        assert_eq!((s.admin_page, s.snmp_public), (Some(AdminPage::Http), true));
        assert!(!s.checking);
        r.ctl.set_credentials(login()).unwrap();
        r.w.step(Some(gw(1)), true).await;
        assert_eq!(r.ctl.status().login, Some(AdapterKind::Ssh));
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
    async fn a_new_login_accepts_another_host_key() {
        let mut r = rig();
        let offered = |r: &Rig| {
            let (_, login) = lock(&r.fake.logins).last().unwrap().clone();
            login.unwrap().host_key
        };
        r.w.step(Some(gw(1)), false).await;
        r.ctl.set_credentials(login()).unwrap();
        r.w.step(Some(gw(1)), true).await;
        assert_eq!(offered(&r), None);
        r.w.step(Some(gw(1)), true).await;
        assert_eq!(offered(&r).as_deref(), Some("SHA256:fake"));

        r.ctl.set_credentials(login_as("admin")).unwrap();
        // The old login's connection reads once more before it is closed.
        r.w.step(Some(gw(1)), false).await;
        r.w.step(Some(gw(1)), true).await;
        assert_eq!(offered(&r), None);
    }

    #[tokio::test]
    async fn choosing_another_adapter_looks_at_the_router_again() {
        let r = rig();
        let h = crate::handlers::Handlers::new(
            r.engine.clone(),
            broadcast::channel(4).0,
            Arc::default(),
            None,
            Arc::default(),
            Arc::default(),
            r.ctl.clone(),
            NetworkGate::new(Default::default()),
        );
        for (router_adapter, again) in [
            (Some(AdapterKind::Snmp), true),
            (Some(AdapterKind::Snmp), false),
            (None, true),
        ] {
            let s = Settings {
                router_adapter,
                ..Settings::default()
            };
            h.handle(lanhawk_ipc::Command::SetSettings(s)).unwrap();
            let woken = timeout(Duration::ZERO, r.ctl.wake.notified()).await;
            assert_eq!(woken.is_ok(), again, "{router_adapter:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn without_a_working_adapter_the_router_is_checked_every_half_hour() {
        const SECOND: Duration = Duration::from_secs(1);
        let mut r = rig();
        let checks = |r: &Rig| lock(&r.fake.logins).len();
        r.w.step(Some(gw(1)), false).await;
        tokio::time::advance(REDETECT_EVERY - SECOND).await;
        r.w.step(Some(gw(1)), false).await;
        assert_eq!(checks(&r), 1);
        tokio::time::advance(SECOND).await;
        r.w.step(Some(gw(1)), false).await;
        assert_eq!(checks(&r), 2);

        r.ctl.set_credentials(login()).unwrap();
        r.w.step(Some(gw(1)), true).await;
        tokio::time::advance(REDETECT_EVERY).await;
        r.w.step(Some(gw(1)), false).await;
        assert_eq!(checks(&r), 3, "it works, so it is left alone");
    }

    #[tokio::test]
    async fn signs_out_before_connecting_again_but_not_on_another_network() {
        let mut r = rig();
        r.w.step(Some(gw(1)), false).await;
        r.w.step(Some(gw(1)), true).await;
        assert_eq!(*lock(&r.fake.signed_out), 1);
        r.w.step(Some(gw(2)), false).await;
        assert_eq!(*lock(&r.fake.signed_out), 1);
        r.w.close().await;
        assert_eq!(*lock(&r.fake.signed_out), 2);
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
    async fn the_same_failure_is_told_once() {
        let mut r = rig();
        let failure = || Err(RouterError::Unreachable("x".into()));
        lock(&r.fake.polls).extend([failure(), failure()]);
        r.w.step(Some(gw(1)), false).await;
        while r.events.try_recv().is_ok() {}
        r.w.step(Some(gw(1)), false).await;
        assert!(r.events.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_panic_over_an_answer_does_not_end_the_watcher() {
        let mut r = rig();
        *lock(&r.fake.panic_in) = "poll";
        r.w.step(Some(gw(1)), false).await;
        let s = r.ctl.status();
        assert!(s.error.is_some() && !s.checking);
        r.w.step(Some(gw(1)), false).await;
        assert_eq!(r.ctl.status().error, None);

        *lock(&r.fake.panic_in) = "detect";
        r.w.step(Some(gw(1)), true).await;
        let s = r.ctl.status();
        assert_eq!((s.checking, s.hint), (false, None));
        r.w.step(Some(gw(1)), true).await;
        assert_eq!(r.ctl.status().hint, Some(RouterHint::AddLogin));
    }

    #[tokio::test]
    async fn status_shows_what_the_router_says() {
        let mut r = rig();
        let forward = PortForward {
            protocol: PortProtocol::Tcp,
            external: (80, 80),
            internal_port: 8080,
            internal_ip: None,
            description: "web".into(),
            enabled: true,
        };
        lock(&r.fake.polls).push_back(Ok(RouterReading {
            model: Some("AX1".into()),
            firmware: Some("1.2".into()),
            uptime_secs: Some(60),
            external_ip: Some("203.0.113.7".parse().unwrap()),
            port_forwards: Some(vec![forward.clone()]),
            ..RouterReading::default()
        }));
        r.w.step(Some(gw(1)), false).await;
        let s = r.ctl.status();
        assert_eq!(s.model.as_deref(), Some("AX1"));
        assert_eq!(s.firmware.as_deref(), Some("1.2"));
        assert_eq!(s.uptime_secs, Some(60));
        assert_eq!(s.external_ip, Some("203.0.113.7".parse().unwrap()));
        assert_eq!(s.port_forwards, Some(vec![forward]));
    }

    #[tokio::test]
    async fn internet_counters_become_ticks_without_a_device_list() {
        let mut r = rig();
        let reading = |rx| RouterReading {
            wan: Some(WanCounters {
                rx,
                ..WanCounters::default()
            }),
            ..RouterReading::default()
        };
        lock(&r.fake.polls).extend([Ok(reading(1_000)), Ok(reading(1_700))]);
        r.w.step(Some(gw(1)), false).await;
        r.w.step(Some(gw(1)), false).await;
        let mut moved = 0;
        while let Ok(e) = r.events.try_recv() {
            if let Event::InternetTick(t) = e {
                assert_eq!(t.source, DataSource::Router);
                moved += t.bytes_in;
            }
        }
        assert_eq!(moved, 700);
    }

    fn seen(r: &Rig, mac: Mac) -> DeviceId {
        let obs = Observation {
            mac,
            ip: "192.168.1.9".parse().unwrap(),
            hostname: None,
            vendor: None,
            type_hint: TypeGuess::UNKNOWN,
            source: ObservationSource::Arp,
        };
        lock(&r.engine)
            .registry_mut()
            .observe(&obs, TypeGuess::UNKNOWN, Timestamp::now())
            .unwrap()
            .device
            .id
    }

    #[tokio::test]
    async fn traffic_becomes_device_ticks_and_names() {
        let mut r = rig();
        let id = seen(&r, PHONE);
        let reading = |rx| RouterReading {
            clients: Some(vec![
                RouterClient {
                    mac: PHONE,
                    ip: None,
                    name: Some("pixel".into()),
                    online: true,
                },
                RouterClient {
                    mac: Mac([2, 0, 0, 0, 0, 8]),
                    ip: None,
                    name: None,
                    online: false,
                },
            ]),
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
        assert_eq!(s.clients, Some(1), "only the one that is online");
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

    /// This PC on the network of `gateway`; `None` while that is not certain.
    fn look(gate: &NetworkGate, gateway: Option<GatewayInfo>) {
        use lanhawk_scan::{network::Neighbor, subnet};
        let adapter = subnet::IfInfo {
            index: 1,
            if_type: 6,
            up: true,
            mac: None,
            ipv4: vec![subnet::Ipv4Net {
                addr: Ipv4Addr::new(192, 168, 1, 9),
                prefix: 24,
            }],
            gateway: Some(gw(1).ip),
            dns: vec![],
            name: "Ethernet".into(),
        };
        let row = gateway.map(|g| Neighbor {
            if_index: 1,
            ip: g.ip.into(),
            mac: g.mac,
            reachable: true,
            confirmed: Duration::ZERO,
            fixed: false,
        });
        gate.look(vec![adapter], row.as_slice());
    }

    /// Like the scanner, which looks again and again: after a pause the first
    /// look alone is not certain.
    async fn look_twice(gate: &NetworkGate, gateway: GatewayInfo) {
        look(gate, Some(gateway));
        tokio::time::sleep(Duration::from_secs(1)).await;
        look(gate, Some(gateway));
    }

    #[tokio::test(start_paused = true)]
    async fn only_the_router_of_an_allowed_network_is_asked() {
        // Between two polls, so that what follows is not mixed with one.
        const HOUR: Duration = Duration::from_secs(3570);
        const SECOND: Duration = Duration::from_secs(1);
        let r = rig();
        let gate = NetworkGate::new(Default::default());
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let task = tokio::spawn(run(r.w, gate.clone(), stopped));
        let fake = r.fake.clone();
        let asked = || (lock(&fake.logins).len(), *lock(&fake.polled));
        let signed_out = || *lock(&fake.signed_out);

        look(&gate, Some(gw(1)));
        r.ctl.detect();
        tokio::time::sleep(HOUR).await;
        assert_eq!(asked(), (0, 0));
        assert_eq!(r.ctl.status(), RouterStatus::default());

        gate.set_answer(gw(1), true);
        tokio::time::sleep(SECOND).await;
        assert_eq!(asked(), (1, 1));
        assert!(r.ctl.status().gateway.is_some());

        // Not certain for a while, then the same router: no new check, which
        // would only be due after REDETECT_EVERY.
        look(&gate, None);
        tokio::time::sleep(Duration::from_secs(570)).await;
        assert_eq!(asked(), (1, 1));
        look_twice(&gate, gw(1)).await;
        tokio::time::sleep(POLL_EVERY).await;
        assert_eq!(asked().0, 1);
        assert!(asked().1 > 1);

        gate.set_answer(gw(1), false);
        tokio::time::sleep(SECOND).await;
        assert_eq!(signed_out(), 1);
        assert_eq!(r.ctl.status(), RouterStatus::default());
        let before = asked();
        tokio::time::sleep(HOUR).await;
        assert_eq!(asked(), before);

        // Another router at that address is not signed out of.
        gate.set_answer(gw(1), true);
        tokio::time::sleep(SECOND).await;
        look_twice(&gate, gw(2)).await;
        assert!(gate.is_here(gw(2)));
        tokio::time::sleep(HOUR).await;
        assert_eq!(asked(), (before.0 + 1, before.1 + 1));
        assert_eq!(signed_out(), 1);
        stop.send(true).unwrap();
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_no_ends_a_poll_that_is_going_on() {
        let r = rig();
        *lock(&r.fake.slow) = Duration::from_secs(15);
        let gate = NetworkGate::new([(gw(1), true)].into());
        let (stop, stopped) = tokio::sync::watch::channel(false);
        look(&gate, Some(gw(1)));
        let task = tokio::spawn(run(r.w, gate.clone(), stopped));
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(*lock(&r.fake.polled), 0);
        gate.set_answer(gw(1), false);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(*lock(&r.fake.polled), 0);
        assert_eq!(*lock(&r.fake.signed_out), 1);
        assert_eq!(r.ctl.status(), RouterStatus::default());
        stop.send(true).unwrap();
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn wan_rate_from_two_readings() {
        let mut r = rig();
        let c = |rx, tx| {
            Some(WanCounters {
                rx,
                tx,
                uptime_secs: None,
            })
        };
        assert_eq!(r.w.wan_rate(c(1_000, 0)), None);
        tokio::time::advance(Duration::from_secs(10)).await;
        let rate = r.w.wan_rate(c(2_000, 500)).unwrap();
        assert_eq!((rate.down_bps, rate.up_bps), (800.0, 400.0));
        // Too short to tell a rate.
        tokio::time::advance(Duration::from_millis(500)).await;
        assert_eq!(r.w.wan_rate(c(3_000, 600)), None);
        tokio::time::advance(Duration::from_secs(10)).await;
        assert_eq!(r.w.wan_rate(c(5, 600)), None);
    }
}
