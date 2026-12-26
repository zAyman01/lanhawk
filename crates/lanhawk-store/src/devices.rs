use crate::{Store, StoreError, enum_from_sql, enum_to_sql};
use lanhawk_core::{
    DEVICES_REPLY_MAX, Device, DeviceId, Mac, Observation, ObserveOutcome, Timestamp, TypeGuess,
    TypeSource,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

const DEVICE_COLS: &str = "id, mac, private_mac, ip, hostname, vendor, device_type, first_seen, \
     last_seen, online, label, pinned, trusted, merged_into, type_rank";

/// Takes the type `?3` when its rank `?4` beats the stored one.
pub(crate) const SET_BETTER_TYPE: &str = "device_type = CASE WHEN ?4 > type_rank THEN ?3 \
     ELSE device_type END, type_rank = max(type_rank, ?4)";

fn conversion_error(col: usize, msg: String) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, msg.into())
}

fn row_to_device(r: &Row<'_>) -> rusqlite::Result<Device> {
    let mac: String = r.get(1)?;
    let ip: Option<String> = r.get(3)?;
    Ok(Device {
        id: DeviceId(r.get(0)?),
        mac: mac.parse().map_err(|_| conversion_error(1, mac))?,
        private_mac: r.get(2)?,
        ip: ip
            .map(|s| s.parse().map_err(|_| conversion_error(3, s)))
            .transpose()?,
        hostname: r.get(4)?,
        vendor: r.get(5)?,
        device_type: enum_from_sql(6, r.get(6)?)?,
        first_seen: Timestamp(r.get(7)?),
        last_seen: Timestamp(r.get(8)?),
        online: r.get(9)?,
        label: r.get(10)?,
        pinned: r.get(11)?,
        trusted: r.get(12)?,
        merged_into: r.get::<_, Option<i64>>(13)?.map(DeviceId),
        type_by_user: r.get::<_, i64>(14)? == TypeSource::User as i64,
    })
}

/// The surviving device for a MAC. `merge` keeps chains flat, so one hop suffices.
pub(crate) fn resolve_mac(conn: &Connection, mac: &Mac) -> rusqlite::Result<Option<DeviceId>> {
    conn.query_row(
        "SELECT coalesce(merged_into, id) FROM devices WHERE mac = ?1",
        [mac.to_string()],
        |r| Ok(DeviceId(r.get(0)?)),
    )
    .optional()
}

pub(crate) fn get(conn: &Connection, id: DeviceId) -> Result<Device, StoreError> {
    conn.query_row(
        &format!("SELECT {DEVICE_COLS} FROM devices WHERE id = ?1"),
        [id.0],
        row_to_device,
    )
    .optional()?
    .ok_or(StoreError::NotFound(id))
}

impl Store {
    /// Records a sighting: creates the device or refreshes it, and opens a
    /// presence interval when it comes online.
    pub fn observe(
        &mut self,
        obs: &Observation,
        guess: TypeGuess,
        now: Timestamp,
    ) -> Result<ObserveOutcome, StoreError> {
        let tx = self.conn.transaction()?;
        let ip = obs.ip.to_string();
        let (type_name, rank) = (enum_to_sql(&guess.device_type), guess.source as i64);
        let (id, before) = match resolve_mac(&tx, &obs.mac)? {
            None => {
                tx.execute(
                    "INSERT INTO devices (mac, private_mac, ip, hostname, vendor, device_type, \
                     type_rank, first_seen, last_seen, online, trusted) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, 1, ?9)",
                    params![
                        obs.mac.to_string(),
                        obs.mac.is_private(),
                        ip,
                        obs.hostname,
                        obs.vendor,
                        type_name,
                        rank,
                        now.0,
                        obs.is_this_pc()
                    ],
                )?;
                (DeviceId(tx.last_insert_rowid()), None)
            }
            Some(id) => {
                let before = get(&tx, id)?;
                tx.execute(
                    &format!(
                        "UPDATE devices SET ip = ?2, last_seen = max(last_seen, ?5), online = 1, \
                         hostname = coalesce(?6, hostname), vendor = coalesce(?7, vendor), \
                         {SET_BETTER_TYPE} WHERE id = ?1"
                    ),
                    params![id.0, ip, type_name, rank, now.0, obs.hostname, obs.vendor],
                )?;
                (id, Some(before))
            }
        };
        let came_online = before.as_ref().is_none_or(|b| !b.online);
        if came_online {
            tx.execute(
                "INSERT INTO device_presence (device, start) VALUES (?1, ?2)",
                params![id.0, now.0],
            )?;
        }
        let device = get(&tx, id)?;
        tx.commit()?;
        Ok(ObserveOutcome {
            is_new: before.is_none(),
            came_online,
            changed: before.is_none_or(|b| !b.same_details(&device)),
            device,
        })
    }

    pub fn mark_offline(&mut self, id: DeviceId, at: Timestamp) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        if tx.execute("UPDATE devices SET online = 0 WHERE id = ?1", [id.0])? == 0 {
            return Err(StoreError::NotFound(id));
        }
        tx.execute(
            r#"UPDATE device_presence SET "end" = ?2 WHERE device = ?1 AND "end" IS NULL"#,
            params![id.0, at.0],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn online_devices(&self) -> Result<Vec<DeviceId>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id FROM devices WHERE online = 1 AND merged_into IS NULL")?;
        let rows = stmt.query_map([], |r| Ok(DeviceId(r.get(0)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Surviving devices: pinned first, then most recently seen, at most
    /// `DEVICES_REPLY_MAX`.
    pub fn list_devices(&self) -> Result<Vec<Device>, StoreError> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {DEVICE_COLS} FROM devices WHERE merged_into IS NULL \
             ORDER BY pinned DESC, last_seen DESC, id LIMIT ?1"
        ))?;
        let rows = stmt.query_map([DEVICES_REPLY_MAX as i64], row_to_device)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn get_device(&self, id: DeviceId) -> Result<Device, StoreError> {
        get(&self.conn, id)
    }
}

#[cfg(test)]
mod tests {
    use crate::Store;
    use lanhawk_core::*;
    use std::net::{IpAddr, Ipv4Addr};

    pub(crate) fn obs(mac: &str, last_octet: u8, hostname: Option<&str>) -> Observation {
        Observation {
            mac: mac.parse().unwrap(),
            ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, last_octet)),
            hostname: hostname.map(str::to_owned),
            vendor: None,
            type_hint: TypeGuess::UNKNOWN,
            source: ObservationSource::Arp,
        }
    }

    fn guess(device_type: DeviceType) -> TypeGuess {
        TypeGuess {
            device_type,
            source: TypeSource::Vendor,
        }
    }

    #[test]
    fn new_mac_creates_online_device() {
        let mut s = Store::open_in_memory().unwrap();
        let o = s
            .observe(
                &obs("da:00:00:00:00:01", 10, None),
                TypeGuess::UNKNOWN,
                Timestamp(0),
            )
            .unwrap();
        assert!(o.is_new && o.came_online);
        assert!(o.device.online);
        assert!(o.device.private_mac);
        let p = s
            .presence(o.device.id, Timestamp(0), Timestamp(10))
            .unwrap();
        assert_eq!(p, vec![(Timestamp(0), None)]);
    }

    #[test]
    fn this_pc_is_trusted_until_the_user_says_otherwise() {
        let mut s = Store::open_in_memory().unwrap();
        let mut see = |o: &Observation, t| {
            s.observe(o, TypeGuess::UNKNOWN, Timestamp(t))
                .unwrap()
                .device
        };
        let me = Observation {
            source: ObservationSource::SelfAdapter,
            ..obs("00:11:22:33:44:01", 10, None)
        };
        assert!(see(&me, 0).trusted);
        assert!(!see(&obs("00:11:22:33:44:55", 11, None), 0).trusted);
        let id = see(&me, 1).id;
        s.set_trusted(id, false).unwrap();
        let again = s.observe(&me, TypeGuess::UNKNOWN, Timestamp(2)).unwrap();
        assert!(!again.device.trusted);
    }

    #[test]
    fn repeat_observation_is_not_new() {
        let mut s = Store::open_in_memory().unwrap();
        s.observe(
            &obs("00:11:22:33:44:55", 10, None),
            TypeGuess::UNKNOWN,
            Timestamp(0),
        )
        .unwrap();
        let o = s
            .observe(
                &obs("00:11:22:33:44:55", 11, None),
                TypeGuess::UNKNOWN,
                Timestamp(500),
            )
            .unwrap();
        assert!(!o.is_new && !o.came_online);
        assert_eq!(o.device.last_seen, Timestamp(500));
        assert_eq!(
            o.device.ip,
            Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 11)))
        );
        assert!(!o.device.private_mac);
        // The clock was set back: last seen does not go back with it.
        let o = s
            .observe(
                &obs("00:11:22:33:44:55", 11, None),
                TypeGuess::UNKNOWN,
                Timestamp(400),
            )
            .unwrap();
        assert_eq!(o.device.last_seen, Timestamp(500));
    }

    #[test]
    fn a_new_name_or_vendor_replaces_the_old_one() {
        let mut s = Store::open_in_memory().unwrap();
        let mut see = |name: &str| {
            let o = Observation {
                vendor: Some(format!("{name} Inc.")),
                ..obs("00:11:22:33:44:55", 10, Some(name))
            };
            let seen = s.observe(&o, TypeGuess::UNKNOWN, Timestamp(0)).unwrap();
            (seen.device.hostname.unwrap(), seen.device.vendor.unwrap())
        };
        see("old");
        assert_eq!(see("new"), ("new".to_owned(), "new Inc.".to_owned()));
    }

    #[test]
    fn offline_then_seen_opens_new_interval() {
        let mut s = Store::open_in_memory().unwrap();
        let id = s
            .observe(
                &obs("00:11:22:33:44:55", 10, None),
                TypeGuess::UNKNOWN,
                Timestamp(0),
            )
            .unwrap()
            .device
            .id;
        s.mark_offline(id, Timestamp(60_000)).unwrap();
        assert!(!s.get_device(id).unwrap().online);
        assert!(s.online_devices().unwrap().is_empty());
        let o = s
            .observe(
                &obs("00:11:22:33:44:55", 10, None),
                TypeGuess::UNKNOWN,
                Timestamp(120_000),
            )
            .unwrap();
        assert!(o.came_online && !o.is_new);
        let p = s.presence(id, Timestamp(0), Timestamp(200_000)).unwrap();
        assert_eq!(
            p,
            vec![
                (Timestamp(0), Some(Timestamp(60_000))),
                (Timestamp(120_000), None)
            ]
        );
    }

    #[test]
    fn hostname_not_cleared_by_empty_observation() {
        let mut s = Store::open_in_memory().unwrap();
        s.observe(
            &obs("00:11:22:33:44:55", 10, Some("tv")),
            guess(DeviceType::Tv),
            Timestamp(0),
        )
        .unwrap();
        let o = s
            .observe(
                &obs("00:11:22:33:44:55", 10, None),
                guess(DeviceType::Pc),
                Timestamp(1),
            )
            .unwrap();
        assert_eq!(o.device.hostname.as_deref(), Some("tv"));
        // Known type is not overwritten by a later guess.
        assert_eq!(o.device.device_type, DeviceType::Tv);
    }

    #[test]
    fn stronger_source_corrects_the_type_and_weaker_does_not() {
        let mut s = Store::open_in_memory().unwrap();
        let mut seen_as = |device_type, source| {
            let guess = TypeGuess {
                device_type,
                source,
            };
            let o = s
                .observe(&obs("00:11:22:33:44:55", 10, None), guess, Timestamp(0))
                .unwrap();
            (o.device.device_type, o.changed)
        };
        use {DeviceType as T, TypeSource as S};
        assert_eq!(seen_as(T::Iot, S::Vendor), (T::Iot, true));
        assert_eq!(seen_as(T::Tv, S::Hostname), (T::Tv, true));
        assert_eq!(seen_as(T::Iot, S::Vendor), (T::Tv, false));
        assert_eq!(seen_as(T::Pc, S::Hostname), (T::Tv, false));
    }

    #[test]
    fn a_name_learned_later_is_a_change() {
        let mut s = Store::open_in_memory().unwrap();
        let mut seen = |host| {
            s.observe(
                &obs("00:11:22:33:44:55", 10, host),
                TypeGuess::UNKNOWN,
                Timestamp(0),
            )
            .unwrap()
            .changed
        };
        assert!(seen(None));
        assert!(!seen(None));
        assert!(seen(Some("tv")));
        assert!(!seen(None));
    }

    #[test]
    fn unknown_type_upgraded_by_later_guess() {
        let mut s = Store::open_in_memory().unwrap();
        s.observe(
            &obs("00:11:22:33:44:55", 10, None),
            TypeGuess::UNKNOWN,
            Timestamp(0),
        )
        .unwrap();
        let o = s
            .observe(
                &obs("00:11:22:33:44:55", 10, None),
                guess(DeviceType::Phone),
                Timestamp(1),
            )
            .unwrap();
        assert_eq!(o.device.device_type, DeviceType::Phone);
    }

    #[test]
    fn a_full_list_keeps_the_pinned_and_the_most_recent() {
        let mut s = Store::open_in_memory().unwrap();
        let all = DEVICES_REPLY_MAX as i64 + 2;
        for n in 1..=all {
            let mac = format!("00:00:00:00:{:02x}:{:02x}", n / 256, n % 256);
            s.observe(&obs(&mac, 1, None), TypeGuess::UNKNOWN, Timestamp(n))
                .unwrap();
        }
        s.set_pinned(DeviceId(1), true).unwrap();
        let ids: Vec<_> = s.list_devices().unwrap().iter().map(|d| d.id.0).collect();
        assert_eq!(ids.len(), DEVICES_REPLY_MAX);
        assert_eq!((ids[0], ids[1], ids.last()), (1, all, Some(&4)));
    }

    #[test]
    fn list_devices_pinned_first_then_recent() {
        let mut s = Store::open_in_memory().unwrap();
        s.observe(
            &obs("00:00:00:00:00:01", 1, None),
            TypeGuess::UNKNOWN,
            Timestamp(10),
        )
        .unwrap();
        s.observe(
            &obs("00:00:00:00:00:02", 2, None),
            TypeGuess::UNKNOWN,
            Timestamp(20),
        )
        .unwrap();
        let ids: Vec<_> = s
            .list_devices()
            .unwrap()
            .iter()
            .map(|d| d.mac.to_string())
            .collect();
        assert_eq!(ids, ["00:00:00:00:00:02", "00:00:00:00:00:01"]);
    }

    #[test]
    fn close_dangling_presence_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let id = {
            let mut s = Store::open(&path).unwrap();
            let id = s
                .observe(
                    &obs("00:11:22:33:44:55", 10, None),
                    TypeGuess::UNKNOWN,
                    Timestamp(0),
                )
                .unwrap()
                .device
                .id;
            s.observe(
                &obs("00:11:22:33:44:55", 10, None),
                TypeGuess::UNKNOWN,
                Timestamp(9_000),
            )
            .unwrap();
            id
        };
        let s = Store::open(&path).unwrap();
        let d = s.get_device(id).unwrap();
        assert!(!d.online);
        assert_eq!(
            s.presence(id, Timestamp(0), Timestamp(20_000)).unwrap(),
            vec![(Timestamp(0), Some(Timestamp(9_000)))]
        );
    }

    #[test]
    fn migrate_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        drop(Store::open(&path).unwrap());
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), 5);
    }

    #[test]
    fn get_unknown_device_is_not_found() {
        let s = Store::open_in_memory().unwrap();
        assert!(matches!(
            s.get_device(DeviceId(42)),
            Err(crate::StoreError::NotFound(DeviceId(42)))
        ));
    }
}
