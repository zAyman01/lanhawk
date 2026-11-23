//! Messages exchanged on the pipe. Fixed, typed command set: no arbitrary execution.

use lanhawk_core::{
    Alert, Device, DeviceId, Event, RollupBucket, Sample, SampleRollup, Settings, SpeedTest,
    Timestamp,
};
use serde::{Deserialize, Serialize};

/// Bumped on any incompatible change. App and helper must match exactly.
pub const PROTOCOL_VERSION: u32 = 2;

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
    SpeedTestStarted { run: u64 },
    SpeedTests(Vec<SpeedTest>),
    Settings(Settings),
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
    fn server_msg_roundtrip() {
        let m = ServerMsg::Response {
            id: 3,
            result: Err(IpcError::NotFound),
        };
        let s = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<ServerMsg>(&s).unwrap(), m);
    }
}
