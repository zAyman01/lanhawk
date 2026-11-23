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

/// Restricts the folder (and everything created in it) to SYSTEM and
/// Administrators. Service mode only.
#[cfg(windows)]
pub fn secure_data_dir(dir: &Path) -> io::Result<()> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
        SetNamedSecurityInfoW,
    };
    use windows::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    };
    use windows::core::HSTRING;

    std::fs::create_dir_all(dir)?;
    let sddl = HSTRING::from("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `sd` receives a LocalAlloc'd descriptor that is freed below; the
    // DACL pointer borrowed from it is only used before that.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&sddl, SDDL_REVISION_1, &mut sd, None)
            .map_err(io::Error::other)?;
        let mut present = false.into();
        let mut defaulted = false.into();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let r = GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted)
            .map_err(io::Error::other)
            .and_then(|()| {
                let rc = SetNamedSecurityInfoW(
                    &HSTRING::from(dir.as_os_str()),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    None,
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

    #[test]
    fn console_data_dir_override() {
        assert_eq!(data_dir(Some(Some("X:/d".into()))), PathBuf::from("X:/d"));
        assert!(data_dir(None).ends_with("Lanhawk"));
        assert!(data_dir(Some(None)).ends_with("Lanhawk-dev"));
    }
}
