//! UPnP Internet Gateway Device: internet byte totals, the external address
//! and the ports passed on. Needs no login, so it also completes what other
//! adapters read. IGD has no per-client data.

use crate::http::{self, Client};
use crate::net::Endpoint;
use crate::soap::{
    self, CallError, Caller, Description, Fields, Service, field, number, on_gateway,
};
use crate::{RouterAdapter, RouterError, RouterReading};
use async_trait::async_trait;
use lanhawk_core::{AdapterKind, PORT_FORWARDS_MAX, PortForward, WanCounters};
use lanhawk_scan::ssdp::parse_ssdp;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::time::{Instant, timeout, timeout_at};
use url::Url;

const SSDP_PORT: u16 = 1900;
const SSDP_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const SEARCH_FOR: Duration = Duration::from_millis(2500);
const WAN_COMMON: &str = "urn:schemas-upnp-org:service:WANCommonInterfaceConfig:";
const WAN_CONNECTIONS: [&str; 2] = [
    "urn:schemas-upnp-org:service:WANIPConnection:",
    "urn:schemas-upnp-org:service:WANPPPConnection:",
];
/// Listing ports costs one request each.
pub const FORWARDS_EVERY: Duration = Duration::from_secs(600);

/// The description's address in an answer to the search, if the gateway itself
/// sent it and keeps the description.
fn announced(answer: &[u8], from: IpAddr, gw: Ipv4Addr) -> Option<Url> {
    if from != gw {
        return None;
    }
    let url = Url::parse(&parse_ssdp(answer)?.location?).ok()?;
    on_gateway(&url, gw).then_some(url)
}

/// Description URLs announced by the gateway itself.
async fn search(gw: Ipv4Addr) -> std::io::Result<Vec<Url>> {
    // The local address on the gateway's network, so the multicast leaves
    // through the right adapter.
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    probe.connect((gw, SSDP_PORT)).await?;
    let socket = UdpSocket::bind((probe.local_addr()?.ip(), 0)).await?;
    for version in 1..=2 {
        let msg = format!(
            "M-SEARCH * HTTP/1.1\r\nHOST: {SSDP_GROUP}:{SSDP_PORT}\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\n\
             ST: urn:schemas-upnp-org:device:InternetGatewayDevice:{version}\r\n\r\n"
        );
        let _ = socket
            .send_to(msg.as_bytes(), (SSDP_GROUP, SSDP_PORT))
            .await;
        let _ = socket.send_to(msg.as_bytes(), (gw, SSDP_PORT)).await;
    }
    let deadline = Instant::now() + SEARCH_FOR;
    let mut buf = vec![0u8; 8 * 1024];
    let mut urls: Vec<Url> = Vec::new();
    while let Ok(r) = timeout_at(deadline, socket.recv_from(&mut buf)).await {
        // Windows reports an ICMP "port unreachable" as a receive error.
        let Ok((n, from)) = r else { continue };
        if let Some(url) = announced(&buf[..n], from.ip(), gw)
            && !urls.contains(&url)
        {
            urls.push(url);
            // Two versions of one device are the usual maximum.
            if urls.len() == 4 {
                break;
            }
        }
    }
    Ok(urls)
}

async fn describe(url: &Url, gw: Ipv4Addr) -> Option<Description> {
    let port = url.port_or_known_default()?;
    let mut client = Client::new(Endpoint::plain((gw, port).into()));
    let query = url.query().map(|q| format!("?{q}")).unwrap_or_default();
    let req = http::get(&format!("{}{query}", url.path())).ok()?;
    let reply = client.send(req, soap::MAX_XML).await.ok()?;
    if !reply.status.is_success() {
        return None;
    }
    let d = soap::description(&reply.body, url, gw)?;
    let known = |s: &Service| {
        s.kind.starts_with(WAN_COMMON) || WAN_CONNECTIONS.iter().any(|k| s.kind.starts_with(k))
    };
    d.services.iter().any(known).then_some(d)
}

/// The gateway's description, if it has internet services.
pub async fn discover(gw: Ipv4Addr) -> Option<Description> {
    for url in search(gw).await.ok()? {
        if let Some(d) = describe(&url, gw).await {
            return Some(d);
        }
    }
    None
}

/// Calls services on the gateway that need no login.
#[derive(Debug)]
struct Open {
    gateway: Ipv4Addr,
    clients: BTreeMap<u16, Client>,
}

impl Caller for Open {
    async fn call(
        &mut self,
        s: &Service,
        action: &str,
        args: &[(&str, u32)],
    ) -> Result<Fields, CallError> {
        let addr = (self.gateway, s.port).into();
        let client = self
            .clients
            .entry(s.port)
            .or_insert_with(|| Client::new(Endpoint::plain(addr)));
        let reply = client
            .send(soap::request(s, action, args)?, soap::MAX_XML)
            .await?;
        soap::fields(&reply)
    }
}

#[derive(Debug)]
struct Found {
    router: Open,
    model: Option<String>,
    totals: Option<Service>,
    connections: Vec<Service>,
    /// Counters with 64 bits, as a FRITZ!Box has them.
    wide: bool,
    forwards: Option<(Instant, Option<Vec<PortForward>>)>,
}

/// `None` for an answer that is not a usable value.
fn answered<T>(r: Result<T, CallError>) -> Result<Option<T>, RouterError> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(CallError::Refused(_)) => Ok(None),
        Err(CallError::Failed(e)) => Err(e),
    }
}

impl Found {
    fn new(gateway: Ipv4Addr, d: Description) -> Found {
        let connections = WAN_CONNECTIONS
            .iter()
            .flat_map(|k| d.services(k))
            .cloned()
            .collect();
        let totals = d.services(WAN_COMMON).next().cloned();
        Found {
            router: Open {
                gateway,
                clients: BTreeMap::new(),
            },
            totals,
            connections,
            model: d.model,
            wide: true,
            forwards: None,
        }
    }

    async fn value(
        &mut self,
        s: &Service,
        action: &str,
        name: &str,
    ) -> Result<Option<u64>, RouterError> {
        let f = answered(self.router.call(s, action, &[]).await)?;
        Ok(f.and_then(|f| number(&f, name)))
    }

    async fn counters(&mut self) -> Result<Option<(u64, u64)>, RouterError> {
        let Some(s) = self.totals.clone() else {
            return Ok(None);
        };
        if self.wide {
            let f = answered(self.router.call(&s, "GetAddonInfos", &[]).await)?;
            let read = |name| f.as_ref().and_then(|f| number(f, name));
            if let (Some(rx), Some(tx)) = (
                read("NewX_AVM_DE_TotalBytesReceived64"),
                read("NewX_AVM_DE_TotalBytesSent64"),
            ) {
                return Ok(Some((rx, tx)));
            }
            self.wide = false;
        }
        let rx = self
            .value(&s, "GetTotalBytesReceived", "NewTotalBytesReceived")
            .await?;
        let tx = self
            .value(&s, "GetTotalBytesSent", "NewTotalBytesSent")
            .await?;
        // Routers that do not count answer with a constant.
        const STUCK: [u64; 2] = [0, u32::MAX as u64];
        Ok(rx
            .zip(tx)
            .filter(|(rx, tx)| rx != tx || !STUCK.contains(rx)))
    }

    /// The external address, from the first connection that has one. Some
    /// routers list a dozen of them, most unused.
    async fn external_ip(&mut self) -> Result<Option<IpAddr>, RouterError> {
        for i in 0..self.connections.len() {
            let s = self.connections[i].clone();
            let f = answered(self.router.call(&s, "GetExternalIPAddress", &[]).await)?;
            let ip = f
                .as_ref()
                .and_then(|f| field(f, "NewExternalIPAddress"))
                .and_then(|ip| ip.parse::<Ipv4Addr>().ok())
                .filter(|ip| !ip.is_unspecified());
            if let Some(ip) = ip {
                self.connections.swap(0, i);
                return Ok(Some(ip.into()));
            }
        }
        Ok(None)
    }

    async fn read(&mut self) -> Result<RouterReading, RouterError> {
        let totals = self.counters().await?;
        let external_ip = self.external_ip().await?;
        let mut uptime_secs = None;
        if let Some(s) = self.connections.first().cloned() {
            uptime_secs = self.value(&s, "GetStatusInfo", "NewUptime").await?;
            if self
                .forwards
                .as_ref()
                .is_none_or(|(at, _)| at.elapsed() > FORWARDS_EVERY)
            {
                let list = soap::port_forwards(&mut self.router, &s).await?;
                self.forwards = Some((Instant::now(), list));
            }
        }
        Ok(RouterReading {
            model: self.model.clone(),
            external_ip,
            port_forwards: self.forwards.as_ref().and_then(|(_, list)| list.clone()),
            wan: totals.map(|(rx, tx)| WanCounters {
                rx,
                tx,
                uptime_secs,
            }),
            ..RouterReading::default()
        })
    }
}

#[derive(Debug)]
pub struct Igd {
    gateway: Ipv4Addr,
    found: Option<Found>,
}

impl Igd {
    pub fn new(gateway: Ipv4Addr) -> Igd {
        Igd {
            gateway,
            found: None,
        }
    }
}

#[async_trait]
impl RouterAdapter for Igd {
    fn kind(&self) -> AdapterKind {
        AdapterKind::UpnpIgd
    }

    async fn poll(&mut self) -> Result<RouterReading, RouterError> {
        let mut found = match self.found.take() {
            Some(f) => f,
            None => Found::new(
                self.gateway,
                discover(self.gateway)
                    .await
                    .ok_or_else(|| RouterError::Unreachable("no UPnP gateway service".into()))?,
            ),
        };
        let r = found.read().await?;
        if r.wan.is_none() && r.external_ip.is_none() && r.port_forwards.is_none() {
            return Err(RouterError::Protocol("UPnP gives no data".into()));
        }
        // Kept only while it works: the port can change when a router restarts.
        self.found = Some(found);
        Ok(r)
    }
}

/// Another adapter, completed with what UPnP tells.
pub struct WithUpnp {
    main: Box<dyn RouterAdapter>,
    igd: Igd,
    /// Looking for a service that is not there takes seconds.
    retry_at: Instant,
}

/// Below the time one whole poll may take.
const UPNP_FOR: Duration = Duration::from_secs(12);
const RETRY_AFTER: Duration = Duration::from_secs(600);

impl WithUpnp {
    pub fn new(main: Box<dyn RouterAdapter>, gateway: Ipv4Addr) -> WithUpnp {
        WithUpnp {
            main,
            igd: Igd::new(gateway),
            retry_at: Instant::now(),
        }
    }

    async fn extra(igd: &mut Igd, retry_at: &mut Instant) -> RouterReading {
        if Instant::now() < *retry_at {
            return RouterReading::default();
        }
        match timeout(UPNP_FOR, igd.poll()).await {
            Ok(Ok(r)) => r,
            _ => {
                *retry_at = Instant::now() + RETRY_AFTER;
                RouterReading::default()
            }
        }
    }
}

/// What `main` read, with gaps filled from `upnp`.
fn merge(main: RouterReading, upnp: RouterReading) -> RouterReading {
    let mut port_forwards = main.port_forwards;
    if let Some(more) = upnp.port_forwards {
        // Ports opened by apps are often missing from the router's own
        // settings, and settings from the UPnP list.
        let all = port_forwards.get_or_insert_default();
        for m in more {
            let same = |a: &PortForward| (a.protocol, a.external) == (m.protocol, m.external);
            if !all.iter().any(same) {
                all.push(m);
            }
        }
    }
    if let Some(all) = &mut port_forwards {
        all.truncate(PORT_FORWARDS_MAX);
    }
    RouterReading {
        model: main.model.or(upnp.model),
        external_ip: main.external_ip.or(upnp.external_ip),
        wan: main.wan.or(upnp.wan),
        port_forwards,
        ..main
    }
}

#[async_trait]
impl RouterAdapter for WithUpnp {
    fn kind(&self) -> AdapterKind {
        self.main.kind()
    }

    fn host_key(&self) -> Option<String> {
        self.main.host_key()
    }

    async fn poll(&mut self) -> Result<RouterReading, RouterError> {
        let (main, upnp) = tokio::join!(
            self.main.poll(),
            Self::extra(&mut self.igd, &mut self.retry_at)
        );
        Ok(merge(main?, upnp))
    }

    async fn close(&mut self) {
        self.main.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake;
    use crate::soap::tests::DESC;
    use lanhawk_core::PortProtocol;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const GW: Ipv4Addr = Ipv4Addr::LOCALHOST;

    #[test]
    fn only_the_gateways_own_description_is_read() {
        let gw = Ipv4Addr::new(192, 168, 1, 1);
        for (from, location, taken) in [
            ([192, 168, 1, 1], "http://192.168.1.1:5000/d.xml", true),
            ([192, 168, 1, 66], "http://192.168.1.1:5000/d.xml", false),
            ([192, 168, 1, 1], "http://192.168.1.66:5000/d.xml", false),
        ] {
            let answer = format!("HTTP/1.1 200 OK\r\nLOCATION: {location}\r\n\r\n");
            let url = announced(answer.as_bytes(), from.into(), gw);
            assert_eq!(url.is_some(), taken, "{from:?} {location}");
        }
    }

    fn soap_reply(fields: &str) -> String {
        fake::ok(&format!("<e><r>{fields}</r></e>"))
    }

    fn refusal(code: u16) -> String {
        let body = format!("<e><errorCode>{code}</errorCode></e>");
        format!(
            "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    }

    /// A MiniUPnPd-style router with one forwarded port.
    fn router(req: &str) -> String {
        let action = req
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("soapaction"))
            .and_then(|l| l.split('#').nth(1))
            .unwrap_or_default()
            .trim_end_matches('"');
        match action {
            "" => fake::ok(DESC),
            "GetTotalBytesReceived" => {
                soap_reply("<NewTotalBytesReceived>1000</NewTotalBytesReceived>")
            }
            "GetTotalBytesSent" => soap_reply("<NewTotalBytesSent>50</NewTotalBytesSent>"),
            "GetExternalIPAddress" => {
                soap_reply("<NewExternalIPAddress>203.0.113.7</NewExternalIPAddress>")
            }
            "GetStatusInfo" => soap_reply("<NewUptime>3600</NewUptime>"),
            "GetGenericPortMappingEntry" if req.contains("Index>0<") => soap_reply(
                "<NewExternalPort>3074</NewExternalPort><NewProtocol>UDP</NewProtocol>\
                 <NewInternalPort>3074</NewInternalPort><NewInternalClient>192.168.1.9</NewInternalClient>\
                 <NewEnabled>1</NewEnabled><NewPortMappingDescription>Xbox</NewPortMappingDescription>",
            ),
            "GetGenericPortMappingEntry" => refusal(713),
            _ => refusal(401),
        }
    }

    async fn igd(answer: impl Fn(&str) -> String + Send + Sync + 'static) -> Igd {
        let port = fake::serve(None, answer).await;
        let url = Url::parse(&format!("http://127.0.0.1:{port}/rootDesc.xml")).unwrap();
        let d = describe(&url, GW).await.unwrap();
        Igd {
            gateway: GW,
            found: Some(Found::new(GW, d)),
        }
    }

    #[tokio::test]
    async fn reads_everything_a_router_offers() {
        let mut igd = igd(router).await;
        let r = igd.poll().await.unwrap();
        assert_eq!(
            r.wan,
            Some(WanCounters {
                rx: 1000,
                tx: 50,
                uptime_secs: Some(3600)
            })
        );
        assert_eq!(r.model.as_deref(), Some("TP-Link Router"));
        assert_eq!(r.external_ip, Some([203, 0, 113, 7].into()));
        let ports = r.port_forwards.as_ref().unwrap();
        assert_eq!(ports.len(), 1);
        assert_eq!(
            (ports[0].external, ports[0].protocol),
            ((3074, 3074), PortProtocol::Udp)
        );
        assert!(r.capabilities().wan_totals && !r.capabilities().client_traffic);
    }

    #[tokio::test]
    async fn ports_are_listed_once_in_ten_minutes() {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let mut igd = igd(move |req| {
            if req.contains("#GetGenericPortMappingEntry") {
                count.fetch_add(1, Ordering::SeqCst);
            }
            router(req)
        })
        .await;
        for _ in 0..3 {
            assert!(igd.poll().await.unwrap().port_forwards.is_some());
        }
        // The entry and the end of the list.
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn wide_counters_of_a_fritzbox_are_preferred() {
        let mut igd = igd(|req| {
            if req.contains("#GetAddonInfos") {
                return soap_reply(
                    "<NewX_AVM_DE_TotalBytesSent64>9000000001</NewX_AVM_DE_TotalBytesSent64>\
                     <NewX_AVM_DE_TotalBytesReceived64>9000000000</NewX_AVM_DE_TotalBytesReceived64>",
                );
            }
            router(req)
        })
        .await;
        let wan = igd.poll().await.unwrap().wan.unwrap();
        assert_eq!((wan.rx, wan.tx), (9_000_000_000, 9_000_000_001));
    }

    #[tokio::test]
    async fn constant_counters_are_no_counters() {
        for (sent, received, counts) in [
            ("0", "0", false),
            ("4294967295", "4294967295", false),
            ("0", "50", true),
            ("50", "0", true),
            ("50", "50", true),
        ] {
            let mut igd = igd(move |req| {
                if req.contains("#GetTotalBytes") {
                    return soap_reply(&format!(
                        "<NewTotalBytesSent>{sent}</NewTotalBytesSent>\
                         <NewTotalBytesReceived>{received}</NewTotalBytesReceived>"
                    ));
                }
                router(req)
            })
            .await;
            let r = igd.poll().await.unwrap();
            assert_eq!(r.wan.is_some(), counts, "{sent} {received}");
            assert!(r.external_ip.is_some());
        }
    }

    #[tokio::test]
    async fn the_connection_in_use_is_found_and_remembered() {
        let two = DESC.replace(
            "<controlURL>/ctl/IPConn</controlURL></service>",
            "<controlURL>/ctl/unused</controlURL></service>\
             <service><serviceType>urn:schemas-upnp-org:service:WANPPPConnection:1</serviceType>\
             <controlURL>/ctl/PPPConn</controlURL></service>",
        );
        let unused = Arc::new(AtomicUsize::new(0));
        let asked = unused.clone();
        let mut igd = igd(move |req| {
            if req.starts_with("GET") {
                return fake::ok(&two);
            }
            if req.starts_with("POST /ctl/unused ") && req.contains("#GetExternalIPAddress") {
                asked.fetch_add(1, Ordering::SeqCst);
                return soap_reply("<NewExternalIPAddress>0.0.0.0</NewExternalIPAddress>");
            }
            router(req)
        })
        .await;
        for _ in 0..2 {
            let r = igd.poll().await.unwrap();
            assert_eq!(r.external_ip, Some([203, 0, 113, 7].into()));
        }
        assert_eq!(unused.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_router_that_refuses_everything_is_an_error() {
        let mut igd = igd(|req| {
            if req.starts_with("GET") {
                fake::ok(DESC)
            } else {
                refusal(501)
            }
        })
        .await;
        assert!(matches!(igd.poll().await, Err(RouterError::Protocol(_))));
        assert!(igd.found.is_none());
    }

    fn port(external: u16, description: &str) -> PortForward {
        PortForward {
            protocol: PortProtocol::Tcp,
            external: (external, external),
            internal_port: external,
            internal_ip: None,
            description: description.into(),
            enabled: true,
        }
    }

    #[test]
    fn upnp_fills_gaps_only() {
        let main = RouterReading {
            model: Some("Real model".into()),
            port_forwards: Some(vec![port(80, "set by hand")]),
            uptime_secs: Some(9),
            ..RouterReading::default()
        };
        let upnp = RouterReading {
            model: Some("Generic".into()),
            external_ip: Some([203, 0, 113, 7].into()),
            port_forwards: Some(vec![port(80, "same"), port(3074, "Xbox")]),
            ..RouterReading::default()
        };
        let r = merge(main.clone(), upnp.clone());
        assert_eq!(r.model.as_deref(), Some("Real model"));
        assert_eq!(r.external_ip, upnp.external_ip);
        assert_eq!(r.uptime_secs, Some(9));
        assert_eq!(
            r.port_forwards.unwrap(),
            [port(80, "set by hand"), port(3074, "Xbox")]
        );
        assert_eq!(merge(main.clone(), RouterReading::default()), main);
    }

    #[test]
    fn port_forwards_stay_within_their_limit() {
        let ports = |n: std::ops::Range<u16>| RouterReading {
            port_forwards: Some(n.map(|p| port(p, "")).collect()),
            ..RouterReading::default()
        };
        for (main, upnp) in [
            (ports(0..100), RouterReading::default()),
            (RouterReading::default(), ports(0..100)),
            (ports(0..60), ports(60..100)),
        ] {
            let all = merge(main, upnp).port_forwards.unwrap();
            assert_eq!(all.len(), PORT_FORWARDS_MAX);
        }
    }

    /// Fails or reads a model; notes when it is closed.
    struct Main(Result<RouterReading, RouterError>, Arc<AtomicUsize>);

    #[async_trait]
    impl RouterAdapter for Main {
        fn kind(&self) -> AdapterKind {
            AdapterKind::Ssh
        }
        async fn poll(&mut self) -> Result<RouterReading, RouterError> {
            self.0.clone()
        }
        async fn close(&mut self) {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn upnp_trouble_never_hides_the_main_adapter() {
        let closed = Arc::new(AtomicUsize::new(0));
        let mut both = WithUpnp::new(
            Box::new(Main(Ok(RouterReading::default()), closed.clone())),
            GW,
        );
        // Nothing listens there any more.
        both.igd = igd(|_| fake::ok(DESC)).await;
        for c in both.igd.found.iter_mut() {
            c.router.gateway = Ipv4Addr::new(127, 0, 0, 2);
        }
        assert_eq!(both.poll().await, Ok(RouterReading::default()));
        assert!(both.retry_at > Instant::now());
        both.close().await;
        assert_eq!(closed.load(Ordering::SeqCst), 1);

        let mut failing = WithUpnp::new(Box::new(Main(Err(RouterError::AuthFailed), closed)), GW);
        failing.igd = igd(router).await;
        assert_eq!(failing.poll().await, Err(RouterError::AuthFailed));
        assert_eq!(failing.kind(), AdapterKind::Ssh);
    }

    #[tokio::test]
    async fn after_a_failure_upnp_is_left_alone_for_a_while() {
        let main = Main(Ok(RouterReading::default()), Arc::default());
        let mut both = WithUpnp::new(Box::new(main), GW);
        both.igd = igd(router).await;
        both.retry_at = Instant::now() + RETRY_AFTER;
        assert_eq!(both.poll().await, Ok(RouterReading::default()));
        both.retry_at = Instant::now();
        assert!(both.poll().await.unwrap().external_ip.is_some());
    }
}
