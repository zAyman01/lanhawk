//! Speed tests in the helper: one at a time, on demand or on schedule.

use crate::handlers::SharedEngine;
use lanhawk_core::{
    Event, Settings, SpeedTest, SpeedTestOutcome, SpeedTrigger, Timestamp, bufferbloat_grade,
};
use lanhawk_ipc::IpcError;
use lanhawk_metrics::speed::cloudflare::CloudflareServer;
use lanhawk_metrics::speed::{self as runner, RunError, SpeedTestConfig, SpeedTestServer};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::{broadcast, watch};
use tokio_util::sync::CancellationToken;

const HOUR_MS: i64 = 3_600_000;
const SCHEDULE_CHECK: std::time::Duration = std::time::Duration::from_secs(60);

/// Starts, cancels and records speed tests. Generic only so tests can use a
/// stub server.
pub struct SpeedControl<S: SpeedTestServer = CloudflareServer> {
    rt: tokio::runtime::Handle,
    server: Arc<S>,
    engine: SharedEngine,
    events: broadcast::Sender<Event>,
    running: Mutex<Option<(u64, CancellationToken)>>,
    last_run: AtomicU64,
}

impl<S: SpeedTestServer> std::fmt::Debug for SpeedControl<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpeedControl")
            .field("server", &self.server.name())
            .finish_non_exhaustive()
    }
}

/// True when a scheduled run is due: the schedule is on and the newest
/// stored test (of any trigger) is at least the interval old.
pub fn schedule_due(last: Option<Timestamp>, every_hours: Option<u32>, now: Timestamp) -> bool {
    let Some(hours) = every_hours else {
        return false;
    };
    last.is_none_or(|l| now.0.saturating_sub(l.0) >= i64::from(hours) * HOUR_MS)
}

/// The later of two optional times.
pub fn latest(a: Option<Timestamp>, b: Option<Timestamp>) -> Option<Timestamp> {
    a.max(b)
}

impl<S: SpeedTestServer> SpeedControl<S> {
    pub fn new(
        rt: tokio::runtime::Handle,
        server: Arc<S>,
        engine: SharedEngine,
        events: broadcast::Sender<Event>,
    ) -> Arc<Self> {
        Arc::new(SpeedControl {
            rt,
            server,
            engine,
            events,
            running: Mutex::new(None),
            last_run: AtomicU64::new(0),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(u64, CancellationToken)>> {
        self.running.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Starts a run and returns its id; refuses while one is running.
    pub fn start(self: &Arc<Self>, trigger: SpeedTrigger) -> Result<u64, IpcError> {
        let mut running = self.lock();
        if running.is_some() {
            return Err(IpcError::Invalid("a speed test is already running".into()));
        }
        let run = self.last_run.fetch_add(1, Ordering::Relaxed) + 1;
        let token = CancellationToken::new();
        *running = Some((run, token.clone()));
        drop(running);
        let me = self.clone();
        self.rt
            .spawn(async move { me.execute(run, trigger, token).await });
        Ok(run)
    }

    pub fn cancel(&self) {
        if let Some((_, token)) = &*self.lock() {
            token.cancel();
        }
    }

    pub fn is_running(&self) -> bool {
        self.lock().is_some()
    }

    async fn execute(self: Arc<Self>, run: u64, trigger: SpeedTrigger, token: CancellationToken) {
        let ts = Timestamp::now();
        let events = self.events.clone();
        let result = runner::run(
            self.server.clone(),
            &SpeedTestConfig::default(),
            run,
            token,
            move |p| {
                let _ = events.send(Event::SpeedTestProgress(p));
            },
        )
        .await;
        let outcome = match result {
            Ok(m) => {
                let test = SpeedTest {
                    id: 0,
                    ts,
                    down_bps: m.down_bps,
                    up_bps: m.up_bps,
                    latency_ms: m.latency_ms,
                    loaded_latency_ms: m.loaded_latency_ms,
                    grade: bufferbloat_grade(m.latency_ms, m.loaded_latency_ms),
                    server: self.server.name().to_owned(),
                    trigger,
                };
                match self.save(test).await {
                    Some(result) => SpeedTestOutcome::Finished { run, result },
                    None => SpeedTestOutcome::Failed {
                        run,
                        reason: "Could not save the result.".into(),
                    },
                }
            }
            Err(RunError::Cancelled) => SpeedTestOutcome::Cancelled { run },
            Err(RunError::Failed(reason)) => SpeedTestOutcome::Failed { run, reason },
        };
        tracing::info!(?outcome, "speed test ended");
        // Cleared before Done, so a start right after Done is accepted.
        *self.lock() = None;
        let _ = self.events.send(Event::SpeedTestDone(outcome));
    }

    async fn save(&self, test: SpeedTest) -> Option<SpeedTest> {
        let engine = self.engine.clone();
        let r = tokio::task::spawn_blocking(move || {
            let mut eng = engine.lock().unwrap_or_else(|p| p.into_inner());
            eng.registry_mut().insert_speed_test(&test)
        })
        .await;
        match r {
            Ok(Ok(t)) => Some(t),
            Ok(Err(e)) => {
                tracing::error!(error = %e, "saving speed test failed");
                None
            }
            Err(e) => {
                tracing::error!(error = %e, "speed test save task panicked");
                None
            }
        }
    }
}

/// Starts scheduled runs until `shutdown` turns true.
pub async fn run_schedule(
    control: Arc<SpeedControl>,
    settings: Arc<RwLock<Settings>>,
    engine: SharedEngine,
    mut shutdown: watch::Receiver<bool>,
) {
    // Start time of the last scheduled run, whatever its outcome. Only
    // finished runs are stored, so without this a cancelled or failed
    // scheduled run would be retried every minute.
    let mut last_attempt: Option<Timestamp> = None;
    // The first check waits a minute, so a boot is not a burst of traffic.
    let first = tokio::time::Instant::now() + SCHEDULE_CHECK;
    let mut tick = tokio::time::interval_at(first, SCHEDULE_CHECK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let every = settings.read().unwrap_or_else(|p| p.into_inner()).speedtest_every_hours;
                if every.is_none() || control.is_running() {
                    continue;
                }
                let eng = engine.clone();
                let last = tokio::task::spawn_blocking(move || {
                    eng.lock().unwrap_or_else(|p| p.into_inner()).registry().last_speed_test_at()
                })
                .await;
                match last {
                    Ok(Ok(last)) if schedule_due(latest(last, last_attempt), every, Timestamp::now()) => {
                        match control.start(SpeedTrigger::Scheduled) {
                            Ok(_) => last_attempt = Some(Timestamp::now()),
                            Err(e) => tracing::debug!(error = %e, "scheduled speed test not started"),
                        }
                    }
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => tracing::error!(error = %e, "reading last speed test failed"),
                    Err(e) => tracing::error!(error = %e, "schedule task panicked"),
                }
            }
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
    use lanhawk_core::Timestamp;
    use lanhawk_metrics::speed::SpeedTestServer;
    use lanhawk_scan::DiscoveryEngine;
    use lanhawk_store::Store;
    use std::io;
    use std::sync::atomic::AtomicU64;
    use std::time::Duration;

    const H: i64 = 3_600_000;

    #[test]
    fn schedule_due_rules() {
        let now = Timestamp(10 * H);
        assert!(!schedule_due(Some(Timestamp(0)), None, now));
        assert!(schedule_due(None, Some(1), now));
        assert!(!schedule_due(
            Some(Timestamp(now.0 - 59 * 60_000)),
            Some(1),
            now
        ));
        assert!(schedule_due(Some(Timestamp(now.0 - H)), Some(1), now));
        assert!(!schedule_due(Some(Timestamp(now.0 - 5 * H)), Some(6), now));
    }

    #[test]
    fn cancelled_or_failed_scheduled_attempt_waits_full_interval() {
        let now = Timestamp(10 * H);
        // Nothing stored (the attempt was cancelled or failed), but it
        // started 10 minutes ago: not due again for the rest of the hour.
        let attempt = Some(Timestamp(now.0 - 10 * 60_000));
        assert!(!schedule_due(latest(None, attempt), Some(1), now));
        assert!(schedule_due(
            latest(None, Some(Timestamp(now.0 - H))),
            Some(1),
            now
        ));
        assert_eq!(
            latest(Some(Timestamp(5)), Some(Timestamp(9))),
            Some(Timestamp(9))
        );
        assert_eq!(latest(Some(Timestamp(5)), None), Some(Timestamp(5)));
    }

    /// Never answers, so a run stays in its first phase until cancelled.
    struct StallServer;

    impl SpeedTestServer for StallServer {
        fn name(&self) -> &str {
            "Stall"
        }
        async fn latency(&self) -> io::Result<Duration> {
            std::future::pending().await
        }
        async fn download(&self, _: u64, _: &AtomicU64) -> io::Result<()> {
            std::future::pending().await
        }
        async fn upload(&self, _: u64, _: &AtomicU64) -> io::Result<()> {
            std::future::pending().await
        }
    }

    fn control() -> (Arc<SpeedControl<StallServer>>, broadcast::Receiver<Event>) {
        let engine = Arc::new(Mutex::new(DiscoveryEngine::new(
            Store::open_in_memory().unwrap(),
        )));
        let (tx, rx) = broadcast::channel(64);
        let c = SpeedControl::new(
            tokio::runtime::Handle::current(),
            Arc::new(StallServer),
            engine,
            tx,
        );
        (c, rx)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn second_start_rejected() {
        let (c, _rx) = control();
        assert_eq!(c.start(SpeedTrigger::Manual), Ok(1));
        assert!(c.is_running());
        assert!(matches!(
            c.start(SpeedTrigger::Manual),
            Err(IpcError::Invalid(_))
        ));
        c.cancel();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cancel_emits_one_done() {
        let (c, mut rx) = control();
        assert_eq!(c.start(SpeedTrigger::Manual), Ok(1));
        c.cancel();
        let done = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Event::SpeedTestDone(o) = rx.recv().await.unwrap() {
                    return o;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(done, SpeedTestOutcome::Cancelled { run: 1 });
        assert!(!c.is_running());
        assert_eq!(c.start(SpeedTrigger::Manual), Ok(2));
        c.cancel();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let mut dones = 0;
        while let Ok(e) = rx.try_recv() {
            dones += matches!(e, Event::SpeedTestDone(_)) as u32;
        }
        assert_eq!(dones, 1, "exactly one done for run 2");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cancel_when_idle_is_noop() {
        let (c, _rx) = control();
        c.cancel();
        assert!(!c.is_running());
    }
}
