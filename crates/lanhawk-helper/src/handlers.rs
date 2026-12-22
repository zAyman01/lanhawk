//! Executes IPC commands against the store and broadcasts resulting events.

use crate::metrics::LiveLease;
use crate::router::RouterControl;
use crate::speed::SpeedControl;
use crate::update::Updater;
use crate::usage::UsageState;
use lanhawk_core::{Event, Settings, SpeedTrigger, UsageSummary};
use lanhawk_ipc::{Command, IpcError, Reply};
use lanhawk_scan::DiscoveryEngine;
use lanhawk_store::{Store, StoreError};
use lanhawk_usage::range_start;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use tokio::sync::broadcast;

pub type SharedEngine = Arc<Mutex<DiscoveryEngine<Store>>>;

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
    /// `None` in console mode: only the installed service can update itself.
    updater: Option<Updater>,
}

impl Handlers {
    pub fn new(
        engine: SharedEngine,
        events: broadcast::Sender<Event>,
        lease: Arc<LiveLease>,
        speed: Option<Arc<SpeedControl>>,
        settings: Arc<RwLock<Settings>>,
        usage: Arc<UsageState>,
        router: Arc<RouterControl>,
    ) -> Self {
        Handlers {
            engine,
            events,
            lease,
            speed,
            settings,
            usage,
            router,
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

    fn lock(&self) -> MutexGuard<'_, DiscoveryEngine<Store>> {
        // A panic while holding the lock leaves SQLite consistent (transactions
        // roll back), so keep serving rather than poisoning the helper.
        self.engine.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn emit(&self, e: Event) {
        // No subscribers is fine.
        let _ = self.events.send(e);
    }

    pub fn handle(&self, cmd: Command) -> Result<Reply, IpcError> {
        // The router's own state needs no database, so it never waits for one.
        match cmd {
            Command::RouterStatus => Ok(Reply::RouterStatus(Box::new(self.router.status()))),
            Command::SetRouterCredentials(c) => self.router.set_credentials(c).map(|()| Reply::Ok),
            Command::ClearRouterCredentials => self.router.clear_credentials().map(|()| Reply::Ok),
            Command::GenerateRouterKey => self.router.public_key().map(Reply::RouterKey),
            Command::DetectRouter => {
                self.router.detect();
                Ok(Reply::Ok)
            }
            Command::ApplyUpdate { path, signature } => match &self.updater {
                Some(u) => u.apply(&path, &signature).map(|()| Reply::Ok),
                None => Err(IpcError::Invalid(
                    "updates need the installed service".into(),
                )),
            },
            other => self.handle_store(other),
        }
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
            Command::MergeDevices { from, into } => {
                let d = store.merge(from, into).map_err(map_err)?;
                self.emit(Event::DevicesMerged { from, into });
                self.updated(d)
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
            Command::GetSettings => Reply::Settings(
                self.settings
                    .read()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone(),
            ),
            Command::SetSettings(s) => {
                store.set_settings(&s).map_err(map_err)?;
                let old = std::mem::replace(
                    &mut *self.settings.write().unwrap_or_else(|p| p.into_inner()),
                    s.clone(),
                );
                if old.router_adapter != s.router_adapter {
                    self.router.detect();
                }
                Reply::Settings(s)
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
            Command::RouterStatus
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

    fn setup() -> (Handlers, broadcast::Receiver<Event>, DeviceId, DeviceId) {
        let mut engine = DiscoveryEngine::new(Store::open_in_memory().unwrap());
        let obs = |m: &str| Observation {
            mac: m.parse().unwrap(),
            ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, 3)),
            hostname: None,
            vendor: None,
            type_hint: None,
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
        );
        (h, rx, ids[0], ids[1])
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
