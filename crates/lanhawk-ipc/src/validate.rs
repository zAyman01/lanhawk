//! Input validation at the IPC boundary. Returns the normalized command.

use crate::{Command, IpcError};
use lanhawk_core::{
    DATA_LIMIT_GB_MAX, DeviceType, HOURLY_KEEP_DAYS, PROBE_HOST_MAX, RAW_KEEP_DAYS,
    ROUTER_SECRET_MAX, ROUTER_USERNAME_MAX, RollupBucket, RouterCredentials, SCAN_INTERVALS,
    SNMP_PASSWORD_MIN, SPEEDTEST_INTERVALS, Secret, Settings, Timestamp,
};

pub const MAX_LABEL_CHARS: usize = 64;
const DAY_MS: i64 = 86_400_000;
const MAX_PRESENCE_RANGE_MS: i64 = 400 * DAY_MS;
const MAX_ACTIVITY_RANGE_MS: i64 = 400 * DAY_MS;
/// Ten times the largest plan: use can go over it.
const MAX_DATA_USED: u64 = DATA_LIMIT_GB_MAX as u64 * 10_000_000_000;
const MAX_ALERT_IDS: usize = 1000;
/// Range caps that keep history replies inside one frame.
const MAX_SAMPLES_RANGE_MS: i64 = 600_000;
const MAX_HOURLY_RANGE_MS: i64 = 7 * DAY_MS;
const MAX_DAILY_RANGE_MS: i64 = 400 * DAY_MS;
const MAX_SPEED_TESTS: u32 = 500;
const MAX_UPDATE_PATH: usize = 1024;
const MAX_SIGNATURE: usize = 4096;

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
    for (value, allowed, msg) in [
        (
            s.scan_interval_secs,
            &SCAN_INTERVALS[..],
            "unsupported scan interval",
        ),
        (
            s.raw_keep_days,
            &RAW_KEEP_DAYS,
            "unsupported retention for raw data",
        ),
        (
            s.hourly_keep_days,
            &HOURLY_KEEP_DAYS,
            "unsupported retention for hourly data",
        ),
    ] {
        if !allowed.contains(&value) {
            return Err(invalid(msg));
        }
    }
    if !s
        .data_limit_gb
        .is_none_or(|gb| (1..=DATA_LIMIT_GB_MAX).contains(&gb))
    {
        return Err(invalid("the data plan must be 1 to 100000 GB"));
    }
    if !(1..=31).contains(&s.data_cycle_day) {
        return Err(invalid("the renewal day must be 1 to 31"));
    }
    Ok(Settings { probe_host, ..s })
}

fn username(raw: String) -> Result<String, IpcError> {
    match optional_username(raw)? {
        name if name.is_empty() => Err(invalid("enter the router's user name")),
        name => Ok(name),
    }
}

fn optional_username(raw: String) -> Result<String, IpcError> {
    let name = raw.trim();
    if name.len() > ROUTER_USERNAME_MAX || name.chars().any(char::is_control) {
        return Err(invalid(
            "the user name is longer than 64 characters or has control characters",
        ));
    }
    Ok(name.to_owned())
}

/// Secrets are used exactly as typed.
fn secret_ok(s: &Secret, min: usize) -> bool {
    (min..=ROUTER_SECRET_MAX).contains(&s.0.len()) && !s.0.chars().any(char::is_control)
}

fn validate_credentials(c: RouterCredentials) -> Result<RouterCredentials, IpcError> {
    use RouterCredentials::{
        Fritzbox, Mikrotik, SnmpCommunity, SnmpUser, SshKey, SshPassword, Zte,
    };
    // OpenWrt and RouterOS ship without a password, so those may be empty.
    let password_ok = |p: &Secret| {
        if secret_ok(p, 0) {
            Ok(())
        } else {
            Err(invalid(
                "the password is too long or has control characters",
            ))
        }
    };
    let password_set = |p: &Secret| {
        if p.0.is_empty() {
            Err(invalid("enter the router's password"))
        } else {
            password_ok(p)
        }
    };
    Ok(match c {
        SshPassword { port: 0, .. } | SshKey { port: 0, .. } | Mikrotik { port: 0, .. } => {
            return Err(invalid("port must be 1 to 65535"));
        }
        SshPassword {
            username: u,
            password,
            port,
        } => {
            password_ok(&password)?;
            SshPassword {
                username: username(u)?,
                password,
                port,
            }
        }
        Mikrotik {
            username: u,
            password,
            port,
            tls,
        } => {
            password_ok(&password)?;
            Mikrotik {
                username: username(u)?,
                password,
                port,
                tls,
            }
        }
        Fritzbox {
            username: u,
            password,
        } => {
            password_set(&password)?;
            // A box can be set up to ask for a password only.
            Fritzbox {
                username: optional_username(u)?,
                password,
            }
        }
        Zte {
            username: u,
            password,
        } => {
            password_set(&password)?;
            Zte {
                username: username(u)?,
                password,
            }
        }
        SshKey { username: u, port } => SshKey {
            username: username(u)?,
            port,
        },
        SnmpCommunity { community } => {
            if !secret_ok(&community, 1) {
                return Err(invalid("enter the SNMP community"));
            }
            SnmpCommunity { community }
        }
        SnmpUser {
            username: u,
            auth,
            password,
            privacy,
        } => {
            let ok = |s: &Secret| secret_ok(s, SNMP_PASSWORD_MIN);
            if !ok(&password) || !privacy.as_ref().is_none_or(ok) {
                return Err(invalid("SNMP passwords have at least 8 characters"));
            }
            SnmpUser {
                username: username(u)?,
                auth,
                password,
                privacy,
            }
        }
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
        Command::SetDeviceType {
            id,
            device_type: Some(DeviceType::Unknown),
        } => Ok(Command::SetDeviceType {
            id,
            device_type: None,
        }),
        Command::Alerts { from, to } | Command::Outages { from, to }
            if !range_ok(from, to, MAX_ACTIVITY_RANGE_MS) =>
        {
            Err(invalid("bad time range"))
        }
        Command::SetDataUsed { used: Some(n) } if n > MAX_DATA_USED => {
            Err(invalid("that is more data than Lanhawk can count"))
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
        Command::SetRouterCredentials(c) => {
            validate_credentials(c).map(Command::SetRouterCredentials)
        }
        Command::ApplyUpdate { path, signature }
            if path.len() > MAX_UPDATE_PATH || signature.len() > MAX_SIGNATURE =>
        {
            Err(invalid("bad update request"))
        }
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
                ..Settings::default()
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
    fn settings_values_must_be_offered_ones() {
        let ok = |s: Settings| validate(Command::SetSettings(s)).is_ok();
        let d = Settings::default;
        assert!(ok(d()));
        assert!(!ok(Settings {
            scan_interval_secs: 1,
            ..d()
        }));
        assert!(!ok(Settings {
            raw_keep_days: 0,
            ..d()
        }));
        assert!(!ok(Settings {
            hourly_keep_days: 7,
            ..d()
        }));
    }

    #[test]
    fn data_plan_rules() {
        let ok = |gb: Option<u32>, day: u8| {
            validate(Command::SetSettings(Settings {
                data_limit_gb: gb,
                data_cycle_day: day,
                ..Settings::default()
            }))
            .is_ok()
        };
        assert!(ok(None, 1) && ok(Some(1), 31) && ok(Some(100_000), 15));
        assert!(!ok(Some(0), 1) && !ok(Some(100_001), 1));
        assert!(!ok(Some(10), 0) && !ok(Some(10), 32));
        let used = |n| validate(Command::SetDataUsed { used: n }).is_ok();
        assert!(used(None) && used(Some(0)) && used(Some(MAX_DATA_USED)));
        assert!(!used(Some(MAX_DATA_USED + 1)));
    }

    #[test]
    fn activity_range_rules() {
        for days in [(5, 1), (0, 401)] {
            let (from, to) = (Timestamp(days.0 * DAY_MS), Timestamp(days.1 * DAY_MS));
            assert!(validate(Command::Alerts { from, to }).is_err());
            assert!(validate(Command::Outages { from, to }).is_err());
        }
        let (from, to) = (Timestamp(0), Timestamp(400 * DAY_MS));
        assert!(validate(Command::Alerts { from, to }).is_ok());
        assert!(validate(Command::Outages { from, to }).is_ok());
    }

    #[test]
    fn unknown_type_means_automatic() {
        let set = |device_type| {
            validate(Command::SetDeviceType {
                id: DeviceId(1),
                device_type,
            })
        };
        assert_eq!(set(Some(DeviceType::Unknown)), set(None));
        assert_ne!(set(Some(DeviceType::Tv)), set(None));
    }

    #[test]
    fn web_and_api_logins_rules() {
        let set = |c| validate(Command::SetRouterCredentials(c)).is_ok();
        let pass = |p: &str| Secret(p.into());
        let mikrotik = |port, p: &str| {
            set(RouterCredentials::Mikrotik {
                username: "admin".into(),
                password: pass(p),
                port,
                tls: false,
            })
        };
        // RouterOS ships with an empty admin password.
        assert!(mikrotik(8728, ""));
        assert!(!mikrotik(0, "x"));
        for (user, p, zte, fritzbox) in [
            ("admin", "x", true, true),
            ("admin", "", false, false),
            // Only a FRITZ!Box can ask for a password alone.
            (" ", "x", false, true),
        ] {
            let (username, password) = (user.to_owned(), pass(p));
            assert_eq!(
                set(RouterCredentials::Zte {
                    username: username.clone(),
                    password: password.clone(),
                }),
                zte
            );
            assert_eq!(
                set(RouterCredentials::Fritzbox { username, password }),
                fritzbox
            );
        }
    }

    #[test]
    fn router_credentials_rules() {
        use lanhawk_core::SnmpAuth;
        let set = |c| validate(Command::SetRouterCredentials(c));
        let ssh = |user: &str, pass: &str, port| {
            set(RouterCredentials::SshPassword {
                username: user.into(),
                password: Secret(pass.into()),
                port,
            })
        };
        // The user name is trimmed, the password is not.
        assert_eq!(
            ssh(" root ", " p w ", 22),
            Ok(Command::SetRouterCredentials(
                RouterCredentials::SshPassword {
                    username: "root".into(),
                    password: Secret(" p w ".into()),
                    port: 22,
                }
            ))
        );
        assert!(ssh("root", "", 22).is_ok());
        let name = "n".repeat(65);
        assert!(ssh(&name[1..], "p", 22).is_ok());
        let long = "x".repeat(257);
        for (user, pass, port) in [
            ("", "p", 22),
            ("a\nb", "p", 22),
            (name.as_str(), "p", 22),
            ("root", "p", 0),
            ("root", long.as_str(), 22),
            ("root", "a\0b", 22),
        ] {
            assert!(ssh(user, pass, port).is_err(), "{user:?} {port}");
        }
        assert!(
            set(RouterCredentials::SnmpCommunity {
                community: Secret("".into())
            })
            .is_err()
        );
        let v3 = |pass: &str, privacy: Option<&str>| {
            set(RouterCredentials::SnmpUser {
                username: "u".into(),
                auth: SnmpAuth::Sha1,
                password: Secret(pass.into()),
                privacy: privacy.map(|p| Secret(p.into())),
            })
        };
        assert!(v3("12345678", None).is_ok());
        assert!(v3("1234567", None).is_err());
        assert!(v3("12345678", Some("short")).is_err());
    }

    #[test]
    fn update_text_limits() {
        for (path, signature, ok) in [(1024, 4096, true), (1025, 4096, false), (1024, 4097, false)]
        {
            let update = Command::ApplyUpdate {
                path: "p".repeat(path),
                signature: "s".repeat(signature),
            };
            assert_eq!(validate(update).is_ok(), ok, "{path} {signature}");
        }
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
