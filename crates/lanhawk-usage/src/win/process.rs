//! Real `ProcessOs`: process handles, image paths, file descriptions and
//! the services a shared host runs.

use crate::identity::{AppIdentity, exe_identity, is_svchost, svchost_identity};
use crate::resolver::ProcessOs;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW,
    SC_ENUM_PROCESS_INFO, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_WIN32,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// An open process handle, closed on drop.
#[derive(Debug)]
pub struct ProcHandle(HANDLE);

// SAFETY: a process handle is a kernel object reference, usable from any thread.
unsafe impl Send for ProcHandle {}

impl Drop for ProcHandle {
    fn drop(&mut self) {
        // SAFETY: we own the handle and close it exactly once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// File descriptions are cached per path: version resources do not change
/// while the file is in use.
#[derive(Debug, Default)]
pub struct WinProcesses {
    descriptions: Mutex<HashMap<String, Option<String>>>,
}

fn image_path(h: HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` has room for `len` UTF-16 units; `len` is updated to the
    // number written (without the terminator).
    unsafe {
        QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
            .ok()?;
    }
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

fn query_value(data: &[u8], sub_block: &str) -> Option<(*const c_void, u32)> {
    let mut ptr: *mut c_void = std::ptr::null_mut();
    let mut len = 0u32;
    let sub = HSTRING::from(sub_block);
    // SAFETY: `data` is a version-info block from GetFileVersionInfoW; the
    // returned pointer points into it and is only read while `data` lives.
    let ok = unsafe {
        VerQueryValueW(
            data.as_ptr() as *const c_void,
            PCWSTR(sub.as_ptr()),
            &mut ptr,
            &mut len,
        )
    };
    (ok.as_bool() && !ptr.is_null() && len > 0).then_some((ptr as *const c_void, len))
}

/// `FileDescription` from the first translation of the file's version info.
fn file_description(path: &str) -> Option<String> {
    let wide = HSTRING::from(path);
    // SAFETY: `wide` is a valid NUL-terminated path.
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    // SAFETY: `data` is `size` bytes, as GetFileVersionInfoSizeW asked for.
    unsafe {
        GetFileVersionInfoW(
            PCWSTR(wide.as_ptr()),
            None,
            size,
            data.as_mut_ptr() as *mut c_void,
        )
        .ok()?;
    }
    let (tr, tr_len) = query_value(&data, r"\VarFileInfo\Translation")?;
    if tr_len < 4 {
        return None;
    }
    // SAFETY: the translation value is at least one (u16 lang, u16 codepage)
    // pair inside `data`; read unaligned to be safe.
    let (lang, cp) = unsafe {
        let p = tr as *const u16;
        (p.read_unaligned(), p.add(1).read_unaligned())
    };
    let key = format!(r"\StringFileInfo\{lang:04x}{cp:04x}\FileDescription");
    let (s, chars) = query_value(&data, &key)?;
    // SAFETY: a string value is `chars` UTF-16 units (including the
    // terminator) inside `data`.
    let units = unsafe { std::slice::from_raw_parts(s as *const u16, chars as usize) };
    let text = String::from_utf16_lossy(units);
    Some(text.trim_end_matches('\0').trim().to_owned()).filter(|t| !t.is_empty())
}

fn wide_to_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: the service manager returns NUL-terminated strings inside the
    // enumeration buffer, which outlives this call.
    unsafe { p.to_string().unwrap_or_default() }
}

/// `(service_name, display_name)` of the running Win32 services in `pid`.
fn services_of(pid: u32) -> Vec<(String, String)> {
    // SAFETY: plain SCM open for enumeration; closed below.
    let Ok(scm) = (unsafe { OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut buf: Vec<u8> = vec![0; 64 * 1024];
    for _ in 0..4 {
        let (mut needed, mut returned, mut resume) = (0u32, 0u32, 0u32);
        // SAFETY: `buf` is writable for its length; the SCM writes
        // ENUM_SERVICE_STATUS_PROCESSW records plus their strings into it.
        let r = unsafe {
            EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_ACTIVE,
                Some(&mut buf),
                &mut needed,
                &mut returned,
                Some(&mut resume),
                None,
            )
        };
        if r.is_err() && needed as usize > buf.len() {
            buf = vec![0; needed as usize + 4096];
            continue;
        }
        if r.is_ok() {
            // SAFETY: on success the buffer starts with `returned` records.
            let records = unsafe {
                std::slice::from_raw_parts(
                    buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW,
                    returned as usize,
                )
            };
            for rec in records {
                if rec.ServiceStatusProcess.dwProcessId == pid {
                    out.push((
                        wide_to_string(rec.lpServiceName),
                        wide_to_string(rec.lpDisplayName),
                    ));
                }
            }
        }
        break;
    }
    // SAFETY: `scm` was opened above.
    unsafe {
        let _ = CloseServiceHandle(scm);
    }
    out
}

impl ProcessOs for WinProcesses {
    type Handle = ProcHandle;

    fn open(&self, pid: u32) -> Option<(ProcHandle, AppIdentity)> {
        // SAFETY: OpenProcess has no memory preconditions; the handle is owned
        // by `ProcHandle` from here on.
        let h = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
        }
        .ok()?;
        let handle = ProcHandle(h);
        let path = image_path(handle.0)?;
        let identity = if is_svchost(&path) {
            svchost_identity(&path, &services_of(pid))
        } else {
            let desc = self
                .descriptions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .entry(path.clone())
                .or_insert_with(|| file_description(&path))
                .clone();
            exe_identity(&path, desc.as_deref())
        };
        Some((handle, identity))
    }

    fn exited(&self, handle: &ProcHandle) -> bool {
        // SAFETY: a zero timeout only polls the handle's signaled state.
        unsafe { WaitForSingleObject(handle.0, 0) == WAIT_OBJECT_0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_own_process() {
        let os = WinProcesses::default();
        let (h, id) = os.open(std::process::id()).expect("own process opens");
        let exe = std::env::current_exe().unwrap();
        let file = exe.file_name().unwrap().to_string_lossy().to_lowercase();
        assert!(id.key.ends_with(&file), "{}", id.key);
        assert!(!os.exited(&h));
    }

    #[test]
    fn notepad_has_description() {
        let d = file_description(r"C:\Windows\System32\notepad.exe");
        assert!(d.is_some_and(|d| d.to_lowercase().contains("notepad")));
    }

    #[test]
    fn missing_pid_does_not_open() {
        assert!(WinProcesses::default().open(0xFFFF_FFF0).is_none());
    }
}
