//! Lanhawk helper: background service that discovers devices 24/7, owns the
//! database and serves the app over a named pipe.
//!
//! Usage:
//!   lanhawk-helper service                 (started by the SCM)
//!   lanhawk-helper console [--data-dir P]  (foreground, current user, for development)
//!   lanhawk-helper install | repair [--user-sid SID]   (elevated)
//!   lanhawk-helper uninstall                           (elevated)

mod engine;
mod handlers;
mod metrics;
mod paths;
mod plan;
#[cfg(windows)]
mod router;
#[cfg(windows)]
mod runtime;
#[cfg(windows)]
mod secrets;
#[cfg(windows)]
mod service;
mod speed;
#[cfg(windows)]
mod update;
mod usage;

use std::path::PathBuf;
use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    let mut _log = None;
    let result = match cmd {
        "service" => {
            // Lock the data dir down before writing logs into it. If that
            // fails, run without a log file; the service then fails cleanly
            // in `run_service`, which re-checks it.
            let dir = paths::data_dir(None);
            _log = paths::secure_data_dir(&dir)
                .ok()
                .and_then(|()| init_logging(&dir, false));
            service::run_dispatcher()
        }
        "console" => {
            let dir = match args.get(1).map(String::as_str) {
                Some("--data-dir") => match args.get(2) {
                    Some(p) => Some(PathBuf::from(p)),
                    None => return usage(),
                },
                Some(_) => return usage(),
                None => None,
            };
            console(paths::data_dir(Some(dir)))
        }
        "install" | "repair" => {
            let user_sid = match (args.get(1).map(String::as_str), args.get(2)) {
                (None, _) => None,
                (Some("--user-sid"), Some(sid)) => Some(sid.clone()),
                _ => return usage(),
            };
            let dir = paths::data_dir(None);
            _log = paths::secure_data_dir(&dir)
                .ok()
                .and_then(|()| init_logging(&dir, true));
            service::install(user_sid)
        }
        "uninstall" => service::uninstall(),
        _ => return usage(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("lanhawk-helper: {e}");
            tracing::error!(error = %e, "exiting");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("lanhawk-helper runs on Windows only");
    ExitCode::FAILURE
}

fn usage() -> ExitCode {
    eprintln!(
        "usage: lanhawk-helper <service | console [--data-dir PATH] | install | uninstall | repair [--user-sid SID]>"
    );
    ExitCode::from(2)
}

#[cfg(windows)]
fn console(dir: PathBuf) -> std::io::Result<()> {
    let _log = init_logging(&dir, true);
    let sid = lanhawk_ipc::win::current_user_sid()?;
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        tokio::spawn(async move {
            let _ = tokio::signal::ctrl_c().await;
            let _ = stop_tx.send(true);
        });
        runtime::run(dir, sid, stop_rx, None, || {}).await
    })
}

/// Daily-rolling file log in `<data_dir>\logs`, 7 files kept; also stderr in
/// console mode. The guard must live until exit to flush.
fn init_logging(
    dir: &std::path::Path,
    console: bool,
) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::{EnvFilter, fmt, prelude::*};
    let filter = EnvFilter::try_from_env("LANHAWK_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    // The appender prunes old files at build time and reports a missing dir.
    let _ = std::fs::create_dir_all(dir.join("logs"));
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("helper")
        .filename_suffix("log")
        .max_log_files(7)
        .build(dir.join("logs"))
        .ok();
    let (file, guard) = match appender {
        Some(a) => {
            let (w, g) = tracing_appender::non_blocking(a);
            (Some(fmt::layer().with_ansi(false).with_writer(w)), Some(g))
        }
        None => (None, None),
    };
    // Panics go to stderr by default, which a service does not have.
    std::panic::set_hook(Box::new(|p| tracing::error!("{p}")));
    let stderr = console.then(|| fmt::layer().with_writer(std::io::stderr));
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(file)
        .with(stderr)
        .try_init();
    guard
}
