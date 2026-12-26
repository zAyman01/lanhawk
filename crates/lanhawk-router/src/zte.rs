//! ZTE home routers through their web page, often the only way in. The login
//! follows the page's own script. ZTE documents none of it and firmwares
//! differ, so everything after the device list may be missing.
//!
//! Some firmwares keep one visitor at a time: Lanhawk signs out when it stops,
//! and stays away for a while after somebody else signs in.

use crate::http::{self, Client, Reply};
use crate::net::{Endpoint, hex};
use crate::xml::closed_elements;
use crate::{Login, RouterAdapter, RouterError, RouterReading};
use async_trait::async_trait;
use hyper::Request;
use hyper::header::{COOKIE, HeaderValue, SET_COOKIE};
use lanhawk_core::{AdapterKind, Mac, RouterClient, RouterCredentials, Secret, WanCounters};
use lanhawk_scan::identity::clean_name;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::time::Instant;
use url::form_urlencoded;

/// The page's ports, encrypted and plain.
pub const PORTS: (u16, u16) = (443, 80);
const MAX_PAGE: usize = 1024 * 1024;
const MAX_ROWS: usize = 1024;
const MAX_COOKIES: usize = 16;
const STAY_AWAY: Duration = Duration::from_secs(15 * 60);
/// Routers end a visit after some minutes without a request. This PC may have
/// slept, so a visit left alone for this long is not continued.
const MAX_PAUSE: Duration = Duration::from_secs(3 * 60);

/// Page to open, then its data, for the internet connection: DSL, Ethernet,
/// and Ethernet in older firmwares.
const WAN: [(&str, &str); 3] = [
    (
        "dslWanStatus",
        "wan_internetstatus_lua.lua&TypeUplink=1&pageType=1",
    ),
    (
        "ethWanStatus",
        "wan_internetstatus_lua.lua&TypeUplink=2&pageType=1",
    ),
    (
        "ethWanStatus",
        "wan_internet_lua.lua&TypeUplink=2&pageType=1",
    ),
];

fn unexpected() -> RouterError {
    RouterError::Protocol("this page works in a way Lanhawk does not know".into())
}

/// What the page answers before and after a login.
#[derive(Debug, Default, PartialEq, Eq)]
struct LoginReply {
    accepted: bool,
    token: Option<String>,
    /// The router's own words.
    message: Option<String>,
    locked_secs: u64,
}

fn login_reply(json: &str) -> Option<LoginReply> {
    let v: Value = serde_json::from_str(json).ok()?;
    let text = |name: &str| v.get(name)?.as_str();
    let messages: Vec<String> = ["loginErrMsg", "promptMsg"]
        .iter()
        .filter_map(|n| clean_name(text(n)?))
        .collect();
    Some(LoginReply {
        // The page's script tests this for truth, whatever its type.
        accepted: match v.get("login_need_refresh") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_f64() != Some(0.0),
            Some(Value::String(s)) => !s.is_empty(),
            Some(_) => true,
        },
        token: text("sess_token").map(str::to_owned),
        message: (!messages.is_empty()).then(|| messages.join(" ")),
        locked_secs: v
            .get("lockingTime")
            .and_then(|n| n.as_u64().or_else(|| n.as_str()?.trim().parse().ok()))
            .unwrap_or(0),
    })
}

/// True for the login page's answer to a first visit.
pub fn is_login_page(json: &str) -> bool {
    login_reply(json).is_some_and(|r| r.token.is_some())
}

/// The token in a page's script, written as `\x31\x32`.
fn page_token(html: &str) -> Option<String> {
    let (_, rest) = html.split_once("_sessionTmpToken = \"")?;
    let (raw, _) = rest.split_once('"')?;
    let mut parts = raw.split("\\x");
    let mut out = parts.next()?.to_owned();
    for p in parts {
        let code = u8::from_str_radix(p.get(..2)?, 16).ok()?;
        out.push(char::from(code));
        out.push_str(&p[2..]);
    }
    (!out.is_empty()).then_some(out)
}

type Row = HashMap<String, String>;

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Rows(Vec<Row>),
    SignedOut,
    /// This firmware has no such page.
    Missing,
}

/// Lists of `<Instance>` with alternating `<ParaName>` and `<ParaValue>`.
fn answer(xml: &str) -> Answer {
    let Some(all) = closed_elements(xml) else {
        return Answer::Missing;
    };
    let mut rows = Vec::new();
    let mut row = Row::new();
    let mut name = None;
    for (element, text) in all {
        match element.as_str() {
            "IF_ERRORSTR" if text == "SessionTimeout" => return Answer::SignedOut,
            "IF_ERRORSTR" if text != "SUCC" => return Answer::Missing,
            "ParaName" => name = Some(text),
            "ParaValue" => {
                if let Some(n) = name.take() {
                    row.insert(n, text);
                }
            }
            "Instance" => {
                let row = std::mem::take(&mut row);
                if rows.len() < MAX_ROWS {
                    rows.push(row);
                }
            }
            _ => {}
        }
    }
    Answer::Rows(rows)
}

fn clients(rows: &[Row]) -> Vec<RouterClient> {
    let mut all: BTreeMap<Mac, RouterClient> = BTreeMap::new();
    for r in rows {
        let Some(mac) = r.get("MACAddress").and_then(|m| m.parse::<Mac>().ok()) else {
            continue;
        };
        if !mac.is_unicast() {
            continue;
        }
        let c = all.entry(mac).or_insert(RouterClient {
            mac,
            ip: None,
            name: None,
            online: false,
        });
        c.ip = c.ip.or_else(|| r.get("IPAddress")?.parse().ok());
        c.name = c.name.take().or_else(|| clean_name(r.get("HostName")?));
        c.online |= r.get("Active").is_none_or(|a| a != "0");
    }
    all.into_values().collect()
}

/// The internet connection's address and, where the page has them, counters.
fn internet(rows: &[Row]) -> Option<(Ipv4Addr, Option<WanCounters>)> {
    rows.iter().find_map(|r| {
        let connected = r.get("ConnStatus").is_none_or(|s| s == "Connected");
        let ip: Ipv4Addr = r.get("IPAddress")?.parse().ok()?;
        let number = |name: &str| r.get(name)?.parse::<u64>().ok();
        let wan = number("RxBytes")
            .zip(number("TxBytes"))
            .map(|(rx, tx)| WanCounters {
                rx,
                tx,
                uptime_secs: number("UpTime"),
            });
        (connected && !ip.is_unspecified()).then_some((ip, wan))
    })
}

/// One visit to the page.
struct Visit {
    client: Client,
    cookies: BTreeMap<String, String>,
    /// Shows that a form came from the page itself.
    token: String,
}

impl Visit {
    async fn send(&mut self, mut req: Request<String>) -> Result<Reply, RouterError> {
        if !self.cookies.is_empty() {
            let all: Vec<_> = self
                .cookies
                .iter()
                .map(|(n, v)| format!("{n}={v}"))
                .collect();
            let value = HeaderValue::from_str(&all.join("; ")).map_err(|_| unexpected())?;
            req.headers_mut().insert(COOKIE, value);
        }
        let reply = self.client.send(req, MAX_PAGE).await?;
        for c in reply.headers.get_all(SET_COOKIE) {
            let pair = c.to_str().unwrap_or_default().split(';').next();
            if let Some((name, value)) = pair.and_then(|p| p.split_once('='))
                && (self.cookies.len() < MAX_COOKIES || self.cookies.contains_key(name))
            {
                self.cookies.insert(name.to_owned(), value.to_owned());
            }
        }
        Ok(reply)
    }

    async fn get(&mut self, kind: &str, tag: &str) -> Result<String, RouterError> {
        let req = http::get(&format!("/?_type={kind}&_tag={tag}"))?;
        Ok(self.send(req).await?.body)
    }

    async fn form(&mut self, tag: &str, fields: &[(&str, &str)]) -> Result<String, RouterError> {
        let body = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .append_pair("_sessionTOKEN", &self.token)
            .finish();
        let req = http::post(
            &format!("/?_type=loginData&_tag={tag}"),
            "application/x-www-form-urlencoded; charset=UTF-8",
            body,
        )?;
        Ok(self.send(req).await?.body)
    }

    /// Data belongs to the page opened last, so `view` comes first.
    async fn data(&mut self, view: Option<&str>, tag: &str) -> Result<Answer, RouterError> {
        if let Some(view) = view {
            let tag = format!("{view}&Menu3Location=0");
            self.get("menuView", &tag).await?;
        }
        Ok(answer(&self.get("menuData", tag).await?))
    }
}

struct Session {
    visit: Visit,
    model: Option<String>,
    firmware: Option<String>,
    /// The entry of `WAN` that works here, if any.
    wan: Option<usize>,
    /// When the last reading was complete.
    read_at: Instant,
}

pub struct Zte {
    gateway: Ipv4Addr,
    ports: (u16, u16),
    username: String,
    password: Secret,
    pinned: Option<String>,
    session: Option<Session>,
    /// Not before this moment, and why.
    wait: Option<(Instant, String)>,
}

impl Zte {
    pub fn new(gateway: Ipv4Addr, ports: (u16, u16), login: Login) -> Result<Zte, RouterError> {
        let RouterCredentials::Zte { username, password } = login.credentials else {
            return Err(RouterError::NeedsLogin);
        };
        Ok(Zte {
            gateway,
            ports,
            username,
            password,
            pinned: login.host_key,
            session: None,
            wait: None,
        })
    }

    fn later(&mut self, wait: Duration, why: String) -> RouterError {
        self.wait = Some((Instant::now() + wait, why.clone()));
        RouterError::Later(why)
    }

    /// Opens the start page, encrypted where the router can.
    async fn open(&self) -> Result<Visit, RouterError> {
        let visit = |endpoint| Visit {
            client: Client::new(endpoint),
            cookies: BTreeMap::new(),
            token: String::new(),
        };
        let (tls, plain) = self.ports;
        let mut v = visit(Endpoint::tls(
            (self.gateway, tls).into(),
            self.pinned.clone(),
        ));
        match v.send(http::get("/")?).await {
            // A page that was encrypted once is never opened without.
            Err(RouterError::Closed(_)) if self.pinned.is_none() => {
                v = visit(Endpoint::plain((self.gateway, plain).into()));
                v.send(http::get("/")?).await?;
            }
            r => drop(r?),
        }
        Ok(v)
    }

    async fn sign_in(&mut self) -> Result<Visit, RouterError> {
        let mut v = self.open().await?;
        let before =
            login_reply(&v.get("loginData", "login_entry").await?).ok_or_else(unexpected)?;
        v.token = before.token.ok_or_else(unexpected)?;
        if before.locked_secs > 0 {
            return Err(self.later(
                Duration::from_secs(before.locked_secs).min(STAY_AWAY),
                "The router has locked its login for a moment. Lanhawk tries again by itself."
                    .into(),
            ));
        }
        let salt = closed_elements(&v.get("loginData", "login_token").await?)
            .and_then(|mut all| all.pop())
            .map(|(_, text)| text)
            .filter(|t| !t.is_empty())
            .ok_or_else(unexpected)?;
        let password = hex(Sha256::digest(format!("{}{salt}", self.password.0)));
        let fields = [
            ("Password", password.as_str()),
            ("Username", &self.username),
            ("action", "login"),
        ];
        let after = login_reply(&v.form("login_entry", &fields).await?).ok_or_else(unexpected)?;
        if !after.accepted {
            return Err(after
                .message
                .map_or(RouterError::AuthFailed, RouterError::Refused));
        }
        v.token = after.token.unwrap_or_default();
        let home = v.send(http::get("/")?).await?;
        v.token = page_token(&home.body).unwrap_or(v.token);
        Ok(v)
    }

    async fn start(&mut self) -> Result<Session, RouterError> {
        let visit = self.sign_in().await?;
        // Kept from the first good login on.
        self.pinned = visit.client.pinned();
        let mut s = Session {
            visit,
            model: None,
            firmware: None,
            wan: None,
            read_at: Instant::now(),
        };
        let about = s
            .visit
            .data(Some("statusMgr"), "devmgr_statusmgr_lua.lua")
            .await?;
        if let Answer::Rows(rows) = about {
            let text = |name: &str| rows.iter().find_map(|r| clean_name(r.get(name)?));
            s.model = text("ModelName").map(|m| format!("ZTE {m}"));
            s.firmware = text("SoftwareVer");
        }
        for (i, (view, tag)) in WAN.iter().enumerate() {
            if let Answer::Rows(rows) = s.visit.data(Some(view), tag).await?
                && internet(&rows).is_some()
            {
                s.wan = Some(i);
                break;
            }
        }
        Ok(s)
    }

    async fn read(&mut self, s: &mut Session) -> Result<RouterReading, RouterError> {
        let mut rows = Vec::new();
        let mut found = false;
        for (view, tag) in [
            (Some("localNetStatus"), "accessdev_landevs_lua.lua"),
            (None, "accessdev_ssiddev_lua.lua"),
        ] {
            match s.visit.data(view, tag).await? {
                Answer::Rows(r) => {
                    rows.extend(r);
                    found = true;
                }
                Answer::Missing => {}
                Answer::SignedOut => {
                    return Err(self.later(
                        STAY_AWAY,
                        "The router ended Lanhawk's visit, probably because somebody else \
                         signed in to its page. Lanhawk tries again in 15 minutes."
                            .into(),
                    ));
                }
            }
        }
        let mut r = RouterReading {
            model: s.model.clone(),
            firmware: s.firmware.clone(),
            clients: found.then(|| clients(&rows)),
            ..RouterReading::default()
        };
        if let Some((view, tag)) = s.wan.map(|i| WAN[i])
            && let Answer::Rows(rows) = s.visit.data(Some(view), tag).await?
            && let Some((ip, wan)) = internet(&rows)
        {
            r.external_ip = Some(ip.into());
            r.wan = wan;
        }
        Ok(r)
    }
}

#[async_trait]
impl RouterAdapter for Zte {
    fn kind(&self) -> AdapterKind {
        AdapterKind::Zte
    }

    fn host_key(&self) -> Option<String> {
        self.pinned.clone()
    }

    async fn poll(&mut self) -> Result<RouterReading, RouterError> {
        if let Some((until, why)) = &self.wait {
            if Instant::now() < *until {
                return Err(RouterError::Later(why.clone()));
            }
            self.wait = None;
        }
        let kept = self.session.take();
        let mut s = match kept.filter(|s| s.read_at.elapsed() < MAX_PAUSE) {
            Some(s) => s,
            None => self.start().await?,
        };
        // On any failure the session is dropped and the next poll signs in.
        let r = self.read(&mut s).await?;
        s.read_at = Instant::now();
        self.session = Some(s);
        Ok(r)
    }

    async fn close(&mut self) {
        if let Some(mut s) = self.session.take() {
            // The router ends the visit by itself if this fails.
            let _ = s.visit.form("logout_entry", &[("IF_LogOff", "1")]).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{self, OTHER, Pem, ROUTER};
    use proptest::prelude::*;
    use std::sync::{Arc, Mutex};

    const GW: Ipv4Addr = Ipv4Addr::LOCALHOST;

    fn list(object: &str, instances: &[&[(&str, &str)]]) -> String {
        let rows: String = instances
            .iter()
            .map(|r| {
                let pairs: String = r
                    .iter()
                    .map(|(n, v)| format!("<ParaName>{n}</ParaName><ParaValue>{v}</ParaValue>"))
                    .collect();
                format!("<Instance>{pairs}</Instance>")
            })
            .collect();
        format!(
            "<ajax_response_xml_root><IF_ERRORPARAM>SUCC</IF_ERRORPARAM><IF_ERRORTYPE>SUCC</IF_ERRORTYPE>\
             <IF_ERRORSTR>SUCC</IF_ERRORSTR><IF_ERRORID>0</IF_ERRORID><{object}>{rows}</{object}>\
             </ajax_response_xml_root>"
        )
    }

    /// The router's side: what it was asked, and whether the visit goes on.
    #[derive(Default)]
    struct Router {
        log: Vec<String>,
        signed_in: bool,
        evicted: bool,
        locked_secs: u64,
    }

    fn page(state: Arc<Mutex<Router>>) -> impl Fn(&str) -> String {
        move |req| {
            let mut r = state.lock().unwrap();
            let line = req.lines().next().unwrap();
            let path = line.split(' ').nth(1).unwrap().to_owned();
            r.log.push(path.clone());
            let cookie = req.contains("cookie: SID=abc");
            let query = |tag: &str| path.contains(&format!("_tag={tag}"));
            if path == "/" {
                let token = if r.signed_in { r"\x37\x37" } else { "" };
                let body = format!("<html><script>var _sessionTmpToken = \"{token}\";</script>");
                return format!(
                    "HTTP/1.1 200 OK\r\nSet-Cookie: SID=abc; PATH=/; HttpOnly\r\n\
                     Content-Length: {}\r\n\r\n{body}",
                    body.len()
                );
            }
            assert!(cookie, "{req}");
            if query("login_token") {
                return fake::ok("<ajax_response_xml_root>12345678</ajax_response_xml_root>");
            }
            if query("login_entry") && line.starts_with("GET") {
                let locked = r.locked_secs;
                return fake::ok(&format!(
                    r#"{{"lockingTime":{locked},"loginErrMsg":"","promptMsg":"","sess_token":"55"}}"#
                ));
            }
            if query("login_entry") {
                // sha256("test only" + "12345678")
                let hash = hex(Sha256::digest("test only12345678"));
                let form =
                    format!("Password={hash}&Username=home+user&action=login&_sessionTOKEN=55");
                r.signed_in = req.ends_with(&form);
                return fake::ok(if r.signed_in {
                    r#"{"sess_token":"66","login_need_refresh":true}"#
                } else {
                    r#"{"lockingTime":0,"loginErrMsg":"User information is error.","promptMsg":"","sess_token":"66"}"#
                });
            }
            if query("logout_entry") {
                assert!(req.ends_with("IF_LogOff=1&_sessionTOKEN=77"), "{req}");
                r.signed_in = false;
                return fake::ok(r#"{"need_refresh":true}"#);
            }
            if !r.signed_in || r.evicted {
                return fake::ok(
                    "<ajax_response_xml_root><IF_ERRORSTR>SessionTimeout</IF_ERRORSTR></ajax_response_xml_root>",
                );
            }
            fake::ok(&if query("accessdev_landevs_lua.lua") {
                list(
                    "OBJ_ACCESSDEV_ID",
                    &[&[
                        ("_InstID", "DEV.1"),
                        ("HostName", "nas &amp; more"),
                        ("MACAddress", "a8:a1:59:10:20:30"),
                        ("IPAddress", "192.168.1.20"),
                    ]],
                )
            } else if query("accessdev_ssiddev_lua.lua") {
                list(
                    "OBJ_ACCESSDEV_ID",
                    &[&[
                        ("HostName", ""),
                        ("MACAddress", "da:00:00:00:00:07"),
                        ("IPAddress", "192.168.1.9"),
                        ("Active", "0"),
                    ]],
                )
            } else if query("devmgr_statusmgr_lua.lua") {
                list(
                    "OBJ_DEVINFO_ID",
                    &[&[("ModelName", "H188A"), ("SoftwareVer", "V6.0.10")]],
                )
            } else if query("wan_internetstatus_lua.lua&TypeUplink=1") {
                // The DSL page of a router connected over Ethernet.
                list(
                    "ID_WAN_COMFIG",
                    &[&[("IPAddress", "0.0.0.0"), ("ConnStatus", "Disconnected")]],
                )
            } else if query("wan_internetstatus_lua.lua&TypeUplink=2") {
                list(
                    "ID_WAN_COMFIG",
                    &[
                        &[("IPAddress", "0.0.0.0"), ("ConnStatus", "Disconnected")],
                        &[
                            ("IPAddress", "100.64.3.4"),
                            ("ConnStatus", "Connected"),
                            ("RxBytes", "900"),
                            ("TxBytes", "80"),
                            ("UpTime", "7"),
                        ],
                    ],
                )
            } else {
                "<html>no such page".into()
            })
        }
    }

    async fn start(tls: Option<Pem>) -> (u16, Arc<Mutex<Router>>) {
        let state = Arc::new(Mutex::new(Router::default()));
        (fake::serve(tls, page(state.clone())).await, state)
    }

    fn login(password: &str, host_key: Option<String>) -> Login {
        Login {
            credentials: RouterCredentials::Zte {
                username: "home user".into(),
                password: Secret(password.into()),
            },
            ssh_key: None,
            host_key,
        }
    }

    fn asked(state: &Mutex<Router>, tag: &str) -> usize {
        let log = &state.lock().unwrap().log;
        log.iter().filter(|p| p.contains(tag)).count()
    }

    #[tokio::test]
    async fn reads_devices_and_the_internet_connection() {
        let (port, state) = start(Some(ROUTER)).await;
        let mut z = Zte::new(GW, (port, 1), login("test only", None)).unwrap();
        for _ in 0..2 {
            let r = z.poll().await.unwrap();
            let c = r.clients.unwrap();
            assert_eq!(c.len(), 2);
            assert_eq!(c[0].name.as_deref(), Some("nas & more"));
            assert_eq!(c[0].ip, Some(Ipv4Addr::new(192, 168, 1, 20)));
            assert_eq!((c[0].online, c[1].online), (true, false));
            assert_eq!(r.model.as_deref(), Some("ZTE H188A"));
            assert_eq!(r.firmware.as_deref(), Some("V6.0.10"));
            assert_eq!(r.external_ip, Some([100, 64, 3, 4].into()));
            let wan = r.wan.unwrap();
            assert_eq!((wan.rx, wan.tx, wan.uptime_secs), (900, 80, Some(7)));
        }
        assert!(z.host_key().is_some());
        assert_eq!(asked(&state, "login_token"), 1, "one login for both polls");

        z.close().await;
        assert!(!state.lock().unwrap().signed_in);
    }

    #[tokio::test]
    async fn a_refused_login_repeats_the_routers_words() {
        let (port, _) = start(Some(ROUTER)).await;
        let mut z = Zte::new(GW, (port, 1), login("wrong", None)).unwrap();
        let e = z.poll().await.unwrap_err();
        assert_eq!(e, RouterError::Refused("User information is error.".into()));
        assert!(e.is_permanent());
    }

    #[tokio::test]
    async fn a_locked_login_is_left_alone() {
        for locked_secs in [60, u64::MAX] {
            let (port, state) = start(Some(ROUTER)).await;
            state.lock().unwrap().locked_secs = locked_secs;
            let mut z = Zte::new(GW, (port, 1), login("test only", None)).unwrap();
            for _ in 0..3 {
                let e = z.poll().await.unwrap_err();
                assert!(matches!(&e, RouterError::Later(_)) && !e.is_permanent());
            }
            assert_eq!(asked(&state, "login_entry"), 1);
        }
    }

    #[tokio::test]
    async fn after_a_long_pause_it_signs_in_again_at_once() {
        let (port, state) = start(Some(ROUTER)).await;
        let mut z = Zte::new(GW, (port, 1), login("test only", None)).unwrap();
        z.poll().await.unwrap();
        // This PC slept, and the router ended the visit by itself.
        state.lock().unwrap().signed_in = false;
        z.session.as_mut().unwrap().read_at -= MAX_PAUSE;
        assert!(z.poll().await.unwrap().clients.is_some());
    }

    #[tokio::test]
    async fn another_visitor_is_not_thrown_out() {
        let (port, state) = start(Some(ROUTER)).await;
        let mut z = Zte::new(GW, (port, 1), login("test only", None)).unwrap();
        z.poll().await.unwrap();
        state.lock().unwrap().evicted = true;
        assert!(matches!(z.poll().await, Err(RouterError::Later(_))));
        state.lock().unwrap().evicted = false;
        assert!(matches!(z.poll().await, Err(RouterError::Later(_))));
        assert_eq!(asked(&state, "login_token"), 1);
        // Later on it signs in again.
        z.wait = Some((Instant::now(), String::new()));
        assert!(z.poll().await.is_ok());
    }

    #[tokio::test]
    async fn plain_page_only_where_there_never_was_an_encrypted_one() {
        let (plain, state) = start(None).await;
        let (_taken, closed) = fake::closed_port();
        let ports = (closed, plain);
        let mut z = Zte::new(GW, ports, login("test only", None)).unwrap();
        assert!(z.poll().await.unwrap().clients.is_some());
        assert_eq!(z.host_key(), None);

        let before = state.lock().unwrap().log.len();
        let mut z = Zte::new(GW, ports, login("test only", Some("tls-sha256:0".into()))).unwrap();
        assert_eq!(z.poll().await, Err(RouterError::Closed(ports.0)));
        assert_eq!(state.lock().unwrap().log.len(), before);
    }

    #[tokio::test]
    async fn another_router_never_gets_the_login() {
        let (port, _) = start(Some(ROUTER)).await;
        let mut z = Zte::new(GW, (port, 1), login("test only", None)).unwrap();
        z.poll().await.unwrap();
        let (other, state) = start(Some(OTHER)).await;
        let mut z = Zte::new(GW, (other, 1), login("test only", z.host_key())).unwrap();
        assert_eq!(z.poll().await, Err(RouterError::HostKeyChanged));
        assert!(state.lock().unwrap().log.is_empty());
    }

    #[tokio::test]
    async fn cookies_are_updated_but_limited_in_number() {
        let port = fake::serve(None, |req| {
            let value = u8::from(req.contains("cookie:"));
            let all: String = (0..=MAX_COOKIES)
                .map(|n| format!("Set-Cookie: c{n:02}={value}; PATH=/\r\n"))
                .collect();
            format!("HTTP/1.1 200 OK\r\n{all}Content-Length: 0\r\n\r\n")
        })
        .await;
        let mut v = Visit {
            client: Client::new(Endpoint::plain((GW, port).into())),
            cookies: BTreeMap::new(),
            token: String::new(),
        };
        for value in ["0", "1"] {
            v.send(http::get("/").unwrap()).await.unwrap();
            assert_eq!(v.cookies.len(), MAX_COOKIES);
            assert!(v.cookies.values().all(|c| c == value), "{:?}", v.cookies);
        }
    }

    #[test]
    fn answers_tell_a_list_from_a_missing_page() {
        let said = |text: &str| {
            answer(&format!(
                "<r><IF_ERRORSTR>{text}</IF_ERRORSTR><Instance/></r>"
            ))
        };
        assert_eq!(said("SUCC"), Answer::Rows(vec![Row::new()]));
        assert_eq!(said("SessionTimeout"), Answer::SignedOut);
        assert_eq!(said("NoRight"), Answer::Missing);
        assert_eq!(answer("<html>no such page"), Answer::Missing);
    }

    #[test]
    fn rows_are_limited_in_number() {
        let xml = format!("<r>{}</r>", "<Instance/>".repeat(MAX_ROWS + 1));
        let Answer::Rows(rows) = answer(&xml) else {
            panic!("no rows")
        };
        assert_eq!(rows.len(), MAX_ROWS);
    }

    #[test]
    fn a_group_address_is_no_device() {
        let row = |mac: &str| Row::from([("MACAddress".into(), mac.into())]);
        let all = clients(&[row("ff:ff:ff:ff:ff:ff"), row("a8:a1:59:10:20:30")]);
        assert_eq!(all.len(), 1);
    }

    #[test]
    fn the_internet_connection_is_up_and_has_an_address() {
        for (status, ip, up) in [
            ("Connected", "203.0.113.7", true),
            ("Connected", "0.0.0.0", false),
            ("Disconnected", "203.0.113.7", false),
        ] {
            let row = Row::from([
                ("ConnStatus".into(), status.into()),
                ("IPAddress".into(), ip.into()),
            ]);
            assert_eq!(internet(&[row]).is_some(), up, "{status} {ip}");
        }
    }

    #[test]
    fn signed_in_is_what_the_page_takes_for_true() {
        for (value, accepted) in [
            ("true", true),
            ("false", false),
            ("1", true),
            ("0", false),
            ("\"1\"", true),
            ("\"\"", false),
            ("null", false),
        ] {
            let json = format!(r#"{{"login_need_refresh":{value}}}"#);
            assert_eq!(login_reply(&json).unwrap().accepted, accepted, "{value}");
        }
    }

    #[test]
    fn page_token_with_and_without_escapes() {
        let page = |t: &str| format!("var _sessionTmpToken = \"{t}\";");
        assert_eq!(page_token(&page(r"\x34\x32a")).as_deref(), Some("42a"));
        assert_eq!(page_token(&page("42")).as_deref(), Some("42"));
        assert_eq!(page_token(&page("")), None);
        assert_eq!(page_token(&page(r"\x3")), None);
    }

    #[test]
    fn login_page_is_recognized() {
        assert!(is_login_page(
            r#"{"lockingTime":0,"loginErrMsg":"","promptMsg":"","sess_token":"5"}"#
        ));
        assert!(!is_login_page("{}"));
        assert!(!is_login_page("<html>"));
    }

    proptest! {
        #[test]
        fn never_panics(s in "(</?(Instance|ParaName|ParaValue|IF_ERRORSTR)>|[a-f0-9:.\"\\\\x]{0,6}){0,60}") {
            if let Answer::Rows(rows) = answer(&s) {
                let _ = (clients(&rows), internet(&rows));
            }
            let _ = (login_reply(&s), page_token(&format!("_sessionTmpToken = \"{s}\"")));
        }
    }
}
