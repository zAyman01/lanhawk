//! Turns scan reports into device events and alerts.

use crate::ScanReport;
use crate::{oui, typeguess};
use lanhawk_core::registry::DeviceRegistry;
use lanhawk_core::{AlertKind, DeviceId, Event, Observation};
use std::collections::HashSet;
use std::net::IpAddr;

/// An untrusted device alerts at most once per this period (FR-5).
const ALERT_COOLDOWN_MS: i64 = 3_600_000;

#[derive(Debug)]
pub struct DiscoveryEngine<R: DeviceRegistry> {
    registry: R,
    gateways: Vec<IpAddr>,
    baseline: bool,
}

impl<R: DeviceRegistry> DiscoveryEngine<R> {
    pub fn new(registry: R) -> Self {
        DiscoveryEngine {
            registry,
            gateways: Vec::new(),
            baseline: false,
        }
    }

    pub fn registry(&self) -> &R {
        &self.registry
    }

    pub fn registry_mut(&mut self) -> &mut R {
        &mut self.registry
    }

    /// After a helper restart every device starts offline, so the first
    /// reports would call each untrusted device "back online". Until the
    /// next complete sweep, untrusted-online alerts are not raised.
    pub fn start_baseline(&mut self) {
        self.baseline = true;
    }

    /// Gateway addresses; devices at these are typed as routers.
    pub fn set_gateways(&mut self, gateways: Vec<IpAddr>) {
        self.gateways = gateways;
    }

    pub fn apply(&mut self, report: &ScanReport) -> Result<Vec<Event>, R::Error> {
        let mut events = Vec::new();
        let mut seen: HashSet<DeviceId> = HashSet::new();
        for obs in &report.observations {
            let obs = Observation {
                vendor: obs
                    .vendor
                    .clone()
                    .or_else(|| oui::vendor(&obs.mac).map(str::to_owned)),
                ..obs.clone()
            };
            let device_type = typeguess::guess_type(
                obs.vendor.as_deref(),
                obs.hostname.as_deref(),
                obs.type_hint,
                self.gateways.contains(&obs.ip),
            );
            let out = self.registry.observe(&obs, device_type, report.at)?;
            let d = out.device;
            seen.insert(d.id);
            if out.is_new {
                let id = d.id;
                let trusted = d.trusted;
                events.push(Event::NewDevice(d));
                if !trusted {
                    let a = self
                        .registry
                        .record_alert(id, AlertKind::NewDevice, report.at)?;
                    events.push(Event::Alert(a));
                }
            } else if out.came_online {
                let (id, trusted) = (d.id, d.trusted);
                events.push(Event::DeviceSeen(d));
                if !trusted && !self.baseline {
                    let cooled = match self.registry.last_alert_at(id)? {
                        None => true,
                        Some(t) => report.at.0 - t.0 >= ALERT_COOLDOWN_MS,
                    };
                    if cooled {
                        let a = self.registry.record_alert(
                            id,
                            AlertKind::UntrustedOnline,
                            report.at,
                        )?;
                        events.push(Event::Alert(a));
                    }
                }
            }
        }
        if report.complete_sweep {
            self.baseline = false;
            for id in self.registry.online_devices()? {
                if !seen.contains(&id) {
                    self.registry.mark_offline(id, report.at)?;
                    events.push(Event::DeviceLost { id, at: report.at });
                }
            }
        }
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScanReport;
    use lanhawk_core::registry::{DeviceRegistry, MemoryRegistry};
    use lanhawk_core::*;
    use std::net::{IpAddr, Ipv4Addr};

    fn obs(mac: &str) -> Observation {
        Observation {
            mac: mac.parse().unwrap(),
            ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)),
            hostname: None,
            vendor: None,
            type_hint: None,
            source: ObservationSource::Arp,
        }
    }

    fn sweep(at: i64, macs: &[&str]) -> ScanReport {
        ScanReport {
            observations: macs.iter().map(|m| obs(m)).collect(),
            complete_sweep: true,
            at: Timestamp(at),
        }
    }

    fn alerts(events: &[Event]) -> Vec<AlertKind> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Alert(a) => Some(a.kind),
                _ => None,
            })
            .collect()
    }

    const A: &str = "00:11:22:33:44:55";

    #[test]
    fn engine_fills_vendor_and_marks_gateway_router() {
        let mut e = DiscoveryEngine::new(MemoryRegistry::default());
        e.set_gateways(vec![IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))]);
        let ev = e.apply(&sweep(0, &["00:00:0c:12:34:56"])).unwrap();
        let Event::NewDevice(d) = &ev[0] else {
            panic!("{ev:?}")
        };
        assert!(d.vendor.as_deref().unwrap().contains("Cisco"));
        assert_eq!(d.device_type, DeviceType::Router);
    }

    #[test]
    fn new_device_emits_new_and_one_alert() {
        let mut e = DiscoveryEngine::new(MemoryRegistry::default());
        let ev = e.apply(&sweep(0, &[A])).unwrap();
        assert!(matches!(ev[0], Event::NewDevice(_)));
        assert_eq!(alerts(&ev), [AlertKind::NewDevice]);
        // Seen again while online: nothing to report.
        assert!(e.apply(&sweep(60_000, &[A])).unwrap().is_empty());
    }

    #[test]
    fn trusted_device_never_alerts() {
        let mut e = DiscoveryEngine::new(MemoryRegistry::default());
        let id = match &e.apply(&sweep(0, &[A])).unwrap()[0] {
            Event::NewDevice(d) => d.id,
            other => panic!("{other:?}"),
        };
        e.registry_mut().set_trusted(id, true).unwrap();
        for cycle in 1..10 {
            e.apply(&sweep(cycle * 7_200_000, &[])).unwrap();
            let ev = e.apply(&sweep(cycle * 7_200_000 + 60_000, &[A])).unwrap();
            assert!(alerts(&ev).is_empty());
            assert!(matches!(ev[0], Event::DeviceSeen(_)));
        }
    }

    #[test]
    fn untrusted_flapping_alerts_once_per_hour() {
        let mut e = DiscoveryEngine::new(MemoryRegistry::default());
        e.apply(&sweep(0, &[A])).unwrap(); // new_device alert at t=0
        let mut untrusted = 0;
        // Offline then online every 60 s for the rest of the hour.
        let mut t = 60_000;
        while t + 60_000 < 3_600_000 {
            e.apply(&sweep(t, &[])).unwrap();
            t += 60_000;
            untrusted += alerts(&e.apply(&sweep(t, &[A])).unwrap()).len();
            t += 60_000;
        }
        assert_eq!(untrusted, 0, "new_device alert counts toward the hour");
        e.apply(&sweep(3_600_000, &[])).unwrap();
        let ev = e.apply(&sweep(3_660_000, &[A])).unwrap();
        assert_eq!(alerts(&ev), [AlertKind::UntrustedOnline]);
        e.apply(&sweep(3_720_000, &[])).unwrap();
        assert!(alerts(&e.apply(&sweep(3_780_000, &[A])).unwrap()).is_empty());
    }

    #[test]
    fn restart_baseline_quiets_untrusted_online_until_first_sweep() {
        const B: &str = "00:11:22:33:44:66";
        let mut e = DiscoveryEngine::new(MemoryRegistry::default());
        e.apply(&sweep(0, &[A])).unwrap();
        // Helper restarts hours later: store marked everything offline.
        let id = e.registry_mut().online_devices().unwrap()[0];
        e.registry_mut().mark_offline(id, Timestamp(10)).unwrap();
        e.start_baseline();
        let h = 7 * 3_600_000;
        let partial = ScanReport {
            complete_sweep: false,
            ..sweep(h, &[A])
        };
        assert!(alerts(&e.apply(&partial).unwrap()).is_empty());
        // A genuinely new device still alerts during the baseline.
        let ev = e.apply(&sweep(h + 1_000, &[A, B])).unwrap();
        assert_eq!(alerts(&ev), [AlertKind::NewDevice]);
        // After the first full sweep, normal rules apply again.
        e.apply(&sweep(h + 60_000, &[B])).unwrap();
        let ev = e.apply(&sweep(h + 120_000, &[A, B])).unwrap();
        assert_eq!(alerts(&ev), [AlertKind::UntrustedOnline]);
    }

    #[test]
    fn partial_report_never_marks_offline() {
        let mut e = DiscoveryEngine::new(MemoryRegistry::default());
        e.apply(&sweep(0, &[A])).unwrap();
        let partial = ScanReport {
            observations: vec![],
            complete_sweep: false,
            at: Timestamp(10),
        };
        assert!(e.apply(&partial).unwrap().is_empty());
        assert_eq!(e.registry().online_devices().unwrap().len(), 1);
    }

    #[test]
    fn complete_sweep_marks_missing_offline() {
        let mut e = DiscoveryEngine::new(MemoryRegistry::default());
        e.apply(&sweep(0, &[A, "00:11:22:33:44:66"])).unwrap();
        let ev = e.apply(&sweep(60_000, &[A])).unwrap();
        assert_eq!(ev.len(), 1);
        assert!(matches!(
            ev[0],
            Event::DeviceLost {
                at: Timestamp(60_000),
                ..
            }
        ));
        assert_eq!(e.registry().online_devices().unwrap().len(), 1);
    }
}
