//! Speed test runner (spec 4.3). Generic over the server so tests can drive
//! it with a fake link under paused time.
//!
//! Method: latency is the median of sequential tiny requests. Download and
//! upload each run parallel streams for a fixed phase; throughput counts the
//! bytes after a warm-up. Loaded latency is the median of probes sent during
//! both load phases. Cancel or the phase deadline drops every in-flight
//! request future, which is what stops the traffic.

use futures_util::future::join_all;
use lanhawk_core::{SpeedPhase, SpeedTestProgress};
use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::time::{Instant, interval, sleep};
use tokio_util::sync::CancellationToken;

pub mod cloudflare;

pub trait SpeedTestServer: Send + Sync + 'static {
    fn name(&self) -> &str;
    /// One tiny request; time until response headers.
    fn latency(&self) -> impl Future<Output = io::Result<Duration>> + Send;
    /// Downloads `bytes`, adding each received chunk's length to `counter`.
    fn download(
        &self,
        bytes: u64,
        counter: &AtomicU64,
    ) -> impl Future<Output = io::Result<()>> + Send;
    /// Uploads `bytes`, adding each chunk handed to the transport to `counter`.
    fn upload(
        &self,
        bytes: u64,
        counter: &AtomicU64,
    ) -> impl Future<Output = io::Result<()>> + Send;
}

#[derive(Debug, Clone)]
pub struct SpeedTestConfig {
    pub latency_probes: u32,
    pub streams: usize,
    pub phase: Duration,
    pub warmup: Duration,
    pub request_bytes: u64,
    pub loaded_probe_every: Duration,
    pub tick: Duration,
}

impl Default for SpeedTestConfig {
    fn default() -> Self {
        SpeedTestConfig {
            latency_probes: 20,
            streams: 6,
            phase: Duration::from_secs(10),
            warmup: Duration::from_secs(2),
            request_bytes: 25_000_000,
            loaded_probe_every: Duration::from_millis(250),
            tick: Duration::from_millis(250),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    pub down_bps: f64,
    pub up_bps: f64,
    pub latency_ms: f64,
    pub loaded_latency_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    Cancelled,
    Failed(String),
}

/// A stream gives up after this many failed requests in a row.
const STREAM_MAX_FAILURES: u32 = 4;
/// One idle latency probe may take this long before it counts as failed.
const LATENCY_PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// This many failed latency probes in a row end the run as unreachable.
const LATENCY_MAX_FAILURES_IN_A_ROW: u32 = 3;
/// Window for the live throughput shown during a phase.
const CURRENT_WINDOW: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dir {
    Down,
    Up,
}

fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let m = v.len() / 2;
    Some(if v.len().is_multiple_of(2) {
        (v[m - 1] + v[m]) / 2.0
    } else {
        v[m]
    })
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

pub async fn run<S: SpeedTestServer>(
    server: Arc<S>,
    cfg: &SpeedTestConfig,
    run: u64,
    cancel: CancellationToken,
    mut progress: impl FnMut(SpeedTestProgress) + Send,
) -> Result<Measured, RunError> {
    let work = async {
        let latency_ms = latency_phase(&*server, cfg, run, &mut progress).await?;
        let mut loaded = Vec::new();
        let down_bps =
            load_phase(&*server, cfg, run, Dir::Down, &mut loaded, &mut progress).await?;
        let up_bps = load_phase(&*server, cfg, run, Dir::Up, &mut loaded, &mut progress).await?;
        Ok(Measured {
            down_bps,
            up_bps,
            latency_ms,
            loaded_latency_ms: median(&mut loaded).unwrap_or(latency_ms),
        })
    };
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(RunError::Cancelled),
        r = work => r,
    }
}

async fn latency_phase<S: SpeedTestServer>(
    server: &S,
    cfg: &SpeedTestConfig,
    run: u64,
    progress: &mut (impl FnMut(SpeedTestProgress) + Send),
) -> Result<f64, RunError> {
    let n = cfg.latency_probes.max(1);
    let mut got = Vec::new();
    let mut failed = 0;
    let mut in_a_row = 0;
    for i in 0..n {
        match tokio::time::timeout(LATENCY_PROBE_TIMEOUT, server.latency()).await {
            Ok(Ok(d)) => {
                got.push(ms(d));
                in_a_row = 0;
            }
            Ok(Err(_)) | Err(_) => {
                failed += 1;
                in_a_row += 1;
            }
        }
        if in_a_row >= LATENCY_MAX_FAILURES_IN_A_ROW {
            return Err(RunError::Failed("speed test server unreachable".into()));
        }
        progress(SpeedTestProgress {
            run,
            phase: SpeedPhase::Latency,
            fraction: (i + 1) as f32 / n as f32,
            current_bps: None,
            latency_ms: median(&mut got.clone()),
        });
    }
    if failed * 2 > n {
        return Err(RunError::Failed("speed test server unreachable".into()));
    }
    median(&mut got).ok_or_else(|| RunError::Failed("speed test server unreachable".into()))
}

/// Loops requests on one stream until dropped; stops after repeated failures.
async fn stream<S: SpeedTestServer>(server: &S, dir: Dir, bytes: u64, counter: &AtomicU64) {
    let mut failures = 0;
    while failures < STREAM_MAX_FAILURES {
        let r = match dir {
            Dir::Down => server.download(bytes, counter).await,
            Dir::Up => server.upload(bytes, counter).await,
        };
        match r {
            Ok(()) => failures = 0,
            Err(_) => failures += 1,
        }
    }
}

async fn load_phase<S: SpeedTestServer>(
    server: &S,
    cfg: &SpeedTestConfig,
    run: u64,
    dir: Dir,
    loaded: &mut Vec<f64>,
    progress: &mut (impl FnMut(SpeedTestProgress) + Send),
) -> Result<f64, RunError> {
    let phase = match dir {
        Dir::Down => SpeedPhase::Download,
        Dir::Up => SpeedPhase::Upload,
    };
    let counters: Vec<AtomicU64> = (0..cfg.streams.max(1)).map(|_| AtomicU64::new(0)).collect();
    let total = || {
        counters
            .iter()
            .map(|c| c.load(Ordering::Relaxed))
            .sum::<u64>()
    };
    let streams_ended = AtomicBool::new(false);

    let streams = async {
        join_all(
            counters
                .iter()
                .map(|c| stream(server, dir, cfg.request_bytes, c)),
        )
        .await;
        streams_ended.store(true, Ordering::Relaxed);
        std::future::pending::<()>().await
    };
    let probes = async {
        loop {
            sleep(cfg.loaded_probe_every).await;
            if let Ok(d) = server.latency().await {
                loaded.push(ms(d));
            }
        }
    };
    let measure = async {
        let start = Instant::now();
        let mut tick = interval(cfg.tick);
        let mut recent: VecDeque<(Instant, u64)> = VecDeque::new();
        let mut warm: Option<(Instant, u64)> = None;
        loop {
            tick.tick().await;
            let now = Instant::now();
            let bytes = total();
            if bytes == 0 && streams_ended.load(Ordering::Relaxed) {
                let what = match dir {
                    Dir::Down => "download failed",
                    Dir::Up => "upload failed",
                };
                return Err(RunError::Failed(what.into()));
            }
            let elapsed = now - start;
            if warm.is_none() && elapsed >= cfg.warmup {
                warm = Some((now, bytes));
            }
            recent.push_back((now, bytes));
            while recent
                .front()
                .is_some_and(|(t, _)| now - *t > CURRENT_WINDOW)
            {
                recent.pop_front();
            }
            let current_bps = recent.front().and_then(|(t, b)| {
                let dt = (now - *t).as_secs_f64();
                (dt > 0.0).then(|| (bytes - b) as f64 * 8.0 / dt)
            });
            progress(SpeedTestProgress {
                run,
                phase,
                fraction: (elapsed.as_secs_f64() / cfg.phase.as_secs_f64()).min(1.0) as f32,
                current_bps,
                latency_ms: None,
            });
            if elapsed >= cfg.phase {
                // Stalled streams (accepted, never sending) end here.
                if bytes == 0 {
                    return Err(RunError::Failed(
                        match dir {
                            Dir::Down => "download failed",
                            Dir::Up => "upload failed",
                        }
                        .into(),
                    ));
                }
                let (t0, b0) = warm.unwrap_or((start, 0));
                let dt = (now - t0).as_secs_f64();
                return Ok(if dt > 0.0 {
                    (bytes - b0) as f64 * 8.0 / dt
                } else {
                    0.0
                });
            }
        }
    };
    tokio::select! {
        r = measure => r,
        _ = streams => unreachable!("streams future never completes"),
        _ = probes => unreachable!("probe loop never completes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::SpeedPhase;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;
    use tokio::time::{Instant, sleep, sleep_until};

    const CHUNK: u64 = 64 * 1024;

    /// A link of fixed capacity shared by all streams, with a latency that
    /// rises while transfers are active.
    struct FakeServer {
        down_bps: f64,
        up_bps: f64,
        idle_latency: Duration,
        loaded_latency: Duration,
        fail: bool,
        /// Requests are accepted but never answer (a black-holed server).
        stall: bool,
        /// Latency answers, transfers never move a byte.
        stall_transfer: bool,
        active: AtomicUsize,
        served: AtomicU64,
        link_free: Mutex<Option<Instant>>,
    }

    impl FakeServer {
        fn new(down_mbps: f64, up_mbps: f64, idle_ms: u64, loaded_ms: u64) -> Self {
            FakeServer {
                down_bps: down_mbps * 1e6,
                up_bps: up_mbps * 1e6,
                idle_latency: Duration::from_millis(idle_ms),
                loaded_latency: Duration::from_millis(loaded_ms),
                fail: false,
                stall: false,
                stall_transfer: false,
                active: AtomicUsize::new(0),
                served: AtomicU64::new(0),
                link_free: Mutex::new(None),
            }
        }

        async fn transfer(&self, bytes: u64, rate: f64, counter: &AtomicU64) -> io::Result<()> {
            if self.fail {
                return Err(io::Error::other("down"));
            }
            if self.stall || self.stall_transfer {
                return std::future::pending().await;
            }
            self.active.fetch_add(1, Ordering::SeqCst);
            struct Done<'a>(&'a AtomicUsize);
            impl Drop for Done<'_> {
                fn drop(&mut self) {
                    self.0.fetch_sub(1, Ordering::SeqCst);
                }
            }
            let _done = Done(&self.active);
            let per_chunk = Duration::from_secs_f64(CHUNK as f64 * 8.0 / rate);
            let mut left = bytes;
            while left > 0 {
                let end = {
                    let mut free = self.link_free.lock().unwrap();
                    let start = free.map_or(Instant::now(), |f| f.max(Instant::now()));
                    let end = start + per_chunk;
                    *free = Some(end);
                    end
                };
                sleep_until(end).await;
                let n = left.min(CHUNK);
                left -= n;
                counter.fetch_add(n, Ordering::SeqCst);
                self.served.fetch_add(n, Ordering::SeqCst);
            }
            Ok(())
        }
    }

    impl SpeedTestServer for FakeServer {
        fn name(&self) -> &str {
            "Fake"
        }

        async fn latency(&self) -> io::Result<Duration> {
            if self.fail {
                return Err(io::Error::other("down"));
            }
            if self.stall {
                return std::future::pending().await;
            }
            let d = if self.active.load(Ordering::SeqCst) > 0 {
                self.loaded_latency
            } else {
                self.idle_latency
            };
            sleep(d).await;
            Ok(d)
        }

        async fn download(&self, bytes: u64, counter: &AtomicU64) -> io::Result<()> {
            self.transfer(bytes, self.down_bps, counter).await
        }

        async fn upload(&self, bytes: u64, counter: &AtomicU64) -> io::Result<()> {
            self.transfer(bytes, self.up_bps, counter).await
        }
    }

    fn cfg() -> SpeedTestConfig {
        SpeedTestConfig {
            latency_probes: 5,
            phase: Duration::from_secs(2),
            warmup: Duration::from_millis(500),
            request_bytes: 2_000_000,
            ..SpeedTestConfig::default()
        }
    }

    fn within(got: f64, want: f64, pct: f64) -> bool {
        (got - want).abs() <= want * pct / 100.0
    }

    #[tokio::test(start_paused = true)]
    async fn measures_rate_within_5_percent() {
        let s = Arc::new(FakeServer::new(100.0, 20.0, 15, 15));
        let m = run(s, &cfg(), 1, CancellationToken::new(), |_| {})
            .await
            .unwrap();
        assert!(within(m.down_bps, 100e6, 5.0), "{}", m.down_bps);
        assert!(within(m.up_bps, 20e6, 5.0), "{}", m.up_bps);
        assert!((m.latency_ms - 15.0).abs() < 1.0, "{}", m.latency_ms);
    }

    #[tokio::test(start_paused = true)]
    async fn loaded_latency_reflects_load() {
        let s = Arc::new(FakeServer::new(100.0, 20.0, 15, 80));
        let m = run(s, &cfg(), 1, CancellationToken::new(), |_| {})
            .await
            .unwrap();
        assert!((m.latency_ms - 15.0).abs() < 1.0, "{}", m.latency_ms);
        assert!(
            (m.loaded_latency_ms - 80.0).abs() < 1.0,
            "{}",
            m.loaded_latency_ms
        );
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_stops_traffic_within_1s() {
        let s = Arc::new(FakeServer::new(100.0, 20.0, 15, 15));
        let cancel = CancellationToken::new();
        let c = cancel.clone();
        let cancelled_at = Arc::new(Mutex::new(None));
        let at = cancelled_at.clone();
        tokio::spawn(async move {
            sleep(Duration::from_secs(1)).await;
            *at.lock().unwrap() = Some(Instant::now());
            c.cancel();
        });
        let mut phase = None;
        let r = run(s.clone(), &cfg(), 1, cancel, |p| phase = Some(p.phase)).await;
        assert!(matches!(r, Err(RunError::Cancelled)));
        assert_eq!(phase, Some(SpeedPhase::Download));
        let at = cancelled_at.lock().unwrap().unwrap();
        assert!(Instant::now() - at <= Duration::from_secs(1));
        let served = s.served.load(Ordering::SeqCst);
        sleep(Duration::from_secs(3)).await;
        assert_eq!(s.served.load(Ordering::SeqCst), served);
        assert_eq!(s.active.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn silent_server_fails_within_10s() {
        let mut fake = FakeServer::new(100.0, 20.0, 15, 15);
        fake.stall = true;
        let r = tokio::time::timeout(
            Duration::from_secs(10),
            run(Arc::new(fake), &cfg(), 1, CancellationToken::new(), |_| {}),
        )
        .await
        .expect("a silent server must fail within 10 s");
        assert!(matches!(r, Err(RunError::Failed(_))));
    }

    #[tokio::test(start_paused = true)]
    async fn stalled_transfers_fail_not_zero() {
        let mut fake = FakeServer::new(100.0, 20.0, 15, 15);
        fake.stall_transfer = true;
        let r = tokio::time::timeout(
            Duration::from_secs(60),
            run(Arc::new(fake), &cfg(), 1, CancellationToken::new(), |_| {}),
        )
        .await
        .expect("run must not hang");
        assert_eq!(r.unwrap_err(), RunError::Failed("download failed".into()));
    }

    #[tokio::test(start_paused = true)]
    async fn unreachable_server_fails_run() {
        let mut fake = FakeServer::new(100.0, 20.0, 15, 15);
        fake.fail = true;
        let r = tokio::time::timeout(
            Duration::from_secs(30),
            run(Arc::new(fake), &cfg(), 1, CancellationToken::new(), |_| {}),
        )
        .await
        .expect("run must not hang");
        assert!(matches!(r, Err(RunError::Failed(_))));
    }

    #[tokio::test(start_paused = true)]
    async fn progress_phases_in_order() {
        let s = Arc::new(FakeServer::new(50.0, 10.0, 15, 30));
        let mut seen: Vec<SpeedTestProgress> = Vec::new();
        run(s, &cfg(), 7, CancellationToken::new(), |p| seen.push(p))
            .await
            .unwrap();
        let mut phases: Vec<SpeedPhase> = seen.iter().map(|p| p.phase).collect();
        phases.dedup();
        assert_eq!(
            phases,
            [
                SpeedPhase::Latency,
                SpeedPhase::Download,
                SpeedPhase::Upload
            ]
        );
        assert!(seen.iter().all(|p| p.run == 7));
        for w in seen.windows(2) {
            if w[0].phase == w[1].phase {
                assert!(w[1].fraction >= w[0].fraction);
            }
        }
        assert!(seen.iter().all(|p| (0.0..=1.0).contains(&p.fraction)));
    }
}
