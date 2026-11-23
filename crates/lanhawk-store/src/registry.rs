use crate::{Store, StoreError};
use lanhawk_core::registry::DeviceRegistry;
use lanhawk_core::{
    Alert, AlertKind, DeviceId, DeviceType, Observation, ObserveOutcome, Timestamp,
};

impl DeviceRegistry for Store {
    type Error = StoreError;

    fn observe(
        &mut self,
        obs: &Observation,
        device_type: DeviceType,
        now: Timestamp,
    ) -> Result<ObserveOutcome, StoreError> {
        Store::observe(self, obs, device_type, now)
    }

    fn mark_offline(&mut self, id: DeviceId, at: Timestamp) -> Result<(), StoreError> {
        Store::mark_offline(self, id, at)
    }

    fn online_devices(&self) -> Result<Vec<DeviceId>, StoreError> {
        Store::online_devices(self)
    }

    fn last_alert_at(&self, id: DeviceId) -> Result<Option<Timestamp>, StoreError> {
        Store::last_alert_at(self, id)
    }

    fn record_alert(
        &mut self,
        id: DeviceId,
        kind: AlertKind,
        at: Timestamp,
    ) -> Result<Alert, StoreError> {
        Store::record_alert(self, id, kind, at)
    }
}
