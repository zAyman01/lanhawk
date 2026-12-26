use crate::{Store, StoreError};
use lanhawk_core::{DeviceId, PRESENCE_REPLY_MAX, Timestamp};
use rusqlite::params;

/// An online interval. `None` end means still online.
pub type Interval = (Timestamp, Option<Timestamp>);

impl Store {
    /// Online intervals overlapping `[from, to]`, oldest first, at most
    /// `PRESENCE_REPLY_MAX`; when more match, the newest are kept.
    pub fn presence(
        &self,
        id: DeviceId,
        from: Timestamp,
        to: Timestamp,
    ) -> Result<Vec<Interval>, StoreError> {
        let mut stmt = self.conn.prepare_cached(
            r#"SELECT start, "end" FROM device_presence
               WHERE device = ?1 AND start <= ?3 AND ("end" IS NULL OR "end" >= ?2)
               ORDER BY start DESC LIMIT ?4"#,
        )?;
        let limit = PRESENCE_REPLY_MAX as i64;
        let rows = stmt.query_map(params![id.0, from.0, to.0, limit], |r| {
            Ok((
                Timestamp(r.get(0)?),
                r.get::<_, Option<i64>>(1)?.map(Timestamp),
            ))
        })?;
        let mut newest_first = rows.collect::<Result<Vec<_>, _>>()?;
        newest_first.reverse();
        Ok(newest_first)
    }

    /// Closes intervals left open by an unclean shutdown at each device's last
    /// sighting, and marks every device offline. Called on open.
    pub fn close_dangling_presence(&mut self) -> Result<usize, StoreError> {
        let tx = self.conn.transaction()?;
        let n = tx.execute(
            r#"UPDATE device_presence
               SET "end" = (SELECT last_seen FROM devices WHERE id = device)
               WHERE "end" IS NULL"#,
            [],
        )?;
        tx.execute("UPDATE devices SET online = 0 WHERE online = 1", [])?;
        tx.commit()?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::{Observation, ObservationSource, TypeGuess};

    /// A device that was online from 10 to 15, from 20 to 25, and so on.
    fn seen(s: &mut Store, times: i64) -> DeviceId {
        let obs = Observation {
            mac: "00:11:22:33:44:55".parse().unwrap(),
            ip: "192.168.1.5".parse().unwrap(),
            hostname: None,
            vendor: None,
            type_hint: TypeGuess::UNKNOWN,
            source: ObservationSource::Arp,
        };
        let mut id = DeviceId(0);
        for n in 1..=times {
            let seen = s.observe(&obs, TypeGuess::UNKNOWN, Timestamp(n * 10));
            id = seen.unwrap().device.id;
            s.mark_offline(id, Timestamp(n * 10 + 5)).unwrap();
        }
        id
    }

    #[test]
    fn a_long_history_keeps_the_newest_oldest_first() {
        let mut s = Store::open_in_memory().unwrap();
        let count = PRESENCE_REPLY_MAX as i64 + 3;
        let id = seen(&mut s, count);
        let got = s.presence(id, Timestamp(0), Timestamp(i64::MAX)).unwrap();
        assert_eq!(got.len(), PRESENCE_REPLY_MAX);
        assert_eq!(got[0], (Timestamp(40), Some(Timestamp(45))));
        assert_eq!(got.last().unwrap().0, Timestamp(count * 10));
    }

    #[test]
    fn only_times_online_within_the_range() {
        let mut s = Store::open_in_memory().unwrap();
        let id = seen(&mut s, 4);
        for (from, to, want) in [
            (16, 19, vec![]),
            (22, 23, vec![20]),
            (15, 30, vec![10, 20, 30]),
        ] {
            let got = s.presence(id, Timestamp(from), Timestamp(to)).unwrap();
            let starts: Vec<_> = got.iter().map(|i| i.0.0).collect();
            assert_eq!(starts, want, "{from} to {to}");
        }
    }
}
