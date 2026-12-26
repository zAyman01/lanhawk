//! What devices say about themselves: mDNS, SSDP and the NetBIOS name query.

use crate::identity::{self, Identity};
use crate::netbios::{NbstatInfo, build_nbstat_query, parse_nbstat};
use crate::ssdp::{M_SEARCH, parse_ssdp};
use crate::subnet::IfInfo;
use lanhawk_core::ObservationSource;
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent};
use socket2::SockRef;
use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const MDNS_META: &str = "_services._dns-sd._udp.local.";
const MAX_SERVICE_TYPES: usize = 64;
const SSDP_ADDR: (Ipv4Addr, u16) = (Ipv4Addr::new(239, 255, 255, 250), 1900);
const SSDP_LISTEN: Duration = Duration::from_secs(3);
const NBSTAT_TIMEOUT: Duration = Duration::from_millis(500);

/// A device heard by a listener, before its MAC is known.
#[derive(Debug, Clone)]
pub struct Hit {
    pub ip: IpAddr,
    pub identity: Identity,
    pub source: ObservationSource,
}

/// Listens until it is dropped.
pub struct Mdns {
    daemon: ServiceDaemon,
    task: JoinHandle<()>,
}

impl std::fmt::Debug for Mdns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mdns").finish_non_exhaustive()
    }
}

impl Drop for Mdns {
    fn drop(&mut self) {
        self.task.abort();
        if let Err(e) = self.daemon.shutdown() {
            tracing::warn!(error = %e, "mDNS did not stop");
        }
    }
}

/// Browses every mDNS service type advertised on the networks of `adapters`
/// and reports resolved hosts.
pub fn browse_mdns(adapters: &[IfInfo], tx: mpsc::Sender<Hit>) -> io::Result<Mdns> {
    let daemon = ServiceDaemon::new().map_err(io::Error::other)?;
    match browse_on(&daemon, adapters, tx) {
        Ok(task) => Ok(Mdns { daemon, task }),
        Err(e) => {
            let _ = daemon.shutdown();
            Err(io::Error::other(e))
        }
    }
}

fn browse_on(
    daemon: &ServiceDaemon,
    adapters: &[IfInfo],
    tx: mpsc::Sender<Hit>,
) -> mdns_sd::Result<JoinHandle<()>> {
    // By itself it would take in every network this PC joins, and ask there
    // at once.
    daemon.set_ip_check_interval(0)?;
    daemon.disable_interface(IfKind::All)?;
    let on: Vec<IfKind> = adapters
        .iter()
        .flat_map(|a| [IfKind::IndexV4(a.index), IfKind::IndexV6(a.index)])
        .collect();
    daemon.enable_interface(on)?;
    let meta = daemon.browse(MDNS_META)?;
    let d = daemon.clone();
    Ok(tokio::spawn(async move {
        let mut types = HashSet::new();
        while let Ok(ev) = meta.recv_async().await {
            let ServiceEvent::ServiceFound(_, ty) = ev else {
                continue;
            };
            if types.len() >= MAX_SERVICE_TYPES || !types.insert(ty.clone()) {
                continue;
            }
            let Ok(rx) = d.browse(&ty) else { continue };
            let tx = tx.clone();
            tokio::spawn(async move {
                while let Ok(ev) = rx.recv_async().await {
                    let ServiceEvent::ServiceResolved(svc) = ev else {
                        continue;
                    };
                    let identity = identity::from_service(&ty, &svc.host, |key| {
                        svc.txt_properties.get_property_val_str(key)
                    });
                    for a in &svc.addresses {
                        let ip = a.to_ip_addr();
                        if ip.is_ipv4() {
                            let hit = Hit {
                                ip,
                                identity: identity.clone(),
                                source: ObservationSource::Mdns,
                            };
                            if tx.send(hit).await.is_err() {
                                return;
                            }
                        }
                    }
                }
            });
        }
    }))
}

/// Searches for UPnP devices on the network of this PC's address `src`.
pub async fn ssdp_search(src: Ipv4Addr) -> io::Result<HashMap<IpAddr, Identity>> {
    let sock = UdpSocket::bind((src, 0)).await?;
    // Multicast has its own choice of adapter.
    SockRef::from(&sock).set_multicast_if_v4(&src)?;
    sock.send_to(M_SEARCH, SSDP_ADDR).await?;
    let mut found: HashMap<IpAddr, Identity> = HashMap::new();
    let mut buf = vec![0u8; 8 * 1024];
    let deadline = tokio::time::Instant::now() + SSDP_LISTEN;
    while let Ok(Ok((n, from))) = tokio::time::timeout_at(deadline, sock.recv_from(&mut buf)).await
    {
        if let Some(info) = parse_ssdp(&buf[..n]) {
            found
                .entry(from.ip())
                .or_default()
                .learn(identity::from_ssdp(&info));
        }
    }
    Ok(found)
}

/// Asks one host for its NetBIOS name table, from this PC's address `src`.
pub async fn nbstat(ip: Ipv4Addr, src: Ipv4Addr, txid: u16) -> Option<NbstatInfo> {
    let sock = UdpSocket::bind((src, 0)).await.ok()?;
    let target = SocketAddr::from((ip, 137));
    sock.send_to(&build_nbstat_query(txid), target).await.ok()?;
    let mut buf = [0u8; 1024];
    let deadline = tokio::time::Instant::now() + NBSTAT_TIMEOUT;
    loop {
        let (n, from) = tokio::time::timeout_at(deadline, sock.recv_from(&mut buf))
            .await
            .ok()?
            .ok()?;
        if from.ip() == IpAddr::V4(ip) {
            return parse_nbstat(&buf[..n], txid);
        }
    }
}
