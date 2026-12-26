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

/// Windows measures the wait for a reply in steps of this length.
const STEP_MS: u128 = 500;

/// What to ask the system for so that it waits at least `wait`: it rounds down
/// to whole steps, and the first one may end right after the ping went out.
fn system_timeout(wait: Duration) -> u32 {
    let steps = wait.as_millis().div_ceil(STEP_MS) + 1;
    u32::try_from(steps * STEP_MS).unwrap_or(u32::MAX)
}

/// One echo request. Blocking, up to two steps longer than `timeout`.
/// `Ok(None)` without a good reply in that time.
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
            system_timeout(timeout),
        )
    };
    let elapsed = start.elapsed();
    if n == 0 {
        return Ok(None);
    }
    // SAFETY: the API wrote at least one ICMP_ECHO_REPLY at the buffer start;
    // read_unaligned because a Vec<u8> carries no alignment guarantee.
    let r = unsafe { reply.as_ptr().cast::<ICMP_ECHO_REPLY>().read_unaligned() };
    Ok((r.Status == IP_SUCCESS && elapsed <= timeout).then_some(elapsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_timeout_leaves_the_whole_wait() {
        // The system ends a wait at the last whole step, and the first step
        // may be almost over when the ping goes out.
        for wait in [1, 499, 500, 501, 900, 1000, 1001] {
            let asked = system_timeout(Duration::from_millis(wait));
            let shortest = (asked / 500 - 1) * 500;
            assert!(u64::from(shortest) >= wait, "{wait}: asked {asked}");
            assert!(u64::from(shortest) < wait + 500, "{wait}: asked {asked}");
        }
        assert_eq!(system_timeout(Duration::MAX), u32::MAX);
    }
}
