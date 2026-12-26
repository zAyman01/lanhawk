//! Background listeners (mDNS, SSDP) and the NetBIOS name query.

use crate::identity::{self, Identity};
use crate::netbios::{NbstatInfo, build_nbstat_query, parse_nbstat};
use crate::ssdp::{M_SEARCH, parse_ssdp};
use lanhawk_core::ObservationSource;
use mdns_sd::{ServiceDaemon, ServiceEvent};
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
const SSDP_EVERY: Duration = Duration::from_secs(10);
const SSDP_LISTEN: Duration = Duration::from_secs(3);
const NBSTAT_TIMEOUT: Duration = Duration::from_millis(500);

/// A device heard by a listener, before its MAC is known.
#[derive(Debug, Clone)]
pub struct Hit {
    pub ip: IpAddr,
    pub identity: Identity,
    pub source: ObservationSource,
}

/// Browses every advertised mDNS service type and reports resolved hosts.
pub fn spawn_mdns(tx: mpsc::Sender<Hit>) -> io::Result<(ServiceDaemon, JoinHandle<()>)> {
    let daemon = ServiceDaemon::new().map_err(io::Error::other)?;
    let meta = daemon.browse(MDNS_META).map_err(io::Error::other)?;
    let d = daemon.clone();
    let task = tokio::spawn(async move {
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
    });
    Ok((daemon, task))
}

/// Sends an SSDP search every few seconds and reports responders.
pub fn spawn_ssdp(tx: mpsc::Sender<Hit>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(SSDP_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            match ssdp_search().await {
                Ok(found) => {
                    for (ip, identity) in found {
                        let hit = Hit {
                            ip,
                            identity,
                            source: ObservationSource::Ssdp,
                        };
                        if tx.send(hit).await.is_err() {
                            return;
                        }
                    }
                }
                Err(e) => tracing::debug!(error = %e, "ssdp search failed"),
            }
        }
    })
}

async fn ssdp_search() -> io::Result<HashMap<IpAddr, Identity>> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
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

/// Asks one host for its NetBIOS name table.
pub async fn nbstat(ip: Ipv4Addr, txid: u16) -> Option<NbstatInfo> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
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
