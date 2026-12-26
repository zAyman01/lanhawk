//! The data plan: what the current cycle has used so far, and its alerts.

use crate::engine::{SharedEngine, with_engine};
use lanhawk_core::{AlertKind, DataPlan, Event, Settings, Timestamp};
use lanhawk_store::{Store, StoreError};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::sync::{broadcast, watch};

const CHECK_EVERY: Duration = Duration::from_secs(60);
/// Shares of the plan that raise an alert, in percent.
const ALERT_AT: [i64; 2] = [80, 100];
/// As providers count.
const GB: u64 = 1_000_000_000;

/// The cycle that contains `now`.
pub fn current(
    store: &Store,
    s: &Settings,
    now: &jiff::ZonedDateTime,
) -> Result<DataPlan, StoreError> {
    let (start, end) = lanhawk_usage::plan_cycle(now, s.data_cycle_day);
    store.data_plan(start, end, s.data_limit_gb.map(|gb| u64::from(gb) * GB))
}

/// Raises an alert when use has passed a mark that was not reported yet.
fn check(store: &mut Store, plan: &DataPlan, now: Timestamp) -> Result<Option<Event>, StoreError> {
    let Some(limit) = plan.limit.filter(|l| *l > 0) else {
        return Ok(None);
    };
    let percent = i64::try_from(plan.used.saturating_mul(100) / limit).unwrap_or(i64::MAX);
    let Some(mark) = ALERT_AT.into_iter().rfind(|m| percent >= *m) else {
        return Ok(None);
    };
    if store.reported_data_share(plan.start)? >= Some(mark) {
        return Ok(None);
    }
    let alert = store.record_network_alert(AlertKind::DataLimit, Some(mark), now)?;
    Ok(Some(Event::Alert(alert)))
}

/// Tells the app when the plan's numbers change, until `shutdown` turns true.
pub async fn run(
    engine: SharedEngine,
    events: broadcast::Sender<Event>,
    settings: Arc<RwLock<Settings>>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut last = None;
    let mut tick = tokio::time::interval(CHECK_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let s = settings.read().unwrap_or_else(|p| p.into_inner()).clone();
                let round = with_engine(&engine, "reading the data plan", move |eng| {
                    let plan = current(eng.registry(), &s, &jiff::ZonedDateTime::now())?;
                    let alert = check(eng.registry_mut(), &plan, Timestamp::now())?;
                    Ok((plan, alert))
                });
                let Some((plan, alert)) = round.await else { continue };
                if last.as_ref() != Some(&plan) {
                    let _ = events.send(Event::DataPlan(Box::new(plan.clone())));
                    last = Some(plan);
                }
                if let Some(e) = alert {
                    let _ = events.send(e);
                }
            }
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
    use jiff::civil::date;
    use jiff::tz::TimeZone;
    use lanhawk_core::ByteCounts;

    fn now() -> jiff::ZonedDateTime {
        date(2026, 11, 24)
            .at(10, 30, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
    }

    fn plan_of(gb: u32) -> Settings {
        Settings {
            data_limit_gb: Some(gb),
            data_cycle_day: 20,
            ..Settings::default()
        }
    }

    fn use_gb(store: &mut Store, gb: u64) {
        let moved = ByteCounts {
            bytes_in: gb * GB,
            bytes_out: 0,
        };
        store
            .add_pc_internet(
                lanhawk_usage::hour_start(&now()),
                lanhawk_usage::day_start(&now()),
                moved,
            )
            .unwrap();
    }

    /// The mark an alert reports at `t`, if one goes out.
    fn alert(store: &mut Store, s: &Settings, t: i64) -> Option<i64> {
        let plan = current(store, s, &now()).unwrap();
        match check(store, &plan, Timestamp(plan.start.0 + t)).unwrap() {
            Some(Event::Alert(a)) => {
                assert_eq!((a.kind, a.device), (AlertKind::DataLimit, None));
                a.value
            }
            None => None,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn limit_is_in_decimal_gigabytes_and_the_cycle_starts_on_its_day() {
        let store = Store::open_in_memory().unwrap();
        let plan = current(&store, &plan_of(2), &now()).unwrap();
        assert_eq!(plan.limit, Some(2_000_000_000));
        let day = |d: i8, m: i8| {
            let z = date(2026, m, d).to_zoned_datetime(TimeZone::UTC).unwrap();
            Timestamp(z.timestamp().as_millisecond())
        };
        assert_eq!((plan.start, plan.end), (day(20, 11), day(20, 12)));
        assert_eq!(
            current(&store, &Settings::default(), &now()).unwrap().limit,
            None
        );
    }

    #[test]
    fn each_mark_alerts_once() {
        let mut store = Store::open_in_memory().unwrap();
        let s = plan_of(100);
        use_gb(&mut store, 79);
        assert_eq!(alert(&mut store, &s, 1), None);
        use_gb(&mut store, 1);
        assert_eq!(alert(&mut store, &s, 2), Some(80));
        assert_eq!(alert(&mut store, &s, 3), None);
        use_gb(&mut store, 25);
        assert_eq!(alert(&mut store, &s, 4), Some(100));
        assert_eq!(alert(&mut store, &s, 5), None);
    }

    #[test]
    fn both_marks_passed_at_once_give_one_alert() {
        let mut store = Store::open_in_memory().unwrap();
        use_gb(&mut store, 500);
        assert_eq!(alert(&mut store, &plan_of(100), 1), Some(100));
        assert_eq!(alert(&mut store, &plan_of(100), 2), None);
    }

    #[test]
    fn a_bigger_plan_alerts_again() {
        let mut store = Store::open_in_memory().unwrap();
        use_gb(&mut store, 100);
        assert_eq!(alert(&mut store, &plan_of(100), 1), Some(100));
        let start = current(&store, &plan_of(200), &now()).unwrap().start;
        store.reset_data_alerts(Timestamp(start.0 + 1)).unwrap();
        assert_eq!(alert(&mut store, &plan_of(200), 2), None);
        use_gb(&mut store, 60);
        assert_eq!(alert(&mut store, &plan_of(200), 3), Some(80));
    }

    #[test]
    fn no_plan_no_alert() {
        let mut store = Store::open_in_memory().unwrap();
        use_gb(&mut store, 5_000);
        assert_eq!(alert(&mut store, &Settings::default(), 1), None);
    }
}
