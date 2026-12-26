//! Native WiFi API wrapper: current link, nearby networks, channel congestion.
//! Used by the app only: Windows gates Wi-Fi details behind the user's
//! location permission, which a service does not have (spec 3).

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(windows)]
pub mod win;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Band {
    #[serde(rename = "2.4")]
    Ghz2_4,
    #[serde(rename = "5")]
    Ghz5,
    #[serde(rename = "6")]
    Ghz6,
}

/// How the current link is protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WifiSecurity {
    /// Anyone can join and listen.
    Open,
    /// Anyone can join, but each link is encrypted.
    EnhancedOpen,
    /// Broken: read in minutes.
    Wep,
    /// WPA, or WPA2 with WPA's old cipher (TKIP).
    Wpa,
    Wpa2,
    Wpa3,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WifiLink {
    pub ssid: Option<String>,
    pub bssid: String,
    pub security: WifiSecurity,
    pub band: Option<Band>,
    pub channel: Option<u16>,
    pub signal_dbm: i32,
    pub signal_quality: u32,
    pub rx_mbps: Option<u32>,
    pub tx_mbps: Option<u32>,
    pub phy: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WifiNetwork {
    pub ssid: Option<String>,
    pub bssid: String,
    pub band: Band,
    pub channel: u16,
    pub rssi_dbm: i32,
    pub secured: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChannelLoad {
    pub band: Band,
    pub channel: u16,
    /// Networks on exactly this channel.
    pub networks: u32,
    /// Other people's networks that share airtime with this channel.
    pub others: u32,
    pub strongest_dbm: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WifiSnapshot {
    pub link: Option<WifiLink>,
    pub nearby: Vec<WifiNetwork>,
    pub congestion: Vec<ChannelLoad>,
    /// The channel with the fewest other networks around, by band. It is the
    /// channel in use when no other is better.
    pub best: BTreeMap<Band, u16>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum WifiStatus {
    Ready(WifiSnapshot),
    NoAdapter,
    /// The adapter exists but its radio is switched off.
    RadioOff,
    LocationDenied,
    Error(String),
}

/// Band and channel number of a centre frequency in kHz (as WLAN reports it).
pub fn channel_of(freq_khz: u32) -> Option<(Band, u16)> {
    if !freq_khz.is_multiple_of(1000) {
        return None;
    }
    let mhz = freq_khz / 1000;
    let (band, base) = match mhz {
        2484 => return Some((Band::Ghz2_4, 14)),
        2412..=2472 => (Band::Ghz2_4, 2407),
        5150..=5895 => (Band::Ghz5, 5000),
        5955..=7115 => (Band::Ghz6, 5950),
        _ => return None,
    };
    let off = mhz - base;
    off.is_multiple_of(5).then_some((band, (off / 5) as u16))
}

/// The protection of a link from its DOT11_AUTH_ALGORITHM and
/// DOT11_CIPHER_ALGORITHM values.
pub fn security_of(auth: i32, cipher: i32) -> WifiSecurity {
    const TKIP: i32 = 2;
    match (auth, cipher) {
        // WEP40, WEP104 and WEP come with either kind of authentication.
        (1 | 2, 1 | 5 | 0x101) => WifiSecurity::Wep,
        (1, 0) => WifiSecurity::Open,
        (10, _) => WifiSecurity::EnhancedOpen,
        (3..=5, _) | (6 | 7, TKIP) => WifiSecurity::Wpa,
        (6 | 7, _) => WifiSecurity::Wpa2,
        (8 | 9 | 11, _) => WifiSecurity::Wpa3,
        _ => WifiSecurity::Unknown,
    }
}

/// WLAN signal quality (0..100) to an approximate dBm (-100..-50).
pub fn quality_to_dbm(q: u32) -> i32 {
    (q.min(100) / 2) as i32 - 100
}

/// SSID bytes from the air to display text: at most 32 bytes, lossy UTF-8,
/// control characters removed. Empty (hidden network) is `None`.
pub fn ssid_text(len: u32, bytes: &[u8]) -> Option<String> {
    let n = (len as usize).min(32).min(bytes.len());
    let text: String = String::from_utf8_lossy(&bytes[..n])
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    (!text.is_empty()).then_some(text)
}

/// First channel of the 80 MHz block that `channel` lies in. Home networks on
/// 5 and 6 GHz are usually that wide and fill their block, whichever of its
/// channels they name.
fn block(band: Band, channel: u16) -> u16 {
    let first = match (band, channel) {
        (Band::Ghz5, 149..) => 149,
        (Band::Ghz5, 100..) => 100,
        (Band::Ghz5, _) => 36,
        (Band::Ghz6 | Band::Ghz2_4, _) => 1,
    };
    first + channel.saturating_sub(first) / 16 * 16
}

fn overlaps(band: Band, a: u16, b: u16) -> bool {
    match band {
        Band::Ghz2_4 => a.abs_diff(b) <= 4,
        Band::Ghz5 | Band::Ghz6 => block(band, a) == block(band, b),
    }
}

/// The network in use, or another access point of it.
fn is_own(n: &WifiNetwork, link: Option<&WifiLink>) -> bool {
    link.is_some_and(|l| n.bssid == l.bssid || (l.ssid.is_some() && n.ssid == l.ssid))
}

/// How many networks of others share airtime with a channel, and the
/// strongest of them.
fn rivals(
    nets: &[WifiNetwork],
    link: Option<&WifiLink>,
    band: Band,
    channel: u16,
) -> (u32, Option<i32>) {
    let others = nets
        .iter()
        .filter(|n| n.band == band && overlaps(band, n.channel, channel) && !is_own(n, link));
    others.fold((0, None), |(count, strongest), n| {
        (count + 1, strongest.max(Some(n.rssi_dbm)))
    })
}

/// Channels worth moving to.
fn candidates(band: Band, nets: &[WifiNetwork]) -> Vec<u16> {
    match band {
        // The only three that do not overlap each other.
        Band::Ghz2_4 => vec![1, 6, 11],
        // The first two blocks are allowed nearly everywhere. The rest depends
        // on the country, so only blocks somebody here uses.
        Band::Ghz5 => {
            let used = nets.iter().filter(|n| n.band == band);
            let used = used.map(|n| block(band, n.channel));
            let mut c: Vec<u16> = used.chain([36, 52]).collect();
            c.sort_unstable();
            c.dedup();
            c
        }
        // The channels clients look at first, in the part of the band that is
        // open in Europe too.
        Band::Ghz6 => vec![5, 21, 37, 53, 69, 85],
    }
}

/// The least crowded channel of each band in use around here.
pub fn best_channels(nets: &[WifiNetwork], link: Option<&WifiLink>) -> BTreeMap<Band, u16> {
    let bands: BTreeSet<Band> = nets.iter().map(|n| n.band).collect();
    let best = |band| {
        let in_use = nets
            .iter()
            .filter(|n| n.band == band && is_own(n, link))
            .max_by_key(|n| (link.is_some_and(|l| n.bssid == l.bssid), n.rssi_dbm))
            .map(|n| n.channel);
        // On equal terms the channel in use wins: moving would not help.
        let choices = in_use.into_iter().chain(candidates(band, nets));
        choices.min_by_key(|c| rivals(nets, link, band, *c))
    };
    bands
        .into_iter()
        .filter_map(|b| Some((b, best(b)?)))
        .collect()
}

/// Per-channel load, sorted by band then channel.
pub fn congestion(nets: &[WifiNetwork], link: Option<&WifiLink>) -> Vec<ChannelLoad> {
    let mut by_channel: BTreeMap<(Band, u16), (u32, i32)> = BTreeMap::new();
    for n in nets {
        let e = by_channel
            .entry((n.band, n.channel))
            .or_insert((0, i32::MIN));
        e.0 += 1;
        e.1 = e.1.max(n.rssi_dbm);
    }
    by_channel
        .into_iter()
        .map(|((band, channel), (networks, strongest_dbm))| ChannelLoad {
            band,
            channel,
            networks,
            others: rivals(nets, link, band, channel).0,
            strongest_dbm,
        })
        .collect()
}

/// Maps a failed WLAN call's return code to what the panel shows.
pub fn status_for_error(code: u32) -> WifiStatus {
    match code {
        // ERROR_ACCESS_DENIED: location permission is off for this app.
        5 => WifiStatus::LocationDenied,
        // ERROR_SERVICE_NOT_ACTIVE: WLAN AutoConfig not running (no Wi-Fi).
        1062 => WifiStatus::NoAdapter,
        // ERROR_NDIS_DOT11_POWER_STATE_INVALID: the Wi-Fi radio is off.
        0x8034_2002 => WifiStatus::RadioOff,
        c => WifiStatus::Error(format!("Wi-Fi API error {c}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn channel_mapping() {
        assert_eq!(channel_of(2_412_000), Some((Band::Ghz2_4, 1)));
        assert_eq!(channel_of(2_484_000), Some((Band::Ghz2_4, 14)));
        assert_eq!(channel_of(5_180_000), Some((Band::Ghz5, 36)));
        assert_eq!(channel_of(5_825_000), Some((Band::Ghz5, 165)));
        assert_eq!(channel_of(5_955_000), Some((Band::Ghz6, 1)));
        assert_eq!(channel_of(6_115_000), Some((Band::Ghz6, 33)));
        assert_eq!(channel_of(3_000_000), None);
        assert_eq!(channel_of(2_412_500), None);
    }

    #[test]
    fn quality_to_dbm_bounds() {
        assert_eq!(quality_to_dbm(0), -100);
        assert_eq!(quality_to_dbm(100), -50);
        assert_eq!(quality_to_dbm(250), -50);
    }

    #[test]
    fn ssid_text_rules() {
        assert_eq!(ssid_text(0, b"home"), None);
        assert_eq!(ssid_text(4, b"home"), Some("home".into()));
        assert_eq!(ssid_text(40, &[b'a'; 40]).unwrap().len(), 32);
        assert_eq!(ssid_text(2, b"\x01a"), Some("a".into()));
        assert_eq!(ssid_text(2, &[0xff, b'a']), Some("\u{fffd}a".into()));
        assert_eq!(ssid_text(1, b"\x01"), None);
    }

    proptest! {
        #[test]
        fn ssid_text_never_panics(len: u32, bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
            let _ = ssid_text(len, &bytes);
        }
    }

    fn net(band: Band, channel: u16, rssi_dbm: i32) -> WifiNetwork {
        WifiNetwork {
            ssid: Some(format!("n{channel}")),
            bssid: format!("00:00:00:00:00:{channel:02x}"),
            band,
            channel,
            rssi_dbm,
            secured: true,
        }
    }

    /// Linked to the network `net` makes for this channel.
    fn link(band: Band, channel: u16) -> WifiLink {
        let n = net(band, channel, -40);
        WifiLink {
            ssid: n.ssid,
            bssid: n.bssid,
            security: WifiSecurity::Wpa2,
            band: Some(band),
            channel: Some(channel),
            signal_dbm: -40,
            signal_quality: 100,
            rx_mbps: None,
            tx_mbps: None,
            phy: String::new(),
        }
    }

    #[test]
    fn security_from_windows_values() {
        use WifiSecurity::*;
        for (auth, cipher, want) in [
            (1, 0, Open),
            (1, 0x101, Wep),
            (2, 5, Wep),
            (4, 2, Wpa),
            (4, 4, Wpa),
            (7, 2, Wpa),
            (7, 4, Wpa2),
            (6, 4, Wpa2),
            (9, 4, Wpa3),
            (8, 9, Wpa3),
            (11, 4, Wpa3),
            (10, 4, EnhancedOpen),
            (-1, 0, Unknown),
            (1, 4, Unknown),
        ] {
            assert_eq!(
                security_of(auth, cipher),
                want,
                "auth {auth} cipher {cipher}"
            );
        }
    }

    #[test]
    fn wide_networks_overlap_within_their_block() {
        let same = |band, a, b| overlaps(band, a, b);
        assert!(same(Band::Ghz5, 36, 48));
        assert!(!same(Band::Ghz5, 48, 52));
        assert!(same(Band::Ghz5, 132, 144));
        assert!(same(Band::Ghz5, 149, 161));
        assert!(!same(Band::Ghz5, 161, 165));
        assert!(same(Band::Ghz6, 1, 13));
        assert!(!same(Band::Ghz6, 13, 17));
        // 20 MHz wide, 5 MHz apart.
        assert!(same(Band::Ghz2_4, 1, 5));
        assert!(!same(Band::Ghz2_4, 1, 6));
    }

    #[test]
    fn own_network_is_no_rival() {
        let named = |ssid: Option<&str>, channel| WifiNetwork {
            ssid: ssid.map(str::to_owned),
            ..net(Band::Ghz5, channel, -40)
        };
        let linked = |ssid: Option<&str>| WifiLink {
            ssid: ssid.map(str::to_owned),
            ..link(Band::Ghz5, 36)
        };
        let rivals =
            |nets: [WifiNetwork; 2], link: Option<&WifiLink>| congestion(&nets, link)[0].others;
        let home = || [named(Some("home"), 36), named(Some("home"), 44)];
        assert_eq!(rivals(home(), None), 2);
        // Both are access points of the network in use.
        assert_eq!(rivals(home(), Some(&linked(Some("home")))), 0);
        // Networks without a name are not one network.
        let hidden = [named(None, 36), named(None, 44)];
        assert_eq!(rivals(hidden, Some(&linked(None))), 1);
    }

    #[test]
    fn best_channel_can_be_an_empty_one() {
        let nets = [net(Band::Ghz5, 36, -50), net(Band::Ghz6, 5, -50)];
        let best = best_channels(&nets, None);
        assert_eq!(best[&Band::Ghz5], 52);
        assert_eq!(best[&Band::Ghz6], 21);
        assert!(!best.contains_key(&Band::Ghz2_4));
    }

    #[test]
    fn upper_5_ghz_channels_only_when_somebody_here_uses_them() {
        let mut nets = vec![
            net(Band::Ghz5, 36, -50),
            net(Band::Ghz5, 40, -60),
            net(Band::Ghz5, 52, -50),
            net(Band::Ghz5, 56, -60),
        ];
        assert_eq!(best_channels(&nets, None)[&Band::Ghz5], 36);
        nets.push(net(Band::Ghz5, 157, -80));
        assert_eq!(best_channels(&nets, None)[&Band::Ghz5], 149);
    }

    #[test]
    fn channel_in_use_stays_when_no_other_is_better() {
        let nets = [
            net(Band::Ghz5, 44, -40),
            net(Band::Ghz2_4, 6, -50),
            net(Band::Ghz2_4, 1, -80),
            net(Band::Ghz2_4, 11, -60),
        ];
        assert_eq!(
            best_channels(&nets, Some(&link(Band::Ghz5, 44)))[&Band::Ghz5],
            44
        );
        // Alone on 6, but on 1 and 11 there is somebody.
        assert_eq!(
            best_channels(&nets, Some(&link(Band::Ghz2_4, 6)))[&Band::Ghz2_4],
            6
        );
        // One rival each: the weaker one disturbs less.
        assert_eq!(best_channels(&nets, None)[&Band::Ghz2_4], 1);
    }

    #[test]
    fn congestion_overlap_on_2_4() {
        let nets = [
            net(Band::Ghz2_4, 1, -40),
            net(Band::Ghz2_4, 3, -70),
            net(Band::Ghz2_4, 6, -60),
            net(Band::Ghz2_4, 11, -80),
            net(Band::Ghz5, 36, -55),
            net(Band::Ghz5, 36, -65),
        ];
        let c = congestion(&nets, None);
        let get = |b, ch| c.iter().find(|l| l.band == b && l.channel == ch).unwrap();
        assert_eq!(get(Band::Ghz2_4, 1).others, 2);
        assert_eq!(get(Band::Ghz2_4, 6).others, 2);
        assert_eq!(get(Band::Ghz2_4, 11).others, 1);
        assert_eq!(get(Band::Ghz2_4, 1).networks, 1);
        let ch36 = get(Band::Ghz5, 36);
        assert_eq!(
            (ch36.networks, ch36.others, ch36.strongest_dbm),
            (2, 2, -55)
        );
        let order: Vec<_> = c.iter().map(|l| (l.band, l.channel)).collect();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted);
    }

    #[test]
    fn error_codes_map_to_status() {
        assert_eq!(status_for_error(5), WifiStatus::LocationDenied);
        assert_eq!(status_for_error(1062), WifiStatus::NoAdapter);
        assert_eq!(status_for_error(0x8034_2002), WifiStatus::RadioOff);
        assert_eq!(
            status_for_error(87),
            WifiStatus::Error("Wi-Fi API error 87".into())
        );
    }

    #[test]
    fn status_json_shape() {
        assert_eq!(
            serde_json::to_value(WifiStatus::LocationDenied).unwrap(),
            serde_json::json!({"type":"location_denied"})
        );
        assert_eq!(serde_json::to_value(Band::Ghz2_4).unwrap(), "2.4");
    }
}
