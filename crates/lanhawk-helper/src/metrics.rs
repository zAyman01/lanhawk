//! Metrics collection: probes on the live-mode cadence, samples into the
//! store and onto the event stream, hourly rollups.

use crate::handlers::SharedEngine;
use lanhawk_core::{Event, Sample, Timestamp};
use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

/// How long one `SetLiveMode { on: true }` keeps 1 s probing.
pub const LIVE_LEASE: Duration = Duration::from_secs(30);
const ROLLUP_EVERY: Duration = Duration::from_secs(3600);

/// 1 s probing while the app's Metrics page is visible. A lease, so a
/// closed or crashed app drops the helper back to 10 s by itself.
#[derive(Debug, Default)]
pub struct LiveLease {
    until: Mutex<Option<Instant>>,
}

impl LiveLease {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Instant>> {
        self.until.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn renew(&self, now: Instant) {
        *self.lock() = Some(now + LIVE_LEASE);
    }

    pub fn clear(&self) {
        *self.lock() = None;
    }

    pub fn is_live(&self, now: Instant) -> bool {
        self.lock().is_some_and(|until| now < until)
    }
}

/// Writes samples to the store, then broadcasts them.
async fn record(
    engine: &SharedEngine,
    events: &tokio::sync::broadcast::Sender<Event>,
    samples: Vec<Sample>,
) {
    if samples.is_empty() {
        return;
    }
    let eng = engine.clone();
    let rows = samples.clone();
    let saved = tokio::task::spawn_blocking(move || {
        let mut eng = eng.lock().unwrap_or_else(|p| p.into_inner());
        eng.registry_mut().insert_samples(&rows)
    })
    .await;
    match saved {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::error!(error = %e, "saving samples failed"),
        Err(e) => tracing::error!(error = %e, "sample save task panicked"),
    }
    for s in samples {
        let _ = events.send(Event::Sample(s));
    }
}

async fn rollup(engine: &SharedEngine) {
    let eng = engine.clone();
    let r = tokio::task::spawn_blocking(move || {
        let mut eng = eng.lock().unwrap_or_else(|p| p.into_inner());
        eng.registry_mut().rollup_and_prune(Timestamp::now())
    })
    .await;
    match r {
        Ok(Ok(())) => tracing::debug!("rollup done"),
        Ok(Err(e)) => tracing::error!(error = %e, "rollup failed"),
        Err(e) => tracing::error!(error = %e, "rollup task panicked"),
    }
}

/// Probes until `shutdown` turns true.
#[cfg(windows)]
pub async fn run(
    engine: SharedEngine,
    events: tokio::sync::broadcast::Sender<Event>,
    lease: std::sync::Arc<LiveLease>,
    targets: impl Fn() -> lanhawk_metrics::probe::ProbeTargets + Send,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    use lanhawk_metrics::schedule::ProbeSchedule;
    use lanhawk_metrics::win::Prober;
    use tokio::time::{MissedTickBehavior, interval};

    let mut prober = Prober::default();
    let mut schedule = ProbeSchedule::default();
    let mut tick = interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut rollups = interval(ROLLUP_EVERY);
    rollups.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let now = Instant::now();
                let due = schedule.due(now, lease.is_live(now));
                let t = targets();
                let at = Timestamp::now();
                if due.ping {
                    let s = prober.ping_round(&t, at).await;
                    record(&engine, &events, s).await;
                }
                if due.dns {
                    let s = prober.dns_round(&t, at).await;
                    record(&engine, &events, s).await;
                }
            }
            _ = rollups.tick() => rollup(&engine).await,
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_lease_expires_after_30s() {
        let lease = LiveLease::default();
        let t = Instant::now();
        assert!(!lease.is_live(t));
        lease.renew(t);
        assert!(lease.is_live(t + Duration::from_secs(29)));
        assert!(!lease.is_live(t + Duration::from_secs(30)));
        lease.renew(t);
        lease.clear();
        assert!(!lease.is_live(t));
    }
}
