//! Windows scanner: ARP sweep + neighbor table every sweep, mDNS and SSDP
//! listeners in the background, NetBIOS names for hosts without one.

pub mod iphlp;
pub mod listeners;

use crate::identity::Identity;
use crate::subnet::{IfInfo, Ipv4Net, dns_servers, select_interfaces, sweep_targets};
use crate::{ScanReport, wol};
use iphlp::{arp_sweep, interfaces, neighbor_table, send_arp};
use lanhawk_core::{
    DeviceType, Mac, Observation, ObservationSource, Timestamp, TypeGuess, TypeSource,
};
use listeners::{Hit, nbstat, spawn_mdns, spawn_ssdp};
use mdns_sd::ServiceDaemon;
use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinHandle;

const ARP_CONCURRENCY: usize = 64;
const NBSTAT_CONCURRENCY: usize = 32;
/// Hosts that did not answer NetBIOS are not asked again for this long.
const NBSTAT_RETRY_AFTER: Duration = Duration::from_secs(600);
/// Listener hits are batched into one partial report per window.
const HIT_DEBOUNCE: Duration = Duration::from_secs(2);
/// How often, and after what pause, an address that answered the last sweep
/// but not this one is asked again.
const ARP_RETRIES: usize = 2;
const ARP_RETRY_AFTER: Duration = Duration::from_secs(1);
/// Wake-on-LAN packets sent, in case one is lost.
const WAKE_PACKETS: usize = 3;

/// What devices said about themselves. Kept by MAC: addresses move from one
/// device to another.
#[derive(Debug, Default)]
struct Names {
    known: HashMap<Mac, Identity>,
    /// When a NetBIOS query last went unanswered.
    nbstat_miss: HashMap<Mac, Instant>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// The adapters that connect this PC to its real networks, looked up now.
fn connected() -> Vec<IfInfo> {
    match interfaces() {
        Ok(all) => select_interfaces(&all).into_iter().cloned().collect(),
        Err(e) => {
            tracing::warn!(error = %e, "adapter list failed");
            Vec::new()
        }
    }
}

/// This PC's address on each of its real networks, looked up now. Empty
/// without a connection.
pub fn networks() -> Vec<Ipv4Net> {
    connected().into_iter().flat_map(|i| i.ipv4).collect()
}

/// Sends a Wake-on-LAN packet for `mac` into every network of this PC.
pub fn wake(mac: Mac) -> io::Result<()> {
    let networks = networks();
    if networks.is_empty() {
        return Err(io::ErrorKind::NetworkUnreachable.into());
    }
    let packet = wol::magic_packet(mac);
    for net in networks {
        let sock = UdpSocket::bind((net.addr, 0))?;
        sock.set_broadcast(true)?;
        for _ in 0..WAKE_PACKETS {
            sock.send_to(&packet, (wol::broadcast(net), wol::PORT))?;
        }
    }
    Ok(())
}

pub struct Scanner {
    names: Arc<Mutex<Names>>,
    /// Addresses the last sweep covered; listener hits outside are dropped.
    scope: Arc<Mutex<HashSet<Ipv4Addr>>>,
    /// Addresses that answered the last sweep.
    answered: Mutex<HashSet<Ipv4Addr>>,
    /// What the last look at this PC's adapters found.
    adapters: Mutex<Vec<IfInfo>>,
    /// The adapters the last sweep went through.
    swept: Mutex<Vec<IfInfo>>,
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
            answered: Mutex::default(),
            adapters: Mutex::default(),
            swept: Mutex::default(),
            mdns,
            tasks,
        };
        scanner.look_up().await;
        Ok((scanner, report_rx))
    }

    /// DNS servers of the networks this PC was on at the last look.
    pub fn dns_servers(&self) -> Vec<Ipv4Addr> {
        dns_servers(&lock(&self.adapters))
    }

    /// Default gateways of the networks this PC was on at the last look.
    pub fn gateways(&self) -> Vec<IpAddr> {
        lock(&self.adapters)
            .iter()
            .filter_map(|i| i.gateway.map(IpAddr::V4))
            .collect()
    }

    async fn look_up(&self) -> Vec<IfInfo> {
        let now = tokio::task::spawn_blocking(connected)
            .await
            .unwrap_or_default();
        lock(&self.adapters).clone_from(&now);
        now
    }

    /// Looks at this PC's networks again. True on one that the last sweep did
    /// not cover: this PC has just joined it.
    pub async fn joined_network(&self) -> bool {
        let now = self.look_up().await;
        !now.is_empty() && now != *lock(&self.swept)
    }

    /// Full sweep of the subnet of every network this PC is on.
    pub async fn sweep(&self) -> ScanReport {
        let at = Timestamp::now();
        let selected = self.look_up().await;
        lock(&self.swept).clone_from(&selected);
        let neighbors = tokio::task::spawn_blocking(neighbor_table)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        let me = std::env::var("COMPUTERNAME").ok();
        let last = lock(&self.answered).clone();

        let swept: Vec<_> = selected
            .iter()
            .flat_map(|i| i.ipv4.iter().map(move |net| (i, *net)))
            .filter(|(_, net)| net.prefix < 31)
            .collect();
        // Set before the requests go out: what the listeners hear meanwhile
        // may not be said again for a long time.
        *lock(&self.scope) = swept
            .iter()
            .flat_map(|(_, net)| sweep_targets(*net).into_iter().chain([net.addr]))
            .collect();

        let mut found: HashMap<Mac, Observation> = HashMap::new();
        let mut answered = HashSet::new();
        for (iface, net) in swept {
            let (known, rest): (Vec<_>, Vec<_>) = sweep_targets(net)
                .into_iter()
                .partition(|ip| last.contains(ip));
            let ask = move |ips| arp_sweep(ips, net.addr, ARP_CONCURRENCY);
            let (known, new) = tokio::join!(ask_known(known, ask), ask(rest));
            for (ip, mac) in known.into_iter().chain(new) {
                answered.insert(ip);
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
                let mut o = observation(mac, IpAddr::V4(net.addr), ObservationSource::SelfAdapter);
                o.hostname.clone_from(&me);
                o.type_hint = TypeGuess {
                    device_type: DeviceType::Pc,
                    source: TypeSource::Service,
                };
                found.insert(mac, o);
            }
        }
        *lock(&self.answered) = answered;
        let mut observations: Vec<Observation> = found.into_values().collect();
        self.enrich(&mut observations).await;
        ScanReport {
            observations,
            complete_sweep: true,
            at,
        }
    }

    /// Fills in what the devices said, after asking those without a name for
    /// their NetBIOS name.
    async fn enrich(&self, observations: &mut [Observation]) {
        let ask: Vec<(Mac, Ipv4Addr)> = {
            let names = lock(&self.names);
            let now = Instant::now();
            let named = |o: &Observation| {
                o.hostname.is_some() || names.known.get(&o.mac).is_some_and(|i| i.name().is_some())
            };
            let recently_missed = |o: &Observation| {
                names
                    .nbstat_miss
                    .get(&o.mac)
                    .is_some_and(|t| now.duration_since(*t) < NBSTAT_RETRY_AFTER)
            };
            observations
                .iter()
                .filter(|o| !named(o) && !recently_missed(o))
                .filter_map(|o| match o.ip {
                    IpAddr::V4(v4) => Some((o.mac, v4)),
                    IpAddr::V6(_) => None,
                })
                .collect()
        };
        let permits = Arc::new(Semaphore::new(NBSTAT_CONCURRENCY));
        let tasks: Vec<_> = ask
            .into_iter()
            .enumerate()
            .map(|(i, (mac, ip))| {
                let permits = permits.clone();
                tokio::spawn(async move {
                    let _p = permits.acquire_owned().await.ok()?;
                    Some((mac, nbstat(ip, i as u16).await))
                })
            })
            .collect();
        let mut asked = Vec::new();
        for t in tasks {
            if let Ok(Some((mac, info))) = t.await {
                asked.push((mac, info.and_then(|i| i.name)));
            }
        }
        let mut names = lock(&self.names);
        for (mac, name) in asked {
            match name {
                Some(n) => names
                    .known
                    .entry(mac)
                    .or_default()
                    .learn(Identity::host(&n)),
                None => {
                    names.nbstat_miss.insert(mac, Instant::now());
                }
            }
        }
        for o in observations {
            if let Some(known) = names.known.get(&o.mac) {
                describe(o, known);
            }
        }
    }
}

/// Fills the gaps of a sighting with what its device said about itself.
fn describe(o: &mut Observation, known: &Identity) {
    if o.hostname.is_none() {
        o.hostname = known.name().map(str::to_owned);
    }
    o.type_hint = o.type_hint.or(known.guess);
}

/// Asks the addresses that answered last time, and the silent ones again. One
/// lost packet, or a phone saving power, must not mark a device as gone. This
/// runs beside the much longer sweep of the other addresses, so it delays
/// nothing.
async fn ask_known<F: Future<Output = Vec<(Ipv4Addr, Mac)>>>(
    mut silent: Vec<Ipv4Addr>,
    ask: impl Fn(Vec<Ipv4Addr>) -> F,
) -> Vec<(Ipv4Addr, Mac)> {
    let mut hits = ask(silent.clone()).await;
    for _ in 0..ARP_RETRIES {
        silent.retain(|ip| !hits.iter().any(|(hit, _)| hit == ip));
        if silent.is_empty() {
            break;
        }
        tokio::time::sleep(ARP_RETRY_AFTER).await;
        hits.extend(ask(silent.clone()).await);
    }
    hits
}

fn observation(mac: Mac, ip: IpAddr, source: ObservationSource) -> Observation {
    Observation {
        mac,
        ip,
        hostname: None,
        vendor: None,
        type_hint: TypeGuess::UNKNOWN,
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
        let hits = in_scope(hits, &lock(&scope));
        if hits.is_empty() {
            continue;
        }
        let hits = tokio::task::spawn_blocking(move || resolve_hits(hits))
            .await
            .unwrap_or_default();
        if hits.is_empty() {
            continue;
        }
        let observations = learn(&mut lock(&names), hits);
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

/// Finds the MAC of each listener hit in the neighbor cache, or with one ARP
/// request.
fn resolve_hits(hits: Vec<Hit>) -> Vec<(Mac, Hit)> {
    let neighbors = neighbor_table().unwrap_or_default();
    let mut macs: HashMap<IpAddr, Option<Mac>> = HashMap::new();
    hits.into_iter()
        .filter_map(|h| {
            let mac = *macs.entry(h.ip).or_insert_with(|| {
                neighbors
                    .iter()
                    .find(|n| n.ip == h.ip)
                    .map(|n| n.mac)
                    .or_else(|| match h.ip {
                        IpAddr::V4(v4) => send_arp(v4, Ipv4Addr::UNSPECIFIED),
                        IpAddr::V6(_) => None,
                    })
            });
            Some((mac?, h))
        })
        .collect()
}

/// Remembers what the hits say; one sighting per device, with all that is
/// known about it.
fn learn(names: &mut Names, hits: Vec<(Mac, Hit)>) -> Vec<Observation> {
    let mut seen: HashMap<Mac, Observation> = HashMap::new();
    for (mac, h) in hits {
        names.known.entry(mac).or_default().learn(h.identity);
        seen.entry(mac)
            .or_insert_with(|| observation(mac, h.ip, h.source));
    }
    let mut out: Vec<Observation> = seen.into_values().collect();
    for o in &mut out {
        if let Some(known) = names.known.get(&o.mac) {
            describe(o, known);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(ip: [u8; 4]) -> Hit {
        Hit {
            ip: IpAddr::V4(Ipv4Addr::from(ip)),
            identity: Identity::default(),
            source: ObservationSource::Ssdp,
        }
    }

    const MAC: Mac = Mac([0, 0x11, 0x22, 0x33, 0x44, 0x55]);

    #[test]
    fn names_stay_with_the_device_not_its_address() {
        let mut names = Names::default();
        let named = |ip, name| Hit {
            identity: Identity::host(name),
            ..hit(ip)
        };
        let other = Mac([0, 0x11, 0x22, 0x33, 0x44, 0x66]);
        learn(&mut names, vec![(MAC, named([192, 168, 1, 5], "nas"))]);
        // The address now belongs to another device, which has said nothing.
        let seen = learn(&mut names, vec![(other, hit([192, 168, 1, 5]))]);
        assert_eq!(seen[0].hostname, None);
        let seen = learn(&mut names, vec![(MAC, hit([192, 168, 1, 9]))]);
        assert_eq!(seen[0].hostname.as_deref(), Some("nas"));
    }

    #[test]
    fn several_hits_of_one_device_are_one_sighting() {
        let mut names = Names::default();
        let ip = [192, 168, 1, 5];
        let tv = Hit {
            identity: crate::identity::from_service("_googlecast._tcp", "x", |k| {
                (k == "fn").then_some("Bedroom TV")
            }),
            ..hit(ip)
        };
        let seen = learn(&mut names, vec![(MAC, hit(ip)), (MAC, tv)]);
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].hostname.as_deref(), Some("Bedroom TV"));
        assert_eq!(seen[0].type_hint.device_type, DeviceType::Tv);
    }

    #[tokio::test(start_paused = true)]
    async fn silent_devices_are_asked_again_before_they_count_as_gone() {
        let [a, b, c] = [5, 6, 7].map(|n| Ipv4Addr::new(192, 168, 1, n));
        let asked = Mutex::new(Vec::new());
        let ask = |ips: Vec<Ipv4Addr>| {
            let mut asked = lock(&asked);
            asked.push(ips);
            // `a` answers at once, `b` at the second try, `c` is really gone.
            std::future::ready(match asked.len() {
                1 => vec![(a, MAC)],
                2 => vec![(b, MAC)],
                _ => vec![],
            })
        };
        let hits = ask_known(vec![a, b, c], ask).await;
        assert_eq!(hits.iter().map(|h| h.0).collect::<Vec<_>>(), [a, b]);
        assert_eq!(*lock(&asked), [vec![a, b, c], vec![b, c], vec![c]]);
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
