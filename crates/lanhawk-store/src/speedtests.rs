//! Speed test history (spec 3.5, 4.3).

use crate::{Store, StoreError, enum_from_sql, enum_to_sql};
use lanhawk_core::{SpeedTest, Timestamp};
use rusqlite::params;

impl Store {
    /// Saves a result; `t.id` is ignored and the stored row is returned.
    pub fn insert_speed_test(&mut self, t: &SpeedTest) -> Result<SpeedTest, StoreError> {
        self.conn.execute(
            "INSERT INTO speedtests \
             (ts, down_bps, up_bps, latency_ms, loaded_latency_ms, grade, server, trigger) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                t.ts.0,
                t.down_bps,
                t.up_bps,
                t.latency_ms,
                t.loaded_latency_ms,
                enum_to_sql(&t.grade),
                t.server,
                enum_to_sql(&t.trigger)
            ],
        )?;
        Ok(SpeedTest {
            id: self.conn.last_insert_rowid(),
            ..t.clone()
        })
    }

    /// Newest first.
    pub fn speed_tests(&self, limit: u32) -> Result<Vec<SpeedTest>, StoreError> {
        let mut st = self.conn.prepare_cached(
            "SELECT id, ts, down_bps, up_bps, latency_ms, loaded_latency_ms, grade, server, trigger \
             FROM speedtests ORDER BY ts DESC, id DESC LIMIT ?1",
        )?;
        let rows = st
            .query_map([limit], |r| {
                Ok(SpeedTest {
                    id: r.get(0)?,
                    ts: Timestamp(r.get(1)?),
                    down_bps: r.get(2)?,
                    up_bps: r.get(3)?,
                    latency_ms: r.get(4)?,
                    loaded_latency_ms: r.get(5)?,
                    grade: enum_from_sql(6, r.get(6)?)?,
                    server: r.get(7)?,
                    trigger: enum_from_sql(8, r.get(8)?)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn last_speed_test_at(&self) -> Result<Option<Timestamp>, StoreError> {
        let ts: Option<i64> = self
            .conn
            .query_row("SELECT MAX(ts) FROM speedtests", [], |r| r.get(0))?;
        Ok(ts.map(Timestamp))
    }
}

#[cfg(test)]
mod tests {
    use crate::Store;
    use lanhawk_core::{Grade, SpeedTest, SpeedTrigger, Timestamp};

    fn t(ts: i64) -> SpeedTest {
        SpeedTest {
            id: 0,
            ts: Timestamp(ts),
            down_bps: 9.4e8,
            up_bps: 4.1e7,
            latency_ms: 11.5,
            loaded_latency_ms: 52.0,
            grade: Grade::B,
            server: "Cloudflare".into(),
            trigger: SpeedTrigger::Scheduled,
        }
    }

    #[test]
    fn speed_tests_newest_first_and_last_at() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(s.last_speed_test_at().unwrap(), None);
        let first = s.insert_speed_test(&t(1)).unwrap();
        assert!(first.id > 0);
        s.insert_speed_test(&t(3)).unwrap();
        s.insert_speed_test(&t(2)).unwrap();
        let all = s.speed_tests(10).unwrap();
        let order: Vec<_> = all.iter().map(|x| x.ts.0).collect();
        assert_eq!(order, vec![3, 2, 1]);
        assert_eq!(all[2], first);
        assert_eq!(all[0].grade, Grade::B);
        assert_eq!(all[0].trigger, SpeedTrigger::Scheduled);
        assert_eq!(s.speed_tests(2).unwrap().len(), 2);
        assert_eq!(s.last_speed_test_at().unwrap(), Some(Timestamp(3)));
    }
}
