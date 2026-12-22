//! Tauri commands called by the UI. Errors cross as plain strings.

use crate::backend::{AppBackend, HelperState};
use crate::update::{UpdateStatus, Updates};
use lanhawk_core::{
    AppId, Device, DeviceId, DeviceUsage, RollupBucket, RouterCredentials, RouterStatus, Sample,
    SampleRollup, Settings, SpeedTest, Timestamp, UsagePoint, UsageRange, UsageSeries,
    UsageSummary,
};
use lanhawk_ipc::{Command, Reply};
use lanhawk_wifi::WifiStatus;
use std::sync::Arc;
use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt;

type Backend<'a> = State<'a, Arc<AppBackend>>;
type Res<T> = Result<T, String>;

fn unexpected(r: Reply) -> String {
    tracing::error!(?r, "unexpected reply");
    "Unexpected reply from the background service.".to_owned()
}

async fn done(b: &AppBackend, cmd: Command) -> Res<()> {
    match b.request(cmd).await? {
        Reply::Ok => Ok(()),
        r => Err(unexpected(r)),
    }
}

async fn device(b: &AppBackend, cmd: Command) -> Res<Device> {
    match b.request(cmd).await? {
        Reply::Device(d) => Ok(d),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub fn helper_state(b: Backend<'_>) -> HelperState {
    b.helper_state()
}

#[tauri::command]
pub async fn list_devices(b: Backend<'_>) -> Res<Vec<Device>> {
    match b.request(Command::ListDevices).await? {
        Reply::Devices(d) => Ok(d),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn device_presence(
    b: Backend<'_>,
    id: i64,
    from: i64,
    to: i64,
) -> Res<Vec<(Timestamp, Option<Timestamp>)>> {
    let cmd = Command::DevicePresence {
        id: DeviceId(id),
        from: Timestamp(from),
        to: Timestamp(to),
    };
    match b.request(cmd).await? {
        Reply::Presence(p) => Ok(p),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn set_label(b: Backend<'_>, id: i64, label: Option<String>) -> Res<Device> {
    device(
        &b,
        Command::SetLabel {
            id: DeviceId(id),
            label,
        },
    )
    .await
}

#[tauri::command]
pub async fn set_pinned(b: Backend<'_>, id: i64, pinned: bool) -> Res<Device> {
    device(
        &b,
        Command::SetPinned {
            id: DeviceId(id),
            pinned,
        },
    )
    .await
}

#[tauri::command]
pub async fn set_trusted(b: Backend<'_>, id: i64, trusted: bool) -> Res<Device> {
    device(
        &b,
        Command::SetTrusted {
            id: DeviceId(id),
            trusted,
        },
    )
    .await
}

#[tauri::command]
pub async fn merge_devices(b: Backend<'_>, from: i64, into: i64) -> Res<Device> {
    let cmd = Command::MergeDevices {
        from: DeviceId(from),
        into: DeviceId(into),
    };
    device(&b, cmd).await
}

/// Turns live data on while the Metrics or Wi-Fi view is open.
#[tauri::command]
pub fn set_live(b: Backend<'_>, on: bool) {
    b.set_live(on);
}

#[tauri::command]
pub async fn samples_range(b: Backend<'_>, from: i64, to: i64) -> Res<Vec<Sample>> {
    let cmd = Command::SamplesRange {
        from: Timestamp(from),
        to: Timestamp(to),
    };
    match b.request(cmd).await? {
        Reply::Samples(s) => Ok(s),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn sample_rollups(
    b: Backend<'_>,
    bucket: RollupBucket,
    from: i64,
    to: i64,
) -> Res<Vec<SampleRollup>> {
    let cmd = Command::SampleRollups {
        bucket,
        from: Timestamp(from),
        to: Timestamp(to),
    };
    match b.request(cmd).await? {
        Reply::Rollups(r) => Ok(r),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn start_speed_test(b: Backend<'_>) -> Res<u64> {
    match b.request(Command::StartSpeedTest).await? {
        Reply::SpeedTestStarted { run } => Ok(run),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn cancel_speed_test(b: Backend<'_>) -> Res<()> {
    done(&b, Command::CancelSpeedTest).await
}

#[tauri::command]
pub async fn speed_tests(b: Backend<'_>, limit: u32) -> Res<Vec<SpeedTest>> {
    match b.request(Command::SpeedTests { limit }).await? {
        Reply::SpeedTests(t) => Ok(t),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn get_settings(b: Backend<'_>) -> Res<Settings> {
    match b.request(Command::GetSettings).await? {
        Reply::Settings(s) => Ok(s),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn set_settings(b: Backend<'_>, settings: Settings) -> Res<Settings> {
    match b.request(Command::SetSettings(settings)).await? {
        Reply::Settings(s) => Ok(s),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn usage_summary(b: Backend<'_>, range: UsageRange) -> Res<UsageSummary> {
    match b.request(Command::UsageSummary { range }).await? {
        Reply::UsageSummary(s) => Ok(s),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn usage_series(b: Backend<'_>, range: UsageRange) -> Res<UsageSeries> {
    match b.request(Command::UsageSeries { range }).await? {
        Reply::UsageSeries(s) => Ok(s),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn usage_app(b: Backend<'_>, app: i64, range: UsageRange) -> Res<Vec<UsagePoint>> {
    let cmd = Command::UsageApp {
        app: AppId(app),
        range,
    };
    match b.request(cmd).await? {
        Reply::UsagePoints(p) => Ok(p),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn router_status(b: Backend<'_>) -> Res<RouterStatus> {
    match b.request(Command::RouterStatus).await? {
        Reply::RouterStatus(s) => Ok(*s),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn set_router_credentials(b: Backend<'_>, credentials: RouterCredentials) -> Res<()> {
    done(&b, Command::SetRouterCredentials(credentials)).await
}

#[tauri::command]
pub async fn clear_router_credentials(b: Backend<'_>) -> Res<()> {
    done(&b, Command::ClearRouterCredentials).await
}

/// The public key line to add to the router.
#[tauri::command]
pub async fn generate_router_key(b: Backend<'_>) -> Res<String> {
    match b.request(Command::GenerateRouterKey).await? {
        Reply::RouterKey(k) => Ok(k),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn detect_router(b: Backend<'_>) -> Res<()> {
    done(&b, Command::DetectRouter).await
}

#[tauri::command]
pub async fn device_usage_summary(b: Backend<'_>, range: UsageRange) -> Res<Vec<DeviceUsage>> {
    match b.request(Command::DeviceUsageSummary { range }).await? {
        Reply::DeviceUsage(d) => Ok(d),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn device_usage_series(b: Backend<'_>, range: UsageRange) -> Res<UsageSeries> {
    match b.request(Command::DeviceUsageSeries { range }).await? {
        Reply::UsageSeries(s) => Ok(s),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn device_usage(b: Backend<'_>, device: i64, range: UsageRange) -> Res<Vec<UsagePoint>> {
    let cmd = Command::DeviceUsage {
        device: DeviceId(device),
        range,
    };
    match b.request(cmd).await? {
        Reply::UsagePoints(p) => Ok(p),
        r => Err(unexpected(r)),
    }
}

/// Whether Lanhawk starts with Windows, minimized to the tray.
#[tauri::command]
pub fn get_autostart(app: AppHandle) -> Res<bool> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, on: bool) -> Res<()> {
    let launch = app.autolaunch();
    if on {
        launch.enable()
    } else {
        launch.disable()
    }
    .map_err(|e| e.to_string())
}

/// The exe's icon as PNG bytes; an empty body means "use the generic icon".
#[tauri::command]
pub async fn app_icon(path: String) -> Res<tauri::ipc::Response> {
    if !crate::icon::icon_path_ok(&path) {
        return Err("Not an app path.".into());
    }
    let png = tokio::task::spawn_blocking(move || crate::icon::cached_icon(&path))
        .await
        .map_err(|e| e.to_string())?;
    Ok(tauri::ipc::Response::new(png.unwrap_or_default()))
}

/// One immediate read for the panel's first frame; no scan.
#[tauri::command]
pub async fn wifi_snapshot() -> Res<WifiStatus> {
    tokio::task::spawn_blocking(|| lanhawk_wifi::win::snapshot(false))
        .await
        .map_err(|e| e.to_string())
}

/// Opens Settings > Privacy > Location, where Wi-Fi details are allowed.
#[tauri::command]
pub fn open_location_settings() -> Res<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{PCWSTR, w};

    // SAFETY: static strings; no window handle is passed.
    let code = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:privacy-location"),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    match code.0 as isize {
        c if c > 32 => Ok(()),
        c => Err(format!("Could not open location settings (code {c}).")),
    }
}

/// Re-registers the helper service via an elevation prompt. The backend's
/// retry loop reconnects once it is running.
#[tauri::command]
pub fn repair_helper() -> Res<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{HSTRING, PCWSTR, w};

    // Record this user as the one allowed on the pipe, whoever approves the
    // elevation prompt.
    let sid = lanhawk_ipc::win::current_user_sid().map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let helper = exe.with_file_name("lanhawk-helper.exe");
    if !helper.exists() {
        return Err("The background service program is missing. Reinstall Lanhawk.".into());
    }
    // SAFETY: all strings outlive the call; no window handle is passed.
    let code = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            &HSTRING::from(helper.as_os_str()),
            &HSTRING::from(format!("repair --user-sid {sid}")),
            PCWSTR::null(),
            SW_HIDE,
        )
    };
    // Values above 32 mean success; 5 is a declined elevation prompt.
    match code.0 as isize {
        c if c > 32 => Ok(()),
        5 => Err("Repair needs administrator approval.".into()),
        c => Err(format!("Could not start repair (code {c}).")),
    }
}

#[tauri::command]
pub fn update_status(u: State<'_, Arc<Updates>>) -> UpdateStatus {
    u.status()
}

/// The outcome arrives as `lanhawk://update`.
#[tauri::command]
pub async fn check_update(app: AppHandle, u: State<'_, Arc<Updates>>) -> Res<()> {
    u.check(&app).await;
    Ok(())
}

/// Downloads and installs the update found by the last check. On success the
/// installer closes this app and the new helper reopens it.
#[tauri::command]
pub async fn install_update(app: AppHandle, b: Backend<'_>, u: State<'_, Arc<Updates>>) -> Res<()> {
    u.install(&app, &b).await;
    Ok(())
}
