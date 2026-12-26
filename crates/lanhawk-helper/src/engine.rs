//! The store and its discovery engine, shared by every task of the helper.

use lanhawk_scan::DiscoveryEngine;
use lanhawk_store::{Store, StoreError};
use std::sync::{Arc, Mutex, MutexGuard};

pub type Engine = DiscoveryEngine<Store>;
pub type SharedEngine = Arc<Mutex<Engine>>;

/// A panic while holding the lock leaves SQLite consistent (transactions roll
/// back), so keep serving rather than poisoning the helper.
pub fn lock(engine: &Mutex<Engine>) -> MutexGuard<'_, Engine> {
    engine.lock().unwrap_or_else(|p| p.into_inner())
}

/// Runs `f` on the engine, off the async threads. `None` when it failed; the
/// log then says that `what` failed.
pub async fn with_engine<T: Send + 'static>(
    engine: &SharedEngine,
    what: &'static str,
    f: impl FnOnce(&mut Engine) -> Result<T, StoreError> + Send + 'static,
) -> Option<T> {
    let engine = engine.clone();
    match tokio::task::spawn_blocking(move || f(&mut lock(&engine))).await {
        Ok(Ok(t)) => Some(t),
        Ok(Err(e)) => {
            tracing::error!(error = %e, "{what} failed");
            None
        }
        Err(e) => {
            tracing::error!(error = %e, "{what} panicked");
            None
        }
    }
}
