//! Device descriptions and SOAP calls, as UPnP and TR-064 use them. Reads
//! LAN input: capped sizes, no panics.

use crate::RouterError;
use crate::http::{self, Reply};
use crate::xml::closed_elements;
use hyper::Request;
use hyper::header::HeaderValue;
use lanhawk_core::{PORT_FORWARD_TEXT_MAX, PORT_FORWARDS_MAX, PortForward, PortProtocol};
use lanhawk_scan::identity::clean_name;
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::time::Instant;
use url::Url;

pub const MAX_XML: usize = 256 * 1024;
const MAX_SERVICES: usize = 64;
/// A slow router must not hold up everything else that is read with the list.
const FORWARDS_FOR: Duration = Duration::from_secs(4);

/// One service of the gateway: its type, and where calls go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub kind: String,
    pub port: u16,
    pub path: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Description {
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub services: Vec<Service>,
}

impl Description {
    /// The services whose type starts with `kind`.
    pub fn services<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Service> {
        self.services
            .iter()
            .filter(move |s| s.kind.starts_with(kind))
    }
}

/// True when `url` is plain HTTP on the gateway itself.
pub fn on_gateway(url: &Url, gw: Ipv4Addr) -> bool {
    url.scheme() == "http" && url.host_str() == Some(gw.to_string().as_str())
}

/// Reads a device description found at `location`. Services that a forged
/// description places on other hosts are left out.
pub fn description(xml: &str, location: &Url, gw: Ipv4Addr) -> Option<Description> {
    let mut base = location.clone();
    let mut out = Description::default();
    let mut friendly = None;
    let (mut kind, mut control) = (None, None);
    let mut found = Vec::new();
    for (name, text) in closed_elements(xml)? {
        match name.as_str() {
            "URLBase" => base = Url::parse(&text).unwrap_or(base),
            // The root device's fields come first.
            "modelName" if out.model.is_none() => out.model = clean_name(&text),
            "friendlyName" if friendly.is_none() => friendly = clean_name(&text),
            // Inside `systemVersion` of a FRITZ!Box.
            "Display" if out.firmware.is_none() => out.firmware = clean_name(&text),
            "serviceType" => kind = Some(text),
            "controlURL" => control = Some(text),
            "service" => {
                if let (Some(k), Some(c)) = (kind.take(), control.take())
                    && found.len() < MAX_SERVICES
                {
                    found.push((k, c));
                }
            }
            _ => {}
        }
    }
    out.model = out.model.or(friendly);
    for (kind, control) in found {
        // The type goes into a header and an XML attribute.
        let clean = kind
            .chars()
            .all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '<' | '>' | '&'));
        if let Ok(url) = base.join(&control)
            && clean
            && on_gateway(&url, gw)
        {
            let query = url.query().map(|q| format!("?{q}")).unwrap_or_default();
            out.services.push(Service {
                kind,
                port: url.port_or_known_default().unwrap_or(80),
                path: format!("{}{query}", url.path()),
            });
        }
    }
    Some(out)
}

pub type Fields = Vec<(String, String)>;

#[derive(Debug, PartialEq, Eq)]
pub enum CallError {
    /// Understood and refused, with the UPnP error code; 0 without one.
    Refused(u16),
    Failed(RouterError),
}

impl From<RouterError> for CallError {
    fn from(e: RouterError) -> CallError {
        CallError::Failed(e)
    }
}

impl From<CallError> for RouterError {
    fn from(e: CallError) -> RouterError {
        match e {
            CallError::Refused(code) => RouterError::Protocol(format!("error {code}")),
            CallError::Failed(e) => e,
        }
    }
}

pub fn request(
    s: &Service,
    action: &str,
    args: &[(&str, u32)],
) -> Result<Request<String>, RouterError> {
    let kind = &s.kind;
    let args: String = args
        .iter()
        .map(|(name, v)| format!("<{name}>{v}</{name}>"))
        .collect();
    let body = format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body>\
         <u:{action} xmlns:u=\"{kind}\">{args}</u:{action}></s:Body></s:Envelope>"
    );
    let mut req = http::post(&s.path, "text/xml; charset=\"utf-8\"", body)?;
    let value = HeaderValue::from_str(&format!("\"{kind}#{action}\""))
        .map_err(|e| RouterError::Protocol(e.to_string()))?;
    req.headers_mut().insert("SOAPAction", value);
    Ok(req)
}

/// The values a call returned.
pub fn fields(reply: &Reply) -> Result<Fields, CallError> {
    let all = closed_elements(&reply.body).unwrap_or_default();
    if reply.status.is_success() && !all.is_empty() {
        return Ok(all);
    }
    let code = field(&all, "errorCode").and_then(|c| c.parse().ok());
    Err(CallError::Refused(code.unwrap_or(0)))
}

pub fn field<'a>(fields: &'a Fields, name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

pub fn number(fields: &Fields, name: &str) -> Option<u64> {
    field(fields, name)?.parse().ok()
}

/// Makes calls to one router, with whatever login it needs.
pub trait Caller: Send {
    fn call(
        &mut self,
        service: &Service,
        action: &str,
        args: &[(&str, u32)],
    ) -> impl Future<Output = Result<Fields, CallError>> + Send;
}

fn forward(f: &Fields) -> Option<PortForward> {
    let external = field(f, "NewExternalPort")?.parse().ok()?;
    Some(PortForward {
        protocol: match field(f, "NewProtocol")? {
            p if p.eq_ignore_ascii_case("tcp") => PortProtocol::Tcp,
            p if p.eq_ignore_ascii_case("udp") => PortProtocol::Udp,
            _ => return None,
        },
        external: (external, external),
        internal_port: field(f, "NewInternalPort")?.parse().ok()?,
        internal_ip: field(f, "NewInternalClient").and_then(|ip| ip.parse().ok()),
        description: field(f, "NewPortMappingDescription")
            .and_then(clean_name)
            .map(|d| d.chars().take(PORT_FORWARD_TEXT_MAX).collect())
            .unwrap_or_default(),
        enabled: field(f, "NewEnabled").is_none_or(|e| e != "0"),
    })
}

/// The ports a WAN connection service passes on, or `None` if it does not say.
pub async fn port_forwards(
    router: &mut impl Caller,
    service: &Service,
) -> Result<Option<Vec<PortForward>>, RouterError> {
    /// Past the end of the list, in the words of two generations of UPnP.
    const PAST_THE_END: [u16; 2] = [713, 714];
    let until = Instant::now() + FORWARDS_FOR;
    let mut out = Vec::new();
    for i in 0..PORT_FORWARDS_MAX as u32 {
        let index = [("NewPortMappingIndex", i)];
        match router
            .call(service, "GetGenericPortMappingEntry", &index)
            .await
        {
            Ok(f) => out.extend(forward(&f)),
            Err(CallError::Refused(code)) => {
                if i == 0 && !PAST_THE_END.contains(&code) {
                    return Ok(None);
                }
                break;
            }
            Err(CallError::Failed(e)) => return Err(e),
        }
        if Instant::now() > until {
            break;
        }
    }
    Ok(Some(out))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use proptest::prelude::*;

    const GW: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);

    /// MiniUPnPd-style description, shortened.
    pub const DESC: &str = r#"<?xml version="1.0"?>
<root xmlns="urn:schemas-upnp-org:device-1-0"><specVersion><major>1</major><minor>0</minor></specVersion>
<device><deviceType>urn:schemas-upnp-org:device:InternetGatewayDevice:1</deviceType>
<friendlyName>Archer C7</friendlyName><modelName>TP-Link Router</modelName>
<serviceList><service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/ctl/L3F</controlURL></service></serviceList>
<deviceList><device><deviceType>urn:schemas-upnp-org:device:WANDevice:1</deviceType><modelName>WAN Device</modelName>
<serviceList><service><serviceType>urn:schemas-upnp-org:service:WANCommonInterfaceConfig:1</serviceType>
<serviceId>urn:upnp-org:serviceId:WANCommonIFC1</serviceId><controlURL>/ctl/CmnIfCfg</controlURL></service></serviceList>
<deviceList><device><deviceType>urn:schemas-upnp-org:device:WANConnectionDevice:1</deviceType>
<serviceList><service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType>
<controlURL>/ctl/IPConn</controlURL></service></serviceList></device></deviceList>
</device></deviceList></device></root>"#;

    fn loc(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    fn read(xml: &str) -> Description {
        description(xml, &loc("http://192.168.1.1:5000/rootDesc.xml"), GW).unwrap()
    }

    #[test]
    fn description_lists_services() {
        let d = read(DESC);
        assert_eq!(d.model.as_deref(), Some("TP-Link Router"));
        let wan = "urn:schemas-upnp-org:service:WAN";
        let found: Vec<_> = d
            .services(wan)
            .map(|s| (s.port, s.path.as_str(), &s.kind[wan.len()..]))
            .collect();
        assert_eq!(
            found,
            [
                (5000, "/ctl/CmnIfCfg", "CommonInterfaceConfig:1"),
                (5000, "/ctl/IPConn", "IPConnection:1")
            ]
        );
    }

    #[test]
    fn services_elsewhere_are_left_out() {
        for bad in [
            "http://10.0.0.9/ctl",
            "https://192.168.1.1/ctl",
            "//evil.example/ctl",
        ] {
            let d = read(&DESC.replace("/ctl/CmnIfCfg", bad));
            assert_eq!(d.services.len(), 2, "{bad}");
        }
        let based = DESC.replace(
            "<device><deviceType>urn:schemas-upnp-org:device:Int",
            "<URLBase>http://10.0.0.9/</URLBase><device><deviceType>urn:schemas-upnp-org:device:Int",
        );
        assert_eq!(read(&based).services, []);
    }

    #[test]
    fn services_are_limited_in_number() {
        let one = "<service><serviceType>x</serviceType><controlURL>/c</controlURL></service>";
        let d = read(&format!("<root>{}</root>", one.repeat(MAX_SERVICES + 1)));
        assert_eq!(d.services.len(), MAX_SERVICES);
    }

    #[test]
    fn a_type_cannot_break_out_of_its_header() {
        let d = read(&DESC.replace("WANIPConnection:1", "WANIPConnection:1&quot; x=&quot;"));
        assert_eq!(d.services.len(), 2);
    }

    fn reply(status: u16, body: &str) -> Reply {
        Reply {
            status: hyper::StatusCode::from_u16(status).unwrap(),
            headers: Default::default(),
            body: body.into(),
        }
    }

    #[test]
    fn values_and_refusals() {
        let r = reply(
            200,
            "<s:E xmlns:s=\"x\"><s:B><u:R><New>4294967296</New></u:R></s:B></s:E>",
        );
        assert_eq!(number(&fields(&r).unwrap(), "New"), Some(4_294_967_296));
        assert_eq!(number(&fields(&r).unwrap(), "Old"), None);
        let refused = |status, body| fields(&reply(status, body)).unwrap_err();
        assert_eq!(
            refused(500, "<e><errorCode>713</errorCode></e>"),
            CallError::Refused(713)
        );
        assert_eq!(refused(404, "<html>gone"), CallError::Refused(0));
        assert_eq!(refused(200, ""), CallError::Refused(0));
    }

    /// Answers with a list of entries, then with an error code.
    struct List(Vec<Fields>, u16);

    impl Caller for List {
        async fn call(
            &mut self,
            _: &Service,
            action: &str,
            args: &[(&str, u32)],
        ) -> Result<Fields, CallError> {
            assert_eq!(action, "GetGenericPortMappingEntry");
            self.0
                .get(args[0].1 as usize)
                .cloned()
                .ok_or(CallError::Refused(self.1))
        }
    }

    fn entry(port: &str, protocol: &str) -> Fields {
        [
            ("NewExternalPort", port),
            ("NewProtocol", protocol),
            ("NewInternalPort", "80"),
            ("NewInternalClient", "192.168.1.20"),
            ("NewEnabled", "1"),
            ("NewPortMappingDescription", "Web\u{202e} server"),
        ]
        .map(|(n, v)| (n.to_owned(), v.to_owned()))
        .into()
    }

    async fn list(entries: Vec<Fields>, code: u16) -> Option<Vec<PortForward>> {
        let service = Service {
            kind: "x".into(),
            port: 1,
            path: "/".into(),
        };
        port_forwards(&mut List(entries, code), &service)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn port_forwards_end_at_the_first_refusal() {
        let got = list(vec![entry("8080", "TCP"), entry("53", "udp")], 713)
            .await
            .unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(
            got[0],
            PortForward {
                protocol: PortProtocol::Tcp,
                external: (8080, 8080),
                internal_port: 80,
                internal_ip: Some([192, 168, 1, 20].into()),
                description: "Web server".into(),
                enabled: true,
            }
        );
        assert_eq!(got[1].protocol, PortProtocol::Udp);
    }

    #[tokio::test]
    async fn an_empty_list_is_not_a_missing_one() {
        assert_eq!(list(vec![], 713).await, Some(vec![]));
        assert_eq!(list(vec![], 401).await, None);
    }

    #[tokio::test]
    async fn broken_entries_are_skipped_and_the_list_is_capped() {
        let got = list(vec![entry("99999", "TCP"), entry("1", "GRE")], 713).await;
        assert_eq!(got, Some(vec![]));
        let many = list(vec![entry("1", "TCP"); 500], 713).await.unwrap();
        assert_eq!(many.len(), PORT_FORWARDS_MAX);
    }

    proptest! {
        #[test]
        fn description_never_panics(s in ".{0,600}") {
            let _ = description(&s, &loc("http://192.168.1.1/d.xml"), GW);
        }
    }
}
