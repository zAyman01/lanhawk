//! UPnP Internet Gateway Device: internet byte totals only (IGD has no
//! per-client data).

use crate::http;
use crate::xml::closed_elements;
use crate::{RouterAdapter, RouterError, RouterReading};
use async_trait::async_trait;
use lanhawk_core::{AdapterKind, WanCounters};
use lanhawk_scan::ssdp::parse_ssdp;
use reqwest::Url;
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::time::{Instant, timeout_at};

const SSDP_PORT: u16 = 1900;
const SSDP_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const SEARCH_FOR: Duration = Duration::from_millis(2500);
const MAX_XML: usize = 256 * 1024;
const WAN_COMMON: &str = "urn:schemas-upnp-org:service:WANCommonInterfaceConfig:";

/// The WAN byte-counter service of an IGD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WanService {
    control: Url,
    service_type: String,
    pub model: Option<String>,
}

/// True when `url` is plain HTTP on the gateway itself. A forged description
/// must not make the service call other hosts.
fn on_gateway(url: &Url, gw: Ipv4Addr) -> bool {
    url.scheme() == "http" && url.host_str() == Some(gw.to_string().as_str())
}

/// Finds the WAN counter service in a device description.
fn parse_description(xml: &str, location: &Url, gw: Ipv4Addr) -> Option<WanService> {
    let mut base = location.clone();
    let mut model = None;
    let mut friendly = None;
    let (mut service_type, mut control_url) = (None, None);
    let mut found = None;
    for (name, text) in closed_elements(xml)? {
        match name.as_str() {
            "URLBase" => base = Url::parse(&text).unwrap_or(base),
            // The root device's fields come first.
            "modelName" if model.is_none() && !text.is_empty() => model = Some(text),
            "friendlyName" if friendly.is_none() && !text.is_empty() => friendly = Some(text),
            "serviceType" => service_type = Some(text),
            "controlURL" => control_url = Some(text),
            "service" => {
                if let (Some(t), Some(c)) = (service_type.take(), control_url.take())
                    && t.starts_with(WAN_COMMON)
                    && found.is_none()
                {
                    found = Some((t, c));
                }
            }
            _ => {}
        }
    }
    let (service_type, control) = found?;
    let control = base.join(&control).ok()?;
    // Header values must stay on one line.
    let clean = service_type
        .chars()
        .all(|c| c.is_ascii_graphic() && c != '"');
    (clean && on_gateway(&control, gw)).then(|| WanService {
        control,
        service_type,
        model: model.or(friendly).map(|m| m.chars().take(80).collect()),
    })
}

fn parse_counter(xml: &str, field: &str) -> Option<u64> {
    closed_elements(xml)?
        .into_iter()
        .find(|(n, _)| n == field)
        .and_then(|(_, t)| t.parse().ok())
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
        if from.ip() != gw {
            continue;
        }
        let url = parse_ssdp(&buf[..n])
            .and_then(|i| i.location)
            .and_then(|l| Url::parse(&l).ok());
        if let Some(url) = url
            && on_gateway(&url, gw)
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

async fn describe(client: &reqwest::Client, url: &Url, gw: Ipv4Addr) -> Option<WanService> {
    let (status, xml) = http::send(client.get(url.clone()), MAX_XML).await.ok()?;
    status
        .is_success()
        .then(|| parse_description(&xml, url, gw))
        .flatten()
}

/// Finds the gateway's WAN counter service, if it has one.
pub async fn discover(gw: Ipv4Addr) -> Option<WanService> {
    let client = http::client().ok()?;
    for url in search(gw).await.ok()? {
        if let Some(s) = describe(&client, &url, gw).await {
            return Some(s);
        }
    }
    None
}

#[derive(Debug)]
pub struct Igd {
    gateway: Ipv4Addr,
    client: reqwest::Client,
    service: Option<WanService>,
}

impl Igd {
    pub fn new(gateway: Ipv4Addr) -> Result<Igd, RouterError> {
        Ok(Igd {
            gateway,
            client: http::client()?,
            service: None,
        })
    }

    async fn counter(&self, s: &WanService, action: &str, field: &str) -> Result<u64, RouterError> {
        let t = &s.service_type;
        let body = format!(
            "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
             s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body>\
             <u:{action} xmlns:u=\"{t}\"/></s:Body></s:Envelope>"
        );
        let req = self
            .client
            .post(s.control.clone())
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header("SOAPAction", format!("\"{t}#{action}\""))
            .body(body);
        let (status, xml) = http::send(req, MAX_XML).await?;
        parse_counter(&xml, field)
            .ok_or_else(|| RouterError::Protocol(format!("{action} failed ({status})")))
    }

    async fn read(&self, s: &WanService) -> Result<WanCounters, RouterError> {
        Ok(WanCounters {
            rx: self
                .counter(s, "GetTotalBytesReceived", "NewTotalBytesReceived")
                .await?,
            tx: self
                .counter(s, "GetTotalBytesSent", "NewTotalBytesSent")
                .await?,
        })
    }
}

#[async_trait]
impl RouterAdapter for Igd {
    fn kind(&self) -> AdapterKind {
        AdapterKind::UpnpIgd
    }

    async fn poll(&mut self) -> Result<RouterReading, RouterError> {
        let service = match self.service.take() {
            Some(s) => s,
            None => discover(self.gateway)
                .await
                .ok_or_else(|| RouterError::Unreachable("no UPnP gateway service".into()))?,
        };
        // Kept only while it works: the port can change when a router restarts.
        let wan = self.read(&service).await?;
        let model = service.model.clone();
        self.service = Some(service);
        Ok(RouterReading {
            model,
            wan: Some(wan),
            ..RouterReading::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const GW: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);

    /// MiniUPnPd-style description, shortened.
    const DESC: &str = r#"<?xml version="1.0"?>
<root xmlns="urn:schemas-upnp-org:device-1-0"><specVersion><major>1</major><minor>0</minor></specVersion>
<device><deviceType>urn:schemas-upnp-org:device:InternetGatewayDevice:1</deviceType>
<friendlyName>Archer C7</friendlyName><modelName>TP-Link Router</modelName>
<serviceList><service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/ctl/L3F</controlURL></service></serviceList>
<deviceList><device><deviceType>urn:schemas-upnp-org:device:WANDevice:1</deviceType><modelName>WAN Device</modelName>
<serviceList><service><serviceType>urn:schemas-upnp-org:service:WANCommonInterfaceConfig:1</serviceType>
<serviceId>urn:upnp-org:serviceId:WANCommonIFC1</serviceId><controlURL>/ctl/CmnIfCfg</controlURL></service></serviceList>
</device></deviceList></device></root>"#;

    fn loc(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn description_finds_wan_service() {
        let s = parse_description(DESC, &loc("http://192.168.1.1:5000/rootDesc.xml"), GW).unwrap();
        assert_eq!(s.control.as_str(), "http://192.168.1.1:5000/ctl/CmnIfCfg");
        assert_eq!(s.model.as_deref(), Some("TP-Link Router"));
        assert!(s.service_type.ends_with("WANCommonInterfaceConfig:1"));
    }

    #[test]
    fn description_pointing_elsewhere_refused() {
        let l = loc("http://192.168.1.1:5000/rootDesc.xml");
        for bad in [
            "http://10.0.0.9/ctl",
            "https://192.168.1.1/ctl",
            "//evil.example/ctl",
        ] {
            let xml = DESC.replace("/ctl/CmnIfCfg", bad);
            assert_eq!(parse_description(&xml, &l, GW), None, "{bad}");
        }
        let based = DESC.replace("<device><deviceType>urn:schemas-upnp-org:device:Int", "<URLBase>http://10.0.0.9/</URLBase><device><deviceType>urn:schemas-upnp-org:device:Int");
        assert_eq!(parse_description(&based, &l, GW), None);
    }

    #[test]
    fn counter_parses_soap() {
        let x = "<s:Envelope xmlns:s=\"x\"><s:Body><u:R><NewTotalBytesSent>4294967296</NewTotalBytesSent></u:R></s:Body></s:Envelope>";
        assert_eq!(parse_counter(x, "NewTotalBytesSent"), Some(4_294_967_296));
        assert_eq!(parse_counter("<a>-5</a>", "a"), None);
    }

    /// Serves canned replies: description on GET, counters on POST.
    async fn fake_igd() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut req = Vec::new();
                    let mut buf = [0u8; 4096];
                    // One small request per connection.
                    while !String::from_utf8_lossy(&req).contains("Envelope>")
                        && !req.starts_with(b"GET")
                    {
                        let n = s.read(&mut buf).await.unwrap();
                        if n == 0 {
                            return;
                        }
                        req.extend_from_slice(&buf[..n]);
                    }
                    let req = String::from_utf8_lossy(&req).into_owned();
                    let body = if req.starts_with("GET") {
                        DESC.to_owned()
                    } else if req.contains("#GetTotalBytesReceived\"") {
                        "<e><NewTotalBytesReceived>1000</NewTotalBytesReceived></e>".to_owned()
                    } else {
                        "<e><NewTotalBytesSent>50</NewTotalBytesSent></e>".to_owned()
                    };
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    s.write_all((head + &body).as_bytes()).await.unwrap();
                });
            }
        });
        port
    }

    #[tokio::test]
    async fn reads_totals_over_http() {
        let gw = Ipv4Addr::LOCALHOST;
        let port = fake_igd().await;
        let mut igd = Igd::new(gw).unwrap();
        let url = loc(&format!("http://127.0.0.1:{port}/rootDesc.xml"));
        igd.service = describe(&igd.client, &url, gw).await;
        assert!(igd.service.is_some());
        let r = igd.poll().await.unwrap();
        assert_eq!(r.wan, Some(WanCounters { rx: 1000, tx: 50 }));
        assert_eq!(r.model.as_deref(), Some("TP-Link Router"));
        assert!(r.capabilities().wan_totals && !r.capabilities().client_traffic);
    }

    proptest! {
        #[test]
        fn description_never_panics(s in ".{0,600}") {
            let _ = parse_description(&s, &loc("http://192.168.1.1/d.xml"), GW);
        }
    }
}
