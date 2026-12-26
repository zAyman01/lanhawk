//! Wake-on-LAN packets.

use crate::subnet::Ipv4Net;
use lanhawk_core::Mac;
use std::net::Ipv4Addr;

/// The discard port, where nothing answers.
pub const PORT: u16 = 9;

/// Six `FF` bytes, then the address sixteen times.
pub fn magic_packet(mac: Mac) -> [u8; 102] {
    let mut p = [0xff; 102];
    for chunk in p[6..].as_chunks_mut::<6>().0 {
        chunk.copy_from_slice(&mac.0);
    }
    p
}

/// The subnet's own broadcast address: unlike 255.255.255.255 it leaves
/// through the right network card.
pub fn broadcast(net: Ipv4Net) -> Ipv4Addr {
    let hosts = u32::MAX.checked_shr(u32::from(net.prefix)).unwrap_or(0);
    Ipv4Addr::from(u32::from(net.addr) | hosts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_is_sync_bytes_then_sixteen_addresses() {
        let mac = Mac([0x00, 0x11, 0x22, 0x33, 0x44, 0x55]);
        let p = magic_packet(mac);
        assert_eq!(p[..6], [0xff; 6]);
        assert_eq!(p[6..], mac.0.repeat(16)[..]);
    }

    #[test]
    fn broadcast_of_common_and_edge_prefixes() {
        let of = |addr: &str, prefix| {
            broadcast(Ipv4Net {
                addr: addr.parse().unwrap(),
                prefix,
            })
            .to_string()
        };
        assert_eq!(of("192.168.1.37", 24), "192.168.1.255");
        assert_eq!(of("10.20.130.5", 22), "10.20.131.255");
        assert_eq!(of("10.0.0.1", 32), "10.0.0.1");
        assert_eq!(of("10.0.0.1", 0), "255.255.255.255");
    }
}
