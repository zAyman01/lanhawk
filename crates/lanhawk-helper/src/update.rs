//! Installs signed updates (spec 3.4). The app downloads; this side trusts
//! nothing it is given but bytes signed with the embedded key.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use lanhawk_core::{INSTALLER_MAX, UPDATE_KEY, Version};
use lanhawk_ipc::IpcError;
use lanhawk_ipc::win::token_sid;
use minisign_verify::{PublicKey, Signature};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SERVER_HANDLE, WTS_SESSION_INFOW, WTSActive, WTSEnumerateSessionsW, WTSFreeMemory,
    WTSQueryUserToken,
};
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, OpenProcess, PROCESS_INFORMATION,
    PROCESS_SYNCHRONIZE, STARTUPINFOW, WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// Inside the data directory, so only SYSTEM and Administrators can write it.
const DIR: &str = "updates";
/// Says the app was running when the update started.
const RELAUNCH: &str = "relaunch";
const APP_EXE: &str = "lanhawk-app.exe";
const UPDATE_FAILED_ARG: &str = "--update-failed";
/// Maximum time to wait for the app process to exit cleanly before spawning NSIS.
const CLIENT_EXIT_WAIT: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    #[error("this build has no update key")]
    NoKey,
    #[error("the update's signature is not valid")]
    BadSignature,
    #[error("the signature does not name a version")]
    Unnamed,
    #[error("version {0} is not newer than the installed one")]
    NotNewer(Version),
}

/// Checks `installer` against `signature` and returns the version it is. Both
/// key and signature are in Tauri's form: base64 of the minisign file.
fn verify(
    installer: &[u8],
    signature: &str,
    key: &str,
    current: Version,
) -> Result<Version, UpdateError> {
    if key.trim().is_empty() {
        return Err(UpdateError::NoKey);
    }
    let key = decode(key)
        .and_then(|k| PublicKey::decode(&k).ok())
        .ok_or(UpdateError::NoKey)?;
    let signature = decode(signature)
        .and_then(|s| Signature::decode(&s).ok())
        .ok_or(UpdateError::BadSignature)?;
    key.verify(installer, &signature, false)
        .map_err(|_| UpdateError::BadSignature)?;
    // The comment is signed too, unlike the manifest: an old installer cannot
    // be passed off as a new version.
    let version = signed_version(signature.trusted_comment()).ok_or(UpdateError::Unnamed)?;
    if version <= current {
        return Err(UpdateError::NotNewer(version));
    }
    Ok(version)
}

fn decode(b64: &str) -> Option<String> {
    String::from_utf8(STANDARD.decode(b64.trim()).ok()?).ok()
}

/// From `timestamp:…\tfile:Lanhawk_<version>_x64-setup.exe`.
fn signed_version(comment: &str) -> Option<Version> {
    comment
        .split('\t')
        .find_map(|f| f.strip_prefix("file:"))?
        .strip_prefix("Lanhawk_")?
        .strip_suffix("_x64-setup.exe")?
        .parse()
        .ok()
}

/// Reads the file the app downloaded. Local drives only: opening a network
/// path would send this computer's credentials to whoever serves it.
fn read_installer(path: &Path) -> io::Result<Vec<u8>> {
    let local = matches!(
        path.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    );
    if !local || !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a local path",
        ));
    }
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > INSTALLER_MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not an installer",
        ));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(INSTALLER_MAX).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[derive(Debug)]
pub struct Updater {
    dir: PathBuf,
    user_sid: String,
    installing: Arc<AtomicBool>,
}

impl Updater {
    pub fn new(data_dir: &Path, user_sid: String) -> Updater {
        Updater {
            dir: data_dir.join(DIR),
            user_sid,
            installing: Arc::default(),
        }
    }

    /// Verifies the installer at `path`, stages it, and launches it after the
    /// connecting app exits cleanly.
    pub fn apply(
        &self,
        path: &str,
        signature: &str,
        client_pid: Option<u32>,
    ) -> Result<(), IpcError> {
        if self.installing.swap(true, Ordering::SeqCst) {
            return Err(IpcError::Invalid("an update is already running".into()));
        }
        let result = self.start(Path::new(path), signature, client_pid);
        if result.is_err() {
            self.installing.store(false, Ordering::SeqCst);
        }
        result
    }

    fn start(&self, path: &Path, signature: &str, client_pid: Option<u32>) -> Result<(), IpcError> {
        let invalid = |e: String| {
            tracing::warn!(error = %e, "update refused");
            IpcError::Invalid(e)
        };
        let bytes = read_installer(path).map_err(|e| invalid(e.to_string()))?;
        let version = verify(&bytes, signature, UPDATE_KEY, Version::current())
            .map_err(|e| invalid(e.to_string()))?;
        self.run(&bytes, version, client_pid).map_err(|e| {
            tracing::error!(error = %e, "could not start the installer");
            IpcError::Internal
        })
    }

    fn run(&self, bytes: &[u8], version: Version, client_pid: Option<u32>) -> io::Result<()> {
        // What was verified is what runs: the bytes go from memory into a
        // folder the user cannot write to.
        let _ = fs::remove_dir_all(&self.dir);
        fs::create_dir_all(&self.dir)?;
        let exe = self.dir.join(format!("Lanhawk_{version}_x64-setup.exe"));
        fs::write(&exe, bytes)?;
        let marker = self.dir.join(RELAUNCH);
        fs::write(&marker, [])?;
        let installing = self.installing.clone();
        let user_sid = self.user_sid.clone();
        tracing::info!(%version, ?client_pid, "staged update; waiting for app exit");
        std::thread::spawn(move || {
            if let Some(pid) = client_pid {
                wait_for_pid(pid, CLIENT_EXIT_WAIT);
            }
            let status = std::process::Command::new(&exe)
                .args(["/S", "/UPDATE"])
                .spawn()
                .and_then(|mut child| child.wait());
            // Only an installer that failed early leaves this process alive.
            tracing::error!(?status, "installer ended without replacing the helper");
            let _ = fs::remove_file(marker);
            installing.store(false, Ordering::SeqCst);
            if let Err(e) = relaunch(&user_sid, Some(UPDATE_FAILED_ARG)) {
                tracing::warn!(error = %e, "could not reopen the app after failed update");
            }
        });
        Ok(())
    }
}

/// Waits up to `timeout` for `pid` to exit before NSIS touches app files.
fn wait_for_pid(pid: u32, timeout: Duration) {
    // SAFETY: `OpenProcess` returns an owned handle on success, wrapped in
    // `OwnedHandle` so it is always closed after `WaitForSingleObject`.
    unsafe {
        let Ok(raw) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            return;
        };
        let proc_handle = OwnedHandle::from_raw_handle(raw.0);
        let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
        let _ = WaitForSingleObject(HANDLE(proc_handle.as_raw_handle()), ms);
    }
}

/// Run by the service at start: after an update, reopens the app the
/// installer closed, and removes the installer.
pub fn finish(data_dir: &Path, user_sid: &str) {
    let dir = data_dir.join(DIR);
    // Removing the marker first means a crash here cannot loop.
    if fs::remove_file(dir.join(RELAUNCH)).is_ok() {
        match relaunch(user_sid, None) {
            Ok(()) => tracing::info!("app reopened after update"),
            Err(e) => tracing::warn!(error = %e, "could not reopen the app"),
        }
    }
    // The installer may still be running; the next start gets it then.
    let _ = fs::remove_dir_all(dir);
}

/// Returns the SID of the first active non-SYSTEM signed-in user session.
pub fn active_user_sid() -> io::Result<String> {
    active_sessions()?
        .into_iter()
        .filter_map(user_token)
        .filter_map(|t| token_sid(&t).ok())
        .find(|sid| sid != "S-1-5-18")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no signed-in user found"))
}

/// Starts the app in the session where `user_sid` is signed in.
fn relaunch(user_sid: &str, arg: Option<&str>) -> io::Result<()> {
    let exe = std::env::current_exe()?.with_file_name(APP_EXE);
    let token = active_sessions()?
        .into_iter()
        .filter_map(user_token)
        .find(|t| token_sid(t).is_ok_and(|sid| sid == user_sid))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the user is not signed in"))?;
    start_as(&token, &exe, arg)
}

fn active_sessions() -> io::Result<Vec<u32>> {
    let mut list: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: on success `list` holds `count` entries until WTSFreeMemory.
    unsafe {
        WTSEnumerateSessionsW(Some(WTS_CURRENT_SERVER_HANDLE), 0, 1, &mut list, &mut count)
            .map_err(io::Error::other)?;
        let ids = std::slice::from_raw_parts(list, count as usize)
            .iter()
            .filter(|s| s.State == WTSActive)
            .map(|s| s.SessionId)
            .collect();
        WTSFreeMemory(list.cast());
        Ok(ids)
    }
}

fn user_token(session: u32) -> Option<OwnedHandle> {
    let mut token = HANDLE::default();
    // SAFETY: on success `token` is a new handle that is ours to close.
    unsafe {
        WTSQueryUserToken(session, &mut token).ok()?;
        Some(OwnedHandle::from_raw_handle(token.0))
    }
}

fn start_as(token: &OwnedHandle, exe: &Path, arg: Option<&str>) -> io::Result<()> {
    let app = HSTRING::from(exe.as_os_str());
    let mut cmd_line = arg.map(|flag| {
        format!("\"{}\" {flag}\0", exe.display())
            .encode_utf16()
            .collect::<Vec<u16>>()
    });
    let folder = exe
        .parent()
        .map(|p| HSTRING::from(p.as_os_str()))
        .unwrap_or_default();
    let mut desktop: Vec<u16> = "winsta0\\default\0".encode_utf16().collect();
    let token = HANDLE(token.as_raw_handle());
    let mut env = std::ptr::null_mut();
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: every pointer outlives the calls. `env` is freed after use, and
    // the two handles in `info` are owned only when the call succeeded.
    unsafe {
        CreateEnvironmentBlock(&mut env, Some(token), false).map_err(io::Error::other)?;
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop.as_mut_ptr()),
            ..Default::default()
        };
        let started = CreateProcessAsUserW(
            Some(token),
            &app,
            cmd_line.as_mut().map(|v| PWSTR(v.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_UNICODE_ENVIRONMENT,
            Some(env),
            PCWSTR(folder.as_ptr()),
            &startup,
            &mut info,
        );
        let _ = DestroyEnvironmentBlock(env);
        started.map_err(io::Error::other)?;
        drop(OwnedHandle::from_raw_handle(info.hProcess.0));
        drop(OwnedHandle::from_raw_handle(info.hThread.0));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Signed with a throwaway key made for these tests; its private half was
    // never kept.
    const KEY: &str = include_str!("../tests/fixtures/update/key.pub");
    const OTHER_KEY: &str = include_str!("../tests/fixtures/update/other-key.pub");
    const INSTALLER: &[u8] = include_bytes!("../tests/fixtures/update/installer.bin");
    const SIG: &str = include_str!("../tests/fixtures/update/installer.sig");
    /// A valid signature whose file name is not a release installer.
    const UNNAMED_SIG: &str = include_str!("../tests/fixtures/update/unnamed.sig");
    const OLD: Version = Version(0, 1, 0);

    #[test]
    fn good_signature_accepted() {
        assert_eq!(verify(INSTALLER, SIG, KEY, OLD), Ok(Version(9, 9, 9)));
    }

    #[test]
    fn tampered_installer_refused() {
        let mut bytes = INSTALLER.to_vec();
        bytes[0] ^= 1;
        assert_eq!(
            verify(&bytes, SIG, KEY, OLD),
            Err(UpdateError::BadSignature)
        );
        assert_eq!(verify(&[], SIG, KEY, OLD), Err(UpdateError::BadSignature));
    }

    #[test]
    fn relabelled_signature_refused() {
        let text = decode(SIG).unwrap().replace("_9.9.9_", "_99.9.9_");
        assert_eq!(
            verify(INSTALLER, &STANDARD.encode(text), KEY, OLD),
            Err(UpdateError::BadSignature)
        );
    }

    #[test]
    fn older_version_refused() {
        for current in [Version(9, 9, 9), Version(10, 0, 0)] {
            assert_eq!(
                verify(INSTALLER, SIG, KEY, current),
                Err(UpdateError::NotNewer(Version(9, 9, 9)))
            );
        }
    }

    #[test]
    fn wrong_key_refused() {
        assert_eq!(
            verify(INSTALLER, SIG, OTHER_KEY, OLD),
            Err(UpdateError::BadSignature)
        );
    }

    #[test]
    fn no_key_refuses() {
        for key in ["", "\n", "not a key"] {
            assert_eq!(verify(INSTALLER, SIG, key, OLD), Err(UpdateError::NoKey));
        }
    }

    #[test]
    fn unnamed_and_garbage_signatures_refused() {
        assert_eq!(
            verify(INSTALLER, UNNAMED_SIG, KEY, OLD),
            Err(UpdateError::Unnamed)
        );
        for sig in ["", "AAAA", "%%%"] {
            assert_eq!(
                verify(INSTALLER, sig, KEY, OLD),
                Err(UpdateError::BadSignature)
            );
        }
    }

    #[test]
    fn only_local_files_are_read() {
        for p in [
            r"\\server\share\Lanhawk.exe",
            r"\\?\UNC\server\share\x.exe",
            r"\\.\pipe\lanhawk",
            "relative.exe",
            r"C:relative.exe",
            "",
        ] {
            let e = read_installer(Path::new(p)).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{p}");
        }
        let dir = tempfile::tempdir().unwrap();
        assert!(read_installer(dir.path()).is_err());
        let file = dir.path().join("x.exe");
        fs::write(&file, b"abc").unwrap();
        assert_eq!(read_installer(&file).unwrap(), b"abc");
    }

    #[test]
    fn refused_update_can_be_retried() {
        let dir = tempfile::tempdir().unwrap();
        let u = Updater::new(dir.path(), "S-1-5-21-0".into());
        for _ in 0..2 {
            assert!(matches!(
                u.apply(r"C:\does\not\exist.exe", SIG, None),
                Err(IpcError::Invalid(m)) if m != "an update is already running"
            ));
        }
        assert!(!dir.path().join(DIR).exists());
    }

    #[test]
    fn embedded_update_key_is_valid_when_present() {
        if lanhawk_core::updates_enabled() {
            let text = decode(UPDATE_KEY).expect("update-key.pub must be base64 UTF-8");
            PublicKey::decode(&text).expect("update-key.pub must be a valid minisign public key");
        }
    }

    #[test]
    fn finish_clears_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(DIR)).unwrap();
        fs::write(dir.path().join(DIR).join("old.exe"), b"x").unwrap();
        finish(dir.path(), "S-1-5-21-0");
        assert!(!dir.path().join(DIR).exists());
    }
}
