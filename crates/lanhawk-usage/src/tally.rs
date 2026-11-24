//! Kernel-Network event classification and the per-PID byte tally.

use crate::identity::AppIdentity;
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

pub use lanhawk_core::ByteCounts as Counts;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    In,
    Out,
}

/// Maps a `Microsoft-Windows-Kernel-Network` event ID to a direction:
/// TCP 10/11 (IPv4) and 26/27 (IPv6), UDP 42/43 (IPv4) and 58/59 (IPv6).
/// Other events (connect, retransmit, ...) carry no new payload.
pub fn classify(event_id: u16) -> Option<Direction> {
    match event_id {
        10 | 26 | 42 | 58 => Some(Direction::Out),
        11 | 27 | 43 | 59 => Some(Direction::In),
        _ => None,
    }
}

/// Loopback traffic never leaves the PC, so it is not network usage.
pub fn is_loopback(saddr: IpAddr, daddr: IpAddr) -> bool {
    saddr.is_loopback() || daddr.is_loopback()
}

/// Bytes per PID since the last `take`, plus which PIDs were already seen.
#[derive(Debug, Default)]
pub struct Tally {
    counts: HashMap<u32, Counts>,
    seen: HashSet<u32>,
}

impl Tally {
    /// Adds bytes; returns true on the first sight of `pid` since it was
    /// last forgotten.
    pub fn add(&mut self, pid: u32, dir: Direction, bytes: u64) -> bool {
        let c = self.counts.entry(pid).or_default();
        match dir {
            Direction::In => c.bytes_in = c.bytes_in.saturating_add(bytes),
            Direction::Out => c.bytes_out = c.bytes_out.saturating_add(bytes),
        }
        self.seen.insert(pid)
    }

    /// Takes the counts; first-sight memory is kept.
    pub fn take(&mut self) -> HashMap<u32, Counts> {
        std::mem::take(&mut self.counts)
    }

    /// Forgets a PID whose process is gone, so a reused PID is new again.
    pub fn forget(&mut self, pid: u32) {
        self.seen.remove(&pid);
    }
}

/// Names each PID's counts and sums them per app key.
pub fn attribute(
    counts: HashMap<u32, Counts>,
    mut resolve: impl FnMut(u32) -> AppIdentity,
) -> Vec<(AppIdentity, Counts)> {
    let mut by_key: HashMap<String, (AppIdentity, Counts)> = HashMap::new();
    for (pid, c) in counts {
        let id = resolve(pid);
        by_key
            .entry(id.key.clone())
            .or_insert_with(|| (id, Counts::default()))
            .1
            .add(c);
    }
    by_key.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::IpAddr;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn classify_ids() {
        for id in [10, 26, 42, 58] {
            assert_eq!(classify(id), Some(Direction::Out), "{id}");
        }
        for id in [11, 27, 43, 59] {
            assert_eq!(classify(id), Some(Direction::In), "{id}");
        }
        assert_eq!(classify(12), None);
        assert_eq!(classify(0), None);
    }

    #[test]
    fn loopback_dropped() {
        assert!(is_loopback(ip("127.0.0.1"), ip("10.0.0.2")));
        assert!(is_loopback(ip("10.0.0.2"), ip("127.5.0.1")));
        assert!(is_loopback(ip("::1"), ip("::1")));
        assert!(!is_loopback(ip("10.0.0.2"), ip("1.1.1.1")));
    }

    #[test]
    fn tally_first_sight_and_take() {
        let mut t = Tally::default();
        assert!(t.add(7, Direction::Out, 100));
        assert!(!t.add(7, Direction::In, 50));
        let taken = t.take();
        assert_eq!(taken.len(), 1);
        assert_eq!(
            taken[&7],
            Counts {
                bytes_in: 50,
                bytes_out: 100
            }
        );
        assert!(t.take().is_empty());
        assert!(!t.add(7, Direction::In, 1));
    }

    #[test]
    fn drain_sums_by_key() {
        let counts = HashMap::from([
            (
                1,
                Counts {
                    bytes_in: 1,
                    bytes_out: 2,
                },
            ),
            (
                2,
                Counts {
                    bytes_in: 10,
                    bytes_out: 20,
                },
            ),
            (
                3,
                Counts {
                    bytes_in: 5,
                    bytes_out: 0,
                },
            ),
        ]);
        let mut out = attribute(counts, |pid| {
            let name = if pid == 3 { "b" } else { "a" };
            crate::AppIdentity {
                key: name.into(),
                name: name.into(),
                path: None,
            }
        });
        out.sort_by(|x, y| x.0.key.cmp(&y.0.key));
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0].1,
            Counts {
                bytes_in: 11,
                bytes_out: 22
            }
        );
        assert_eq!(out[1].1.bytes_in, 5);
    }

    #[test]
    fn tally_take_then_forget() {
        let mut t = Tally::default();
        t.add(7, Direction::Out, 1);
        t.take();
        t.forget(7);
        assert!(t.add(7, Direction::Out, 1));
    }
}
