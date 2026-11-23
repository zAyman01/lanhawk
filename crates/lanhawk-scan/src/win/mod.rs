//! Windows scanner: ARP sweep + neighbor table every sweep, mDNS and SSDP
//! listeners in the background, NetBIOS names for hosts without one.

pub mod iphlp;
pub mod listeners;

use crate::ScanReport;
use crate::subnet::{Ipv4Net, dns_servers, select_interfaces, sweep_targets};
use iphlp::{arp_sweep, interfaces, neighbor_table, send_arp};
use lanhawk_core::{DeviceType, Mac, Observation, ObservationSource, Timestamp};
use listeners::{Hit, nbstat, spawn_mdns, spawn_ssdp};
use mdns_sd::ServiceDaemon;
use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinHandle;

const ARP_CONCURRENCY: usize = 64;
const NBSTAT_CONCURRENCY: usize = 32;
/// Hosts that did not answer NetBIOS are not asked again for this long.
const NBSTAT_RETRY_AFTER: Duration = Duration::from_secs(600);
/// Listener hits are batched into one partial report per window.
const HIT_DEBOUNCE: Duration = Duration::from_secs(2);

#[derive(Debug, Default)]
struct Names {
    /// Hostname and type hint learned from mDNS or NetBIOS, by address.
    by_ip: HashMap<IpAddr, (Option<String>, Option<DeviceType>)>,
    /// When a NetBIOS query last went unanswered.
    nbstat_miss: HashMap<IpAddr, Instant>,
}

pub struct Scanner {
    names: Arc<Mutex<Names>>,
    /// Addresses the last sweep covered; listener hits outside are dropped.
    scope: Arc<Mutex<HashSet<Ipv4Addr>>>,
    gateways: Mutex<Vec<IpAddr>>,
    dns: Mutex<Vec<Ipv4Addr>>,
    mdns: Option<ServiceDaemon>,
    tasks: Vec<JoinHandle<()>>,
}

impl std::fmt::Debug for Scanner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scanner").finish_non_exhaustive()
    }
}

impl Drop for Scanner {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        if let Some(d) = self.mdns.take() {
            let _ = d.shutdown();
        }
    }
}

impl Scanner {
    /// Starts the listeners. Partial reports from them arrive on the receiver.
    pub async fn start() -> io::Result<(Scanner, mpsc::Receiver<ScanReport>)> {
        let (hit_tx, hit_rx) = mpsc::channel::<Hit>(1024);
        let (report_tx, report_rx) = mpsc::channel(64);
        let names = Arc::new(Mutex::new(Names::default()));
        let scope = Arc::new(Mutex::new(HashSet::new()));
        let mut tasks = vec![spawn_ssdp(hit_tx.clone())];
        let mdns = match spawn_mdns(hit_tx) {
            Ok((daemon, task)) => {
                tasks.push(task);
                Some(daemon)
            }
            Err(e) => {
                tracing::warn!(error = %e, "mDNS unavailable");
                None
            }
        };
        tasks.push(tokio::spawn(batch_hits(
            hit_rx,
            names.clone(),
            scope.clone(),
            report_tx,
        )));
        let scanner = Scanner {
            names,
            scope,
            gateways: Mutex::new(Vec::new()),
            dns: Mutex::new(Vec::new()),
            mdns,
            tasks,
        };
        Ok((scanner, report_rx))
    }

    /// DNS servers of the interfaces the last sweep covered.
    pub fn dns_servers(&self) -> Vec<Ipv4Addr> {
        self.dns.lock().expect("dns lock").clone()
    }

    /// Default gateways seen by the last sweep.
    pub fn gateways(&self) -> Vec<IpAddr> {
        self.gateways.lock().expect("gateways lock").clone()
    }

    /// Full sweep of every selected interface's subnet.
    pub async fn sweep(&self) -> ScanReport {
        let at = Timestamp::now();
        let ifs = tokio::task::spawn_blocking(interfaces)
            .await
            .ok()
            .and_then(|r| {
                r.map_err(|e| tracing::warn!(error = %e, "adapter list failed"))
                    .ok()
            })
            .unwrap_or_default();
        let selected = select_interfaces(&ifs);
        *self.gateways.lock().expect("gateways lock") = selected
            .iter()
            .filter_map(|i| i.gateway.map(IpAddr::V4))
            .collect();
        *self.dns.lock().expect("dns lock") = dns_servers(&selected);
        let neighbors = tokio::task::spawn_blocking(neighbor_table)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        let me = std::env::var("COMPUTERNAME").ok();

        let mut found: HashMap<Mac, Observation> = HashMap::new();
        let mut scope = HashSet::new();
        for iface in &selected {
            for net in iface.ipv4.iter().copied().filter(|n| n.prefix < 31) {
                let targets = sweep_targets(net);
                scope.extend(targets.iter().copied());
                scope.insert(net.addr);
                for (ip, mac) in arp_sweep(targets, net.addr, ARP_CONCURRENCY).await {
                    found.insert(
                        mac,
                        observation(mac, IpAddr::V4(ip), ObservationSource::Arp),
                    );
                }
                // Only confirmed-reachable cache entries: stale ones would keep
                // departed devices online forever.
                for n in neighbors
                    .iter()
                    .filter(|n| n.reachable && n.if_index == iface.index && in_net(net, n.ip))
                {
                    found
                        .entry(n.mac)
                        .or_insert_with(|| observation(n.mac, n.ip, ObservationSource::Neighbor));
                }
                if let Some(mac) = iface.mac {
                    let mut o =
                        observation(mac, IpAddr::V4(net.addr), ObservationSource::SelfAdapter);
                    o.hostname.clone_from(&me);
                    o.type_hint = Some(DeviceType::Pc);
                    found.insert(mac, o);
                }
            }
        }
        *self.scope.lock().expect("scope lock") = scope;
        let mut observations: Vec<Observation> = found.into_values().collect();
        self.enrich(&mut observations).await;
        ScanReport {
            observations,
            complete_sweep: true,
            at,
        }
    }

    /// Fills hostnames from the mDNS cache, then NetBIOS for the rest.
    async fn enrich(&self, observations: &mut [Observation]) {
        let ask: Vec<Ipv4Addr> = {
            let names = self.names.lock().expect("names lock");
            let now = Instant::now();
            observations
                .iter_mut()
                .filter_map(|o| {
                    if let Some((host, hint)) = names.by_ip.get(&o.ip) {
                        if o.hostname.is_none() {
                            o.hostname.clone_from(host);
                        }
                        o.type_hint = o.type_hint.or(*hint);
                    }
                    let recently_missed = names
                        .nbstat_miss
                        .get(&o.ip)
                        .is_some_and(|t| now.duration_since(*t) < NBSTAT_RETRY_AFTER);
                    match o.ip {
                        IpAddr::V4(v4) if o.hostname.is_none() && !recently_missed => Some(v4),
                        _ => None,
                    }
                })
                .collect()
        };
        let permits = Arc::new(Semaphore::new(NBSTAT_CONCURRENCY));
        let tasks: Vec<_> = ask
            .into_iter()
            .enumerate()
            .map(|(i, ip)| {
                let permits = permits.clone();
                tokio::spawn(async move {
                    let _p = permits.acquire_owned().await.ok()?;
                    Some((ip, nbstat(ip, i as u16).await))
                })
            })
            .collect();
        let mut names = HashMap::new();
        for t in tasks {
            if let Ok(Some((ip, info))) = t.await {
                names.insert(IpAddr::V4(ip), info.and_then(|i| i.name));
            }
        }
        let mut cache = self.names.lock().expect("names lock");
        for (ip, name) in names {
            match name {
                Some(n) => {
                    cache.by_ip.entry(ip).or_default().0 = Some(n);
                }
                None => {
                    cache.nbstat_miss.insert(ip, Instant::now());
                }
            }
        }
        for o in observations.iter_mut().filter(|o| o.hostname.is_none()) {
            if let Some((host, _)) = cache.by_ip.get(&o.ip) {
                o.hostname.clone_from(host);
            }
        }
    }
}

fn observation(mac: Mac, ip: IpAddr, source: ObservationSource) -> Observation {
    Observation {
        mac,
        ip,
        hostname: None,
        vendor: None,
        type_hint: None,
        source,
    }
}

fn in_net(net: Ipv4Net, ip: IpAddr) -> bool {
    let IpAddr::V4(ip) = ip else { return false };
    let mask = u32::MAX
        .checked_shl(32 - u32::from(net.prefix))
        .unwrap_or(0);
    u32::from(ip) & mask == u32::from(net.addr) & mask
}

/// Collects listener hits for a short window, resolves their MACs and emits
/// one partial report per window.
async fn batch_hits(
    mut rx: mpsc::Receiver<Hit>,
    names: Arc<Mutex<Names>>,
    scope: Arc<Mutex<HashSet<Ipv4Addr>>>,
    out: mpsc::Sender<ScanReport>,
) {
    while let Some(first) = rx.recv().await {
        let mut hits = vec![first];
        let deadline = tokio::time::Instant::now() + HIT_DEBOUNCE;
        while let Ok(Some(h)) = tokio::time::timeout_at(deadline, rx.recv()).await {
            hits.push(h);
        }
        let hits = in_scope(hits, &scope.lock().expect("scope lock"));
        if hits.is_empty() {
            continue;
        }
        {
            let mut n = names.lock().expect("names lock");
            for h in &hits {
                if h.hostname.is_some() || h.hint.is_some() {
                    let e = n.by_ip.entry(h.ip).or_default();
                    if h.hostname.is_some() {
                        e.0.clone_from(&h.hostname);
                    }
                    e.1 = h.hint.or(e.1);
                }
            }
        }
        let observations = tokio::task::spawn_blocking(move || resolve_hits(hits))
            .await
            .unwrap_or_default();
        if observations.is_empty() {
            continue;
        }
        let report = ScanReport {
            observations,
            complete_sweep: false,
            at: Timestamp::now(),
        };
        if out.send(report).await.is_err() {
            return;
        }
    }
}

/// Keeps only hits from addresses the sweep covers. Responders elsewhere
/// (beyond the /22 cap, VPN, Hyper-V/WSL switches) are never swept, so they
/// would flap offline on every sweep and alert every hour.
fn in_scope(hits: Vec<Hit>, scope: &HashSet<Ipv4Addr>) -> Vec<Hit> {
    hits.into_iter()
        .filter(|h| matches!(h.ip, IpAddr::V4(v4) if scope.contains(&v4)))
        .collect()
}

/// Maps listener hits to MACs via the neighbor cache, or one ARP request.
fn resolve_hits(hits: Vec<Hit>) -> Vec<Observation> {
    let neighbors = neighbor_table().unwrap_or_default();
    let mut by_mac: HashMap<Mac, Observation> = HashMap::new();
    for h in hits {
        let mac = neighbors
            .iter()
            .find(|n| n.ip == h.ip)
            .map(|n| n.mac)
            .or_else(|| match h.ip {
                IpAddr::V4(v4) => send_arp(v4, Ipv4Addr::UNSPECIFIED),
                IpAddr::V6(_) => None,
            });
        let Some(mac) = mac else { continue };
        let o = by_mac
            .entry(mac)
            .or_insert_with(|| observation(mac, h.ip, h.source));
        if o.hostname.is_none() {
            o.hostname = h.hostname;
        }
        o.type_hint = o.type_hint.or(h.hint);
    }
    by_mac.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(ip: [u8; 4]) -> Hit {
        Hit {
            ip: IpAddr::V4(Ipv4Addr::from(ip)),
            hostname: None,
            hint: None,
            source: ObservationSource::Ssdp,
        }
    }

    #[test]
    fn hits_outside_swept_range_dropped() {
        let scope: HashSet<Ipv4Addr> = [[192, 168, 1, 5], [192, 168, 1, 9]]
            .into_iter()
            .map(Ipv4Addr::from)
            .collect();
        let kept = in_scope(
            vec![
                hit([192, 168, 1, 5]),
                hit([10, 20, 0, 7]),
                hit([172, 28, 0, 1]),
            ],
            &scope,
        );
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].ip, IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5)));
    }
}
