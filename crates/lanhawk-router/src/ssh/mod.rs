//! Routers with a Linux shell over SSH: OpenWrt, ASUSWRT (also Merlin),
//! DD-WRT, FreshTomato. One fixed script per poll reads DHCP leases,
//! neighbors, internet totals and, on OpenWrt, per-client traffic (`nlbwmon`)
//! and port forwards.

mod parse;
mod session;

pub use session::generate_key;

use crate::{Login, RouterAdapter, RouterError, RouterReading};
use async_trait::async_trait;
use lanhawk_core::{AdapterKind, RouterCredentials, RouterHint, Secret, WanCounters};
use lanhawk_scan::identity::clean_name;
use session::{Auth, Session};
use std::net::Ipv4Addr;

/// Section markers are whole lines; nothing a LAN client controls (lease
/// names, addresses) can contain a line break.
const SCRIPT: &str = "echo @@release; cat /etc/openwrt_release 2>/dev/null; \
echo @@model; cat /tmp/sysinfo/model 2>/dev/null; \
for k in productid DD_BOARD t_model_name; do nvram get $k; done 2>/dev/null; \
echo @@asus; for k in firmver buildno extendno; do nvram get $k; done 2>/dev/null; \
echo @@uptime; cat /proc/uptime 2>/dev/null; \
echo @@leases; cat /tmp/dhcp.leases /var/lib/misc/dnsmasq.leases /tmp/dnsmasq.leases 2>/dev/null; \
echo @@neigh; ip neigh show 2>/dev/null; \
echo @@addr; ip -4 -o addr show 2>/dev/null; \
echo @@route; cat /proc/net/route 2>/dev/null; \
echo @@wan; ubus call network.interface.wan status 2>/dev/null; \
echo @@dev; cat /proc/net/dev 2>/dev/null; \
echo @@firewall; uci show firewall 2>/dev/null; \
echo @@nlbw; nlbw -c json -g mac 2>/dev/null; \
echo @@end";

#[derive(Debug)]
pub struct Ssh {
    gateway: Ipv4Addr,
    session: Session,
}

impl Ssh {
    pub fn new(ip: Ipv4Addr, login: Login) -> Result<Ssh, RouterError> {
        let (username, port, auth) = match login.credentials {
            RouterCredentials::SshPassword {
                username,
                password,
                port,
            } => (username, port, Auth::Password(password)),
            RouterCredentials::SshKey { username, port } => {
                let Some(Secret(key)) = login.ssh_key else {
                    return Err(RouterError::NeedsLogin);
                };
                (username, port, Auth::key(&key)?)
            }
            _ => return Err(RouterError::NeedsLogin),
        };
        Ok(Ssh {
            gateway: ip,
            session: Session::new((ip, port).into(), username, auth, login.host_key),
        })
    }
}

#[async_trait]
impl RouterAdapter for Ssh {
    fn kind(&self) -> AdapterKind {
        AdapterKind::Ssh
    }

    fn host_key(&self) -> Option<String> {
        self.session.host_key()
    }

    async fn poll(&mut self) -> Result<RouterReading, RouterError> {
        let text = self.session.run(SCRIPT).await?;
        reading(&text, self.gateway)
    }
}

/// A value of a shell-style `NAME='value'` file.
fn setting(text: &str, name: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix('='))
        .and_then(|v| clean_name(v.trim_matches(['\'', '"'])))
}

/// `3.0.0.4`, `388`, `24198` as ASUS writes it.
fn asus_firmware(lines: &str) -> Option<String> {
    let mut parts = lines.lines().map(str::trim).filter(|l| !l.is_empty());
    let (version, build) = (parts.next()?, parts.next()?);
    let extended = parts.next().map(|e| format!("_{e}")).unwrap_or_default();
    clean_name(&format!("ASUSWRT {version}.{build}{extended}"))
}

fn reading(text: &str, gateway: Ipv4Addr) -> Result<RouterReading, RouterError> {
    let s = parse::sections(text);
    let get = |name: &str| s.get(name).copied().unwrap_or_default();
    if !s.contains_key("end") {
        return Err(RouterError::Protocol("the reply was cut short".into()));
    }
    if !get("dev").contains(':') {
        return Err(RouterError::Protocol(
            "this login does not open a Linux shell".into(),
        ));
    }
    let uptime_secs = parse::uptime(get("uptime"));
    let addresses = parse::addresses(get("addr"));
    let on = |dev: &str| addresses.iter().find(|(d, _)| *d == dev).map(|(_, ip)| *ip);
    let (wan_dev, wan_uptime) = parse::wan_interface(get("wan"))
        .or_else(|| Some((parse::default_route(get("route"))?.to_owned(), None)))
        // An access point reaches the internet through the home network.
        .filter(|(d, _)| on(d) != Some(gateway))
        .unzip();
    let traffic = parse::nlbw(get("nlbw"));
    let openwrt = setting(get("release"), "DISTRIB_ID")
        .zip(setting(get("release"), "DISTRIB_RELEASE"))
        .map(|(id, release)| format!("{id} {release}"));
    let wan_dev = wan_dev.as_deref();
    Ok(RouterReading {
        model: get("model").lines().find_map(clean_name),
        clients: Some(parse::clients(get("leases"), get("neigh"), wan_dev)),
        hint: (traffic.is_none() && openwrt.is_some()).then_some(RouterHint::InstallNlbwmon),
        traffic,
        wan: wan_dev
            .and_then(|d| parse::net_dev(get("dev"), d))
            .map(|(rx, tx)| WanCounters {
                rx,
                tx,
                uptime_secs: wan_uptime.flatten().or(uptime_secs),
            }),
        external_ip: wan_dev.and_then(on).map(Into::into),
        port_forwards: parse::port_forwards(get("firewall")),
        firmware: openwrt.or_else(|| asus_firmware(get("asus"))),
        uptime_secs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = include_str!("../../tests/fixtures/openwrt-23.05.txt");
    const ASUS: &str = include_str!("../../tests/fixtures/asuswrt-388.txt");
    const GW: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);

    #[test]
    fn openwrt_reading() {
        let r = reading(FULL, GW).unwrap();
        assert_eq!(r.model.as_deref(), Some("Linksys WRT3200ACM"));
        assert_eq!(r.firmware.as_deref(), Some("OpenWrt 23.05.5"));
        assert_eq!(r.uptime_secs, Some(351_735));
        assert_eq!(r.external_ip, Some([203, 0, 113, 50].into()));
        assert_eq!(r.port_forwards.as_ref().unwrap()[0].external, (8443, 8443));
        let clients = r.clients.as_ref().unwrap();
        let named = clients
            .iter()
            .find(|c| c.name.as_deref() == Some("pixel-8"))
            .unwrap();
        assert_eq!(named.mac.to_string(), "da:a1:19:11:22:33");
        // The ISP's side of the WAN port is not a client.
        assert!(
            clients
                .iter()
                .all(|c| c.mac.to_string() != "00:01:5c:aa:bb:cc")
        );
        let t = r.traffic.as_ref().unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!((t[0].rx, t[0].tx), (5_368_709_120, 104_857_600));
        assert_eq!(
            r.wan,
            Some(WanCounters {
                rx: 98_765_432_100,
                tx: 1_234_567_890,
                uptime_secs: Some(86_400),
            })
        );
        assert_eq!(r.hint, None);
        assert!(r.capabilities().client_traffic);
    }

    #[test]
    fn asuswrt_reading() {
        let r = reading(ASUS, Ipv4Addr::new(192, 168, 50, 1)).unwrap();
        assert_eq!(r.model.as_deref(), Some("RT-AX88U"));
        assert_eq!(r.firmware.as_deref(), Some("ASUSWRT 3.0.0.4.388_24198"));
        assert_eq!(r.external_ip, Some([198, 51, 100, 23].into()));
        let wan = r.wan.unwrap();
        assert_eq!((wan.rx, wan.tx), (7_000_000_000, 800_000_000));
        assert_eq!(wan.uptime_secs, Some(90_061));
        let clients = r.clients.unwrap();
        // The provider's side of the WAN port is left out.
        assert_eq!(clients.len(), 2);
        assert!(clients.iter().any(|c| c.name.as_deref() == Some("nas")));
        // `nlbwmon` is an OpenWrt package.
        assert_eq!((r.traffic, r.hint, r.port_forwards), (None, None, None));
    }

    #[test]
    fn an_access_point_has_no_internet_side() {
        let text = ASUS
            .replace("eth0\t00000000", "br0\t00000000")
            .replace("eth0    inet", "eth7    inet");
        let r = reading(&text, Ipv4Addr::new(192, 168, 50, 1)).unwrap();
        assert_eq!((r.wan, r.external_ip), (None, None));
        // All neighbors are its clients.
        assert_eq!(r.clients.unwrap().len(), 3);
    }

    #[test]
    fn missing_nlbwmon_is_a_hint_not_an_error() {
        let start = FULL.find("@@nlbw").unwrap();
        let text = format!("{}@@nlbw\n@@end\n", &FULL[..start]);
        let r = reading(&text, GW).unwrap();
        assert_eq!(r.traffic, None);
        assert_eq!(r.hint, Some(RouterHint::InstallNlbwmon));
        assert!(r.capabilities().list_clients && !r.capabilities().client_traffic);
    }

    #[test]
    fn truncated_or_foreign_output_is_an_error() {
        for text in [
            FULL.replace("@@end", ""),
            FULL[..FULL.len() / 2].into(),
            "@@release\n@@end\n".into(),
        ] {
            assert!(reading(&text, GW).is_err(), "{text}");
        }
    }
}
