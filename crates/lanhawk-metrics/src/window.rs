//! Rolling 60 s window of ping results for loss and jitter (spec 4.2).

use lanhawk_core::Timestamp;
use std::collections::VecDeque;

pub const WINDOW_MS: i64 = 60_000;

#[derive(Debug, Clone)]
pub struct RollingWindow {
    span_ms: i64,
    points: VecDeque<(Timestamp, Option<f64>)>,
}

impl RollingWindow {
    pub fn new(span_ms: i64) -> Self {
        RollingWindow {
            span_ms,
            points: VecDeque::new(),
        }
    }

    /// Adds a result (`None` = lost) and drops points that fell out of the span.
    pub fn push(&mut self, ts: Timestamp, rtt_ms: Option<f64>) {
        self.points.push_back((ts, rtt_ms));
        let cutoff = ts.0.saturating_sub(self.span_ms);
        while self.points.front().is_some_and(|(t, _)| t.0 <= cutoff) {
            self.points.pop_front();
        }
    }

    /// Fraction of probes lost, 0..=1.
    pub fn loss(&self) -> Option<f64> {
        if self.points.is_empty() {
            return None;
        }
        let lost = self.points.iter().filter(|(_, r)| r.is_none()).count();
        Some(lost as f64 / self.points.len() as f64)
    }

    /// Mean absolute difference between consecutive answered RTTs.
    pub fn jitter(&self) -> Option<f64> {
        let rtts: Vec<f64> = self.points.iter().filter_map(|(_, r)| *r).collect();
        if rtts.len() < 2 {
            return None;
        }
        let sum: f64 = rtts.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
        Some(sum / (rtts.len() - 1) as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::Timestamp;

    #[test]
    fn loss_and_jitter_basic() {
        let mut w = RollingWindow::new(WINDOW_MS);
        for (t, r) in [
            (0, Some(10.0)),
            (1000, Some(20.0)),
            (2000, None),
            (3000, Some(15.0)),
        ] {
            w.push(Timestamp(t), r);
        }
        assert_eq!(w.loss(), Some(0.25));
        assert_eq!(w.jitter(), Some(7.5));
    }

    #[test]
    fn evicts_older_than_span() {
        let mut w = RollingWindow::new(WINDOW_MS);
        w.push(Timestamp(0), None);
        w.push(Timestamp(60_000), Some(5.0));
        assert_eq!(w.loss(), Some(0.0));
    }

    #[test]
    fn all_lost_window_reports_full_loss_no_jitter() {
        let mut w = RollingWindow::new(WINDOW_MS);
        for t in 0..5 {
            w.push(Timestamp(t * 1000), None);
        }
        assert_eq!(w.loss(), Some(1.0));
        assert_eq!(w.jitter(), None);
    }

    #[test]
    fn empty_window_has_no_values() {
        let w = RollingWindow::new(WINDOW_MS);
        assert_eq!(w.loss(), None);
        assert_eq!(w.jitter(), None);
    }
}
