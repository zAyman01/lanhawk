//! Fallback live mode: when the helper is unreachable the app scans by itself
//! into memory. Nothing is saved, so edits are refused.

use lanhawk_core::registry::MemoryRegistry;
use lanhawk_core::{
    ByteCounts, DataSource, DeviceId, Event, GatewayInfo, InternetUsage, Network, Settings,
    UsageSeries, UsageSummary,
};
use lanhawk_ipc::{Command, Reply};
use lanhawk_scan::win::NetworkGate;
use lanhawk_scan::{DiscoveryEngine, ScanReport};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

pub const NEEDS_SERVICE: &str = "Needs the background service. Repair it to save changes.";

pub struct Fallback {
    engine: Mutex<DiscoveryEngine<MemoryRegistry>>,
    /// Knows the answers the service told, and those given here, until the
    /// app closes.
    gate: Arc<NetworkGate>,
    /// Answers given here that the service does not know yet.
    given: Mutex<HashMap<GatewayInfo, bool>>,
}

impl std::fmt::Debug for Fallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fallback").finish_non_exhaustive()
    }
}

impl Fallback {
    pub fn new() -> Self {
        Fallback {
            engine: Mutex::new(DiscoveryEngine::new(MemoryRegistry::default())),
            gate: NetworkGate::new(Default::default()),
            given: Mutex::default(),
        }
    }

    /// The app takes over from the service, or may scan from now on: what is
    /// there by now is no news.
    pub fn start(&self) {
        self.lock().start_baseline(true);
    }

    pub fn gate(&self) -> &Arc<NetworkGate> {
        &self.gate
    }

    fn answer_network(&self, gateway: GatewayInfo, scan: bool) -> Result<Reply, String> {
        if !self.gate.is_here(gateway) {
            return Err("This PC is not on that network now.".to_owned());
        }
        if scan {
            self.start();
        }
        self.gate.set_answer(gateway, scan);
        self.given().insert(gateway, scan);
        Ok(Reply::Ok)
    }

    fn given(&self) -> std::sync::MutexGuard<'_, HashMap<GatewayInfo, bool>> {
        self.given.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Remembers what the service says about these networks. Returns the
    /// answers it has to be told: one given here is newer than its own.
    pub fn settle(&self, networks: &[Network]) -> Vec<(GatewayInfo, bool)> {
        let mut given = self.given();
        let mut newer = Vec::new();
        for n in networks {
            match (given.get(&n.gateway), n.scan) {
                (Some(&here), there) if there != Some(here) => newer.push((n.gateway, here)),
                (_, Some(there)) => {
                    given.remove(&n.gateway);
                    self.gate.set_answer(n.gateway, there);
                }
                (_, None) => {}
            }
        }
        newer
    }

    /// The service has taken this answer over.
    pub fn told(&self, gateway: GatewayInfo) {
        self.given().remove(&gateway);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, DiscoveryEngine<MemoryRegistry>> {
        self.engine.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn apply(&self, report: &ScanReport, gateways: Vec<IpAddr>) -> Vec<Event> {
        let mut eng = self.lock();
        eng.set_gateways(gateways);
        match eng.apply(report) {
            Ok(events) => events,
            Err(never) => match never {},
        }
    }

    /// Answers what memory can answer; history and edits need the helper.
    pub fn handle(&self, cmd: Command) -> Result<Reply, String> {
        Ok(match cmd {
            Command::ListDevices => Reply::Devices(self.lock().registry().devices()),
            Command::DevicePresence { .. } => Reply::Presence(vec![]),
            Command::WakeDevice { id } => self.wake(id)?,
            Command::UnshownAlerts | Command::Alerts { .. } => Reply::Alerts(vec![]),
            Command::Outages { .. } => Reply::Outages(vec![]),
            Command::MarkAlertsShown { .. } | Command::Subscribe => Reply::Ok,
            // Fallback samples are live only (pushed as events), never stored.
            Command::SamplesRange { .. } => Reply::Samples(vec![]),
            Command::SampleRollups { .. } => Reply::Rollups(vec![]),
            Command::SpeedTests { .. } => Reply::SpeedTests(vec![]),
            Command::GetSettings => Reply::Settings(Settings::default()),
            // The fallback prober reads the app's own live flag.
            Command::SetLiveMode { .. } => Reply::Ok,
            // Usage history lives in the helper's store.
            Command::UsageSummary { .. } => Reply::UsageSummary(UsageSummary {
                collecting: false,
                apps: vec![],
                other: ByteCounts::default(),
            }),
            Command::UsageSeries { range } | Command::DeviceUsageSeries { range } => {
                Reply::UsageSeries(UsageSeries {
                    bucket: range.bucket(),
                    starts: vec![],
                    series: vec![],
                })
            }
            Command::UsageApp { .. } | Command::DeviceUsage { .. } => Reply::UsagePoints(vec![]),
            Command::DeviceUsageSummary { .. } => Reply::DeviceUsage(vec![]),
            Command::InternetUsage { .. } => Reply::InternetUsage(InternetUsage {
                source: DataSource::ThisPc,
                points: vec![],
            }),
            Command::Networks => Reply::Networks(self.gate.networks()),
            Command::AnswerNetwork { gateway, scan } => self.answer_network(gateway, scan)?,
            // Router logins are the service's; without it there is no adapter.
            Command::RouterStatus => Reply::RouterStatus(Box::default()),
            Command::SetLabel { .. }
            | Command::SetPinned { .. }
            | Command::SetTrusted { .. }
            | Command::MergeDevices { .. }
            | Command::SetDeviceType { .. }
            | Command::ForgetDevice { .. }
            | Command::DataPlan
            | Command::SetDataUsed { .. }
            | Command::StartSpeedTest
            | Command::CancelSpeedTest
            | Command::SetSettings(_)
            | Command::SetRouterCredentials(_)
            | Command::ClearRouterCredentials
            | Command::GenerateRouterKey
            | Command::DetectRouter
            | Command::ApplyUpdate { .. } => return Err(NEEDS_SERVICE.to_owned()),
        })
    }

    fn wake(&self, id: DeviceId) -> Result<Reply, String> {
        let devices = self.lock().registry().devices();
        let device = devices.iter().find(|d| d.id == id);
        let device = device.ok_or("This device is not known in the live view.")?;
        lanhawk_scan::win::wake(device.mac).map_err(|e| {
            tracing::warn!(error = %e, "wake-up packet not sent");
            "The wake-up signal could not be sent. Check this PC's network connection."
        })?;
        Ok(Reply::Ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::*;
    use std::net::Ipv4Addr;

    fn report(mac: &str) -> ScanReport {
        ScanReport {
            observations: vec![Observation {
                mac: mac.parse().unwrap(),
                ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)),
                hostname: Some("printer".into()),
                vendor: None,
                type_hint: TypeGuess::UNKNOWN,
                source: ObservationSource::Arp,
            }],
            complete_sweep: true,
            at: Timestamp(1_000),
        }
    }

    #[test]
    fn fallback_list_reflects_reports() {
        let f = Fallback::new();
        let events = f.apply(&report("da:00:00:00:00:07"), vec![]);
        assert!(events.iter().any(|e| matches!(e, Event::NewDevice(_))));
        let Ok(Reply::Devices(list)) = f.handle(Command::ListDevices) else {
            panic!("expected devices")
        };
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].mac.to_string(), "da:00:00:00:00:07");
        assert!(list[0].online);
    }

    #[test]
    fn devices_that_are_there_already_raise_no_alert() {
        let f = Fallback::new();
        let alerts = |mac| {
            let events = f.apply(&report(mac), vec![]);
            events.iter().any(|e| matches!(e, Event::Alert(_)))
        };
        f.start();
        assert!(!alerts("da:00:00:00:00:07"));
        assert!(alerts("da:00:00:00:00:08"));
        // The service ran in between and has reported this one.
        f.start();
        assert!(!alerts("da:00:00:00:00:09"));
    }

    #[test]
    fn answers_about_networks_are_kept_in_memory() {
        let f = Fallback::new();
        let gateway = GatewayInfo {
            ip: Ipv4Addr::new(192, 168, 1, 1),
            mac: "da:00:00:00:00:01".parse().unwrap(),
        };
        let answer = |scan| f.handle(Command::AnswerNetwork { gateway, scan });
        assert!(answer(true).is_err(), "not on that network");
        assert_eq!(f.handle(Command::Networks), Ok(Reply::Networks(vec![])));

        f.gate().look(
            vec![lanhawk_scan::subnet::IfInfo {
                index: 1,
                if_type: 71,
                up: true,
                mac: None,
                ipv4: vec![],
                gateway: Some(gateway.ip),
                dns: vec![],
                name: "Wi-Fi".into(),
            }],
            &[lanhawk_scan::network::Neighbor {
                if_index: 1,
                ip: gateway.ip.into(),
                mac: gateway.mac,
                reachable: true,
                confirmed: std::time::Duration::ZERO,
                fixed: false,
            }],
        );
        for scan in [true, false] {
            assert_eq!(answer(scan), Ok(Reply::Ok));
            let network = Network {
                gateway,
                adapters: vec!["Wi-Fi".into()],
                scan: Some(scan),
            };
            assert_eq!(
                f.handle(Command::Networks),
                Ok(Reply::Networks(vec![network]))
            );
            assert_eq!(f.given().get(&gateway), Some(&scan));
        }
    }

    #[test]
    fn an_answer_given_here_is_newer_than_that_of_the_service() {
        let f = Fallback::new();
        let gateway = GatewayInfo {
            ip: Ipv4Addr::new(192, 168, 1, 1),
            mac: "da:00:00:00:00:01".parse().unwrap(),
        };
        let says = |scan| {
            let adapters = vec!["Wi-Fi".into()];
            f.settle(&[Network {
                gateway,
                adapters,
                scan,
            }])
        };
        // The service told its answer: remembered, and nothing to pass on.
        assert_eq!(says(None), []);
        assert_eq!(says(Some(true)), []);
        assert_eq!(f.gate().answer(gateway), Some(true));
        // One that the service has forgotten is asked again, not passed on.
        assert_eq!(says(None), []);

        // Changed here meanwhile: the service has to be told, until it knows.
        f.given().insert(gateway, false);
        f.gate().set_answer(gateway, false);
        assert_eq!(says(None), [(gateway, false)]);
        assert_eq!(says(Some(true)), [(gateway, false)]);
        assert_eq!(f.gate().answer(gateway), Some(false));
        f.told(gateway);
        // From then on the service's answer is the newer one.
        assert_eq!(says(Some(true)), []);
        assert_eq!(f.gate().answer(gateway), Some(true));
    }

    #[test]
    fn fallback_usage_commands() {
        use lanhawk_core::{AppId, ByteCounts, UsageRange, UsageSeries, UsageSummary};
        let f = Fallback::new();
        assert_eq!(
            f.handle(Command::UsageSummary {
                range: UsageRange::Today
            }),
            Ok(Reply::UsageSummary(UsageSummary {
                collecting: false,
                apps: vec![],
                other: ByteCounts::default(),
            }))
        );
        assert_eq!(
            f.handle(Command::UsageSeries {
                range: UsageRange::Month
            }),
            Ok(Reply::UsageSeries(UsageSeries {
                bucket: RollupBucket::Day,
                starts: vec![],
                series: vec![],
            }))
        );
        assert_eq!(
            f.handle(Command::UsageApp {
                app: AppId(1),
                range: UsageRange::Week
            }),
            Ok(Reply::UsagePoints(vec![]))
        );
    }

    #[test]
    fn fallback_router_commands() {
        let f = Fallback::new();
        let range = UsageRange::Today;
        assert_eq!(
            f.handle(Command::RouterStatus),
            Ok(Reply::RouterStatus(Box::default()))
        );
        assert_eq!(
            f.handle(Command::DeviceUsageSummary { range }),
            Ok(Reply::DeviceUsage(vec![]))
        );
        for cmd in [
            Command::ClearRouterCredentials,
            Command::GenerateRouterKey,
            Command::DetectRouter,
            Command::SetRouterCredentials(RouterCredentials::SnmpCommunity {
                community: Secret("x".into()),
            }),
            Command::ApplyUpdate {
                path: String::new(),
                signature: String::new(),
            },
        ] {
            assert_eq!(f.handle(cmd), Err(NEEDS_SERVICE.to_owned()));
        }
    }

    #[test]
    fn fallback_metrics_commands() {
        let f = Fallback::new();
        let (from, to) = (Timestamp(0), Timestamp(60_000));
        assert_eq!(
            f.handle(Command::SamplesRange { from, to }),
            Ok(Reply::Samples(vec![]))
        );
        assert_eq!(
            f.handle(Command::SampleRollups {
                bucket: RollupBucket::Hour,
                from,
                to
            }),
            Ok(Reply::Rollups(vec![]))
        );
        assert_eq!(
            f.handle(Command::SpeedTests { limit: 10 }),
            Ok(Reply::SpeedTests(vec![]))
        );
        assert_eq!(
            f.handle(Command::GetSettings),
            Ok(Reply::Settings(Settings::default()))
        );
        assert_eq!(f.handle(Command::SetLiveMode { on: true }), Ok(Reply::Ok));
    }

    #[test]
    fn fallback_speed_and_settings_refused() {
        let f = Fallback::new();
        for cmd in [
            Command::StartSpeedTest,
            Command::CancelSpeedTest,
            Command::SetSettings(Settings::default()),
            Command::DataPlan,
            Command::SetDataUsed { used: Some(1) },
        ] {
            assert_eq!(f.handle(cmd), Err(NEEDS_SERVICE.to_owned()));
        }
    }

    #[test]
    fn fallback_has_no_history() {
        let f = Fallback::new();
        let (from, to) = (Timestamp(0), Timestamp(60_000));
        assert_eq!(
            f.handle(Command::Alerts { from, to }),
            Ok(Reply::Alerts(vec![]))
        );
        assert_eq!(
            f.handle(Command::Outages { from, to }),
            Ok(Reply::Outages(vec![]))
        );
        let Ok(Reply::InternetUsage(u)) = f.handle(Command::InternetUsage {
            range: UsageRange::Month,
        }) else {
            panic!("expected internet usage")
        };
        assert!(u.points.is_empty());
    }

    #[test]
    fn fallback_cannot_wake_an_unknown_device() {
        let f = Fallback::new();
        assert!(f.handle(Command::WakeDevice { id: DeviceId(7) }).is_err());
    }

    #[test]
    fn fallback_mutations_refused() {
        let f = Fallback::new();
        f.apply(&report("da:00:00:00:00:07"), vec![]);
        let id = DeviceId(1);
        for cmd in [
            Command::SetLabel {
                id,
                label: Some("x".into()),
            },
            Command::SetPinned { id, pinned: true },
            Command::SetTrusted { id, trusted: true },
            Command::SetDeviceType {
                id,
                device_type: Some(DeviceType::Tv),
            },
            Command::ForgetDevice { id },
            Command::MergeDevices {
                from: id,
                into: DeviceId(2),
            },
        ] {
            assert_eq!(f.handle(cmd), Err(NEEDS_SERVICE.to_owned()));
        }
        assert_eq!(
            f.handle(Command::DevicePresence {
                id,
                from: Timestamp(0),
                to: Timestamp(9)
            }),
            Ok(Reply::Presence(vec![]))
        );
    }
}
