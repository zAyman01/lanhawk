//! Pipe security descriptor and token SID helpers (Win32 FFI).

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    ConvertStringSidToSidW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::core::{HSTRING, PWSTR};

/// SDDL for the pipe: SYSTEM and Administrators full access, the allowed
/// user read/write. 0x12019b is FILE_GENERIC_READ | FILE_GENERIC_WRITE
/// without FILE_APPEND_DATA, which on a pipe means "create instance": the
/// user may connect but not add server instances to our pipe. Protected (`P`): no inherited entries.
/// When the allowed user is also the server's own user (console mode), it
/// keeps GRGW: the server needs the create-instance right for its own pipe.
pub fn pipe_sddl(allowed_user_sid: &str, server_user_sid: &str) -> io::Result<String> {
    validate_sid(allowed_user_sid)?;
    let rights = if allowed_user_sid == server_user_sid {
        "GRGW"
    } else {
        "0x12019b"
    };
    Ok(format!(
        "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;{rights};;;{allowed_user_sid})"
    ))
}

fn validate_sid(sid: &str) -> io::Result<()> {
    if !sid.starts_with("S-") || sid.contains(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid SID"));
    }
    let mut psid = PSID::default();
    // SAFETY: valid NUL-terminated wide string; `psid` is freed with LocalFree below.
    unsafe {
        ConvertStringSidToSidW(&HSTRING::from(sid), &mut psid)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let _ = LocalFree(Some(HLOCAL(psid.0)));
    }
    Ok(())
}

/// An owned self-relative security descriptor, freed on drop.
#[derive(Debug)]
pub(crate) struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor is immutable after creation and only read by the
// kernel when creating pipe instances; it is freed exactly once on drop.
unsafe impl Send for SecurityDescriptor {}
unsafe impl Sync for SecurityDescriptor {}

impl SecurityDescriptor {
    pub(crate) fn from_sddl(sddl: &str) -> io::Result<Self> {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: valid wide string input; on success `sd` owns a LocalAlloc'd buffer.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(sddl),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
            .map_err(io::Error::other)?;
        }
        Ok(SecurityDescriptor(sd))
    }

    pub(crate) fn as_ptr(&self) -> *mut c_void {
        self.0.0
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0.0)));
        }
    }
}

/// String SID of this process's user.
pub fn current_user_sid() -> io::Result<String> {
    // SAFETY: pseudo-handle from GetCurrentProcess needs no close.
    unsafe { process_user_sid(GetCurrentProcess()) }
}

/// A server is the real helper when it runs as LocalSystem (the service) or
/// as this same user (console mode in development; that user could already
/// do anything to us).
pub(crate) fn server_trusted(server_sid: &str, me: &str) -> bool {
    server_sid == "S-1-5-18" || server_sid == me
}

/// String SID of the user running the server end of a client pipe.
pub(crate) fn server_sid(pipe: HANDLE) -> io::Result<String> {
    let mut pid = 0u32;
    // SAFETY: `pipe` is a live client pipe handle owned by the caller.
    unsafe {
        GetNamedPipeServerProcessId(pipe, &mut pid).map_err(io::Error::other)?;
        let process =
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(io::Error::other)?;
        let sid = process_user_sid(process);
        let _ = CloseHandle(process);
        sid
    }
}

/// String SID of the user running the process on the other end of the pipe.
pub(crate) fn client_sid(pipe: HANDLE) -> io::Result<String> {
    let mut pid = 0u32;
    // SAFETY: `pipe` is a live server pipe handle owned by the caller.
    unsafe {
        GetNamedPipeClientProcessId(pipe, &mut pid).map_err(io::Error::other)?;
        let process =
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(io::Error::other)?;
        let sid = process_user_sid(process);
        let _ = CloseHandle(process);
        sid
    }
}

/// # Safety
/// `process` must be a valid process handle with query access.
unsafe fn process_user_sid(process: HANDLE) -> io::Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: caller guarantees `process`; `token` is closed below.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).map_err(io::Error::other)?;
        let sid = token_user_sid(token);
        let _ = CloseHandle(token);
        sid
    }
}

/// String SID of the user a token belongs to.
pub fn token_sid(token: &OwnedHandle) -> io::Result<String> {
    // SAFETY: an owned handle stays valid for the call; a handle of another
    // kind only makes the query fail.
    unsafe { token_user_sid(HANDLE(token.as_raw_handle())) }
}

/// # Safety
/// `token` must be a valid token handle with TOKEN_QUERY access.
unsafe fn token_user_sid(token: HANDLE) -> io::Result<String> {
    let mut len = 0u32;
    // SAFETY: first call only sizes the buffer; second call writes at most `len` bytes
    // into a u64-aligned buffer large enough for TOKEN_USER and its trailing SID.
    unsafe {
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            len,
            &mut len,
        )
        .map_err(io::Error::other)?;
        let user = &*(buf.as_ptr().cast::<TOKEN_USER>());
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut s).map_err(io::Error::other)?;
        let out = s.to_string().map_err(io::Error::other);
        let _ = LocalFree(Some(HLOCAL(s.0.cast())));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_trust() {
        let me = "S-1-5-21-1-2-3-1000";
        assert!(server_trusted("S-1-5-18", me));
        assert!(server_trusted(me, me));
        assert!(!server_trusted("S-1-5-21-1-2-3-1001", me));
        assert!(!server_trusted("S-1-5-19", me));
    }

    #[test]
    fn pipe_sddl_format() {
        assert_eq!(
            pipe_sddl("S-1-5-21-1-2-3-1000", "S-1-5-18").unwrap(),
            "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x12019b;;;S-1-5-21-1-2-3-1000)"
        );
        assert_eq!(
            pipe_sddl("S-1-5-21-1-2-3-1000", "S-1-5-21-1-2-3-1000").unwrap(),
            "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;S-1-5-21-1-2-3-1000)"
        );
    }

    #[test]
    fn invalid_sid_rejected() {
        for bad in ["", "S-1", "BA", "S-1-5-21)(A;;GA;;;WD", "not a sid"] {
            assert!(pipe_sddl(bad, "S-1-5-18").is_err(), "{bad}");
        }
    }

    #[test]
    fn current_user_sid_is_a_sid() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-5-"), "{sid}");
        assert!(pipe_sddl(&sid, "S-1-5-18").is_ok());
    }
}
