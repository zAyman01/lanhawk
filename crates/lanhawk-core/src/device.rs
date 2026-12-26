use crate::{Mac, Timestamp};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

/// Reply caps that keep a worst-case reply under the 1 MiB IPC frame. The
/// device list has room for the largest subnet that is swept.
pub const DEVICES_REPLY_MAX: usize = 1024;
pub const PRESENCE_REPLY_MAX: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceId(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceType {
    Router,
    Pc,
    Phone,
    Tablet,
    Tv,
    Printer,
    Speaker,
    Camera,
    Console,
    Watch,
    /// NAS or server.
    Server,
    /// Switch, access point or repeater.
    Network,
    Iot,
    Unknown,
}

/// Where a device type came from, weakest first. A stronger source replaces a
/// weaker one and never the other way round, so sources cannot fight over a
/// device. The numbers are stored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum TypeSource {
    #[default]
    None = 0,
    /// The maker, or a service that several kinds of device advertise.
    Vendor = 1,
    Hostname = 2,
    /// A service or model name that only this kind of device advertises.
    Service = 3,
    Gateway = 4,
    User = 9,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeGuess {
    pub device_type: DeviceType,
    pub source: TypeSource,
}

impl TypeGuess {
    pub const UNKNOWN: TypeGuess = TypeGuess {
        device_type: DeviceType::Unknown,
        source: TypeSource::None,
    };

    /// The one from the stronger source; `self` when both are equal.
    pub fn or(self, other: TypeGuess) -> TypeGuess {
        if other.source > self.source {
            other
        } else {
            self
        }
    }
}

impl Default for TypeGuess {
    fn default() -> Self {
        TypeGuess::UNKNOWN
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationSource {
    Arp,
    Neighbor,
    Mdns,
    Ssdp,
    Netbios,
    SelfAdapter,
}

/// One sighting of a device by a collector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    pub mac: Mac,
    pub ip: IpAddr,
    pub hostname: Option<String>,
    pub vendor: Option<String>,
    /// What the device said about its own kind.
    pub type_hint: TypeGuess,
    pub source: ObservationSource,
}

impl Observation {
    /// Whether this is the PC Lanhawk runs on. It belongs to the user, so it
    /// is trusted from the start.
    pub fn is_this_pc(&self) -> bool {
        self.source == ObservationSource::SelfAdapter
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: DeviceId,
    pub mac: Mac,
    pub private_mac: bool,
    pub ip: Option<IpAddr>,
    pub hostname: Option<String>,
    pub vendor: Option<String>,
    pub device_type: DeviceType,
    /// The user chose the type; guesses no longer change it.
    pub type_by_user: bool,
    pub first_seen: Timestamp,
    pub last_seen: Timestamp,
    pub online: bool,
    pub label: Option<String>,
    pub pinned: bool,
    pub trusted: bool,
    pub merged_into: Option<DeviceId>,
}

impl Device {
    /// Whether address, name, vendor and type are those of `other`.
    pub fn same_details(&self, other: &Device) -> bool {
        self.ip == other.ip
            && self.hostname == other.hostname
            && self.vendor == other.vendor
            && self.device_type == other.device_type
    }
}

/// Result of recording an observation in a registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObserveOutcome {
    pub device: Device,
    pub is_new: bool,
    pub came_online: bool,
    /// Address, name, vendor or type differ from before.
    pub changed: bool,
}
