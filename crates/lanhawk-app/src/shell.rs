//! Opening things through the Windows shell. Call `open` from the main
//! thread, which has the COM apartment and message loop that the shell expects.

use lanhawk_core::AdminPage;
use std::net::IpAddr;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use windows::Win32::Foundation::{ERROR_CANCELLED, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{SHOW_WINDOW_CMD, SW_HIDE, SW_SHOWNORMAL};
use windows::core::{HRESULT, HSTRING, PCWSTR, w};

/// Maximum wait for the elevated helper repair process (covers stopping and
/// starting the service, each up to 15 s, plus margin).
const REPAIR_WAIT_MS: u32 = 35_000;

/// Runs a shell verb; `Err` holds the shell's error code.
fn execute(verb: PCWSTR, file: &HSTRING, args: &str, show: SHOW_WINDOW_CMD) -> Result<(), isize> {
    // SAFETY: all strings outlive the call; no window handle is passed.
    let code =
        unsafe { ShellExecuteW(None, verb, file, &HSTRING::from(args), PCWSTR::null(), show) };
    match code.0 as isize {
        c if c > 32 => Ok(()),
        c => Err(c),
    }
}

/// Opens a link with the program the user chose for it.
pub fn open(link: &str) -> Result<(), String> {
    execute(w!("open"), &HSTRING::from(link), "", SW_SHOWNORMAL)
        .map_err(|c| format!("Windows could not open it (code {c})."))
}

struct ComGuard(bool);

impl ComGuard {
    fn init_sta() -> Self {
        // SAFETY: safe to initialize COM on the current worker thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        Self(hr.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balanced with a successful CoInitializeEx on this thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Starts a program elevated in the background, waits for it to finish, and
/// checks its exit code. Call from a blocking worker thread.
pub fn run_elevated(exe: &Path, args: &str) -> Result<(), String> {
    let _com = ComGuard::init_sta();
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `file` and `params` outlive the call; `info` is properly sized.
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        return if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
            Err("This needs administrator approval.".to_owned())
        } else {
            Err(format!("Windows could not start the repair ({e})."))
        };
    }
    if info.hProcess.is_invalid() {
        return Err("Could not confirm whether repair finished.".to_owned());
    }
    // SAFETY: `ShellExecuteExW` succeeded with `SEE_MASK_NOCLOSEPROCESS`, so
    // `info.hProcess` is a valid process handle owned by this caller.
    let process = unsafe { OwnedHandle::from_raw_handle(info.hProcess.0) };
    let handle = HANDLE(process.as_raw_handle());
    // SAFETY: `handle` is valid for the duration of the wait.
    let wait = unsafe { WaitForSingleObject(handle, REPAIR_WAIT_MS) };
    match wait {
        WAIT_OBJECT_0 => {
            let mut code = 0u32;
            // SAFETY: `handle` is valid and `code` is writable.
            unsafe { GetExitCodeProcess(handle, &mut code) }
                .map_err(|_| "Could not confirm whether repair finished.".to_owned())?;
            if code == 0 {
                Ok(())
            } else {
                Err(format!(
                    "The repair could not finish (exit code {code}). Try reinstalling Lanhawk."
                ))
            }
        }
        WAIT_TIMEOUT => Err("Repair took too long. Try reinstalling Lanhawk.".to_owned()),
        _ => Err("Could not confirm whether repair finished.".to_owned()),
    }
}

/// The address of a router's own page.
pub fn router_page(ip: IpAddr, page: Option<AdminPage>) -> String {
    let scheme = match page {
        Some(AdminPage::Https) => "https",
        Some(AdminPage::Http) | None => "http",
    };
    match ip {
        IpAddr::V4(ip) => format!("{scheme}://{ip}/"),
        IpAddr::V6(ip) => format!("{scheme}://[{ip}]/"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn router_page_address() {
        let v4 = "192.168.1.1".parse().unwrap();
        assert_eq!(router_page(v4, None), "http://192.168.1.1/");
        assert_eq!(
            router_page(v4, Some(AdminPage::Https)),
            "https://192.168.1.1/"
        );
        assert_eq!(
            router_page("fd00::1".parse().unwrap(), Some(AdminPage::Http)),
            "http://[fd00::1]/"
        );
    }
}
