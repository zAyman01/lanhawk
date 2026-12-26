//! What devices say about themselves: a name and a kind, from mDNS services,
//! SSDP replies and NetBIOS. All of it is LAN input and only a claim.

use crate::ssdp::SsdpInfo;
use crate::typeguess;
use lanhawk_core::{DeviceType, TypeGuess, TypeSource};

/// Longest name kept, in characters.
const NAME_MAX: usize = 64;

/// How well a name serves a person, worst first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NameKind {
    /// The network host name, such as `DESKTOP-7QK2`.
    Host,
    /// A name or model made for people, such as `Living Room TV`.
    Friendly,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    pub name: Option<(NameKind, String)>,
    pub guess: TypeGuess,
}

impl Identity {
    pub fn host(raw: &str) -> Identity {
        Identity {
            name: clean_name(raw).map(|n| (NameKind::Host, n)),
            guess: TypeGuess::UNKNOWN,
        }
    }

    /// Takes what is better in `newer`. Between names of the same kind the
    /// newer one wins: devices get renamed.
    pub fn learn(&mut self, newer: Identity) {
        let keep = match (&self.name, &newer.name) {
            (Some((old, _)), Some((new, _))) => old > new,
            (_, None) => true,
            (None, _) => false,
        };
        if !keep {
            self.name = newer.name;
        }
        self.guess = self.guess.or(newer.guess);
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_ref().map(|(_, n)| n.as_str())
    }
}

/// A name fit for display: no control or text-direction characters, which
/// could disguise it, and not too long.
pub fn clean_name(raw: &str) -> Option<String> {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let name: String = raw.chars().filter(|c| !hidden(*c)).take(NAME_MAX).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// Reads an advertised mDNS service. `host` is the target host, `txt` looks up
/// a key of the TXT record.
pub fn from_service<'a>(
    service_type: &str,
    host: &str,
    txt: impl Fn(&str) -> Option<&'a str>,
) -> Identity {
    let ty = service_type
        .trim_end_matches('.')
        .trim_end_matches(".local");
    let friendly = match ty {
        "_googlecast._tcp" => txt("fn"),
        "_ipp._tcp" | "_ipps._tcp" | "_printer._tcp" | "_pdl-datastream._tcp" => txt("ty"),
        _ => None,
    };
    let host = host.trim_end_matches('.').trim_end_matches(".local");
    let name = friendly
        .and_then(clean_name)
        .map(|n| (NameKind::Friendly, n))
        .or_else(|| {
            let n = clean_name(host).filter(|n| !is_generated(n))?;
            Some((NameKind::Host, n))
        });
    // Apple and others put the hardware model in one of these.
    let model = ["model", "rpMd", "am", "md"].iter().find_map(|k| txt(k));
    Identity {
        name,
        guess: typeguess::by_model(model.unwrap_or_default()).or(typeguess::by_service(
            ty,
            model.unwrap_or_default(),
            txt("ci").unwrap_or_default(),
        )),
    }
}

/// Reads an SSDP reply. Only what is in it: fetching the description it
/// points to would let any device steer a LocalSystem service.
pub fn from_ssdp(info: &SsdpInfo) -> Identity {
    const RULES: &[(&[&str], DeviceType)] = &[
        (
            &["roku", "webos", "lge ", "samsung", "bravia"],
            DeviceType::Tv,
        ),
        (&["sonos", "heos"], DeviceType::Speaker),
        (&["xbox", "playstation"], DeviceType::Console),
        (&["device:printer:"], DeviceType::Printer),
        (&["synology", "qnap"], DeviceType::Server),
        (&["ipbridge", "hue-bridgeid"], DeviceType::Iot),
        (&["hikvision", "networkcamera"], DeviceType::Camera),
        (
            &["internetgatewaydevice", "wlanaccesspointdevice"],
            DeviceType::Network,
        ),
    ];
    let said = [&info.st, &info.server, &info.usn]
        .into_iter()
        .flatten()
        .map(|s| s.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    let guess = RULES
        .iter()
        .find(|(words, _)| words.iter().any(|w| said.contains(w)))
        .map_or(TypeGuess::UNKNOWN, |(_, t)| TypeGuess {
            device_type: *t,
            source: TypeSource::Service,
        });
    Identity { name: None, guess }
}

/// Host names made by a machine say nothing to a person: long runs of hex as
/// Chromecasts have, and the bare `Android` every Android TV uses.
fn is_generated(host: &str) -> bool {
    let hex = host.chars().filter(char::is_ascii_hexdigit).count();
    let digits = host.chars().filter(char::is_ascii_digit).count();
    let only_hex = host
        .chars()
        .all(|c| c.is_ascii_hexdigit() || matches!(c, '-' | '_' | ':'));
    let android = host
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("android"))
        && host[7..]
            .chars()
            .all(|c| c.is_ascii_digit() || c == '-' || c == '_');
    (only_hex && hex >= 12 && digits > 0) || android
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn service(ty: &str, host: &str, txt: &[(&str, &'static str)]) -> Identity {
        from_service(ty, host, |k| {
            txt.iter().find(|(key, _)| *key == k).map(|(_, v)| *v)
        })
    }

    fn kind(i: &Identity) -> DeviceType {
        i.guess.device_type
    }

    #[test]
    fn cast_devices_use_their_friendly_name() {
        let i = service(
            "_googlecast._tcp.local.",
            "a1b2c3d4-e5f6-7890-abcd-ef0123456789.local.",
            &[("fn", "Living Room TV"), ("md", "Chromecast Ultra")],
        );
        assert_eq!(i.name(), Some("Living Room TV"));
        assert_eq!(kind(&i), DeviceType::Tv);
        let speaker = service(
            "_googlecast._tcp.local.",
            "x.local.",
            &[("md", "Nest Audio")],
        );
        assert_eq!(kind(&speaker), DeviceType::Speaker);
    }

    #[test]
    fn printers_use_their_model() {
        let i = service(
            "_ipp._tcp.local.",
            "HP3C2A9F.local.",
            &[("ty", "HP LaserJet M15w")],
        );
        assert_eq!(i.name(), Some("HP LaserJet M15w"));
        assert_eq!(kind(&i), DeviceType::Printer);
    }

    #[test]
    fn apple_models_tell_macs_from_phones() {
        for (model, want) in [
            ("MacBookPro18,3", DeviceType::Pc),
            ("Mac14,2", DeviceType::Pc),
            ("AppleTV6,2", DeviceType::Tv),
            ("AudioAccessory5,1", DeviceType::Speaker),
            ("iPad13,4", DeviceType::Tablet),
        ] {
            let i = from_service("_companion-link._tcp.local.", "x.local.", |k| {
                (k == "rpMd").then_some(model)
            });
            assert_eq!(kind(&i), want, "{model}");
            assert_eq!(i.guess.source, TypeSource::Service);
        }
        // iPhones give no model here.
        let phone = service("_companion-link._tcp.local.", "Johns-iPhone.local.", &[]);
        assert_eq!(phone.name(), Some("Johns-iPhone"));
        assert_eq!(kind(&phone), DeviceType::Phone);
    }

    #[test]
    fn machine_made_host_names_are_not_names() {
        for host in [
            "a1b2c3d4-e5f6-7890-abcd-ef0123456789",
            "0011223344aa",
            "Android",
            "Android-2",
        ] {
            assert_eq!(service("_http._tcp", host, &[]).name(), None, "{host}");
        }
        for host in [
            "nas",
            "Android-TV-Bedroom",
            "facade-decade",
            "cafe12",
            "DESKTOP-7QK2",
        ] {
            assert_eq!(service("_http._tcp", host, &[]).name(), Some(host));
        }
    }

    #[test]
    fn ssdp_replies_hint_at_the_kind() {
        let info = |st: &str, server: &str| SsdpInfo {
            st: Some(st.into()),
            server: Some(server.into()),
            ..SsdpInfo::default()
        };
        let cases = [
            (info("roku:ecp", "Roku/12.5 UPnP/1.0"), DeviceType::Tv),
            (
                info("x", "Linux UPnP/1.0 Sonos/80.1-55014"),
                DeviceType::Speaker,
            ),
            (
                info("urn:schemas-upnp-org:device:InternetGatewayDevice:1", "x"),
                DeviceType::Network,
            ),
            (info("upnp:rootdevice", "Linux/5.4"), DeviceType::Unknown),
        ];
        for (i, want) in cases {
            assert_eq!(kind(&from_ssdp(&i)), want, "{i:?}");
        }
    }

    #[test]
    fn better_names_and_newer_ones_win() {
        let named = |kind, n: &str| Identity {
            name: Some((kind, n.into())),
            guess: TypeGuess::UNKNOWN,
        };
        let mut i = Identity::host("Android-TV-1");
        i.learn(named(NameKind::Friendly, "Bedroom TV"));
        i.learn(Identity::host("Android-TV-1"));
        i.learn(Identity::default());
        assert_eq!(i.name(), Some("Bedroom TV"));
        i.learn(named(NameKind::Friendly, "Kitchen TV"));
        assert_eq!(i.name(), Some("Kitchen TV"));
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name(" a\u{7}b\u{202e}c \n").as_deref(), Some("abc"));
        assert_eq!(clean_name("\u{200b} \u{0}"), None);
        assert_eq!(clean_name(&"é".repeat(300)).unwrap().chars().count(), 64);
    }

    proptest! {
        #[test]
        fn services_never_panic(ty in ".{0,80}", host in ".{0,300}", v in ".{0,300}") {
            let i = from_service(&ty, &host, |_| Some(v.as_str()));
            if let Some(n) = i.name() {
                prop_assert!(n.chars().count() <= 64 && !n.chars().any(char::is_control));
            }
        }
    }
}
