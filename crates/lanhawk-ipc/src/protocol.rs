//! Messages exchanged on the pipe. Fixed, typed command set: no arbitrary execution.

use lanhawk_core::{Alert, Device, DeviceId, Event, Timestamp};
use serde::{Deserialize, Serialize};

/// Bumped on any incompatible change. App and helper must match exactly.
pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello { protocol: u32, app_version: String },
    Request { id: u64, command: Command },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Reply {
    Devices(Vec<Device>),
    Device(Device),
    Presence(Vec<(Timestamp, Option<Timestamp>)>),
    Alerts(Vec<Alert>),
    Ok,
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
    fn server_msg_roundtrip() {
        let m = ServerMsg::Response {
            id: 3,
            result: Err(IpcError::NotFound),
        };
        let s = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<ServerMsg>(&s).unwrap(), m);
    }
}
