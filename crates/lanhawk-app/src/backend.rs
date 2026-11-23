//! Connection to the helper service, with a live in-memory fallback when it
//! is unreachable. Pushes events to the UI as Tauri events.

use crate::alerts::{self, DeviceCache, ToastLimiter};
use crate::fallback::Fallback;
use lanhawk_core::{Event, Timestamp};
use lanhawk_ipc::win::{ClientError, PIPE_NAME, PipeClient};
use lanhawk_ipc::{Command, Reply, ServerMsg};
use lanhawk_metrics::probe::ProbeTargets;
use lanhawk_metrics::schedule::ProbeSchedule;
use lanhawk_metrics::win::{Prober, dns_round};
use lanhawk_scan::ScanReport;
use lanhawk_scan::win::Scanner;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::{Instant, MissedTickBehavior, interval, interval_at};

/// Payload: `lanhawk_core::Event`.
pub const EVENT: &str = "lanhawk://event";
/// No payload: the UI should refetch everything.
pub const RESYNC: &str = "lanhawk://resync";
/// Payload: `HelperState`.
pub const HELPER_STATE: &str = "lanhawk://helper_state";

const RETRY_EVERY: Duration = Duration::from_secs(10);
const SWEEP_EVERY: Duration = Duration::from_secs(60);
const CLOSED_POLL: Duration = Duration::from_secs(1);
/// Renewal of the helper's 30 s live lease while the Metrics page is open.
const LIVE_RENEW: Duration = Duration::from_secs(10);
const PROBE_TICK: Duration = Duration::from_secs(1);
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum FallbackReason {
    NotRunning,
    VersionMismatch,
    /// The helper is set up for another Windows user; Repair fixes it.
    AccessDenied,
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum HelperState {
    Connected { helper_version: String },
    Fallback { reason: FallbackReason },
    Connecting,
}

#[derive(Debug)]
enum Link {
    /// Not connected; commands are answered from the fallback engine.
    Local,
    Helper(Arc<PipeClient>),
}

type Partials = (Scanner, mpsc::Receiver<ScanReport>);

#[derive(Debug)]
pub struct AppBackend {
    state: Mutex<(HelperState, Link)>,
    fallback: Fallback,
    devices: DeviceCache,
    toasts: Arc<Mutex<ToastLimiter>>,
    /// Fallback memory starts empty, so its first full sweep would call every
    /// device "new". That sweep is taken silently as the baseline.
    fallback_baselined: AtomicBool,
    /// True while the UI shows live data (1 s probes, Wi-Fi panel).
    live: watch::Sender<bool>,
}

impl AppBackend {
    pub fn new() -> Arc<AppBackend> {
        Arc::new(AppBackend {
            state: Mutex::new((HelperState::Connecting, Link::Local)),
            fallback: Fallback::new(),
            devices: DeviceCache::default(),
            toasts: Arc::default(),
            fallback_baselined: AtomicBool::new(false),
            live: watch::Sender::new(false),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, (HelperState, Link)> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn toasts(&self) -> Arc<Mutex<ToastLimiter>> {
        self.toasts.clone()
    }

    pub fn devices(&self) -> &DeviceCache {
        &self.devices
    }

    pub fn set_live(&self, on: bool) {
        self.live
            .send_if_modified(|v| std::mem::replace(v, on) != on);
    }

    pub fn is_live(&self) -> bool {
        *self.live.borrow()
    }

    pub fn live_watch(&self) -> watch::Receiver<bool> {
        self.live.subscribe()
    }

    pub fn helper_state(&self) -> HelperState {
        self.lock().0.clone()
    }

    /// Runs a command against the helper, or the fallback when not connected.
    pub async fn request(&self, cmd: Command) -> Result<Reply, String> {
        let client = match &self.lock().1 {
            Link::Helper(c) => Some(c.clone()),
            Link::Local => None,
        };
        match client {
            Some(c) => c.request(cmd).await.map_err(|e| e.to_string()),
            None => self.fallback.handle(cmd),
        }
    }

    fn set(&self, app: &AppHandle, state: HelperState, link: Link) {
        *self.lock() = (state.clone(), link);
        let _ = app.emit(HELPER_STATE, &state);
        let _ = app.emit(RESYNC, ());
    }

    /// Supervises the connection for the life of the app.
    pub async fn run(self: Arc<Self>, app: AppHandle) {
        // Created once per process, on first need, and reused.
        let mut scanner: Option<Partials> = None;
        let mut ready: Option<PipeClient> = None;
        loop {
            let attempt = match ready.take() {
                Some(c) => Ok(c),
                None => PipeClient::connect(PIPE_NAME, APP_VERSION).await,
            };
            match attempt {
                Ok(client) => {
                    self.serve_helper(&app, client).await;
                    tracing::warn!("helper connection lost");
                    self.set(&app, HelperState::Connecting, Link::Local);
                }
                Err(e) => ready = self.serve_fallback(&app, reason_of(e), &mut scanner).await,
            }
        }
    }

    /// Forwards helper events until the connection drops.
    async fn serve_helper(&self, app: &AppHandle, client: PipeClient) {
        let client = Arc::new(client);
        let mut rx = client.events();
        if let Err(e) = client.request(Command::Subscribe).await {
            tracing::warn!(error = %e, "subscribe failed");
            return;
        }
        let helper_version = client.helper_version().to_owned();
        tracing::info!(%helper_version, "connected to helper");
        self.set(
            app,
            HelperState::Connected { helper_version },
            Link::Helper(client.clone()),
        );
        alerts::replay(self, app).await;
        let mut live = self.live_watch();
        live.mark_changed();
        let mut renew = interval_at(Instant::now() + LIVE_RENEW, LIVE_RENEW);
        renew.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut poll = interval(CLOSED_POLL);
        loop {
            tokio::select! {
                r = live.changed() => {
                    if r.is_ok() {
                        let on = *live.borrow_and_update();
                        send_live(&client, on).await;
                    }
                }
                _ = renew.tick() => if self.is_live() { send_live(&client, true).await },
                msg = rx.recv() => match msg {
                    Ok(ServerMsg::Event(e)) => {
                        let _ = app.emit(EVENT, &e);
                        alerts::on_event(self, app, &e).await;
                    }
                    Ok(ServerMsg::Resync) | Err(broadcast::error::RecvError::Lagged(_)) => {
                        let _ = app.emit(RESYNC, ());
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                },
                _ = poll.tick() => if client.is_closed() { return },
            }
        }
    }

    /// Scans locally until the helper answers again; returns that connection.
    async fn serve_fallback(
        &self,
        app: &AppHandle,
        mut reason: FallbackReason,
        scanner: &mut Option<Partials>,
    ) -> Option<PipeClient> {
        tracing::info!(?reason, "fallback live mode");
        self.set(
            app,
            HelperState::Fallback {
                reason: reason.clone(),
            },
            Link::Local,
        );
        if scanner.is_none() {
            match Scanner::start().await {
                Ok(s) => *scanner = Some(s),
                Err(e) => tracing::error!(error = %e, "fallback scanner failed to start"),
            }
        }
        let (sc, mut partials) = match scanner.as_mut() {
            Some((sc, rx)) => {
                // Reports queued while the helper was serving are stale.
                while rx.try_recv().is_ok() {}
                (Some(&*sc), Some(rx))
            }
            None => (None, None),
        };
        let mut sweep = interval(SWEEP_EVERY);
        sweep.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut retry = interval_at(Instant::now() + RETRY_EVERY, RETRY_EVERY);
        retry.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let scan_and_retry = async {
            loop {
                tokio::select! {
                    _ = sweep.tick(), if sc.is_some() => {
                        let sc = sc.expect("guarded");
                        let report = sc.sweep().await;
                        self.emit_local(app, &report, sc).await;
                    }
                    Some(report) = next_partial(partials.as_deref_mut()) => {
                        if let Some(sc) = sc {
                            self.emit_local(app, &report, sc).await;
                        }
                    }
                    _ = retry.tick() => match PipeClient::connect(PIPE_NAME, APP_VERSION).await {
                        Ok(c) => return Some(c),
                        Err(e) => {
                            let now = reason_of(e);
                            if now != reason {
                                reason = now;
                                let _ = app.emit(HELPER_STATE, HelperState::Fallback { reason: reason.clone() });
                                self.lock().0 = HelperState::Fallback { reason: reason.clone() };
                            }
                        }
                    },
                }
            }
        };
        // Probing runs beside the loop above, so a sweep (seconds long)
        // never stalls the 1 s live graph.
        tokio::select! {
            client = scan_and_retry => client,
            never = self.fallback_probes(app, sc) => match never {},
        }
    }

    /// In-process probes on the live-mode cadence, pushed as sample events.
    async fn fallback_probes(
        &self,
        app: &AppHandle,
        sc: Option<&Scanner>,
    ) -> std::convert::Infallible {
        let Some(sc) = sc else {
            loop {
                std::future::pending::<()>().await;
            }
        };
        let mut prober = Prober::default();
        let mut schedule = ProbeSchedule::default();
        let mut tick = interval(PROBE_TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let due = schedule.due(Instant::now(), self.is_live());
            // No custom host here: it is a helper setting.
            let t = ProbeTargets::from_network(&sc.gateways(), &sc.dns_servers(), None);
            let at = Timestamp::now();
            // DNS can take its full 2 s timeout: it runs beside the pings.
            if due.dns {
                let (app, t) = (app.clone(), t.clone());
                tauri::async_runtime::spawn(async move {
                    for s in dns_round(&t, at).await {
                        let _ = app.emit(EVENT, &Event::Sample(s));
                    }
                });
            }
            if due.ping {
                for s in prober.ping_round(&t, at).await {
                    let _ = app.emit(EVENT, &Event::Sample(s));
                }
            }
        }
    }

    async fn emit_local(&self, app: &AppHandle, report: &ScanReport, sc: &Scanner) {
        let baseline =
            report.complete_sweep && !self.fallback_baselined.swap(true, Ordering::Relaxed);
        for e in self.fallback.apply(report, sc.gateways()) {
            let _ = app.emit(EVENT, &e);
            if !(baseline && matches!(e, Event::Alert(_))) {
                alerts::on_event(self, app, &e).await;
            }
        }
    }
}

/// Tells the helper to probe every second (renewing its lease) or not.
async fn send_live(client: &PipeClient, on: bool) {
    if let Err(e) = client.request(Command::SetLiveMode { on }).await {
        tracing::warn!(error = %e, on, "set live mode failed");
    }
}

async fn next_partial(rx: Option<&mut mpsc::Receiver<ScanReport>>) -> Option<ScanReport> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

fn reason_of(e: ClientError) -> FallbackReason {
    match e {
        ClientError::NotRunning => FallbackReason::NotRunning,
        ClientError::VersionMismatch { .. } => FallbackReason::VersionMismatch,
        ClientError::Io(e) if e.raw_os_error() == Some(5) => FallbackReason::AccessDenied,
        other => FallbackReason::Error(other.to_string()),
    }
}
