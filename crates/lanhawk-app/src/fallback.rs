//! Fallback live mode: when the helper is unreachable the app scans by itself
//! into memory. Nothing is saved, so edits are refused.

use lanhawk_core::registry::MemoryRegistry;
use lanhawk_core::{ByteCounts, Event, Settings, UsageSeries, UsageSummary};
use lanhawk_ipc::{Command, Reply};
use lanhawk_scan::{DiscoveryEngine, ScanReport};
use std::net::IpAddr;
use std::sync::Mutex;

pub const NEEDS_SERVICE: &str = "Needs the background service. Repair it to save changes.";

pub struct Fallback {
    engine: Mutex<DiscoveryEngine<MemoryRegistry>>,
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
        }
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
            Command::UnshownAlerts => Reply::Alerts(vec![]),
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
            // Router logins are the service's; without it there is no adapter.
            Command::RouterStatus => Reply::RouterStatus(Box::default()),
            Command::SetLabel { .. }
            | Command::SetPinned { .. }
            | Command::SetTrusted { .. }
            | Command::MergeDevices { .. }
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
                type_hint: None,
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
        ] {
            assert_eq!(f.handle(cmd), Err(NEEDS_SERVICE.to_owned()));
        }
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
