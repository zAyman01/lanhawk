//! Windows scanner: ARP sweep + neighbor table every sweep, mDNS and SSDP
//! in between, NetBIOS names for hosts without one. It sends only into the
//! networks that the gate allows.

mod gate;
pub mod iphlp;
mod lan;
pub mod listeners;

pub use gate::NetworkGate;
pub use lan::{Lan, Windows};

use crate::identity::Identity;
use crate::network::Neighbor;
use crate::subnet::{IfInfo, Ipv4Net, dns_servers, select_interfaces, sweep_targets};
use crate::{ScanReport, wol};
use iphlp::interfaces;
use lanhawk_core::{
    DeviceType, Mac, Observation, ObservationSource, Timestamp, TypeGuess, TypeSource,
};
use listeners::Hit;
use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior};

/// How often this PC's networks are looked at.
const LOOK_EVERY: Duration = Duration::from_secs(5);
/// Searches start right after a look, so this is a multiple of it.
const SSDP_EVERY: Duration = Duration::from_secs(10);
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

/// The default gateway of the first of them.
pub fn gateway() -> Option<Ipv4Addr> {
    connected().into_iter().find_map(|i| i.gateway)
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

pub struct Scanner<L = Windows> {
    lan: Arc<L>,
    gate: Arc<NetworkGate>,
    names: Mutex<Names>,
    /// Addresses the last sweep covered; listener hits outside are dropped.
    scope: Mutex<HashSet<Ipv4Addr>>,
    /// Addresses that answered the last sweep.
    answered: Mutex<HashSet<Ipv4Addr>>,
    /// What the last look at this PC's adapters found, allowed or not.
    adapters: Mutex<Vec<IfInfo>>,
}

impl<L> std::fmt::Debug for Scanner<L> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scanner").finish_non_exhaustive()
    }
}

impl Scanner {
    pub fn new(gate: Arc<NetworkGate>) -> Scanner {
        Scanner::on(Windows, gate)
    }
}

impl<L: Lan> Scanner<L> {
    fn on(lan: L, gate: Arc<NetworkGate>) -> Self {
        Scanner {
            lan: Arc::new(lan),
            gate,
            names: Mutex::default(),
            scope: Mutex::default(),
            answered: Mutex::default(),
            adapters: Mutex::default(),
        }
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

    /// Looks at this PC's networks. Sends nothing.
    pub async fn look(&self) {
        // In this order: a neighbor read before its adapter changed could
        // pass for one of the new network.
        let adapters = self.lan.adapters().await;
        let neighbors = self.lan.neighbors().await;
        lock(&self.adapters).clone_from(&adapters);
        self.gate.look(adapters, &neighbors);
    }

    /// Follows this PC's networks and scans the allowed ones: a sweep `every`
    /// so often, when one is joined and when the user allows it, and the
    /// listeners in between. Nothing goes on when this is dropped, or in a
    /// network that is no longer allowed.
    pub async fn run(&self, every: impl Fn() -> Duration, news: mpsc::Sender<ScanReport>) {
        let (hit_tx, hits) = mpsc::channel::<Hit>(1024);
        let mut hear = std::pin::pin!(self.batch_hits(hits, &news));
        let mut answers = self.gate.subscribe();
        let mut tick = tokio::time::interval(LOOK_EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut allowed: Option<Vec<IfInfo>> = None;
        let mut mdns: Option<L::Mdns> = None;
        let mut searches = JoinSet::new();
        let mut searched: Option<Instant> = None;
        let mut sweep: Option<Pin<Box<dyn Future<Output = ScanReport> + Send + '_>>> = None;
        // The adapters of the last sweep, and when it began.
        let mut swept: Option<(Vec<IfInfo>, Instant)> = None;
        loop {
            let now = tokio::select! {
                now = tick.tick() => now,
                Ok(()) = answers.changed() => Instant::now(),
                report = async { sweep.as_mut().expect("guarded").await }, if sweep.is_some() => {
                    sweep = None;
                    tracing::debug!(found = report.observations.len(), "sweep done");
                    if news.send(report).await.is_err() {
                        return;
                    }
                    continue;
                }
                () = &mut hear => return,
            };
            self.look().await;
            let next = self.gate.allowed();
            if next != allowed {
                if sweep.take().is_some() {
                    swept = None;
                }
                // The old listener ends before the new one starts.
                drop(mdns.take());
                searches = JoinSet::new();
                searched = None;
                lock(&self.scope).clear();
                if let Some(on) = next.as_ref().filter(|on| !on.is_empty()) {
                    mdns = match self.lan.mdns(on, hit_tx.clone()) {
                        Ok(m) => Some(m),
                        Err(e) => {
                            tracing::warn!(error = %e, "mDNS unavailable");
                            None
                        }
                    };
                }
                allowed = next;
            }
            let Some(on) = &allowed else { continue };

            while searches.try_join_next().is_some() {}
            if searched.is_none_or(|t| now - t >= SSDP_EVERY) {
                searched = Some(now);
                for net in on.iter().flat_map(|a| &a.ipv4) {
                    let (lan, tx, src) = (self.lan.clone(), hit_tx.clone(), net.addr);
                    searches.spawn(async move {
                        for (ip, identity) in lan.ssdp(src).await {
                            let source = ObservationSource::Ssdp;
                            let hit = Hit {
                                ip,
                                identity,
                                source,
                            };
                            if tx.send(hit).await.is_err() {
                                return;
                            }
                        }
                    });
                }
            }

            // Without any network this can be a short loss of the connection:
            // its devices are not gone before the next sweep is due.
            let connected = !on.is_empty() || !self.gate.networks().is_empty();
            let due = swept
                .as_ref()
                .is_none_or(|(last, t)| (connected && last != on) || now - *t >= every());
            if due && sweep.is_none() {
                swept = Some((on.clone(), now));
                sweep = Some(Box::pin(self.sweep(on.clone())));
            }
        }
    }

    /// Full sweep of the subnets of these adapters.
    async fn sweep(&self, through: Vec<IfInfo>) -> ScanReport {
        let at = Timestamp::now();
        let neighbors = self.lan.neighbors().await;
        let me = std::env::var("COMPUTERNAME").ok();
        let last = lock(&self.answered).clone();

        let swept: Vec<_> = through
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
        for (iface, net) in &swept {
            let (known, rest): (Vec<_>, Vec<_>) = sweep_targets(*net)
                .into_iter()
                .partition(|ip| last.contains(ip));
            let ask = |ips| self.lan.arp(ips, net.addr);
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
                .filter(|n| n.reachable && n.if_index == iface.index && in_net(*net, n.ip))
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
        self.enrich(&mut observations, &through).await;
        ScanReport {
            observations,
            complete_sweep: true,
            at,
        }
    }

    /// Fills in what the devices said, after asking those without a name for
    /// their NetBIOS name.
    async fn enrich(&self, observations: &mut [Observation], through: &[IfInfo]) {
        let ask: Vec<(Mac, Ipv4Addr, Ipv4Addr)> = {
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
                    IpAddr::V4(v4) => Some((o.mac, v4, source(through, v4)?)),
                    IpAddr::V6(_) => None,
                })
                .collect()
        };
        let permits = Arc::new(Semaphore::new(NBSTAT_CONCURRENCY));
        let mut tasks = JoinSet::new();
        for (i, (mac, ip, src)) in ask.into_iter().enumerate() {
            let (permits, lan) = (permits.clone(), self.lan.clone());
            tasks.spawn(async move {
                let _p = permits.acquire_owned().await.ok()?;
                Some((mac, lan.nbstat(ip, src, i as u16).await))
            });
        }
        let mut asked = Vec::new();
        while let Some(done) = tasks.join_next().await {
            asked.extend(done.ok().flatten());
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

    /// Collects listener hits for a short window, resolves their MACs and
    /// emits one partial report per window.
    async fn batch_hits(&self, mut rx: mpsc::Receiver<Hit>, out: &mpsc::Sender<ScanReport>) {
        while let Some(first) = rx.recv().await {
            let mut hits = vec![first];
            let deadline = Instant::now() + HIT_DEBOUNCE;
            while let Ok(Some(h)) = tokio::time::timeout_at(deadline, rx.recv()).await {
                hits.push(h);
            }
            let hits = in_scope(hits, &lock(&self.scope));
            let hits = self.resolve_hits(hits).await;
            if hits.is_empty() {
                continue;
            }
            let observations = learn(&mut lock(&self.names), hits);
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

    /// Finds the MAC of each listener hit in the neighbor cache, or with one
    /// ARP request.
    async fn resolve_hits(&self, hits: Vec<Hit>) -> Vec<(Mac, Hit)> {
        if hits.is_empty() {
            return Vec::new();
        }
        let neighbors = self.lan.neighbors().await;
        // Hits can be of a network that is no longer allowed.
        let through = self.gate.allowed().unwrap_or_default();
        let mut macs: HashMap<IpAddr, Option<Mac>> = HashMap::new();
        let mut out = Vec::new();
        for h in hits {
            let mac = match macs.get(&h.ip) {
                Some(mac) => *mac,
                None => {
                    let mac = self.mac_of(h.ip, &through, &neighbors).await;
                    macs.insert(h.ip, mac);
                    mac
                }
            };
            out.extend(mac.map(|mac| (mac, h)));
        }
        out
    }

    async fn mac_of(&self, ip: IpAddr, through: &[IfInfo], known: &[Neighbor]) -> Option<Mac> {
        let IpAddr::V4(v4) = ip else { return None };
        let row = known
            .iter()
            .find(|n| n.ip == ip && through.iter().any(|a| a.index == n.if_index));
        match row {
            Some(n) => Some(n.mac),
            None => {
                let answers = self.lan.arp(vec![v4], source(through, v4)?).await;
                answers.first().map(|(_, mac)| *mac)
            }
        }
    }
}

/// This PC's address on the network of `ip`, among those of the adapters.
fn source(through: &[IfInfo], ip: Ipv4Addr) -> Option<Ipv4Addr> {
    let mut nets = through.iter().flat_map(|a| &a.ipv4);
    nets.find(|net| in_net(**net, IpAddr::V4(ip)))
        .map(|net| net.addr)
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

/// Keeps only hits from addresses the sweep covers. Responders elsewhere
/// (beyond the /22 cap, VPN, Hyper-V/WSL switches) are never swept, so they
/// would flap offline on every sweep and alert every hour.
fn in_scope(hits: Vec<Hit>, scope: &HashSet<Ipv4Addr>) -> Vec<Hit> {
    hits.into_iter()
        .filter(|h| matches!(h.ip, IpAddr::V4(v4) if scope.contains(&v4)))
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
    use lanhawk_core::GatewayInfo;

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

    const ROUTER: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);

    fn gw(last: u8) -> GatewayInfo {
        GatewayInfo {
            ip: ROUTER,
            mac: Mac([2, 0, 0, 0, 1, last]),
        }
    }

    fn adapter(index: u32) -> IfInfo {
        IfInfo {
            index,
            if_type: 6,
            up: true,
            mac: None,
            ipv4: vec![Ipv4Net {
                addr: Ipv4Addr::new(192, 168, 1, 100 + index as u8),
                prefix: 24,
            }],
            gateway: Some(ROUTER),
            dns: vec![],
            name: format!("adapter {index}"),
        }
    }

    /// An adapter and the gateway it leads to.
    type On = (u32, Option<GatewayInfo>);

    /// This PC's adapters, and all that is
    /// sent, by the source address or the adapter it goes out through.
    #[derive(Clone, Default)]
    struct Fake {
        on: Arc<Mutex<Vec<On>>>,
        sent: Arc<Mutex<Vec<(&'static str, u32)>>>,
        listening: Arc<Mutex<Vec<u32>>>,
    }

    struct FakeMdns(Fake);

    impl Drop for FakeMdns {
        fn drop(&mut self) {
            lock(&self.0.listening).clear();
        }
    }

    impl Fake {
        fn send(&self, what: &'static str, src: Ipv4Addr) {
            lock(&self.sent).push((what, u32::from(src.octets()[3]) - 100));
        }

        /// What was sent since the last call, each kind once per adapter.
        fn sent(&self) -> Vec<(&'static str, u32)> {
            let mut sent = std::mem::take(&mut *lock(&self.sent));
            sent.sort_unstable();
            sent.dedup();
            sent
        }
    }

    impl Lan for Fake {
        type Mdns = FakeMdns;

        async fn adapters(&self) -> Vec<IfInfo> {
            lock(&self.on).iter().map(|(i, _)| adapter(*i)).collect()
        }

        async fn neighbors(&self) -> Vec<Neighbor> {
            let row = |&(if_index, gw): &On| {
                Some(Neighbor {
                    if_index,
                    ip: IpAddr::V4(ROUTER),
                    mac: gw?.mac,
                    reachable: true,
                    confirmed: Duration::ZERO,
                    fixed: false,
                })
            };
            lock(&self.on).iter().filter_map(row).collect()
        }

        /// One device answers, and a sweep takes 20 seconds.
        async fn arp(&self, targets: Vec<Ipv4Addr>, src: Ipv4Addr) -> Vec<(Ipv4Addr, Mac)> {
            for _ in 0..targets.len().div_ceil(13) {
                self.send("arp", src);
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            let nas = Ipv4Addr::new(192, 168, 1, 5);
            targets
                .contains(&nas)
                .then_some((nas, MAC))
                .into_iter()
                .collect()
        }

        async fn nbstat(&self, _: Ipv4Addr, src: Ipv4Addr, _: u16) -> Option<String> {
            self.send("netbios", src);
            None
        }

        async fn ssdp(&self, src: Ipv4Addr) -> HashMap<IpAddr, Identity> {
            self.send("ssdp", src);
            HashMap::new()
        }

        fn mdns(&self, adapters: &[IfInfo], _: mpsc::Sender<Hit>) -> io::Result<FakeMdns> {
            let on: Vec<u32> = adapters.iter().map(|a| a.index).collect();
            lock(&self.sent).extend(on.iter().map(|i| ("mdns", *i)));
            *lock(&self.listening) = on;
            Ok(FakeMdns(self.clone()))
        }
    }

    struct Running {
        lan: Fake,
        gate: Arc<NetworkGate>,
        reports: mpsc::Receiver<ScanReport>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Running {
        /// Scans every minute.
        fn start(on: &[On], answers: &[(GatewayInfo, bool)]) -> Running {
            let lan = Fake::default();
            lock(&lan.on).extend(on);
            let gate = NetworkGate::new(answers.iter().copied().collect());
            let scanner = Scanner::on(lan.clone(), gate.clone());
            let (tx, reports) = mpsc::channel(1024);
            let task = tokio::spawn(async move {
                scanner.run(|| Duration::from_secs(60), tx).await;
            });
            Running {
                lan,
                gate,
                reports,
                task,
            }
        }

        /// Lets time pass; returns the size of each complete sweep in it.
        async fn after(&mut self, secs: u64) -> Vec<usize> {
            tokio::time::sleep(Duration::from_millis(secs * 1000 + 1)).await;
            let mut out = Vec::new();
            while let Ok(r) = self.reports.try_recv() {
                assert!(r.complete_sweep);
                out.push(r.observations.len());
            }
            out
        }
    }

    const HOUR: u64 = 3600;
    /// One sweep, which sees the device and the router.
    const FOUND: [usize; 1] = [2];
    const ALL: [&str; 4] = ["arp", "mdns", "netbios", "ssdp"];

    fn all(adapter: u32) -> Vec<(&'static str, u32)> {
        ALL.map(|what| (what, adapter)).to_vec()
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_sent_without_a_yes() {
        for answers in [vec![], vec![(gw(1), false)], vec![(gw(2), true)]] {
            let mut r = Running::start(&[(1, Some(gw(1)))], &answers);
            r.after(HOUR).await;
            assert_eq!(r.lan.sent(), []);
            assert!(lock(&r.lan.listening).is_empty());
            let list = r.gate.networks();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].scan, (answers == [(gw(1), false)]).then_some(false));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_yes_starts_the_scan_at_once_and_a_no_stops_it() {
        let mut r = Running::start(&[(1, Some(gw(1)))], &[]);
        r.after(61).await;
        r.gate.set_answer(gw(1), true);
        assert_eq!(r.after(25).await, FOUND);
        assert_eq!(r.lan.sent(), all(1));
        // In the middle of the next sweep.
        r.after(45).await;
        assert!(!r.lan.sent().is_empty());
        r.gate.set_answer(gw(1), false);
        // Its devices are gone from the list, and nothing more is sent.
        assert_eq!(r.after(1).await, [0]);
        r.lan.sent();
        r.after(HOUR).await;
        assert_eq!(r.lan.sent(), []);
        assert!(lock(&r.lan.listening).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn only_the_allowed_one_of_two_networks_is_scanned() {
        let on = [(1, Some(gw(1))), (2, Some(gw(2)))];
        let mut r = Running::start(&on, &[(gw(2), true)]);
        r.after(HOUR).await;
        assert_eq!(r.lan.sent(), all(2));
    }

    #[tokio::test(start_paused = true)]
    async fn an_unknown_gateway_pauses_and_nobody_is_gone() {
        let mut r = Running::start(&[(1, Some(gw(1)))], &[(gw(1), true)]);
        assert_eq!(r.after(30).await, FOUND);
        lock(&r.lan.on)[0].1 = None;
        r.after(5).await;
        r.lan.sent();
        assert_eq!(r.after(HOUR).await, []);
        assert_eq!(r.lan.sent(), []);
        lock(&r.lan.on)[0].1 = Some(gw(1));
        assert_eq!(r.after(30).await, FOUND);
        assert_eq!(r.lan.sent(), all(1));
    }

    #[tokio::test(start_paused = true)]
    async fn joining_another_network_asks_again() {
        let mut r = Running::start(&[(1, Some(gw(1)))], &[(gw(1), true)]);
        r.after(70).await;
        lock(&r.lan.on)[0].1 = Some(gw(2));
        r.after(5).await;
        r.lan.sent();
        r.after(HOUR).await;
        assert_eq!(r.lan.sent(), []);
        assert_eq!(r.gate.networks()[0].scan, None);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_goes_on_after_the_scanner_is_dropped() {
        let mut r = Running::start(&[(1, Some(gw(1)))], &[(gw(1), true)]);
        r.after(3).await;
        r.task.abort();
        r.after(1).await;
        r.lan.sent();
        r.after(HOUR).await;
        assert_eq!(r.lan.sent(), []);
        assert!(lock(&r.lan.listening).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn scans_as_often_as_set() {
        let mut r = Running::start(&[(1, Some(gw(1)))], &[(gw(1), true)]);
        assert_eq!(r.after(179).await, [2, 2, 2]);
    }
}
