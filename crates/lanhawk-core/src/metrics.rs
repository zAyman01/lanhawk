//! Network metric samples (spec 3.5, 4.2).

use crate::Timestamp;
use serde::{Deserialize, Serialize};

/// Ping target name for the default gateway; DNS target name for the system resolver.
pub const TARGET_GATEWAY: &str = "gateway";
pub const TARGET_SYSTEM_DNS: &str = "system";
/// Public hosts probed by ping and used as DNS resolvers.
pub const PUBLIC_TARGETS: [&str; 2] = ["1.1.1.1", "8.8.8.8"];
/// Row caps that keep a history reply inside one IPC frame.
pub const SAMPLES_REPLY_MAX: usize = 4000;
pub const ROLLUPS_REPLY_MAX: usize = 3000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleKind {
    Ping,
    Dns,
}

/// One probe. `ms` is `None` when the probe was lost. `jitter_ms` and `loss`
/// (fraction 0..1) are the 60 s rolling values for ping samples.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub ts: Timestamp,
    pub target: String,
    pub kind: SampleKind,
    pub ms: Option<f64>,
    pub jitter_ms: Option<f64>,
    pub loss: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RollupBucket {
    Hour,
    Day,
}

/// Aggregate of one target's samples over a UTC hour or day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SampleRollup {
    pub start: Timestamp,
    pub target: String,
    pub kind: SampleKind,
    pub count: u32,
    pub lost: u32,
    pub avg_ms: Option<f64>,
    pub min_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub avg_jitter_ms: Option<f64>,
}

/// Most outages one reply carries.
pub const OUTAGES_REPLY_MAX: usize = 1000;

/// What stopped answering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutageScope {
    /// The router answered, public hosts did not: the provider's side.
    Internet,
    /// The router was silent too: the router itself, a cable or the Wi-Fi.
    Router,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outage {
    pub id: i64,
    pub start: Timestamp,
    /// `None` while it lasts.
    pub end: Option<Timestamp>,
    pub scope: OutageScope,
}
