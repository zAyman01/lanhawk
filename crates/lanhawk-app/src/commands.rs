//! Tauri commands called by the UI. Errors cross as plain strings.

use crate::backend::{AppBackend, HelperState};
use crate::shell;
use crate::update::{UpdateStatus, Updates};
use lanhawk_core::{
    Alert, AppId, DataPlan, Device, DeviceId, DeviceType, DeviceUsage, GatewayInfo, InternetUsage,
    Network, Outage, RollupBucket, RouterCredentials, RouterStatus, Sample, SampleRollup, Settings,
    SpeedTest, Timestamp, UsagePoint, UsageRange, UsageSeries, UsageSummary,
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

/// `None` goes back to the automatic guess.
#[tauri::command]
pub async fn set_device_type(
    b: Backend<'_>,
    id: i64,
    device_type: Option<DeviceType>,
) -> Res<Device> {
    let id = DeviceId(id);
    device(&b, Command::SetDeviceType { id, device_type }).await
}

/// Deletes an offline device and its history.
#[tauri::command]
pub async fn forget_device(b: Backend<'_>, id: i64) -> Res<()> {
    done(&b, Command::ForgetDevice { id: DeviceId(id) }).await
}

/// Sends a Wake-on-LAN packet. Nothing tells whether the device heard it.
#[tauri::command]
pub async fn wake_device(b: Backend<'_>, id: i64) -> Res<()> {
    done(&b, Command::WakeDevice { id: DeviceId(id) }).await
}

/// Alerts raised in a period, newest first.
#[tauri::command]
pub async fn alerts(b: Backend<'_>, from: i64, to: i64) -> Res<Vec<Alert>> {
    let cmd = Command::Alerts {
        from: Timestamp(from),
        to: Timestamp(to),
    };
    match b.request(cmd).await? {
        Reply::Alerts(a) => Ok(a),
        r => Err(unexpected(r)),
    }
}

/// Outages that touch a period, newest first.
#[tauri::command]
pub async fn outages(b: Backend<'_>, from: i64, to: i64) -> Res<Vec<Outage>> {
    let cmd = Command::Outages {
        from: Timestamp(from),
        to: Timestamp(to),
    };
    match b.request(cmd).await? {
        Reply::Outages(o) => Ok(o),
        r => Err(unexpected(r)),
    }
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

/// What the whole network, or this PC alone, exchanged with the internet.
#[tauri::command]
pub async fn internet_usage(b: Backend<'_>, range: UsageRange) -> Res<InternetUsage> {
    match b.request(Command::InternetUsage { range }).await? {
        Reply::InternetUsage(u) => Ok(u),
        r => Err(unexpected(r)),
    }
}

async fn plan(b: &AppBackend, cmd: Command) -> Res<DataPlan> {
    match b.request(cmd).await? {
        Reply::DataPlan(p) => Ok(*p),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn data_plan(b: Backend<'_>) -> Res<DataPlan> {
    plan(&b, Command::DataPlan).await
}

/// What the provider counted so far; `None` goes back to Lanhawk's own count.
#[tauri::command]
pub async fn set_data_used(b: Backend<'_>, used: Option<u64>) -> Res<DataPlan> {
    plan(&b, Command::SetDataUsed { used }).await
}

#[tauri::command]
pub async fn router_status(b: Backend<'_>) -> Res<RouterStatus> {
    match b.request(Command::RouterStatus).await? {
        Reply::RouterStatus(s) => Ok(*s),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn networks(b: Backend<'_>) -> Res<Vec<Network>> {
    match b.request(Command::Networks).await? {
        Reply::Networks(n) => Ok(n),
        r => Err(unexpected(r)),
    }
}

#[tauri::command]
pub async fn answer_network(b: Backend<'_>, gateway: GatewayInfo, scan: bool) -> Res<()> {
    done(&b, Command::AnswerNetwork { gateway, scan }).await
}

/// Opens the router's own page in the browser.
#[tauri::command]
pub async fn open_router_page(app: AppHandle, b: Backend<'_>) -> Res<()> {
    let status = router_status(b).await?;
    // The user opens it, so this works on a network that is not scanned too.
    let gateway = match status.gateway {
        Some(ip) => ip,
        None => tauri::async_runtime::spawn_blocking(lanhawk_scan::win::gateway)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("This PC is not connected to a router.")?
            .into(),
    };
    let page = shell::router_page(gateway, status.admin_page);
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(shell::open(&page));
    })
    .map_err(|e| e.to_string())?;
    rx.await.map_err(|e| e.to_string())?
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
    shell::open("ms-settings:privacy-location")
}

/// Re-registers and restarts the helper service via an elevation prompt, waits
/// for it to finish, and reconnects right away.
#[tauri::command]
pub async fn repair_helper(b: Backend<'_>) -> Res<()> {
    // Record this user as the one allowed on the pipe, whoever approves the
    // elevation prompt.
    let sid = lanhawk_ipc::win::current_user_sid().map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let helper = exe.with_file_name("lanhawk-helper.exe");
    if !helper.exists() {
        return Err("The background service program is missing. Reinstall Lanhawk.".into());
    }
    let args = format!("repair --user-sid {sid}");
    tauri::async_runtime::spawn_blocking(move || shell::run_elevated(&helper, &args))
        .await
        .map_err(|e| e.to_string())??;
    b.reconnect_after_repair().await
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

/// Opens the GitHub release page for a specific version.
#[tauri::command]
pub async fn open_release_page(app: AppHandle, version: String) -> Res<()> {
    let v: lanhawk_core::Version = version
        .strip_prefix('v')
        .unwrap_or(&version)
        .parse()
        .map_err(|_| "Not a valid version number.".to_owned())?;
    let url = format!("{}{v}", crate::update::RELEASE_TAG_PREFIX);
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(shell::open(&url));
    })
    .map_err(|e| e.to_string())?;
    rx.await.map_err(|e| e.to_string())?
}

/// Downloads and installs the update found by the last check. On success the
/// helper waits for this app to exit, replaces both binaries, and reopens it.
#[tauri::command]
pub async fn install_update(app: AppHandle, b: Backend<'_>, u: State<'_, Arc<Updates>>) -> Res<()> {
    u.install(&app, &b).await;
    Ok(())
}
