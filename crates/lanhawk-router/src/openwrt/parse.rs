//! Parsers for the OpenWrt script's output. Router and LAN input: no panics,
//! bounded counts.

use lanhawk_core::{Mac, RouterClient, TrafficCounter, WanCounters};
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr};

const MAX_CLIENTS: usize = 4096;
const MAX_NAME: usize = 128;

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

/// Clients from the DHCP leases and the neighbor table, one per MAC. Entries
/// on the WAN device are the ISP's side, not clients.
pub fn clients(leases: &str, neigh: &str, wan_dev: Option<&str>) -> Vec<RouterClient> {
    let mut by_mac: BTreeMap<Mac, RouterClient> = BTreeMap::new();
    let mut add = |mac: Mac, ip: Option<Ipv4Addr>, name: Option<String>| {
        if !mac.is_unicast() || (by_mac.len() >= MAX_CLIENTS && !by_mac.contains_key(&mac)) {
            return;
        }
        let c = by_mac.entry(mac).or_insert(RouterClient {
            mac,
            ip: None,
            name: None,
        });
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
            add(mac, ip.parse().ok(), client_name(name));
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
            add(mac, v4, None);
        }
    }
    by_mac.into_values().collect()
}

fn client_name(raw: &str) -> Option<String> {
    let name: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    (!name.is_empty() && name != "*").then_some(name)
}

/// The kernel device of the WAN interface, from `ubus` JSON.
pub fn wan_device(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.get("l3_device")
        .or_else(|| v.get("device"))?
        .as_str()
        .map(str::to_owned)
}

/// One interface's cumulative bytes from `/proc/net/dev`.
pub fn net_dev(text: &str, dev: &str) -> Option<WanCounters> {
    text.lines().find_map(|line| {
        let (name, rest) = line.split_once(':')?;
        if name.trim() != dev {
            return None;
        }
        let mut f = rest.split_ascii_whitespace();
        let rx = f.next()?.parse().ok()?;
        // Eight receive columns, then transmit bytes.
        let tx = f.nth(7)?.parse().ok()?;
        Some(WanCounters { rx, tx })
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
        assert_eq!(net_dev(t, "wan"), Some(WanCounters { rx: 5, tx: 9 }));
        assert_eq!(net_dev(t, "wan2"), Some(WanCounters { rx: 1, tx: 2 }));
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
        }

        #[test]
        fn json_parsers_never_panic(s in "[\\[\\]{}\",:0-9a-z_ ]{0,300}") {
            let _ = nlbw(&s);
            let _ = wan_device(&s);
        }
    }
}
