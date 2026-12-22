//! Shared Lanhawk types, events, errors and OS traits. No I/O.

pub mod device;
pub mod event;
pub mod mac;
pub mod metrics;
pub mod registry;
pub mod router;
pub mod settings;
pub mod speed;
pub mod time;
pub mod update;
pub mod usage;

pub use device::{Device, DeviceId, DeviceType, Observation, ObservationSource, ObserveOutcome};
pub use event::{Alert, AlertKind, Event};
pub use mac::Mac;
pub use metrics::{
    PUBLIC_TARGETS, ROLLUPS_REPLY_MAX, RollupBucket, SAMPLES_REPLY_MAX, Sample, SampleKind,
    SampleRollup, TARGET_GATEWAY, TARGET_SYSTEM_DNS,
};
pub use router::{
    AdapterKind, Capabilities, DetectedAdapter, DeviceUsage, DeviceUsageTick, ROUTER_SECRET_MAX,
    ROUTER_USERNAME_MAX, RouterClient, RouterCredentials, RouterHint, RouterStatus,
    SNMP_PASSWORD_MIN, Secret, SnmpAuth, TrafficCounter, WanCounters, WanRate,
};
pub use settings::{
    HOURLY_KEEP_DAYS, PROBE_HOST_MAX, RAW_KEEP_DAYS, SCAN_INTERVALS, SPEEDTEST_INTERVALS, Settings,
};
pub use speed::{
    Grade, SpeedPhase, SpeedTest, SpeedTestOutcome, SpeedTestProgress, SpeedTrigger,
    bufferbloat_grade,
};
pub use time::Timestamp;
pub use update::{INSTALLER_MAX, UPDATE_KEY, Version, updates_enabled};
pub use usage::{
    APP_NAME_MAX, APP_PATH_MAX, AppId, AppUsage, ByteCounts, HourSlice, SeriesRow, USAGE_APPS_MAX,
    USAGE_DEVICES_MAX, USAGE_SERIES_TOP, USAGE_TICK_MAX, UsagePoint, UsageRange, UsageSeries,
    UsageSummary, UsageTick,
};
