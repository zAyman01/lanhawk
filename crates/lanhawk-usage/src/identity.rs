//! Which app a process is: key, display name and path.

use lanhawk_core::{APP_NAME_MAX, APP_PATH_MAX};

/// `key` identifies the app across processes and restarts.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AppIdentity {
    pub key: String,
    pub name: String,
    pub path: Option<String>,
}

impl AppIdentity {
    /// PID 4: kernel traffic (SMB, ...).
    pub fn system() -> Self {
        AppIdentity {
            key: "system".into(),
            name: "System".into(),
            path: None,
        }
    }

    /// A process that exited before it could be named, or that cannot be opened.
    pub fn unknown() -> Self {
        AppIdentity {
            key: "unknown".into(),
            name: "Unknown".into(),
            path: None,
        }
    }
}

fn truncate(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Key = lowercased path; name = the file description, else the file stem.
pub fn exe_identity(path: &str, description: Option<&str>) -> AppIdentity {
    let path = truncate(path, APP_PATH_MAX);
    let name = match description.map(str::trim) {
        Some(d) if !d.is_empty() => d,
        _ => {
            let f = file_name(&path);
            f.rsplit_once('.').map_or(f, |(stem, _)| stem)
        }
    };
    AppIdentity {
        key: path.to_lowercase(),
        name: truncate(name, APP_NAME_MAX),
        path: Some(path),
    }
}

pub fn is_svchost(path: &str) -> bool {
    file_name(path).eq_ignore_ascii_case("svchost.exe")
}

/// A shared service host, named by the services it runs:
/// `(service_name, display_name)` pairs.
pub fn svchost_identity(path: &str, services: &[(String, String)]) -> AppIdentity {
    let base = exe_identity(path, None);
    if services.is_empty() {
        return base;
    }
    let mut sorted: Vec<&(String, String)> = services.iter().collect();
    sorted.sort_by_key(|(name, _)| name.to_lowercase());
    let names: Vec<&str> = sorted.iter().map(|(n, _)| n.as_str()).collect();
    let displays: Vec<&str> = sorted.iter().map(|(_, d)| d.as_str()).collect();
    AppIdentity {
        key: format!("{}|{}", base.key, names.join(",")),
        name: truncate(
            &format!("Service Host: {}", displays.join(", ")),
            APP_NAME_MAX,
        ),
        path: base.path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_identity_names() {
        let a = exe_identity(r"C:\Program Files\Foo\Foo.EXE", Some(" Foo Browser "));
        assert_eq!(a.key, r"c:\program files\foo\foo.exe");
        assert_eq!(a.name, "Foo Browser");
        assert_eq!(a.path.as_deref(), Some(r"C:\Program Files\Foo\Foo.EXE"));
        let b = exe_identity(r"C:\Program Files\Foo\Foo.EXE", None);
        assert_eq!(b.name, "Foo");
        assert_eq!(exe_identity(r"C:\x\bar.exe", Some("  ")).name, "bar");
    }

    #[test]
    fn long_names_truncated() {
        let long = format!(r"C:\{}.exe", "é".repeat(600));
        let a = exe_identity(&long, Some(&"n".repeat(300)));
        assert_eq!(a.name.chars().count(), lanhawk_core::APP_NAME_MAX);
        assert_eq!(a.path.unwrap().chars().count(), lanhawk_core::APP_PATH_MAX);
    }

    #[test]
    fn svchost_key_sorted() {
        let services = [
            ("Dnscache".to_owned(), "DNS Client".to_owned()),
            ("Dhcp".to_owned(), "DHCP Client".to_owned()),
        ];
        let a = svchost_identity(r"C:\Windows\System32\svchost.exe", &services);
        assert_eq!(a.key, r"c:\windows\system32\svchost.exe|Dhcp,Dnscache");
        assert_eq!(a.name, "Service Host: DHCP Client, DNS Client");
        let none = svchost_identity(r"C:\Windows\System32\svchost.exe", &[]);
        assert_eq!(none.key, r"c:\windows\system32\svchost.exe");
    }

    #[test]
    fn svchost_detected() {
        assert!(is_svchost(r"C:\Windows\System32\SvcHost.EXE"));
        assert!(!is_svchost(r"C:\x\notsvchost.exe"));
    }

    #[test]
    fn fixed_identities() {
        assert_eq!(AppIdentity::system().key, "system");
        assert_eq!(AppIdentity::unknown().name, "Unknown");
    }
}
