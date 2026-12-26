//! Network metrics: ICMP latency, jitter, loss, DNS timing, gateway health, speed test.

pub mod dns;
pub mod outage;
pub mod probe;
pub mod schedule;
pub mod speed;
pub mod window;

#[cfg(windows)]
pub mod win;
