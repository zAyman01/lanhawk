//! Executes IPC commands against the store and broadcasts resulting events.

use lanhawk_core::Event;
use lanhawk_ipc::{Command, IpcError, Reply};
use lanhawk_scan::DiscoveryEngine;
use lanhawk_store::{Store, StoreError};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::broadcast;

pub type SharedEngine = Arc<Mutex<DiscoveryEngine<Store>>>;

pub struct Handlers {
    engine: SharedEngine,
    events: broadcast::Sender<Event>,
}

impl Handlers {
    pub fn new(engine: DiscoveryEngine<Store>, events: broadcast::Sender<Event>) -> Self {
        Handlers {
            engine: Arc::new(Mutex::new(engine)),
            events,
        }
    }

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
            _ => return Err(IpcError::Invalid("not supported yet".into())),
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
        StoreError::NotFound(_) => IpcError::NotFound,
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
        (Handlers::new(engine, tx), rx, ids[0], ids[1])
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
}
