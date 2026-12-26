//! What the scanner reads from Windows and sends into the network.

use super::connected;
use super::iphlp::{arp_sweep, neighbor_table};
use super::listeners::{Hit, Mdns, browse_mdns, nbstat, ssdp_search};
use crate::identity::Identity;
use crate::network::Neighbor;
use crate::subnet::IfInfo;
use lanhawk_core::Mac;
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;

const ARP_CONCURRENCY: usize = 64;

/// Replaceable in tests. All that sends is told which adapter to use: by
/// `src`, this PC's address on it, or by the adapters themselves.
pub trait Lan: Send + Sync + 'static {
    /// Listens until it is dropped.
    type Mdns: Send;

    fn adapters(&self) -> impl Future<Output = Vec<IfInfo>> + Send;
    fn neighbors(&self) -> impl Future<Output = Vec<Neighbor>> + Send;
    fn arp(
        &self,
        targets: Vec<Ipv4Addr>,
        src: Ipv4Addr,
    ) -> impl Future<Output = Vec<(Ipv4Addr, Mac)>> + Send;
    fn nbstat(
        &self,
        ip: Ipv4Addr,
        src: Ipv4Addr,
        txid: u16,
    ) -> impl Future<Output = Option<String>> + Send;
    fn ssdp(&self, src: Ipv4Addr) -> impl Future<Output = HashMap<IpAddr, Identity>> + Send;
    fn mdns(&self, adapters: &[IfInfo], hits: mpsc::Sender<Hit>) -> io::Result<Self::Mdns>;
}

#[derive(Debug, Clone, Copy)]
pub struct Windows;

impl Lan for Windows {
    type Mdns = Mdns;

    async fn adapters(&self) -> Vec<IfInfo> {
        spawn_blocking(connected).await.unwrap_or_default()
    }

    async fn neighbors(&self) -> Vec<Neighbor> {
        match spawn_blocking(neighbor_table).await {
            Ok(Ok(rows)) => rows,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "neighbor table failed");
                Vec::new()
            }
            Err(_) => Vec::new(),
        }
    }

    async fn arp(&self, targets: Vec<Ipv4Addr>, src: Ipv4Addr) -> Vec<(Ipv4Addr, Mac)> {
        arp_sweep(targets, src, ARP_CONCURRENCY).await
    }

    async fn nbstat(&self, ip: Ipv4Addr, src: Ipv4Addr, txid: u16) -> Option<String> {
        nbstat(ip, src, txid).await?.name
    }

    async fn ssdp(&self, src: Ipv4Addr) -> HashMap<IpAddr, Identity> {
        ssdp_search(src).await.unwrap_or_else(|e| {
            tracing::debug!(error = %e, "ssdp search failed");
            HashMap::new()
        })
    }

    fn mdns(&self, adapters: &[IfInfo], hits: mpsc::Sender<Hit>) -> io::Result<Mdns> {
        browse_mdns(adapters, hits)
    }
}
