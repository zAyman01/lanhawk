use crate::{Mac, Timestamp};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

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
    Iot,
    Unknown,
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
    pub type_hint: Option<DeviceType>,
    pub source: ObservationSource,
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
    pub first_seen: Timestamp,
    pub last_seen: Timestamp,
    pub online: bool,
    pub label: Option<String>,
    pub pinned: bool,
    pub trusted: bool,
    pub merged_into: Option<DeviceId>,
}

/// Result of recording an observation in a registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObserveOutcome {
    pub device: Device,
    pub is_new: bool,
    pub came_online: bool,
}
