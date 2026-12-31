//! Windows service host and install/uninstall.

use crate::paths::{HelperConfig, choose_allowed_sid, data_dir, secure_data_dir};
use crate::runtime;
use crate::update::{self, Updater};
use lanhawk_ipc::win::current_user_sid;
use std::ffi::OsString;
use std::io;
use std::time::{Duration, Instant};
use tokio::sync::watch;
use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
    ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

pub const SERVICE_NAME: &str = "lanhawk-helper";
const DISPLAY_NAME: &str = "Lanhawk Helper";
const DESCRIPTION: &str = "Records your network's devices and history for Lanhawk.";
const ERROR_SERVICE_MARKED_FOR_DELETE: i32 = 1072;

define_windows_service!(ffi_service_main, service_main);

/// Entry point when the SCM starts us (`lanhawk-helper service`).
pub fn run_dispatcher() -> io::Result<()> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main).map_err(io::Error::other)
}

fn service_main(_args: Vec<OsString>) {
    if let Err(e) = run_service() {
        tracing::error!(error = %e, "service failed");
    }
}

fn run_service() -> io::Result<()> {
    let (stop_tx, stop_rx) = watch::channel(false);
    let handler = move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = stop_tx.send(true);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let status =
        service_control_handler::register(SERVICE_NAME, handler).map_err(io::Error::other)?;
    let set = |state, accept, code, wait_hint| {
        let _ = status.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: accept,
            exit_code: ServiceExitCode::Win32(code),
            checkpoint: 0,
            wait_hint,
            process_id: None,
        });
    };
    set(
        ServiceState::StartPending,
        ServiceControlAccept::empty(),
        0,
        Duration::from_secs(15),
    );

    let dir = data_dir(None);
    let result = secure_data_dir(&dir)
        .and_then(|()| HelperConfig::load(&dir))
        .and_then(|cfg| {
            let sid = cfg.allowed_user_sid.clone();
            let finish_dir = dir.clone();
            let on_ready = move || {
                set(
                    ServiceState::Running,
                    ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
                    0,
                    Duration::default(),
                );
                update::finish(&finish_dir, &sid);
            };
            let updater = Updater::new(&dir, cfg.allowed_user_sid.clone());
            tokio::runtime::Runtime::new()?.block_on(runtime::run(
                dir.clone(),
                cfg.allowed_user_sid,
                stop_rx,
                Some(updater),
                on_ready,
            ))
        });
    if let Err(e) = &result {
        tracing::error!(error = %e, "helper runtime failed");
    }
    // A non-zero exit code makes the SCM apply the restart recovery actions.
    set(
        ServiceState::Stopped,
        ServiceControlAccept::empty(),
        u32::from(result.is_err()),
        Duration::default(),
    );
    result
}

fn is_marked_for_delete(err: &windows_service::Error) -> bool {
    matches!(err, windows_service::Error::Winapi(e) if e.raw_os_error() == Some(ERROR_SERVICE_MARKED_FOR_DELETE))
}

fn stop_and_wait(service: &windows_service::service::Service) -> io::Result<()> {
    let current = service
        .query_status()
        .map_err(io::Error::other)?
        .current_state;
    if current == ServiceState::Stopped {
        return Ok(());
    }
    if current != ServiceState::StopPending
        && let Err(e) = service.stop()
    {
        if service
            .query_status()
            .map_err(io::Error::other)?
            .current_state
            == ServiceState::Stopped
        {
            return Ok(());
        }
        return Err(io::Error::other(e));
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if service
            .query_status()
            .map_err(io::Error::other)?
            .current_state
            == ServiceState::Stopped
        {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "timed out waiting for the service to stop",
    ))
}

fn start_and_wait(service: &windows_service::service::Service) -> io::Result<()> {
    service.start::<&str>(&[]).map_err(io::Error::other)?;
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let status = service.query_status().map_err(io::Error::other)?;
        match status.current_state {
            ServiceState::Running => return Ok(()),
            ServiceState::Stopped => {
                return Err(io::Error::other(format!(
                    "service stopped during startup (exit code {:?})",
                    status.exit_code
                )));
            }
            _ => std::thread::sleep(Duration::from_millis(200)),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "timed out waiting for the service to start",
    ))
}

fn open_or_create_service(
    manager: &ServiceManager,
    info: &ServiceInfo,
    access: ServiceAccess,
) -> io::Result<windows_service::service::Service> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match manager.open_service(SERVICE_NAME, access) {
            Ok(service) => match service.change_config(info) {
                Ok(()) => return Ok(service),
                Err(e) if is_marked_for_delete(&e) && Instant::now() < deadline => {
                    drop(service);
                    std::thread::sleep(Duration::from_millis(250));
                }
                Err(e) => return Err(io::Error::other(e)),
            },
            Err(_) => match manager.create_service(info, access) {
                Ok(service) => return Ok(service),
                Err(e) if is_marked_for_delete(&e) && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(250));
                }
                Err(e) => return Err(io::Error::other(e)),
            },
        }
    }
}

/// Registers (or updates), restarts, and waits for the service, recording the
/// allowed user on the pipe. Idempotent; also used for repair.
pub fn install(user_sid: Option<String>) -> io::Result<()> {
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .map_err(io::Error::other)?;
    let info = ServiceInfo {
        name: SERVICE_NAME.into(),
        display_name: DISPLAY_NAME.into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: std::env::current_exe()?,
        launch_arguments: vec!["service".into()],
        dependencies: vec![],
        account_name: None, // LocalSystem
        account_password: None,
    };
    let access = ServiceAccess::QUERY_STATUS
        | ServiceAccess::START
        | ServiceAccess::STOP
        | ServiceAccess::CHANGE_CONFIG;
    let service = open_or_create_service(&manager, &info, access)?;
    stop_and_wait(&service)?;
    service
        .set_description(DESCRIPTION)
        .map_err(io::Error::other)?;
    let restart = ServiceAction {
        action_type: ServiceActionType::Restart,
        delay: Duration::from_secs(5),
    };
    service
        .update_failure_actions(ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86_400)),
            reboot_msg: None,
            command: None,
            actions: Some(vec![restart.clone(), restart.clone(), restart]),
        })
        .map_err(io::Error::other)?;
    // Without this the SCM applies the actions only to crashes, not to our
    // clean stop with a non-zero exit code.
    service
        .set_failure_actions_on_non_crash_failures(true)
        .map_err(io::Error::other)?;

    let dir = data_dir(None);
    secure_data_dir(&dir)?;
    let existing = HelperConfig::load(&dir).ok();
    let caller = || {
        let sid = current_user_sid()?;
        if sid == "S-1-5-18" {
            update::active_user_sid()
        } else {
            Ok(sid)
        }
    };
    let allowed_user_sid = choose_allowed_sid(user_sid, existing, caller)?;
    HelperConfig { allowed_user_sid }.save(&dir)?;

    start_and_wait(&service)?;
    tracing::info!("{DISPLAY_NAME} installed and running.");
    println!("{DISPLAY_NAME} installed and running.");
    Ok(())
}

/// Stops and removes the service. Data stays in place.
pub fn uninstall() -> io::Result<()> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(io::Error::other)?;
    let Ok(service) = manager.open_service(
        SERVICE_NAME,
        ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE,
    ) else {
        println!("{DISPLAY_NAME} is not installed.");
        return Ok(());
    };
    let _ = stop_and_wait(&service);
    service.delete().map_err(io::Error::other)?;
    drop(service);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline
        && manager
            .open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS)
            .is_ok()
    {
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("{DISPLAY_NAME} removed.");
    Ok(())
}
