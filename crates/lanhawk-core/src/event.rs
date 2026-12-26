use crate::{
    DataPlan, Device, DeviceId, DeviceUsageTick, InternetTick, Network, Outage, RouterStatus,
    Sample, SpeedTestOutcome, SpeedTestProgress, Timestamp, UsageTick,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    NewDevice,
    UntrustedOnline,
    InternetDown,
    /// `Alert::value` is the length of the outage in ms.
    InternetBack,
    /// `Alert::value` is the share of the data plan used, in percent.
    DataLimit,
}

/// Most alerts one reply carries.
pub const ALERTS_REPLY_MAX: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    pub id: i64,
    pub ts: Timestamp,
    /// `None` when the alert is about the network, not a device.
    pub device: Option<DeviceId>,
    pub kind: AlertKind,
    pub value: Option<i64>,
    pub shown: bool,
}

/// Live events pushed by collectors (spec 3.6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Event {
    DeviceSeen(Device),
    NewDevice(Device),
    DeviceLost {
        id: DeviceId,
        at: Timestamp,
    },
    DeviceUpdated(Device),
    DevicesMerged {
        from: DeviceId,
        into: DeviceId,
    },
    DeviceForgotten {
        id: DeviceId,
    },
    Alert(Alert),
    Sample(Sample),
    SpeedTestProgress(SpeedTestProgress),
    SpeedTestDone(SpeedTestOutcome),
    UsageTick(UsageTick),
    DeviceUsageTick(DeviceUsageTick),
    RouterStatus(Box<RouterStatus>),
    /// An outage began (`end` is `None`) or ended.
    Outage(Outage),
    InternetTick(InternetTick),
    DataPlan(Box<DataPlan>),
    /// The networks this PC is on now, with the user's answers.
    Networks(Vec<Network>),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeviceId, Timestamp};

    #[test]
    fn event_json_shape() {
        let v = serde_json::to_value(Event::DeviceLost {
            id: DeviceId(3),
            at: Timestamp(5),
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"type":"device_lost","data":{"id":3,"at":5}})
        );
    }
}

#[cfg(test)]
mod sample_tests {
    use super::*;
    use crate::{Sample, SampleKind};

    #[test]
    fn sample_event_json_shape() {
        let v = serde_json::to_value(Event::Sample(Sample {
            ts: Timestamp(1),
            target: "gateway".into(),
            kind: SampleKind::Ping,
            ms: None,
            jitter_ms: None,
            loss: Some(1.0),
        }))
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"type":"sample","data":{"ts":1,"target":"gateway","kind":"ping","ms":null,"jitter_ms":null,"loss":1.0}})
        );
    }
}

#[cfg(test)]
mod usage_tests {
    use super::*;
    use crate::{ByteCounts, UsageTick};

    #[test]
    fn usage_tick_json_shape() {
        let v = serde_json::to_value(Event::UsageTick(UsageTick {
            at: Timestamp(9),
            collecting: true,
            apps: vec![],
            other: ByteCounts::default(),
        }))
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"type":"usage_tick","data":{"at":9,"collecting":true,"apps":[],"other":{"bytes_in":0,"bytes_out":0}}})
        );
    }
}
