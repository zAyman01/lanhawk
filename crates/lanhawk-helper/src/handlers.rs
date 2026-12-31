//! Executes IPC commands against the store and broadcasts resulting events.

use crate::engine::{self, Engine, SharedEngine};
use crate::metrics::LiveLease;
use crate::plan;
use crate::router::RouterControl;
use crate::speed::SpeedControl;
use crate::update::Updater;
use crate::usage::UsageState;
use lanhawk_core::{
    DeviceId, Event, GatewayInfo, Settings, SpeedTrigger, Timestamp, TypeGuess, TypeSource,
    UsageSummary,
};
use lanhawk_ipc::{Command, IpcError, Reply};
use lanhawk_scan::win::NetworkGate;
use lanhawk_store::{Store, StoreError};
use lanhawk_usage::{plan_cycle, range_start};
use std::sync::{Arc, MutexGuard, RwLock};
use tokio::sync::broadcast;

pub struct Handlers {
    engine: SharedEngine,
    events: broadcast::Sender<Event>,
    pub(crate) lease: Arc<LiveLease>,
    /// `None` when the speed test client could not be created.
    speed: Option<Arc<SpeedControl>>,
    /// Settings in memory; the store keeps the persisted copy.
    pub(crate) settings: Arc<RwLock<Settings>>,
    pub(crate) usage: Arc<UsageState>,
    router: Arc<RouterControl>,
    gate: Arc<NetworkGate>,
    /// `None` in console mode: only the installed service can update itself.
    updater: Option<Updater>,
}

impl Handlers {
    #[expect(clippy::too_many_arguments, reason = "all that commands work on")]
    pub fn new(
        engine: SharedEngine,
        events: broadcast::Sender<Event>,
        lease: Arc<LiveLease>,
        speed: Option<Arc<SpeedControl>>,
        settings: Arc<RwLock<Settings>>,
        usage: Arc<UsageState>,
        router: Arc<RouterControl>,
        gate: Arc<NetworkGate>,
    ) -> Self {
        Handlers {
            engine,
            events,
            lease,
            speed,
            settings,
            usage,
            router,
            gate,
            updater: None,
        }
    }

    pub fn with_updater(self, updater: Option<Updater>) -> Self {
        Handlers { updater, ..self }
    }

    fn speed(&self) -> Result<&Arc<SpeedControl>, IpcError> {
        self.speed.as_ref().ok_or(IpcError::Internal)
    }

    #[cfg(test)]
    pub fn engine(&self) -> SharedEngine {
        self.engine.clone()
    }

    fn lock(&self) -> MutexGuard<'_, Engine> {
        engine::lock(&self.engine)
    }

    fn settings(&self) -> Settings {
        self.settings
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn emit(&self, e: Event) {
        // No subscribers is fine.
        let _ = self.events.send(e);
    }

    pub fn handle(&self, cmd: Command) -> Result<Reply, IpcError> {
        // None of these holds the database while it works.
        match cmd {
            Command::WakeDevice { id } => self.wake(id),
            Command::RouterStatus => Ok(Reply::RouterStatus(Box::new(self.router.status()))),
            Command::SetRouterCredentials(c) => self.router.set_credentials(c).map(|()| Reply::Ok),
            Command::ClearRouterCredentials => self.router.clear_credentials().map(|()| Reply::Ok),
            Command::GenerateRouterKey => self.router.public_key().map(Reply::RouterKey),
            Command::DetectRouter => {
                self.router.detect();
                Ok(Reply::Ok)
            }
            Command::Networks => Ok(Reply::Networks(self.gate.networks())),
            Command::ApplyUpdate { path, signature } => self.apply_update(&path, &signature, None),
            other => self.handle_store(other),
        }
    }

    fn apply_update(
        &self,
        path: &str,
        signature: &str,
        client_pid: Option<u32>,
    ) -> Result<Reply, IpcError> {
        match &self.updater {
            Some(u) => u.apply(path, signature, client_pid).map(|()| Reply::Ok),
            None => Err(IpcError::Invalid(
                "updates need the installed service".into(),
            )),
        }
    }

    fn wake(&self, id: DeviceId) -> Result<Reply, IpcError> {
        let device = self.lock().registry().get_device(id).map_err(map_err)?;
        match lanhawk_scan::win::wake(device.mac) {
            Ok(()) => Ok(Reply::Ok),
            Err(e) => {
                tracing::warn!(error = %e, "wake-up packet not sent");
                Err(IpcError::Invalid(
                    "the wake-up signal could not be sent; check this PC's network connection"
                        .into(),
                ))
            }
        }
    }

    /// Saves the answer before anything is sent because of it.
    fn answer_network(
        &self,
        eng: &mut Engine,
        gateway: GatewayInfo,
        scan: bool,
    ) -> Result<Reply, IpcError> {
        if !self.gate.is_here(gateway) {
            return Err(IpcError::Invalid(
                "this PC is not on that network now".into(),
            ));
        }
        eng.registry_mut()
            .set_network_answer(gateway, scan)
            .map_err(map_err)?;
        if scan {
            // What is there already is no news.
            eng.start_baseline(true);
        }
        self.gate.set_answer(gateway, scan);
        Ok(Reply::Ok)
    }

    fn handle_store(&self, cmd: Command) -> Result<Reply, IpcError> {
        let mut eng = self.lock();
        let store = eng.registry_mut();
        let reply = match cmd {
            Command::ListDevices => Reply::Devices(store.list_devices().map_err(map_err)?),
            Command::DevicePresence { id, from, to } => {
                Reply::Presence(store.presence(id, from, to).map_err(map_err)?)
            }
            Command::SetLabel { id, label } => {
                self.updated(store.set_label(id, label).map_err(map_err)?)
            }
            Command::SetPinned { id, pinned } => {
                self.updated(store.set_pinned(id, pinned).map_err(map_err)?)
            }
            Command::SetTrusted { id, trusted } => {
                self.updated(store.set_trusted(id, trusted).map_err(map_err)?)
            }
            Command::SetDeviceType { id, device_type } => {
                let guess = match device_type {
                    Some(device_type) => TypeGuess {
                        device_type,
                        source: TypeSource::User,
                    },
                    None => {
                        let device = eng.registry().get_device(id).map_err(map_err)?;
                        eng.guess(&device)
                    }
                };
                self.updated(eng.registry_mut().set_type(id, guess).map_err(map_err)?)
            }
            Command::ForgetDevice { id } => {
                store.forget(id).map_err(map_err)?;
                self.emit(Event::DeviceForgotten { id });
                Reply::Ok
            }
            Command::MergeDevices { from, into } => {
                let d = store.merge(from, into).map_err(map_err)?;
                self.emit(Event::DevicesMerged { from, into });
                self.updated(d)
            }
            Command::Alerts { from, to } => Reply::Alerts(store.alerts(from, to).map_err(map_err)?),
            Command::Outages { from, to } => {
                Reply::Outages(store.outages(from, to).map_err(map_err)?)
            }
            Command::UnshownAlerts => Reply::Alerts(store.unshown_alerts().map_err(map_err)?),
            Command::MarkAlertsShown { ids } => {
                store.mark_alerts_shown(&ids).map_err(map_err)?;
                Reply::Ok
            }
            // The pipe server handles subscriptions itself.
            Command::Subscribe => Reply::Ok,
            Command::SamplesRange { from, to } => {
                Reply::Samples(store.samples(from, to).map_err(map_err)?)
            }
            Command::SampleRollups { bucket, from, to } => {
                Reply::Rollups(store.rollups(bucket, from, to).map_err(map_err)?)
            }
            Command::SetLiveMode { on } => {
                if on {
                    self.lease.renew(tokio::time::Instant::now());
                } else {
                    self.lease.clear();
                }
                Reply::Ok
            }
            Command::StartSpeedTest => Reply::SpeedTestStarted {
                run: self.speed()?.start(SpeedTrigger::Manual)?,
            },
            Command::CancelSpeedTest => {
                self.speed()?.cancel();
                Reply::Ok
            }
            Command::SpeedTests { limit } => {
                Reply::SpeedTests(store.speed_tests(limit).map_err(map_err)?)
            }
            Command::GetSettings => Reply::Settings(self.settings()),
            Command::SetSettings(s) => {
                store.set_settings(&s).map_err(map_err)?;
                let old = std::mem::replace(
                    &mut *self.settings.write().unwrap_or_else(|p| p.into_inner()),
                    s.clone(),
                );
                if old.router_adapter != s.router_adapter {
                    self.router.detect();
                }
                if (old.data_limit_gb, old.data_cycle_day) != (s.data_limit_gb, s.data_cycle_day) {
                    self.plan_changed(store, &s)?;
                }
                Reply::Settings(s)
            }
            Command::InternetUsage { range } => {
                let from = range_start(&jiff::ZonedDateTime::now(), range);
                Reply::InternetUsage(
                    store
                        .internet_usage(range.bucket(), from)
                        .map_err(map_err)?,
                )
            }
            Command::DataPlan => {
                let now = jiff::ZonedDateTime::now();
                let plan = plan::current(store, &self.settings(), &now).map_err(map_err)?;
                Reply::DataPlan(Box::new(plan))
            }
            Command::SetDataUsed { used } => {
                let s = self.settings();
                let (start, _) = plan_cycle(&jiff::ZonedDateTime::now(), s.data_cycle_day);
                store.set_data_used(start, used).map_err(map_err)?;
                self.plan_changed(store, &s)?
            }
            Command::UsageSummary { range } => {
                let from = range_start(&jiff::ZonedDateTime::now(), range);
                let (apps, other) = store.usage_summary(from).map_err(map_err)?;
                Reply::UsageSummary(UsageSummary {
                    collecting: self.usage.collecting(),
                    apps,
                    other,
                })
            }
            Command::UsageSeries { range } => {
                let from = range_start(&jiff::ZonedDateTime::now(), range);
                Reply::UsageSeries(store.usage_series(range.bucket(), from).map_err(map_err)?)
            }
            Command::UsageApp { app, range } => {
                let from = range_start(&jiff::ZonedDateTime::now(), range);
                Reply::UsagePoints(
                    store
                        .usage_app(app, range.bucket(), from)
                        .map_err(map_err)?,
                )
            }
            Command::DeviceUsageSummary { range } => {
                let from = range_start(&jiff::ZonedDateTime::now(), range);
                Reply::DeviceUsage(store.device_usage_summary(from).map_err(map_err)?)
            }
            Command::DeviceUsageSeries { range } => {
                let from = range_start(&jiff::ZonedDateTime::now(), range);
                Reply::UsageSeries(
                    store
                        .device_usage_series(range.bucket(), from)
                        .map_err(map_err)?,
                )
            }
            Command::DeviceUsage { device, range } => {
                let from = range_start(&jiff::ZonedDateTime::now(), range);
                Reply::UsagePoints(
                    store
                        .device_usage(device, range.bucket(), from)
                        .map_err(map_err)?,
                )
            }
            Command::AnswerNetwork { gateway, scan } => {
                self.answer_network(&mut eng, gateway, scan)?
            }
            Command::WakeDevice { .. }
            | Command::Networks
            | Command::RouterStatus
            | Command::SetRouterCredentials(_)
            | Command::ClearRouterCredentials
            | Command::GenerateRouterKey
            | Command::DetectRouter
            | Command::ApplyUpdate { .. } => unreachable!("handled above"),
        };
        Ok(reply)
    }

    fn updated(&self, d: lanhawk_core::Device) -> Reply {
        self.emit(Event::DeviceUpdated(d.clone()));
        Reply::Device(d)
    }

    /// The user changed the plan or its count: alerts start over, and the app
    /// gets the new numbers at once.
    fn plan_changed(&self, store: &mut Store, s: &Settings) -> Result<Reply, IpcError> {
        store.reset_data_alerts(Timestamp::now()).map_err(map_err)?;
        let plan = plan::current(store, s, &jiff::ZonedDateTime::now()).map_err(map_err)?;
        let plan = Box::new(plan);
        self.emit(Event::DataPlan(plan.clone()));
        Ok(Reply::DataPlan(plan))
    }
}

fn map_err(e: StoreError) -> IpcError {
    match e {
        StoreError::NotFound(_) | StoreError::AppNotFound(_) => IpcError::NotFound,
        StoreError::Invalid(msg) => IpcError::Invalid(msg.to_owned()),
        StoreError::Sqlite(e) => {
            tracing::error!(error = %e, "store error");
            IpcError::Internal
        }
    }
}

#[cfg(windows)]
impl lanhawk_ipc::win::Handler for Handlers {
    fn handle(&self, cmd: Command) -> Result<Reply, IpcError> {
        Handlers::handle(self, cmd)
    }

    fn handle_from(&self, cmd: Command, client_pid: Option<u32>) -> Result<Reply, IpcError> {
        match cmd {
            Command::ApplyUpdate { path, signature } => {
                self.apply_update(&path, &signature, client_pid)
            }
            other => Handlers::handle(self, other),
        }
    }

    fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::*;
    use lanhawk_ipc::{Command, IpcError, Reply};
    use lanhawk_scan::{DiscoveryEngine, ScanReport};
    use lanhawk_store::Store;
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::Mutex;

    fn setup() -> (Handlers, broadcast::Receiver<Event>, DeviceId, DeviceId) {
        let mut engine = DiscoveryEngine::new(Store::open_in_memory().unwrap());
        let obs = |m: &str| Observation {
            mac: m.parse().unwrap(),
            ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, 3)),
            hostname: None,
            vendor: None,
            type_hint: TypeGuess::UNKNOWN,
            source: ObservationSource::Arp,
        };
        let events = engine
            .apply(&ScanReport {
                observations: vec![obs("da:00:00:00:00:01"), obs("da:00:00:00:00:02")],
                complete_sweep: true,
                at: Timestamp(0),
            })
            .unwrap();
        let ids: Vec<DeviceId> = events
            .iter()
            .filter_map(|e| match e {
                Event::NewDevice(d) => Some(d.id),
                _ => None,
            })
            .collect();
        let (tx, rx) = broadcast::channel(16);
        let router = RouterControl::new(std::path::Path::new("unused"), tx.clone());
        let h = Handlers::new(
            Arc::new(Mutex::new(engine)),
            tx,
            Arc::new(LiveLease::default()),
            None,
            Arc::new(RwLock::new(Settings::default())),
            Arc::new(crate::usage::UsageState::default()),
            router,
            NetworkGate::new(Default::default()),
        );
        (h, rx, ids[0], ids[1])
    }

    #[test]
    fn an_answer_counts_only_for_a_network_this_pc_is_on() {
        use lanhawk_scan::network::Neighbor;
        use lanhawk_scan::subnet::{IfInfo, Ipv4Net};
        let (h, _, _, _) = setup();
        let ip = Ipv4Addr::new(192, 168, 1, 1);
        let gateway = |last| GatewayInfo {
            ip,
            mac: Mac([2, 0, 0, 0, 0, last]),
        };
        let (here, elsewhere) = (gateway(1), gateway(2));
        let adapter = IfInfo {
            index: 1,
            if_type: 71,
            up: true,
            mac: None,
            ipv4: vec![Ipv4Net {
                addr: Ipv4Addr::new(192, 168, 1, 9),
                prefix: 24,
            }],
            gateway: Some(ip),
            dns: vec![],
            name: "Wi-Fi".into(),
        };
        let row = Neighbor {
            if_index: 1,
            ip: IpAddr::V4(ip),
            mac: here.mac,
            reachable: true,
            confirmed: std::time::Duration::ZERO,
            fixed: false,
        };
        h.gate.look(vec![adapter], &[row]);
        let answer = |gateway, scan| h.handle(Command::AnswerNetwork { gateway, scan });
        let scan = || match h.handle(Command::Networks) {
            Ok(Reply::Networks(n)) => n[0].scan,
            r => panic!("{r:?}"),
        };
        let saved = || {
            let engine = h.engine();
            let eng = engine.lock().unwrap();
            eng.registry().network_answers().unwrap()
        };
        assert_eq!(scan(), None);
        assert!(matches!(answer(elsewhere, true), Err(IpcError::Invalid(_))));
        assert!(saved().is_empty());

        assert_eq!(answer(here, true), Ok(Reply::Ok));
        assert_eq!(scan(), Some(true));
        assert_eq!(saved().get(&here), Some(&true));
        // Whoever is there already raises no alert.
        let events = h
            .engine()
            .lock()
            .unwrap()
            .apply(&ScanReport {
                observations: vec![Observation {
                    mac: "da:00:00:00:00:03".parse().unwrap(),
                    ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, 7)),
                    hostname: None,
                    vendor: None,
                    type_hint: TypeGuess::UNKNOWN,
                    source: ObservationSource::Arp,
                }],
                complete_sweep: true,
                at: Timestamp(1),
            })
            .unwrap();
        assert!(events.iter().any(|e| matches!(e, Event::NewDevice(_))));
        assert!(!events.iter().any(|e| matches!(e, Event::Alert(_))));

        assert_eq!(answer(here, false), Ok(Reply::Ok));
        assert_eq!(scan(), Some(false));
        assert_eq!(saved().get(&here), Some(&false));
    }

    #[test]
    fn samples_range_reads_store() {
        let (h, _, _, _) = setup();
        let s = |ts| Sample {
            ts: Timestamp(ts),
            target: "gateway".into(),
            kind: SampleKind::Ping,
            ms: Some(2.0),
            jitter_ms: None,
            loss: Some(0.0),
        };
        h.engine()
            .lock()
            .unwrap()
            .registry_mut()
            .insert_samples(&[s(10), s(20)])
            .unwrap();
        let r = h.handle(Command::SamplesRange {
            from: Timestamp(0),
            to: Timestamp(100),
        });
        assert_eq!(r, Ok(Reply::Samples(vec![s(10), s(20)])));
    }

    #[test]
    fn set_settings_persists_and_updates_memory() {
        let (h, _, _, _) = setup();
        let want = Settings {
            probe_host: Some("nas.lan".into()),
            speedtest_every_hours: Some(3),
            ..Settings::default()
        };
        assert_eq!(
            h.handle(Command::SetSettings(want.clone())),
            Ok(Reply::Settings(want.clone()))
        );
        assert_eq!(
            h.handle(Command::GetSettings),
            Ok(Reply::Settings(want.clone()))
        );
        assert_eq!(*h.settings.read().unwrap(), want);
        assert_eq!(
            h.engine().lock().unwrap().registry().settings().unwrap(),
            want
        );
    }

    #[test]
    fn set_live_mode_renews_lease() {
        let (h, _, _, _) = setup();
        let now = tokio::time::Instant::now();
        assert_eq!(h.handle(Command::SetLiveMode { on: true }), Ok(Reply::Ok));
        assert!(h.lease.is_live(now));
        assert_eq!(h.handle(Command::SetLiveMode { on: false }), Ok(Reply::Ok));
        assert!(!h.lease.is_live(now));
    }

    #[test]
    fn speed_commands_without_server_are_internal() {
        let (h, _, _, _) = setup();
        assert_eq!(h.handle(Command::StartSpeedTest), Err(IpcError::Internal));
        assert_eq!(h.handle(Command::CancelSpeedTest), Err(IpcError::Internal));
        assert_eq!(
            h.handle(Command::SpeedTests { limit: 5 }),
            Ok(Reply::SpeedTests(vec![]))
        );
    }

    #[test]
    fn list_devices_returns_all() {
        let (h, _, _, _) = setup();
        assert!(matches!(h.handle(Command::ListDevices), Ok(Reply::Devices(d)) if d.len() == 2));
    }

    #[test]
    fn set_label_broadcasts_device_updated() {
        let (h, mut rx, a, _) = setup();
        let r = h
            .handle(Command::SetLabel {
                id: a,
                label: Some("TV".into()),
            })
            .unwrap();
        assert!(matches!(&r, Reply::Device(d) if d.label.as_deref() == Some("TV")));
        assert!(matches!(rx.try_recv().unwrap(), Event::DeviceUpdated(d) if d.id == a));
    }

    #[test]
    fn own_type_stays_until_the_user_goes_back_to_automatic() {
        let (h, mut rx, a, _) = setup();
        let set = |device_type| {
            let cmd = Command::SetDeviceType { id: a, device_type };
            let Ok(Reply::Device(d)) = h.handle(cmd) else {
                panic!("expected a device")
            };
            (d.device_type, d.type_by_user)
        };
        assert_eq!(set(Some(DeviceType::Camera)), (DeviceType::Camera, true));
        assert!(matches!(rx.try_recv().unwrap(), Event::DeviceUpdated(d) if d.type_by_user));
        // At the gateway's address, so automatic means router.
        h.engine()
            .lock()
            .unwrap()
            .set_gateways(vec![IpAddr::V4(Ipv4Addr::new(192, 168, 1, 3))]);
        assert_eq!(set(None), (DeviceType::Router, false));
    }

    #[test]
    fn only_an_offline_device_can_be_forgotten() {
        let (h, mut rx, a, _) = setup();
        assert_eq!(
            h.handle(Command::ForgetDevice { id: a }),
            Err(IpcError::Invalid("the device is online".into()))
        );
        h.engine()
            .lock()
            .unwrap()
            .registry_mut()
            .mark_offline(a, Timestamp(5))
            .unwrap();
        assert_eq!(h.handle(Command::ForgetDevice { id: a }), Ok(Reply::Ok));
        assert_eq!(rx.try_recv().unwrap(), Event::DeviceForgotten { id: a });
        assert!(matches!(h.handle(Command::ListDevices), Ok(Reply::Devices(d)) if d.len() == 1));
    }

    #[test]
    fn waking_an_unknown_device_is_not_found() {
        let (h, ..) = setup();
        assert_eq!(
            h.handle(Command::WakeDevice { id: DeviceId(999) }),
            Err(IpcError::NotFound)
        );
    }

    #[test]
    fn activity_lists_alerts_and_outages() {
        let (h, ..) = setup();
        let outage = h
            .engine()
            .lock()
            .unwrap()
            .registry_mut()
            .begin_outage(OutageScope::Internet, Timestamp(7))
            .unwrap();
        let (from, to) = (Timestamp(0), Timestamp(10));
        let r = h.handle(Command::Alerts { from, to });
        assert!(matches!(r, Ok(Reply::Alerts(a)) if a.len() == 2));
        assert_eq!(
            h.handle(Command::Outages { from, to }),
            Ok(Reply::Outages(vec![outage]))
        );
    }

    #[test]
    fn data_plan_follows_settings_and_the_users_correction() {
        let (h, mut rx, ..) = setup();
        let plan = |r| match r {
            Ok(Reply::DataPlan(p)) => p,
            r => panic!("{r:?}"),
        };
        let first = plan(h.handle(Command::DataPlan));
        assert_eq!((first.used, first.limit), (0, None));
        h.handle(Command::SetSettings(Settings {
            data_limit_gb: Some(50),
            ..Settings::default()
        }))
        .unwrap();
        assert!(matches!(
            rx.try_recv().unwrap(),
            Event::DataPlan(p) if p.limit == Some(50_000_000_000)
        ));
        let fixed = plan(h.handle(Command::SetDataUsed { used: Some(7) }));
        assert_eq!((fixed.used, fixed.corrected), (7, true));
        assert_eq!(rx.try_recv().unwrap(), Event::DataPlan(fixed));
        let undone = plan(h.handle(Command::SetDataUsed { used: None }));
        assert_eq!((undone.used, undone.corrected), (0, false));
    }

    #[test]
    fn changing_another_setting_leaves_the_plan_alone() {
        let (h, mut rx, ..) = setup();
        h.handle(Command::SetSettings(Settings {
            check_updates: false,
            ..Settings::default()
        }))
        .unwrap();
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn internet_usage_of_this_pc() {
        let (h, ..) = setup();
        let now = jiff::ZonedDateTime::now();
        let moved = ByteCounts {
            bytes_in: 3,
            bytes_out: 4,
        };
        h.engine()
            .lock()
            .unwrap()
            .registry_mut()
            .add_pc_internet(
                lanhawk_usage::hour_start(&now),
                lanhawk_usage::day_start(&now),
                moved,
            )
            .unwrap();
        let r = h.handle(Command::InternetUsage {
            range: UsageRange::Month,
        });
        let Ok(Reply::InternetUsage(u)) = r else {
            panic!("{r:?}")
        };
        assert_eq!(u.source, DataSource::ThisPc);
        assert_eq!((u.points[0].bytes_in, u.points[0].bytes_out), (3, 4));
    }

    #[test]
    fn merge_broadcasts_merged() {
        let (h, mut rx, a, b) = setup();
        let r = h
            .handle(Command::MergeDevices { from: a, into: b })
            .unwrap();
        assert!(matches!(&r, Reply::Device(d) if d.id == b));
        assert_eq!(
            rx.try_recv().unwrap(),
            Event::DevicesMerged { from: a, into: b }
        );
        assert!(matches!(rx.try_recv().unwrap(), Event::DeviceUpdated(d) if d.id == b));
    }

    #[test]
    fn unknown_device_returns_not_found() {
        let (h, _, _, _) = setup();
        let r = h.handle(Command::SetPinned {
            id: DeviceId(999),
            pinned: true,
        });
        assert_eq!(r, Err(IpcError::NotFound));
    }

    #[test]
    fn invalid_merge_maps_to_invalid() {
        let (h, _, a, b) = setup();
        h.handle(Command::MergeDevices { from: a, into: b })
            .unwrap();
        let r = h.handle(Command::MergeDevices { from: a, into: b });
        assert!(matches!(r, Err(IpcError::Invalid(_))));
    }

    #[test]
    fn alerts_listed_and_marked() {
        let (h, _, _, _) = setup();
        let Reply::Alerts(alerts) = h.handle(Command::UnshownAlerts).unwrap() else {
            panic!()
        };
        assert_eq!(alerts.len(), 2);
        let ids = alerts.iter().map(|a| a.id).collect();
        assert_eq!(
            h.handle(Command::MarkAlertsShown { ids }).unwrap(),
            Reply::Ok
        );
        assert!(matches!(h.handle(Command::UnshownAlerts), Ok(Reply::Alerts(a)) if a.is_empty()));
    }

    #[test]
    fn presence_query() {
        let (h, _, a, _) = setup();
        let r = h.handle(Command::DevicePresence {
            id: a,
            from: Timestamp(0),
            to: Timestamp(10),
        });
        assert_eq!(r, Ok(Reply::Presence(vec![(Timestamp(0), None)])));
    }

    #[test]
    fn collector_down_reports_not_collecting() {
        let (h, ..) = setup();
        let r = h.handle(Command::UsageSummary {
            range: UsageRange::Today,
        });
        let Ok(Reply::UsageSummary(s)) = r else {
            panic!("{r:?}")
        };
        assert!(!s.collecting);
        assert!(s.apps.is_empty());
        h.usage.set_collecting(true);
        let Ok(Reply::UsageSummary(s)) = h.handle(Command::UsageSummary {
            range: UsageRange::Week,
        }) else {
            panic!()
        };
        assert!(s.collecting);
    }

    #[test]
    fn usage_series_and_app() {
        let (h, ..) = setup();
        let id = {
            let eng = h.engine();
            let mut eng = eng.lock().unwrap();
            let store = eng.registry_mut();
            let id = store.app_id("a", "A", None).unwrap();
            let now = jiff::ZonedDateTime::now();
            store
                .add_usage(
                    lanhawk_usage::hour_start(&now),
                    lanhawk_usage::day_start(&now),
                    &[(
                        id,
                        ByteCounts {
                            bytes_in: 3,
                            bytes_out: 4,
                        },
                    )],
                )
                .unwrap();
            id
        };
        let Ok(Reply::UsageSeries(s)) = h.handle(Command::UsageSeries {
            range: UsageRange::Month,
        }) else {
            panic!()
        };
        assert_eq!(s.bucket, RollupBucket::Day);
        assert_eq!(s.series[0].totals, vec![7]);
        let Ok(Reply::UsagePoints(p)) = h.handle(Command::UsageApp {
            app: id,
            range: UsageRange::Today,
        }) else {
            panic!()
        };
        assert_eq!(p.len(), 1);
    }

    #[test]
    fn device_usage_commands() {
        let (h, _, a, _) = setup();
        let range = UsageRange::Today;
        assert_eq!(
            h.handle(Command::DeviceUsageSummary { range }),
            Ok(Reply::DeviceUsage(vec![]))
        );
        assert_eq!(
            h.handle(Command::DeviceUsage { device: a, range }),
            Ok(Reply::UsagePoints(vec![]))
        );
        assert_eq!(
            h.handle(Command::DeviceUsage {
                device: DeviceId(999),
                range
            }),
            Err(IpcError::NotFound)
        );
    }

    #[test]
    fn router_commands_without_a_router() {
        let (h, ..) = setup();
        assert_eq!(
            h.handle(Command::RouterStatus),
            Ok(Reply::RouterStatus(Box::default()))
        );
        assert_eq!(h.handle(Command::DetectRouter), Ok(Reply::Ok));
        assert!(matches!(
            h.handle(Command::GenerateRouterKey),
            Err(IpcError::Invalid(_))
        ));
    }

    #[test]
    fn usage_app_not_found() {
        let (h, ..) = setup();
        let r = h.handle(Command::UsageApp {
            app: AppId(999),
            range: UsageRange::Today,
        });
        assert_eq!(r, Err(IpcError::NotFound));
    }
}
