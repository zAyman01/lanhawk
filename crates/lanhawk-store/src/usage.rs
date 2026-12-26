//! Usage per app and per device by local hour and local day.
//! `hour` is the start of a local clock hour and `day` the start of a local
//! date, both as Unix ms, so every hour belongs to exactly one day.

use crate::{Store, StoreError};
use lanhawk_core::{
    AppId, AppUsage, ByteCounts, DeviceId, DeviceUsage, RollupBucket, SeriesRow, Timestamp,
    USAGE_APPS_MAX, USAGE_DEVICES_MAX, USAGE_SERIES_TOP, UsagePoint, UsageSeries,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;

pub(crate) fn to_sql(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

pub(crate) fn from_sql(n: i64) -> u64 {
    n.max(0) as u64
}

/// Whose usage: the table pairs share one shape.
pub(crate) struct Subject {
    hourly: &'static str,
    daily: &'static str,
    /// The owner column of both tables.
    col: &'static str,
    /// The owner's table and display name (as `o`).
    owner: &'static str,
    name: &'static str,
}

pub(crate) const APPS: Subject = Subject {
    hourly: "usage_hourly",
    daily: "usage_daily",
    col: "app",
    owner: "apps",
    name: "o.name",
};
pub(crate) const DEVICES: Subject = Subject {
    hourly: "usage_device_hourly",
    daily: "usage_device_daily",
    col: "device",
    owner: "devices",
    name: "coalesce(o.label, o.hostname, o.mac)",
};

/// Internet totals, by who counted them (see `internet.rs`).
pub(crate) const INTERNET: Subject = Subject {
    hourly: "internet_hourly",
    daily: "internet_daily",
    col: "meter",
    owner: "meters",
    name: "o.name",
};

impl Subject {
    fn table(&self, bucket: RollupBucket) -> (&'static str, &'static str) {
        match bucket {
            RollupBucket::Hour => (self.hourly, "hour"),
            RollupBucket::Day => (self.daily, "day"),
        }
    }
}

/// Adds bytes to one local hour and its local day.
pub(crate) fn add_rows(
    conn: &Connection,
    who: &Subject,
    hour: Timestamp,
    day: Timestamp,
    rows: &[(i64, ByteCounts)],
) -> rusqlite::Result<()> {
    let col = who.col;
    for (bucket, at) in [(RollupBucket::Hour, hour), (RollupBucket::Day, day)] {
        let (t, start) = who.table(bucket);
        let mut st = conn.prepare_cached(&format!(
            "INSERT INTO {t} ({start}, {col}, bytes_in, bytes_out) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT({start}, {col}) DO UPDATE SET \
             bytes_in = bytes_in + excluded.bytes_in, \
             bytes_out = bytes_out + excluded.bytes_out"
        ))?;
        for (id, c) in rows {
            st.execute(params![at.0, id, to_sql(c.bytes_in), to_sql(c.bytes_out)])?;
        }
    }
    Ok(())
}

/// Moves one device's usage to another, adding where both have the bucket.
pub(crate) fn move_device_usage(
    conn: &Connection,
    from: DeviceId,
    into: DeviceId,
) -> rusqlite::Result<()> {
    for bucket in [RollupBucket::Hour, RollupBucket::Day] {
        let (t, start) = DEVICES.table(bucket);
        conn.execute(
            &format!(
                "INSERT INTO {t} ({start}, device, bytes_in, bytes_out) \
                 SELECT {start}, ?2, bytes_in, bytes_out FROM {t} WHERE device = ?1 \
                 ON CONFLICT({start}, device) DO UPDATE SET \
                 bytes_in = bytes_in + excluded.bytes_in, \
                 bytes_out = bytes_out + excluded.bytes_out"
            ),
            params![from.0, into.0],
        )?;
        conn.execute(&format!("DELETE FROM {t} WHERE device = ?1"), [from.0])?;
    }
    Ok(())
}

impl Store {
    /// The id of the app with `key`, created on first use; name and path are
    /// refreshed.
    pub fn app_id(
        &mut self,
        key: &str,
        name: &str,
        path: Option<&str>,
    ) -> Result<AppId, StoreError> {
        let id = self.conn.query_row(
            "INSERT INTO apps (key, name, path) VALUES (?1, ?2, ?3) \
             ON CONFLICT(key) DO UPDATE SET name = excluded.name, path = excluded.path \
             RETURNING id",
            params![key, name, path],
            |r| r.get(0),
        )?;
        Ok(AppId(id))
    }

    /// Adds one flush to its local hour and local day, in one transaction.
    pub fn add_usage(
        &mut self,
        hour: Timestamp,
        day: Timestamp,
        rows: &[(AppId, ByteCounts)],
    ) -> Result<(), StoreError> {
        let rows: Vec<_> = rows.iter().map(|(app, c)| (app.0, *c)).collect();
        let tx = self.conn.transaction()?;
        add_rows(&tx, &APPS, hour, day, &rows)?;
        tx.commit()?;
        Ok(())
    }

    /// Apps by total over local days `>= from_day`, at most `USAGE_APPS_MAX`;
    /// the rest summed.
    pub fn usage_summary(
        &self,
        from_day: Timestamp,
    ) -> Result<(Vec<AppUsage>, ByteCounts), StoreError> {
        let mut st = self.conn.prepare_cached(
            "SELECT a.id, a.name, a.path, SUM(u.bytes_in), SUM(u.bytes_out) \
             FROM usage_daily u JOIN apps a ON a.id = u.app WHERE u.day >= ?1 \
             GROUP BY a.id ORDER BY SUM(u.bytes_in) + SUM(u.bytes_out) DESC, a.name",
        )?;
        let mut apps = st
            .query_map([from_day.0], |r| {
                Ok(AppUsage {
                    app_id: AppId(r.get(0)?),
                    name: r.get(1)?,
                    path: r.get(2)?,
                    bytes_in: from_sql(r.get(3)?),
                    bytes_out: from_sql(r.get(4)?),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut other = ByteCounts::default();
        for a in apps.drain(USAGE_APPS_MAX.min(apps.len())..) {
            other.add(ByteCounts {
                bytes_in: a.bytes_in,
                bytes_out: a.bytes_out,
            });
        }
        Ok((apps, other))
    }

    /// Devices by total over local days `>= from_day`, at most
    /// `USAGE_DEVICES_MAX`.
    pub fn device_usage_summary(
        &self,
        from_day: Timestamp,
    ) -> Result<Vec<DeviceUsage>, StoreError> {
        let mut st = self.conn.prepare_cached(
            "SELECT device, SUM(bytes_in), SUM(bytes_out) FROM usage_device_daily \
             WHERE day >= ?1 GROUP BY device \
             ORDER BY SUM(bytes_in) + SUM(bytes_out) DESC, device LIMIT ?2",
        )?;
        let rows = st.query_map(params![from_day.0, USAGE_DEVICES_MAX as i64], |r| {
            Ok(DeviceUsage {
                device_id: DeviceId(r.get(0)?),
                bytes_in: from_sql(r.get(1)?),
                bytes_out: from_sql(r.get(2)?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Stacked-chart data of apps from `from`.
    pub fn usage_series(
        &self,
        bucket: RollupBucket,
        from: Timestamp,
    ) -> Result<UsageSeries, StoreError> {
        self.series(&APPS, bucket, from)
    }

    /// Stacked-chart data of devices from `from`.
    pub fn device_usage_series(
        &self,
        bucket: RollupBucket,
        from: Timestamp,
    ) -> Result<UsageSeries, StoreError> {
        self.series(&DEVICES, bucket, from)
    }

    /// The top owners by range total, then "Other" when the rest is
    /// non-zero. Buckets with data only.
    fn series(
        &self,
        who: &Subject,
        bucket: RollupBucket,
        from: Timestamp,
    ) -> Result<UsageSeries, StoreError> {
        let (t, start) = who.table(bucket);
        let (col, owner, name) = (who.col, who.owner, who.name);
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT u.{col}, {name} FROM {t} u JOIN {owner} o ON o.id = u.{col} \
             WHERE u.{start} >= ?1 GROUP BY u.{col} \
             ORDER BY SUM(u.bytes_in) + SUM(u.bytes_out) DESC, {name} LIMIT ?2"
        ))?;
        let top: Vec<(i64, String)> = st
            .query_map(params![from.0, USAGE_SERIES_TOP as i64], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<Result<_, _>>()?;
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {start}, {col}, bytes_in + bytes_out FROM {t} \
             WHERE {start} >= ?1 ORDER BY {start}"
        ))?;
        let rows: Vec<(i64, i64, i64)> = st
            .query_map([from.0], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        let mut starts: Vec<Timestamp> = rows.iter().map(|r| Timestamp(r.0)).collect();
        starts.dedup();
        let slot: HashMap<i64, usize> = starts.iter().enumerate().map(|(i, s)| (s.0, i)).collect();
        let index: HashMap<i64, usize> = top
            .iter()
            .enumerate()
            .map(|(i, (id, _))| (*id, i))
            .collect();
        let mut series: Vec<SeriesRow> = top
            .into_iter()
            .map(|(id, name)| SeriesRow {
                id: Some(id),
                name,
                totals: vec![0; starts.len()],
            })
            .collect();
        let mut other = vec![0u64; starts.len()];
        for (at, id, total) in rows {
            let target = match index.get(&id) {
                Some(&i) => &mut series[i].totals,
                None => &mut other,
            };
            let cell = &mut target[slot[&at]];
            *cell = cell.saturating_add(from_sql(total));
        }
        if other.iter().any(|&v| v > 0) {
            series.push(SeriesRow {
                id: None,
                name: "Other".into(),
                totals: other,
            });
        }
        Ok(UsageSeries {
            bucket,
            starts,
            series,
        })
    }

    /// One app's buckets from `from`, oldest first.
    pub fn usage_app(
        &self,
        app: AppId,
        bucket: RollupBucket,
        from: Timestamp,
    ) -> Result<Vec<UsagePoint>, StoreError> {
        self.points(&APPS, app.0, bucket, from)?
            .ok_or(StoreError::AppNotFound(app))
    }

    /// One device's buckets from `from`, oldest first.
    pub fn device_usage(
        &self,
        device: DeviceId,
        bucket: RollupBucket,
        from: Timestamp,
    ) -> Result<Vec<UsagePoint>, StoreError> {
        self.points(&DEVICES, device.0, bucket, from)?
            .ok_or(StoreError::NotFound(device))
    }

    /// `None` when the owner does not exist.
    pub(crate) fn points(
        &self,
        who: &Subject,
        id: i64,
        bucket: RollupBucket,
        from: Timestamp,
    ) -> Result<Option<Vec<UsagePoint>>, StoreError> {
        let known: Option<i64> = self
            .conn
            .query_row(
                &format!("SELECT id FROM {} WHERE id = ?1", who.owner),
                [id],
                |r| r.get(0),
            )
            .optional()?;
        if known.is_none() {
            return Ok(None);
        }
        let (t, start) = who.table(bucket);
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {start}, bytes_in, bytes_out FROM {t} \
             WHERE {} = ?1 AND {start} >= ?2 ORDER BY {start}",
            who.col
        ))?;
        let pts = st.query_map(params![id, from.0], |r| {
            Ok(UsagePoint {
                start: Timestamp(r.get(0)?),
                bytes_in: from_sql(r.get(1)?),
                bytes_out: from_sql(r.get(2)?),
            })
        })?;
        Ok(Some(pts.collect::<Result<_, _>>()?))
    }
}

#[cfg(test)]
mod tests {
    use crate::{Store, StoreError};
    use lanhawk_core::{AppId, ByteCounts, RollupBucket, Timestamp, USAGE_APPS_MAX};

    const H: i64 = 3_600_000;
    const D: i64 = 24 * H;

    fn bc(i: u64, o: u64) -> ByteCounts {
        ByteCounts {
            bytes_in: i,
            bytes_out: o,
        }
    }

    fn app(s: &mut Store, key: &str) -> AppId {
        s.app_id(key, key, None).unwrap()
    }

    #[test]
    fn app_id_stable() {
        let mut s = Store::open_in_memory().unwrap();
        let a = s.app_id("k", "Old", Some(r"C:\a.exe")).unwrap();
        let b = s.app_id("k", "New", Some(r"C:\a.exe")).unwrap();
        assert_eq!(a, b);
        let (apps, _) = s.usage_summary(Timestamp(0)).unwrap();
        assert!(apps.is_empty());
        s.add_usage(Timestamp(0), Timestamp(0), &[(a, bc(1, 1))])
            .unwrap();
        let (apps, _) = s.usage_summary(Timestamp(0)).unwrap();
        assert_eq!(apps[0].name, "New");
        assert_eq!(apps[0].path.as_deref(), Some(r"C:\a.exe"));
    }

    #[test]
    fn add_usage_accumulates() {
        let mut s = Store::open_in_memory().unwrap();
        let a = app(&mut s, "a");
        s.add_usage(Timestamp(D + H), Timestamp(D), &[(a, bc(1, 2))])
            .unwrap();
        s.add_usage(Timestamp(D + H), Timestamp(D), &[(a, bc(10, 20))])
            .unwrap();
        let (apps, other) = s.usage_summary(Timestamp(D)).unwrap();
        assert_eq!((apps[0].bytes_in, apps[0].bytes_out), (11, 22));
        assert_eq!(other, ByteCounts::default());
        let pts = s.usage_app(a, RollupBucket::Hour, Timestamp(D)).unwrap();
        assert_eq!(pts.len(), 1);
        assert_eq!(pts[0].start, Timestamp(D + H));
        assert_eq!((pts[0].bytes_in, pts[0].bytes_out), (11, 22));
        let days = s.usage_app(a, RollupBucket::Day, Timestamp(0)).unwrap();
        assert_eq!(days[0].start, Timestamp(D));
    }

    #[test]
    fn summary_equals_series_total() {
        let mut s = Store::open_in_memory().unwrap();
        let (a, b) = (app(&mut s, "a"), app(&mut s, "b"));
        for h in 0..3 {
            s.add_usage(
                Timestamp(D + h * H),
                Timestamp(D),
                &[(a, bc(5, 1)), (b, bc(h as u64, 2))],
            )
            .unwrap();
        }
        // Yesterday is outside the range.
        s.add_usage(Timestamp(H), Timestamp(0), &[(a, bc(99, 99))])
            .unwrap();
        let (apps, other) = s.usage_summary(Timestamp(D)).unwrap();
        let summary: u64 =
            apps.iter().map(|a| a.bytes_in + a.bytes_out).sum::<u64>() + other.total();
        let series = s.usage_series(RollupBucket::Hour, Timestamp(D)).unwrap();
        assert_eq!(series.starts.len(), 3);
        let chart: u64 = series.series.iter().flat_map(|x| x.totals.iter()).sum();
        assert_eq!(summary, chart);
        // a: 3 x (5 + 1); b: (0 + 1 + 2) in + 3 x 2 out.
        assert_eq!(summary, 18 + 3 + 6);
    }

    #[test]
    fn summary_caps_and_other() {
        let mut s = Store::open_in_memory().unwrap();
        let mut rows = Vec::new();
        for i in 0..(USAGE_APPS_MAX as u64 + 5) {
            rows.push((app(&mut s, &format!("app{i:04}")), bc(i + 1, 0)));
        }
        s.add_usage(Timestamp(0), Timestamp(0), &rows).unwrap();
        let (apps, other) = s.usage_summary(Timestamp(0)).unwrap();
        assert_eq!(apps.len(), USAGE_APPS_MAX);
        assert_eq!(apps[0].bytes_in, USAGE_APPS_MAX as u64 + 5);
        assert_eq!(other.bytes_in, 1 + 2 + 3 + 4 + 5);
    }

    #[test]
    fn series_top8_and_other() {
        let mut s = Store::open_in_memory().unwrap();
        let mut rows = Vec::new();
        for i in 0..10u64 {
            rows.push((app(&mut s, &format!("app{i}")), bc(100 + i, 0)));
        }
        s.add_usage(Timestamp(0), Timestamp(0), &rows).unwrap();
        s.add_usage(Timestamp(H), Timestamp(0), &rows[9..]).unwrap();
        let series = s.usage_series(RollupBucket::Hour, Timestamp(0)).unwrap();
        assert_eq!(series.bucket, RollupBucket::Hour);
        assert_eq!(series.starts, vec![Timestamp(0), Timestamp(H)]);
        assert_eq!(series.series.len(), 9);
        assert_eq!(series.series[0].name, "app9");
        let last = series.series.last().unwrap();
        assert_eq!((last.id, last.name.as_str()), (None, "Other"));
        // app0 and app1 are the smallest; only app9 used the second hour.
        assert_eq!(last.totals, vec![100 + 101, 0]);
        assert_eq!(series.series[0].totals, vec![109, 109]);
        assert!(series.series.iter().all(|x| x.totals.len() == 2));
    }

    #[test]
    fn series_without_other_when_few_apps() {
        let mut s = Store::open_in_memory().unwrap();
        let a = app(&mut s, "a");
        s.add_usage(Timestamp(0), Timestamp(0), &[(a, bc(1, 0))])
            .unwrap();
        let series = s.usage_series(RollupBucket::Day, Timestamp(0)).unwrap();
        assert_eq!(series.series.len(), 1);
        assert_eq!(series.series[0].id, Some(a.0));
    }

    #[test]
    fn usage_app_unknown() {
        let s = Store::open_in_memory().unwrap();
        assert!(matches!(
            s.usage_app(AppId(999), RollupBucket::Hour, Timestamp(0)),
            Err(StoreError::AppNotFound(AppId(999)))
        ));
    }

    #[test]
    fn prune_usage_hourly_90_days() {
        let mut s = Store::open_in_memory().unwrap();
        let a = app(&mut s, "a");
        let now = 200 * D;
        s.add_usage(
            Timestamp(now - 91 * D),
            Timestamp(now - 91 * D),
            &[(a, bc(1, 0))],
        )
        .unwrap();
        s.add_usage(
            Timestamp(now - 89 * D),
            Timestamp(now - 89 * D),
            &[(a, bc(1, 0))],
        )
        .unwrap();
        s.rollup_and_prune(Timestamp(now)).unwrap();
        let hours = s.usage_app(a, RollupBucket::Hour, Timestamp(0)).unwrap();
        assert_eq!(hours.len(), 1);
        let days = s.usage_app(a, RollupBucket::Day, Timestamp(0)).unwrap();
        assert_eq!(days.len(), 2);
    }
}
