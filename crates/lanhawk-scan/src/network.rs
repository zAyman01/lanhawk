//! Which network each adapter is on, and what the user said about it. Only
//! what `Networks::allowed` returns may be scanned.

use crate::subnet::IfInfo;
use lanhawk_core::{GatewayInfo, Mac, Network};
use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// After such a pause between two looks this PC may have slept, or moved.
const GAP: Duration = Duration::from_secs(30);

/// The user's answers: scan it (`true`), or leave it alone.
pub type Answers = HashMap<GatewayInfo, bool>;

/// A row of the OS neighbor (ARP) cache.
#[derive(Debug, Clone, Copy)]
pub struct Neighbor {
    pub if_index: u32,
    pub ip: IpAddr,
    pub mac: Mac,
    /// Confirmed reachable just now, as opposed to a stale cache entry.
    pub reachable: bool,
    /// How long ago it was last confirmed.
    pub confirmed: Duration,
    /// Set by hand, so the OS never checks it.
    pub fixed: bool,
}

/// An adapter and the gateway it leads to; `None` while that is not certain.
#[derive(Debug)]
struct Place {
    adapter: IfInfo,
    /// The last look before the adapter was like this; `None` if it was from
    /// the start.
    before: Option<Instant>,
    gateway: Option<GatewayInfo>,
}

#[derive(Debug, Default)]
pub struct Networks {
    answers: Answers,
    here: Vec<Place>,
    looked: Option<Instant>,
}

impl Networks {
    pub fn new(answers: Answers) -> Self {
        Networks {
            answers,
            here: Vec::new(),
            looked: None,
        }
    }

    /// Takes this PC's connected adapters and neighbor table as they are now.
    ///
    /// The table keeps rows of networks this PC has left. So on an adapter
    /// that has changed, and after a pause, only a row confirmed since then
    /// counts, and without one the adapter's network is not certain.
    pub fn look(&mut self, adapters: Vec<IfInfo>, neighbors: &[Neighbor], now: Instant) {
        let mut last = std::mem::take(&mut self.here);
        let mut looked = self.looked.replace(now);
        if looked.is_some_and(|t| now.duration_since(t) > GAP) {
            last.clear();
            looked = Some(now);
        }
        self.here = adapters
            .into_iter()
            .map(|adapter| {
                let same = last.iter().find(|p| p.adapter == adapter);
                let known = same.and_then(|p| p.gateway);
                let before = same.map_or(looked, |p| p.before);
                let gateway = adapter.gateway.and_then(|ip| {
                    let row = neighbors
                        .iter()
                        .find(|n| n.if_index == adapter.index && n.ip == IpAddr::V4(ip))?;
                    let seen = GatewayInfo { ip, mac: row.mac };
                    let fresh = row.reachable
                        && before.is_none_or(|t| row.confirmed < now.duration_since(t));
                    (fresh || row.fixed || known == Some(seen)).then_some(seen)
                });
                Place {
                    adapter,
                    before,
                    gateway,
                }
            })
            .collect();
    }

    /// The networks this PC is on, as far as they are certain.
    pub fn list(&self) -> Vec<Network> {
        let mut out: Vec<Network> = Vec::new();
        for p in &self.here {
            let Some(gateway) = p.gateway else { continue };
            let name = p.adapter.name.clone();
            match out.iter_mut().find(|n| n.gateway == gateway) {
                Some(n) => n.adapters.push(name),
                None => out.push(Network {
                    gateway,
                    adapters: vec![name],
                    scan: self.answer(gateway),
                }),
            }
        }
        out
    }

    /// Whether this PC is on the network of that gateway.
    pub fn is_here(&self, gateway: GatewayInfo) -> bool {
        self.here.iter().any(|p| p.gateway == Some(gateway))
    }

    /// What the user said about a network, on it or not.
    pub fn answer(&self, gateway: GatewayInfo) -> Option<bool> {
        self.answers.get(&gateway).copied()
    }

    pub fn set(&mut self, gateway: GatewayInfo, scan: bool) {
        self.answers.insert(gateway, scan);
    }

    fn places(&self) -> Option<Vec<(&IfInfo, GatewayInfo)>> {
        let yes: Vec<_> = self
            .here
            .iter()
            .filter_map(|p| Some((&p.adapter, p.gateway?)))
            .filter(|(_, g)| self.answer(*g) == Some(true))
            .collect();
        let uncertain = self.here.iter().any(|p| p.gateway.is_none());
        (!yes.is_empty() || !uncertain).then_some(yes)
    }

    /// The adapters that may be scanned through now. `None` while it is not
    /// certain which network this PC is on: nothing may be sent then, and
    /// nobody is gone.
    pub fn allowed(&self) -> Option<Vec<IfInfo>> {
        let places = self.places()?;
        Some(places.into_iter().map(|(a, _)| a.clone()).collect())
    }

    /// The router that may be asked now: `last` for as long as this PC is on
    /// its network. The outer `None` is that of [`Networks::allowed`].
    pub fn router(&self, last: Option<GatewayInfo>) -> Option<Option<GatewayInfo>> {
        let routers: Vec<_> = self.places()?.into_iter().map(|(_, g)| g).collect();
        let last = last.filter(|l| routers.contains(l));
        Some(last.or(routers.first().copied()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subnet::Ipv4Net;
    use std::net::Ipv4Addr;

    const IP: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);
    const HOME: Mac = Mac([0, 0, 0, 0, 0, 1]);
    const OTHER: Mac = Mac([0, 0, 0, 0, 0, 2]);

    fn at(mac: Mac) -> GatewayInfo {
        GatewayInfo { ip: IP, mac }
    }

    fn adapter(index: u32, own: u8) -> IfInfo {
        IfInfo {
            index,
            if_type: 6,
            up: true,
            mac: None,
            ipv4: vec![Ipv4Net {
                addr: Ipv4Addr::new(192, 168, 1, own),
                prefix: 24,
            }],
            gateway: Some(IP),
            dns: vec![],
            name: format!("adapter {index}"),
        }
    }

    fn row(if_index: u32, mac: Mac, reachable: bool) -> Neighbor {
        Neighbor {
            if_index,
            ip: IpAddr::V4(IP),
            mac,
            reachable,
            confirmed: Duration::ZERO,
            fixed: false,
        }
    }

    /// Networks looked at every 5 seconds.
    struct Rig(Networks, Instant);

    impl std::ops::Deref for Rig {
        type Target = Networks;
        fn deref(&self) -> &Networks {
            &self.0
        }
    }

    impl Rig {
        fn look(&mut self, adapters: Vec<IfInfo>, neighbors: &[Neighbor]) {
            self.1 += Duration::from_secs(5);
            self.0.look(adapters, neighbors, self.1);
        }

        fn set(&mut self, gateway: GatewayInfo, scan: bool) {
            self.0.set(gateway, scan);
        }
    }

    fn home() -> Rig {
        let answers = Answers::from([(at(HOME), true)]);
        Rig(Networks::new(answers), Instant::now())
    }

    #[test]
    fn a_confirmation_from_before_the_change_does_not_count() {
        let mut n = home();
        let confirmed = |secs| Neighbor {
            confirmed: Duration::from_secs(secs),
            ..row(1, HOME, true)
        };
        // At the first look there is no change to compare it with.
        n.look(vec![adapter(1, 5)], &[confirmed(20)]);
        assert!(n.is_here(at(HOME)));
        // Another network: the entry of the last one is still "reachable".
        n.look(vec![adapter(1, 9)], &[confirmed(25)]);
        assert_eq!(n.allowed(), None);
        n.look(vec![adapter(1, 9)], &[confirmed(30)]);
        assert_eq!(n.allowed(), None);
        n.look(vec![adapter(1, 9)], &[confirmed(1)]);
        assert!(n.is_here(at(HOME)));
    }

    #[test]
    fn an_old_entry_does_not_name_a_network_just_joined() {
        let mut n = home();
        n.look(vec![adapter(1, 5)], &[row(1, HOME, false)]);
        assert_eq!(n.allowed(), None);
        assert!(n.list().is_empty());
        n.look(vec![adapter(1, 5)], &[row(1, HOME, true)]);
        assert_eq!(n.allowed(), Some(vec![adapter(1, 5)]));
        // It ages while this PC stays.
        n.look(vec![adapter(1, 5)], &[row(1, HOME, false)]);
        assert_eq!(n.allowed(), Some(vec![adapter(1, 5)]));
        // Another own address: maybe another network.
        n.look(vec![adapter(1, 9)], &[row(1, HOME, false)]);
        assert_eq!(n.allowed(), None);
    }

    #[test]
    fn after_sleep_the_network_is_confirmed_again() {
        let mut n = home();
        n.look(vec![adapter(1, 5)], &[row(1, HOME, true)]);
        n.1 += Duration::from_secs(60);
        // The entry can be as old as the sleep.
        n.look(vec![adapter(1, 5)], &[row(1, HOME, true)]);
        assert_eq!(n.allowed(), None);
        n.look(vec![adapter(1, 5)], &[row(1, HOME, true)]);
        assert!(n.is_here(at(HOME)));
    }

    #[test]
    fn an_entry_set_by_hand_counts() {
        let mut n = home();
        let fixed = Neighbor {
            fixed: true,
            ..row(1, HOME, false)
        };
        n.look(vec![adapter(1, 5)], &[fixed]);
        assert!(n.is_here(at(HOME)));
    }

    #[test]
    fn same_addresses_elsewhere_are_another_network() {
        let mut n = home();
        n.look(vec![adapter(1, 5)], &[row(1, HOME, true)]);
        n.look(vec![adapter(1, 5)], &[row(1, OTHER, false)]);
        assert_eq!(n.allowed(), None);
        n.look(vec![adapter(1, 5)], &[row(1, OTHER, true)]);
        assert_eq!(n.allowed(), Some(vec![]));
        assert_eq!(n.list()[0].scan, None);
        assert!(!n.is_here(at(HOME)));
    }

    #[test]
    fn same_mac_with_another_address_is_another_network() {
        let mut n = home();
        let ip = Ipv4Addr::new(10, 0, 0, 1);
        let vlan = IfInfo {
            gateway: Some(ip),
            ..adapter(1, 5)
        };
        let row = Neighbor {
            ip: IpAddr::V4(ip),
            ..row(1, HOME, true)
        };
        n.look(vec![vlan], &[row]);
        assert_eq!(n.allowed(), Some(vec![]));
        assert_eq!(n.list()[0].scan, None);
    }

    #[test]
    fn a_silent_router_pauses_without_a_new_question() {
        let mut n = home();
        n.look(vec![adapter(1, 5)], &[row(1, HOME, true)]);
        n.look(vec![adapter(1, 5)], &[]);
        assert_eq!(n.allowed(), None);
        assert_eq!(n.router(Some(at(HOME))), None);
        assert!(n.list().is_empty());
        n.look(vec![adapter(1, 5)], &[row(1, HOME, true)]);
        assert_eq!(n.router(Some(at(HOME))), Some(Some(at(HOME))));
    }

    #[test]
    fn no_network_is_certain() {
        let mut n = home();
        n.look(vec![], &[row(1, HOME, true)]);
        assert_eq!(n.allowed(), Some(vec![]));
        assert_eq!(n.router(None), Some(None));
    }

    #[test]
    fn two_adapters_on_one_network() {
        let mut n = home();
        let rows = [row(1, HOME, true), row(2, HOME, true)];
        n.look(vec![adapter(1, 5), adapter(2, 6)], &rows);
        let list = n.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].adapters, ["adapter 1", "adapter 2"]);
        assert_eq!(n.allowed().unwrap().len(), 2);
    }

    #[test]
    fn each_of_two_networks_needs_its_own_yes() {
        let mut n = home();
        // The same address range on both.
        let rows = [row(1, OTHER, true), row(2, HOME, true)];
        n.look(vec![adapter(1, 5), adapter(2, 6)], &rows);
        assert_eq!(n.allowed(), Some(vec![adapter(2, 6)]));
        assert_eq!(n.router(Some(at(OTHER))), Some(Some(at(HOME))));
        n.set(at(OTHER), true);
        assert_eq!(n.allowed().unwrap().len(), 2);
        // The one in use stays, whatever the order of the adapters.
        assert_eq!(n.router(Some(at(HOME))), Some(Some(at(HOME))));
        n.set(at(HOME), false);
        n.set(at(OTHER), false);
        assert_eq!(n.allowed(), Some(vec![]));
        assert_eq!(n.router(Some(at(HOME))), Some(None));
    }
}
