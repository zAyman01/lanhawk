//! Router adapters: recognize the gateway, pick an adapter, and read clients,
//! per-client traffic, internet totals and port forwards from it (spec 3.2).
//!
//! Everything here talks to the default gateway only. Replies are untrusted
//! input parsed inside a LocalSystem service: no `unsafe`, bounded sizes.

#![forbid(unsafe_code)]

mod ber;
mod detect;
mod digest;
#[cfg(test)]
mod fake;
mod fritzbox;
mod http;
mod igd;
mod mikrotik;
mod net;
mod snmp;
mod soap;
pub mod ssh;
mod xml;
mod zte;

pub use detect::{Choice, Detection, choose, detect};

use async_trait::async_trait;
use lanhawk_core::{
    AdapterKind, Capabilities, Mac, PortForward, RouterClient, RouterCredentials, RouterHint,
    Secret, TrafficCounter, WanCounters,
};
use std::net::{IpAddr, Ipv4Addr};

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
    /// Fingerprint of the SSH host key or TLS key seen at the first login; a
    /// different one is refused.
    pub host_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RouterError {
    #[error("This router needs a login.")]
    NeedsLogin,
    #[error("The router did not accept this login.")]
    AuthFailed,
    /// With the reason, in the router's own words where it gives one.
    #[error("The router refused this login: {0}")]
    Refused(String),
    #[error(
        "The router's identity changed since the last login. If you reinstalled or replaced it, save the login again."
    )]
    HostKeyChanged,
    #[error("The login works, but this user may not {0}.")]
    Forbidden(&'static str),
    #[error("{0} is turned off on the router.")]
    Off(&'static str),
    #[error("Nothing answers on port {0} of the router. The service may be turned off there.")]
    Closed(u16),
    /// Not now; the text says why. It ends without the user.
    #[error("{0}")]
    Later(String),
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
            RouterError::NeedsLogin
                | RouterError::AuthFailed
                | RouterError::Refused(_)
                | RouterError::HostKeyChanged
        )
    }
}

/// One poll. A `None` part is not supported by this router.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RouterReading {
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub uptime_secs: Option<u64>,
    pub clients: Option<Vec<RouterClient>>,
    pub traffic: Option<Vec<TrafficCounter>>,
    pub wan: Option<WanCounters>,
    pub external_ip: Option<IpAddr>,
    pub port_forwards: Option<Vec<PortForward>>,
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

    /// The router's key fingerprint, to be saved with the login.
    fn host_key(&self) -> Option<String> {
        None
    }

    /// Signs out where the router counts visitors. Called before the adapter
    /// is dropped.
    async fn close(&mut self) {}
}

/// Creates the adapter; no traffic until `poll`.
pub fn create(
    kind: AdapterKind,
    gateway: &GatewayInfo,
    login: Option<Login>,
) -> Result<Box<dyn RouterAdapter>, RouterError> {
    let ip = gateway.ip;
    let login = login
        .filter(|l| l.credentials.adapter() == kind)
        .ok_or(RouterError::NeedsLogin);
    let main: Box<dyn RouterAdapter> = match kind {
        AdapterKind::Ssh => Box::new(ssh::Ssh::new(ip, login?)?),
        AdapterKind::Fritzbox => Box::new(fritzbox::FritzBox::new(ip, fritzbox::PORT, login?)?),
        AdapterKind::Mikrotik => Box::new(mikrotik::MikroTik::new(ip, login?)?),
        AdapterKind::Zte => Box::new(zte::Zte::new(ip, zte::PORTS, login?)?),
        AdapterKind::Snmp => Box::new(snmp::Snmp::new(
            (ip, snmp::PORT).into(),
            login.ok().map(|l| l.credentials),
        )?),
        AdapterKind::UpnpIgd => return Ok(Box::new(igd::Igd::new(ip))),
        AdapterKind::Passive => return Ok(Box::new(Passive)),
    };
    Ok(Box::new(igd::WithUpnp::new(main, ip)))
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
