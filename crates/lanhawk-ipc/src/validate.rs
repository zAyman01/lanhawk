//! Input validation at the IPC boundary. Returns the normalized command.

use crate::{Command, IpcError};
use lanhawk_core::{PROBE_HOST_MAX, RollupBucket, SPEEDTEST_INTERVALS, Settings, Timestamp};

pub const MAX_LABEL_CHARS: usize = 64;
const DAY_MS: i64 = 86_400_000;
const MAX_PRESENCE_RANGE_MS: i64 = 400 * DAY_MS;
const MAX_ALERT_IDS: usize = 1000;
/// Range caps that keep history replies inside one frame.
const MAX_SAMPLES_RANGE_MS: i64 = 600_000;
const MAX_HOURLY_RANGE_MS: i64 = 7 * DAY_MS;
const MAX_DAILY_RANGE_MS: i64 = 400 * DAY_MS;
const MAX_SPEED_TESTS: u32 = 500;

fn invalid(msg: &str) -> IpcError {
    IpcError::Invalid(msg.to_owned())
}

fn range_ok(from: Timestamp, to: Timestamp, max_ms: i64) -> bool {
    from <= to && to.0.saturating_sub(from.0) <= max_ms
}

fn validate_settings(s: Settings) -> Result<Settings, IpcError> {
    let probe_host = match s.probe_host.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(h) if h.len() > PROBE_HOST_MAX => {
            return Err(invalid("host is longer than 100 characters"));
        }
        Some(h)
            if h.starts_with(['-', '.'])
                || !h
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')) =>
        {
            return Err(invalid("host must be a name or an IP address"));
        }
        Some(h) => Some(h.to_owned()),
    };
    if let Some(h) = s.speedtest_every_hours
        && !SPEEDTEST_INTERVALS.contains(&h)
    {
        return Err(invalid("unsupported speed test interval"));
    }
    Ok(Settings {
        probe_host,
        speedtest_every_hours: s.speedtest_every_hours,
    })
}

pub fn validate(cmd: Command) -> Result<Command, IpcError> {
    match cmd {
        Command::SetLabel { id, label } => {
            let label = match label.as_deref().map(str::trim) {
                None | Some("") => None,
                Some(l) if l.chars().count() > MAX_LABEL_CHARS => {
                    return Err(invalid("label is longer than 64 characters"));
                }
                Some(l) if l.chars().any(char::is_control) => {
                    return Err(invalid("label contains control characters"));
                }
                Some(l) => Some(l.to_owned()),
            };
            Ok(Command::SetLabel { id, label })
        }
        Command::MergeDevices { from, into } if from == into => {
            Err(invalid("cannot merge a device into itself"))
        }
        Command::DevicePresence { from, to, .. }
            if to < from || to.0.saturating_sub(from.0) > MAX_PRESENCE_RANGE_MS =>
        {
            Err(invalid("bad time range"))
        }
        Command::MarkAlertsShown { ids } if ids.len() > MAX_ALERT_IDS => {
            Err(invalid("too many alert ids"))
        }
        Command::SamplesRange { from, to } if !range_ok(from, to, MAX_SAMPLES_RANGE_MS) => {
            Err(invalid("bad time range"))
        }
        Command::SampleRollups { bucket, from, to } => {
            let max = match bucket {
                RollupBucket::Hour => MAX_HOURLY_RANGE_MS,
                RollupBucket::Day => MAX_DAILY_RANGE_MS,
            };
            if range_ok(from, to, max) {
                Ok(Command::SampleRollups { bucket, from, to })
            } else {
                Err(invalid("bad time range"))
            }
        }
        Command::SpeedTests { limit } if limit == 0 || limit > MAX_SPEED_TESTS => {
            Err(invalid("limit must be 1 to 500"))
        }
        Command::SetSettings(s) => validate_settings(s).map(Command::SetSettings),
        other => Ok(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::{DeviceId, RollupBucket, Settings, Timestamp};

    fn label(s: &str) -> Result<Command, IpcError> {
        validate(Command::SetLabel {
            id: DeviceId(1),
            label: Some(s.into()),
        })
    }

    #[test]
    fn label_rules() {
        assert!(matches!(label(&"x".repeat(65)), Err(IpcError::Invalid(_))));
        assert!(label(&"é".repeat(64)).is_ok());
        assert!(matches!(label("a\u{7}b"), Err(IpcError::Invalid(_))));
        assert_eq!(
            label("  "),
            Ok(Command::SetLabel {
                id: DeviceId(1),
                label: None
            })
        );
        assert_eq!(
            label("  Phone "),
            Ok(Command::SetLabel {
                id: DeviceId(1),
                label: Some("Phone".into())
            })
        );
    }

    #[test]
    fn self_merge_rejected() {
        let c = Command::MergeDevices {
            from: DeviceId(2),
            into: DeviceId(2),
        };
        assert!(matches!(validate(c), Err(IpcError::Invalid(_))));
    }

    #[test]
    fn presence_range_rules() {
        let p = |from, to| {
            validate(Command::DevicePresence {
                id: DeviceId(1),
                from: Timestamp(from),
                to: Timestamp(to),
            })
        };
        assert!(matches!(p(10, 5), Err(IpcError::Invalid(_))));
        assert!(matches!(p(0, 401 * 86_400_000), Err(IpcError::Invalid(_))));
        assert!(p(0, 7 * 86_400_000).is_ok());
    }

    #[test]
    fn samples_range_rules() {
        let p = |from, to| {
            validate(Command::SamplesRange {
                from: Timestamp(from),
                to: Timestamp(to),
            })
        };
        assert!(matches!(p(10, 5), Err(IpcError::Invalid(_))));
        assert!(matches!(p(0, 600_001), Err(IpcError::Invalid(_))));
        assert!(p(0, 600_000).is_ok());
    }

    #[test]
    fn rollup_range_rules() {
        let p = |bucket, days: i64| {
            validate(Command::SampleRollups {
                bucket,
                from: Timestamp(0),
                to: Timestamp(days * 86_400_000),
            })
        };
        assert!(matches!(
            p(RollupBucket::Hour, 8),
            Err(IpcError::Invalid(_))
        ));
        assert!(matches!(
            p(RollupBucket::Day, 401),
            Err(IpcError::Invalid(_))
        ));
        assert!(p(RollupBucket::Hour, 7).is_ok());
        assert!(p(RollupBucket::Day, 400).is_ok());
        let inverted = validate(Command::SampleRollups {
            bucket: RollupBucket::Day,
            from: Timestamp(5),
            to: Timestamp(1),
        });
        assert!(matches!(inverted, Err(IpcError::Invalid(_))));
    }

    #[test]
    fn speed_tests_limit_rules() {
        let p = |limit| validate(Command::SpeedTests { limit });
        assert!(matches!(p(0), Err(IpcError::Invalid(_))));
        assert!(matches!(p(501), Err(IpcError::Invalid(_))));
        assert!(p(500).is_ok());
    }

    #[test]
    fn settings_rules() {
        let set = |host: Option<&str>, hours: Option<u32>| {
            validate(Command::SetSettings(Settings {
                probe_host: host.map(Into::into),
                speedtest_every_hours: hours,
            }))
        };
        let host_of = |r: Result<Command, IpcError>| match r {
            Ok(Command::SetSettings(s)) => s.probe_host,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            host_of(set(Some(" router.lan "), None)),
            Some("router.lan".into())
        );
        assert_eq!(host_of(set(Some("   "), None)), None);
        assert_eq!(host_of(set(Some("fe80::1"), None)), Some("fe80::1".into()));
        let long = "a".repeat(101);
        for bad in ["-x", ".x", "a b", "http://x", long.as_str()] {
            assert!(
                matches!(set(Some(bad), None), Err(IpcError::Invalid(_))),
                "{bad}"
            );
        }
        assert!(matches!(set(None, Some(2)), Err(IpcError::Invalid(_))));
        assert!(set(None, Some(24)).is_ok());
        assert!(set(Some(&"a".repeat(100)), Some(1)).is_ok());
    }

    #[test]
    fn mark_shown_limit() {
        assert!(validate(Command::MarkAlertsShown { ids: vec![1; 1000] }).is_ok());
        assert!(matches!(
            validate(Command::MarkAlertsShown { ids: vec![1; 1001] }),
            Err(IpcError::Invalid(_))
        ));
    }
}
