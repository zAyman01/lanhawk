//! Data directory, its ACL, and the helper's config file.

use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

const CONFIG_FILE: &str = "helper.json";

/// Who may talk to the helper over the pipe (spec 3.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperConfig {
    pub allowed_user_sid: String,
}

impl HelperConfig {
    pub fn load(dir: &Path) -> io::Result<HelperConfig> {
        let text = std::fs::read_to_string(dir.join(CONFIG_FILE))?;
        serde_json::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        std::fs::write(dir.join(CONFIG_FILE), text)
    }
}

/// The user allowed on the pipe: an explicit `--user-sid` (from the app's
/// Repair, which knows who it runs as) wins; else keep the recorded user, so
/// an upgrade elevated with another admin's credentials does not lock them
/// out; else the caller.
pub fn choose_allowed_sid(
    explicit: Option<String>,
    existing: Option<HelperConfig>,
    caller: impl FnOnce() -> io::Result<String>,
) -> io::Result<String> {
    let sid = match (explicit, existing) {
        (Some(sid), _) => sid,
        (None, Some(cfg)) => cfg.allowed_user_sid,
        (None, None) => caller()?,
    };
    // Shape check here; `bind` fully parses it. Keeps SDDL syntax out, and
    // rejects SYSTEM because `bind` requires a non-SYSTEM user SID.
    let well_formed = sid != "S-1-5-18"
        && sid.starts_with("S-1-")
        && sid[4..]
            .split('-')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    if !well_formed {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid user SID",
        ));
    }
    Ok(sid)
}

/// `%ProgramData%\Lanhawk` for the service; `--data-dir` or
/// `%LOCALAPPDATA%\Lanhawk-dev` in console mode.
pub fn data_dir(console: Option<Option<PathBuf>>) -> PathBuf {
    let env_dir = |var: &str, fallback: &str| {
        std::env::var_os(var)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(fallback))
    };
    match console {
        None => env_dir("ProgramData", r"C:\ProgramData").join("Lanhawk"),
        Some(Some(dir)) => dir,
        Some(None) => env_dir("LOCALAPPDATA", ".").join("Lanhawk-dev"),
    }
}

/// True when `dir` is a real directory owned by SYSTEM or Administrators.
/// Anything else may have been planted by a standard user (anyone can create
/// folders in `%ProgramData%` and owns what they create).
#[cfg(windows)]
pub fn dir_is_trusted(dir: &Path) -> io::Result<bool> {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows::Win32::Security::{
        IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
        WinBuiltinAdministratorsSid, WinLocalSystemSid,
    };
    use windows::core::HSTRING;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Ok(false);
    }
    let mut owner = PSID::default();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `owner` points into `sd`, which the call LocalAllocs; `sd` is
    // freed below after the last use of `owner`.
    unsafe {
        let rc = GetNamedSecurityInfoW(
            &HSTRING::from(dir.as_os_str()),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            &mut sd,
        );
        if rc.is_err() {
            return Err(io::Error::from_raw_os_error(rc.0 as i32));
        }
        let trusted = IsWellKnownSid(owner, WinLocalSystemSid).as_bool()
            || IsWellKnownSid(owner, WinBuiltinAdministratorsSid).as_bool();
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        Ok(trusted)
    }
}

/// Makes `dir` a folder owned by Administrators that only SYSTEM and
/// Administrators can touch. A pre-existing folder that is a reparse point or
/// has another owner is moved aside first: its owner could re-grant
/// themselves access, or plant links that make the service write elsewhere.
/// Service mode only; must run before anything is written there.
#[cfg(windows)]
pub fn secure_data_dir(dir: &Path) -> io::Result<()> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
        SetNamedSecurityInfoW,
    };
    use windows::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetSecurityDescriptorOwner,
        OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
        PSID,
    };
    use windows::core::HSTRING;

    if std::fs::symlink_metadata(dir).is_ok() && !dir_is_trusted(dir)? {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let aside = dir.with_extension(format!("untrusted-{secs}"));
        tracing::warn!(from = %dir.display(), to = %aside.display(), "moving untrusted data dir aside");
        std::fs::rename(dir, &aside)?;
    }
    std::fs::create_dir_all(dir)?;
    let sddl = HSTRING::from("O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `sd` receives a LocalAlloc'd descriptor that is freed below; the
    // owner and DACL pointers borrowed from it are only used before that.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&sddl, SDDL_REVISION_1, &mut sd, None)
            .map_err(io::Error::other)?;
        let mut present = false.into();
        let mut defaulted = false.into();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut owner = PSID::default();
        let r = GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted)
            .and_then(|()| GetSecurityDescriptorOwner(sd, &mut owner, &mut defaulted))
            .map_err(io::Error::other)
            .and_then(|()| {
                let rc = SetNamedSecurityInfoW(
                    &HSTRING::from(dir.as_os_str()),
                    SE_FILE_OBJECT,
                    OWNER_SECURITY_INFORMATION
                        | DACL_SECURITY_INFORMATION
                        | PROTECTED_DACL_SECURITY_INFORMATION,
                    Some(owner),
                    None,
                    Some(dacl),
                    None,
                );
                if rc.is_ok() {
                    Ok(())
                } else {
                    Err(io::Error::from_raw_os_error(rc.0 as i32))
                }
            });
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip() {
        let dir = std::env::temp_dir().join(format!("lanhawk-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let c = HelperConfig {
            allowed_user_sid: "S-1-5-21-1-2-3-1000".into(),
        };
        c.save(&dir).unwrap();
        assert_eq!(HelperConfig::load(&dir).unwrap(), c);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn program_data_is_trusted() {
        let pd = std::env::var_os("ProgramData").unwrap();
        assert!(dir_is_trusted(Path::new(&pd)).unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn junction_is_untrusted() {
        let base = std::env::temp_dir().join(format!("lanhawk-junc-{}", std::process::id()));
        let target = base.join("target");
        let link = base.join("link");
        std::fs::create_dir_all(&target).unwrap();
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "mklink /J failed");
        assert!(!dir_is_trusted(&link).unwrap());
        std::fs::remove_dir(&link).unwrap();
        std::fs::remove_dir_all(&base).unwrap();
    }

    const A: &str = "S-1-5-21-1-2-3-1001";
    const B: &str = "S-1-5-21-1-2-3-1002";

    #[test]
    fn explicit_user_sid_wins() {
        let existing = Some(HelperConfig {
            allowed_user_sid: A.into(),
        });
        assert_eq!(
            choose_allowed_sid(Some(B.into()), existing, || Ok(A.into())).unwrap(),
            B
        );
    }

    #[test]
    fn install_keeps_existing_sid() {
        // An upgrade elevated by another admin must not replace the user.
        let existing = Some(HelperConfig {
            allowed_user_sid: A.into(),
        });
        assert_eq!(
            choose_allowed_sid(None, existing, || Ok(B.into())).unwrap(),
            A
        );
    }

    #[test]
    fn first_install_uses_caller() {
        assert_eq!(choose_allowed_sid(None, None, || Ok(B.into())).unwrap(), B);
    }

    #[test]
    fn invalid_user_sid_rejected() {
        for bad in ["S-1-5-18;D:(A;;GA;;;WD)", "S-1-5-18"] {
            assert!(
                choose_allowed_sid(Some(bad.into()), None, || Ok(B.into())).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn console_data_dir_override() {
        assert_eq!(data_dir(Some(Some("X:/d".into()))), PathBuf::from("X:/d"));
        assert!(data_dir(None).ends_with("Lanhawk"));
        assert!(data_dir(Some(None)).ends_with("Lanhawk-dev"));
    }
}
