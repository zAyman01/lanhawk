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
    let set = |state, accept, code| {
        let _ = status.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: accept,
            exit_code: ServiceExitCode::Win32(code),
            checkpoint: 0,
            wait_hint: Duration::default(),
            process_id: None,
        });
    };
    set(
        ServiceState::Running,
        ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        0,
    );

    let dir = data_dir(None);
    let result = secure_data_dir(&dir)
        .and_then(|()| HelperConfig::load(&dir))
        .and_then(|cfg| {
            update::finish(&dir, &cfg.allowed_user_sid);
            tokio::runtime::Runtime::new()?.block_on(runtime::run(
                dir.clone(),
                cfg.allowed_user_sid,
                stop_rx,
                Some(Updater::new(&dir)),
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
    );
    result
}

/// Registers (or updates) and starts the service, recording the calling user
/// as the one allowed on the pipe. Idempotent; also used for repair.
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
    let access = ServiceAccess::QUERY_STATUS | ServiceAccess::START | ServiceAccess::CHANGE_CONFIG;
    let service = match manager.open_service(SERVICE_NAME, access) {
        Ok(s) => {
            s.change_config(&info).map_err(io::Error::other)?;
            s
        }
        Err(_) => manager
            .create_service(&info, access)
            .map_err(io::Error::other)?,
    };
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
    HelperConfig {
        allowed_user_sid: choose_allowed_sid(user_sid, existing, current_user_sid)?,
    }
    .save(&dir)?;

    if service
        .query_status()
        .map_err(io::Error::other)?
        .current_state
        != ServiceState::Running
    {
        service.start::<&str>(&[]).map_err(io::Error::other)?;
    }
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
    if service
        .query_status()
        .map_err(io::Error::other)?
        .current_state
        != ServiceState::Stopped
    {
        let _ = service.stop();
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline
            && service
                .query_status()
                .map_err(io::Error::other)?
                .current_state
                != ServiceState::Stopped
        {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    service.delete().map_err(io::Error::other)?;
    println!("{DISPLAY_NAME} removed.");
    Ok(())
}
