//! Router logins, encrypted with DPAPI in `<data>\secrets\router.bin`. They
//! never enter the database, logs, events or IPC replies.

use lanhawk_core::{Mac, RouterCredentials, Secret};
use lanhawk_router::Login;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

const DIR: &str = "secrets";
const FILE: &str = "router.bin";

/// An SSH key pair made by Lanhawk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyPair {
    pub private: Secret,
    /// `authorized_keys` line.
    pub public: String,
}

/// What is saved for one router.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub credentials: Option<RouterCredentials>,
    pub key: Option<KeyPair>,
    /// Fingerprint of the router's SSH host key or TLS key, pinned at the
    /// first login.
    pub host_key: Option<String>,
}

impl Entry {
    pub fn login(&self) -> Option<Login> {
        Some(Login {
            credentials: self.credentials.clone()?,
            ssh_key: self.key.as_ref().map(|k| k.private.clone()),
            host_key: self.host_key.clone(),
        })
    }
}

/// Logins by gateway MAC, so another network's router never gets this one's.
#[derive(Debug)]
pub struct Secrets {
    path: PathBuf,
    routers: HashMap<String, Entry>,
}

impl Secrets {
    /// Reads the file; an unreadable one counts as empty (logged).
    pub fn load(data_dir: &Path) -> Secrets {
        let path = data_dir.join(DIR).join(FILE);
        let routers = match read(&path) {
            Ok(r) => r,
            Err(e) if e.kind() == io::ErrorKind::NotFound => HashMap::new(),
            Err(e) => {
                tracing::error!(error = %e, "saved router logins are unreadable; enter them again");
                HashMap::new()
            }
        };
        Secrets { path, routers }
    }

    pub fn get(&self, router: Mac) -> Entry {
        self.routers
            .get(&router.to_string())
            .cloned()
            .unwrap_or_default()
    }

    /// Changes one router's entry and saves the file; memory changes only
    /// when the save worked. An empty entry is removed.
    pub fn update(&mut self, router: Mac, change: impl FnOnce(&mut Entry)) -> io::Result<()> {
        let mut entry = self.get(router);
        change(&mut entry);
        let mut routers = self.routers.clone();
        if entry == Entry::default() {
            routers.remove(&router.to_string());
        } else {
            routers.insert(router.to_string(), entry);
        }
        write(&self.path, &routers)?;
        self.routers = routers;
        Ok(())
    }
}

fn read(path: &Path) -> io::Result<HashMap<String, Entry>> {
    let plain = dpapi::unprotect(&std::fs::read(path)?)?;
    serde_json::from_slice(&plain).map_err(io::Error::other)
}

fn write(path: &Path, routers: &HashMap<String, Entry>) -> io::Result<()> {
    let sealed = dpapi::protect(&serde_json::to_vec(routers).map_err(io::Error::other)?)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Replaced in one step: a crash leaves the old file or the new one.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, sealed)?;
    std::fs::rename(&tmp, path)
}

#[cfg(windows)]
mod dpapi {
    use std::io;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use windows::core::PCWSTR;

    fn blob(data: &[u8]) -> io::Result<CRYPT_INTEGER_BLOB> {
        Ok(CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(data.len()).map_err(io::Error::other)?,
            // DPAPI only reads its input blob.
            pbData: data.as_ptr().cast_mut(),
        })
    }

    /// Copies a blob DPAPI allocated and frees it.
    fn take(b: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY: on success DPAPI returns `cbData` readable bytes at
        // `pbData`, allocated with LocalAlloc and owned by us.
        unsafe {
            let out = std::slice::from_raw_parts(b.pbData, b.cbData as usize).to_vec();
            let _ = LocalFree(Some(HLOCAL(b.pbData.cast())));
            out
        }
    }

    /// Encrypts for the account the helper runs as.
    pub fn protect(plain: &[u8]) -> io::Result<Vec<u8>> {
        let input = blob(plain)?;
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` points at `plain`, which outlives the call.
        unsafe {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )?;
        }
        Ok(take(out))
    }

    pub fn unprotect(sealed: &[u8]) -> io::Result<Vec<u8>> {
        let input = blob(sealed)?;
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` points at `sealed`, which outlives the call.
        unsafe {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )?;
        }
        Ok(take(out))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    const HOME: Mac = Mac([2, 0, 0, 0, 0, 1]);
    const CAFE: Mac = Mac([2, 0, 0, 0, 0, 2]);

    fn login() -> RouterCredentials {
        RouterCredentials::SshPassword {
            username: "root".into(),
            password: Secret("test-only".into()),
            port: 22,
        }
    }

    #[test]
    fn secrets_roundtrip_encrypted() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Secrets::load(dir.path());
        assert_eq!(s.get(HOME), Entry::default());
        s.update(HOME, |e| e.credentials = Some(login())).unwrap();
        s.update(HOME, |e| e.host_key = Some("SHA256:x".into()))
            .unwrap();
        let raw = std::fs::read(dir.path().join(DIR).join(FILE)).unwrap();
        assert!(!raw.windows(9).any(|w| w == b"test-only"));
        let again = Secrets::load(dir.path());
        let l = again.get(HOME).login().unwrap();
        assert_eq!(l.credentials, login());
        assert_eq!(l.host_key.as_deref(), Some("SHA256:x"));
        // Bound to one router.
        assert_eq!(again.get(CAFE).login(), None);
    }

    #[test]
    fn emptied_entry_is_removed_and_garbage_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Secrets::load(dir.path());
        s.update(HOME, |e| e.credentials = Some(login())).unwrap();
        s.update(HOME, |e| *e = Entry::default()).unwrap();
        assert!(Secrets::load(dir.path()).routers.is_empty());
        std::fs::write(dir.path().join(DIR).join(FILE), b"garbage").unwrap();
        assert!(Secrets::load(dir.path()).routers.is_empty());
    }
}
