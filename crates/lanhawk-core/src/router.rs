//! Router adapters: what was detected, what it can do, and its login (spec 3.2).

use crate::{DeviceId, Mac, Timestamp};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr};

/// Length caps for router logins (bytes).
pub const ROUTER_USERNAME_MAX: usize = 64;
pub const ROUTER_SECRET_MAX: usize = 256;
/// SNMPv3 passwords shorter than this are invalid (RFC 3414 11.2).
pub const SNMP_PASSWORD_MIN: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterKind {
    Openwrt,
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
}

impl RouterCredentials {
    pub fn adapter(&self) -> AdapterKind {
        match self {
            RouterCredentials::SshPassword { .. } | RouterCredentials::SshKey { .. } => {
                AdapterKind::Openwrt
            }
            RouterCredentials::SnmpCommunity { .. } | RouterCredentials::SnmpUser { .. } => {
                AdapterKind::Snmp
            }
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
    /// OpenWrt recognized but no login saved.
    AddLogin,
    /// Logged in, but `nlbwmon` is missing or not running.
    InstallNlbwmon,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WanRate {
    pub down_bps: f64,
    pub up_bps: f64,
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
    pub model: Option<String>,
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
            model: None,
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
}

/// Cumulative bytes of one client, seen from the client: `rx` is download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrafficCounter {
    pub mac: Mac,
    pub rx: u64,
    pub tx: u64,
}

/// Cumulative bytes on the router's internet interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WanCounters {
    pub rx: u64,
    pub tx: u64,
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
    fn router_status_json_shape() {
        let v = serde_json::to_value(RouterStatus::default()).unwrap();
        assert_eq!(v["adapter"], "passive");
        assert_eq!(v["capabilities"]["client_traffic"], false);
        assert_eq!(v["gateway"], serde_json::Value::Null);
    }
}
