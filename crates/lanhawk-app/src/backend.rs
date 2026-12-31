//! Connection to the helper service, with a live in-memory fallback when it
//! is unreachable. Pushes events to the UI as Tauri events.

use crate::alerts::{self, Known, ToastLimiter};
use crate::fallback::Fallback;
use crate::tray;
use lanhawk_core::{Event, Network, Timestamp};
use lanhawk_ipc::win::{ClientError, PIPE_NAME, PipeClient};
use lanhawk_ipc::{Command, Reply, ServerMsg};
use lanhawk_metrics::probe::ProbeTargets;
use lanhawk_metrics::schedule::ProbeSchedule;
use lanhawk_metrics::win::{Prober, dns_round};
use lanhawk_scan::ScanReport;
use lanhawk_scan::win::Scanner;
use serde::Serialize;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::{Notify, broadcast, mpsc, watch};
use tokio::time::{Instant, MissedTickBehavior, interval, interval_at};

/// Payload: `lanhawk_core::Event`.
pub const EVENT: &str = "lanhawk://event";
/// No payload: the UI should refetch everything.
pub const RESYNC: &str = "lanhawk://resync";
/// Payload: `HelperState`.
pub const HELPER_STATE: &str = "lanhawk://helper_state";

const RETRY_EVERY: Duration = Duration::from_secs(10);
const REPAIR_RECONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const REPAIR_RECONNECT_POLL: Duration = Duration::from_millis(500);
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

#[derive(Debug)]
pub struct AppBackend {
    state: Mutex<(HelperState, Link)>,
    state_tx: watch::Sender<HelperState>,
    retry_now: Notify,
    fallback: Fallback,
    known: Known,
    toasts: Arc<Mutex<ToastLimiter>>,
    /// True while the UI shows live data (1 s probes, Wi-Fi panel).
    live: watch::Sender<bool>,
}

impl AppBackend {
    pub fn new() -> Arc<AppBackend> {
        let initial = HelperState::Connecting;
        Arc::new(AppBackend {
            state: Mutex::new((initial.clone(), Link::Local)),
            state_tx: watch::Sender::new(initial),
            retry_now: Notify::new(),
            fallback: Fallback::new(),
            known: Known::default(),
            toasts: Arc::default(),
            live: watch::Sender::new(false),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, (HelperState, Link)> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn toasts(&self) -> Arc<Mutex<ToastLimiter>> {
        self.toasts.clone()
    }

    pub fn known(&self) -> &Known {
        &self.known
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
            Some(c) => c.request(cmd).await.map_err(|e| sentence(&e.to_string())),
            None => self.fallback.handle(cmd),
        }
    }

    fn set(&self, app: &AppHandle, state: HelperState, link: Link) {
        *self.lock() = (state.clone(), link);
        let _ = self.state_tx.send(state.clone());
        // The helper and the fallback number their devices each in its own way.
        self.known.replace(vec![], &[], vec![]);
        let _ = app.emit(HELPER_STATE, &state);
        let _ = app.emit(RESYNC, ());
        self.show_standing(app);
    }

    async fn try_reconnect(
        &self,
        app: &AppHandle,
        reason: &mut FallbackReason,
    ) -> Option<PipeClient> {
        match PipeClient::connect(PIPE_NAME, APP_VERSION).await {
            Ok(c) => Some(c),
            Err(e) => {
                let now = reason_of(e);
                if now != *reason {
                    tracing::warn!(reason = ?now, "helper reconnect failed");
                    *reason = now;
                    let state = HelperState::Fallback {
                        reason: reason.clone(),
                    };
                    self.lock().0 = state.clone();
                    let _ = self.state_tx.send(state.clone());
                    let _ = app.emit(HELPER_STATE, state);
                }
                None
            }
        }
    }

    /// Nudges the fallback reconnect loop after an elevated repair finishes and
    /// waits briefly for the connection to succeed.
    pub async fn reconnect_after_repair(&self) -> Result<(), String> {
        let mut rx = self.state_tx.subscribe();
        if matches!(*rx.borrow_and_update(), HelperState::Connected { .. }) {
            return Ok(());
        }
        let deadline = Instant::now() + REPAIR_RECONNECT_TIMEOUT;
        let mut nudge = interval_at(Instant::now(), REPAIR_RECONNECT_POLL);
        nudge.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = nudge.tick() => {
                    self.retry_now.notify_one();
                }
                r = rx.changed() => {
                    if r.is_err() {
                        break;
                    }
                    if matches!(*rx.borrow_and_update(), HelperState::Connected { .. }) {
                        return Ok(());
                    }
                }
                _ = tokio::time::sleep_until(deadline) => break,
            }
        }
        match self.helper_state() {
            HelperState::Connected { .. } => Ok(()),
            HelperState::Fallback { reason } => Err(repair_failure_text(&reason)),
            HelperState::Connecting => {
                Err("The background service is still starting. Try again in a moment.".to_owned())
            }
        }
    }

    /// Passes an event on to the UI, the toasts and the tray.
    async fn publish(&self, app: &AppHandle, e: &Event) {
        if let Event::Networks(n) = e
            && self.settle(n).await
        {
            // Out of date by now.
            return;
        }
        let _ = app.emit(EVENT, e);
        alerts::on_event(self, app, e).await;
        self.show_standing(app);
    }

    fn show_standing(&self, app: &AppHandle) {
        let text = tray::tooltip(&self.helper_state(), self.known.standing());
        tray::set_tooltip(app, text);
        alerts::ask_about_network(&self.known, app);
    }

    /// Remembers the service's answers for the fallback mode, and tells the
    /// service those given there. True when it took one: its list of networks
    /// has changed then, and an event with the new one follows.
    pub async fn settle(&self, networks: &[Network]) -> bool {
        if !matches!(self.lock().1, Link::Helper(_)) {
            return false;
        }
        let mut told = false;
        for (gateway, scan) in self.fallback.settle(networks) {
            match self.request(Command::AnswerNetwork { gateway, scan }).await {
                Ok(_) => {
                    self.fallback.told(gateway);
                    told = true;
                }
                Err(e) => tracing::warn!(error = %e, "passing on a network answer failed"),
            }
        }
        told
    }

    /// Supervises the connection for the life of the app.
    pub async fn run(self: Arc<Self>, app: AppHandle) {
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
                Err(e) => ready = self.serve_fallback(&app, reason_of(e)).await,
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
        self.show_standing(app);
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
                    Ok(ServerMsg::Event(e)) => self.publish(app, &e).await,
                    Ok(ServerMsg::Resync) | Err(broadcast::error::RecvError::Lagged(_)) => {
                        let _ = app.emit(RESYNC, ());
                        alerts::learn(self).await;
                        self.show_standing(app);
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
    ) -> Option<PipeClient> {
        tracing::info!(?reason, "fallback live mode");
        let gate = self.fallback.gate();
        // Ends with this function: the service scans from then on.
        let scanner = &Scanner::new(gate.clone());
        scanner.look().await;
        let mut networks = gate.subscribe();
        self.fallback.start();
        self.set(
            app,
            HelperState::Fallback {
                reason: reason.clone(),
            },
            Link::Local,
        );
        self.publish(app, &Event::Networks(gate.networks())).await;
        let (reports_tx, mut reports) = mpsc::channel(64);
        let mut retry = interval_at(Instant::now() + RETRY_EVERY, RETRY_EVERY);
        retry.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let report_and_retry = async {
            loop {
                tokio::select! {
                    Some(report) = reports.recv() => {
                        self.emit_local(app, &report, scanner).await;
                    }
                    Ok(()) = networks.changed() => {
                        let now = networks.borrow_and_update().clone();
                        self.publish(app, &Event::Networks(now)).await;
                    }
                    _ = retry.tick() => {
                        if let Some(c) = self.try_reconnect(app, &mut reason).await {
                            return Some(c);
                        }
                    }
                    _ = self.retry_now.notified() => {
                        if let Some(c) = self.try_reconnect(app, &mut reason).await {
                            return Some(c);
                        }
                    }
                }
            }
        };
        // Scanning and probing run beside each other, so a sweep (seconds
        // long) never stalls the 1 s live graph.
        let scan = async {
            scanner.run(|| SWEEP_EVERY, reports_tx).await;
            std::future::pending().await
        };
        tokio::select! {
            client = report_and_retry => client,
            never = scan => never,
            never = self.fallback_probes(app, scanner) => match never {},
        }
    }

    /// In-process probes on the live-mode cadence, pushed as sample events.
    async fn fallback_probes(&self, app: &AppHandle, sc: &Scanner) -> std::convert::Infallible {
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
        for e in self.fallback.apply(report, sc.gateways()) {
            self.publish(app, &e).await;
        }
    }
}

/// Tells the helper to probe every second (renewing its lease) or not.
async fn send_live(client: &PipeClient, on: bool) {
    if let Err(e) = client.request(Command::SetLiveMode { on }).await {
        tracing::warn!(error = %e, on, "set live mode failed");
    }
}

/// "the device is online" becomes "The device is online."
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().into_iter().flat_map(char::to_uppercase);
    let mut s: String = first.chain(chars).collect();
    if !s.ends_with(['.', '!', '?']) {
        s.push('.');
    }
    s
}

fn reason_of(e: ClientError) -> FallbackReason {
    match e {
        ClientError::NotRunning => FallbackReason::NotRunning,
        ClientError::VersionMismatch { .. } => FallbackReason::VersionMismatch,
        ClientError::Io(e) if e.raw_os_error() == Some(5) => FallbackReason::AccessDenied,
        other => FallbackReason::Error(other.to_string()),
    }
}

fn repair_failure_text(reason: &FallbackReason) -> String {
    match reason {
        FallbackReason::NotRunning => {
            "Repair finished, but the background service is still not running. Try reinstalling Lanhawk."
                .to_owned()
        }
        FallbackReason::VersionMismatch => {
            "Repair finished, but the background service is still another version. Reinstall Lanhawk."
                .to_owned()
        }
        FallbackReason::AccessDenied => {
            "Repair finished, but access to the background service is still denied.".to_owned()
        }
        FallbackReason::Error(err) => {
            format!("Repair finished, but could not connect ({err}).")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_become_sentences() {
        assert_eq!(sentence("the device is online"), "The device is online.");
        assert_eq!(sentence("Try again later."), "Try again later.");
    }

    #[test]
    fn repair_failure_messages() {
        assert!(repair_failure_text(&FallbackReason::NotRunning).contains("still not running"));
        assert!(
            repair_failure_text(&FallbackReason::VersionMismatch).contains("still another version")
        );
        assert!(repair_failure_text(&FallbackReason::AccessDenied).contains("still denied"));
        assert!(repair_failure_text(&FallbackReason::Error("boom".into())).contains("boom"));
    }
}
