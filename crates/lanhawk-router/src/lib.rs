//! Router adapters: recognize the gateway, pick an adapter, and read clients,
//! per-client traffic and internet totals from it (spec 3.2).
//!
//! Everything here talks to the default gateway only. Replies are untrusted
//! input parsed inside a LocalSystem service: no `unsafe`, bounded sizes.

#![forbid(unsafe_code)]

mod detect;
mod http;
mod igd;
pub mod openwrt;
mod snmp;
mod xml;

pub use detect::{Choice, choose, detect};

use async_trait::async_trait;
use lanhawk_core::{
    AdapterKind, Capabilities, Mac, RouterClient, RouterCredentials, RouterHint, Secret,
    TrafficCounter, WanCounters,
};
use std::net::Ipv4Addr;

/// The default gateway. Its MAC identifies the network a login belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GatewayInfo {
    pub ip: Ipv4Addr,
    pub mac: Mac,
}

/// A saved login for one gateway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub credentials: RouterCredentials,
    /// OpenSSH private key for `RouterCredentials::SshKey`.
    pub ssh_key: Option<Secret>,
    /// Fingerprint seen at the first login; a different one is refused.
    pub host_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RouterError {
    #[error("This router needs a login.")]
    NeedsLogin,
    #[error("The router did not accept this login.")]
    AuthFailed,
    #[error(
        "The router's identity changed since the last login. If you reinstalled or replaced it, save the login again."
    )]
    HostKeyChanged,
    #[error("The router did not answer: {0}")]
    Unreachable(String),
    #[error("Unexpected answer from the router: {0}")]
    Protocol(String),
}

impl RouterError {
    /// Retrying cannot help until the user changes something, and repeated
    /// failed logins can lock the PC out of the router.
    pub fn is_permanent(&self) -> bool {
        matches!(
            self,
            RouterError::NeedsLogin | RouterError::AuthFailed | RouterError::HostKeyChanged
        )
    }
}

/// One poll. A `None` part is not supported by this router.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RouterReading {
    pub model: Option<String>,
    pub clients: Option<Vec<RouterClient>>,
    pub traffic: Option<Vec<TrafficCounter>>,
    pub wan: Option<WanCounters>,
    pub hint: Option<RouterHint>,
}

impl RouterReading {
    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            list_clients: self.clients.is_some(),
            client_traffic: self.traffic.is_some(),
            wan_totals: self.wan.is_some(),
            ..Capabilities::default()
        }
    }
}

#[async_trait]
pub trait RouterAdapter: Send {
    fn kind(&self) -> AdapterKind;

    /// Reads everything this router offers. Connects on first use and again
    /// after a dropped connection.
    async fn poll(&mut self) -> Result<RouterReading, RouterError>;

    /// The SSH host key fingerprint seen, to be saved with the login.
    fn host_key(&self) -> Option<String> {
        None
    }
}

/// Creates the adapter; no traffic until `poll`.
pub fn create(
    kind: AdapterKind,
    gateway: &GatewayInfo,
    login: Option<Login>,
) -> Result<Box<dyn RouterAdapter>, RouterError> {
    let login = login.filter(|l| l.credentials.adapter() == kind);
    Ok(match kind {
        AdapterKind::Openwrt => Box::new(openwrt::OpenWrt::new(
            gateway.ip,
            login.ok_or(RouterError::NeedsLogin)?,
        )?),
        AdapterKind::Snmp => Box::new(snmp::Snmp::new(
            (gateway.ip, snmp::PORT).into(),
            login.map(|l| l.credentials),
        )?),
        AdapterKind::UpnpIgd => Box::new(igd::Igd::new(gateway.ip)?),
        AdapterKind::Passive => Box::new(Passive),
    })
}

/// No router access: discovery uses the PC's own scans.
struct Passive;

#[async_trait]
impl RouterAdapter for Passive {
    fn kind(&self) -> AdapterKind {
        AdapterKind::Passive
    }

    async fn poll(&mut self) -> Result<RouterReading, RouterError> {
        Ok(RouterReading::default())
    }
}
