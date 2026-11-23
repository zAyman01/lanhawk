//! Native WiFi API wrapper: current link, nearby networks, channel congestion.
//! Used by the app only: Windows gates Wi-Fi details behind the user's
//! location permission, which a service does not have (spec 3).

use serde::Serialize;
use std::collections::BTreeMap;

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

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WifiLink {
    pub ssid: Option<String>,
    pub bssid: String,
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
    /// Networks that share airtime with this channel (±4 channels on 2.4 GHz).
    pub overlapping: u32,
    pub strongest_dbm: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WifiSnapshot {
    pub link: Option<WifiLink>,
    pub nearby: Vec<WifiNetwork>,
    pub congestion: Vec<ChannelLoad>,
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

fn overlaps(band: Band, a: u16, b: u16) -> bool {
    match band {
        Band::Ghz2_4 => a.abs_diff(b) <= 4,
        Band::Ghz5 | Band::Ghz6 => a == b,
    }
}

/// Per-channel load, sorted by band then channel.
pub fn congestion(nets: &[WifiNetwork]) -> Vec<ChannelLoad> {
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
            overlapping: nets
                .iter()
                .filter(|n| n.band == band && overlaps(band, n.channel, channel))
                .count() as u32,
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
        assert_eq!(ssid_text(40, &[b'a'; 32]).unwrap().len(), 32);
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
        let c = congestion(&nets);
        let get = |b, ch| c.iter().find(|l| l.band == b && l.channel == ch).unwrap();
        assert_eq!(get(Band::Ghz2_4, 1).overlapping, 2);
        assert_eq!(get(Band::Ghz2_4, 6).overlapping, 2);
        assert_eq!(get(Band::Ghz2_4, 11).overlapping, 1);
        assert_eq!(get(Band::Ghz2_4, 1).networks, 1);
        let ch36 = get(Band::Ghz5, 36);
        assert_eq!(
            (ch36.networks, ch36.overlapping, ch36.strongest_dbm),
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
