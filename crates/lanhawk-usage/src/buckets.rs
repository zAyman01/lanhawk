//! Local-time buckets: usage hours and days follow the PC's clock.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, ZonedDateTime};
use lanhawk_core::{HourSlice, Timestamp, UsageRange};

/// Start of the local clock hour containing `t`.
pub fn hour_start(t: &ZonedDateTime) -> Timestamp {
    let into = i64::from(t.minute()) * 60_000
        + i64::from(t.second()) * 1000
        + i64::from(t.subsec_nanosecond()) / 1_000_000;
    Timestamp(t.timestamp().as_millisecond() - into)
}

/// First instant of a local date. A midnight inside a DST gap maps to the
/// first valid instant after it (jiff's "compatible" disambiguation).
fn midnight(tz: &TimeZone, date: Date) -> Timestamp {
    match date.to_zoned_datetime(tz.clone()) {
        Ok(z) => Timestamp(z.timestamp().as_millisecond()),
        // Only near the ends of jiff's supported range; fall back to UTC.
        Err(_) => Timestamp(
            date.to_zoned_datetime(TimeZone::UTC)
                .map_or(0, |z| z.timestamp().as_millisecond()),
        ),
    }
}

/// Start of the local date containing `t`.
pub fn day_start(t: &ZonedDateTime) -> Timestamp {
    midnight(t.time_zone(), t.date())
}

/// Today: local midnight. Week / Month: local midnight 6 / 29 dates back.
pub fn range_start(now: &ZonedDateTime, range: UsageRange) -> Timestamp {
    let back = match range {
        UsageRange::Today => 0,
        UsageRange::Week => 6,
        UsageRange::Month => 29,
    };
    let date = now
        .date()
        .checked_sub(Span::new().days(back))
        .unwrap_or(now.date());
    midnight(now.time_zone(), date)
}

/// The local clock hours between two instants, oldest first. At least one
/// slice, even for an empty interval.
pub fn split_hours(from: Timestamp, to: &ZonedDateTime) -> Vec<HourSlice> {
    const HOUR_MS: i64 = 3_600_000;
    let end = to.timestamp().as_millisecond();
    let mut out = Vec::new();
    let mut at = from.0;
    while at < end {
        let Ok(t) = jiff::Timestamp::from_millisecond(at) else {
            break;
        };
        let t = t.to_zoned_datetime(to.time_zone().clone());
        let hour = hour_start(&t);
        // Always later than `at`: the hour started less than an hour ago.
        let next = (hour.0 + HOUR_MS).min(end);
        out.push(HourSlice {
            hour,
            day: day_start(&t),
            ms: next - at,
        });
        at = next;
    }
    if out.is_empty() {
        out.push(HourSlice {
            hour: hour_start(to),
            day: day_start(to),
            ms: 0,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use jiff::tz::Offset;

    fn ms(s: &str) -> Timestamp {
        Timestamp(s.parse::<jiff::Timestamp>().unwrap().as_millisecond())
    }

    fn at(offset_secs: i32, y: i16, mo: i8, d: i8, h: i8, mi: i8, s: i8) -> ZonedDateTime {
        let tz = TimeZone::fixed(Offset::from_seconds(offset_secs).unwrap());
        date(y, mo, d)
            .at(h, mi, s, 0)
            .to_zoned_datetime(tz)
            .unwrap()
    }

    #[test]
    fn half_hour_zone_hours_align_with_days() {
        let t = at(19_800, 2026, 11, 24, 0, 10, 0);
        assert_eq!(hour_start(&t), day_start(&t));
        assert_eq!(day_start(&t), ms("2026-11-23T18:30:00Z"));
    }

    #[test]
    fn quarter_zone_hour_start() {
        let t = at(20_700, 2026, 11, 24, 13, 59, 59);
        assert_eq!(hour_start(&t), ms("2026-11-24T13:00:00+05:45"));
    }

    #[test]
    fn week_and_month_start_on_local_midnight() {
        let now = at(0, 2026, 11, 24, 15, 0, 0);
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

    #[test]
    fn dst_gap_midnight_is_first_valid_instant() {
        // America/Santiago skips 00:00-01:00 on 2026-09-06.
        let tz = TimeZone::get("America/Santiago").unwrap();
        let t = date(2026, 9, 6)
            .at(12, 0, 0, 0)
            .to_zoned_datetime(tz)
            .unwrap();
        assert_eq!(day_start(&t), ms("2026-09-06T01:00:00-03:00"));
    }

    #[test]
    fn split_hours_across_midnight() {
        // 23:30 to 01:15 local, UTC+5:30.
        let to = at(19_800, 2026, 11, 24, 1, 15, 0);
        let from = Timestamp(to.timestamp().as_millisecond() - 105 * 60_000);
        let s = split_hours(from, &to);
        let mins: Vec<_> = s.iter().map(|x| x.ms / 60_000).collect();
        assert_eq!(mins, [30, 60, 15]);
        assert_eq!(s[0].day, ms("2026-11-22T18:30:00Z"));
        assert_eq!(s[1].hour, s[1].day);
        assert_eq!(s[2].day, s[1].day);
    }

    #[test]
    fn split_hours_never_empty() {
        let to = at(0, 2026, 11, 24, 1, 15, 0);
        let now = Timestamp(to.timestamp().as_millisecond());
        for from in [now, Timestamp(now.0 + 5)] {
            let s = split_hours(from, &to);
            assert_eq!((s.len(), s[0].ms), (1, 0));
            assert_eq!(s[0].hour, hour_start(&to));
        }
    }
}
