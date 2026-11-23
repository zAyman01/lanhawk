//! Turning probe results into samples.

use crate::window::{RollingWindow, WINDOW_MS};
use lanhawk_core::{Sample, SampleKind, Timestamp};
use std::collections::HashMap;
use std::net::Ipv4Addr;

/// What to probe this round. Gateway and system DNS come from the last sweep.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProbeTargets {
    pub gateway: Option<Ipv4Addr>,
    pub system_dns: Option<Ipv4Addr>,
    pub custom: Option<String>,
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
