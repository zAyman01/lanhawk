use crate::{Device, DeviceId, Sample, SpeedTestOutcome, SpeedTestProgress, Timestamp};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    NewDevice,
    UntrustedOnline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    pub id: i64,
    pub ts: Timestamp,
    pub device: DeviceId,
    pub kind: AlertKind,
    pub shown: bool,
}

/// Live events pushed by collectors (spec 3.6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Event {
    DeviceSeen(Device),
    NewDevice(Device),
    DeviceLost { id: DeviceId, at: Timestamp },
    DeviceUpdated(Device),
    DevicesMerged { from: DeviceId, into: DeviceId },
    Alert(Alert),
    Sample(Sample),
    SpeedTestProgress(SpeedTestProgress),
    SpeedTestDone(SpeedTestOutcome),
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
