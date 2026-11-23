//! User settings stored by the helper.

use serde::{Deserialize, Serialize};

/// Allowed speed test schedule intervals, in hours.
pub const SPEEDTEST_INTERVALS: [u32; 5] = [1, 3, 6, 12, 24];
/// Longest accepted custom probe host.
pub const PROBE_HOST_MAX: usize = 100;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Extra host to ping, as the user typed it.
    #[serde(default)]
    pub probe_host: Option<String>,
    /// Scheduled speed test interval; `None` means off.
    #[serde(default)]
    pub speedtest_every_hours: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_missing_fields_default() {
        assert_eq!(
            serde_json::from_str::<Settings>("{}").unwrap(),
            Settings::default()
        );
    }
}
