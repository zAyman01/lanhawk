//! Minimal DNS client for timing: one `A` query, header-only response check.
//! Responses come from the network, so parsing is bounds-checked and never panics.

use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::time::Instant;

/// Popular name, cached by most resolvers: measures the resolver round trip.
pub const PROBE_NAME: &str = "cloudflare.com";
pub const DNS_TIMEOUT: Duration = Duration::from_secs(2);

/// Builds a recursive `A`/`IN` query. `None` for an invalid name.
pub fn build_query(txid: u16, name: &str) -> Option<Vec<u8>> {
    if name.is_empty() || name.len() > 253 {
        return None;
    }
    let mut q = Vec::with_capacity(18 + name.len());
    q.extend_from_slice(&txid.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 1, 0, 1]);
    Some(q)
}

/// RCODE of a response to `txid`, or `None` if it is not one.
pub fn check_response(resp: &[u8], txid: u16) -> Option<u8> {
    let header = resp.get(..12)?;
    if u16::from_be_bytes([header[0], header[1]]) != txid || header[2] & 0x80 == 0 {
        return None;
    }
    Some(header[3] & 0x0f)
}

/// Time for `server` to answer, in ms. `None` if lost or refused.
pub async fn time_query(server: SocketAddr, timeout: Duration) -> Option<f64> {
    let bind: SocketAddr = if server.is_ipv4() {
        "0.0.0.0:0".parse().ok()?
    } else {
        "[::]:0".parse().ok()?
    };
    let sock = UdpSocket::bind(bind).await.ok()?;
    let txid = random_txid();
    let query = build_query(txid, PROBE_NAME)?;
    let start = Instant::now();
    sock.send_to(&query, server).await.ok()?;
    let wait = async {
        let mut buf = [0u8; 512];
        loop {
            let (n, from) = sock.recv_from(&mut buf).await.ok()?;
            if from != server {
                continue;
            }
            match check_response(buf.get(..n)?, txid) {
                Some(0 | 3) => return Some(start.elapsed().as_secs_f64() * 1000.0),
                Some(_) => return None,
                None => continue,
            }
        }
    };
    tokio::time::timeout(timeout, wait).await.ok().flatten()
}

fn random_txid() -> u16 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(Instant::now()) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use tokio::net::UdpSocket;

    #[test]
    fn query_bytes() {
        assert_eq!(
            build_query(0x1234, "a.bc").unwrap(),
            vec![
                0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0, 1, b'a', 2, b'b', b'c', 0, 0, 1, 0,
                1
            ]
        );
    }

    #[test]
    fn query_rejects_bad_names() {
        let long_label = "a".repeat(64);
        let long_name = ["a".repeat(63).as_str(); 3].join(".") + "." + &"a".repeat(62);
        assert_eq!(long_name.len(), 254);
        for n in ["", "a..b", long_label.as_str(), long_name.as_str()] {
            assert!(build_query(1, n).is_none(), "{n}");
        }
    }

    #[test]
    fn response_checks() {
        let mut ok = [0u8; 12];
        ok[0] = 0x12;
        ok[1] = 0x34;
        ok[2] = 0x80;
        ok[3] = 0x03;
        assert_eq!(check_response(&ok, 0x1234), Some(3));
        assert_eq!(check_response(&ok, 0x1235), None);
        assert_eq!(check_response(&ok[..11], 0x1234), None);
        let mut q = ok;
        q[2] = 0;
        assert_eq!(check_response(&q, 0x1234), None);
    }

    proptest! {
        #[test]
        fn check_response_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..2048), txid: u16) {
            let _ = check_response(&bytes, txid);
        }
    }

    #[tokio::test]
    async fn time_query_against_loopback_fake() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = [0u8; 512];
            let (n, from) = server.recv_from(&mut buf).await.unwrap();
            buf[2] |= 0x80;
            server.send_to(&buf[..n], from).await.unwrap();
        });
        let ms = time_query(addr, Duration::from_secs(2))
            .await
            .expect("answered");
        assert!(ms < 1000.0);
    }

    #[tokio::test]
    async fn dns_timeout_is_lost() {
        let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = silent.local_addr().unwrap();
        let start = std::time::Instant::now();
        assert_eq!(time_query(addr, Duration::from_millis(200)).await, None);
        assert!(start.elapsed() < Duration::from_secs(1));
        drop(silent);
    }
}
