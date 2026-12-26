//! FRITZ!Box over TR-064: every known device with the name the user gave it,
//! plus model, firmware and port forwards when the login may read settings.
//! Totals, the external address and uptime come from UPnP beside it.
//!
//! The login only ever travels over the encrypted port, which the box itself
//! names without a login.

use crate::digest::Login as Digest;
use crate::http::{self, Client, Reply};
use crate::igd::FORWARDS_EVERY;
use crate::net::Endpoint;
use crate::soap::{self, CallError, Caller, Description, Fields, Service, field, number};
use crate::xml::closed_elements;
use crate::{Login, RouterAdapter, RouterError, RouterReading};
use async_trait::async_trait;
use hyper::Request;
use hyper::header::WWW_AUTHENTICATE;
use lanhawk_core::{AdapterKind, Mac, PortForward, RouterClient, RouterCredentials, Secret};
use lanhawk_scan::identity::clean_name;
use std::net::Ipv4Addr;
use tokio::time::Instant;
use url::Url;

pub const PORT: u16 = 49000;
/// A list of a few hundred devices, each with some forty values.
const MAX_LIST: usize = 2 * 1024 * 1024;
const MAX_DEVICES: usize = 4096;
/// The user name of a box that only has a password.
const DEFAULT_USER: &str = "dslf-config";

const INFO: &str = "urn:dslforum-org:service:DeviceInfo:";
const HOSTS: &str = "urn:dslforum-org:service:Hosts:";
const CONNECTIONS: [&str; 2] = [
    "urn:dslforum-org:service:WANPPPConnection:",
    "urn:dslforum-org:service:WANIPConnection:",
];
/// The user is known but may not do this.
const NOT_AUTHORIZED: u16 = 606;

/// The box's TR-064 description, readable without a login. `None` when this is
/// no FRITZ!Box, or "Allow access for applications" is off.
pub async fn describe(gw: Ipv4Addr, port: u16) -> Result<Option<Description>, RouterError> {
    let mut client = Client::new(Endpoint::plain((gw, port).into()));
    let reply = client
        .send(http::get("/tr64desc.xml")?, soap::MAX_XML)
        .await?;
    let location = Url::parse(&format!("http://{gw}:{port}/tr64desc.xml"))
        .map_err(|e| RouterError::Protocol(e.to_string()))?;
    Ok(Some(&reply)
        .filter(|r| r.status.is_success())
        .and_then(|r| soap::description(&r.body, &location, gw))
        .filter(|d| d.services(HOSTS).next().is_some()))
}

/// The box after a login, or before one is asked for.
#[derive(Debug)]
struct Session {
    client: Client,
    login: Digest,
    about: Description,
    /// False once the box said that this user may not read settings.
    settings: bool,
    forwards: Option<(Instant, Option<Vec<PortForward>>)>,
}

impl Session {
    /// Sends a request, answering the box's challenge once. A second refusal
    /// means a wrong login.
    async fn send(&mut self, req: Request<String>, max: usize) -> Result<Reply, RouterError> {
        let mut signed = req.clone();
        self.login.sign(&mut signed)?;
        let reply = self.client.send(signed, max).await?;
        if reply.status.as_u16() != 401 {
            return Ok(reply);
        }
        if !self
            .login
            .challenged(reply.header(WWW_AUTHENTICATE.as_str()))
        {
            return Err(RouterError::Protocol("unknown kind of login".into()));
        }
        let mut signed = req;
        self.login.sign(&mut signed)?;
        let reply = self.client.send(signed, max).await?;
        if reply.status.as_u16() == 401 {
            return Err(RouterError::AuthFailed);
        }
        Ok(reply)
    }

    fn service(&self, kind: &str) -> Option<Service> {
        self.about.services(kind).next().cloned()
    }

    /// Every device the box remembers.
    async fn hosts(&mut self) -> Result<Vec<RouterClient>, RouterError> {
        let hosts = self
            .service(HOSTS)
            .ok_or_else(|| RouterError::Protocol("no list of devices".into()))?;
        let answer = self.call(&hosts, "X_AVM-DE_GetHostListPath", &[]).await;
        let answer = match answer {
            Ok(f) => f,
            Err(CallError::Refused(NOT_AUTHORIZED)) => {
                return Err(RouterError::Forbidden("see the list of devices"));
            }
            Err(e) => return Err(e.into()),
        };
        let path = field(&answer, "NewX_AVM-DE_HostListPath")
            .filter(|p| p.starts_with('/'))
            .ok_or_else(|| RouterError::Protocol("no list of devices".into()))?;
        let reply = self.send(http::get(path)?, MAX_LIST).await?;
        parse_hosts(&reply.body)
            .ok_or_else(|| RouterError::Protocol("the list of devices is unreadable".into()))
    }

    /// Model, firmware and port forwards; needs the right to read settings.
    async fn settings(&mut self, r: &mut RouterReading) -> Result<(), RouterError> {
        if let Some(info) = self.service(INFO) {
            match self.call(&info, "GetInfo", &[]).await {
                Ok(f) => {
                    let text = |name| field(&f, name).and_then(clean_name);
                    r.model = text("NewModelName").or(r.model.take());
                    r.firmware = text("NewSoftwareVersion").or(r.firmware.take());
                    r.uptime_secs = number(&f, "NewUpTime");
                }
                Err(CallError::Refused(NOT_AUTHORIZED)) => {
                    self.settings = false;
                    return Ok(());
                }
                Err(CallError::Refused(_)) => {}
                Err(CallError::Failed(e)) => return Err(e),
            }
        }
        if self
            .forwards
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() > FORWARDS_EVERY)
        {
            let mut all: Option<Vec<PortForward>> = None;
            for kind in CONNECTIONS {
                let Some(s) = self.service(kind) else {
                    continue;
                };
                if let Some(list) = soap::port_forwards(self, &s).await? {
                    let all = all.get_or_insert_default();
                    for f in list {
                        if !all.contains(&f) {
                            all.push(f);
                        }
                    }
                }
            }
            self.forwards = Some((Instant::now(), all));
        }
        r.port_forwards = self.forwards.as_ref().and_then(|(_, list)| list.clone());
        Ok(())
    }
}

impl Caller for Session {
    async fn call(
        &mut self,
        s: &Service,
        action: &str,
        args: &[(&str, u32)],
    ) -> Result<Fields, CallError> {
        let reply = self
            .send(soap::request(s, action, args)?, soap::MAX_XML)
            .await?;
        soap::fields(&reply)
    }
}

/// Devices the box does not know a name for are called after their address,
/// which stops being true with the next one.
fn made_up(name: &str) -> bool {
    name.strip_prefix("PC-")
        .is_some_and(|ip| ip.replace('-', ".").parse::<Ipv4Addr>().is_ok())
}

fn parse_hosts(xml: &str) -> Option<Vec<RouterClient>> {
    let mut out = Vec::new();
    let (mut mac, mut ip, mut online) = (None, None, false);
    let (mut host, mut friendly) = (None, None);
    for (name, text) in closed_elements(xml)? {
        match name.as_str() {
            "MACAddress" => mac = text.parse::<Mac>().ok().filter(Mac::is_unicast),
            "IPAddress" => ip = text.parse().ok(),
            "Active" => online = text == "1",
            "HostName" => host = clean_name(&text),
            "X_AVM-DE_FriendlyName" => friendly = clean_name(&text),
            "Item" => {
                let name = friendly.take().or(host.take()).filter(|n| !made_up(n));
                host = None;
                // Devices on a VPN have no MAC.
                if let Some(mac) = mac.take()
                    && out.len() < MAX_DEVICES
                {
                    out.push(RouterClient {
                        mac,
                        ip: ip.take(),
                        name,
                        online,
                    });
                }
                (ip, online) = (None, false);
            }
            _ => {}
        }
    }
    Some(out)
}

#[derive(Debug)]
pub struct FritzBox {
    gateway: Ipv4Addr,
    port: u16,
    username: String,
    password: Secret,
    pinned: Option<String>,
    session: Option<Session>,
}

impl FritzBox {
    pub fn new(gateway: Ipv4Addr, port: u16, login: Login) -> Result<FritzBox, RouterError> {
        let RouterCredentials::Fritzbox { username, password } = login.credentials else {
            return Err(RouterError::NeedsLogin);
        };
        Ok(FritzBox {
            gateway,
            port,
            username: if username.is_empty() {
                DEFAULT_USER.into()
            } else {
                username
            },
            password,
            pinned: login.host_key,
            session: None,
        })
    }

    async fn open(&self) -> Result<Session, RouterError> {
        let about = describe(self.gateway, self.port)
            .await?
            .ok_or(RouterError::Off("Access for applications"))?;
        let info = about
            .services(INFO)
            .next()
            .ok_or_else(|| RouterError::Protocol("no device information".into()))?;
        let mut plain = Client::new(Endpoint::plain((self.gateway, self.port).into()));
        let req = soap::request(info, "GetSecurityPort", &[])?;
        let reply = plain.send(req, soap::MAX_XML).await?;
        let port = soap::fields(&reply)
            .ok()
            .and_then(|f| field(&f, "NewSecurityPort")?.parse().ok())
            .filter(|p| *p != 0)
            .ok_or_else(|| RouterError::Protocol("no encrypted port".into()))?;
        Ok(Session {
            client: Client::new(Endpoint::tls(
                (self.gateway, port).into(),
                self.pinned.clone(),
            )),
            login: Digest::new(self.username.clone(), self.password.clone()),
            about,
            settings: true,
            forwards: None,
        })
    }
}

#[async_trait]
impl RouterAdapter for FritzBox {
    fn kind(&self) -> AdapterKind {
        AdapterKind::Fritzbox
    }

    fn host_key(&self) -> Option<String> {
        self.pinned.clone()
    }

    async fn poll(&mut self) -> Result<RouterReading, RouterError> {
        let mut s = match self.session.take() {
            Some(s) => s,
            None => self.open().await?,
        };
        let mut r = RouterReading {
            clients: Some(s.hosts().await?),
            model: s.about.model.clone(),
            firmware: s.about.firmware.clone(),
            ..RouterReading::default()
        };
        if s.settings {
            s.settings(&mut r).await?;
        }
        self.pinned = s.client.pinned();
        // Dropped after any failure: the box may have restarted.
        self.session = Some(s);
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{self, OTHER, Pem, ROUTER};
    use proptest::prelude::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const DESC: &str = r#"<?xml version="1.0"?><root xmlns="urn:dslforum-org:device-1-0">
<systemVersion><HW>226</HW><Major>154</Major><Display>154.08.02</Display></systemVersion>
<device><deviceType>urn:dslforum-org:device:InternetGatewayDevice:1</deviceType>
<friendlyName>FRITZ!Box 7590</friendlyName><modelName>FRITZ!Box 7590</modelName><serviceList>
<service><serviceType>urn:dslforum-org:service:DeviceInfo:1</serviceType><controlURL>/upnp/control/deviceinfo</controlURL></service>
<service><serviceType>urn:dslforum-org:service:Hosts:1</serviceType><controlURL>/upnp/control/hosts</controlURL></service>
<service><serviceType>urn:dslforum-org:service:WANIPConnection:1</serviceType><controlURL>/upnp/control/wanipconnection1</controlURL></service>
<service><serviceType>urn:dslforum-org:service:WANPPPConnection:1</serviceType><controlURL>/upnp/control/wanpppconn1</controlURL></service>
</serviceList></device></root>"#;

    /// Shape and tags from the vendor's "Hosts" document, chapter 4.1.
    const LIST: &str = "<List>\
        <Item><Index>1</Index><IPAddress>192.168.178.24</IPAddress><MACAddress>28:B3:66:30:08:87</MACAddress>\
        <Active>0</Active><HostName>PC-192-168-178-24</HostName><InterfaceType/>\
        <X_AVM-DE_FriendlyName>PC-192-168-178-24</X_AVM-DE_FriendlyName></Item>\
        <Item><Index>2</Index><IPAddress>192.168.178.30</IPAddress><MACAddress>A8:A1:59:10:20:30</MACAddress>\
        <Active>1</Active><HostName>nas-1</HostName><InterfaceType>Ethernet</InterfaceType>\
        <X_AVM-DE_FriendlyName>Family NAS</X_AVM-DE_FriendlyName></Item>\
        <Item><Index>3</Index><IPAddress>192.168.178.201</IPAddress><MACAddress/>\
        <Active>1</Active><HostName>vpn phone</HostName></Item></List>";

    #[test]
    fn host_list() {
        let hosts = parse_hosts(LIST).unwrap();
        assert_eq!(hosts.len(), 2);
        // A made-up name is worse than none.
        assert_eq!((hosts[0].name.as_deref(), hosts[0].online), (None, false));
        assert_eq!(hosts[1].name.as_deref(), Some("Family NAS"));
        assert_eq!(hosts[1].ip, Some(Ipv4Addr::new(192, 168, 178, 30)));
        assert!(hosts[1].online);
    }

    #[test]
    fn host_list_is_limited_in_length() {
        let item = "<Item><MACAddress>28:B3:66:30:08:87</MACAddress></Item>";
        let xml = format!("<List>{}</List>", item.repeat(MAX_DEVICES + 1));
        assert_eq!(parse_hosts(&xml).unwrap().len(), MAX_DEVICES);
    }

    /// Which rights the test user has.
    #[derive(Clone, Copy, PartialEq)]
    enum User {
        Full,
        AppsOnly,
        Nobody,
    }

    /// The encrypted side of a box: challenges first, then checks the login.
    fn encrypted(user: User, logins: Arc<AtomicUsize>) -> impl Fn(&str) -> String {
        move |req| {
            let soap = |fields: &str| fake::ok(&format!("<e><r>{fields}</r></e>"));
            let refusal = |code: u16| {
                let body = format!("<e><errorCode>{code}</errorCode></e>");
                format!(
                    "HTTP/1.1 500 Error\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
            };
            if req.starts_with("GET /devicehostlist.lua?sid=1 ") {
                return fake::ok(LIST);
            }
            let signed = req.contains("authorization: Digest username=\"lan\\\"hawk\"");
            if !signed || user == User::Nobody {
                logins.fetch_add(usize::from(signed), Ordering::SeqCst);
                return "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Digest \
                        realm=\"HTTPS Access\",nonce=\"F758BE72FB999CEA\",algorithm=MD5,qop=\"auth\"\r\n\
                        Content-Length: 0\r\n\r\n"
                    .into();
            }
            let action = |name: &str| req.contains(&format!("#{name}\""));
            if action("X_AVM-DE_GetHostListPath") {
                soap(
                    "<NewX_AVM-DE_HostListPath>/devicehostlist.lua?sid=1</NewX_AVM-DE_HostListPath>",
                )
            } else if user == User::AppsOnly {
                refusal(606)
            } else if action("GetInfo") {
                soap(
                    "<NewModelName>FRITZ!Box 7590 AX</NewModelName>\
                     <NewSoftwareVersion>259.08.20</NewSoftwareVersion><NewUpTime>77</NewUpTime>",
                )
            } else if action("GetGenericPortMappingEntry") && req.contains("Index>0<") {
                soap(
                    "<NewExternalPort>443</NewExternalPort><NewProtocol>TCP</NewProtocol>\
                     <NewInternalPort>443</NewInternalPort><NewInternalClient>192.168.178.30</NewInternalClient>\
                     <NewEnabled>1</NewEnabled><NewPortMappingDescription>HTTPS</NewPortMappingDescription>",
                )
            } else {
                refusal(713)
            }
        }
    }

    async fn start(user: User, key: Pem) -> (u16, Arc<AtomicUsize>) {
        let logins = Arc::new(AtomicUsize::new(0));
        let secure = fake::serve(Some(key), encrypted(user, logins.clone())).await;
        (open_side(secure).await, logins)
    }

    /// The open side: description and encrypted port. Nothing else may be
    /// asked there, least of all with a login.
    async fn open_side(secure: u16) -> u16 {
        fake::serve(None, move |req| {
            assert!(!req.to_ascii_lowercase().contains("authorization"), "{req}");
            if req.starts_with("GET /tr64desc.xml ") {
                fake::ok(DESC)
            } else {
                assert!(req.contains("#GetSecurityPort\""), "{req}");
                fake::ok(&format!(
                    "<e><NewSecurityPort>{secure}</NewSecurityPort></e>"
                ))
            }
        })
        .await
    }

    fn fritzbox(port: u16, host_key: Option<String>) -> FritzBox {
        let login = Login {
            credentials: RouterCredentials::Fritzbox {
                username: "lan\"hawk".into(),
                password: Secret("test-only".into()),
            },
            ssh_key: None,
            host_key,
        };
        FritzBox::new(Ipv4Addr::LOCALHOST, port, login).unwrap()
    }

    #[tokio::test]
    async fn full_user_reads_devices_settings_and_ports() {
        let (port, _) = start(User::Full, ROUTER).await;
        let mut b = fritzbox(port, None);
        for _ in 0..2 {
            let r = b.poll().await.unwrap();
            assert_eq!(r.clients.unwrap().len(), 2);
            assert_eq!(r.model.as_deref(), Some("FRITZ!Box 7590 AX"));
            assert_eq!(r.firmware.as_deref(), Some("259.08.20"));
            assert_eq!(r.uptime_secs, Some(77));
            let ports = r.port_forwards.unwrap();
            assert_eq!(ports.len(), 1, "both connections list the same port");
            assert_eq!(ports[0].external, (443, 443));
        }
        assert!(b.host_key().is_some());
    }

    #[tokio::test]
    async fn the_device_list_must_be_on_the_box_itself() {
        let full = encrypted(User::Full, Arc::default());
        let secure = fake::serve(Some(ROUTER), move |req| {
            if req.contains("authorization") && req.contains("#X_AVM-DE_GetHostListPath\"") {
                fake::ok(
                    "<e><NewX_AVM-DE_HostListPath>http://192.168.1.66/list\
                     </NewX_AVM-DE_HostListPath></e>",
                )
            } else {
                full(req)
            }
        })
        .await;
        let r = fritzbox(open_side(secure).await, None).poll().await;
        assert_eq!(r, Err(RouterError::Protocol("no list of devices".into())));
    }

    #[tokio::test]
    async fn a_user_without_settings_rights_still_lists_devices() {
        let (port, _) = start(User::AppsOnly, ROUTER).await;
        let mut b = fritzbox(port, None);
        let r = b.poll().await.unwrap();
        assert_eq!(r.clients.unwrap().len(), 2);
        // From the public description.
        assert_eq!(r.model.as_deref(), Some("FRITZ!Box 7590"));
        assert_eq!(r.firmware.as_deref(), Some("154.08.02"));
        assert_eq!((r.uptime_secs, r.port_forwards), (None, None));
    }

    #[tokio::test]
    async fn wrong_password_is_tried_once() {
        let (port, logins) = start(User::Nobody, ROUTER).await;
        let r = fritzbox(port, None).poll().await;
        assert_eq!(r, Err(RouterError::AuthFailed));
        assert_eq!(logins.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn another_box_never_gets_the_login() {
        let (port, _) = start(User::Full, ROUTER).await;
        let mut b = fritzbox(port, None);
        b.poll().await.unwrap();
        let (other, logins) = start(User::Nobody, OTHER).await;
        let r = fritzbox(other, b.host_key()).poll().await;
        assert_eq!(r, Err(RouterError::HostKeyChanged));
        assert_eq!(logins.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn access_for_applications_turned_off() {
        let port = fake::serve(None, |_| fake::status("404 Not Found")).await;
        let r = fritzbox(port, None).poll().await;
        assert_eq!(r, Err(RouterError::Off("Access for applications")));
    }

    #[tokio::test]
    async fn without_an_encrypted_port_there_is_no_login() {
        let port = fake::serve(None, |req| {
            if req.starts_with("GET ") {
                fake::ok(DESC)
            } else {
                fake::ok("<e><NewSecurityPort>0</NewSecurityPort></e>")
            }
        })
        .await;
        let r = fritzbox(port, None).poll().await;
        assert_eq!(r, Err(RouterError::Protocol("no encrypted port".into())));
    }

    #[test]
    fn a_box_with_only_a_password_uses_the_default_user() {
        let login = Login {
            credentials: RouterCredentials::Fritzbox {
                username: String::new(),
                password: Secret("x".into()),
            },
            ssh_key: None,
            host_key: None,
        };
        let b = FritzBox::new(Ipv4Addr::LOCALHOST, 1, login).unwrap();
        assert_eq!(b.username, "dslf-config");
    }

    proptest! {
        #[test]
        fn host_list_never_panics(s in "(</?(Item|MACAddress|Active|HostName)>|[a-f0-9:]{0,6}){0,60}") {
            let _ = parse_hosts(&s);
        }
    }
}
