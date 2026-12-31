//! One running copy per Windows session. A second start brings the window of
//! the first one forward.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use tauri::AppHandle;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, SetLastError, WAIT_OBJECT_0, WIN32_ERROR,
};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{PCWSTR, w};

/// A development build may run beside the installed app.
const NAME: PCWSTR = if cfg!(debug_assertions) {
    w!("Local\\app.lanhawk.desktop.dev")
} else {
    w!("Local\\app.lanhawk.desktop")
};

/// The running copy's claim: a named event that a second start sets.
#[derive(Debug)]
pub struct Instance(Option<OwnedHandle>);

/// Lets an update shutdown drop the single-instance event cleanly before exit
/// so the relaunched app never collides with the outgoing process.
#[derive(Debug, Clone)]
pub struct InstanceRelease {
    stop: Option<Arc<OwnedHandle>>,
    thread: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl InstanceRelease {
    pub fn release(&self) {
        if let Some(stop) = &self.stop {
            // SAFETY: `stop` is an open manual-reset event owned by `self`.
            unsafe {
                let _ = SetEvent(HANDLE(stop.as_raw_handle()));
            }
        }
        if let Some(handle) = self.thread.lock().unwrap_or_else(|p| p.into_inner()).take() {
            let _ = handle.join();
        }
    }
}

/// `None` when a copy runs already. It is asked to show its window, unless
/// this start is a `quiet` one at sign-in.
pub fn claim(quiet: bool) -> Option<Instance> {
    claim_named(NAME, quiet)
}

fn claim_named(name: PCWSTR, quiet: bool) -> Option<Instance> {
    // SAFETY: `name` is a static NUL-terminated string. The last error is
    // cleared first, so that a leftover value cannot be mistaken for news.
    let (event, existed) = unsafe {
        SetLastError(WIN32_ERROR(0));
        let event = CreateEventW(None, false, false, name);
        (event, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    let event = match event {
        // SAFETY: a handle just opened by this call and owned by nobody else.
        Ok(h) => unsafe { OwnedHandle::from_raw_handle(h.0) },
        // Without the guard the app still works, at worst twice.
        Err(e) => {
            tracing::warn!(error = %e, "single-instance check failed");
            return Some(Instance(None));
        }
    };
    if !existed {
        return Some(Instance(Some(event)));
    }
    if !quiet {
        // SAFETY: no pointers; the event handle is open. Windows lets only
        // the program the user just started come to the front, so that right
        // is passed on. Failing at it costs a flashing taskbar button.
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = SetEvent(HANDLE(event.as_raw_handle()));
        }
    }
    None
}

impl Instance {
    /// Shows the window whenever another start asks for it. Returns a handle
    /// that stops the listener and releases the named event before exit.
    pub fn listen(self, app: AppHandle) -> InstanceRelease {
        // SAFETY: creates an unnamed manual-reset event owned by this process.
        let stop = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
            .ok()
            // SAFETY: fresh handle owned by nobody else.
            .map(|h| Arc::new(unsafe { OwnedHandle::from_raw_handle(h.0) }));
        let stop_bg = stop.clone();
        let thread = std::thread::spawn(move || {
            let Some(event) = self.0 else { return };
            loop {
                let asked = match &stop_bg {
                    Some(stop) => {
                        let handles = [HANDLE(event.as_raw_handle()), HANDLE(stop.as_raw_handle())];
                        // SAFETY: both handles stay open for the duration of the wait.
                        let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
                        wait == WAIT_OBJECT_0
                    }
                    None => {
                        // SAFETY: `event` stays open for the duration of the wait.
                        let wait =
                            unsafe { WaitForSingleObject(HANDLE(event.as_raw_handle()), INFINITE) };
                        wait == WAIT_OBJECT_0
                    }
                };
                if !asked {
                    return;
                }
                crate::tray::show_main(&app);
            }
        });
        InstanceRelease {
            stop,
            thread: Arc::new(Mutex::new(Some(thread))),
        }
    }

    #[cfg(test)]
    fn asked(&self, wait_ms: u32) -> bool {
        self.0.as_ref().is_some_and(|h| {
            // SAFETY: the event handle is open for as long as `self` lives.
            unsafe { WaitForSingleObject(HANDLE(h.as_raw_handle()), wait_ms) == WAIT_OBJECT_0 }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_start_is_refused_and_asks_for_the_window() {
        let name = w!("Local\\app.lanhawk.desktop.test");
        let first = claim_named(name, false).expect("nobody else runs");
        assert!(!first.asked(0));
        assert!(claim_named(name, true).is_none());
        assert!(!first.asked(0), "a quiet start leaves the window alone");
        assert!(claim_named(name, false).is_none());
        assert!(first.asked(0));
        assert!(!first.asked(0), "each request shows it once");
        drop(first);
        assert!(claim_named(name, false).is_some());
    }
}
