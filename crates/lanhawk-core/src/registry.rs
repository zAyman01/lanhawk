//! Where discovered devices are recorded: the helper's SQLite store, or an
//! in-memory map for the app's fallback live mode.

use crate::{
    Alert, AlertKind, Device, DeviceId, Mac, Observation, ObserveOutcome, Timestamp, TypeGuess,
    TypeSource,
};
use std::collections::HashMap;
use std::convert::Infallible;

pub trait DeviceRegistry {
    type Error: std::error::Error + Send + Sync + 'static;

    /// Records a sighting. The type changes only when `guess` comes from a
    /// stronger source than the stored one.
    fn observe(
        &mut self,
        obs: &Observation,
        guess: TypeGuess,
        now: Timestamp,
    ) -> Result<ObserveOutcome, Self::Error>;
    fn mark_offline(&mut self, id: DeviceId, at: Timestamp) -> Result<(), Self::Error>;
    fn online_devices(&self) -> Result<Vec<DeviceId>, Self::Error>;
    fn last_alert_at(&self, id: DeviceId) -> Result<Option<Timestamp>, Self::Error>;
    fn record_alert(
        &mut self,
        id: DeviceId,
        kind: AlertKind,
        at: Timestamp,
    ) -> Result<Alert, Self::Error>;
}

/// Volatile registry: no history, no merges. Used when the helper is down.
#[derive(Debug, Default)]
pub struct MemoryRegistry {
    devices: Vec<Device>,
    /// Where each device's type came from, by the same index.
    type_sources: Vec<TypeSource>,
    by_mac: HashMap<Mac, DeviceId>,
    alerts: Vec<Alert>,
}

impl MemoryRegistry {
    pub fn devices(&self) -> Vec<Device> {
        self.devices.clone()
    }

    pub fn set_trusted(&mut self, id: DeviceId, trusted: bool) -> Option<Device> {
        let d = self.get_mut(id)?;
        d.trusted = trusted;
        Some(d.clone())
    }

    fn get_mut(&mut self, id: DeviceId) -> Option<&mut Device> {
        usize::try_from(id.0 - 1)
            .ok()
            .and_then(|i| self.devices.get_mut(i))
    }
}

impl DeviceRegistry for MemoryRegistry {
    type Error = Infallible;

    fn observe(
        &mut self,
        obs: &Observation,
        guess: TypeGuess,
        now: Timestamp,
    ) -> Result<ObserveOutcome, Infallible> {
        if let Some(&id) = self.by_mac.get(&obs.mac) {
            let i = (id.0 - 1) as usize;
            let (d, source) = (&mut self.devices[i], &mut self.type_sources[i]);
            let before = d.clone();
            let came_online = !d.online;
            d.online = true;
            d.ip = Some(obs.ip);
            d.last_seen = d.last_seen.max(now);
            if obs.hostname.is_some() {
                d.hostname.clone_from(&obs.hostname);
            }
            if obs.vendor.is_some() {
                d.vendor.clone_from(&obs.vendor);
            }
            if guess.source > *source {
                d.device_type = guess.device_type;
                *source = guess.source;
            }
            return Ok(ObserveOutcome {
                changed: !d.same_details(&before),
                device: d.clone(),
                is_new: false,
                came_online,
            });
        }
        let id = DeviceId(self.devices.len() as i64 + 1);
        let device = Device {
            id,
            mac: obs.mac,
            private_mac: obs.mac.is_private(),
            ip: Some(obs.ip),
            hostname: obs.hostname.clone(),
            vendor: obs.vendor.clone(),
            device_type: guess.device_type,
            type_by_user: false,
            first_seen: now,
            last_seen: now,
            online: true,
            label: None,
            pinned: false,
            trusted: obs.is_this_pc(),
            merged_into: None,
        };
        self.devices.push(device.clone());
        self.type_sources.push(guess.source);
        self.by_mac.insert(obs.mac, id);
        Ok(ObserveOutcome {
            device,
            is_new: true,
            came_online: true,
            changed: true,
        })
    }

    fn mark_offline(&mut self, id: DeviceId, _at: Timestamp) -> Result<(), Infallible> {
        if let Some(d) = self.get_mut(id) {
            d.online = false;
        }
        Ok(())
    }

    fn online_devices(&self) -> Result<Vec<DeviceId>, Infallible> {
        Ok(self
            .devices
            .iter()
            .filter(|d| d.online)
            .map(|d| d.id)
            .collect())
    }

    fn last_alert_at(&self, id: DeviceId) -> Result<Option<Timestamp>, Infallible> {
        Ok(self
            .alerts
            .iter()
            .filter(|a| a.device == Some(id))
            .map(|a| a.ts)
            .max())
    }

    fn record_alert(
        &mut self,
        id: DeviceId,
        kind: AlertKind,
        at: Timestamp,
    ) -> Result<Alert, Infallible> {
        let alert = Alert {
            id: self.alerts.len() as i64 + 1,
            ts: at,
            device: Some(id),
            kind,
            value: None,
            shown: false,
        };
        self.alerts.push(alert.clone());
        Ok(alert)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeviceType, ObservationSource};
    use std::net::{IpAddr, Ipv4Addr};

    const SEEN: Observation = Observation {
        mac: Mac([0, 1, 2, 3, 4, 5]),
        ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)),
        hostname: None,
        vendor: None,
        type_hint: TypeGuess::UNKNOWN,
        source: ObservationSource::Arp,
    };

    #[test]
    fn only_a_stronger_source_changes_the_type() {
        let mut r = MemoryRegistry::default();
        for (device_type, source, want) in [
            (DeviceType::Phone, TypeSource::Hostname, DeviceType::Phone),
            (DeviceType::Tv, TypeSource::Vendor, DeviceType::Phone),
            // Two hints of the same kind would take turns forever.
            (DeviceType::Tv, TypeSource::Hostname, DeviceType::Phone),
            (
                DeviceType::Printer,
                TypeSource::Service,
                DeviceType::Printer,
            ),
        ] {
            let guess = TypeGuess {
                device_type,
                source,
            };
            let seen = r.observe(&SEEN, guess, Timestamp(1)).unwrap();
            assert_eq!(seen.device.device_type, want, "{device_type:?} {source:?}");
        }
    }

    #[test]
    fn a_clock_set_back_does_not_turn_last_seen_back() {
        let mut r = MemoryRegistry::default();
        let at = |r: &mut MemoryRegistry, t| r.observe(&SEEN, TypeGuess::UNKNOWN, Timestamp(t));
        at(&mut r, 100).unwrap();
        let seen = at(&mut r, 50).unwrap();
        assert_eq!(seen.device.last_seen, Timestamp(100));
    }
}
