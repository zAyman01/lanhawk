//! Input validation at the IPC boundary. Returns the normalized command.

use crate::{Command, IpcError};

pub const MAX_LABEL_CHARS: usize = 64;
const MAX_PRESENCE_RANGE_MS: i64 = 400 * 86_400_000;
const MAX_ALERT_IDS: usize = 1000;

fn invalid(msg: &str) -> IpcError {
    IpcError::Invalid(msg.to_owned())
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
        other => Ok(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::{DeviceId, Timestamp};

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
    fn mark_shown_limit() {
        assert!(validate(Command::MarkAlertsShown { ids: vec![1; 1000] }).is_ok());
        assert!(matches!(
            validate(Command::MarkAlertsShown { ids: vec![1; 1001] }),
            Err(IpcError::Invalid(_))
        ));
    }
}
