//! Best-effort device type from the gateway address, what the device
//! advertises, its host name and its maker. Every guess carries the strength
//! of its source, so a later, better one can correct it.

use DeviceType::{
    Camera, Console, Iot, Network, Pc, Phone, Printer, Router, Server, Speaker, Tablet, Tv, Watch,
};
use lanhawk_core::{DeviceType, TypeGuess, TypeSource};

/// Checked in order. `anywhere` holds words long enough to be safe inside
/// other text; `words` must be whole words of the name, so that "cam" does
/// not match "Camille".
struct Rule {
    device_type: DeviceType,
    anywhere: &'static [&'static str],
    words: &'static [&'static str],
}

const HOSTNAME_RULES: &[Rule] = &[
    Rule {
        device_type: Tablet,
        anywhere: &["ipad", "tablet"],
        words: &["tab"],
    },
    Rule {
        device_type: Watch,
        anywhere: &["smartwatch"],
        words: &["watch"],
    },
    Rule {
        device_type: Tv,
        anywhere: &["roku", "chromecast", "bravia", "webos", "firetv", "smarttv"],
        words: &["tv"],
    },
    Rule {
        device_type: Console,
        anywhere: &["xbox", "playstation", "nintendo"],
        words: &["ps3", "ps4", "ps5"],
    },
    Rule {
        device_type: Printer,
        anywhere: &["printer", "epson", "laserjet", "officejet", "deskjet"],
        words: &["brother"],
    },
    Rule {
        device_type: Speaker,
        anywhere: &["sonos", "homepod", "soundbar"],
        words: &["echo"],
    },
    Rule {
        device_type: Camera,
        anywhere: &["webcam", "doorbell", "reolink"],
        words: &["cam", "camera", "ipcam", "ring", "wyze"],
    },
    Rule {
        device_type: Server,
        anywhere: &["synology", "diskstation", "truenas", "homeassistant"],
        words: &["nas", "server", "proxmox"],
    },
    Rule {
        device_type: Network,
        anywhere: &["accesspoint", "repeater"],
        words: &["extender"],
    },
    Rule {
        device_type: Iot,
        anywhere: &["shelly", "tasmota", "sonoff", "tuya"],
        words: &["esp", "wled", "hue"],
    },
    Rule {
        device_type: Pc,
        anywhere: &["desktop", "laptop", "macbook", "thinkpad"],
        words: &["pc", "imac", "mac"],
    },
    Rule {
        device_type: Phone,
        anywhere: &["iphone", "android"],
        words: &[
            "phone", "galaxy", "pixel", "redmi", "poco", "oppo", "vivo", "realme", "oneplus",
        ],
    },
];

/// Makers whose products are nearly all of one kind, as the registry spells
/// them.
const VENDOR_RULES: &[(&[&str], DeviceType)] = &[
    (&["nintendo", "sony interactive"], Console),
    (&["roku", "vizio", "hisense visual", "tcl king"], Tv),
    (&["sonos", "bose corp"], Speaker),
    (
        &[
            "hikvision",
            "dahua",
            "reolink",
            "axis comm",
            "amcrest",
            "ring llc",
            "wyze",
            "arlo tech",
        ],
        Camera,
    ),
    (
        &[
            "brother indus",
            "seiko epson",
            "canon inc",
            "lexmark",
            "ricoh",
            "xerox",
        ],
        Printer,
    ),
    (&["synology", "qnap"], Server),
    (&["ubiquiti", "routerboard"], Network),
    (&["garmin", "fitbit"], Watch),
    (
        &[
            "espressif",
            "tuya",
            "shelly",
            "tp-link smart",
            "signify",
            "philips lighting",
            "irobot",
            "nest labs",
            "ikea",
            "ecobee",
        ],
        Iot,
    ),
];

/// Hardware model names, as in `MacBookPro18,3`.
const MODEL_RULES: &[(&str, DeviceType)] = &[
    ("AppleTV", Tv),
    ("AudioAccessory", Speaker),
    ("iPhone", Phone),
    ("iPad", Tablet),
    ("Watch", Watch),
    ("Mac", Pc),
    ("iMac", Pc),
];

fn guess(device_type: DeviceType, source: TypeSource) -> TypeGuess {
    TypeGuess {
        device_type,
        source,
    }
}

/// `hint` is what the device said about itself.
pub fn guess_type(
    vendor: Option<&str>,
    hostname: Option<&str>,
    hint: TypeGuess,
    is_gateway: bool,
) -> TypeGuess {
    if is_gateway {
        return guess(Router, TypeSource::Gateway);
    }
    hint.or(hostname.map(by_hostname).unwrap_or_default())
        .or(vendor.map(by_vendor).unwrap_or_default())
}

pub fn by_hostname(host: &str) -> TypeGuess {
    let words = words(host);
    let lower = host.to_ascii_lowercase();
    let is_word = |rule: &str| {
        words
            .iter()
            .any(|w| w == rule || w.trim_end_matches(|c: char| c.is_ascii_digit()) == rule)
    };
    HOSTNAME_RULES
        .iter()
        .find(|r| {
            r.anywhere.iter().any(|w| lower.contains(w)) || r.words.iter().any(|w| is_word(w))
        })
        .map(|r| r.device_type)
        .or_else(|| is_printer_serial(&lower).then_some(Printer))
        .map_or(TypeGuess::UNKNOWN, |t| guess(t, TypeSource::Hostname))
}

fn by_vendor(vendor: &str) -> TypeGuess {
    let v = vendor.to_ascii_lowercase();
    VENDOR_RULES
        .iter()
        .find(|(names, _)| names.iter().any(|n| v.contains(n)))
        .map_or(TypeGuess::UNKNOWN, |(_, t)| guess(*t, TypeSource::Vendor))
}

/// A model name from an mDNS record.
pub fn by_model(model: &str) -> TypeGuess {
    MODEL_RULES
        .iter()
        .find(|(prefix, _)| model.starts_with(prefix))
        .map_or(TypeGuess::UNKNOWN, |(_, t)| guess(*t, TypeSource::Service))
}

/// The kind implied by an advertised mDNS service, such as `_ipp._tcp`.
/// `homekit` is the HomeKit accessory category, if any.
pub fn by_service(service: &str, model: &str, homekit: &str) -> TypeGuess {
    let sure = |t| guess(t, TypeSource::Service);
    // Several kinds of device advertise these, so the host name is better.
    let likely = |t| guess(t, TypeSource::Vendor);
    match service {
        "_googlecast._tcp" => {
            let model = model.to_ascii_lowercase();
            let speaker = ["home", "audio", "mini", "speaker"];
            sure(if speaker.iter().any(|w| model.contains(w)) {
                Speaker
            } else {
                Tv
            })
        }
        "_androidtvremote2._tcp" => sure(Tv),
        "_ipp._tcp" | "_ipps._tcp" | "_printer._tcp" | "_pdl-datastream._tcp" | "_uscan._tcp" => {
            sure(Printer)
        }
        "_hap._tcp" => sure(match homekit {
            "17" | "18" => Camera,
            "26" => Speaker,
            "31" => Tv,
            _ => Iot,
        }),
        "_airplay._tcp" => likely(Tv),
        "_companion-link._tcp" => likely(Phone),
        "_spotify-connect._tcp" => likely(Speaker),
        _ => TypeGuess::UNKNOWN,
    }
}

/// Lower-case words of a name, split at punctuation and at `camelCase`.
fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![String::new()];
    let mut after_lower = false;
    for c in name.chars() {
        if !c.is_alphanumeric() || (c.is_uppercase() && after_lower) {
            out.push(String::new());
        }
        after_lower = c.is_lowercase();
        if c.is_alphanumeric()
            && let Some(word) = out.last_mut()
        {
            word.extend(c.to_lowercase());
        }
    }
    out.retain(|w| !w.is_empty());
    out
}

/// Default names of HP (`HP` + 6 hex digits) and Brother (`BRW` or `BRN` + at
/// least 6 hex digits) printers.
fn is_printer_serial(host: &str) -> bool {
    let hex = |s: &str| s.len() >= 6 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let brother = host.strip_prefix("brw").or(host.strip_prefix("brn"));
    (host.len() == 8 && host.strip_prefix("hp").is_some_and(hex)) || brother.is_some_and(hex)
}

#[cfg(test)]
mod tests {
    use super::*;
    use DeviceType::Unknown;
    use proptest::prelude::*;

    fn host(h: &str) -> DeviceType {
        by_hostname(h).device_type
    }

    #[test]
    fn guess_gateway_wins() {
        let g = guess_type(
            Some("Apple, Inc."),
            Some("iphone"),
            guess(Tv, TypeSource::Service),
            true,
        );
        assert_eq!(g, guess(Router, TypeSource::Gateway));
    }

    #[test]
    fn guess_hostname_rules() {
        let cases = [
            ("Johns-iPhone", Phone),
            ("android-1234", Phone),
            ("Galaxy-S23", Phone),
            ("Pixel-8", Phone),
            ("Redmi-Note-9", Phone),
            ("iPad-Air", Tablet),
            ("Galaxy-Tab-S7", Tablet),
            ("Galaxy-Watch4", Watch),
            ("DESKTOP-7QK2", Pc),
            ("LAPTOP-AB12", Pc),
            ("Janes-MacBook-Pro", Pc),
            ("Camille-PC", Pc),
            ("living-room-tv", Tv),
            ("LivingRoomTV", Tv),
            ("Android-TV-Bedroom", Tv),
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
            ("garage-cam2", Camera),
            ("esp32-cam", Camera),
            ("DiskStation", Server),
            ("home-nas", Server),
            ("ESP_3A4B5C", Iot),
        ];
        for (name, want) in cases {
            assert_eq!(host(name), want, "{name}");
        }
    }

    #[test]
    fn short_words_do_not_match_inside_others() {
        for name in [
            "Camille",
            "stable",
            "Tabatha",
            "spring",
            "echoes",
            "network-switch",
            "macro",
            "brwser",
            "monastery",
            "pcap",
            "host-42",
            "",
        ] {
            assert_eq!(host(name), Unknown, "{name}");
        }
    }

    #[test]
    fn names_that_only_begin_like_a_printers_are_no_printers() {
        for name in ["hpserver", "brwilliam", "HP3C2A9F12"] {
            assert_eq!(host(name), Unknown, "{name}");
        }
    }

    #[test]
    fn what_the_device_says_beats_its_name_and_maker() {
        let g = guess_type(
            Some("Espressif Inc."),
            Some("desktop-x"),
            guess(Speaker, TypeSource::Service),
            false,
        );
        assert_eq!(g, guess(Speaker, TypeSource::Service));
    }

    #[test]
    fn a_shared_service_does_not_beat_the_name() {
        // The Spotify app on a PC advertises itself like a speaker does.
        let g = guess_type(
            None,
            Some("DESKTOP-7QK2"),
            by_service("_spotify-connect._tcp", "", ""),
            false,
        );
        assert_eq!(g, guess(Pc, TypeSource::Hostname));
    }

    #[test]
    fn guess_vendor() {
        for (vendor, want) in [
            ("Espressif Inc.", Iot),
            ("Shelly Europe Ltd.", Iot),
            ("Nintendo Co.,Ltd", Console),
            ("Hangzhou Hikvision Digital Technology Co.,Ltd.", Camera),
            ("Seiko Epson Corporation", Printer),
            ("Intel Corporate", Unknown),
            ("CARLO GAVAZZI LTD", Unknown),
        ] {
            let g = guess_type(Some(vendor), None, TypeGuess::UNKNOWN, false);
            assert_eq!(g.device_type, want, "{vendor}");
        }
        assert_eq!(
            guess_type(None, None, TypeGuess::UNKNOWN, false),
            TypeGuess::UNKNOWN
        );
    }

    #[test]
    fn mdns_services() {
        let of = |service, model, homekit| by_service(service, model, homekit).device_type;
        assert_eq!(of("_googlecast._tcp", "Chromecast", ""), Tv);
        assert_eq!(of("_googlecast._tcp", "Google Home Mini", ""), Speaker);
        assert_eq!(of("_airplay._tcp", "", ""), Tv);
        assert_eq!(of("_ipp._tcp", "", ""), Printer);
        assert_eq!(of("_printer._tcp", "", ""), Printer);
        assert_eq!(of("_companion-link._tcp", "", ""), Phone);
        assert_eq!(of("_hap._tcp", "", "2"), Iot);
        assert_eq!(of("_hap._tcp", "", "17"), Camera);
        assert_eq!(of("_http._tcp", "", ""), Unknown);
    }

    proptest! {
        #[test]
        fn hostnames_never_panic(name in ".{0,300}") {
            let _ = by_hostname(&name);
        }
    }
}
