//! MikroTik RouterOS over its API: devices, internet totals, bytes per device
//! (Kid Control's counters) and port forwards. Read-only commands.
//!
//! The API sends words with a length in front; an empty word ends a sentence.

use crate::net::{Endpoint, Stream, down};
use crate::{Login, RouterAdapter, RouterError, RouterReading};
use async_trait::async_trait;
use lanhawk_core::{
    AdapterKind, Mac, PORT_FORWARD_TEXT_MAX, PORT_FORWARDS_MAX, PortForward, PortProtocol,
    RouterClient, RouterCredentials, Secret, TrafficCounter, WanCounters,
};
use lanhawk_scan::identity::clean_name;
use std::collections::{BTreeMap, HashMap};
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::time::timeout;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const RUN_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_WORD: usize = 64 * 1024;
const MAX_REPLY: usize = 4 * 1024 * 1024;
const MAX_CLIENTS: usize = 4096;

/// One `!re` sentence: values by property name.
type Row = HashMap<String, String>;

fn encode(words: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for word in words {
        let n = word.len() as u32;
        let len = n.to_be_bytes();
        match n {
            0..=0x7f => out.push(len[3]),
            0x80..=0x3fff => out.extend([len[2] | 0x80, len[3]]),
            0x4000..=0x1f_ffff => out.extend([len[1] | 0xc0, len[2], len[3]]),
            0x20_0000..=0xfff_ffff => out.extend([len[0] | 0xe0, len[1], len[2], len[3]]),
            _ => out.extend([0xf0, len[0], len[1], len[2], len[3]]),
        }
        out.extend_from_slice(word.as_bytes());
    }
    out.push(0);
    out
}

async fn read_word(r: &mut (impl AsyncRead + Unpin)) -> Result<String, RouterError> {
    let first = r.read_u8().await.map_err(down)?;
    let (more, high) = match first {
        0..=0x7f => (0, first),
        0x80..=0xbf => (1, first & 0x3f),
        0xc0..=0xdf => (2, first & 0x1f),
        0xe0..=0xef => (3, first & 0x0f),
        0xf0..=0xf7 => (4, 0),
        _ => return Err(RouterError::Protocol("unknown control byte".into())),
    };
    let mut len = usize::from(high);
    for _ in 0..more {
        len = len << 8 | usize::from(r.read_u8().await.map_err(down)?);
    }
    if len > MAX_WORD {
        return Err(RouterError::Protocol("reply too large".into()));
    }
    let mut word = vec![0; len];
    r.read_exact(&mut word).await.map_err(down)?;
    Ok(String::from_utf8_lossy(&word).into_owned())
}

/// Reads sentences up to `!done`, whose own values come as the last row. The
/// inner error is the reason why the router refused the command; the
/// connection stays usable.
async fn read_reply(
    r: &mut (impl AsyncRead + Unpin),
) -> Result<Result<Vec<Row>, String>, RouterError> {
    let mut rows = Vec::new();
    let mut trap = None;
    let mut size = 0;
    loop {
        let kind = read_word(r).await?;
        let mut row = Row::new();
        let mut word = kind.clone();
        loop {
            // The end of a sentence counts too: each one takes memory.
            size += word.len() + 64;
            if size > MAX_REPLY {
                return Err(RouterError::Protocol("reply too large".into()));
            }
            word = read_word(r).await?;
            if word.is_empty() {
                break;
            }
            // `=name=value`; the name never contains `=`.
            if let Some((name, value)) = word.strip_prefix('=').and_then(|w| w.split_once('=')) {
                row.insert(name.to_owned(), value.to_owned());
            }
        }
        let mut message = || {
            let text = row.remove("message").and_then(|m| clean_name(&m));
            text.unwrap_or_else(|| "no reason given".into())
        };
        match kind.as_str() {
            "!re" => rows.push(row),
            "!trap" => trap = Some(message()),
            "!done" => {
                if !row.is_empty() {
                    rows.push(row);
                }
                return Ok(trap.map_or(Ok(rows), Err));
            }
            "!fatal" => return Err(RouterError::Unreachable("the router hung up".into())),
            _ => {}
        }
    }
}

struct Session(BufReader<Box<dyn Stream>>);

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Session")
    }
}

impl Session {
    async fn talk(&mut self, words: &[&str]) -> Result<Result<Vec<Row>, String>, RouterError> {
        self.0.write_all(&encode(words)).await.map_err(down)?;
        self.0.flush().await.map_err(down)?;
        read_reply(&mut self.0).await
    }

    /// Lists a menu; an empty list for one this router does not have.
    async fn print(
        &mut self,
        menu: &str,
        options: &[&str],
        properties: &str,
    ) -> Result<Vec<Row>, RouterError> {
        let command = format!("{menu}/print");
        let wanted = format!("=.proplist={properties}");
        let words = [&[command.as_str(), wanted.as_str()], options].concat();
        Ok(self.talk(&words).await?.unwrap_or_default())
    }
}

fn yes(row: &Row, name: &str) -> bool {
    row.get(name).is_some_and(|v| v == "true" || v == "yes")
}

/// `1w2d3h4m5s` in seconds.
fn seconds(text: &str) -> Option<u64> {
    let mut total = 0u64;
    let mut n: Option<u64> = None;
    for c in text.chars() {
        if let Some(d) = c.to_digit(10) {
            n = Some(n.unwrap_or(0).checked_mul(10)?.checked_add(d.into())?);
            continue;
        }
        let unit = match c {
            'w' => 604_800,
            'd' => 86_400,
            'h' => 3_600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        total = total.checked_add(n.take()?.checked_mul(unit)?)?;
    }
    (n.is_none() && !text.is_empty()).then_some(total)
}

/// The interface of the default route. RouterOS 7 names it in `immediate-gw`
/// (`192.0.2.1%ether1`), version 6 in `gateway-status` (`192.0.2.1 reachable
/// via ether1`), and dial-up connections in `gateway` itself.
fn wan_interface(routes: &[Row], interfaces: &[Row]) -> Option<String> {
    let default = routes
        .iter()
        .filter(|r| r.get("dst-address").is_some_and(|d| d == "0.0.0.0/0"));
    let best = default
        .clone()
        .find(|r| yes(r, "active"))
        .or_else(|| default.clone().next())?;
    let known = |name: &str| {
        interfaces
            .iter()
            .any(|i| i.get("name").is_some_and(|n| n == name))
    };
    ["immediate-gw", "gateway-status", "gateway"]
        .iter()
        .filter_map(|p| best.get(*p))
        .find_map(|v| {
            let v = v.split(',').next()?;
            let name = v
                .rsplit_once(" via ")
                .or_else(|| v.split_once('%'))
                .map_or_else(|| v.split(" reachable").next().unwrap_or(v), |(_, i)| i)
                .trim();
            known(name).then(|| name.to_owned())
        })
}

fn clients(leases: &[Row], arp: &[Row], wan: Option<&str>) -> Vec<RouterClient> {
    let mut all: BTreeMap<Mac, RouterClient> = BTreeMap::new();
    let mut add = |row: &Row, mac: &str, ip: &str, name: Option<String>, online: bool| {
        let Some(mac) = row
            .get(mac)
            .and_then(|m| m.parse::<Mac>().ok())
            .filter(Mac::is_unicast)
        else {
            return;
        };
        if all.len() >= MAX_CLIENTS && !all.contains_key(&mac) {
            return;
        }
        let c = all.entry(mac).or_insert(RouterClient {
            mac,
            ip: None,
            name: None,
            online: false,
        });
        c.online |= online;
        c.ip = c.ip.or_else(|| row.get(ip)?.parse().ok());
        c.name = c.name.take().or(name);
    };
    for l in leases {
        // The owner's comment says more than the name the device sent.
        let name = ["comment", "host-name"]
            .iter()
            .find_map(|p| clean_name(l.get(*p)?));
        let active = l.contains_key("active-mac-address");
        let (mac, ip) = if active {
            ("active-mac-address", "active-address")
        } else {
            ("mac-address", "address")
        };
        add(l, mac, ip, name, false);
    }
    for a in arp {
        let elsewhere = wan.is_some() && a.get("interface").map(String::as_str) == wan;
        // Entries that were never answered have no address yet.
        if !elsewhere {
            add(a, "mac-address", "address", None, !yes(a, "disabled"));
        }
    }
    all.into_values().collect()
}

/// `80`, `1000-2000` or `80,443,1000-2000`.
fn port_ranges(text: &str) -> Option<Vec<(u16, u16)>> {
    text.split(',')
        .map(|p| {
            let (a, b) = p.split_once('-').unwrap_or((p, p));
            Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
        })
        .collect()
}

/// Destination NAT rules for traffic from the internet.
fn port_forwards(rules: &[Row], wan: Option<&str>) -> Vec<PortForward> {
    let mut out = Vec::new();
    for r in rules {
        let get = |name: &str| r.get(name).map(String::as_str);
        let from_inside =
            get("in-interface").is_some_and(|i| Some(i) != wan && !i.starts_with('!'));
        if get("chain") != Some("dstnat") || get("action") != Some("dst-nat") || from_inside {
            continue;
        }
        let protocol = match get("protocol") {
            None => PortProtocol::Both,
            Some("tcp") => PortProtocol::Tcp,
            Some("udp") => PortProtocol::Udp,
            Some(_) => continue,
        };
        // Anything unusual, such as `!80`, counts as every port.
        let ranges = get("dst-port")
            .and_then(port_ranges)
            .unwrap_or_else(|| vec![(0, u16::MAX)]);
        let to = get("to-ports").and_then(port_ranges).map(|p| p[0].0);
        for external in ranges {
            out.push(PortForward {
                protocol,
                external,
                internal_port: to.unwrap_or(external.0),
                internal_ip: get("to-addresses")
                    .and_then(|a| a.split('-').next())
                    .and_then(|a| a.parse().ok()),
                description: get("comment")
                    .and_then(clean_name)
                    .map(|c| c.chars().take(PORT_FORWARD_TEXT_MAX).collect())
                    .unwrap_or_default(),
                enabled: !yes(r, "disabled"),
            });
        }
    }
    out.truncate(PORT_FORWARDS_MAX);
    out
}

/// Bytes per device, seen from the device; `None` when nothing is counted.
fn traffic(devices: &[Row]) -> Option<Vec<TrafficCounter>> {
    let read = |d: &Row| {
        let n = |name: &str| d.get(name).and_then(|v| v.parse::<u64>().ok());
        Some(TrafficCounter {
            mac: d.get("mac-address")?.parse().ok()?,
            rx: n("bytes-down")?,
            tx: n("bytes-up")?,
        })
    };
    let all: Vec<_> = devices
        .iter()
        .take(MAX_CLIENTS)
        .filter_map(read)
        .filter(|c| c.mac.is_unicast())
        .collect();
    (!all.is_empty()).then_some(all)
}

#[derive(Debug)]
pub struct MikroTik {
    endpoint: Endpoint,
    username: String,
    password: Secret,
    session: Option<Session>,
}

impl MikroTik {
    pub fn new(gateway: Ipv4Addr, login: Login) -> Result<MikroTik, RouterError> {
        let RouterCredentials::Mikrotik {
            username,
            password,
            port,
            tls,
        } = login.credentials
        else {
            return Err(RouterError::NeedsLogin);
        };
        let addr = (gateway, port).into();
        Ok(MikroTik {
            endpoint: if tls {
                Endpoint::tls(addr, login.host_key)
            } else {
                Endpoint::plain(addr)
            },
            username,
            password,
            session: None,
        })
    }

    async fn connect(&mut self) -> Result<Session, RouterError> {
        let mut s = Session(BufReader::new(self.endpoint.connect().await?));
        let name = format!("=name={}", self.username);
        let password = format!("=password={}", self.password.0);
        match s.talk(&["/login", &name, &password]).await? {
            // Versions before 6.43 want an MD5 digest made with this value.
            Ok(rows) if rows.iter().any(|r| r.contains_key("ret")) => Err(RouterError::Refused(
                "its RouterOS is older than version 6.43. Update it, then save the login again."
                    .into(),
            )),
            Ok(_) => Ok(s),
            // `cannot log in` and `invalid user name or password (6)`.
            Err(why) if why.contains("log in") || why.contains("password") => {
                Err(RouterError::AuthFailed)
            }
            Err(why) => Err(RouterError::Refused(why)),
        }
    }
}

async fn read(s: &mut Session) -> Result<RouterReading, RouterError> {
    let system = s
        .print("/system/resource", &[], "board-name,version,uptime")
        .await?;
    let system = system.into_iter().next().unwrap_or_default();
    let interfaces = s.print("/interface", &[], "name,rx-byte,tx-byte").await?;
    if interfaces.is_empty() {
        return Err(RouterError::Forbidden(
            "read the settings: its group needs the policies \"read\" and \"api\"",
        ));
    }
    let routes = s
        .print(
            "/ip/route",
            &["?dst-address=0.0.0.0/0"],
            "dst-address,gateway,immediate-gw,gateway-status,active",
        )
        .await?;
    let leases = s
        .print(
            "/ip/dhcp-server/lease",
            &[],
            "mac-address,address,active-mac-address,active-address,host-name,comment",
        )
        .await?;
    let arp = s
        .print("/ip/arp", &[], "mac-address,address,interface,disabled")
        .await?;
    let addresses = s.print("/ip/address", &[], "address,interface").await?;
    let nat = s
        .print(
            "/ip/firewall/nat",
            &["?chain=dstnat"],
            "chain,action,protocol,dst-port,to-addresses,to-ports,in-interface,disabled,comment",
        )
        .await?;
    let devices = s
        .print(
            "/ip/kid-control/device",
            &["=stats="],
            "mac-address,bytes-down,bytes-up",
        )
        .await?;

    let wan = wan_interface(&routes, &interfaces);
    let wan = wan.as_deref();
    let uptime_secs = system.get("uptime").and_then(|u| seconds(u));
    let counter = |i: &Row, name: &str| i.get(name)?.parse::<u64>().ok();
    let text = |name: &str| system.get(name).and_then(|v| clean_name(v));
    Ok(RouterReading {
        model: text("board-name").map(|b| format!("MikroTik {b}")),
        firmware: text("version").map(|v| format!("RouterOS {v}")),
        uptime_secs,
        clients: Some(clients(&leases, &arp, wan)),
        traffic: traffic(&devices),
        wan: wan
            .and_then(|w| {
                interfaces
                    .iter()
                    .find(|i| i.get("name").is_some_and(|n| n == w))
            })
            .and_then(|i| {
                Some(WanCounters {
                    rx: counter(i, "rx-byte")?,
                    tx: counter(i, "tx-byte")?,
                    uptime_secs,
                })
            }),
        external_ip: addresses
            .iter()
            .find(|a| wan.is_some() && a.get("interface").map(String::as_str) == wan)
            .and_then(|a| a.get("address")?.split('/').next()?.parse().ok()),
        port_forwards: Some(port_forwards(&nat, wan)),
        hint: None,
    })
}

#[async_trait]
impl RouterAdapter for MikroTik {
    fn kind(&self) -> AdapterKind {
        AdapterKind::Mikrotik
    }

    fn host_key(&self) -> Option<String> {
        self.endpoint.pinned()
    }

    async fn poll(&mut self) -> Result<RouterReading, RouterError> {
        let mut s = match self.session.take() {
            Some(s) => s,
            None => timeout(CONNECT_TIMEOUT, self.connect())
                .await
                .map_err(|_| down("timed out"))??,
        };
        // On any failure the session is dropped and the next poll reconnects.
        let r = timeout(RUN_TIMEOUT, read(&mut s))
            .await
            .map_err(|_| down("timed out"))??;
        self.session = Some(s);
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use tokio::net::TcpListener;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[tokio::test]
    async fn words_of_every_length_survive() {
        for n in [0x7f, 0x80, 0x3fff, 0x4000, 0xffff] {
            let word = "x".repeat(n);
            let bytes = encode(&[&word]);
            let mut r = bytes.as_slice();
            assert_eq!(read_word(&mut r).await.unwrap().len(), n);
            assert_eq!(read_word(&mut r).await.unwrap(), "");
        }
        // The vendor's own examples of a length prefix.
        assert_eq!(encode(&["x"; 1])[0], 0x01);
        assert_eq!(encode(&[&"x".repeat(0x80)])[..2], [0x80, 0x80]);
        assert_eq!(encode(&[&"x".repeat(0x4000)])[..3], [0xc0, 0x40, 0x00]);
    }

    #[tokio::test]
    async fn oversized_and_reserved_words_are_refused() {
        for bytes in [&[0xf0, 0xff, 0xff, 0xff, 0xff][..], &[0xf8, 0, 0]] {
            let r = read_word(&mut { bytes }).await;
            assert!(matches!(r, Err(RouterError::Protocol(_))), "{r:?}");
        }
    }

    #[tokio::test]
    async fn sentences_without_words_end_too() {
        let endless = encode(&["!re"]).repeat(MAX_REPLY / 64);
        let r = read_reply(&mut endless.as_slice()).await;
        assert_eq!(r, Err(RouterError::Protocol("reply too large".into())));
    }

    #[test]
    fn uptimes() {
        assert_eq!(seconds("1w2d3h4m5s"), Some(788_645));
        assert_eq!(seconds("59s"), Some(59));
        for bad in ["", "5", "s", "1x", "99999999999999999999w"] {
            assert_eq!(seconds(bad), None, "{bad}");
        }
    }

    #[test]
    fn internet_interface_in_every_version() {
        let interfaces = [row(&[("name", "ether1")]), row(&[("name", "pppoe-out1")])];
        for (property, value, want) in [
            ("immediate-gw", "192.0.2.1%ether1", "ether1"),
            ("immediate-gw", "pppoe-out1", "pppoe-out1"),
            (
                "gateway-status",
                "192.0.2.1 reachable via  ether1",
                "ether1",
            ),
            ("gateway-status", "pppoe-out1 reachable", "pppoe-out1"),
            ("gateway", "pppoe-out1", "pppoe-out1"),
        ] {
            let routes = [
                row(&[
                    ("dst-address", "10.0.0.0/8"),
                    ("active", "true"),
                    ("gateway", "ether1"),
                ]),
                row(&[("dst-address", "0.0.0.0/0"), ("gateway", "10.9.9.9")]),
                row(&[
                    ("dst-address", "0.0.0.0/0"),
                    ("active", "true"),
                    (property, value),
                ]),
            ];
            let got = wan_interface(&routes, &interfaces);
            assert_eq!(got.as_deref(), Some(want), "{property}={value}");
        }
        assert_eq!(wan_interface(&[], &interfaces), None);
    }

    #[test]
    fn rules_from_the_internet_become_port_forwards() {
        let rule = |extra: &[(&str, &str)]| {
            let mut r = row(&[
                ("chain", "dstnat"),
                ("action", "dst-nat"),
                ("to-addresses", "192.168.88.10"),
            ]);
            r.extend(row(extra));
            r
        };
        let rules = [
            rule(&[
                ("protocol", "tcp"),
                ("dst-port", "80,8000-8010"),
                ("comment", "Web"),
            ]),
            rule(&[
                ("protocol", "udp"),
                ("dst-port", "5000"),
                ("to-ports", "51820"),
                ("disabled", "true"),
            ]),
            rule(&[("in-interface", "bridge"), ("dst-port", "53")]),
            rule(&[("in-interface", "ether1")]),
            rule(&[("in-interface", "!bridge"), ("dst-port", "81")]),
            rule(&[("protocol", "gre")]),
            rule(&[("chain", "own-chain")]),
            rule(&[("action", "redirect")]),
        ];
        let got = port_forwards(&rules, Some("ether1"));
        let short: Vec<_> = got
            .iter()
            .map(|f| (f.external, f.internal_port, f.enabled))
            .collect();
        assert_eq!(
            short,
            [
                ((80, 80), 80, true),
                ((8000, 8010), 8000, true),
                ((5000, 5000), 51820, false),
                ((0, u16::MAX), 0, true),
                ((81, 81), 81, true),
            ]
        );
        assert_eq!(got[3].protocol, PortProtocol::Both);
        assert_eq!(got[0].description, "Web");
    }

    #[test]
    fn devices_from_leases_and_arp() {
        let leases = [
            row(&[
                ("mac-address", "A8:A1:59:10:20:30"),
                ("address", "192.168.88.10"),
                ("active-mac-address", "A8:A1:59:10:20:30"),
                ("active-address", "192.168.88.11"),
                ("host-name", "nas"),
                ("comment", "Family NAS"),
            ]),
            row(&[
                ("mac-address", "A8:A1:59:10:20:31"),
                ("address", "192.168.88.12"),
                ("host-name", "tv"),
            ]),
        ];
        let arp = [
            row(&[
                ("mac-address", "A8:A1:59:10:20:30"),
                ("address", "192.168.88.11"),
                ("interface", "bridge"),
            ]),
            row(&[
                ("mac-address", "00:01:5C:AA:BB:CC"),
                ("address", "192.0.2.1"),
                ("interface", "ether1"),
            ]),
            row(&[("address", "192.168.88.99"), ("interface", "bridge")]),
        ];
        let all = clients(&leases, &arp, Some("ether1"));
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name.as_deref(), Some("Family NAS"));
        assert_eq!(all[0].ip, Some(Ipv4Addr::new(192, 168, 88, 11)));
        assert!(all[0].online && !all[1].online);
    }

    #[test]
    fn an_address_that_is_switched_off_is_no_connected_device() {
        for (disabled, online) in [
            ("true", false),
            ("yes", false),
            ("false", true),
            ("no", true),
        ] {
            let entry = row(&[("mac-address", "A8:A1:59:10:20:30"), ("disabled", disabled)]);
            assert_eq!(clients(&[], &[entry], None)[0].online, online, "{disabled}");
        }
    }

    #[test]
    fn a_full_device_list_still_completes_the_known_ones() {
        let mac = |n: usize| format!("02:00:00:00:{:02X}:{:02X}", n >> 8, n & 0xff);
        let leases: Vec<_> = (0..=MAX_CLIENTS)
            .map(|n| row(&[("mac-address", &mac(n))]))
            .collect();
        let arp = [row(&[("mac-address", &mac(0))])];
        let all = clients(&leases, &arp, None);
        assert_eq!(all.len(), MAX_CLIENTS);
        assert!(all[0].online);
    }

    #[test]
    fn traffic_is_counted_for_devices_only() {
        let device = |mac: &str| {
            row(&[
                ("mac-address", mac),
                ("bytes-down", "50"),
                ("bytes-up", "6"),
            ])
        };
        let all = traffic(&[device("FF:FF:FF:FF:FF:FF"), device("A8:A1:59:10:20:30")]).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].rx, all[0].tx), (50, 6));
        assert_eq!(traffic(&[device("FF:FF:FF:FF:FF:FF")]), None);
    }

    /// A router that knows one user and answers a few menus.
    async fn router() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut s = BufReader::new(tcp);
                    loop {
                        let mut words = Vec::new();
                        loop {
                            match read_word(&mut s).await {
                                Ok(w) if w.is_empty() => break,
                                Ok(w) => words.push(w),
                                Err(_) => return,
                            }
                        }
                        let mut done = vec!["!done"];
                        let sentences: Vec<Vec<&str>> = match words[0].as_str() {
                            "/login" if words[2] == "=password=test-only" => vec![],
                            // Before version 6.43 this asks for a digest.
                            "/login" if words[2] == "=password=old-version" => {
                                done.push("=ret=93b438ec9b80057c06dd9fe67d56aa9a");
                                vec![]
                            }
                            "/login" if words[2] == "=password=nope-old-words" => {
                                vec![vec!["!trap", "=message=cannot log in"]]
                            }
                            "/login" => {
                                vec![vec!["!trap", "=message=invalid user name or password (6)"]]
                            }
                            "/system/resource/print" => vec![vec![
                                "!re",
                                "=board-name=hAP ax2",
                                "=version=7.26 (stable)",
                                "=uptime=1d1s",
                            ]],
                            "/interface/print" => vec![
                                vec!["!re", "=rx-byte=5"],
                                vec!["!re", "=name=bridge", "=rx-byte=1", "=tx-byte=2"],
                                vec!["!re", "=name=ether1", "=rx-byte=9000", "=tx-byte=700"],
                            ],
                            "/ip/route/print" => vec![vec![
                                "!re",
                                "=dst-address=0.0.0.0/0",
                                "=immediate-gw=192.0.2.1%ether1",
                                "=active=true",
                            ]],
                            "/ip/address/print" => {
                                vec![vec!["!re", "=address=192.0.2.44/24", "=interface=ether1"]]
                            }
                            "/ip/kid-control/device/print" => vec![vec![
                                "!re",
                                "=mac-address=A8:A1:59:10:20:30",
                                "=bytes-down=5000",
                                "=bytes-up=40",
                            ]],
                            // Newer versions say that a list is empty.
                            "/ip/arp/print" => vec![vec!["!empty"]],
                            _ => vec![vec!["!trap", "=message=no such command prefix"]],
                        };
                        for sentence in sentences.iter().chain([&done]) {
                            s.write_all(&encode(sentence)).await.unwrap();
                        }
                        s.flush().await.unwrap();
                    }
                });
            }
        });
        port
    }

    fn mikrotik(port: u16, password: &str) -> MikroTik {
        let login = Login {
            credentials: RouterCredentials::Mikrotik {
                username: "lanhawk".into(),
                password: Secret(password.into()),
                port,
                tls: false,
            },
            ssh_key: None,
            host_key: None,
        };
        MikroTik::new(Ipv4Addr::LOCALHOST, login).unwrap()
    }

    #[tokio::test]
    async fn full_reading_and_menus_this_version_lacks() {
        let mut m = mikrotik(router().await, "test-only");
        for _ in 0..2 {
            let r = m.poll().await.unwrap();
            assert_eq!(r.model.as_deref(), Some("MikroTik hAP ax2"));
            assert_eq!(r.firmware.as_deref(), Some("RouterOS 7.26 (stable)"));
            assert_eq!(r.uptime_secs, Some(86_401));
            let wan = r.wan.unwrap();
            assert_eq!((wan.rx, wan.tx), (9_000, 700));
            assert_eq!(r.external_ip, Some([192, 0, 2, 44].into()));
            let t = r.traffic.unwrap();
            assert_eq!((t[0].rx, t[0].tx), (5_000, 40));
            assert_eq!(r.clients, Some(vec![]));
        }
    }

    #[tokio::test]
    async fn wrong_password() {
        for password in ["nope", "nope-old-words"] {
            let r = mikrotik(router().await, password).poll().await;
            assert_eq!(r, Err(RouterError::AuthFailed), "{password}");
        }
    }

    #[tokio::test]
    async fn a_version_with_the_old_login_is_told_to_update() {
        let e = mikrotik(router().await, "old-version").poll().await;
        let Err(e @ RouterError::Refused(why)) = &e else {
            panic!("{e:?}");
        };
        assert!(why.contains("RouterOS") && e.is_permanent(), "{why}");
    }

    proptest! {
        #[test]
        fn replies_never_panic(b in proptest::collection::vec(any::<u8>(), 0..300)) {
            let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
            let _ = rt.block_on(read_reply(&mut b.as_slice()));
        }

        #[test]
        fn values_never_panic(s in "[0-9a-z%, !-]{0,40}") {
            let _ = (seconds(&s), port_ranges(&s));
            let interfaces = [row(&[("name", "e")])];
            let routes = [row(&[("dst-address", "0.0.0.0/0"), ("gateway", &s)])];
            let _ = wan_interface(&routes, &interfaces);
        }
    }
}
