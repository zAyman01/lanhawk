//! The networks this PC is on, and whether the user lets Lanhawk scan them.

use crate::Mac;
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;

/// The default gateway, which a network is known by. Both addresses, because
/// one switch can use the same MAC address for all its subnets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GatewayInfo {
    pub ip: Ipv4Addr,
    pub mac: Mac,
}

/// A network this PC is on now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Network {
    pub gateway: GatewayInfo,
    /// The adapters that connect to it, by their names in Windows.
    pub adapters: Vec<String>,
    /// The user's answer: scan it, or leave it alone. `None` until there is
    /// one, and nothing is scanned until it is yes.
    pub scan: Option<bool>,
}
