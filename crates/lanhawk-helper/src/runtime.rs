//! The helper's main loop: store, discovery, IPC server.

use crate::handlers::{Handlers, SharedEngine};
use crate::metrics::{self, LiveLease};
use crate::speed::{self, SpeedControl};
use crate::usage::{self, UsageState};
use lanhawk_core::Event;
use lanhawk_ipc::win::{PIPE_NAME, bind};
use lanhawk_metrics::probe::ProbeTargets;
use lanhawk_metrics::speed::cloudflare::CloudflareServer;
use lanhawk_scan::win::Scanner;
use lanhawk_scan::{DiscoveryEngine, ScanReport};
use lanhawk_store::Store;
use std::io;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, watch};

/// Active sweep cadence (spec 4.1).
const SCAN_INTERVAL: Duration = Duration::from_secs(60);
const EVENT_BUFFER: usize = 1024;
/// How long shutdown waits for the final usage flush.
const USAGE_FLUSH_GRACE: Duration = Duration::from_secs(5);

pub async fn run(
    data_dir: PathBuf,
    allowed_sid: String,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    std::fs::create_dir_all(&data_dir)?;
    let db = data_dir.join("lanhawk.db");
    let store = Store::open(&db).map_err(io::Error::other)?;
    tracing::info!(db = %db.display(), "store open");

    let settings = Arc::new(RwLock::new(store.settings().map_err(io::Error::other)?));
    let (events, _) = broadcast::channel(EVENT_BUFFER);
    let engine: SharedEngine = Arc::new(Mutex::new({
        let mut engine = DiscoveryEngine::new(store);
        engine.start_baseline();
        engine
    }));
    let lease = Arc::new(LiveLease::default());
    let usage_state = Arc::new(UsageState::default());
    let speed = match CloudflareServer::new() {
        Ok(server) => Some(SpeedControl::new(
            tokio::runtime::Handle::current(),
            Arc::new(server),
            engine.clone(),
            events.clone(),
        )),
        Err(e) => {
            tracing::error!(error = %e, "speed test client unavailable");
            None
        }
    };
    let handlers = Arc::new(Handlers::new(
        engine.clone(),
        events.clone(),
        lease.clone(),
        speed.clone(),
        settings.clone(),
        usage_state.clone(),
    ));

    let listener = bind(PIPE_NAME, vec![allowed_sid])?;
    let mut ipc = tokio::spawn(listener.run(handlers.clone(), shutdown.clone()));
    tracing::info!(pipe = PIPE_NAME, "ipc listening");

    let (scanner, mut partials) = Scanner::start().await?;
    let scanner = Arc::new(scanner);
    let targets = {
        let (scanner, settings) = (scanner.clone(), settings.clone());
        move || {
            let custom = settings
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .probe_host
                .clone();
            ProbeTargets::from_network(&scanner.gateways(), &scanner.dns_servers(), custom)
        }
    };
    let mut usage_task = tokio::spawn(usage::run(
        engine.clone(),
        events.clone(),
        usage_state,
        shutdown.clone(),
    ));
    let mut background = vec![tokio::spawn(metrics::run(
        engine.clone(),
        events.clone(),
        lease,
        targets,
        shutdown.clone(),
    ))];
    if let Some(speed) = speed {
        background.push(tokio::spawn(speed::run_schedule(
            speed,
            settings,
            engine.clone(),
            shutdown.clone(),
        )));
    }
    // Sweeps run as their own task so partial reports and Stop are handled
    // while a sweep (up to ~50 s on a /22) is in flight.
    let (swept_tx, mut swept) = mpsc::channel::<ScanReport>(1);
    let mut sweep_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut tick = tokio::time::interval(SCAN_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let result = loop {
        tokio::select! {
            _ = tick.tick() => {
                if sweep_task.as_ref().is_none_or(|t| t.is_finished()) {
                    let (sc, tx) = (scanner.clone(), swept_tx.clone());
                    sweep_task = Some(tokio::spawn(async move {
                        let _ = tx.send(sc.sweep().await).await;
                    }));
                }
            }
            Some(report) = swept.recv() => {
                tracing::debug!(found = report.observations.len(), "sweep done");
                apply(&engine, &events, report, scanner.gateways()).await;
            }
            Some(report) = partials.recv() => {
                apply(&engine, &events, report, scanner.gateways()).await;
            }
            r = &mut ipc => {
                // The pipe is gone: exit non-zero so the SCM restarts us
                // rather than scanning on with no way for the app to connect.
                break Err(io::Error::other(format!("ipc listener ended: {r:?}")));
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break Ok(());
                }
            }
        }
    };
    if let Some(t) = sweep_task {
        t.abort();
    }
    // Usage does a final flush on shutdown; give it a moment.
    if tokio::time::timeout(USAGE_FLUSH_GRACE, &mut usage_task)
        .await
        .is_err()
    {
        usage_task.abort();
    }
    for t in background {
        t.abort();
    }
    ipc.abort();
    tracing::info!("helper stopped");
    result
}

async fn apply(
    engine: &SharedEngine,
    events: &broadcast::Sender<Event>,
    report: ScanReport,
    gateways: Vec<IpAddr>,
) {
    let engine = engine.clone();
    let result = tokio::task::spawn_blocking(move || {
        let mut eng = engine.lock().unwrap_or_else(|p| p.into_inner());
        eng.set_gateways(gateways);
        eng.apply(&report)
    })
    .await;
    match result {
        Ok(Ok(evs)) => {
            for e in evs {
                let _ = events.send(e);
            }
        }
        Ok(Err(e)) => tracing::error!(error = %e, "applying scan report failed"),
        Err(e) => tracing::error!(error = %e, "scan apply task panicked"),
    }
}
