//! What the app and the helper must agree on about updates.

use std::fmt;
use std::str::FromStr;

/// The owner's public key, as `tauri signer generate` writes it. Empty until
/// the owner adds one (docs/release.md); updates stay off until then.
pub const UPDATE_KEY: &str = include_str!("../update-key.pub");

/// The installer is a few MB; this bounds the download and the helper's memory.
pub const INSTALLER_MAX: u64 = 200 * 1024 * 1024;

pub fn updates_enabled() -> bool {
    !UPDATE_KEY.trim().is_empty()
}

/// A release version: `major.minor.patch`, numbers only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// The version of this build. App and helper always ship together.
    pub fn current() -> Version {
        env!("CARGO_PKG_VERSION")
            .parse()
            .expect("the workspace version is major.minor.patch")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not a version number")]
pub struct BadVersion;

impl FromStr for Version {
    type Err = BadVersion;

    fn from_str(s: &str) -> Result<Version, BadVersion> {
        let mut parts = s.split('.').map(|p| {
            // `parse` alone would accept "+1".
            if p.bytes().all(|b| b.is_ascii_digit()) {
                p.parse::<u32>().map_err(|_| BadVersion)
            } else {
                Err(BadVersion)
            }
        });
        let mut next = || parts.next().ok_or(BadVersion)?;
        let v = Version(next()?, next()?, next()?);
        if parts.next().is_some() {
            return Err(BadVersion);
        }
        Ok(v)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        let v = |s: &str| s.parse::<Version>().unwrap();
        assert!(v("0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert_eq!(v("1.2.3").to_string(), "1.2.3");
        assert!(Version::current() >= v("0.1.0"));
    }

    #[test]
    fn malformed_versions_refused() {
        for s in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "+1.2.3",
            "1..3",
            "1.2.3-beta",
            " 1.2.3",
            "4294967296.0.0",
        ] {
            assert_eq!(s.parse::<Version>(), Err(BadVersion), "{s:?}");
        }
    }
}
