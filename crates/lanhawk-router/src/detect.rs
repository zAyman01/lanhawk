//! Recognizes the gateway and picks the adapter for it. Asks a small fixed set
//! of ports, on the gateway only, and never sends a login.

use crate::http::{self, Client};
use crate::net::Endpoint;
use crate::soap::Description;
use crate::xml::closed_elements;
use crate::{GatewayInfo, fritzbox, igd, snmp, zte};
use lanhawk_core::{AdapterKind, AdminPage, DetectedAdapter};
use lanhawk_scan::identity::clean_name;
use lanhawk_scan::oui;
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::time::timeout;

const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_PAGE: usize = 1024 * 1024;

/// What one look at the gateway told.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Detection {
    /// Most confident first; `Passive` is always the last entry.
    pub adapters: Vec<DetectedAdapter>,
    /// Who the network card is registered to.
    pub maker: Option<String>,
    pub admin_page: Option<AdminPage>,
    /// It answers SNMP to anyone who says "public".
    pub snmp_public: bool,
}

/// The start page of a web server.
#[derive(Debug, Default)]
struct Page {
    server: String,
    location: String,
    body: String,
}

impl Page {
    fn is_zte(&self) -> bool {
        self.server.contains("ZTE")
    }

    fn title(&self) -> Option<String> {
        let (_, rest) = self.body.split_once("<title>")?;
        let (title, _) = rest.split_once("</title>")?;
        // Reads the character references that some pages hide their title in.
        clean_name(&closed_elements(&format!("<t>{title}</t>"))?.pop()?.1)
    }
}

/// The raw signs, before anything is concluded from them.
#[derive(Debug, Default)]
struct Seen {
    maker: Option<&'static str>,
    plain: Option<Page>,
    encrypted: Option<Page>,
    /// First words of the SSH server.
    ssh: String,
    fritzbox: Option<Description>,
    zte_login: bool,
    snmp: Option<String>,
    upnp: Option<Description>,
}

pub async fn detect(gw: &GatewayInfo) -> Detection {
    let ip = gw.ip;
    let plain = || Endpoint::plain((ip, zte::PORTS.1).into());
    let tls = || Endpoint::tls((ip, zte::PORTS.0).into(), None);
    let (plain_page, tls_page, ssh, fritzbox, snmp, upnp) = tokio::join!(
        soon(page(plain())),
        soon(page(tls())),
        soon(ssh_banner(ip)),
        soon(async { fritzbox::describe(ip, fritzbox::PORT).await.ok()? }),
        snmp::probe((ip, snmp::PORT).into()),
        igd::discover(ip),
    );
    let zte_login = if tls_page.as_ref().is_some_and(Page::is_zte) {
        soon(zte_login(tls())).await.is_some()
    } else if plain_page.as_ref().is_some_and(Page::is_zte) {
        soon(zte_login(plain())).await.is_some()
    } else {
        false
    };
    recognise(Seen {
        maker: oui::vendor(&gw.mac),
        plain: plain_page,
        encrypted: tls_page,
        ssh: ssh.unwrap_or_default(),
        fritzbox,
        zte_login,
        snmp,
        upnp,
    })
}

async fn soon<T>(probe: impl Future<Output = Option<T>>) -> Option<T> {
    timeout(PROBE_TIMEOUT, probe).await.ok().flatten()
}

async fn page(endpoint: Endpoint) -> Option<Page> {
    let mut client = Client::new(endpoint);
    let r = client.send(http::get("/").ok()?, MAX_PAGE).await.ok()?;
    Some(Page {
        server: r.header("server").to_owned(),
        location: r.header("location").to_owned(),
        body: r.body,
    })
}

async fn ssh_banner(ip: Ipv4Addr) -> Option<String> {
    let mut s = TcpStream::connect((ip, 22)).await.ok()?;
    let mut buf = [0u8; 64];
    let n = s.read(&mut buf).await.ok()?;
    Some(String::from_utf8_lossy(&buf[..n]).into_owned())
}

/// ZTE also makes routers whose page works in other ways.
async fn zte_login(endpoint: Endpoint) -> Option<()> {
    let mut client = Client::new(endpoint);
    let req = http::get("/?_type=loginData&_tag=login_entry").ok()?;
    let r = client.send(req, MAX_PAGE).await.ok()?;
    zte::is_login_page(&r.body).then_some(())
}

fn recognise(seen: Seen) -> Detection {
    let pages = || [&seen.encrypted, &seen.plain].into_iter().flatten();
    let shows = |text: &str| pages().any(|p| p.body.contains(text));
    let snmp_says = |text: &str| seen.snmp.as_ref().is_some_and(|s| s.contains(text));
    let mut adapters = Vec::new();
    let mut add = |kind, confidence, needs_credentials, detail: Option<String>| {
        adapters.push(DetectedAdapter {
            kind,
            confidence,
            needs_credentials,
            detail,
        });
    };
    if let Some(d) = &seen.fritzbox {
        add(AdapterKind::Fritzbox, 0.95, true, d.model.clone());
    }
    if seen.ssh.starts_with("SSH-2.0-ROSSSH") || shows("RouterOS") || snmp_says("RouterOS") {
        add(
            AdapterKind::Mikrotik,
            0.9,
            true,
            Some("MikroTik RouterOS".into()),
        );
    }
    if seen.zte_login {
        let title = pages().find_map(Page::title);
        let detail = title.map_or_else(|| "ZTE".into(), |t| format!("ZTE {t}"));
        add(AdapterKind::Zte, 0.9, true, Some(detail));
    }
    let linux = if shows("/cgi-bin/luci") || shows("LuCI - Lua Configuration Interface") {
        Some((0.9, "OpenWrt web interface"))
    } else if shows("Main_Login.asp") {
        Some((0.8, "ASUS web interface"))
    } else if shows("DD-WRT") {
        Some((0.8, "DD-WRT web interface"))
    } else if seen.ssh.starts_with("SSH-2.0-dropbear") {
        // Many small routers use this SSH server.
        Some((0.5, "Dropbear SSH"))
    } else {
        None
    };
    if let Some((confidence, detail)) = linux {
        add(AdapterKind::Ssh, confidence, true, Some(detail.into()));
    }
    if let Some(description) = &seen.snmp {
        add(AdapterKind::Snmp, 0.6, false, Some(description.clone()));
    }
    if let Some(d) = &seen.upnp {
        add(AdapterKind::UpnpIgd, 0.4, false, d.model.clone());
    }
    add(AdapterKind::Passive, 0.0, false, None);
    adapters.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));

    let moved = seen
        .plain
        .as_ref()
        .is_some_and(|p| p.location.starts_with("https:"));
    Detection {
        maker: seen.maker.map(str::to_owned),
        admin_page: if seen.encrypted.is_some() || moved {
            Some(AdminPage::Https)
        } else {
            seen.plain.as_ref().map(|_| AdminPage::Http)
        },
        snmp_public: seen.snmp.is_some(),
        adapters,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub kind: AdapterKind,
    /// The best adapter for this router has no login, so a lesser one is used.
    pub wants_login: bool,
}

/// The adapter to use: the user's override, else the one with a saved login,
/// else the most confident one that works without a login.
pub fn choose(
    detected: &[DetectedAdapter],
    login: Option<AdapterKind>,
    forced: Option<AdapterKind>,
) -> Choice {
    let first = |needs_credentials: bool| {
        detected
            .iter()
            .find(|d| d.needs_credentials == needs_credentials)
            .map(|d| d.kind)
    };
    let kind = forced
        .or(login)
        .or(first(false))
        .unwrap_or(AdapterKind::Passive);
    Choice {
        kind,
        wants_login: first(true)
            .is_some_and(|best| login != Some(best) && forced.is_none_or(|f| f == best)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AdapterKind::*;

    fn page(body: &str) -> Option<Page> {
        Some(Page {
            body: body.into(),
            ..Page::default()
        })
    }

    fn best(seen: Seen) -> (AdapterKind, Option<String>) {
        let d = recognise(seen);
        assert_eq!(d.adapters.last().unwrap().kind, Passive);
        (d.adapters[0].kind, d.adapters[0].detail.clone())
    }

    #[test]
    fn makers_are_recognized_by_their_pages() {
        for (body, want) in [
            (
                r#"<meta http-equiv="refresh" content="0; URL=cgi-bin/luci/" /><a href="/cgi-bin/luci/">LuCI</a>"#,
                Ssh,
            ),
            ("<title>LuCI - Lua Configuration Interface</title>", Ssh),
            ("<script>top.location.href='/Main_Login.asp';</script>", Ssh),
            (
                "<title>RouterOS router configuration page</title>",
                Mikrotik,
            ),
            ("<title>TP-Link</title>", Passive),
        ] {
            for encrypted in [false, true] {
                let mut seen = Seen::default();
                *(if encrypted {
                    &mut seen.encrypted
                } else {
                    &mut seen.plain
                }) = page(body);
                assert_eq!(best(seen).0, want, "{body}");
            }
        }
    }

    #[test]
    fn ssh_and_snmp_words_count_too() {
        let ssh = |s: &str| Seen {
            ssh: s.into(),
            ..Seen::default()
        };
        assert_eq!(best(ssh("SSH-2.0-ROSSSH\r\n")).0, Mikrotik);
        assert_eq!(best(ssh("SSH-2.0-dropbear_2022.83\r\n")).0, Ssh);
        assert_eq!(best(ssh("SSH-2.0-OpenSSH_9.6\r\n")).0, Passive);
        let snmp = Seen {
            snmp: Some("RouterOS RB750".into()),
            ..Seen::default()
        };
        assert_eq!(best(snmp).0, Mikrotik);
    }

    #[test]
    fn a_zte_page_is_named_after_its_hidden_title() {
        let seen = Seen {
            encrypted: page("<html><title>&#72;&#49;&#56;&#56;&#65;</title>"),
            zte_login: true,
            ..Seen::default()
        };
        assert_eq!(best(seen), (Zte, Some("ZTE H188A".into())));
    }

    #[test]
    fn stronger_signs_come_first() {
        let named = |model: &str| {
            Some(Description {
                model: Some(model.into()),
                ..Description::default()
            })
        };
        let d = recognise(Seen {
            fritzbox: named("FRITZ!Box 7590"),
            upnp: named("FRITZ!Box 7590"),
            snmp: Some("Linux".into()),
            ssh: "SSH-2.0-dropbear".into(),
            ..Seen::default()
        });
        let kinds: Vec<_> = d.adapters.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, [Fritzbox, Snmp, Ssh, UpnpIgd, Passive]);
        assert!(d.snmp_public);
    }

    #[test]
    fn admin_page_is_plain_only_without_an_encrypted_one() {
        let admin = |plain, encrypted| {
            let seen = Seen {
                plain,
                encrypted,
                ..Seen::default()
            };
            recognise(seen).admin_page
        };
        assert_eq!(admin(None, None), None);
        assert_eq!(admin(page(""), None), Some(AdminPage::Http));
        assert_eq!(admin(page(""), page("")), Some(AdminPage::Https));
        // The encrypted page did not answer in time, but it exists.
        let moved = Page {
            location: "https://192.168.1.1/".into(),
            ..Page::default()
        };
        assert_eq!(admin(Some(moved), None), Some(AdminPage::Https));
    }

    fn d(kind: AdapterKind, confidence: f64, needs_credentials: bool) -> DetectedAdapter {
        DetectedAdapter {
            kind,
            confidence,
            needs_credentials,
            detail: None,
        }
    }

    fn pick(login: Option<AdapterKind>, forced: Option<AdapterKind>) -> (AdapterKind, bool) {
        let seen = [
            d(Ssh, 0.9, true),
            d(UpnpIgd, 0.4, false),
            d(Passive, 0.0, false),
        ];
        let c = choose(&seen, login, forced);
        (c.kind, c.wants_login)
    }

    #[test]
    fn without_login_the_best_free_adapter_is_used() {
        assert_eq!(pick(None, None), (UpnpIgd, true));
    }

    #[test]
    fn saved_login_and_override_win() {
        assert_eq!(pick(Some(Ssh), None), (Ssh, false));
        // The login's adapter is used even if this probe missed it.
        assert_eq!(pick(Some(Snmp), None), (Snmp, true));
        assert_eq!(pick(Some(Ssh), Some(Passive)), (Passive, false));
        assert_eq!(pick(None, Some(Ssh)), (Ssh, true));
        // Whoever turns the router off is not asked for a login.
        assert_eq!(pick(None, Some(Passive)), (Passive, false));
    }

    #[test]
    fn nothing_detected_is_passive() {
        let c = choose(&[], None, None);
        assert_eq!((c.kind, c.wants_login), (Passive, false));
    }
}
