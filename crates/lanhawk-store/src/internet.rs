//! Internet totals and the data plan measured with them. A "meter" is who
//! counted: a router, by its MAC, or this PC when the router does not count.

use crate::router::{MAX_GAP_MS, MAX_MOVED, spread};
use crate::usage::{INTERNET, add_rows, from_sql, to_sql};
use crate::{Store, StoreError, enum_to_sql};
use lanhawk_core::{
    AlertKind, ByteCounts, DataPlan, DataSource, HourSlice, InternetTick, InternetUsage, Mac,
    RollupBucket, Timestamp, UsagePoint, WanCounters,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const THIS_PC: &str = "this-pc";
const CORRECTION_KEY: &str = "data_correction";
const ALERTS_RESET_KEY: &str = "data_alerts_reset";

/// What the provider said was used in a cycle, and what was counted when the
/// user entered it. Later traffic is added on top.
#[derive(Debug, Serialize, Deserialize)]
struct Correction {
    cycle: Timestamp,
    used: u64,
    meter: Option<i64>,
    counted: u64,
}

fn sum(points: &[UsagePoint]) -> u64 {
    points.iter().fold(0, |n, p| {
        n.saturating_add(p.bytes_in).saturating_add(p.bytes_out)
    })
}

impl Store {
    /// Adds what the internet connection moved since the last read of this
    /// router, spread over `split(last read)`. The first read is only a
    /// baseline.
    pub fn record_router_internet(
        &mut self,
        router: Mac,
        counters: WanCounters,
        now: Timestamp,
        split: impl FnOnce(Timestamp) -> Vec<HourSlice>,
    ) -> Result<Vec<InternetTick>, StoreError> {
        let name = router.to_string();
        let tx = self.conn.transaction()?;
        let last: Option<(i64, i64, WanCounters)> = tx
            .query_row(
                "SELECT id, at, rx, tx, uptime FROM meters WHERE name = ?1",
                [&name],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        WanCounters {
                            rx: from_sql(r.get(2)?),
                            tx: from_sql(r.get(3)?),
                            uptime_secs: r.get::<_, Option<i64>>(4)?.map(from_sql),
                        },
                    ))
                },
            )
            .optional()?;
        tx.execute(
            "INSERT INTO meters (name, at, rx, tx, uptime) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(name) DO UPDATE SET at = excluded.at, rx = excluded.rx, \
             tx = excluded.tx, uptime = excluded.uptime",
            params![
                name,
                now.0,
                to_sql(counters.rx),
                to_sql(counters.tx),
                counters.uptime_secs.map(to_sql)
            ],
        )?;
        let mut ticks = Vec::new();
        // A clock set back, or a very long pause, also starts over.
        if let Some((id, at, before)) = last
            && (0..=MAX_GAP_MS).contains(&(now.0 - at))
        {
            let moved = counters.moved_since(&before, (now.0 - at) as u64 / 1000);
            if moved.total() > 0 && moved.bytes_in.max(moved.bytes_out) <= MAX_MOVED {
                let moved = BTreeMap::from([(id, moved)]);
                for (slice, rows) in spread(&moved, &split(Timestamp(at))) {
                    add_rows(&tx, &INTERNET, slice.hour, slice.day, &rows)?;
                    ticks.extend(rows.iter().map(|(_, c)| InternetTick {
                        source: DataSource::Router,
                        hour: slice.hour,
                        bytes_in: c.bytes_in,
                        bytes_out: c.bytes_out,
                    }));
                }
            }
        }
        tx.commit()?;
        Ok(ticks)
    }

    /// Adds this PC's own internet traffic to one local hour and day.
    pub fn add_pc_internet(
        &mut self,
        hour: Timestamp,
        day: Timestamp,
        moved: ByteCounts,
    ) -> Result<InternetTick, StoreError> {
        let tx = self.conn.transaction()?;
        // `at` stays 0: this PC never counts as a router that reported.
        tx.execute(
            "INSERT OR IGNORE INTO meters (name, at, rx, tx) VALUES (?1, 0, 0, 0)",
            [THIS_PC],
        )?;
        let id: i64 = tx.query_row("SELECT id FROM meters WHERE name = ?1", [THIS_PC], |r| {
            r.get(0)
        })?;
        add_rows(&tx, &INTERNET, hour, day, &[(id, moved)])?;
        tx.commit()?;
        Ok(InternetTick {
            source: DataSource::ThisPc,
            hour,
            bytes_in: moved.bytes_in,
            bytes_out: moved.bytes_out,
        })
    }

    /// The router that reported last, if it did since `from`; else this PC,
    /// which has no id before its first traffic.
    fn meter(&self, from: Timestamp) -> Result<(DataSource, Option<i64>), StoreError> {
        let router: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM meters WHERE at >= ?1 AND at > 0 ORDER BY at DESC LIMIT 1",
                [from.0],
                |r| r.get(0),
            )
            .optional()?;
        if router.is_some() {
            return Ok((DataSource::Router, router));
        }
        let pc = self
            .conn
            .query_row("SELECT id FROM meters WHERE name = ?1", [THIS_PC], |r| {
                r.get(0)
            })
            .optional()?;
        Ok((DataSource::ThisPc, pc))
    }

    fn meter_points(
        &self,
        meter: Option<i64>,
        bucket: RollupBucket,
        from: Timestamp,
    ) -> Result<Vec<UsagePoint>, StoreError> {
        Ok(match meter {
            Some(id) => self
                .points(&INTERNET, id, bucket, from)?
                .unwrap_or_default(),
            None => Vec::new(),
        })
    }

    /// Internet traffic by hour or day from `from`.
    pub fn internet_usage(
        &self,
        bucket: RollupBucket,
        from: Timestamp,
    ) -> Result<InternetUsage, StoreError> {
        let (source, meter) = self.meter(from)?;
        Ok(InternetUsage {
            source,
            points: self.meter_points(meter, bucket, from)?,
        })
    }

    /// The data plan's current cycle, `start` to `end` (local midnights).
    pub fn data_plan(
        &self,
        start: Timestamp,
        end: Timestamp,
        limit: Option<u64>,
    ) -> Result<DataPlan, StoreError> {
        let (source, meter) = self.meter(start)?;
        let days = self.meter_points(meter, RollupBucket::Day, start)?;
        let counted = sum(&days);
        let correction = self
            .saved::<Correction>(CORRECTION_KEY)?
            .filter(|c| c.cycle == start);
        let used = match &correction {
            None => counted,
            // Another meter took over: all it counted came later.
            Some(c) if c.meter != meter => c.used.saturating_add(counted),
            Some(c) => c.used.saturating_add(counted.saturating_sub(c.counted)),
        };
        Ok(DataPlan {
            source,
            start,
            end,
            used,
            limit,
            corrected: correction.is_some(),
            days,
        })
    }

    /// Sets what the provider counted so far in the cycle that began at
    /// `start`; `None` goes back to Lanhawk's own count.
    pub fn set_data_used(&mut self, start: Timestamp, used: Option<u64>) -> Result<(), StoreError> {
        let Some(used) = used else {
            self.conn
                .execute("DELETE FROM settings WHERE key = ?1", [CORRECTION_KEY])?;
            return Ok(());
        };
        let (_, meter) = self.meter(start)?;
        let counted = sum(&self.meter_points(meter, RollupBucket::Day, start)?);
        self.save(
            CORRECTION_KEY,
            &Correction {
                cycle: start,
                used,
                meter,
                counted,
            },
        )
    }

    /// The highest share of the plan, in percent, that an alert has reported
    /// in the cycle that began at `start`.
    pub fn reported_data_share(&self, start: Timestamp) -> Result<Option<i64>, StoreError> {
        let reset = self.saved::<Timestamp>(ALERTS_RESET_KEY)?;
        let from = reset.map_or(start.0, |r| start.0.max(r.0 + 1));
        Ok(self.conn.query_row(
            "SELECT max(value) FROM alerts WHERE kind = ?1 AND ts >= ?2",
            params![enum_to_sql(&AlertKind::DataLimit), from],
            |r| r.get(0),
        )?)
    }

    /// Lets the alerts of this cycle go out again: the plan or its count was
    /// changed, so the ones so far say nothing about it.
    pub fn reset_data_alerts(&mut self, at: Timestamp) -> Result<(), StoreError> {
        self.save(ALERTS_RESET_KEY, &at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 3_600_000;
    const D: i64 = 24 * H;
    const ROUTER: Mac = Mac([2, 0, 0, 0, 0, 1]);
    const OTHER: Mac = Mac([2, 0, 0, 0, 0, 9]);

    fn wan(rx: u64, tx: u64) -> WanCounters {
        WanCounters {
            rx,
            tx,
            uptime_secs: None,
        }
    }

    /// One slice in the hour of `now`, UTC.
    fn read(s: &mut Store, router: Mac, now: i64, c: WanCounters) -> Vec<InternetTick> {
        s.record_router_internet(router, c, Timestamp(now), |from| {
            vec![HourSlice {
                hour: Timestamp(now - now % H),
                day: Timestamp(now - now % D),
                ms: now - from.0,
            }]
        })
        .unwrap()
    }

    fn pc(s: &mut Store, at: i64, bytes: u64) {
        let moved = ByteCounts {
            bytes_in: bytes,
            bytes_out: 0,
        };
        s.add_pc_internet(Timestamp(at - at % H), Timestamp(at - at % D), moved)
            .unwrap();
    }

    fn plan(s: &Store) -> DataPlan {
        s.data_plan(Timestamp(0), Timestamp(30 * D), Some(1_000))
            .unwrap()
    }

    #[test]
    fn first_read_is_a_baseline_then_differences_count() {
        let mut s = Store::open_in_memory().unwrap();
        assert!(read(&mut s, ROUTER, 1_000, wan(5_000_000, 100)).is_empty());
        let ticks = read(&mut s, ROUTER, 61_000, wan(5_000_700, 130));
        assert_eq!(
            ticks,
            [InternetTick {
                source: DataSource::Router,
                hour: Timestamp(0),
                bytes_in: 700,
                bytes_out: 30
            }]
        );
        let used = s.internet_usage(RollupBucket::Hour, Timestamp(0)).unwrap();
        assert_eq!(used.source, DataSource::Router);
        assert_eq!(
            (used.points[0].bytes_in, used.points[0].bytes_out),
            (700, 30)
        );
    }

    #[test]
    fn restart_long_pause_and_absurd_counters_count_nothing() {
        let mut s = Store::open_in_memory().unwrap();
        read(&mut s, ROUTER, 0, wan(9_000, 9_000));
        assert!(read(&mut s, ROUTER, 60_000, wan(10, 10)).is_empty());
        assert!(read(&mut s, ROUTER, 120_000, wan(u64::MAX, 10)).is_empty());
        assert_eq!(plan(&s).used, 0);
    }

    #[test]
    fn a_long_pause_or_a_clock_set_back_starts_over() {
        for (second, counts) in [(35 * D, true), (35 * D + 1, false), (-1, false)] {
            let mut s = Store::open_in_memory().unwrap();
            read(&mut s, ROUTER, 0, wan(0, 0));
            let ticks = read(&mut s, ROUTER, second, wan(0, 900));
            assert_eq!(!ticks.is_empty(), counts, "{second}");
        }
    }

    #[test]
    fn a_reconnect_during_a_pause_is_no_full_counter() {
        let near_full = u64::from(u32::MAX) - 99;
        // An hour later: up all the time, or reconnected in between.
        for (uptime, moved) in [(3_700, 500), (2_000, 0)] {
            let mut s = Store::open_in_memory().unwrap();
            let up = |rx, secs| WanCounters {
                uptime_secs: Some(secs),
                ..wan(rx, 0)
            };
            read(&mut s, ROUTER, 0, up(near_full, 100));
            read(&mut s, ROUTER, H, up(400, uptime));
            assert_eq!(plan(&s).used, moved, "{uptime}");
        }
    }

    #[test]
    fn this_pc_counts_only_while_no_router_does() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(plan(&s).source, DataSource::ThisPc);
        pc(&mut s, H, 500);
        assert_eq!((plan(&s).source, plan(&s).used), (DataSource::ThisPc, 500));
        read(&mut s, ROUTER, 2 * H, wan(0, 0));
        read(&mut s, ROUTER, 2 * H + 60_000, wan(80, 0));
        pc(&mut s, 3 * H, 500);
        assert_eq!((plan(&s).source, plan(&s).used), (DataSource::Router, 80));
    }

    #[test]
    fn a_router_that_was_replaced_hands_over() {
        let mut s = Store::open_in_memory().unwrap();
        read(&mut s, OTHER, 0, wan(0, 0));
        read(&mut s, OTHER, 60_000, wan(70, 0));
        read(&mut s, ROUTER, 120_000, wan(0, 0));
        read(&mut s, ROUTER, 180_000, wan(5, 0));
        assert_eq!(plan(&s).used, 5);
    }

    #[test]
    fn provider_count_is_the_new_start() {
        let mut s = Store::open_in_memory().unwrap();
        pc(&mut s, H, 100);
        s.set_data_used(Timestamp(0), Some(640)).unwrap();
        assert_eq!((plan(&s).used, plan(&s).corrected), (640, true));
        pc(&mut s, D, 60);
        assert_eq!(plan(&s).used, 700);
        // The router takes over: its count starts after the correction.
        read(&mut s, ROUTER, 2 * D, wan(0, 0));
        read(&mut s, ROUTER, 2 * D + 60_000, wan(9, 0));
        assert_eq!(plan(&s).used, 649);
        s.set_data_used(Timestamp(0), None).unwrap();
        assert_eq!((plan(&s).used, plan(&s).corrected), (9, false));
    }

    #[test]
    fn reported_share_starts_over_with_a_cycle_or_a_changed_plan() {
        let mut s = Store::open_in_memory().unwrap();
        let mut add = |kind, value, t| {
            s.record_network_alert(kind, Some(value), Timestamp(t))
                .unwrap();
        };
        add(AlertKind::DataLimit, 100, 10);
        add(AlertKind::DataLimit, 80, 50);
        add(AlertKind::InternetBack, 9_000, 60);
        let share = |s: &Store, start| s.reported_data_share(Timestamp(start)).unwrap();
        assert_eq!(share(&s, 0), Some(100));
        assert_eq!(share(&s, 20), Some(80));
        assert_eq!(share(&s, 51), None);
        // Changed in the cycle before: only this one counts all the same.
        s.reset_data_alerts(Timestamp(5)).unwrap();
        assert_eq!(share(&s, 20), Some(80));
        s.reset_data_alerts(Timestamp(10)).unwrap();
        assert_eq!(share(&s, 0), Some(80));
        s.reset_data_alerts(Timestamp(50)).unwrap();
        assert_eq!(share(&s, 0), None);
    }

    #[test]
    fn correction_ends_with_its_cycle() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_data_used(Timestamp(0), Some(640)).unwrap();
        pc(&mut s, 30 * D, 5);
        let next = s
            .data_plan(Timestamp(30 * D), Timestamp(60 * D), None)
            .unwrap();
        assert_eq!((next.used, next.corrected, next.limit), (5, false, None));
    }
}
