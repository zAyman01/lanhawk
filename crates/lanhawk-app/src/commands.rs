//! Tauri commands called by the UI. Errors cross as plain strings.

use crate::backend::{AppBackend, HelperState};
use lanhawk_core::{Device, DeviceId, Timestamp};
use lanhawk_ipc::{Command, Reply};
use std::sync::Arc;
use tauri::State;

type Backend<'a> = State<'a, Arc<AppBackend>>;
type Res<T> = Result<T, String>;

fn unexpected(r: Reply) -> String {
    tracing::error!(?r, "unexpected reply");
    "Unexpected reply from the background service.".to_owned()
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
