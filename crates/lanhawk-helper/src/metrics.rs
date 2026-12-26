//! Metrics collection: probes on the live-mode cadence, samples and outages
//! into the store and onto the event stream, hourly rollups.

use crate::engine::{SharedEngine, with_engine};
use lanhawk_core::{AlertKind, Event, Sample, Timestamp};
use lanhawk_metrics::outage::OutageChange;
use lanhawk_store::{Store, StoreError};
use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

/// How long one `SetLiveMode { on: true }` keeps 1 s probing.
pub const LIVE_LEASE: Duration = Duration::from_secs(30);
const ROLLUP_EVERY: Duration = Duration::from_secs(3600);

/// 1 s probing while the app's Metrics page is visible. A lease, so a
/// closed or crashed app drops the helper back to 10 s by itself.
#[derive(Debug, Default)]
pub struct LiveLease {
    until: Mutex<Option<Instant>>,
}

impl LiveLease {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Instant>> {
        self.until.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn renew(&self, now: Instant) {
        *self.lock() = Some(now + LIVE_LEASE);
    }

    pub fn clear(&self) {
        *self.lock() = None;
    }

    pub fn is_live(&self, now: Instant) -> bool {
        self.lock().is_some_and(|until| now < until)
    }
}

/// Broadcasts samples, then writes them to the store. Runs as its own task,
/// so a slow store (an hourly rollup holds the engine) never delays a probe.
async fn record(
    engine: SharedEngine,
    events: tokio::sync::broadcast::Sender<Event>,
    samples: Vec<Sample>,
) {
    if samples.is_empty() {
        return;
    }
    for s in &samples {
        let _ = events.send(Event::Sample(s.clone()));
    }
    with_engine(&engine, "saving samples", move |eng| {
        eng.registry_mut().insert_samples(&samples)
    })
    .await;
}

async fn rollup(engine: &SharedEngine) {
    with_engine(engine, "rollup", |eng| {
        eng.registry_mut().rollup_and_prune(Timestamp::now())
    })
    .await;
}

/// Saves the beginning or the end of an outage. Returns the id of the outage
/// that now lasts, and what to tell the app.
fn save_outage(
    store: &mut Store,
    open: Option<i64>,
    change: OutageChange,
    now: Timestamp,
) -> Result<(Option<i64>, Vec<Event>), StoreError> {
    let (outage, alert) = match (change, open) {
        (OutageChange::Began { start, scope }, _) => (
            store.begin_outage(scope, start)?,
            Some((AlertKind::InternetDown, None)),
        ),
        (OutageChange::Back { end }, Some(id)) => {
            let o = store.end_outage(id, end)?;
            let ms = end.0 - o.start.0;
            (o, Some((AlertKind::InternetBack, Some(ms))))
        }
        // Over at some time while this PC slept: no news to wake up to.
        (OutageChange::Unknown { end }, Some(id)) => (store.end_outage(id, end)?, None),
        // Its beginning could not be saved.
        (_, None) => return Ok((None, Vec::new())),
    };
    let mut news = vec![Event::Outage(outage)];
    if let Some((kind, value)) = alert {
        news.push(Event::Alert(store.record_network_alert(kind, value, now)?));
    }
    Ok((outage.end.is_none().then_some(outage.id), news))
}

/// Probes until `shutdown` turns true.
#[cfg(windows)]
pub async fn run(
    engine: SharedEngine,
    events: tokio::sync::broadcast::Sender<Event>,
    lease: std::sync::Arc<LiveLease>,
    targets: impl Fn() -> lanhawk_metrics::probe::ProbeTargets + Send,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    use lanhawk_metrics::outage::OutageDetector;
    use lanhawk_metrics::schedule::ProbeSchedule;
    use lanhawk_metrics::win::{Prober, dns_round};
    use tokio::time::{MissedTickBehavior, interval};

    let mut prober = Prober::default();
    let mut schedule = ProbeSchedule::default();
    let mut detector = OutageDetector::default();
    let mut outage: Option<i64> = None;
    let mut tick = interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut rollups = interval(ROLLUP_EVERY);
    rollups.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let now = Instant::now();
                let due = schedule.due(now, lease.is_live(now));
                let t = targets();
                let at = Timestamp::now();
                // DNS can take its full 2 s timeout: it runs beside the pings.
                if due.dns {
                    let (engine, events, t) = (engine.clone(), events.clone(), t.clone());
                    tokio::spawn(async move {
                        let s = dns_round(&t, at).await;
                        record(engine, events, s).await;
                    });
                }
                if due.ping {
                    let s = prober.ping_round(&t, at).await;
                    let connected = || !lanhawk_scan::win::networks().is_empty();
                    if let Some(change) = detector.round(at, t.gateway, &s, connected) {
                        // Awaited, unlike the samples: a beginning must be
                        // saved before its end.
                        let saved = with_engine(&engine, "saving an outage", move |eng| {
                            save_outage(eng.registry_mut(), outage, change, at)
                        });
                        if let Some((open, news)) = saved.await {
                            outage = open;
                            for e in news {
                                let _ = events.send(e);
                            }
                        }
                    }
                    tokio::spawn(record(engine.clone(), events.clone(), s));
                }
            }
            _ = rollups.tick() => rollup(&engine).await,
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::OutageScope;

    fn began(start: i64) -> OutageChange {
        OutageChange::Began {
            start: Timestamp(start),
            scope: OutageScope::Internet,
        }
    }

    /// The alerts among `news`, as kind and value.
    fn alerts(news: &[Event]) -> Vec<(AlertKind, Option<i64>)> {
        news.iter()
            .filter_map(|e| match e {
                Event::Alert(a) => Some((a.kind, a.value)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn outage_is_saved_and_reported_at_both_ends() {
        let mut store = Store::open_in_memory().unwrap();
        let (open, news) = save_outage(&mut store, None, began(1_000), Timestamp(21_000)).unwrap();
        assert!(open.is_some());
        assert!(matches!(news[0], Event::Outage(o) if o.end.is_none()));
        assert_eq!(alerts(&news), [(AlertKind::InternetDown, None)]);
        let back = OutageChange::Back {
            end: Timestamp(61_000),
        };
        let (open, news) = save_outage(&mut store, open, back, Timestamp(61_000)).unwrap();
        assert_eq!(open, None);
        assert_eq!(alerts(&news), [(AlertKind::InternetBack, Some(60_000))]);
        let saved = store.outages(Timestamp(0), Timestamp(100_000)).unwrap();
        assert_eq!(
            (saved[0].start.0, saved[0].end),
            (1_000, Some(Timestamp(61_000)))
        );
    }

    #[test]
    fn outage_that_ended_during_sleep_raises_no_alert() {
        let mut store = Store::open_in_memory().unwrap();
        let (open, _) = save_outage(&mut store, None, began(0), Timestamp(20_000)).unwrap();
        let slept = OutageChange::Unknown {
            end: Timestamp(30_000),
        };
        let (open, news) = save_outage(&mut store, open, slept, Timestamp(9_000_000)).unwrap();
        assert_eq!(open, None);
        assert!(alerts(&news).is_empty());
        assert_eq!(news.len(), 1);
    }

    #[test]
    fn end_without_a_saved_beginning_is_ignored() {
        let mut store = Store::open_in_memory().unwrap();
        let back = OutageChange::Back { end: Timestamp(5) };
        let r = save_outage(&mut store, None, back, Timestamp(5)).unwrap();
        assert_eq!(r, (None, Vec::new()));
    }

    #[test]
    fn live_lease_expires_after_30s() {
        let lease = LiveLease::default();
        let t = Instant::now();
        assert!(!lease.is_live(t));
        lease.renew(t);
        assert!(lease.is_live(t + Duration::from_secs(29)));
        assert!(!lease.is_live(t + Duration::from_secs(30)));
        lease.renew(t);
        lease.clear();
        assert!(!lease.is_live(t));
    }
}
