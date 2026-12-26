//! Opening things through the Windows shell. Call it from the main thread,
//! which has the COM apartment and message loop that the shell expects.

use lanhawk_core::AdminPage;
use std::net::IpAddr;
use std::path::Path;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{SHOW_WINDOW_CMD, SW_HIDE, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

/// The code ShellExecuteW gives for a declined elevation prompt.
const DECLINED: isize = 5;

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

/// Starts a program in the background once the user approves the elevation
/// prompt.
pub fn run_elevated(exe: &Path, args: &str) -> Result<(), String> {
    execute(w!("runas"), &HSTRING::from(exe.as_os_str()), args, SW_HIDE).map_err(|c| match c {
        DECLINED => "This needs administrator approval.".to_owned(),
        c => format!("Windows could not start it (code {c})."),
    })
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
