//! When each probe kind is due: pings every 1 s in live mode, else 10 s;
//! DNS every 10 s.

use std::time::Duration;
use tokio::time::Instant;

pub const LIVE_PING: Duration = Duration::from_secs(1);
pub const IDLE_PING: Duration = Duration::from_secs(10);
pub const DNS_EVERY: Duration = Duration::from_secs(10);
/// Ticks arrive slightly early or late; this keeps a 1 s tick from skipping.
const SLACK: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Due {
    pub ping: bool,
    pub dns: bool,
}

#[derive(Debug, Default)]
pub struct ProbeSchedule {
    last_ping: Option<Instant>,
    last_dns: Option<Instant>,
}

fn take(last: &mut Option<Instant>, now: Instant, every: Duration) -> bool {
    let due = last.is_none_or(|l| now.saturating_duration_since(l) + SLACK >= every);
    if due {
        *last = Some(now);
    }
    due
}

impl ProbeSchedule {
    /// What to probe now; marks what it returns as done.
    pub fn due(&mut self, now: Instant, live: bool) -> Due {
        let every = if live { LIVE_PING } else { IDLE_PING };
        Due {
            ping: take(&mut self.last_ping, now, every),
            dns: take(&mut self.last_dns, now, DNS_EVERY),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::{Instant, advance};

    #[tokio::test(start_paused = true)]
    async fn idle_pings_every_10s_live_every_1s() {
        let mut s = ProbeSchedule::default();
        let (mut pings, mut dns) = (0, 0);
        for _ in 0..30 {
            let d = s.due(Instant::now(), false);
            pings += d.ping as u32;
            dns += d.dns as u32;
            advance(Duration::from_secs(1)).await;
        }
        assert_eq!((pings, dns), (3, 3));
        let (mut pings, mut dns) = (0, 0);
        for _ in 0..5 {
            let d = s.due(Instant::now(), true);
            pings += d.ping as u32;
            dns += d.dns as u32;
            advance(Duration::from_secs(1)).await;
        }
        assert_eq!(pings, 5);
        assert_eq!(dns, 1);
    }
}
