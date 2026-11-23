//! Best-effort device type from gateway status, listener hints, hostname and vendor.

use lanhawk_core::DeviceType;

const HOSTNAME_RULES: &[(&[&str], DeviceType)] = &[
    (&["iphone", "android", "galaxy", "pixel"], DeviceType::Phone),
    (&["ipad", "tab"], DeviceType::Tablet),
    (&["desktop-", "laptop-", "macbook", "imac"], DeviceType::Pc),
    (
        &["tv", "roku", "chromecast", "bravia", "webos"],
        DeviceType::Tv,
    ),
    (&["printer", "epson", "brother", "brw"], DeviceType::Printer),
    (&["echo", "sonos", "homepod"], DeviceType::Speaker),
    (&["ps5", "ps4", "xbox", "switch"], DeviceType::Console),
    (&["cam", "ring-", "wyze"], DeviceType::Camera),
];

const IOT_VENDORS: &[&str] = &["espressif", "tuya", "shelly", "tp-link smart"];

pub fn guess_type(
    vendor: Option<&str>,
    hostname: Option<&str>,
    hint: Option<DeviceType>,
    is_gateway: bool,
) -> DeviceType {
    if is_gateway {
        return DeviceType::Router;
    }
    if let Some(h) = hint {
        return h;
    }
    if let Some(host) = hostname.map(str::to_ascii_lowercase) {
        if let Some((_, t)) = HOSTNAME_RULES
            .iter()
            .find(|(keys, _)| keys.iter().any(|k| host.contains(k)))
        {
            return *t;
        }
        if is_hp_printer_name(&host) {
            return DeviceType::Printer;
        }
    }
    if let Some(v) = vendor.map(str::to_ascii_lowercase)
        && IOT_VENDORS.iter().any(|k| v.contains(k))
    {
        return DeviceType::Iot;
    }
    DeviceType::Unknown
}

/// Device type implied by an advertised mDNS service type.
pub fn mdns_hint(service_type: &str) -> Option<DeviceType> {
    let ty = service_type
        .trim_end_matches('.')
        .trim_end_matches(".local");
    Some(match ty {
        "_googlecast._tcp" | "_airplay._tcp" => DeviceType::Tv,
        "_ipp._tcp" | "_printer._tcp" => DeviceType::Printer,
        "_companion-link._tcp" => DeviceType::Phone,
        "_hap._tcp" => DeviceType::Iot,
        "_spotify-connect._tcp" => DeviceType::Speaker,
        _ => return None,
    })
}

/// HP printers announce themselves as `HP` plus six hex digits.
fn is_hp_printer_name(host: &str) -> bool {
    host.len() == 8 && host.starts_with("hp") && host[2..].bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use DeviceType::*;

    #[test]
    fn guess_gateway_wins() {
        assert_eq!(
            guess_type(Some("Apple, Inc."), Some("iphone"), Some(Tv), true),
            Router
        );
    }

    #[test]
    fn guess_hostname_rules() {
        let cases = [
            ("Johns-iPhone", Phone),
            ("android-1234", Phone),
            ("Galaxy-S23", Phone),
            ("Pixel-8", Phone),
            ("iPad-Air", Tablet),
            ("DESKTOP-7QK2", Pc),
            ("LAPTOP-AB12", Pc),
            ("Janes-MacBook-Pro", Pc),
            ("living-room-tv", Tv),
            ("Roku-Ultra", Tv),
            ("Chromecast", Tv),
            ("BRAVIA-4K", Tv),
            ("EPSON1A2B3C", Printer),
            ("BRW0080927", Printer),
            ("HP3C2A9F", Printer),
            ("Echo-Dot", Speaker),
            ("Sonos-Kitchen", Speaker),
            ("PS5-123", Console),
            ("XboxOne", Console),
            ("Nintendo-Switch", Console),
            ("ring-doorbell", Camera),
            ("WYZE-CAM", Camera),
        ];
        for (host, want) in cases {
            assert_eq!(guess_type(None, Some(host), None, false), want, "{host}");
        }
    }

    #[test]
    fn guess_hint_beats_hostname_and_vendor() {
        assert_eq!(
            guess_type(
                Some("Espressif Inc."),
                Some("desktop-x"),
                Some(Speaker),
                false
            ),
            Speaker
        );
    }

    #[test]
    fn guess_vendor_iot() {
        assert_eq!(guess_type(Some("Espressif Inc."), None, None, false), Iot);
        assert_eq!(
            guess_type(Some("Shelly Group"), Some("shellyplug"), None, false),
            Iot
        );
    }

    #[test]
    fn mdns_service_hints() {
        assert_eq!(mdns_hint("_googlecast._tcp.local."), Some(Tv));
        assert_eq!(mdns_hint("_airplay._tcp.local."), Some(Tv));
        assert_eq!(mdns_hint("_ipp._tcp.local."), Some(Printer));
        assert_eq!(mdns_hint("_printer._tcp.local."), Some(Printer));
        assert_eq!(mdns_hint("_companion-link._tcp.local."), Some(Phone));
        assert_eq!(mdns_hint("_hap._tcp.local."), Some(Iot));
        assert_eq!(mdns_hint("_spotify-connect._tcp.local."), Some(Speaker));
        assert_eq!(mdns_hint("_http._tcp.local."), None);
    }

    #[test]
    fn guess_unknown() {
        assert_eq!(guess_type(None, None, None, false), Unknown);
        assert_eq!(
            guess_type(Some("Intel Corporate"), Some("host-42"), None, false),
            Unknown
        );
    }
}
