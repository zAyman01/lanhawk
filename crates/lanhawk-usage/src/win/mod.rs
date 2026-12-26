//! Windows collector: ETW session and process resolution.

mod process;
mod session;

pub use process::WinProcesses;
pub use session::{OwnAddresses, SESSION_NAME, Session};

use crate::UsageError;
use crate::identity::AppIdentity;
use crate::resolver::Resolver;
use crate::tally::{Counts, Tally, attribute};
use std::sync::{Arc, Mutex, mpsc};

/// What moved since the last drain.
#[derive(Debug, Default)]
pub struct Drained {
    pub apps: Vec<(AppIdentity, Counts)>,
    /// The part of all apps' bytes that was internet traffic.
    pub internet: Counts,
}

/// The running usage collector. Dropping it stops the ETW session and the
/// resolver thread.
#[derive(Debug)]
pub struct Collector {
    session: Session,
    tally: Arc<Mutex<Tally>>,
    resolver: Arc<Mutex<Resolver<WinProcesses>>>,
}

impl Collector {
    pub fn start(own: OwnAddresses) -> Result<Collector, UsageError> {
        let tally = Arc::new(Mutex::new(Tally::default()));
        let resolver = Arc::new(Mutex::new(Resolver::new(WinProcesses::default())));
        let (tx, rx) = mpsc::channel::<u32>();
        let session = Session::start(tally.clone(), own, tx)?;
        // Names PIDs on first sight, while the process is still alive. Ends
        // when the session (holding the sender) is dropped.
        let r = resolver.clone();
        std::thread::Builder::new()
            .name("usage-resolver".into())
            .spawn(move || {
                for pid in rx {
                    r.lock().unwrap_or_else(|p| p.into_inner()).identity(pid);
                }
            })
            .map_err(|e| UsageError::Os(e.to_string()))?;
        Ok(Collector {
            session,
            tally,
            resolver,
        })
    }

    /// Bytes per app since the last drain. PIDs not yet named are resolved
    /// here; exited processes are dropped after one drain of grace.
    pub fn drain(&self) -> Drained {
        let (counts, internet) = self.tally.lock().unwrap_or_else(|p| p.into_inner()).take();
        let mut r = self.resolver.lock().unwrap_or_else(|p| p.into_inner());
        let apps = attribute(counts, |pid| r.identity(pid));
        let dropped = r.sweep();
        drop(r);
        let mut t = self.tally.lock().unwrap_or_else(|p| p.into_inner());
        for pid in dropped {
            t.forget(pid);
        }
        Drained { apps, internet }
    }

    /// False once the ETW session has stopped; drain what is left, then
    /// drop it and start a new one.
    pub fn is_alive(&self) -> bool {
        self.session.is_alive()
    }

    /// Events delivered so far (diagnostics).
    pub fn events_handled(&self) -> usize {
        self.session.events_handled()
    }
}
