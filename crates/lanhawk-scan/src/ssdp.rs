//! SSDP (UPnP discovery) query and response parsing. Reads LAN input: no
//! panics, no `unsafe`, bounded sizes.

/// Search for every UPnP device and service.
pub const M_SEARCH: &[u8] = b"M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: ssdp:all\r\n\r\n";

const MAX_DATAGRAM: usize = 8 * 1024;
const MAX_VALUE: usize = 256;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SsdpInfo {
    pub server: Option<String>,
    pub location: Option<String>,
    pub st: Option<String>,
    pub usn: Option<String>,
}

/// Parses a search response or an `ssdp:alive` notification.
pub fn parse_ssdp(datagram: &[u8]) -> Option<SsdpInfo> {
    if datagram.len() > MAX_DATAGRAM {
        return None;
    }
    let text = std::str::from_utf8(datagram).ok()?;
    let mut lines = text.split("\r\n");
    let start = lines.next()?.trim();
    let is_notify = start.eq_ignore_ascii_case("NOTIFY * HTTP/1.1");
    let is_response = start
        .get(..9)
        .is_some_and(|p| p.eq_ignore_ascii_case("HTTP/1.1 "))
        && start.get(9..12) == Some("200");
    if !is_notify && !is_response {
        return None;
    }
    let mut info = SsdpInfo::default();
    let mut alive = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = cap(value.trim());
        match name.trim().to_ascii_lowercase().as_str() {
            "server" => info.server = Some(value),
            "location" => info.location = Some(value),
            "st" | "nt" => info.st = Some(value),
            "usn" => info.usn = Some(value),
            "nts" => alive = value.eq_ignore_ascii_case("ssdp:alive"),
            _ => {}
        }
    }
    if is_notify && !alive {
        return None;
    }
    Some(info)
}

fn cap(s: &str) -> String {
    let mut end = s.len().min(MAX_VALUE);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const OK: &[u8] = b"HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=120\r\nST: upnp:rootdevice\r\nUSN: uuid:abc::upnp:rootdevice\r\nServer: Linux/5.4 UPnP/1.0 MiniUPnPd/2.3\r\nlocation: http://192.168.1.1:5000/rootDesc.xml\r\n\r\n";

    #[test]
    fn ssdp_parses_200_ok() {
        let i = parse_ssdp(OK).unwrap();
        assert_eq!(
            i.server.as_deref(),
            Some("Linux/5.4 UPnP/1.0 MiniUPnPd/2.3")
        );
        assert_eq!(
            i.location.as_deref(),
            Some("http://192.168.1.1:5000/rootDesc.xml")
        );
        assert_eq!(i.st.as_deref(), Some("upnp:rootdevice"));
        assert_eq!(i.usn.as_deref(), Some("uuid:abc::upnp:rootdevice"));
    }

    #[test]
    fn ssdp_parses_notify_alive() {
        let n = b"NOTIFY * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nNT: upnp:rootdevice\r\nNTS: ssdp:alive\r\nSERVER: TV/1.0\r\n\r\n";
        assert_eq!(parse_ssdp(n).unwrap().server.as_deref(), Some("TV/1.0"));
    }

    #[test]
    fn ssdp_ignores_byebye() {
        let n = b"NOTIFY * HTTP/1.1\r\nNTS: ssdp:byebye\r\nSERVER: TV/1.0\r\n\r\n";
        assert!(parse_ssdp(n).is_none());
    }

    #[test]
    fn ssdp_rejects_msearch_echo() {
        assert!(parse_ssdp(M_SEARCH).is_none());
    }

    #[test]
    fn ssdp_caps_values_and_size() {
        let long = format!("HTTP/1.1 200 OK\r\nSERVER: {}\r\n\r\n", "x".repeat(1000));
        assert_eq!(
            parse_ssdp(long.as_bytes()).unwrap().server.unwrap().len(),
            256
        );
        let huge = format!("HTTP/1.1 200 OK\r\nX: {}\r\n\r\n", "y".repeat(9000));
        assert!(parse_ssdp(huge.as_bytes()).is_none());
    }

    proptest! {
        #[test]
        fn ssdp_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..16384)) {
            let _ = parse_ssdp(&bytes);
        }
    }
}
