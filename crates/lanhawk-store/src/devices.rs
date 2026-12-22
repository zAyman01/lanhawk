use crate::{Store, StoreError};
use lanhawk_core::{Device, DeviceId, DeviceType, Mac, Observation, ObserveOutcome, Timestamp};
use rusqlite::{Connection, OptionalExtension, Row, params};

const DEVICE_COLS: &str = "id, mac, private_mac, ip, hostname, vendor, device_type, first_seen, \
     last_seen, online, label, pinned, trusted, merged_into";

pub(crate) fn type_str(t: DeviceType) -> &'static str {
    match t {
        DeviceType::Router => "router",
        DeviceType::Pc => "pc",
        DeviceType::Phone => "phone",
        DeviceType::Tablet => "tablet",
        DeviceType::Tv => "tv",
        DeviceType::Printer => "printer",
        DeviceType::Speaker => "speaker",
        DeviceType::Camera => "camera",
        DeviceType::Console => "console",
        DeviceType::Iot => "iot",
        DeviceType::Unknown => "unknown",
    }
}

fn parse_type(s: &str) -> DeviceType {
    match s {
        "router" => DeviceType::Router,
        "pc" => DeviceType::Pc,
        "phone" => DeviceType::Phone,
        "tablet" => DeviceType::Tablet,
        "tv" => DeviceType::Tv,
        "printer" => DeviceType::Printer,
        "speaker" => DeviceType::Speaker,
        "camera" => DeviceType::Camera,
        "console" => DeviceType::Console,
        "iot" => DeviceType::Iot,
        _ => DeviceType::Unknown,
    }
}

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
        device_type: parse_type(&r.get::<_, String>(6)?),
        first_seen: Timestamp(r.get(7)?),
        last_seen: Timestamp(r.get(8)?),
        online: r.get(9)?,
        label: r.get(10)?,
        pinned: r.get(11)?,
        trusted: r.get(12)?,
        merged_into: r.get::<_, Option<i64>>(13)?.map(DeviceId),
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
        device_type: DeviceType,
        now: Timestamp,
    ) -> Result<ObserveOutcome, StoreError> {
        let tx = self.conn.transaction()?;
        let ip = obs.ip.to_string();
        let (id, is_new, came_online) = match resolve_mac(&tx, &obs.mac)? {
            None => {
                tx.execute(
                    "INSERT INTO devices (mac, private_mac, ip, hostname, vendor, device_type, \
                     first_seen, last_seen, online) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, 1)",
                    params![
                        obs.mac.to_string(),
                        obs.mac.is_private(),
                        ip,
                        obs.hostname,
                        obs.vendor,
                        type_str(device_type),
                        now.0
                    ],
                )?;
                (DeviceId(tx.last_insert_rowid()), true, true)
            }
            Some(id) => {
                let was_online: bool =
                    tx.query_row("SELECT online FROM devices WHERE id = ?1", [id.0], |r| {
                        r.get(0)
                    })?;
                tx.execute(
                    "UPDATE devices SET ip = ?2, last_seen = max(last_seen, ?3), online = 1, \
                     hostname = coalesce(?4, hostname), vendor = coalesce(?5, vendor), \
                     device_type = CASE WHEN device_type = 'unknown' THEN ?6 ELSE device_type END \
                     WHERE id = ?1",
                    params![
                        id.0,
                        ip,
                        now.0,
                        obs.hostname,
                        obs.vendor,
                        type_str(device_type)
                    ],
                )?;
                (id, false, !was_online)
            }
        };
        if came_online {
            tx.execute(
                "INSERT INTO device_presence (device, start) VALUES (?1, ?2)",
                params![id.0, now.0],
            )?;
        }
        let device = get(&tx, id)?;
        tx.commit()?;
        Ok(ObserveOutcome {
            device,
            is_new,
            came_online,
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

    /// All surviving devices: pinned first, then most recently seen.
    pub fn list_devices(&self) -> Result<Vec<Device>, StoreError> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {DEVICE_COLS} FROM devices WHERE merged_into IS NULL \
             ORDER BY pinned DESC, last_seen DESC, id"
        ))?;
        let rows = stmt.query_map([], row_to_device)?;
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
            type_hint: None,
            source: ObservationSource::Arp,
        }
    }

    #[test]
    fn new_mac_creates_online_device() {
        let mut s = Store::open_in_memory().unwrap();
        let o = s
            .observe(
                &obs("da:00:00:00:00:01", 10, None),
                DeviceType::Unknown,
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
    fn repeat_observation_is_not_new() {
        let mut s = Store::open_in_memory().unwrap();
        s.observe(
            &obs("00:11:22:33:44:55", 10, None),
            DeviceType::Unknown,
            Timestamp(0),
        )
        .unwrap();
        let o = s
            .observe(
                &obs("00:11:22:33:44:55", 11, None),
                DeviceType::Unknown,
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
    }

    #[test]
    fn offline_then_seen_opens_new_interval() {
        let mut s = Store::open_in_memory().unwrap();
        let id = s
            .observe(
                &obs("00:11:22:33:44:55", 10, None),
                DeviceType::Unknown,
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
                DeviceType::Unknown,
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
            DeviceType::Tv,
            Timestamp(0),
        )
        .unwrap();
        let o = s
            .observe(
                &obs("00:11:22:33:44:55", 10, None),
                DeviceType::Pc,
                Timestamp(1),
            )
            .unwrap();
        assert_eq!(o.device.hostname.as_deref(), Some("tv"));
        // Known type is not overwritten by a later guess.
        assert_eq!(o.device.device_type, DeviceType::Tv);
    }

    #[test]
    fn unknown_type_upgraded_by_later_guess() {
        let mut s = Store::open_in_memory().unwrap();
        s.observe(
            &obs("00:11:22:33:44:55", 10, None),
            DeviceType::Unknown,
            Timestamp(0),
        )
        .unwrap();
        let o = s
            .observe(
                &obs("00:11:22:33:44:55", 10, None),
                DeviceType::Phone,
                Timestamp(1),
            )
            .unwrap();
        assert_eq!(o.device.device_type, DeviceType::Phone);
    }

    #[test]
    fn list_devices_pinned_first_then_recent() {
        let mut s = Store::open_in_memory().unwrap();
        s.observe(
            &obs("00:00:00:00:00:01", 1, None),
            DeviceType::Unknown,
            Timestamp(10),
        )
        .unwrap();
        s.observe(
            &obs("00:00:00:00:00:02", 2, None),
            DeviceType::Unknown,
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
                    DeviceType::Unknown,
                    Timestamp(0),
                )
                .unwrap()
                .device
                .id;
            s.observe(
                &obs("00:11:22:33:44:55", 10, None),
                DeviceType::Unknown,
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
        assert_eq!(s.schema_version().unwrap(), 4);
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
