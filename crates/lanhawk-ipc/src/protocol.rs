//! Messages exchanged on the pipe. Fixed, typed command set: no arbitrary execution.

use lanhawk_core::{
    Alert, AppId, Device, DeviceId, DeviceUsage, Event, RollupBucket, RouterCredentials,
    RouterStatus, Sample, SampleRollup, Settings, SpeedTest, Timestamp, UsagePoint, UsageRange,
    UsageSeries, UsageSummary,
};
use serde::{Deserialize, Serialize};

/// Bumped on any incompatible change. App and helper must match exactly.
pub const PROTOCOL_VERSION: u32 = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello { protocol: u32, app_version: String },
    Request { id: u64, command: Command },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ServerMsg {
    HelloOk {
        helper_version: String,
    },
    VersionMismatch {
        helper_protocol: u32,
        helper_version: String,
    },
    Response {
        id: u64,
        result: Result<Reply, IpcError>,
    },
    Event(Event),
    /// Events were dropped; the client must re-query.
    Resync,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Command {
    ListDevices,
    DevicePresence {
        id: DeviceId,
        from: Timestamp,
        to: Timestamp,
    },
    SetLabel {
        id: DeviceId,
        label: Option<String>,
    },
    SetPinned {
        id: DeviceId,
        pinned: bool,
    },
    SetTrusted {
        id: DeviceId,
        trusted: bool,
    },
    MergeDevices {
        from: DeviceId,
        into: DeviceId,
    },
    UnshownAlerts,
    MarkAlertsShown {
        ids: Vec<i64>,
    },
    Subscribe,
    /// Raw samples; at most 10 minutes.
    SamplesRange {
        from: Timestamp,
        to: Timestamp,
    },
    SampleRollups {
        bucket: RollupBucket,
        from: Timestamp,
        to: Timestamp,
    },
    /// `on: true` keeps 1 s probing for the live lease; repeat to renew.
    SetLiveMode {
        on: bool,
    },
    StartSpeedTest,
    CancelSpeedTest,
    SpeedTests {
        limit: u32,
    },
    GetSettings,
    SetSettings(Settings),
    UsageSummary {
        range: UsageRange,
    },
    /// Stacked-chart data for the range's top apps.
    UsageSeries {
        range: UsageRange,
    },
    /// One app's buckets over the range.
    UsageApp {
        app: AppId,
        range: UsageRange,
    },
    RouterStatus,
    /// Saves the login for the current router; the reply never repeats it.
    SetRouterCredentials(RouterCredentials),
    /// Forgets the login and key of the current router.
    ClearRouterCredentials,
    /// The public key to add to the router. The private key stays in the helper.
    GenerateRouterKey,
    /// Looks at the router again.
    DetectRouter,
    /// Devices by total over the range; needs a router that reports traffic.
    DeviceUsageSummary {
        range: UsageRange,
    },
    DeviceUsageSeries {
        range: UsageRange,
    },
    /// One device's buckets over the range.
    DeviceUsage {
        device: DeviceId,
        range: UsageRange,
    },
    /// Installs a downloaded installer after checking its signature.
    ApplyUpdate {
        path: String,
        signature: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Reply {
    Devices(Vec<Device>),
    Device(Device),
    Presence(Vec<(Timestamp, Option<Timestamp>)>),
    Alerts(Vec<Alert>),
    Ok,
    Samples(Vec<Sample>),
    Rollups(Vec<SampleRollup>),
    SpeedTestStarted {
        run: u64,
    },
    SpeedTests(Vec<SpeedTest>),
    Settings(Settings),
    UsageSummary(UsageSummary),
    UsageSeries(UsageSeries),
    UsagePoints(Vec<UsagePoint>),
    RouterStatus(Box<RouterStatus>),
    /// OpenSSH public key line.
    RouterKey(String),
    DeviceUsage(Vec<DeviceUsage>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum IpcError {
    #[error("invalid request: {0}")]
    Invalid(String),
    #[error("not found")]
    NotFound,
    #[error("internal error")]
    Internal,
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::{
        PROBE_HOST_MAX, ROLLUPS_REPLY_MAX, SAMPLES_REPLY_MAX, Sample, SampleKind, SampleRollup,
    };

    #[test]
    fn command_json_shape() {
        let v = serde_json::to_value(Command::SetPinned {
            id: DeviceId(1),
            pinned: true,
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"type":"set_pinned","data":{"id":1,"pinned":true}})
        );
        let v = serde_json::to_value(Command::ListDevices).unwrap();
        assert_eq!(v, serde_json::json!({"type":"list_devices"}));
    }

    #[test]
    fn set_live_mode_json_shape() {
        assert_eq!(
            serde_json::to_value(Command::SetLiveMode { on: true }).unwrap(),
            serde_json::json!({"type":"set_live_mode","data":{"on":true}})
        );
    }

    const WORST: f64 = -123.456_789_012_345_67;

    fn frame_len(reply: Reply) -> usize {
        serde_json::to_vec(&ServerMsg::Response {
            id: u64::MAX,
            result: Ok(reply),
        })
        .unwrap()
        .len()
    }

    #[test]
    fn samples_reply_worst_case_fits_frame() {
        let s = Sample {
            ts: Timestamp(i64::MAX),
            target: "a".repeat(PROBE_HOST_MAX),
            kind: SampleKind::Dns,
            ms: Some(WORST),
            jitter_ms: Some(WORST),
            loss: Some(WORST),
        };
        let len = frame_len(Reply::Samples(vec![s; SAMPLES_REPLY_MAX]));
        assert!(len < crate::MAX_FRAME as usize, "{len}");
    }

    #[test]
    fn rollups_reply_worst_case_fits_frame() {
        let r = SampleRollup {
            start: Timestamp(i64::MAX),
            target: "a".repeat(PROBE_HOST_MAX),
            kind: SampleKind::Ping,
            count: u32::MAX,
            lost: u32::MAX,
            avg_ms: Some(WORST),
            min_ms: Some(WORST),
            max_ms: Some(WORST),
            avg_jitter_ms: Some(WORST),
        };
        let len = frame_len(Reply::Rollups(vec![r; ROLLUPS_REPLY_MAX]));
        assert!(len < crate::MAX_FRAME as usize, "{len}");
    }

    #[test]
    fn usage_command_json_shape() {
        use lanhawk_core::{AppId, UsageRange};
        assert_eq!(
            serde_json::to_value(Command::UsageApp {
                app: AppId(3),
                range: UsageRange::Month
            })
            .unwrap(),
            serde_json::json!({"type":"usage_app","data":{"app":3,"range":"month"}})
        );
        assert_eq!(
            serde_json::to_value(Command::UsageSummary {
                range: UsageRange::Today
            })
            .unwrap(),
            serde_json::json!({"type":"usage_summary","data":{"range":"today"}})
        );
    }

    #[test]
    fn usage_replies_worst_case_fit_frame() {
        use lanhawk_core::{
            APP_NAME_MAX, APP_PATH_MAX, AppId, AppUsage, ByteCounts, DeviceUsage, DeviceUsageTick,
            RollupBucket, SeriesRow, USAGE_APPS_MAX, USAGE_DEVICES_MAX, USAGE_SERIES_TOP,
            USAGE_TICK_MAX, UsagePoint, UsageSeries, UsageSummary, UsageTick,
        };
        // Hourly buckets for a 31-day span: far more than any range uses.
        const BUCKETS: usize = 744;
        let app = AppUsage {
            app_id: AppId(i64::MAX),
            name: "é".repeat(APP_NAME_MAX),
            path: Some("é".repeat(APP_PATH_MAX)),
            bytes_in: u64::MAX,
            bytes_out: u64::MAX,
        };
        let max = ByteCounts {
            bytes_in: u64::MAX,
            bytes_out: u64::MAX,
        };
        let len = frame_len(Reply::UsageSummary(UsageSummary {
            collecting: true,
            apps: vec![app.clone(); USAGE_APPS_MAX],
            other: max,
        }));
        assert!(len < crate::MAX_FRAME as usize, "summary {len}");
        let series = SeriesRow {
            id: Some(i64::MAX),
            name: "é".repeat(APP_NAME_MAX),
            totals: vec![u64::MAX; BUCKETS],
        };
        let len = frame_len(Reply::UsageSeries(UsageSeries {
            bucket: RollupBucket::Hour,
            starts: vec![Timestamp(i64::MAX); BUCKETS],
            series: vec![series; USAGE_SERIES_TOP + 1],
        }));
        assert!(len < crate::MAX_FRAME as usize, "series {len}");
        let point = UsagePoint {
            start: Timestamp(i64::MAX),
            bytes_in: u64::MAX,
            bytes_out: u64::MAX,
        };
        let len = frame_len(Reply::UsagePoints(vec![point; BUCKETS]));
        assert!(len < crate::MAX_FRAME as usize, "points {len}");
        let tick = ServerMsg::Event(Event::UsageTick(UsageTick {
            at: Timestamp(i64::MAX),
            collecting: true,
            apps: vec![app; USAGE_TICK_MAX],
            other: max,
        }));
        let len = serde_json::to_vec(&tick).unwrap().len();
        assert!(len < crate::MAX_FRAME as usize, "tick {len}");
        let device = DeviceUsage {
            device_id: DeviceId(i64::MAX),
            bytes_in: u64::MAX,
            bytes_out: u64::MAX,
        };
        let len = frame_len(Reply::DeviceUsage(vec![device; USAGE_DEVICES_MAX]));
        assert!(len < crate::MAX_FRAME as usize, "devices {len}");
        let tick = ServerMsg::Event(Event::DeviceUsageTick(DeviceUsageTick {
            at: Timestamp(i64::MAX),
            hour: Timestamp(i64::MAX),
            devices: vec![device; USAGE_DEVICES_MAX],
        }));
        let len = serde_json::to_vec(&tick).unwrap().len();
        assert!(len < crate::MAX_FRAME as usize, "device tick {len}");
    }

    #[test]
    fn router_command_json_shape_and_redaction() {
        use lanhawk_core::Secret;
        let cmd = Command::SetRouterCredentials(RouterCredentials::SshPassword {
            username: "root".into(),
            password: Secret("hunter2".into()),
            port: 22,
        });
        assert_eq!(
            serde_json::to_value(&cmd).unwrap(),
            serde_json::json!({"type":"set_router_credentials","data":{"type":"ssh_password",
                "data":{"username":"root","password":"hunter2","port":22}}})
        );
        let shown = format!(
            "{:?}",
            ClientMsg::Request {
                id: 1,
                command: cmd
            }
        );
        assert!(!shown.contains("hunter2"), "{shown}");
    }

    #[test]
    fn server_msg_roundtrip() {
        let m = ServerMsg::Response {
            id: 3,
            result: Err(IpcError::NotFound),
        };
        let s = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<ServerMsg>(&s).unwrap(), m);
    }
}
