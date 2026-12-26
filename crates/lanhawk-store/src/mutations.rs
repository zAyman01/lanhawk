//! User edits: label, pin, trust, type, merge, forget.

use crate::devices::get;
use crate::{Store, StoreError, enum_to_sql};
use lanhawk_core::{Device, DeviceId, TypeGuess};
use rusqlite::params;

impl Store {
    pub fn set_label(&mut self, id: DeviceId, label: Option<String>) -> Result<Device, StoreError> {
        self.update_one(id, "label", label)
    }

    pub fn set_pinned(&mut self, id: DeviceId, pinned: bool) -> Result<Device, StoreError> {
        self.update_one(id, "pinned", pinned)
    }

    pub fn set_trusted(&mut self, id: DeviceId, trusted: bool) -> Result<Device, StoreError> {
        self.update_one(id, "trusted", trusted)
    }

    /// Replaces the type and its rank, whatever they were: the user's choice,
    /// or a new guess when the user goes back to automatic.
    pub fn set_type(&mut self, id: DeviceId, t: TypeGuess) -> Result<Device, StoreError> {
        let n = self.conn.execute(
            "UPDATE devices SET device_type = ?2, type_rank = ?3 \
             WHERE id = ?1 AND merged_into IS NULL",
            params![id.0, enum_to_sql(&t.device_type), t.source as i64],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(id));
        }
        get(&self.conn, id)
    }

    /// Deletes an offline device, its history, and the devices merged into
    /// it. If it shows up again it is a new device.
    pub fn forget(&mut self, id: DeviceId) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let d = get(&tx, id)?;
        if d.merged_into.is_some() {
            return Err(StoreError::NotFound(id));
        }
        if d.online {
            return Err(StoreError::Invalid("the device is online"));
        }
        // Merging moved the merged devices' history here already.
        for sql in [
            "DELETE FROM device_presence WHERE device = ?1",
            "DELETE FROM alerts WHERE device = ?1",
            "DELETE FROM usage_device_hourly WHERE device = ?1",
            "DELETE FROM usage_device_daily WHERE device = ?1",
            "DELETE FROM devices WHERE merged_into = ?1",
            "DELETE FROM devices WHERE id = ?1",
        ] {
            tx.execute(sql, [id.0])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// `column` is always a literal from the methods above, never user input.
    fn update_one(
        &mut self,
        id: DeviceId,
        column: &'static str,
        value: impl rusqlite::ToSql,
    ) -> Result<Device, StoreError> {
        let sql = format!("UPDATE devices SET {column} = ?2 WHERE id = ?1 AND merged_into IS NULL");
        if self.conn.execute(&sql, params![id.0, value])? == 0 {
            return Err(StoreError::NotFound(id));
        }
        get(&self.conn, id)
    }

    /// Folds `from` into `into`. The survivor keeps its own fields, takes
    /// label and hostname only where its own are empty and the type only from
    /// a stronger source, ORs trusted and pinned, inherits history and
    /// alerts, and keeps the earliest first_seen.
    /// `from` stays as a pointer so its MAC resolves to `into`.
    pub fn merge(&mut self, from: DeviceId, into: DeviceId) -> Result<Device, StoreError> {
        if from == into {
            return Err(StoreError::Invalid("merge into itself"));
        }
        let tx = self.conn.transaction()?;
        let f = get(&tx, from)?;
        let i = get(&tx, into)?;
        if f.merged_into.is_some() || i.merged_into.is_some() {
            return Err(StoreError::Invalid("already merged"));
        }
        // The merged row stops being tracked: close its open interval.
        tx.execute(
            r#"UPDATE device_presence SET "end" = ?2 WHERE device = ?1 AND "end" IS NULL"#,
            params![from.0, f.last_seen.0],
        )?;
        tx.execute(
            "UPDATE device_presence SET device = ?2 WHERE device = ?1",
            params![from.0, into.0],
        )?;
        tx.execute(
            "UPDATE alerts SET device = ?2 WHERE device = ?1",
            params![from.0, into.0],
        )?;
        crate::usage::move_device_usage(&tx, from, into)?;
        tx.execute(
            "UPDATE devices SET label = coalesce(label, ?2), hostname = coalesce(hostname, ?3), \
             trusted = trusted OR ?4, pinned = pinned OR ?5, \
             first_seen = min(first_seen, ?6), last_seen = max(last_seen, ?7), \
             device_type = CASE WHEN f.rank > type_rank THEN f.type ELSE device_type END, \
             type_rank = max(type_rank, f.rank) \
             FROM (SELECT device_type AS type, type_rank AS rank FROM devices WHERE id = ?8) AS f \
             WHERE id = ?1",
            params![
                into.0,
                f.label,
                f.hostname,
                f.trusted,
                f.pinned,
                f.first_seen.0,
                f.last_seen.0,
                from.0
            ],
        )?;
        // Keep chains flat: anything that pointed at `from` now points at `into`.
        tx.execute(
            "UPDATE devices SET merged_into = ?2, online = 0 WHERE id = ?1 OR merged_into = ?1",
            params![from.0, into.0],
        )?;
        let device = get(&tx, into)?;
        tx.commit()?;
        Ok(device)
    }
}

#[cfg(test)]
mod tests {
    use crate::{Store, StoreError};
    use lanhawk_core::*;
    use std::net::{IpAddr, Ipv4Addr};

    fn obs(mac: &str) -> Observation {
        Observation {
            mac: mac.parse().unwrap(),
            ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, 9)),
            hostname: None,
            vendor: None,
            type_hint: TypeGuess::UNKNOWN,
            source: ObservationSource::Arp,
        }
    }

    fn add(s: &mut Store, mac: &str, t: i64) -> DeviceId {
        s.observe(&obs(mac), TypeGuess::UNKNOWN, Timestamp(t))
            .unwrap()
            .device
            .id
    }

    const A: &str = "da:00:00:00:00:0a";
    const B: &str = "da:00:00:00:00:0b";

    #[test]
    fn label_pin_trust_roundtrip() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, A, 0);
        assert_eq!(
            s.set_label(a, Some("Phone".into()))
                .unwrap()
                .label
                .as_deref(),
            Some("Phone")
        );
        assert!(s.set_pinned(a, true).unwrap().pinned);
        assert!(s.set_trusted(a, true).unwrap().trusted);
        assert_eq!(s.set_label(a, None).unwrap().label, None);
        assert!(matches!(
            s.set_pinned(DeviceId(99), true),
            Err(StoreError::NotFound(_))
        ));
    }

    fn typed(device_type: DeviceType, source: TypeSource) -> TypeGuess {
        TypeGuess {
            device_type,
            source,
        }
    }

    #[test]
    fn a_type_the_user_chose_survives_every_guess() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, A, 0);
        let d = s
            .set_type(a, typed(DeviceType::Tv, TypeSource::User))
            .unwrap();
        assert!(d.type_by_user && d.device_type == DeviceType::Tv);
        let gateway = typed(DeviceType::Router, TypeSource::Gateway);
        let seen = s.observe(&obs(A), gateway, Timestamp(5)).unwrap().device;
        assert_eq!(seen.device_type, DeviceType::Tv);
        // Back to automatic: the next guess counts again.
        assert!(!s.set_type(a, TypeGuess::UNKNOWN).unwrap().type_by_user);
        let seen = s.observe(&obs(A), gateway, Timestamp(6)).unwrap().device;
        assert_eq!(seen.device_type, DeviceType::Router);
    }

    #[test]
    fn merge_takes_the_better_known_type() {
        for (from, into, want) in [
            (TypeSource::User, TypeSource::Vendor, DeviceType::Phone),
            (TypeSource::Vendor, TypeSource::Hostname, DeviceType::Iot),
            (TypeSource::Vendor, TypeSource::Vendor, DeviceType::Iot),
        ] {
            let mut s = Store::open_in_memory().unwrap();
            let (a, b) = (add(&mut s, A, 0), add(&mut s, B, 0));
            s.set_type(a, typed(DeviceType::Phone, from)).unwrap();
            s.set_type(b, typed(DeviceType::Iot, into)).unwrap();
            let merged = s.merge(a, b).unwrap();
            assert_eq!(merged.device_type, want, "{from:?} into {into:?}");
            // A choice of the user stays one: no guess may replace it.
            assert_eq!(merged.type_by_user, from == TypeSource::User);
        }
    }

    #[test]
    fn a_merged_device_is_no_longer_edited() {
        let mut s = Store::open_in_memory().unwrap();
        let (a, b) = (add(&mut s, A, 0), add(&mut s, B, 0));
        s.merge(a, b).unwrap();
        let gone = |r| matches!(r, Err(StoreError::NotFound(_)));
        assert!(gone(s.set_label(a, Some("x".into()))));
        assert!(gone(s.set_type(a, TypeGuess::UNKNOWN)));
    }

    #[test]
    fn forget_deletes_the_device_and_all_about_it() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, A, 0);
        let b = add(&mut s, B, 0);
        s.record_alert(a, AlertKind::NewDevice, Timestamp(0))
            .unwrap();
        let read = |s: &mut Store, at: i64, rx| {
            let counter = TrafficCounter {
                mac: A.parse().unwrap(),
                rx,
                tx: 0,
            };
            let hour = |from: Timestamp| {
                vec![HourSlice {
                    hour: Timestamp(0),
                    day: Timestamp(0),
                    ms: at - from.0,
                }]
            };
            let router = "02:00:00:00:00:01".parse().unwrap();
            s.record_router_traffic(router, &[counter], Timestamp(at), hour)
                .unwrap();
        };
        read(&mut s, 0, 0);
        read(&mut s, 5, 700);
        s.merge(a, b).unwrap();
        assert!(matches!(s.forget(b), Err(StoreError::Invalid(_))));
        s.mark_offline(b, Timestamp(10)).unwrap();
        assert!(matches!(s.forget(a), Err(StoreError::NotFound(_))));
        s.forget(b).unwrap();
        assert!(s.list_devices().unwrap().is_empty());
        assert!(s.unshown_alerts().unwrap().is_empty());
        // The next device may get the same id: nothing may be left for it.
        for table in [
            "usage_device_hourly",
            "usage_device_daily",
            "device_presence",
        ] {
            let count = format!("SELECT count(*) FROM {table}");
            let left: i64 = s.conn.query_row(&count, [], |r| r.get(0)).unwrap();
            assert_eq!(left, 0, "{table}");
        }
        // Both addresses are new again.
        for mac in [A, B] {
            let o = s
                .observe(&obs(mac), TypeGuess::UNKNOWN, Timestamp(20))
                .unwrap();
            assert!(o.is_new, "{mac}");
        }
    }

    #[test]
    fn merge_moves_history_and_fills_empty_fields() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, A, 0);
        s.mark_offline(a, Timestamp(100)).unwrap();
        let b = add(&mut s, B, 200);
        s.set_label(a, Some("Phone".into())).unwrap();
        s.set_trusted(b, true).unwrap();
        s.record_alert(a, AlertKind::NewDevice, Timestamp(0))
            .unwrap();

        let merged = s.merge(a, b).unwrap();
        assert_eq!(merged.id, b);
        assert_eq!(merged.label.as_deref(), Some("Phone"));
        assert!(merged.trusted);
        assert_eq!(merged.first_seen, Timestamp(0));
        assert_eq!(
            s.presence(b, Timestamp(0), Timestamp(1_000)).unwrap(),
            vec![(Timestamp(0), Some(Timestamp(100))), (Timestamp(200), None)]
        );
        assert_eq!(s.last_alert_at(b).unwrap(), Some(Timestamp(0)));
        assert_eq!(s.get_device(a).unwrap().merged_into, Some(b));
        let ids: Vec<_> = s.list_devices().unwrap().iter().map(|d| d.id).collect();
        assert_eq!(ids, [b]);
    }

    #[test]
    fn merge_keeps_survivor_fields() {
        let mut s = Store::open_in_memory().unwrap();
        let mut named = |mac, name: &str| {
            let hostname = Some(format!("{name}-host"));
            let o = Observation {
                hostname,
                ..obs(mac)
            };
            let seen = s.observe(&o, TypeGuess::UNKNOWN, Timestamp(0)).unwrap();
            s.set_label(seen.device.id, Some(name.into())).unwrap().id
        };
        let (a, b) = (named(A, "old"), named(B, "keep"));
        let d = s.merge(a, b).unwrap();
        assert_eq!(d.label.as_deref(), Some("keep"));
        assert_eq!(d.hostname.as_deref(), Some("keep-host"));
    }

    #[test]
    fn merge_keeps_trust_pin_and_the_last_sighting_of_the_merged_one() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, A, 500);
        let b = add(&mut s, B, 100);
        s.set_trusted(a, true).unwrap();
        s.set_pinned(a, true).unwrap();
        let d = s.merge(a, b).unwrap();
        assert!(d.trusted && d.pinned);
        assert_eq!((d.first_seen.0, d.last_seen.0), (100, 500));
    }

    #[test]
    fn merge_rejects_self_and_double_merge() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, A, 0);
        let b = add(&mut s, B, 0);
        assert!(matches!(s.merge(a, a), Err(StoreError::Invalid(_))));
        s.merge(a, b).unwrap();
        assert!(matches!(s.merge(a, b), Err(StoreError::Invalid(_))));
        assert!(matches!(s.merge(b, a), Err(StoreError::Invalid(_))));
        assert!(matches!(
            s.merge(b, DeviceId(99)),
            Err(StoreError::NotFound(_))
        ));
    }

    #[test]
    fn merge_chain_stays_flat() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, A, 0);
        let b = add(&mut s, B, 0);
        let c = add(&mut s, "da:00:00:00:00:0c", 0);
        s.merge(a, b).unwrap();
        s.merge(b, c).unwrap();
        assert_eq!(s.get_device(a).unwrap().merged_into, Some(c));
        let o = s
            .observe(&obs(A), TypeGuess::UNKNOWN, Timestamp(5))
            .unwrap();
        assert_eq!(o.device.id, c);
    }

    #[test]
    fn observe_after_merge_resolves_to_survivor() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, A, 0);
        let b = add(&mut s, B, 0);
        s.merge(a, b).unwrap();
        let o = s
            .observe(&obs(A), TypeGuess::UNKNOWN, Timestamp(50))
            .unwrap();
        assert_eq!(o.device.id, b);
        assert!(!o.is_new);
        assert_eq!(s.list_devices().unwrap().len(), 1);
    }

    #[test]
    fn merge_online_state_and_offline_sweeps() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, A, 0);
        let b = add(&mut s, B, 0);
        s.merge(a, b).unwrap();
        // Only the survivor is tracked as online; the merged row has no open interval.
        assert_eq!(s.online_devices().unwrap(), vec![b]);
        assert!(!s.get_device(a).unwrap().online);
        s.mark_offline(b, Timestamp(10)).unwrap();
        assert!(
            s.presence(b, Timestamp(0), Timestamp(20))
                .unwrap()
                .iter()
                .all(|(_, e)| e.is_some())
        );
    }

    #[test]
    fn alerts_unshown_and_mark_shown() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, A, 0);
        let x = s
            .record_alert(a, AlertKind::NewDevice, Timestamp(1))
            .unwrap();
        s.record_alert(a, AlertKind::UntrustedOnline, Timestamp(2))
            .unwrap();
        assert_eq!(s.unshown_alerts().unwrap().len(), 2);
        s.mark_alerts_shown(&[x.id]).unwrap();
        let rest = s.unshown_alerts().unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].kind, AlertKind::UntrustedOnline);
        assert_eq!(s.last_alert_at(a).unwrap(), Some(Timestamp(2)));
        let b = add(&mut s, B, 0);
        assert_eq!(s.last_alert_at(b).unwrap(), None);
    }

    #[test]
    fn unshown_alerts_returns_at_most_one_batch() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, A, 0);
        for t in 0..600 {
            s.record_alert(a, AlertKind::NewDevice, Timestamp(t))
                .unwrap();
        }
        let batch = s.unshown_alerts().unwrap();
        assert_eq!(batch.len(), crate::UNSHOWN_ALERTS_MAX);
        assert_eq!(batch[0].ts, Timestamp(0));
    }
}
