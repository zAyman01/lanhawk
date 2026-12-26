//! Per-device traffic from the router's cumulative counters.

use crate::devices::resolve_mac;
use crate::usage::{DEVICES, add_rows, from_sql, to_sql};
use crate::{Store, StoreError, enum_to_sql};
use lanhawk_core::{
    ByteCounts, Device, DeviceId, DeviceUsage, HourSlice, Mac, RouterClient, Timestamp,
    TrafficCounter, TypeGuess,
};
use rusqlite::{OptionalExtension, params};
use std::collections::{BTreeMap, HashMap};

/// A longer pause starts over: spreading it evenly would say nothing true.
pub(crate) const MAX_GAP_MS: i64 = 35 * 86_400_000;
/// More than this between two reads (1 PiB, over 2 Gbit/s for the longest gap)
/// is a broken counter. Stored, it would overflow every later sum.
pub(crate) const MAX_MOVED: u64 = 1 << 50;

/// Bytes of one local hour, by device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceHour {
    pub hour: Timestamp,
    pub devices: Vec<DeviceUsage>,
}

impl Store {
    /// Adds what moved since the last read of this router, spread over
    /// `split(last read)`, the hours up to `now`. The first read is only a
    /// baseline. Counters of MACs that are not known devices are remembered
    /// but not counted.
    pub fn record_router_traffic(
        &mut self,
        router: Mac,
        counters: &[TrafficCounter],
        now: Timestamp,
        split: impl FnOnce(Timestamp) -> Vec<HourSlice>,
    ) -> Result<Vec<DeviceHour>, StoreError> {
        let router = router.to_string();
        let tx = self.conn.transaction()?;
        let last: Option<i64> = tx
            .query_row(
                "SELECT at FROM router_polls WHERE router = ?1",
                [&router],
                |r| r.get(0),
            )
            .optional()?;
        // A clock set back also starts over.
        let last = last.filter(|at| (0..=MAX_GAP_MS).contains(&(now.0 - at)));

        let mut known: HashMap<String, (u64, u64)> = HashMap::new();
        if last.is_some() {
            let mut st = tx.prepare("SELECT mac, rx, tx FROM router_counters WHERE router = ?1")?;
            let rows = st.query_map([&router], |r| {
                Ok((r.get(0)?, (from_sql(r.get(1)?), from_sql(r.get(2)?))))
            })?;
            known = rows.collect::<Result<_, _>>()?;
        } else {
            tx.execute("DELETE FROM router_counters WHERE router = ?1", [&router])?;
        }

        let mut moved: BTreeMap<i64, ByteCounts> = BTreeMap::new();
        for c in counters {
            let mac = c.mac.to_string();
            if last.is_some() {
                // A client first seen after the baseline counts from zero.
                let (rx, tx_) = known.get(&mac).copied().unwrap_or_default();
                // A drop means a restart or a restored database: how much
                // moved is unknown, so nothing is counted.
                if let (Some(bytes_in), Some(bytes_out)) =
                    (c.rx.checked_sub(rx), c.tx.checked_sub(tx_))
                    && (bytes_in > 0 || bytes_out > 0)
                    && bytes_in.max(bytes_out) <= MAX_MOVED
                    && let Some(device) = resolve_mac(&tx, &c.mac)?
                {
                    moved.entry(device.0).or_default().add(ByteCounts {
                        bytes_in,
                        bytes_out,
                    });
                }
            }
            tx.execute(
                "INSERT OR REPLACE INTO router_counters (router, mac, rx, tx) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![router, mac, to_sql(c.rx), to_sql(c.tx)],
            )?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO router_polls (router, at) VALUES (?1, ?2)",
            params![router, now.0],
        )?;

        let mut hours = Vec::new();
        if let Some(last) = last
            && !moved.is_empty()
        {
            for (slice, rows) in spread(&moved, &split(Timestamp(last))) {
                add_rows(&tx, &DEVICES, slice.hour, slice.day, &rows)?;
                hours.push(DeviceHour {
                    hour: slice.hour,
                    devices: rows
                        .into_iter()
                        .map(|(id, c)| DeviceUsage {
                            device_id: DeviceId(id),
                            bytes_in: c.bytes_in,
                            bytes_out: c.bytes_out,
                        })
                        .collect(),
                });
            }
        }
        tx.commit()?;
        Ok(hours)
    }

    /// Fills missing hostnames with the names the router knows, and the type
    /// `guess` reads from such a name; returns the devices that changed.
    pub fn fill_hostnames(
        &mut self,
        clients: &[RouterClient],
        guess: impl Fn(&str) -> TypeGuess,
    ) -> Result<Vec<Device>, StoreError> {
        let tx = self.conn.transaction()?;
        let mut changed = Vec::new();
        for c in clients {
            let Some(name) = &c.name else { continue };
            let Some(id) = resolve_mac(&tx, &c.mac)? else {
                continue;
            };
            let guess = guess(name);
            let n = tx.execute(
                &format!(
                    "UPDATE devices SET hostname = ?2, {} WHERE id = ?1 AND hostname IS NULL",
                    crate::devices::SET_BETTER_TYPE
                ),
                params![
                    id.0,
                    name,
                    enum_to_sql(&guess.device_type),
                    guess.source as i64
                ],
            )?;
            if n > 0 {
                changed.push(crate::devices::get(&tx, id)?);
            }
        }
        tx.commit()?;
        Ok(changed)
    }
}

type SliceRows = (HourSlice, Vec<(i64, ByteCounts)>);

/// Splits each device's bytes over the slices by their length. The parts of a
/// device always add up to its total.
pub(crate) fn spread(moved: &BTreeMap<i64, ByteCounts>, slices: &[HourSlice]) -> Vec<SliceRows> {
    let total: i64 = slices.iter().map(|s| s.ms).sum();
    let mut done = 0;
    let mut out = Vec::new();
    for (i, slice) in slices.iter().enumerate() {
        let from = done;
        done += slice.ms;
        let last = i + 1 == slices.len();
        // The bytes up to an instant, minus those up to the slice's start.
        let part = |n: u64| {
            let until = |ms: i64| {
                if total == 0 {
                    0
                } else {
                    (u128::from(n) * ms as u128 / total as u128) as u64
                }
            };
            (if last { n } else { until(done) }) - until(from)
        };
        let rows: Vec<_> = moved
            .iter()
            .map(|(id, c)| {
                let c = ByteCounts {
                    bytes_in: part(c.bytes_in),
                    bytes_out: part(c.bytes_out),
                };
                (*id, c)
            })
            .filter(|(_, c)| c.total() > 0)
            .collect();
        if !rows.is_empty() {
            out.push((*slice, rows));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::{DeviceType, Observation, ObservationSource, RollupBucket, TypeSource};

    const H: i64 = 3_600_000;
    const D: i64 = 24 * H;
    const ROUTER: Mac = Mac([2, 0, 0, 0, 0, 1]);
    const PHONE: Mac = Mac([2, 0, 0, 0, 0, 2]);
    const TV: Mac = Mac([2, 0, 0, 0, 0, 3]);

    fn device(s: &mut Store, mac: Mac) -> DeviceId {
        let obs = Observation {
            mac,
            ip: "192.168.1.9".parse().unwrap(),
            hostname: None,
            vendor: None,
            type_hint: TypeGuess::UNKNOWN,
            source: ObservationSource::Arp,
        };
        s.observe(&obs, TypeGuess::UNKNOWN, Timestamp(0))
            .unwrap()
            .device
            .id
    }

    fn c(mac: Mac, rx: u64, tx: u64) -> TrafficCounter {
        TrafficCounter { mac, rx, tx }
    }

    /// UTC hours and days.
    fn poll(s: &mut Store, now: i64, counters: &[TrafficCounter]) -> Vec<DeviceHour> {
        s.record_router_traffic(ROUTER, counters, Timestamp(now), |from| {
            let mut out = Vec::new();
            let mut at = from.0;
            loop {
                let hour = at - at % H;
                let next = (hour + H).min(now);
                out.push(HourSlice {
                    hour: Timestamp(hour),
                    day: Timestamp(at - at % D),
                    ms: next - at,
                });
                at = next;
                if at >= now {
                    return out;
                }
            }
        })
        .unwrap()
    }

    fn totals(s: &Store) -> Vec<(DeviceId, u64, u64)> {
        s.device_usage_summary(Timestamp(0))
            .unwrap()
            .iter()
            .map(|u| (u.device_id, u.bytes_in, u.bytes_out))
            .collect()
    }

    #[test]
    fn first_poll_is_baseline() {
        let mut s = Store::open_in_memory().unwrap();
        let phone = device(&mut s, PHONE);
        assert!(poll(&mut s, 1000, &[c(PHONE, 5_000_000, 100)]).is_empty());
        let hours = poll(&mut s, 61_000, &[c(PHONE, 5_000_700, 130)]);
        assert_eq!(hours.len(), 1);
        assert_eq!(hours[0].hour, Timestamp(0));
        assert_eq!(totals(&s), [(phone, 700, 30)]);
    }

    #[test]
    fn counter_drop_counts_nothing() {
        let mut s = Store::open_in_memory().unwrap();
        let phone = device(&mut s, PHONE);
        poll(&mut s, 0, &[c(PHONE, 9_000, 9_000)]);
        // Restored from an old database: one direction lower, one higher.
        assert!(poll(&mut s, 60_000, &[c(PHONE, 4_000, 9_500)]).is_empty());
        poll(&mut s, 120_000, &[c(PHONE, 4_010, 9_501)]);
        assert_eq!(totals(&s), [(phone, 10, 1)]);
    }

    #[test]
    fn absurd_counters_count_nothing() {
        let mut s = Store::open_in_memory().unwrap();
        let tv = device(&mut s, TV);
        poll(&mut s, 0, &[]);
        assert!(poll(&mut s, 60_000, &[c(TV, u64::MAX, u64::MAX)]).is_empty());
        poll(&mut s, 120_000, &[c(TV, 100, 100)]);
        poll(&mut s, 180_000, &[c(TV, 142, 101)]);
        assert_eq!(totals(&s), [(tv, 42, 1)]);
    }

    #[test]
    fn new_client_counts_from_zero() {
        let mut s = Store::open_in_memory().unwrap();
        let tv = device(&mut s, TV);
        poll(&mut s, 0, &[]);
        poll(&mut s, 60_000, &[c(TV, 42, 0)]);
        assert_eq!(totals(&s), [(tv, 42, 0)]);
    }

    #[test]
    fn unknown_device_is_not_counted_later() {
        let mut s = Store::open_in_memory().unwrap();
        poll(&mut s, 0, &[]);
        assert!(poll(&mut s, 60_000, &[c(TV, 1_000, 0)]).is_empty());
        let tv = device(&mut s, TV);
        poll(&mut s, 120_000, &[c(TV, 1_005, 0)]);
        assert_eq!(totals(&s), [(tv, 5, 0)]);
    }

    #[test]
    fn gap_is_spread_over_hours() {
        let mut s = Store::open_in_memory().unwrap();
        let phone = device(&mut s, PHONE);
        // 22:30 to 01:00.
        poll(&mut s, 22 * H + H / 2, &[c(PHONE, 0, 0)]);
        let hours = poll(&mut s, D + H, &[c(PHONE, 1_001, 0)]);
        let got: Vec<_> = hours
            .iter()
            .map(|h| (h.hour.0 / H, h.devices[0].bytes_in))
            .collect();
        assert_eq!(got, [(22, 200), (23, 400), (24, 401)]);
        let days = s
            .device_usage(phone, RollupBucket::Day, Timestamp(0))
            .unwrap();
        let days: Vec<_> = days.iter().map(|p| (p.start.0, p.bytes_in)).collect();
        assert_eq!(days, [(0, 600), (D, 401)]);
        // One byte over three hours: two of them have nothing to report.
        assert_eq!(poll(&mut s, D + 4 * H, &[c(PHONE, 1_002, 0)]).len(), 1);
    }

    #[test]
    fn long_gap_or_clock_set_back_starts_over() {
        let mut s = Store::open_in_memory().unwrap();
        device(&mut s, PHONE);
        poll(&mut s, 0, &[c(PHONE, 0, 0)]);
        assert!(poll(&mut s, 36 * D, &[c(PHONE, 1 << 40, 0)]).is_empty());
        assert!(poll(&mut s, 35 * D, &[c(PHONE, 1 << 41, 0)]).is_empty());
        assert!(totals(&s).is_empty());
    }

    #[test]
    fn routers_have_separate_baselines() {
        let mut s = Store::open_in_memory().unwrap();
        device(&mut s, PHONE);
        poll(&mut s, 0, &[c(PHONE, 0, 0)]);
        let other = s
            .record_router_traffic(TV, &[c(PHONE, 1 << 30, 0)], Timestamp(60_000), |_| {
                unreachable!("baseline")
            })
            .unwrap();
        assert!(other.is_empty());
    }

    #[test]
    fn merge_adds_device_usage() {
        let mut s = Store::open_in_memory().unwrap();
        let (phone, tv) = (device(&mut s, PHONE), device(&mut s, TV));
        poll(&mut s, 0, &[]);
        poll(&mut s, 60_000, &[c(PHONE, 10, 1), c(TV, 5, 2)]);
        s.merge(phone, tv).unwrap();
        assert_eq!(totals(&s), [(tv, 15, 3)]);
        // The merged MAC keeps counting for the survivor.
        poll(&mut s, 120_000, &[c(PHONE, 11, 1), c(TV, 5, 2)]);
        let hours = s
            .device_usage(tv, RollupBucket::Hour, Timestamp(0))
            .unwrap();
        assert_eq!(
            hours
                .iter()
                .map(|p| (p.bytes_in, p.bytes_out))
                .collect::<Vec<_>>(),
            [(16, 3)]
        );
        let series = s
            .device_usage_series(RollupBucket::Hour, Timestamp(0))
            .unwrap();
        assert_eq!(series.series.len(), 1);
        assert_eq!(series.series[0].name, TV.to_string());
    }

    #[test]
    fn router_names_fill_empty_hostnames_only() {
        let mut s = Store::open_in_memory().unwrap();
        let phone = device(&mut s, PHONE);
        let name = |n: &str| RouterClient {
            online: true,
            mac: PHONE,
            ip: None,
            name: Some(n.into()),
        };
        let guess = |n: &str| {
            assert_eq!(n, "pixel");
            TypeGuess {
                device_type: DeviceType::Phone,
                source: TypeSource::Hostname,
            }
        };
        let changed = s.fill_hostnames(&[name("pixel")], guess).unwrap();
        assert_eq!(changed[0].id, phone);
        assert_eq!(changed[0].hostname.as_deref(), Some("pixel"));
        assert_eq!(changed[0].device_type, DeviceType::Phone);
        let other = s.fill_hostnames(&[name("other")], |_| TypeGuess::UNKNOWN);
        assert!(other.unwrap().is_empty());
    }
}
