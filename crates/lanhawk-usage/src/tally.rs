//! Kernel-Network event classification and the per-PID byte tally.

use crate::identity::AppIdentity;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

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

/// Whether a packet crossed the internet connection. One end is this PC, so a
/// public address on either side is enough.
///
/// `own` are this PC's addresses on its real networks. What goes through a VPN
/// has the tunnel's address instead; it is counted when the tunnel sends it
/// on. Empty means not known yet, and then nothing is held back.
pub fn is_internet(a: IpAddr, b: IpAddr, own: &[Ipv4Addr]) -> bool {
    match (a, b) {
        (IpAddr::V4(a), IpAddr::V4(b)) => {
            (public_v4(a) || public_v4(b))
                && (own.is_empty() || own.contains(&a) || own.contains(&b))
        }
        // Without NAT both ends are public; neighbours share the /64.
        (IpAddr::V6(a), IpAddr::V6(b)) => {
            public_v6(a) && public_v6(b) && a.segments()[..4] != b.segments()[..4]
        }
        _ => false,
    }
}

fn public_v4(a: Ipv4Addr) -> bool {
    let [first, second, ..] = a.octets();
    !(a.is_private()
        || a.is_loopback()
        || a.is_link_local()
        || a.is_multicast()
        || a.is_broadcast()
        || first == 0
        // Shared address space (RFC 6598), which overlay networks also use.
        || (first == 100 && (64..128).contains(&second)))
}

/// 2000::/3, the only range handed out for the internet.
fn public_v6(a: Ipv6Addr) -> bool {
    a.segments()[0] & 0xe000 == 0x2000
}

/// Bytes since the last `take`: per PID, and how many of all of them were
/// internet traffic. Remembers which PIDs were already seen.
#[derive(Debug, Default)]
pub struct Tally {
    counts: HashMap<u32, Counts>,
    internet: Counts,
    seen: HashSet<u32>,
}

fn count(c: &mut Counts, dir: Direction, bytes: u64) {
    match dir {
        Direction::In => c.bytes_in = c.bytes_in.saturating_add(bytes),
        Direction::Out => c.bytes_out = c.bytes_out.saturating_add(bytes),
    }
}

impl Tally {
    /// Adds bytes; returns true on the first sight of `pid` since it was
    /// last forgotten.
    pub fn add(&mut self, pid: u32, dir: Direction, bytes: u64, internet: bool) -> bool {
        count(self.counts.entry(pid).or_default(), dir, bytes);
        if internet {
            count(&mut self.internet, dir, bytes);
        }
        self.seen.insert(pid)
    }

    /// Takes the counts per PID and the internet total; first-sight memory is
    /// kept.
    pub fn take(&mut self) -> (HashMap<u32, Counts>, Counts) {
        (
            std::mem::take(&mut self.counts),
            std::mem::take(&mut self.internet),
        )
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
    fn only_traffic_with_a_public_address_is_internet() {
        let own: [Ipv4Addr; 1] = [[192, 168, 1, 5].into()];
        for (a, b, want) in [
            ("192.168.1.5", "1.1.1.1", true),
            ("1.1.1.1", "192.168.1.5", true),
            ("192.168.1.5", "192.168.1.20", false),
            ("192.168.1.5", "239.255.255.250", false),
            ("192.168.1.5", "255.255.255.255", false),
            ("192.168.1.5", "169.254.10.20", false),
            // Overlay networks, from the first address of their range to the
            // last; the ones beside it are ordinary.
            ("192.168.1.5", "100.63.255.255", true),
            ("192.168.1.5", "100.64.0.0", false),
            ("192.168.1.5", "100.127.255.255", false),
            ("192.168.1.5", "100.128.0.0", true),
            // Inside a VPN: the tunnel's address, not one of ours.
            ("10.8.0.2", "1.1.1.1", false),
            ("2a02:1:2:3::5", "2606:4700::1111", true),
            ("2a02:1:2:3::5", "2a02:1:2:3::9", false),
            ("fe80::1", "fe80::2", false),
            ("fd00::1", "2606:4700::1111", false),
            ("2606:4700::1111", "fd00::1", false),
        ] {
            assert_eq!(is_internet(ip(a), ip(b), &own), want, "{a} {b}");
        }
        // Before the first sweep no address is known: count it.
        assert!(is_internet(ip("10.8.0.2"), ip("1.1.1.1"), &[]));
        // Asking for an address (DHCP) stays on the local network.
        assert!(!is_internet(ip("0.0.0.0"), ip("255.255.255.255"), &[]));
    }

    #[test]
    fn tally_first_sight_and_take() {
        let mut t = Tally::default();
        assert!(t.add(7, Direction::Out, 100, false));
        assert!(!t.add(7, Direction::In, 50, true));
        let (taken, internet) = t.take();
        assert_eq!((internet.bytes_in, internet.bytes_out), (50, 0));
        assert_eq!(taken.len(), 1);
        assert_eq!(
            taken[&7],
            Counts {
                bytes_in: 50,
                bytes_out: 100
            }
        );
        assert!(t.take().0.is_empty());
        assert_eq!(t.take().1, Counts::default());
        assert!(!t.add(7, Direction::In, 1, false));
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
        t.add(7, Direction::Out, 1, false);
        t.take();
        t.forget(7);
        assert!(t.add(7, Direction::Out, 1, false));
    }
}
