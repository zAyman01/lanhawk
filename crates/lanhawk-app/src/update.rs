//! Finds and downloads updates. The helper verifies and installs them, so
//! nothing here has to be trusted (spec 3.4).

use crate::backend::{AppBackend, HelperState};
use lanhawk_core::{INSTALLER_MAX, Version, updates_enabled};
use lanhawk_ipc::{Command, Reply};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncWriteExt;
use tokio::time::{Instant, MissedTickBehavior, interval_at};

/// Payload: `UpdateStatus`.
pub const UPDATE: &str = "lanhawk://update";
/// Passed by the helper if an update ended early and reopened the old app.
pub const UPDATE_FAILED_ARG: &str = "--update-failed";

pub const RELEASE_TAG_PREFIX: &str = "https://github.com/zAyman01/lanhawk/releases/tag/v";
const DOWNLOAD_PREFIX: &str = "https://github.com/zAyman01/lanhawk/releases/download/";
const MANIFEST_URL: &str =
    "https://github.com/zAyman01/lanhawk/releases/latest/download/latest.json";
/// Tauri's name for this build's target.
const PLATFORM: &str = "windows-x86_64";
const FIRST_CHECK: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Longest pause between two pieces of a response.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Brief pause after `ApplyUpdate` succeeds so the UI paints "Installing".
const EXIT_PAINT_DELAY: Duration = Duration::from_millis(300);
const MANIFEST_MAX: usize = 64 * 1024;
const NOTES_MAX_CHARS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum UpdateState {
    /// This build has no update key.
    Off,
    /// Not checked yet.
    Idle,
    Checking,
    UpToDate,
    Available {
        version: String,
        notes: Option<String>,
    },
    /// `fraction` is 0..1, or `None` when the size is unknown.
    Downloading {
        version: String,
        fraction: Option<f64>,
    },
    Installing {
        version: String,
    },
    Failed {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdateStatus {
    pub current: String,
    pub state: UpdateState,
}

/// The release file Tauri's own updater reads, so its tools can write it.
#[derive(Debug, Deserialize)]
struct Manifest {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    platforms: HashMap<String, Download>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Download {
    url: String,
    signature: String,
}

#[derive(Debug, Clone, PartialEq)]
struct Found {
    version: Version,
    notes: Option<String>,
    download: Download,
}

/// Normalizes and caps unsigned release notes as safe plain text.
fn clean_notes(raw: Option<String>) -> Option<String> {
    let raw = raw?;
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let filtered: String = normalized
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    let trimmed = filtered.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() <= NOTES_MAX_CHARS {
        return Some(trimmed.to_owned());
    }
    let kept: String = trimmed.chars().take(NOTES_MAX_CHARS - 1).collect();
    Some(format!("{}…", kept.trim_end()))
}

/// The update a manifest offers, if it is newer than `current`.
fn newer(manifest: &[u8], current: Version) -> Result<Option<Found>, String> {
    let bad = || "The update information could not be read.".to_owned();
    let m: Manifest = serde_json::from_slice(manifest).map_err(|_| bad())?;
    let version: Version = m
        .version
        .strip_prefix('v')
        .unwrap_or(&m.version)
        .parse()
        .map_err(|_| bad())?;
    if version <= current {
        return Ok(None);
    }
    let download = m.platforms.get(PLATFORM).cloned().ok_or_else(bad)?;
    if !download.url.starts_with(DOWNLOAD_PREFIX) {
        return Err(bad());
    }
    Ok(Some(Found {
        version,
        notes: clean_notes(m.notes),
        download,
    }))
}

#[derive(Debug)]
pub struct Updates {
    state: Mutex<UpdateState>,
    found: Mutex<Option<Found>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn is_busy(s: &UpdateState) -> bool {
    matches!(
        s,
        UpdateState::Checking | UpdateState::Downloading { .. } | UpdateState::Installing { .. }
    )
}

impl Updates {
    pub fn new(update_failed: bool) -> Arc<Updates> {
        let state = if !updates_enabled() {
            UpdateState::Off
        } else if update_failed {
            UpdateState::Failed {
                reason: "The previous update did not finish. Try again or download it from GitHub."
                    .to_owned(),
            }
        } else {
            UpdateState::Idle
        };
        Arc::new(Updates {
            state: Mutex::new(state),
            found: Mutex::new(None),
        })
    }

    pub fn status(&self) -> UpdateStatus {
        UpdateStatus {
            current: Version::current().to_string(),
            state: lock(&self.state).clone(),
        }
    }

    fn set(&self, app: &AppHandle, state: UpdateState) {
        *lock(&self.state) = state;
        let _ = app.emit(UPDATE, self.status());
    }

    /// Moves to `next` unless updates are off or one is under way.
    fn begin(&self, app: &AppHandle, next: UpdateState) -> bool {
        {
            let mut s = lock(&self.state);
            if *s == UpdateState::Off || is_busy(&s) {
                return false;
            }
            *s = next;
        }
        let _ = app.emit(UPDATE, self.status());
        true
    }

    /// Checks once a day while the setting is on.
    pub async fn run(self: Arc<Self>, app: AppHandle, backend: Arc<AppBackend>) {
        if !updates_enabled() {
            return;
        }
        if let Ok(dir) = folder(&app) {
            // Left over from the update that started this version.
            let _ = tokio::fs::remove_dir_all(dir).await;
        }
        let mut tick = interval_at(Instant::now() + FIRST_CHECK, CHECK_EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            // Without the helper there is nothing that could install one.
            if let HelperState::Connected { .. } = backend.helper_state()
                && let Ok(Reply::Settings(s)) = backend.request(Command::GetSettings).await
                && s.check_updates
            {
                self.check(&app).await;
            }
        }
    }

    pub async fn check(&self, app: &AppHandle) {
        if !self.begin(app, UpdateState::Checking) {
            return;
        }
        let result = match fetch_manifest().await {
            Ok(m) => newer(&m, Version::current()),
            Err(e) => {
                tracing::warn!(error = %e, "update check failed");
                Err("Could not check for updates. Try again later.".to_owned())
            }
        };
        let state = match &result {
            Ok(Some(f)) => UpdateState::Available {
                version: f.version.to_string(),
                notes: f.notes.clone(),
            },
            Ok(None) => UpdateState::UpToDate,
            Err(reason) => UpdateState::Failed {
                reason: reason.clone(),
            },
        };
        *lock(&self.found) = result.ok().flatten();
        self.set(app, state);
    }

    /// Runs an update check initiated from the tray menu. When the window is
    /// hidden, reports the result with a toast without stealing focus.
    pub async fn check_from_tray(&self, app: &AppHandle) {
        self.check(app).await;
        if crate::tray::window_shown(app) {
            return;
        }
        use tauri_plugin_notification::NotificationExt;
        let (title, body) = match lock(&self.state).clone() {
            UpdateState::Available { version, .. } => (
                "Update available".to_owned(),
                format!("Lanhawk {version} is ready. Open Settings to review and install it."),
            ),
            UpdateState::UpToDate => (
                "Lanhawk is up to date".to_owned(),
                format!("You are running version {}.", Version::current()),
            ),
            UpdateState::Failed { reason } => ("Update check failed".to_owned(), reason),
            _ => return,
        };
        let _ = app.notification().builder().title(title).body(body).show();
    }

    pub async fn install(&self, app: &AppHandle, backend: &AppBackend) {
        let Some(found) = lock(&self.found).clone() else {
            return;
        };
        let version = found.version.to_string();
        let start = UpdateState::Downloading {
            version: version.clone(),
            fraction: None,
        };
        if !self.begin(app, start) {
            return;
        }
        if let Err(reason) = self.try_install(app, backend, &found, &version).await {
            self.set(app, UpdateState::Failed { reason });
        }
    }

    async fn try_install(
        &self,
        app: &AppHandle,
        backend: &AppBackend,
        found: &Found,
        version: &str,
    ) -> Result<(), String> {
        let path = self
            .download(app, &found.download.url, version)
            .await
            .map_err(|e| {
                tracing::warn!(error = %e, "update download failed");
                "The update could not be downloaded. Try again later.".to_owned()
            })?;
        self.set(
            app,
            UpdateState::Installing {
                version: version.to_owned(),
            },
        );
        backend
            .request(Command::ApplyUpdate {
                path: path.to_string_lossy().into_owned(),
                signature: found.download.signature.clone(),
            })
            .await?;
        // Let the UI paint "Installing", then drop our single-instance handle
        // and tray icon and exit cleanly so the helper waits on our PID and
        // launches NSIS without fighting `prevent_close()`.
        tokio::time::sleep(EXIT_PAINT_DELAY).await;
        if let Some(release) = app.try_state::<crate::instance::InstanceRelease>() {
            release.release();
        }
        let _ = app.remove_tray_by_id(crate::tray::TRAY_ID);
        app.exit(0);
        Ok(())
    }

    async fn download(
        &self,
        app: &AppHandle,
        url: &str,
        version: &str,
    ) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
        let dir = folder(app)?;
        tokio::fs::create_dir_all(&dir).await?;
        let path = dir.join(format!("Lanhawk_{version}_x64-setup.exe"));
        let mut response = client()?.get(url).send().await?.error_for_status()?;
        let size = response.content_length();
        let mut file = tokio::fs::File::create(&path).await?;
        let mut got = 0u64;
        let mut shown = 0u64;
        while let Some(chunk) = response.chunk().await? {
            got += chunk.len() as u64;
            if got > INSTALLER_MAX {
                return Err("larger than an installer can be".into());
            }
            file.write_all(&chunk).await?;
            // One event per percent is plenty.
            if let Some(size) = size.filter(|s| *s > 0)
                && got * 100 / size > shown
            {
                shown = got * 100 / size;
                self.set(
                    app,
                    UpdateState::Downloading {
                        version: version.to_owned(),
                        fraction: Some((got as f64 / size as f64).min(1.0)),
                    },
                );
            }
        }
        file.flush().await?;
        Ok(path)
    }
}

fn folder(app: &AppHandle) -> tauri::Result<PathBuf> {
    app.path().app_local_data_dir().map(|d| d.join("updates"))
}

fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .https_only(true)
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        // GitHub refuses requests without one; it says nothing about the user.
        .user_agent("Lanhawk")
        .build()
}

async fn fetch_manifest() -> Result<Vec<u8>, Box<dyn std::error::Error + Send + Sync>> {
    let mut response = client()?
        .get(MANIFEST_URL)
        .send()
        .await?
        .error_for_status()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if body.len() + chunk.len() > MANIFEST_MAX {
            return Err("manifest too large".into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Version = Version(0, 1, 0);
    const GOOD_URL: &str =
        "https://github.com/zAyman01/lanhawk/releases/download/v0.2.0/Lanhawk_0.2.0_x64-setup.exe";

    fn manifest(version: &str, platform: &str, url: &str) -> Vec<u8> {
        serde_json::json!({
            "version": version,
            "notes": "- Faster startup\r\n- Fix tray icon",
            "platforms": { platform: { "url": url, "signature": "c2ln" } }
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn newer_version_found() {
        for v in ["0.2.0", "v0.2.0"] {
            let f = newer(&manifest(v, PLATFORM, GOOD_URL), NOW)
                .unwrap()
                .unwrap();
            assert_eq!(f.version, Version(0, 2, 0));
            assert_eq!(f.download.url, GOOD_URL);
            assert_eq!(
                f.notes.as_deref(),
                Some("- Faster startup\n- Fix tray icon")
            );
        }
    }

    #[test]
    fn same_or_older_is_up_to_date() {
        for v in ["0.1.0", "0.0.9"] {
            assert_eq!(newer(&manifest(v, PLATFORM, GOOD_URL), NOW), Ok(None));
        }
    }

    #[test]
    fn unusable_manifests_are_errors() {
        for m in [
            b"<html>".to_vec(),
            manifest("next", PLATFORM, GOOD_URL),
            manifest("0.2.0", "darwin-aarch64", GOOD_URL),
            manifest("0.2.0", PLATFORM, "http://x"),
            manifest("0.2.0", PLATFORM, "https://evil.example/Lanhawk.exe"),
        ] {
            assert!(newer(&m, NOW).is_err());
        }
    }

    #[test]
    fn notes_are_sanitized_and_capped() {
        assert_eq!(clean_notes(None), None);
        assert_eq!(clean_notes(Some("   \r\n\t  ".into())), None);
        assert_eq!(
            clean_notes(Some("ok\x00\x07\r\nnext".into())),
            Some("ok\nnext".into())
        );
        let long = "a".repeat(NOTES_MAX_CHARS + 50);
        let capped = clean_notes(Some(long)).unwrap();
        assert_eq!(capped.chars().count(), NOTES_MAX_CHARS);
        assert!(capped.ends_with('…'));
    }
}
