//! Turning probe results into samples.

use crate::window::{RollingWindow, WINDOW_MS};
use lanhawk_core::{Sample, SampleKind, Timestamp};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};

/// What to probe this round. Gateway and system DNS come from the last sweep.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProbeTargets {
    pub gateway: Option<Ipv4Addr>,
    pub system_dns: Option<Ipv4Addr>,
    pub custom: Option<String>,
}

impl ProbeTargets {
    /// Targets from the scanner's view of the network: the first IPv4
    /// gateway and the first DNS server.
    pub fn from_network(gateways: &[IpAddr], dns: &[Ipv4Addr], custom: Option<String>) -> Self {
        ProbeTargets {
            gateway: gateways.iter().find_map(|g| match g {
                IpAddr::V4(v4) => Some(*v4),
                IpAddr::V6(_) => None,
            }),
            system_dns: dns.first().copied(),
            custom,
        }
    }
}

/// How long a custom host's lookup (or failed lookup) is reused.
pub const HOST_TTL: std::time::Duration = std::time::Duration::from_secs(60);

/// The custom host's last lookup, so a slow or failing resolver costs one
/// lookup a minute instead of one per ping round.
#[derive(Debug, Default)]
pub struct HostCache(Option<(String, Option<Ipv4Addr>, tokio::time::Instant)>);

impl HostCache {
    /// The cached result for `host`, if looked up within `HOST_TTL`.
    pub fn get(&self, host: &str, now: tokio::time::Instant) -> Option<Option<Ipv4Addr>> {
        match &self.0 {
            Some((h, addr, at)) if h == host && now.saturating_duration_since(*at) < HOST_TTL => {
                Some(*addr)
            }
            _ => None,
        }
    }

    pub fn put(&mut self, host: &str, addr: Option<Ipv4Addr>, now: tokio::time::Instant) {
        self.0 = Some((host.to_owned(), addr, now));
    }
}

/// One rolling window per ping target.
#[derive(Debug, Default)]
pub struct ProbeWindows(HashMap<String, RollingWindow>);

impl ProbeWindows {
    pub fn ping_sample(&mut self, target: &str, at: Timestamp, rtt_ms: Option<f64>) -> Sample {
        let w = self
            .0
            .entry(target.to_owned())
            .or_insert_with(|| RollingWindow::new(WINDOW_MS));
        w.push(at, rtt_ms);
        Sample {
            ts: at,
            target: target.to_owned(),
            kind: SampleKind::Ping,
            ms: rtt_ms,
            jitter_ms: w.jitter(),
            loss: w.loss(),
        }
    }

    /// Forgets targets that are no longer probed (e.g. a changed custom host).
    pub fn retain(&mut self, targets: &[&str]) {
        self.0.retain(|k, _| targets.contains(&k.as_str()));
    }
}

pub fn dns_sample(target: &str, at: Timestamp, ms: Option<f64>) -> Sample {
    Sample {
        ts: at,
        target: target.to_owned(),
        kind: SampleKind::Dns,
        ms,
        jitter_ms: None,
        loss: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::{SampleKind, Timestamp};
    use std::net::Ipv6Addr;
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn host_cache_keeps_lookups_for_60s() {
        let mut c = HostCache::default();
        let t = tokio::time::Instant::now();
        let ip = Some(Ipv4Addr::new(203, 0, 113, 7));
        assert_eq!(c.get("example.com", t), None);
        c.put("example.com", ip, t);
        assert_eq!(c.get("example.com", t + Duration::from_secs(59)), Some(ip));
        assert_eq!(c.get("example.com", t + Duration::from_secs(60)), None);
        assert_eq!(c.get("other.example", t), None);
        // A failed lookup is cached too, so a bad host costs one lookup a minute.
        c.put("bad.invalid", None, t);
        assert_eq!(c.get("bad.invalid", t + Duration::from_secs(1)), Some(None));
    }

    #[test]
    fn targets_from_network_take_first_ipv4() {
        let gw = [
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)),
        ];
        let dns = [Ipv4Addr::new(192, 168, 1, 53), Ipv4Addr::new(9, 9, 9, 9)];
        let t = ProbeTargets::from_network(&gw, &dns, Some("example.com".into()));
        assert_eq!(t.gateway, Some(Ipv4Addr::new(192, 168, 1, 1)));
        assert_eq!(t.system_dns, Some(Ipv4Addr::new(192, 168, 1, 53)));
        assert_eq!(t.custom.as_deref(), Some("example.com"));
        assert_eq!(
            ProbeTargets::from_network(&[], &[], None),
            ProbeTargets::default()
        );
    }

    #[test]
    fn ping_sample_carries_window_values() {
        let mut w = ProbeWindows::default();
        w.ping_sample("gateway", Timestamp(0), Some(10.0));
        let s = w.ping_sample("gateway", Timestamp(1000), None);
        assert_eq!(s.kind, SampleKind::Ping);
        assert_eq!(s.ms, None);
        assert_eq!(s.loss, Some(0.5));
        assert_eq!(s.jitter_ms, None);
        let s = w.ping_sample("1.1.1.1", Timestamp(1000), Some(3.0));
        assert_eq!(s.loss, Some(0.0));
    }

    #[test]
    fn retain_drops_old_targets() {
        let mut w = ProbeWindows::default();
        w.ping_sample("old.host", Timestamp(0), None);
        w.retain(&["gateway"]);
        let s = w.ping_sample("old.host", Timestamp(1000), Some(1.0));
        assert_eq!(s.loss, Some(0.0));
    }

    #[test]
    fn dns_sample_has_no_window_values() {
        let s = dns_sample("system", Timestamp(5), Some(12.0));
        assert_eq!(s.kind, SampleKind::Dns);
        assert_eq!((s.jitter_ms, s.loss), (None, None));
    }
}
