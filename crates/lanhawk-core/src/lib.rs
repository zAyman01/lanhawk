//! Shared Lanhawk types, events, errors and OS traits. No I/O.

pub mod device;
pub mod event;
pub mod mac;
pub mod metrics;
pub mod registry;
pub mod settings;
pub mod speed;
pub mod time;
pub mod usage;

pub use device::{Device, DeviceId, DeviceType, Observation, ObservationSource, ObserveOutcome};
pub use event::{Alert, AlertKind, Event};
pub use mac::Mac;
pub use metrics::{
    PUBLIC_TARGETS, ROLLUPS_REPLY_MAX, RollupBucket, SAMPLES_REPLY_MAX, Sample, SampleKind,
    SampleRollup, TARGET_GATEWAY, TARGET_SYSTEM_DNS,
};
pub use settings::{PROBE_HOST_MAX, SPEEDTEST_INTERVALS, Settings};
pub use speed::{
    Grade, SpeedPhase, SpeedTest, SpeedTestOutcome, SpeedTestProgress, SpeedTrigger,
    bufferbloat_grade,
};
pub use time::Timestamp;
pub use usage::{
    APP_NAME_MAX, APP_PATH_MAX, AppId, AppSeries, AppUsage, ByteCounts, USAGE_APPS_MAX,
    USAGE_SERIES_TOP, USAGE_TICK_MAX, UsagePoint, UsageRange, UsageSeries, UsageSummary, UsageTick,
};
