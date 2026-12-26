//! Router adapters: what was detected, what it can do, and its login (spec 3.2).

use crate::{ByteCounts, DeviceId, Mac, Timestamp};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr};

/// Length caps for router logins (bytes).
pub const ROUTER_USERNAME_MAX: usize = 64;
pub const ROUTER_SECRET_MAX: usize = 256;
/// SNMPv3 passwords shorter than this are invalid (RFC 3414 11.2).
pub const SNMP_PASSWORD_MIN: usize = 8;
/// Most port forwards read from a router, and the longest description kept.
pub const PORT_FORWARDS_MAX: usize = 64;
pub const PORT_FORWARD_TEXT_MAX: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterKind {
    /// Linux firmwares with SSH: OpenWrt, ASUSWRT, DD-WRT, FreshTomato.
    /// Called `openwrt` before protocol 5; stored settings still say so.
    #[serde(alias = "openwrt")]
    Ssh,
    /// FRITZ!Box, over TR-064.
    Fritzbox,
    /// MikroTik RouterOS, over its API.
    Mikrotik,
    /// ZTE home routers, over their web page.
    Zte,
    Snmp,
    UpnpIgd,
    /// No router access; always available.
    Passive,
}

/// What the active adapter offers. The UI hides whatever is false.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub list_clients: bool,
    pub client_traffic: bool,
    pub wan_totals: bool,
    pub read_config: bool,
    pub write_config: bool,
    pub reboot: bool,
}

/// A password, community string or key. Never printed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnmpAuth {
    Sha1,
    Sha256,
}

/// A router login as the user enters it. Sent once to the helper, never back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum RouterCredentials {
    SshPassword {
        username: String,
        password: Secret,
        port: u16,
    },
    /// Uses the key Lanhawk generated for this router.
    SshKey {
        username: String,
        port: u16,
    },
    SnmpCommunity {
        community: Secret,
    },
    /// SNMPv3 with authentication; AES-128 privacy when `privacy` is set.
    SnmpUser {
        username: String,
        auth: SnmpAuth,
        password: Secret,
        privacy: Option<Secret>,
    },
    Fritzbox {
        username: String,
        password: Secret,
    },
    Mikrotik {
        username: String,
        password: Secret,
        port: u16,
        /// The API-SSL service instead of the readable one.
        tls: bool,
    },
    Zte {
        username: String,
        password: Secret,
    },
}

impl RouterCredentials {
    pub fn adapter(&self) -> AdapterKind {
        match self {
            RouterCredentials::SshPassword { .. } | RouterCredentials::SshKey { .. } => {
                AdapterKind::Ssh
            }
            RouterCredentials::SnmpCommunity { .. } | RouterCredentials::SnmpUser { .. } => {
                AdapterKind::Snmp
            }
            RouterCredentials::Fritzbox { .. } => AdapterKind::Fritzbox,
            RouterCredentials::Mikrotik { .. } => AdapterKind::Mikrotik,
            RouterCredentials::Zte { .. } => AdapterKind::Zte,
        }
    }
}

/// One adapter that recognized the gateway.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DetectedAdapter {
    pub kind: AdapterKind,
    /// 0..1; higher wins.
    pub confidence: f64,
    pub needs_credentials: bool,
    /// What gave it away, e.g. a model name.
    pub detail: Option<String>,
}

/// Something the user can do to get more from this router.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouterHint {
    /// A router that needs a login was recognized, but none is saved.
    AddLogin,
    /// Logged in, but `nlbwmon` is missing or not running.
    InstallNlbwmon,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WanRate {
    pub down_bps: f64,
    pub up_bps: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortProtocol {
    Tcp,
    Udp,
    Both,
}

/// A port the router passes from the internet to a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortForward {
    pub protocol: PortProtocol,
    /// First and last port open to the internet; the same for a single one.
    pub external: (u16, u16),
    /// The device's port; the first one of a range.
    pub internal_port: u16,
    pub internal_ip: Option<IpAddr>,
    pub description: String,
    pub enabled: bool,
}

/// How the router's own settings page answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdminPage {
    /// Only without encryption.
    Http,
    /// With encryption, whether or not plain HTTP answers too.
    Https,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouterStatus {
    pub gateway: Option<IpAddr>,
    /// Detection or a first login is running.
    pub checking: bool,
    pub adapter: AdapterKind,
    pub capabilities: Capabilities,
    pub detected: Vec<DetectedAdapter>,
    /// The adapter the saved login for this router belongs to.
    pub login: Option<AdapterKind>,
    /// Who the router's network card is registered to.
    pub maker: Option<String>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    /// Since the router last started.
    pub uptime_secs: Option<u64>,
    /// The address the router has on the internet side.
    pub external_ip: Option<IpAddr>,
    /// `None` when the router does not tell.
    pub port_forwards: Option<Vec<PortForward>>,
    /// `None` when no page was found.
    pub admin_page: Option<AdminPage>,
    /// The router answers SNMP to anyone who says "public".
    pub snmp_public: bool,
    /// Devices the router reports on its network.
    pub clients: Option<u32>,
    /// Whole-network internet rate over the last poll.
    pub wan: Option<WanRate>,
    pub hint: Option<RouterHint>,
    pub error: Option<String>,
    pub polled_at: Option<Timestamp>,
}

impl Default for RouterStatus {
    fn default() -> Self {
        RouterStatus {
            gateway: None,
            checking: false,
            adapter: AdapterKind::Passive,
            capabilities: Capabilities::default(),
            detected: Vec::new(),
            login: None,
            maker: None,
            model: None,
            firmware: None,
            uptime_secs: None,
            external_ip: None,
            port_forwards: None,
            admin_page: None,
            snmp_public: false,
            clients: None,
            wan: None,
            hint: None,
            error: None,
            polled_at: None,
        }
    }
}

/// A client the router knows about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouterClient {
    pub mac: Mac,
    pub ip: Option<Ipv4Addr>,
    pub name: Option<String>,
    /// Connected now, not only remembered by the router.
    pub online: bool,
}

/// Cumulative bytes of one client, seen from the client: `rx` is download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrafficCounter {
    pub mac: Mac,
    pub rx: u64,
    pub tx: u64,
}

/// Cumulative bytes on the router's internet interface.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WanCounters {
    pub rx: u64,
    pub tx: u64,
    /// How long the router, or its internet connection, has been up.
    pub uptime_secs: Option<u64>,
}

impl WanCounters {
    /// Bytes moved since `prev`, read `elapsed_secs` earlier. A counter that
    /// started over counts as zero.
    pub fn moved_since(&self, prev: &WanCounters, elapsed_secs: u64) -> ByteCounts {
        let (rx, tx) = self.moved(prev, elapsed_secs);
        ByteCounts {
            bytes_in: rx.unwrap_or(0),
            bytes_out: tx.unwrap_or(0),
        }
    }

    /// Average speed since `prev`; `None` when a counter started over.
    pub fn rate_since(&self, prev: &WanCounters, secs: f64) -> Option<WanRate> {
        let (rx, tx) = self.moved(prev, secs as u64);
        let bps = |bytes: u64| bytes as f64 * 8.0 / secs;
        Some(WanRate {
            down_bps: bps(rx?),
            up_bps: bps(tx?),
        })
    }

    /// Received and sent bytes since `prev`. A counter that fell started over
    /// (`None`). The exception is a 32-bit counter that wrapped: the router
    /// stayed up for the whole time between the two reads, and the other
    /// counter did not fall. A new connection makes both fall.
    fn moved(&self, prev: &WanCounters, elapsed_secs: u64) -> (Option<u64>, Option<u64>) {
        /// Reads are not instant, and uptimes are whole seconds.
        const SLACK_SECS: u64 = 5;
        const WRAP: u64 = 1 << 32;
        let stayed_up = matches!(
            (prev.uptime_secs, self.uptime_secs),
            (Some(before), Some(now))
                if now.saturating_add(SLACK_SECS) >= before.saturating_add(elapsed_secs)
        );
        let restarted = self.rx < prev.rx && self.tx < prev.tx;
        let moved = |before: u64, now: u64| match now.checked_sub(before) {
            None if stayed_up && !restarted && before < WRAP => Some(WRAP - before + now),
            moved => moved,
        };
        (moved(prev.rx, self.rx), moved(prev.tx, self.tx))
    }
}

/// One device's bytes over a range or a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceUsage {
    pub device_id: DeviceId,
    pub bytes_in: u64,
    pub bytes_out: u64,
}

/// Per-device deltas for one local hour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceUsageTick {
    /// When the router was read.
    pub at: Timestamp,
    /// Start of the local hour the bytes belong to. A long gap between two
    /// reads yields one tick per hour, all with the same `at`.
    pub hour: Timestamp,
    pub devices: Vec<DeviceUsage>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_debug_is_redacted() {
        let c = RouterCredentials::SshPassword {
            username: "root".into(),
            password: Secret("hunter2".into()),
            port: 22,
        };
        let shown = format!("{c:?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("root"));
    }

    #[test]
    fn credentials_json_shape() {
        let c = RouterCredentials::SnmpCommunity {
            community: Secret("public".into()),
        };
        assert_eq!(
            serde_json::to_value(&c).unwrap(),
            serde_json::json!({"type":"snmp_community","data":{"community":"public"}})
        );
        assert_eq!(c.adapter(), AdapterKind::Snmp);
    }

    #[test]
    fn adapter_names_and_the_old_one() {
        assert_eq!(
            serde_json::to_value(AdapterKind::Ssh).unwrap(),
            serde_json::json!("ssh")
        );
        let old: AdapterKind = serde_json::from_value(serde_json::json!("openwrt")).unwrap();
        assert_eq!(old, AdapterKind::Ssh);
    }

    fn wan(rx: u64, uptime_secs: Option<u64>) -> WanCounters {
        WanCounters {
            rx,
            tx: 0,
            uptime_secs,
        }
    }

    #[test]
    fn wan_counter_growth() {
        let moved = wan(900, None).moved_since(&wan(400, None), 60);
        assert_eq!((moved.bytes_in, moved.bytes_out), (500, 0));
    }

    #[test]
    fn wrapped_counter_counts_across_the_wrap() {
        let before = wan(u64::from(u32::MAX) - 99, Some(1_000));
        assert_eq!(wan(400, Some(1_060)).moved_since(&before, 60).bytes_in, 500);
        // The router's clock and this PC's do not tick exactly alike.
        assert_eq!(wan(400, Some(1_057)).moved_since(&before, 60).bytes_in, 500);
    }

    #[test]
    fn counter_that_started_over_counts_as_zero() {
        let near_wrap = u64::from(u32::MAX) - 99;
        for (before, now, why) in [
            (wan(near_wrap, Some(1_000)), wan(400, Some(30)), "reconnect"),
            (
                wan(near_wrap, Some(0)),
                wan(400, Some(0)),
                "uptime always 0",
            ),
            (wan(near_wrap, None), wan(400, None), "uptime unknown"),
            (wan(1 << 40, Some(1_000)), wan(400, Some(1_060)), "64-bit"),
        ] {
            assert_eq!(now.moved_since(&before, 60).bytes_in, 0, "{why}");
        }
        // Up again for longer than before, but not for the whole gap.
        let slept = wan(400, Some(3_600)).moved_since(&wan(near_wrap, Some(1_800)), 28_800);
        assert_eq!(slept.bytes_in, 0);
    }

    #[test]
    fn rate_is_unknown_when_a_counter_started_over() {
        let before = wan(4_000, Some(1_000));
        let rate = wan(5_000, Some(1_010)).rate_since(&before, 10.0).unwrap();
        assert_eq!((rate.down_bps, rate.up_bps), (800.0, 0.0));
        assert_eq!(wan(5, Some(2)).rate_since(&before, 10.0), None);
        let near_wrap = wan(u64::from(u32::MAX) - 99, Some(1_000));
        let rate = wan(400, Some(1_010)).rate_since(&near_wrap, 10.0).unwrap();
        assert_eq!(rate.down_bps, 400.0);
    }

    #[test]
    fn a_new_connection_makes_both_counters_fall() {
        let read = |rx, tx, up| WanCounters {
            rx,
            tx,
            uptime_secs: Some(up),
        };
        let before = read(u64::from(u32::MAX) - 99, 9_000, 1_000);
        let moved = read(400, 90, 1_060).moved_since(&before, 60);
        assert_eq!((moved.bytes_in, moved.bytes_out), (0, 0));
    }

    #[test]
    fn router_status_json_shape() {
        let v = serde_json::to_value(RouterStatus::default()).unwrap();
        assert_eq!(v["adapter"], "passive");
        assert_eq!(v["capabilities"]["client_traffic"], false);
        assert_eq!(v["gateway"], serde_json::Value::Null);
    }
}
