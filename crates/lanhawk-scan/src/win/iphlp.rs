//! IP Helper wrappers: adapters, ARP sweep, neighbor table.

use crate::network::Neighbor;
use crate::subnet::{IfInfo, Ipv4Net};
use lanhawk_core::Mac;
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST,
    GetAdaptersAddresses, GetIpNetTable2, IP_ADAPTER_ADDRESSES_LH, MIB_IPNET_TABLE2, SendARP,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{
    AF_INET, NlnsDelay, NlnsPermanent, NlnsProbe, NlnsReachable, NlnsStale, SOCKADDR, SOCKADDR_IN,
    SOCKET_ADDRESS,
};

/// IPv4 adapters with their addresses, default gateway and DNS servers.
pub fn interfaces() -> io::Result<Vec<IfInfo>> {
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    let mut len: u32 = 16 * 1024;
    let mut buf: Vec<u64>;
    loop {
        // u64 storage keeps the adapter structs aligned.
        buf = vec![0u64; (len as usize).div_ceil(8)];
        // SAFETY: `buf` holds `len` writable bytes; the API fills a linked list inside it.
        let rc = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_INET.0),
                flags,
                None,
                Some(buf.as_mut_ptr().cast()),
                &mut len,
            )
        };
        if rc == NO_ERROR.0 {
            break;
        }
        if rc != ERROR_BUFFER_OVERFLOW.0 {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
    }
    let mut out = Vec::new();
    let mut p = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    // SAFETY: walks the list the API wrote into `buf`, which outlives the loop.
    unsafe {
        while let Some(a) = p.as_ref() {
            let mut ipv4 = Vec::new();
            let mut u = a.FirstUnicastAddress;
            while let Some(ua) = u.as_ref() {
                if let Some(addr) = sockaddr_v4(&ua.Address) {
                    ipv4.push(Ipv4Net {
                        addr,
                        prefix: ua.OnLinkPrefixLength,
                    });
                }
                u = ua.Next;
            }
            let mut gateway = None;
            let mut g = a.FirstGatewayAddress;
            while let Some(ga) = g.as_ref() {
                if let Some(addr) = sockaddr_v4(&ga.Address) {
                    gateway = Some(addr);
                    break;
                }
                g = ga.Next;
            }
            let mut dns = Vec::new();
            let mut d = a.FirstDnsServerAddress;
            while let Some(da) = d.as_ref() {
                if let Some(addr) = sockaddr_v4(&da.Address) {
                    dns.push(addr);
                }
                d = da.Next;
            }
            let mac = (a.PhysicalAddressLength == 6)
                .then(|| {
                    let b = &a.PhysicalAddress;
                    Mac([b[0], b[1], b[2], b[3], b[4], b[5]])
                })
                .filter(Mac::is_unicast);
            out.push(IfInfo {
                index: a.Anonymous1.Anonymous.IfIndex,
                if_type: a.IfType,
                up: a.OperStatus == IfOperStatusUp,
                mac,
                ipv4,
                gateway,
                dns,
                name: a.FriendlyName.to_string().unwrap_or_default(),
            });
            p = a.Next;
        }
    }
    Ok(out)
}

/// # Safety
/// `sa.lpSockaddr` must be null or point to a valid socket address of
/// `iSockaddrLength` bytes.
unsafe fn sockaddr_v4(sa: &SOCKET_ADDRESS) -> Option<Ipv4Addr> {
    // SAFETY: guaranteed by the caller; length checked before the cast.
    unsafe {
        let raw: &SOCKADDR = sa.lpSockaddr.as_ref()?;
        if raw.sa_family != AF_INET || (sa.iSockaddrLength as usize) < size_of::<SOCKADDR_IN>() {
            return None;
        }
        let v4 = &*sa.lpSockaddr.cast::<SOCKADDR_IN>();
        Some(Ipv4Addr::from(u32::from_be(v4.sin_addr.S_un.S_addr)))
    }
}

/// Pause between two requests. Windows timers round it up to about 15 ms, so
/// a /24 takes about 4 s to send.
const ARP_SPACING: Duration = Duration::from_millis(10);

/// Sends an ARP request to each target and returns the ones that answered.
pub async fn arp_sweep(
    targets: Vec<Ipv4Addr>,
    src: Ipv4Addr,
    concurrency: usize,
) -> Vec<(Ipv4Addr, Mac)> {
    let permits = Arc::new(Semaphore::new(concurrency));
    // Dropped with this future, which takes back what is not sent yet.
    let mut tasks = JoinSet::new();
    for ip in targets.into_iter().filter(|ip| *ip != src) {
        // A burst of broadcasts drowns other traffic on Wi-Fi, including our
        // own pings, which then read as packet loss.
        tokio::time::sleep(ARP_SPACING).await;
        let permits = permits.clone();
        tasks.spawn(async move {
            let _permit = permits.acquire_owned().await.ok()?;
            tokio::task::spawn_blocking(move || send_arp(ip, src))
                .await
                .ok()
                .flatten()
                .map(|mac| (ip, mac))
        });
    }
    let mut found = Vec::new();
    while let Some(done) = tasks.join_next().await {
        found.extend(done.ok().flatten());
    }
    found
}

/// One blocking ARP request (resolves from cache when fresh).
pub fn send_arp(ip: Ipv4Addr, src: Ipv4Addr) -> Option<Mac> {
    let mut mac = [0u8; 8];
    let mut len = mac.len() as u32;
    // SAFETY: `mac` has `len` writable bytes; addresses are in network byte order.
    let rc = unsafe {
        SendARP(
            u32::from_ne_bytes(ip.octets()),
            u32::from_ne_bytes(src.octets()),
            mac.as_mut_ptr().cast(),
            &mut len,
        )
    };
    (rc == NO_ERROR.0 && len == 6)
        .then(|| Mac([mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]]))
        .filter(Mac::is_unicast)
}

/// IPv4 neighbors the OS believes are reachable or recently were, and those
/// set by hand.
pub fn neighbor_table() -> io::Result<Vec<Neighbor>> {
    let mut table: *mut MIB_IPNET_TABLE2 = std::ptr::null_mut();
    // SAFETY: on success the API allocates `table`; freed with FreeMibTable below.
    unsafe {
        let rc = GetIpNetTable2(AF_INET, &mut table);
        if rc != NO_ERROR {
            return Err(io::Error::from_raw_os_error(rc.0 as i32));
        }
        let t = &*table;
        let rows = std::slice::from_raw_parts(t.Table.as_ptr(), t.NumEntries as usize);
        let mut out = Vec::new();
        for r in rows {
            let state_ok = [
                NlnsReachable,
                NlnsStale,
                NlnsDelay,
                NlnsProbe,
                NlnsPermanent,
            ]
            .contains(&r.State);
            if !state_ok || r.PhysicalAddressLength != 6 || r.Address.si_family != AF_INET {
                continue;
            }
            let b = &r.PhysicalAddress;
            let mac = Mac([b[0], b[1], b[2], b[3], b[4], b[5]]);
            if !mac.is_unicast() {
                continue;
            }
            let ip = Ipv4Addr::from(u32::from_be(r.Address.Ipv4.sin_addr.S_un.S_addr));
            out.push(Neighbor {
                if_index: r.InterfaceIndex,
                ip: IpAddr::V4(ip),
                mac,
                reachable: r.State == NlnsReachable,
                // Both fields of the union are the same kind of number.
                confirmed: Duration::from_millis(r.ReachabilityTime.LastReachable.into()),
                fixed: r.State == NlnsPermanent,
            });
        }
        FreeMibTable(table.cast());
        Ok(out)
    }
}
