//! Speed test results and progress (spec 4.3).

use crate::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedPhase {
    Latency,
    Download,
    Upload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedTrigger {
    Manual,
    Scheduled,
}

/// Bufferbloat grade from the latency increase under load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grade {
    APlus,
    A,
    B,
    C,
    D,
    F,
}

pub fn bufferbloat_grade(idle_ms: f64, loaded_ms: f64) -> Grade {
    let rise = (loaded_ms - idle_ms).max(0.0);
    match rise {
        r if r < 5.0 => Grade::APlus,
        r if r < 30.0 => Grade::A,
        r if r < 60.0 => Grade::B,
        r if r < 200.0 => Grade::C,
        r if r < 400.0 => Grade::D,
        _ => Grade::F,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedTest {
    pub id: i64,
    pub ts: Timestamp,
    pub down_bps: f64,
    pub up_bps: f64,
    pub latency_ms: f64,
    pub loaded_latency_ms: f64,
    pub grade: Grade,
    pub server: String,
    pub trigger: SpeedTrigger,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedTestProgress {
    pub run: u64,
    pub phase: SpeedPhase,
    /// Share of the current phase done, 0..=1.
    pub fraction: f32,
    pub current_bps: Option<f64>,
    pub latency_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum SpeedTestOutcome {
    Finished { run: u64, result: SpeedTest },
    Failed { run: u64, reason: String },
    Cancelled { run: u64 },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grade_thresholds() {
        let g = |l| bufferbloat_grade(10.0, l);
        assert_eq!(g(14.9), Grade::APlus);
        assert_eq!(g(15.0), Grade::A);
        assert_eq!(g(39.9), Grade::A);
        assert_eq!(g(40.0), Grade::B);
        assert_eq!(g(70.0), Grade::C);
        assert_eq!(g(210.0), Grade::D);
        assert_eq!(g(410.0), Grade::F);
        assert_eq!(g(5.0), Grade::APlus);
    }

    #[test]
    fn outcome_json_shape() {
        assert_eq!(
            serde_json::to_value(SpeedTestOutcome::Cancelled { run: 4 }).unwrap(),
            serde_json::json!({"type":"cancelled","data":{"run":4}})
        );
        assert_eq!(serde_json::to_value(Grade::APlus).unwrap(), "a_plus");
    }
}
