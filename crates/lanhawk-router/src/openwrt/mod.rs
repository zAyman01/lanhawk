//! OpenWrt over SSH: DHCP leases, neighbors, `nlbwmon` per-client traffic and
//! WAN totals, all read by one fixed script per poll.

mod parse;
mod ssh;

pub use ssh::generate_key;

use crate::{Login, RouterAdapter, RouterError, RouterReading};
use async_trait::async_trait;
use lanhawk_core::{AdapterKind, RouterCredentials, RouterHint, Secret};
use std::net::Ipv4Addr;

/// Section markers are whole lines; nothing a LAN client controls (lease
/// names, addresses) can contain a line break.
const SCRIPT: &str = "echo @@release; cat /etc/openwrt_release 2>/dev/null; \
echo @@model; cat /tmp/sysinfo/model 2>/dev/null; \
echo @@leases; cat /tmp/dhcp.leases 2>/dev/null; \
echo @@neigh; ip neigh show 2>/dev/null; \
echo @@wan; ubus call network.interface.wan status 2>/dev/null; \
echo @@dev; cat /proc/net/dev 2>/dev/null; \
echo @@nlbw; nlbw -c json -g mac 2>/dev/null; \
echo @@end";

#[derive(Debug)]
pub struct OpenWrt {
    session: ssh::Session,
}

impl OpenWrt {
    pub fn new(ip: Ipv4Addr, login: Login) -> Result<OpenWrt, RouterError> {
        let (username, port, auth) = match login.credentials {
            RouterCredentials::SshPassword {
                username,
                password,
                port,
            } => (username, port, ssh::Auth::Password(password)),
            RouterCredentials::SshKey { username, port } => {
                let Some(Secret(key)) = login.ssh_key else {
                    return Err(RouterError::NeedsLogin);
                };
                (username, port, ssh::Auth::key(&key)?)
            }
            _ => return Err(RouterError::NeedsLogin),
        };
        Ok(OpenWrt {
            session: ssh::Session::new((ip, port).into(), username, auth, login.host_key),
        })
    }
}

#[async_trait]
impl RouterAdapter for OpenWrt {
    fn kind(&self) -> AdapterKind {
        AdapterKind::Openwrt
    }

    fn host_key(&self) -> Option<String> {
        self.session.host_key()
    }

    async fn poll(&mut self) -> Result<RouterReading, RouterError> {
        let text = self.session.run(SCRIPT).await?;
        reading(&text)
    }
}

fn reading(text: &str) -> Result<RouterReading, RouterError> {
    let s = parse::sections(text);
    let get = |name: &str| s.get(name).copied().unwrap_or_default();
    if !s.contains_key("end") {
        return Err(RouterError::Protocol("the reply was cut short".into()));
    }
    if !get("release").contains("DISTRIB_ID") {
        return Err(RouterError::Protocol(
            "this is not an OpenWrt system".into(),
        ));
    }
    let wan_dev = parse::wan_device(get("wan"));
    let traffic = parse::nlbw(get("nlbw"));
    let model = get("model").trim();
    Ok(RouterReading {
        model: (!model.is_empty()).then(|| model.chars().take(80).collect()),
        clients: Some(parse::clients(
            get("leases"),
            get("neigh"),
            wan_dev.as_deref(),
        )),
        hint: traffic.is_none().then_some(RouterHint::InstallNlbwmon),
        traffic,
        wan: wan_dev.and_then(|d| parse::net_dev(get("dev"), &d)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::WanCounters;

    pub(super) const FULL: &str = include_str!("../../tests/fixtures/openwrt-23.05.txt");

    #[test]
    fn full_reading() {
        let r = reading(FULL).unwrap();
        assert_eq!(r.model.as_deref(), Some("Linksys WRT3200ACM"));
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
                tx: 1_234_567_890
            })
        );
        assert_eq!(r.hint, None);
        assert!(r.capabilities().client_traffic);
    }

    #[test]
    fn missing_nlbwmon_is_a_hint_not_an_error() {
        let start = FULL.find("@@nlbw").unwrap();
        let text = format!("{}@@nlbw\n@@end\n", &FULL[..start]);
        let r = reading(&text).unwrap();
        assert_eq!(r.traffic, None);
        assert_eq!(r.hint, Some(RouterHint::InstallNlbwmon));
        assert!(r.capabilities().list_clients && !r.capabilities().client_traffic);
    }

    #[test]
    fn truncated_or_foreign_output_is_an_error() {
        assert!(reading(&FULL[..FULL.len() / 2]).is_err());
        assert!(reading("@@release\n@@end\n").is_err());
    }
}
