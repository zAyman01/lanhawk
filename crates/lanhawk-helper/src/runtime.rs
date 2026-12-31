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
use lanhawk_scan::win::{NetworkGate, Scanner};
use lanhawk_scan::{DiscoveryEngine, ScanReport};
use lanhawk_store::Store;
use std::io;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, watch};

const EVENT_BUFFER: usize = 1024;
/// How long shutdown waits for a task that still has something to do.
const STOP_GRACE: Duration = Duration::from_secs(5);

/// `updater` is `None` outside the installed service. `on_ready` runs once the
/// store is open and the IPC pipe is bound and listening.
pub async fn run(
    data_dir: PathBuf,
    allowed_sid: String,
    mut shutdown: watch::Receiver<bool>,
    updater: Option<Updater>,
    on_ready: impl FnOnce(),
) -> io::Result<()> {
    std::fs::create_dir_all(&data_dir)?;
    let db = data_dir.join("lanhawk.db");
    let store = Store::open(&db).map_err(io::Error::other)?;
    tracing::info!(db = %db.display(), "store open");

    let settings = Arc::new(RwLock::new(store.settings().map_err(io::Error::other)?));
    let gate = NetworkGate::new(store.network_answers().map_err(io::Error::other)?);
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
            gate.clone(),
        )
        .with_updater(updater),
    );

    let listener = bind(PIPE_NAME, vec![allowed_sid])?;
    let mut ipc = tokio::spawn(listener.run(handlers.clone(), shutdown.clone()));
    tracing::info!(pipe = PIPE_NAME, "ipc listening");
    on_ready();

    let mut networks = gate.subscribe();
    let scanner = Arc::new(Scanner::new(gate.clone()));
    // The first pings need the gateway.
    scanner.look().await;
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
    let router_task = tokio::spawn(router::run(
        Watcher::new(router, Lan, engine.clone(), settings.clone()),
        gate.clone(),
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
    let (reports_tx, mut reports) = mpsc::channel::<ScanReport>(64);
    background.push({
        let (scanner, settings) = (scanner.clone(), settings.clone());
        let every = move || {
            let s = settings.read().unwrap_or_else(|p| p.into_inner());
            Duration::from_secs(s.scan_interval_secs.into())
        };
        tokio::spawn(async move { scanner.run(every, reports_tx).await })
    });
    let result = loop {
        tokio::select! {
            report = reports.recv() => match report {
                Some(report) => apply(&engine, &events, report, scanner.gateways()).await,
                // Like the pipe below: a restart beats going on without it.
                None => break Err(io::Error::other("the scanner ended")),
            },
            Ok(()) = networks.changed() => {
                let now = networks.borrow_and_update().clone();
                let _ = events.send(Event::Networks(now));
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
