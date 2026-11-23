//! Which interfaces to scan and which addresses to sweep.

use lanhawk_core::Mac;
use std::net::Ipv4Addr;

/// Largest subnet swept in full. Bigger subnets sweep only the /22 around us.
const MIN_SWEEP_PREFIX: u8 = 22;
const IF_TYPE_ETHERNET: u32 = 6;
const IF_TYPE_WIFI: u32 = 71;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ipv4Net {
    pub addr: Ipv4Addr,
    pub prefix: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfInfo {
    pub index: u32,
    pub if_type: u32,
    pub up: bool,
    pub mac: Option<Mac>,
    pub ipv4: Vec<Ipv4Net>,
    pub gateway: Option<Ipv4Addr>,
    /// IPv4 DNS servers, in adapter order.
    pub dns: Vec<Ipv4Addr>,
    pub name: String,
}

/// Physical LAN interfaces that are up, have IPv4 and a default gateway.
/// Drops virtual switches (no gateway), VPN tunnels and loopback.
pub fn select_interfaces(all: &[IfInfo]) -> Vec<&IfInfo> {
    all.iter()
        .filter(|i| {
            i.up && matches!(i.if_type, IF_TYPE_ETHERNET | IF_TYPE_WIFI)
                && i.gateway.is_some()
                && !i.ipv4.is_empty()
        })
        .collect()
}

/// Host addresses to sweep, excluding network and broadcast addresses.
pub fn sweep_targets(net: Ipv4Net) -> Vec<Ipv4Addr> {
    if net.prefix >= 31 {
        return Vec::new();
    }
    let prefix = net.prefix.max(MIN_SWEEP_PREFIX);
    let mask = u32::MAX << (32 - prefix);
    let base = u32::from(net.addr) & mask;
    let broadcast = base | !mask;
    ((base + 1)..broadcast).map(Ipv4Addr::from).collect()
}

/// DNS servers of the given interfaces, in order, without repeats.
pub fn dns_servers(selected: &[&IfInfo]) -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = Vec::new();
    for d in selected.iter().flat_map(|i| &i.dns) {
        if !out.contains(d) {
            out.push(*d);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(s: &str, prefix: u8) -> Ipv4Net {
        Ipv4Net {
            addr: s.parse().unwrap(),
            prefix,
        }
    }

    #[test]
    fn sweep_targets_slash24() {
        let t = sweep_targets(net("192.168.1.37", 24));
        assert_eq!(t.len(), 254);
        assert_eq!(t.first(), Some(&"192.168.1.1".parse().unwrap()));
        assert_eq!(t.last(), Some(&"192.168.1.254".parse().unwrap()));
        assert!(t.contains(&"192.168.1.37".parse().unwrap()));
    }

    #[test]
    fn sweep_targets_caps_large_subnet() {
        let t = sweep_targets(net("10.20.130.5", 16));
        assert_eq!(t.len(), 1022);
        let lo: Ipv4Addr = "10.20.128.0".parse().unwrap();
        let hi: Ipv4Addr = "10.20.131.255".parse().unwrap();
        assert!(t.iter().all(|a| *a > lo && *a < hi));
        assert!(t.contains(&"10.20.130.5".parse().unwrap()));
    }

    #[test]
    fn sweep_targets_point_to_point_is_empty() {
        assert!(sweep_targets(net("10.0.0.1", 31)).is_empty());
        assert!(sweep_targets(net("10.0.0.1", 32)).is_empty());
    }

    fn iface(name: &str, if_type: u32, up: bool, gw: bool) -> IfInfo {
        IfInfo {
            index: 1,
            if_type,
            up,
            mac: None,
            ipv4: vec![net("192.168.1.5", 24)],
            gateway: gw.then(|| "192.168.1.1".parse().unwrap()),
            dns: vec![],
            name: name.into(),
        }
    }

    #[test]
    fn dns_servers_in_order_deduplicated() {
        let mut a = iface("eth", 6, true, true);
        a.dns = vec!["192.168.1.1".parse().unwrap(), "1.1.1.1".parse().unwrap()];
        let mut b = iface("wifi", 71, true, true);
        b.dns = vec!["1.1.1.1".parse().unwrap(), "9.9.9.9".parse().unwrap()];
        let got = dns_servers(&[&a, &b]);
        let want: Vec<Ipv4Addr> = ["192.168.1.1", "1.1.1.1", "9.9.9.9"]
            .iter()
            .map(|s| s.parse().unwrap())
            .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn select_interfaces_filters() {
        let all = [
            iface("eth", 6, true, true),
            iface("wifi", 71, true, true),
            iface("vEthernet (Default Switch)", 6, true, false),
            iface("vpn", 53, true, true),
            iface("loopback", 24, true, false),
            iface("eth-down", 6, false, true),
        ];
        let names: Vec<_> = select_interfaces(&all)
            .iter()
            .map(|i| i.name.as_str())
            .collect();
        assert_eq!(names, ["eth", "wifi"]);
    }

    #[test]
    fn select_interfaces_needs_ipv4() {
        let mut i = iface("eth", 6, true, true);
        i.ipv4.clear();
        assert!(select_interfaces(&[i]).is_empty());
    }
}
