//! Local-time buckets: usage hours and days follow the PC's clock.

use chrono::{DateTime, Days, NaiveDate, TimeZone, Timelike};
use lanhawk_core::{Timestamp, UsageRange};

/// Start of the local clock hour containing `t`.
pub fn hour_start<Tz: TimeZone>(t: &DateTime<Tz>) -> Timestamp {
    let into = i64::from(t.minute()) * 60_000
        + i64::from(t.second()) * 1000
        + i64::from(t.timestamp_subsec_millis());
    Timestamp(t.timestamp_millis() - into)
}

/// First instant of a local date; in a DST gap at midnight, the earliest
/// valid instant after it.
fn midnight<Tz: TimeZone>(tz: &Tz, date: NaiveDate) -> Timestamp {
    let mut naive = date.and_hms_opt(0, 0, 0).expect("midnight is valid");
    // Gaps are at most a few hours; step by 15 min until a valid instant.
    for _ in 0..96 {
        if let Some(t) = tz.from_local_datetime(&naive).earliest() {
            return Timestamp(t.timestamp_millis());
        }
        naive += chrono::Duration::minutes(15);
    }
    Timestamp(
        date.and_hms_opt(0, 0, 0)
            .expect("valid")
            .and_utc()
            .timestamp_millis(),
    )
}

/// Start of the local date containing `t`.
pub fn day_start<Tz: TimeZone>(t: &DateTime<Tz>) -> Timestamp {
    midnight(&t.timezone(), t.date_naive())
}

/// Today: local midnight. Week / Month: local midnight 6 / 29 dates back.
pub fn range_start<Tz: TimeZone>(now: &DateTime<Tz>, range: UsageRange) -> Timestamp {
    let back = match range {
        UsageRange::Today => 0,
        UsageRange::Week => 6,
        UsageRange::Month => 29,
    };
    let date = now
        .date_naive()
        .checked_sub_days(Days::new(back))
        .expect("date in range");
    midnight(&now.timezone(), date)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone, Utc};
    use lanhawk_core::{Timestamp, UsageRange};

    fn ms(rfc3339: &str) -> Timestamp {
        Timestamp(
            chrono::DateTime::parse_from_rfc3339(rfc3339)
                .unwrap()
                .timestamp_millis(),
        )
    }

    #[test]
    fn half_hour_zone_hours_align_with_days() {
        let tz = FixedOffset::east_opt(19_800).unwrap();
        let t = tz.with_ymd_and_hms(2026, 11, 24, 0, 10, 0).unwrap();
        assert_eq!(hour_start(&t), day_start(&t));
        assert_eq!(day_start(&t), ms("2026-11-23T18:30:00Z"));
    }

    #[test]
    fn quarter_zone_hour_start() {
        let tz = FixedOffset::east_opt(20_700).unwrap();
        let t = tz.with_ymd_and_hms(2026, 11, 24, 13, 59, 59).unwrap();
        assert_eq!(hour_start(&t), ms("2026-11-24T13:00:00+05:45"));
    }

    #[test]
    fn week_and_month_start_on_local_midnight() {
        let now = Utc.with_ymd_and_hms(2026, 11, 24, 15, 0, 0).unwrap();
        assert_eq!(
            range_start(&now, UsageRange::Today),
            ms("2026-11-24T00:00:00Z")
        );
        assert_eq!(
            range_start(&now, UsageRange::Week),
            ms("2026-11-18T00:00:00Z")
        );
        assert_eq!(
            range_start(&now, UsageRange::Month),
            ms("2026-10-26T00:00:00Z")
        );
    }
}
