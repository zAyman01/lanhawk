//! Hourly and daily aggregates of samples, and retention (spec 3.5).

use crate::{Store, StoreError, enum_from_sql};
use lanhawk_core::{ROLLUPS_REPLY_MAX, RollupBucket, SampleRollup, Timestamp};
use rusqlite::params;

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;
/// Recomputed on every run, so a repeated run is harmless. After a longer
/// pause the redo starts at the last rollup instead.
const HOURLY_REDO_MS: i64 = 48 * HOUR_MS;
const DAILY_REDO_MS: i64 = 3 * DAY_MS;

fn floor(ts: i64, bucket: i64) -> i64 {
    ts - ts.rem_euclid(bucket)
}

impl Store {
    /// Rolls complete UTC hours and days up, then prunes raw and hourly rows
    /// older than the settings keep. Daily rows are kept forever.
    pub fn rollup_and_prune(&mut self, now: Timestamp) -> Result<(), StoreError> {
        let hour0 = floor(now.0, HOUR_MS);
        let day0 = floor(now.0, DAY_MS);
        let keep = self.settings()?;
        // Whole buckets only: a redo must never see half an hour or half a day.
        let raw_cut = floor(now.0 - i64::from(keep.raw_keep_days) * DAY_MS, HOUR_MS);
        let hourly_cut = floor(now.0 - i64::from(keep.hourly_keep_days) * DAY_MS, DAY_MS);
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO samples_hourly \
             (start, target, kind, count, lost, avg_ms, min_ms, max_ms, avg_jitter_ms) \
             SELECT (ts / ?3) * ?3, target, kind, COUNT(*), SUM(ms IS NULL), \
                    AVG(ms), MIN(ms), MAX(ms), AVG(jitter_ms) \
             FROM samples WHERE ts < ?2 AND \
                   ts >= min(?1, (SELECT coalesce(max(start), 0) FROM samples_hourly)) \
             GROUP BY ts / ?3, target, kind",
            params![hour0 - HOURLY_REDO_MS, hour0, HOUR_MS],
        )?;
        // Averages are weighted by answered probes.
        tx.execute(
            "INSERT OR REPLACE INTO samples_daily \
             (start, target, kind, count, lost, avg_ms, min_ms, max_ms, avg_jitter_ms) \
             SELECT (start / ?3) * ?3, target, kind, SUM(count), SUM(lost), \
                    SUM(avg_ms * (count - lost)) \
                      / NULLIF(SUM(CASE WHEN avg_ms IS NULL THEN 0 ELSE count - lost END), 0), \
                    MIN(min_ms), MAX(max_ms), \
                    SUM(avg_jitter_ms * (count - lost)) \
                      / NULLIF(SUM(CASE WHEN avg_jitter_ms IS NULL THEN 0 ELSE count - lost END), 0) \
             FROM samples_hourly WHERE start < ?2 AND \
                   start >= min(?1, (SELECT coalesce(max(start), 0) FROM samples_daily)) \
             GROUP BY start / ?3, target, kind",
            params![day0 - DAILY_REDO_MS, day0, DAY_MS],
        )?;
        for (sql, cut) in [
            ("DELETE FROM samples WHERE ts < ?1", raw_cut),
            ("DELETE FROM samples_hourly WHERE start < ?1", hourly_cut),
            ("DELETE FROM usage_hourly WHERE hour < ?1", hourly_cut),
            (
                "DELETE FROM usage_device_hourly WHERE hour < ?1",
                hourly_cut,
            ),
            ("DELETE FROM internet_hourly WHERE hour < ?1", hourly_cut),
        ] {
            tx.execute(sql, [cut])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Rollups with `from <= start <= to`, oldest first; at most
    /// `ROLLUPS_REPLY_MAX`, newest kept.
    pub fn rollups(
        &self,
        bucket: RollupBucket,
        from: Timestamp,
        to: Timestamp,
    ) -> Result<Vec<SampleRollup>, StoreError> {
        let table = match bucket {
            RollupBucket::Hour => "samples_hourly",
            RollupBucket::Day => "samples_daily",
        };
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT start, target, kind, count, lost, avg_ms, min_ms, max_ms, avg_jitter_ms \
             FROM {table} WHERE start >= ?1 AND start <= ?2 \
             ORDER BY start DESC, target DESC, kind DESC LIMIT ?3"
        ))?;
        let mut rows = st
            .query_map(params![from.0, to.0, ROLLUPS_REPLY_MAX as i64], |r| {
                Ok(SampleRollup {
                    start: Timestamp(r.get(0)?),
                    target: r.get(1)?,
                    kind: enum_from_sql(2, r.get(2)?)?,
                    count: r.get(3)?,
                    lost: r.get(4)?,
                    avg_ms: r.get(5)?,
                    min_ms: r.get(6)?,
                    max_ms: r.get(7)?,
                    avg_jitter_ms: r.get(8)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.reverse();
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use crate::Store;
    use crate::samples::tests::ping;
    use lanhawk_core::{ROLLUPS_REPLY_MAX, RollupBucket, SampleKind, Settings, Timestamp};

    const H: i64 = 3_600_000;
    const D: i64 = 86_400_000;

    #[test]
    fn rollup_hourly_math() {
        let mut s = Store::open_in_memory().unwrap();
        s.insert_samples(&[
            ping(1_000, "gateway", Some(10.0)),
            ping(2_000, "gateway", Some(20.0)),
            ping(3_000, "gateway", None),
            ping(H + 5, "gateway", Some(1.0)),
        ])
        .unwrap();
        s.rollup_and_prune(Timestamp(H + 10)).unwrap();
        let r = s
            .rollups(RollupBucket::Hour, Timestamp(0), Timestamp(2 * H))
            .unwrap();
        assert_eq!(r.len(), 1);
        let r = &r[0];
        assert_eq!(r.start, Timestamp(0));
        assert_eq!(r.target, "gateway");
        assert_eq!(r.kind, SampleKind::Ping);
        assert_eq!((r.count, r.lost), (3, 1));
        assert_eq!(
            (r.avg_ms, r.min_ms, r.max_ms),
            (Some(15.0), Some(10.0), Some(20.0))
        );
        assert_eq!(r.avg_jitter_ms, Some(1.0));
    }

    fn both(
        s: &Store,
    ) -> (
        Vec<lanhawk_core::SampleRollup>,
        Vec<lanhawk_core::SampleRollup>,
    ) {
        (
            s.rollups(RollupBucket::Hour, Timestamp(0), Timestamp(D))
                .unwrap(),
            s.rollups(RollupBucket::Day, Timestamp(0), Timestamp(D))
                .unwrap(),
        )
    }

    #[test]
    fn rollup_is_idempotent() {
        let mut s = Store::open_in_memory().unwrap();
        s.insert_samples(&[
            ping(1_000, "gateway", Some(10.0)),
            ping(2 * H, "gateway", Some(4.0)),
        ])
        .unwrap();
        s.rollup_and_prune(Timestamp(D + 1)).unwrap();
        let a = both(&s);
        s.rollup_and_prune(Timestamp(D + 1)).unwrap();
        assert_eq!(a, both(&s));
        assert_eq!(a.0.len(), 2);
        assert_eq!(a.1.len(), 1);
    }

    #[test]
    fn daily_weights_by_answered() {
        let mut s = Store::open_in_memory().unwrap();
        let mut rows: Vec<_> = (0..10).map(|i| ping(i, "gateway", Some(10.0))).collect();
        rows.extend((0..2).map(|i| ping(H + i, "gateway", Some(100.0))));
        rows.extend((0..8).map(|i| ping(H + 10 + i, "gateway", None)));
        s.insert_samples(&rows).unwrap();
        s.rollup_and_prune(Timestamp(D + 1)).unwrap();
        let d = s
            .rollups(RollupBucket::Day, Timestamp(0), Timestamp(D))
            .unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].count, d[0].lost), (20, 8));
        let want = (10.0 * 10.0 + 100.0 * 2.0) / 12.0;
        assert!((d[0].avg_ms.unwrap() - want).abs() < 1e-9);
        assert_eq!((d[0].min_ms, d[0].max_ms), (Some(10.0), Some(100.0)));
    }

    #[test]
    fn prune_keeps_7_days_raw_and_90_days_hourly() {
        let mut s = Store::open_in_memory().unwrap();
        let now = 100 * D;
        s.insert_samples(&[
            ping(now - 8 * D, "gateway", Some(1.0)),
            ping(now - 6 * D, "gateway", Some(1.0)),
        ])
        .unwrap();
        s.conn
            .execute(
                "INSERT INTO samples_hourly VALUES \
                 (?1, 'gateway', 'ping', 1, 0, 1, 1, 1, NULL), \
                 (?2, 'gateway', 'ping', 1, 0, 1, 1, 1, NULL)",
                rusqlite::params![now - 91 * D, now - 89 * D],
            )
            .unwrap();
        s.rollup_and_prune(Timestamp(now)).unwrap();
        let raw = s.samples(Timestamp(0), Timestamp(now)).unwrap();
        assert_eq!(raw.len(), 1);
        assert_eq!(raw[0].ts, Timestamp(now - 6 * D));
        let hourly = s
            .rollups(
                RollupBucket::Hour,
                Timestamp(now - 92 * D),
                Timestamp(now - 88 * D),
            )
            .unwrap();
        let starts: Vec<_> = hourly.iter().map(|r| r.start).collect();
        assert_eq!(starts, vec![Timestamp(now - 89 * D)]);
    }

    #[test]
    fn retention_follows_settings() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_settings(&Settings {
            raw_keep_days: 1,
            hourly_keep_days: 30,
            ..Settings::default()
        })
        .unwrap();
        let now = 100 * D;
        let at = |t: i64| ping(t, "gateway", Some(1.0));
        s.insert_samples(&[
            at(now - 40 * D),
            at(now - 20 * D),
            at(now - 2 * D),
            at(now - H),
        ])
        .unwrap();
        s.rollup_and_prune(Timestamp(now)).unwrap();
        let raw = s.samples(Timestamp(0), Timestamp(now)).unwrap();
        assert_eq!(raw.len(), 1);
        // The PC was off for weeks: what it had measured is rolled up first.
        let count = |b| s.rollups(b, Timestamp(0), Timestamp(now)).unwrap().len();
        assert_eq!(count(RollupBucket::Hour), 3);
        assert_eq!(count(RollupBucket::Day), 4);
    }

    #[test]
    fn rollups_keep_newest_cap() {
        let mut s = Store::open_in_memory().unwrap();
        let tx = s.conn.transaction().unwrap();
        for i in 0..(ROLLUPS_REPLY_MAX as i64 + 5) {
            tx.execute(
                "INSERT INTO samples_daily VALUES (?1, 'gateway', 'ping', 1, 0, 1, 1, 1, NULL)",
                [i * D],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let r = s
            .rollups(RollupBucket::Day, Timestamp(0), Timestamp(i64::MAX))
            .unwrap();
        assert_eq!(r.len(), ROLLUPS_REPLY_MAX);
        assert_eq!(r[0].start, Timestamp(5 * D));
    }
}
