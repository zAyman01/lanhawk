//! Parsers for the script's output. Router and LAN input: no panics, bounded
//! counts.

use lanhawk_core::{
    Mac, PORT_FORWARD_TEXT_MAX, PORT_FORWARDS_MAX, PortForward, PortProtocol, RouterClient,
    TrafficCounter,
};
use lanhawk_scan::identity::clean_name;
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr};

const MAX_CLIENTS: usize = 4096;

/// Splits `@@name` marker lines into named sections.
pub fn sections(text: &str) -> HashMap<&str, &str> {
    let mut out = HashMap::new();
    let mut open: Option<(&str, usize)> = None;
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let start = pos;
        pos += line.len();
        if let Some(name) = line.trim_end().strip_prefix("@@") {
            if let Some((n, from)) = open.take() {
                out.entry(n).or_insert(&text[from..start]);
            }
            open = Some((name, pos));
        }
    }
    if let Some((n, from)) = open {
        out.entry(n).or_insert(&text[from..]);
    }
    out
}

/// Clients from the DHCP leases and the neighbor table, one per MAC. A lease
/// alone outlives its device by hours. Entries on the WAN device are the ISP's
/// side, not clients.
pub fn clients(leases: &str, neigh: &str, wan_dev: Option<&str>) -> Vec<RouterClient> {
    let mut by_mac: BTreeMap<Mac, RouterClient> = BTreeMap::new();
    let mut add = |mac: Mac, ip: Option<Ipv4Addr>, name: Option<String>, online: bool| {
        if !mac.is_unicast() || (by_mac.len() >= MAX_CLIENTS && !by_mac.contains_key(&mac)) {
            return;
        }
        let c = by_mac.entry(mac).or_insert(RouterClient {
            mac,
            ip: None,
            name: None,
            online: false,
        });
        c.online |= online;
        c.ip = c.ip.or(ip);
        if c.name.is_none() {
            c.name = name;
        }
    };
    // `<expiry> <mac> <ip> <name|*> <client id>`
    for line in leases.lines() {
        let mut f = line.split_ascii_whitespace().skip(1);
        if let (Some(mac), Some(ip), Some(name)) = (f.next(), f.next(), f.next())
            && let Ok(mac) = mac.parse()
        {
            let name = clean_name(name).filter(|n| n != "*");
            add(mac, ip.parse().ok(), name, false);
        }
    }
    // `<ip> dev <if> lladdr <mac> <STATE>`; failed entries have no lladdr.
    for line in neigh.lines() {
        let f: Vec<&str> = line.split_ascii_whitespace().collect();
        let after = |key: &str| f.iter().position(|w| *w == key).and_then(|i| f.get(i + 1));
        if wan_dev.is_some() && after("dev").copied() == wan_dev {
            continue;
        }
        if let (Some(ip), Some(mac)) = (f.first(), after("lladdr"))
            && let (Ok(ip), Ok(mac)) = (ip.parse::<IpAddr>(), mac.parse())
        {
            let v4 = match ip {
                IpAddr::V4(v4) => Some(v4),
                IpAddr::V6(_) => None,
            };
            add(mac, v4, None, true);
        }
    }
    by_mac.into_values().collect()
}

/// Device and uptime of OpenWrt's WAN interface, from `ubus` JSON.
pub fn wan_interface(json: &str) -> Option<(String, Option<u64>)> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let device = v.get("l3_device").or_else(|| v.get("device"))?.as_str()?;
    Some((
        device.to_owned(),
        v.get("uptime").and_then(serde_json::Value::as_u64),
    ))
}

/// The device of the default route, from `/proc/net/route`.
pub fn default_route(text: &str) -> Option<&str> {
    text.lines().find_map(|line| {
        let f: Vec<&str> = line.split_ascii_whitespace().collect();
        // `Iface Destination Gateway Flags RefCnt Use Metric Mask ...`
        let zero = |i: usize| f.get(i).copied() == Some("00000000");
        (zero(1) && zero(7)).then(|| f[0])
    })
}

/// Devices and their IPv4 addresses, from `ip -4 -o addr`.
pub fn addresses(text: &str) -> Vec<(&str, Ipv4Addr)> {
    // `2: eth0    inet 192.0.2.9/24 brd ...`
    let parse = |line| {
        let f: Vec<&str> = str::split_ascii_whitespace(line).take(4).collect();
        let ip = f.get(3)?.split('/').next()?.parse().ok()?;
        (f[2] == "inet").then_some((f[1], ip))
    };
    text.lines().filter_map(parse).collect()
}

/// Whole seconds from `/proc/uptime`.
pub fn uptime(text: &str) -> Option<u64> {
    text.split(['.', ' ']).next()?.trim().parse().ok()
}

/// `80`, `80-90` or `80:90`.
fn ports(text: &str) -> Option<(u16, u16)> {
    let (first, last) = text.split_once(['-', ':']).unwrap_or((text, text));
    Some((first.trim().parse().ok()?, last.trim().parse().ok()?))
}

/// Port forwards in OpenWrt's `uci show firewall`; `None` without a firewall
/// configuration.
pub fn port_forwards(text: &str) -> Option<Vec<PortForward>> {
    let mut sections: BTreeMap<&str, HashMap<&str, String>> = BTreeMap::new();
    let mut seen = false;
    for line in text.lines() {
        // `firewall.<section>=<type>`, then `firewall.<section>.<option>='<value>'`
        let Some((key, value)) = line
            .strip_prefix("firewall.")
            .and_then(|l| l.split_once('='))
        else {
            continue;
        };
        seen = true;
        match key.split_once('.') {
            None if value == "redirect" && sections.len() < PORT_FORWARDS_MAX => {
                sections.insert(key, HashMap::new());
            }
            None => {}
            Some((section, option)) => {
                if let Some(s) = sections.get_mut(section) {
                    s.insert(option, value.replace('\'', ""));
                }
            }
        }
    }
    let forward = |s: HashMap<&str, String>| {
        let get = |name: &str| s.get(name).map(String::as_str);
        // The defaults of the firewall's own documentation.
        if get("src") != Some("wan")
            || !get("target").unwrap_or("DNAT").eq_ignore_ascii_case("dnat")
        {
            return None;
        }
        let (tcp, udp) = match get("proto").unwrap_or("tcp udp").to_ascii_lowercase() {
            p if p == "all" || p == "any" => (true, true),
            p => (p.contains("tcp"), p.contains("udp")),
        };
        let external = match get("src_dport") {
            Some(p) => ports(p)?,
            None => (0, u16::MAX),
        };
        Some(PortForward {
            protocol: match (tcp, udp) {
                (true, true) => PortProtocol::Both,
                (true, false) => PortProtocol::Tcp,
                (false, true) => PortProtocol::Udp,
                (false, false) => return None,
            },
            external,
            internal_port: get("dest_port").and_then(ports).map_or(external.0, |p| p.0),
            internal_ip: get("dest_ip").and_then(|ip| ip.parse().ok()),
            description: get("name")
                .and_then(clean_name)
                .map(|n| n.chars().take(PORT_FORWARD_TEXT_MAX).collect())
                .unwrap_or_default(),
            enabled: get("enabled") != Some("0"),
        })
    };
    seen.then(|| sections.into_values().filter_map(forward).collect())
}

/// One device's cumulative bytes, received and sent, from `/proc/net/dev`.
pub fn net_dev(text: &str, dev: &str) -> Option<(u64, u64)> {
    text.lines().find_map(|line| {
        let (name, rest) = line.split_once(':')?;
        if name.trim() != dev {
            return None;
        }
        let mut f = rest.split_ascii_whitespace();
        let rx = f.next()?.parse().ok()?;
        // Eight receive columns, then transmit bytes.
        let tx = f.nth(7)?.parse().ok()?;
        Some((rx, tx))
    })
}

/// `nlbw -c json -g mac`: columns are found by name. `None` when `nlbwmon` is
/// missing, stopped or printed something else.
pub fn nlbw(json: &str) -> Option<Vec<TrafficCounter>> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let columns = v.get("columns")?.as_array()?;
    let col = |name: &str| columns.iter().position(|c| c.as_str() == Some(name));
    let (mac, rx, tx) = (col("mac")?, col("rx_bytes")?, col("tx_bytes")?);
    let mut sums: BTreeMap<Mac, TrafficCounter> = BTreeMap::new();
    for row in v.get("data")?.as_array()?.iter().take(MAX_CLIENTS) {
        let Some(m) = row
            .get(mac)
            .and_then(|m| m.as_str())
            .and_then(|m| m.parse::<Mac>().ok())
            .filter(Mac::is_unicast)
        else {
            continue;
        };
        let n = |i: usize| row.get(i).and_then(serde_json::Value::as_u64).unwrap_or(0);
        let c = sums.entry(m).or_insert(TrafficCounter {
            mac: m,
            rx: 0,
            tx: 0,
        });
        c.rx = c.rx.saturating_add(n(rx));
        c.tx = c.tx.saturating_add(n(tx));
    }
    let mut out: Vec<_> = sums.into_values().collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.rx.saturating_add(c.tx)));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn sections_split_on_marker_lines_only() {
        let s = sections("noise\n@@a\n1\n2\n@@b\n@@c\nx @@d\n");
        assert_eq!(s["a"], "1\n2\n");
        assert_eq!(s["b"], "");
        assert_eq!(s["c"], "x @@d\n");
        assert_eq!(s.len(), 3);
    }

    #[test]
    fn leases_and_neighbors_merge_by_mac() {
        let c = clients(
            "1 da:00:00:00:00:01 192.168.1.5 tv 01:x\nbroken\n2 zz 1.1.1.1 a b\n",
            "192.168.1.5 dev br-lan lladdr da:00:00:00:00:01 REACHABLE\nfe80::1 dev br-lan lladdr da:00:00:00:00:02 STALE\n",
            None,
        );
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].name.as_deref(), Some("tv"));
        assert_eq!(c[0].ip, Some(Ipv4Addr::new(192, 168, 1, 5)));
        assert_eq!((c[1].ip, c[1].name.as_deref()), (None, None));
    }

    #[test]
    fn a_lease_alone_is_not_a_connected_device() {
        let c = clients("1 da:00:00:00:00:01 192.168.1.5 tv 01:x\n", "", None);
        assert!(!c[0].online);
        let neigh = "192.168.1.5 dev br0 lladdr da:00:00:00:00:01 STALE\n";
        assert!(clients("", neigh, None)[0].online);
    }

    #[test]
    fn a_device_without_a_name_has_none() {
        let c = clients("1 da:00:00:00:00:01 192.168.1.5 * *\n", "", None);
        assert_eq!(c[0].name, None);
    }

    #[test]
    fn a_group_address_is_no_client() {
        let neigh = "192.168.1.255 dev br0 lladdr ff:ff:ff:ff:ff:ff PERMANENT\n";
        assert_eq!(clients("", neigh, None), []);
    }

    #[test]
    fn a_full_client_list_still_completes_the_known_ones() {
        let mac = |n: usize| format!("02:00:00:00:{:02x}:{:02x}", n >> 8, n & 0xff);
        let leases: String = (0..=MAX_CLIENTS)
            .map(|n| format!("1 {} 192.168.1.5 x *\n", mac(n)))
            .collect();
        let neigh = format!("192.168.1.5 dev br0 lladdr {} REACHABLE\n", mac(0));
        let all = clients(&leases, &neigh, None);
        assert_eq!(all.len(), MAX_CLIENTS);
        assert!(all[0].online);
    }

    /// A VPN often takes the internet over with two routes of half its size.
    #[test]
    fn default_route_is_the_one_without_a_network() {
        let t = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\n\
                 br0\t0001A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\n\
                 tun0\t00000000\t0100080A\t0003\t0\t0\t0\t00000080\t0\n\
                 ppp0\t00000000\t010000C0\t0003\t0\t0\t0\t00000000\t0\n";
        assert_eq!(default_route(t), Some("ppp0"));
        assert_eq!(default_route("Iface Destination\n"), None);
    }

    #[test]
    fn addresses_by_device() {
        let t = "1: lo    inet 127.0.0.1/8 scope host lo\n\
                 9: ppp0    inet 203.0.113.9 peer 192.0.2.1/32 scope global ppp0\nbroken\n";
        assert_eq!(
            addresses(t),
            [
                ("lo", Ipv4Addr::LOCALHOST),
                ("ppp0", Ipv4Addr::new(203, 0, 113, 9))
            ]
        );
    }

    #[test]
    fn uptime_in_whole_seconds() {
        assert_eq!(uptime("351735.47 1385000.11\n"), Some(351_735));
        assert_eq!(uptime(""), None);
    }

    #[test]
    fn redirects_from_the_internet_are_port_forwards() {
        let text = "firewall.@defaults[0]=defaults\n\
            firewall.@redirect[0]=redirect\n\
            firewall.@redirect[0].name='Web server'\n\
            firewall.@redirect[0].src='wan'\n\
            firewall.@redirect[0].proto='tcp'\n\
            firewall.@redirect[0].src_dport='8080'\n\
            firewall.@redirect[0].dest_ip='192.168.1.20'\n\
            firewall.@redirect[0].dest_port='80'\n\
            firewall.game=redirect\n\
            firewall.game.src='wan'\n\
            firewall.game.target='DNAT'\n\
            firewall.game.proto='tcp' 'udp'\n\
            firewall.game.src_dport='27000-27100'\n\
            firewall.game.enabled='0'\n\
            firewall.dns=redirect\n\
            firewall.dns.src='lan'\n\
            firewall.dns.src_dport='53'\n\
            firewall.out=redirect\n\
            firewall.out.src='wan'\n\
            firewall.out.target='SNAT'\n\
            firewall.dmz=redirect\n\
            firewall.dmz.src='wan'\n\
            firewall.dmz.dest_ip='192.168.1.30'\n";
        let all = port_forwards(text).unwrap();
        let find = |port: u16| all.iter().find(|f| f.external.0 == port).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(
            *find(8080),
            PortForward {
                protocol: PortProtocol::Tcp,
                external: (8080, 8080),
                internal_port: 80,
                internal_ip: Some([192, 168, 1, 20].into()),
                description: "Web server".into(),
                enabled: true,
            }
        );
        let game = find(27000);
        assert_eq!(
            (game.external, game.protocol),
            ((27000, 27100), PortProtocol::Both)
        );
        assert!(!game.enabled);
        assert_eq!(find(0).external, (0, u16::MAX));
    }

    #[test]
    fn protocols_of_a_redirect() {
        for (proto, want) in [
            ("tcp", Some(PortProtocol::Tcp)),
            ("udp", Some(PortProtocol::Udp)),
            ("tcp udp", Some(PortProtocol::Both)),
            ("all", Some(PortProtocol::Both)),
            ("any", Some(PortProtocol::Both)),
            ("icmp", None),
        ] {
            let text =
                format!("firewall.a=redirect\nfirewall.a.src='wan'\nfirewall.a.proto='{proto}'\n");
            let got = port_forwards(&text).unwrap().first().map(|f| f.protocol);
            assert_eq!(got, want, "{proto}");
        }
    }

    #[test]
    fn no_firewall_configuration_is_unknown() {
        assert_eq!(port_forwards(""), None);
        assert_eq!(
            port_forwards("firewall.@defaults[0]=defaults\n"),
            Some(vec![])
        );
    }

    #[test]
    fn nlbw_columns_by_name_and_family_rows_summed() {
        let j = r#"{"columns":["family","mac","tx_bytes","rx_bytes"],"data":[["4","DA:00:00:00:00:01",1,10],["6","da:00:00:00:00:01",2,20],["4",null,5,5]]}"#;
        let t = nlbw(j).unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!((t[0].rx, t[0].tx), (30, 3));
    }

    #[test]
    fn nlbw_missing_or_wrong_shape() {
        assert_eq!(nlbw(""), None);
        assert_eq!(nlbw("{}"), None);
        assert_eq!(nlbw(r#"{"columns":["ip"],"data":[]}"#), None);
        assert_eq!(
            nlbw(r#"{"columns":["mac","rx_bytes","tx_bytes"],"data":[]}"#),
            Some(vec![])
        );
    }

    #[test]
    fn net_dev_handles_glued_colon() {
        let t = "wan:5 0 0 0 0 0 0 0 9 0\n  wan2: 1 0 0 0 0 0 0 0 2 0\n";
        assert_eq!(net_dev(t, "wan"), Some((5, 9)));
        assert_eq!(net_dev(t, "wan2"), Some((1, 2)));
        assert_eq!(net_dev(t, "eth9"), None);
        assert_eq!(net_dev("wan: 5 0", "wan"), None);
    }

    proptest! {
        #[test]
        fn text_parsers_never_panic(a in ".{0,400}", b in "[0-9a-f:. @\\nA-Zdevl]{0,400}") {
            let _ = sections(&a);
            let _ = sections(&b);
            let _ = clients(&a, &b, Some("wan"));
            let _ = clients(&b, &a, None);
            let _ = net_dev(&b, "a");
            let _ = (default_route(&b), addresses(&b), uptime(&a));
        }

        #[test]
        fn firewall_text_never_panics(s in "(firewall\\.[a-c]?(=redirect|\\.(src|proto|src_dport)='?[0-9a-z:-]{0,6}'?)?\n){0,20}") {
            let _ = port_forwards(&s);
        }

        #[test]
        fn json_parsers_never_panic(s in "[\\[\\]{}\",:0-9a-z_ ]{0,300}") {
            let _ = nlbw(&s);
            let _ = wan_interface(&s);
        }
    }
}
