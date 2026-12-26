//! The helper's main loop: store, discovery, IPC server.

use crate::engine::{SharedEngine, with_engine};
use crate::handlers::Handlers;
use crate::metrics::{self, LiveLease};
use crate::plan;
use crate::router::{self, Lan, RouterControl, Watcher};
use crate::speed::{self, SpeedControl};
use crate::update::Updater;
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
use tokio::time::Instant;

/// How often to check whether a sweep is due; the interval itself is a setting.
const SCAN_CHECK: Duration = Duration::from_secs(5);
const EVENT_BUFFER: usize = 1024;
/// How long shutdown waits for a task that still has something to do.
const STOP_GRACE: Duration = Duration::from_secs(5);

/// `updater` is `None` outside the installed service.
pub async fn run(
    data_dir: PathBuf,
    allowed_sid: String,
    mut shutdown: watch::Receiver<bool>,
    updater: Option<Updater>,
) -> io::Result<()> {
    std::fs::create_dir_all(&data_dir)?;
    let db = data_dir.join("lanhawk.db");
    let store = Store::open(&db).map_err(io::Error::other)?;
    tracing::info!(db = %db.display(), "store open");

    let settings = Arc::new(RwLock::new(store.settings().map_err(io::Error::other)?));
    let first_start = store.list_devices().map_err(io::Error::other)?.is_empty();
    let (events, _) = broadcast::channel(EVENT_BUFFER);
    let engine: SharedEngine = Arc::new(Mutex::new({
        let mut engine = DiscoveryEngine::new(store);
        engine.start_baseline(first_start);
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
    let router = RouterControl::new(&data_dir, events.clone());
    let handlers = Arc::new(
        Handlers::new(
            engine.clone(),
            events.clone(),
            lease.clone(),
            speed.clone(),
            settings.clone(),
            usage_state.clone(),
            router.clone(),
        )
        .with_updater(updater),
    );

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
    let usage_task = tokio::spawn(usage::run(
        engine.clone(),
        events.clone(),
        usage_state,
        shutdown.clone(),
    ));
    let find_router = {
        let scanner = scanner.clone();
        move |last| router::find_gateway(scanner.gateways(), last)
    };
    let router_task = tokio::spawn(router::run(
        Watcher::new(router, Lan, engine.clone(), settings.clone()),
        find_router,
        shutdown.clone(),
    ));
    let mut background = vec![
        tokio::spawn(metrics::run(
            engine.clone(),
            events.clone(),
            lease,
            targets,
            shutdown.clone(),
        )),
        tokio::spawn(plan::run(
            engine.clone(),
            events.clone(),
            settings.clone(),
            shutdown.clone(),
        )),
    ];
    if let Some(speed) = speed {
        background.push(tokio::spawn(speed::run_schedule(
            speed,
            settings.clone(),
            engine.clone(),
            shutdown.clone(),
        )));
    }
    // Sweeps run as their own task so partial reports and Stop are handled
    // while a sweep (up to ~50 s on a /22) is in flight.
    let (swept_tx, mut swept) = mpsc::channel::<ScanReport>(1);
    let mut sweep_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut last_sweep: Option<Instant> = None;
    let mut tick = tokio::time::interval(SCAN_CHECK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let result = loop {
        tokio::select! {
            now = tick.tick() => {
                let every = settings.read().unwrap_or_else(|p| p.into_inner()).scan_interval_secs;
                // Asked every time: it also keeps the gateway up to date.
                let joined = scanner.joined_network().await;
                let due = joined
                    || last_sweep.is_none_or(|t| now - t >= Duration::from_secs(every.into()));
                if due && sweep_task.as_ref().is_none_or(|t| t.is_finished()) {
                    last_sweep = Some(now);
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
    // A last usage flush, and signing out of the router.
    tokio::join!(finish(usage_task), finish(router_task));
    for t in background {
        t.abort();
    }
    ipc.abort();
    tracing::info!("helper stopped");
    result
}

/// Lets a task that saw the shutdown end by itself, but not for long.
async fn finish(mut task: tokio::task::JoinHandle<()>) {
    if tokio::time::timeout(STOP_GRACE, &mut task).await.is_err() {
        task.abort();
    }
}

async fn apply(
    engine: &SharedEngine,
    events: &broadcast::Sender<Event>,
    report: ScanReport,
    gateways: Vec<IpAddr>,
) {
    let news = with_engine(engine, "applying a scan report", move |eng| {
        eng.set_gateways(gateways);
        eng.apply(&report)
    })
    .await;
    for e in news.unwrap_or_default() {
        let _ = events.send(e);
    }
}
