//! Per-app usage by local hour and local day (design: M3 usage).
//! `usage_hourly.hour` is the start of a local clock hour and
//! `usage_daily.day` the start of a local date, both as Unix ms, so every
//! hour belongs to exactly one day.

use crate::{Store, StoreError};
use lanhawk_core::{
    AppId, AppSeries, AppUsage, ByteCounts, RollupBucket, Timestamp, USAGE_APPS_MAX,
    USAGE_SERIES_TOP, UsagePoint, UsageSeries,
};
use rusqlite::{OptionalExtension, params};
use std::collections::HashMap;

fn to_sql(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn from_sql(n: i64) -> u64 {
    n.max(0) as u64
}

fn table(bucket: RollupBucket) -> (&'static str, &'static str) {
    match bucket {
        RollupBucket::Hour => ("usage_hourly", "hour"),
        RollupBucket::Day => ("usage_daily", "day"),
    }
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
        let tx = self.conn.transaction()?;
        for (t, col, at) in [("usage_hourly", "hour", hour), ("usage_daily", "day", day)] {
            let mut st = tx.prepare_cached(&format!(
                "INSERT INTO {t} ({col}, app, bytes_in, bytes_out) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT({col}, app) DO UPDATE SET \
                 bytes_in = bytes_in + excluded.bytes_in, \
                 bytes_out = bytes_out + excluded.bytes_out"
            ))?;
            for (app, c) in rows {
                st.execute(params![
                    at.0,
                    app.0,
                    to_sql(c.bytes_in),
                    to_sql(c.bytes_out)
                ])?;
            }
        }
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

    /// Stacked-chart data from `from`: the top apps by range total, then
    /// "Other" when the rest is non-zero. Buckets with data only.
    pub fn usage_series(
        &self,
        bucket: RollupBucket,
        from: Timestamp,
    ) -> Result<UsageSeries, StoreError> {
        let (t, col) = table(bucket);
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT u.app, a.name FROM {t} u JOIN apps a ON a.id = u.app WHERE u.{col} >= ?1 \
             GROUP BY u.app ORDER BY SUM(u.bytes_in) + SUM(u.bytes_out) DESC, a.name LIMIT ?2"
        ))?;
        let top: Vec<(i64, String)> = st
            .query_map(params![from.0, USAGE_SERIES_TOP as i64], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<Result<_, _>>()?;
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {col}, app, bytes_in + bytes_out FROM {t} WHERE {col} >= ?1 ORDER BY {col}"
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
        let mut series: Vec<AppSeries> = top
            .into_iter()
            .map(|(id, name)| AppSeries {
                app_id: Some(AppId(id)),
                name,
                totals: vec![0; starts.len()],
            })
            .collect();
        let mut other = vec![0u64; starts.len()];
        for (at, app, total) in rows {
            let target = match index.get(&app) {
                Some(&i) => &mut series[i].totals,
                None => &mut other,
            };
            let cell = &mut target[slot[&at]];
            *cell = cell.saturating_add(from_sql(total));
        }
        if other.iter().any(|&v| v > 0) {
            series.push(AppSeries {
                app_id: None,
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
        let known: Option<i64> = self
            .conn
            .query_row("SELECT id FROM apps WHERE id = ?1", [app.0], |r| r.get(0))
            .optional()?;
        if known.is_none() {
            return Err(StoreError::AppNotFound(app));
        }
        let (t, col) = table(bucket);
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {col}, bytes_in, bytes_out FROM {t} WHERE app = ?1 AND {col} >= ?2 ORDER BY {col}"
        ))?;
        let pts = st
            .query_map(params![app.0, from.0], |r| {
                Ok(UsagePoint {
                    start: Timestamp(r.get(0)?),
                    bytes_in: from_sql(r.get(1)?),
                    bytes_out: from_sql(r.get(2)?),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(pts)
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
        assert_eq!((last.app_id, last.name.as_str()), (None, "Other"));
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
        assert_eq!(series.series[0].app_id, Some(a));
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
