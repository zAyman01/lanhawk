use lanhawk_core::{Observation, Timestamp};

/// One batch of sightings from the scanner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanReport {
    pub observations: Vec<Observation>,
    /// True only for the periodic full-subnet sweep. Devices missing from a
    /// complete sweep are marked offline; partial (listener) reports never do.
    pub complete_sweep: bool,
    pub at: Timestamp,
}
