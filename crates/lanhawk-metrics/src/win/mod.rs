//! Windows prober: ICMP to the ping targets, DNS timing to the resolvers.

pub mod icmp;

use crate::dns::{DNS_TIMEOUT, time_query};
use crate::probe::{ProbeTargets, ProbeWindows, dns_sample};
use lanhawk_core::{PUBLIC_TARGETS, Sample, TARGET_GATEWAY, TARGET_SYSTEM_DNS, Timestamp};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

/// Under the 1 s live cadence, so rounds never overlap.
pub const PING_TIMEOUT: Duration = Duration::from_millis(900);
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Default)]
pub struct Prober {
    windows: ProbeWindows,
}

/// First IPv4 address of a host name or literal; `None` if there is none.
async fn resolve_v4(host: &str) -> Option<Ipv4Addr> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        };
    }
    let addrs = tokio::time::timeout(RESOLVE_TIMEOUT, tokio::net::lookup_host((host, 0)))
        .await
        .ok()?
        .ok()?;
    addrs
        .filter_map(|a| match a.ip() {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        })
        .next()
}

impl Prober {
    /// Pings every target at once. Unreachable or unresolvable targets yield
    /// lost samples.
    pub async fn ping_round(&mut self, t: &ProbeTargets, at: Timestamp) -> Vec<Sample> {
        let mut targets: Vec<(String, Option<Ipv4Addr>)> = Vec::new();
        if let Some(gw) = t.gateway {
            targets.push((TARGET_GATEWAY.to_owned(), Some(gw)));
        }
        for p in PUBLIC_TARGETS {
            targets.push((p.to_owned(), p.parse().ok()));
        }
        if let Some(host) = &t.custom {
            targets.push((host.clone(), resolve_v4(host).await));
        }
        let pings: Vec<_> = targets
            .iter()
            .map(|(_, addr)| {
                let addr = *addr;
                tokio::task::spawn_blocking(move || {
                    addr.and_then(|a| icmp::ping(a, PING_TIMEOUT).ok().flatten())
                })
            })
            .collect();
        let mut out = Vec::with_capacity(targets.len());
        for ((name, _), ping) in targets.iter().zip(pings) {
            let rtt = ping.await.ok().flatten().map(|d| d.as_secs_f64() * 1000.0);
            out.push(self.windows.ping_sample(name, at, rtt));
        }
        let names: Vec<&str> = targets.iter().map(|(n, _)| n.as_str()).collect();
        self.windows.retain(&names);
        out
    }

    /// Times one DNS query against each resolver at once.
    pub async fn dns_round(&mut self, t: &ProbeTargets, at: Timestamp) -> Vec<Sample> {
        let mut resolvers: Vec<(&str, Ipv4Addr)> = Vec::new();
        if let Some(sys) = t.system_dns {
            resolvers.push((TARGET_SYSTEM_DNS, sys));
        }
        for p in PUBLIC_TARGETS {
            if let Ok(ip) = p.parse() {
                resolvers.push((p, ip));
            }
        }
        let queries: Vec<_> = resolvers
            .iter()
            .map(|(_, ip)| {
                let server = SocketAddr::from((*ip, 53));
                tokio::spawn(time_query(server, DNS_TIMEOUT))
            })
            .collect();
        let mut out = Vec::with_capacity(resolvers.len());
        for ((name, _), q) in resolvers.iter().zip(queries) {
            out.push(dns_sample(name, at, q.await.ok().flatten()));
        }
        out
    }
}
