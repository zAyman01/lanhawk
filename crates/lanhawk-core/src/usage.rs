//! Network usage per app on this PC and per device on the LAN (spec 4.4).

use crate::{RollupBucket, Timestamp};
use serde::{Deserialize, Serialize};

/// Reply caps that keep usage replies and events inside one IPC frame.
pub const USAGE_APPS_MAX: usize = 500;
pub const USAGE_TICK_MAX: usize = 200;
pub const USAGE_DEVICES_MAX: usize = 4000;
/// Apps or devices that get their own series in the stacked chart; the rest are "Other".
pub const USAGE_SERIES_TOP: usize = 8;
/// Length caps (chars) for an app's display name and path.
pub const APP_NAME_MAX: usize = 256;
pub const APP_PATH_MAX: usize = 520;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AppId(pub i64);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByteCounts {
    pub bytes_in: u64,
    pub bytes_out: u64,
}

impl ByteCounts {
    pub fn total(&self) -> u64 {
        self.bytes_in.saturating_add(self.bytes_out)
    }

    pub fn add(&mut self, other: ByteCounts) {
        self.bytes_in = self.bytes_in.saturating_add(other.bytes_in);
        self.bytes_out = self.bytes_out.saturating_add(other.bytes_out);
    }
}

/// One app's bytes over a range or a tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppUsage {
    pub app_id: AppId,
    pub name: String,
    pub path: Option<String>,
    pub bytes_in: u64,
    pub bytes_out: u64,
}

/// Today = local midnight to now; Week and Month = the last 7 and 30 local
/// dates including today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageRange {
    Today,
    Week,
    Month,
}

impl UsageRange {
    /// Chart bucket for the range: local hours, or local days for Month.
    pub fn bucket(self) -> RollupBucket {
        match self {
            UsageRange::Today | UsageRange::Week => RollupBucket::Hour,
            UsageRange::Month => RollupBucket::Day,
        }
    }
}

/// Apps sorted by total, at most `USAGE_APPS_MAX`; the rest summed in `other`.
/// `collecting` is false while the helper cannot read network activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageSummary {
    pub collecting: bool,
    pub apps: Vec<AppUsage>,
    pub other: ByteCounts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsagePoint {
    pub start: Timestamp,
    pub bytes_in: u64,
    pub bytes_out: u64,
}

/// One app or device. `totals[i]` is bytes in + out at
/// `UsageSeries::starts[i]`. `id` is `None` for the "Other" series.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeriesRow {
    pub id: Option<i64>,
    pub name: String,
    pub totals: Vec<u64>,
}

/// Stacked-chart data: buckets with data only, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageSeries {
    pub bucket: RollupBucket,
    pub starts: Vec<Timestamp>,
    pub series: Vec<SeriesRow>,
}

/// Who counted internet traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataSource {
    /// The router's own totals: the whole network.
    Router,
    /// This PC only, because the router gives no totals. Traffic inside the
    /// network is left out.
    ThisPc,
}

/// Internet traffic over a range, from the best source there is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InternetUsage {
    pub source: DataSource,
    pub points: Vec<UsagePoint>,
}

/// Internet bytes just counted for one local hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InternetTick {
    pub source: DataSource,
    pub hour: Timestamp,
    pub bytes_in: u64,
    pub bytes_out: u64,
}

/// Internet use in the current cycle of the data plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataPlan {
    pub source: DataSource,
    /// First day of the cycle, and first day of the next one.
    pub start: Timestamp,
    pub end: Timestamp,
    /// Bytes used, in + out, including the user's correction.
    pub used: u64,
    pub limit: Option<u64>,
    /// The user told us what the provider counted in this cycle.
    pub corrected: bool,
    /// Counted bytes by local day, oldest first, days with data only.
    pub days: Vec<UsagePoint>,
}

/// A part of an interval inside one local clock hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HourSlice {
    pub hour: Timestamp,
    /// Start of the hour's local date.
    pub day: Timestamp,
    pub ms: i64,
}

/// Per-app deltas of one flush, at most `USAGE_TICK_MAX` apps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageTick {
    pub at: Timestamp,
    /// Whether the collector is running now; a tick with no bytes reports a
    /// change of this alone.
    pub collecting: bool,
    pub apps: Vec<AppUsage>,
    pub other: ByteCounts,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RollupBucket;

    #[test]
    fn usage_range_json() {
        assert_eq!(
            serde_json::to_value(UsageRange::Week).unwrap(),
            serde_json::json!("week")
        );
        assert_eq!(
            serde_json::from_value::<UsageRange>(serde_json::json!("today")).unwrap(),
            UsageRange::Today
        );
    }

    #[test]
    fn range_buckets() {
        assert_eq!(UsageRange::Today.bucket(), RollupBucket::Hour);
        assert_eq!(UsageRange::Week.bucket(), RollupBucket::Hour);
        assert_eq!(UsageRange::Month.bucket(), RollupBucket::Day);
    }

    #[test]
    fn byte_counts_add_total() {
        let mut c = ByteCounts {
            bytes_in: 5,
            bytes_out: 7,
        };
        c.add(ByteCounts {
            bytes_in: 1,
            bytes_out: 2,
        });
        assert_eq!(
            c,
            ByteCounts {
                bytes_in: 6,
                bytes_out: 9
            }
        );
        assert_eq!(c.total(), 15);
    }
}
