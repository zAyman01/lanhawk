//! User settings stored by the helper.

use crate::AdapterKind;
use serde::{Deserialize, Serialize};

/// Allowed speed test schedule intervals, in hours.
pub const SPEEDTEST_INTERVALS: [u32; 5] = [1, 3, 6, 12, 24];
/// Allowed network scan intervals, in seconds.
pub const SCAN_INTERVALS: [u32; 5] = [30, 60, 120, 300, 600];
/// Allowed retention of raw samples and of hourly data, in days.
pub const RAW_KEEP_DAYS: [u32; 5] = [1, 3, 7, 14, 30];
pub const HOURLY_KEEP_DAYS: [u32; 4] = [30, 90, 180, 365];
/// Longest accepted custom probe host.
pub const PROBE_HOST_MAX: usize = 100;
/// Largest data plan, in GB (1 GB = 10^9 bytes, as providers count).
pub const DATA_LIMIT_GB_MAX: u32 = 100_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Extra host to ping, as the user typed it.
    pub probe_host: Option<String>,
    /// Scheduled speed test interval; `None` means off.
    pub speedtest_every_hours: Option<u32>,
    pub scan_interval_secs: u32,
    /// Raw samples are kept this long; daily totals are kept forever.
    pub raw_keep_days: u32,
    pub hourly_keep_days: u32,
    /// Router adapter chosen by the user; `None` picks automatically.
    pub router_adapter: Option<AdapterKind>,
    pub notify_new_device: bool,
    pub notify_untrusted: bool,
    pub notify_internet: bool,
    pub notify_data_limit: bool,
    pub check_updates: bool,
    /// Monthly data plan in GB; `None` means unlimited.
    pub data_limit_gb: Option<u32>,
    /// Day of the month the plan renews, 1 to 31. In a shorter month it
    /// renews on the last day.
    pub data_cycle_day: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            probe_host: None,
            speedtest_every_hours: None,
            scan_interval_secs: 60,
            raw_keep_days: 7,
            hourly_keep_days: 90,
            router_adapter: None,
            notify_new_device: true,
            notify_untrusted: true,
            notify_internet: true,
            notify_data_limit: true,
            check_updates: true,
            data_limit_gb: None,
            data_cycle_day: 1,
        }
    }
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
        // A row saved by v3 keeps its values and gains the new defaults.
        let s: Settings =
            serde_json::from_str(r#"{"probe_host":"nas","speedtest_every_hours":6}"#).unwrap();
        assert_eq!(s.probe_host.as_deref(), Some("nas"));
        assert_eq!((s.scan_interval_secs, s.raw_keep_days), (60, 7));
        assert!(s.notify_new_device && s.notify_untrusted && s.check_updates);
        assert!(s.notify_internet && s.notify_data_limit);
        assert_eq!((s.data_limit_gb, s.data_cycle_day), (None, 1));
    }

    #[test]
    fn old_adapter_name_does_not_reset_the_settings() {
        let s: Settings =
            serde_json::from_str(r#"{"router_adapter":"openwrt","scan_interval_secs":300}"#)
                .unwrap();
        assert_eq!(s.router_adapter, Some(AdapterKind::Ssh));
        assert_eq!(s.scan_interval_secs, 300);
    }

    #[test]
    fn defaults_are_allowed_values() {
        let s = Settings::default();
        assert!(SCAN_INTERVALS.contains(&s.scan_interval_secs));
        assert!(RAW_KEEP_DAYS.contains(&s.raw_keep_days));
        assert!(HOURLY_KEEP_DAYS.contains(&s.hourly_keep_days));
    }
}
