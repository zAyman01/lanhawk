//! ICMP echo through the IP Helper API. Needs no administrator rights.

use std::io;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::IpHelper::{
    ICMP_ECHO_REPLY, IP_SUCCESS, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
};

const PAYLOAD: [u8; 32] = [0x61; 32];

struct IcmpHandle(HANDLE);

impl Drop for IcmpHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from IcmpCreateFile and is closed once.
        let _ = unsafe { IcmpCloseHandle(self.0) };
    }
}

/// One echo request. Blocking. `Ok(None)` on timeout or a failed reply.
/// The round trip is timed locally for sub-millisecond resolution (the API
/// reports whole milliseconds).
pub fn ping(addr: Ipv4Addr, timeout: Duration) -> io::Result<Option<Duration>> {
    // SAFETY: no arguments; the result is checked.
    let handle = IcmpHandle(unsafe { IcmpCreateFile() }.map_err(io::Error::other)?);
    let mut reply = vec![0u8; size_of::<ICMP_ECHO_REPLY>() + PAYLOAD.len() + 8];
    let start = Instant::now();
    // SAFETY: the payload and reply buffers are valid for the sizes passed and
    // outlive the call; the handle is open.
    let n = unsafe {
        IcmpSendEcho(
            handle.0,
            u32::from_ne_bytes(addr.octets()),
            PAYLOAD.as_ptr().cast(),
            PAYLOAD.len() as u16,
            None,
            reply.as_mut_ptr().cast(),
            reply.len() as u32,
            timeout.as_millis().min(u32::MAX as u128) as u32,
        )
    };
    let elapsed = start.elapsed();
    if n == 0 {
        return Ok(None);
    }
    // SAFETY: the API wrote at least one ICMP_ECHO_REPLY at the buffer start;
    // read_unaligned because a Vec<u8> carries no alignment guarantee.
    let r = unsafe { reply.as_ptr().cast::<ICMP_ECHO_REPLY>().read_unaligned() };
    Ok((r.Status == IP_SUCCESS).then_some(elapsed))
}
