//! Where discovered devices are recorded: the helper's SQLite store, or an
//! in-memory map for the app's fallback live mode.

use crate::{
    Alert, AlertKind, Device, DeviceId, DeviceType, Mac, Observation, ObserveOutcome, Timestamp,
};
use std::collections::HashMap;
use std::convert::Infallible;

pub trait DeviceRegistry {
    type Error: std::error::Error + Send + Sync + 'static;

    fn observe(
        &mut self,
        obs: &Observation,
        device_type: DeviceType,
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
        device_type: DeviceType,
        now: Timestamp,
    ) -> Result<ObserveOutcome, Infallible> {
        if let Some(&id) = self.by_mac.get(&obs.mac) {
            let d = self.get_mut(id).expect("indexed device exists");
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
            if d.device_type == DeviceType::Unknown {
                d.device_type = device_type;
            }
            return Ok(ObserveOutcome {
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
            device_type,
            first_seen: now,
            last_seen: now,
            online: true,
            label: None,
            pinned: false,
            trusted: false,
            merged_into: None,
        };
        self.devices.push(device.clone());
        self.by_mac.insert(obs.mac, id);
        Ok(ObserveOutcome {
            device,
            is_new: true,
            came_online: true,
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
            .filter(|a| a.device == id)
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
            device: id,
            kind,
            shown: false,
        };
        self.alerts.push(alert.clone());
        Ok(alert)
    }
}
