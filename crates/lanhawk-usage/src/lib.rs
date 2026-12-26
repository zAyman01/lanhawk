//! Per-app network usage on this PC via ETW.

pub mod buckets;
pub mod identity;
pub mod resolver;
pub mod tally;

pub use buckets::{day_start, hour_start, plan_cycle, range_start, split_hours};
pub use identity::{AppIdentity, exe_identity, is_svchost, svchost_identity};
pub use resolver::{ProcessOs, Resolver};
pub use tally::{Counts, Direction, Tally, attribute, classify, is_internet, is_loopback};

#[cfg(windows)]
pub mod win;

#[derive(Debug, thiserror::Error)]
pub enum UsageError {
    #[error("ETW: {0}")]
    Etw(String),
    #[error("OS: {0}")]
    Os(String),
}
