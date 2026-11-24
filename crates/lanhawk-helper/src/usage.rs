//! Per-app usage collection: drains the ETW collector every 10 s into the
//! store (local hour and local day) and onto the event stream.

use lanhawk_core::{AppId, AppUsage, ByteCounts, Timestamp, USAGE_TICK_MAX, UsageTick};
use lanhawk_store::{Store, StoreError};
use lanhawk_usage::{AppIdentity, day_start, hour_start};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the ETW collector is running; read by `UsageSummary`.
#[derive(Debug, Default)]
pub struct UsageState {
    collecting: AtomicBool,
}

impl UsageState {
    pub fn collecting(&self) -> bool {
        self.collecting.load(Ordering::Relaxed)
    }

    pub fn set_collecting(&self, on: bool) {
        self.collecting.store(on, Ordering::Relaxed);
    }
}

/// Writes one drain to the store at `now`'s local hour and day, and builds
/// the tick: apps by total, at most `USAGE_TICK_MAX`, the rest in `other`.
/// `ids` caches app key → id across drains.
pub fn record_drain(
    store: &mut Store,
    now: &jiff::ZonedDateTime,
    drained: Vec<(AppIdentity, ByteCounts)>,
    ids: &mut HashMap<String, AppId>,
) -> Result<UsageTick, StoreError> {
    let mut rows = Vec::with_capacity(drained.len());
    let mut apps = Vec::with_capacity(drained.len());
    for (ident, c) in drained {
        let id = match ids.get(&ident.key) {
            Some(&id) => id,
            None => {
                let id = store.app_id(&ident.key, &ident.name, ident.path.as_deref())?;
                ids.insert(ident.key.clone(), id);
                id
            }
        };
        rows.push((id, c));
        apps.push(AppUsage {
            app_id: id,
            name: ident.name,
            path: ident.path,
            bytes_in: c.bytes_in,
            bytes_out: c.bytes_out,
        });
    }
    if !rows.is_empty() {
        store.add_usage(hour_start(now), day_start(now), &rows)?;
    }
    let total = |a: &AppUsage| a.bytes_in.saturating_add(a.bytes_out);
    apps.sort_by(|a, b| total(b).cmp(&total(a)).then_with(|| a.name.cmp(&b.name)));
    let mut other = ByteCounts::default();
    for a in apps.drain(USAGE_TICK_MAX.min(apps.len())..) {
        other.add(ByteCounts {
            bytes_in: a.bytes_in,
            bytes_out: a.bytes_out,
        });
    }
    Ok(UsageTick {
        at: Timestamp(now.timestamp().as_millisecond()),
        apps,
        other,
    })
}

#[cfg(windows)]
pub use win::run;

#[cfg(windows)]
mod win {
    use super::{UsageState, record_drain};
    use crate::handlers::SharedEngine;
    use lanhawk_core::{AppId, Event};
    use lanhawk_usage::win::Collector;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::sync::{broadcast, watch};
    use tokio::time::{Instant, MissedTickBehavior, interval};

    const FLUSH_EVERY: Duration = Duration::from_secs(10);
    const RETRY_EVERY: Duration = Duration::from_secs(60);

    type Ids = Arc<Mutex<HashMap<String, AppId>>>;

    async fn flush(
        engine: &SharedEngine,
        events: &broadcast::Sender<Event>,
        collector: &Arc<Collector>,
        ids: &Ids,
    ) {
        let (engine, c, ids) = (engine.clone(), collector.clone(), ids.clone());
        let r = tokio::task::spawn_blocking(move || {
            let drained = c.drain();
            tracing::trace!(
                apps = drained.len(),
                events = c.events_handled(),
                "usage drain"
            );
            if drained.is_empty() {
                return Ok(None);
            }
            let mut eng = engine.lock().unwrap_or_else(|p| p.into_inner());
            let mut ids = ids.lock().unwrap_or_else(|p| p.into_inner());
            record_drain(
                eng.registry_mut(),
                &jiff::ZonedDateTime::now(),
                drained,
                &mut ids,
            )
            .map(Some)
        })
        .await;
        match r {
            Ok(Ok(Some(tick))) => {
                let _ = events.send(Event::UsageTick(tick));
            }
            Ok(Ok(None)) => {}
            Ok(Err(e)) => tracing::error!(error = %e, "saving usage failed"),
            Err(e) => tracing::error!(error = %e, "usage flush task panicked"),
        }
    }

    /// Collects until `shutdown` turns true, then flushes once more.
    pub async fn run(
        engine: SharedEngine,
        events: broadcast::Sender<Event>,
        state: Arc<UsageState>,
        mut shutdown: watch::Receiver<bool>,
    ) {
        let ids: Ids = Arc::default();
        let mut collector: Option<Arc<Collector>> = None;
        let mut next_try = Instant::now();
        let mut tick = interval(FLUSH_EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    if collector.is_none() && Instant::now() >= next_try {
                        match tokio::task::spawn_blocking(Collector::start).await {
                            Ok(Ok(c)) => {
                                tracing::info!("usage collection started");
                                collector = Some(Arc::new(c));
                                state.set_collecting(true);
                            }
                            Ok(Err(e)) => {
                                tracing::warn!(error = %e, "usage collection unavailable; retrying in 60 s");
                                next_try = Instant::now() + RETRY_EVERY;
                            }
                            Err(e) => {
                                tracing::error!(error = %e, "usage start task panicked");
                                next_try = Instant::now() + RETRY_EVERY;
                            }
                        }
                    }
                    if let Some(c) = &collector {
                        flush(&engine, &events, c, &ids).await;
                    }
                }
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        if let Some(c) = &collector {
                            flush(&engine, &events, c, &ids).await;
                        }
                        state.set_collecting(false);
                        return;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use jiff::tz::TimeZone;
    use lanhawk_core::{ByteCounts, RollupBucket, USAGE_TICK_MAX};
    use lanhawk_usage::AppIdentity;

    fn ident(key: &str) -> AppIdentity {
        AppIdentity {
            key: key.into(),
            name: key.into(),
            path: Some(format!(r"C:\{key}.exe")),
        }
    }

    fn bc(i: u64, o: u64) -> ByteCounts {
        ByteCounts {
            bytes_in: i,
            bytes_out: o,
        }
    }

    fn now() -> jiff::ZonedDateTime {
        date(2026, 11, 24)
            .at(10, 30, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
    }

    #[test]
    fn record_drain_writes_and_ticks() {
        let mut store = Store::open_in_memory().unwrap();
        let mut ids = HashMap::new();
        let tick = record_drain(
            &mut store,
            &now(),
            vec![(ident("a"), bc(1, 1)), (ident("b"), bc(10, 10))],
            &mut ids,
        )
        .unwrap();
        assert_eq!(tick.at, Timestamp(now().timestamp().as_millisecond()));
        assert_eq!(tick.apps.len(), 2);
        assert_eq!(tick.apps[0].name, "b");
        assert_eq!(ids.len(), 2);
        let (apps, _) = store
            .usage_summary(lanhawk_usage::day_start(&now()))
            .unwrap();
        assert_eq!(apps.len(), 2);
        let hours = store
            .usage_app(tick.apps[0].app_id, RollupBucket::Hour, Timestamp(0))
            .unwrap();
        assert_eq!(hours[0].start, lanhawk_usage::hour_start(&now()));
    }

    #[test]
    fn record_drain_caps_tick() {
        let mut store = Store::open_in_memory().unwrap();
        let drained = (0..USAGE_TICK_MAX as u64 + 5)
            .map(|i| (ident(&format!("app{i:04}")), bc(i + 1, 0)))
            .collect();
        let tick = record_drain(&mut store, &now(), drained, &mut HashMap::new()).unwrap();
        assert_eq!(tick.apps.len(), USAGE_TICK_MAX);
        assert_eq!(tick.other.bytes_in, 1 + 2 + 3 + 4 + 5);
    }

    #[test]
    fn empty_drain_writes_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        let tick = record_drain(&mut store, &now(), vec![], &mut HashMap::new()).unwrap();
        assert!(tick.apps.is_empty());
    }
}
