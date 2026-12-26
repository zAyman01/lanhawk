//! Connections to one port of the gateway, encrypted or not.
//!
//! Home routers make their own certificates, so no authority can vouch for
//! them. Trust starts at the first login instead: the public key seen then is
//! saved with it, and a different one is refused before anything is sent.

use crate::RouterError;
use crate::ber::{Reader, SEQUENCE};
use native_tls::Protocol;
use sha2::{Digest, Sha256};
use std::io;
use std::net::SocketAddr;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;

pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

#[derive(Debug, Clone)]
enum Security {
    Plain,
    Tls { pinned: Option<String> },
}

#[derive(Debug, Clone)]
pub struct Endpoint {
    pub addr: SocketAddr,
    security: Security,
}

pub fn down(e: impl std::fmt::Display) -> RouterError {
    RouterError::Unreachable(e.to_string())
}

/// A failed connection attempt to `port`.
pub fn refused(e: &io::Error, port: u16) -> RouterError {
    if e.kind() == io::ErrorKind::ConnectionRefused {
        RouterError::Closed(port)
    } else {
        down(e)
    }
}

pub fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The public key inside a certificate (RFC 5280 4.1). A router that renews
/// its certificate keeps the key, so a pin on the key outlives it.
fn public_key(certificate: &[u8]) -> Option<&[u8]> {
    const VERSION: u8 = 0xa0;
    let mut fields = Reader(certificate).seq()?.seq()?;
    let (tag, _) = fields.next()?;
    if tag == VERSION {
        fields.next()?;
    }
    // After the serial number: signature, issuer, validity, subject.
    for _ in 0..4 {
        fields.expect(SEQUENCE)?;
    }
    fields.expect(SEQUENCE)
}

fn fingerprint(certificate: &[u8]) -> Option<String> {
    Some(format!(
        "tls-sha256:{}",
        hex(Sha256::digest(public_key(certificate)?))
    ))
}

impl Endpoint {
    pub fn plain(addr: SocketAddr) -> Endpoint {
        Endpoint {
            addr,
            security: Security::Plain,
        }
    }

    /// Encrypted. `None` accepts the first key it sees and keeps to it.
    pub fn tls(addr: SocketAddr, pinned: Option<String>) -> Endpoint {
        Endpoint {
            addr,
            security: Security::Tls { pinned },
        }
    }

    /// The router's key, once seen.
    pub fn pinned(&self) -> Option<String> {
        match &self.security {
            Security::Plain => None,
            Security::Tls { pinned } => pinned.clone(),
        }
    }

    pub async fn connect(&mut self) -> Result<Box<dyn Stream>, RouterError> {
        let tcp = TcpStream::connect(self.addr)
            .await
            .map_err(|e| refused(&e, self.addr.port()))?;
        tcp.set_nodelay(true).map_err(down)?;
        let Security::Tls { pinned } = &mut self.security else {
            return Ok(Box::new(tcp));
        };
        let tls = |e: native_tls::Error| RouterError::Protocol(e.to_string());
        let connector = native_tls::TlsConnector::builder()
            // The pinned key below decides, not an authority or a name.
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true)
            .use_sni(false)
            .min_protocol_version(Some(Protocol::Tlsv12))
            .build()
            .map_err(tls)?;
        let stream = tokio_native_tls::TlsConnector::from(connector)
            .connect(&self.addr.ip().to_string(), tcp)
            .await
            .map_err(tls)?;
        let seen = stream
            .get_ref()
            .peer_certificate()
            .ok()
            .flatten()
            .and_then(|c| fingerprint(&c.to_der().ok()?))
            .ok_or_else(|| RouterError::Protocol("no usable certificate".into()))?;
        if *pinned.get_or_insert_with(|| seen.clone()) != seen {
            return Err(RouterError::HostKeyChanged);
        }
        Ok(Box::new(stream))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{self, OTHER, RENEWED, ROUTER};
    use proptest::prelude::*;
    use tokio::io::AsyncWriteExt;

    fn at(port: u16) -> SocketAddr {
        ([127, 0, 0, 1], port).into()
    }

    #[tokio::test]
    async fn first_key_is_kept_and_a_renewed_certificate_still_matches() {
        let port = fake::serve(Some(ROUTER), |_| fake::ok("")).await;
        let mut e = Endpoint::tls(at(port), None);
        assert_eq!(e.pinned(), None);
        e.connect().await.unwrap();
        let pin = e.pinned().unwrap();
        assert!(pin.starts_with("tls-sha256:"), "{pin}");
        e.connect().await.unwrap();
        let renewed = fake::serve(Some(RENEWED), |_| fake::ok("")).await;
        Endpoint::tls(at(renewed), Some(pin))
            .connect()
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn another_key_is_refused() {
        let port = fake::serve(Some(ROUTER), |_| fake::ok("")).await;
        let mut e = Endpoint::tls(at(port), None);
        e.connect().await.unwrap();
        let other = fake::serve(Some(OTHER), |_| fake::ok("")).await;
        let r = Endpoint::tls(at(other), e.pinned()).connect().await;
        assert_eq!(r.err(), Some(RouterError::HostKeyChanged));
    }

    #[tokio::test]
    async fn never_falls_back_to_plain_text() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            s.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n")
                .await
                .unwrap();
        });
        let r = Endpoint::tls(at(port), None).connect().await;
        assert!(matches!(r.err(), Some(RouterError::Protocol(_))));
    }

    #[tokio::test]
    async fn closed_port_is_named() {
        let (_taken, port) = fake::closed_port();
        let r = Endpoint::plain(at(port)).connect().await;
        assert_eq!(r.err(), Some(RouterError::Closed(port)));
    }

    proptest! {
        #[test]
        fn certificates_never_panic(b in proptest::collection::vec(any::<u8>(), 0..200)) {
            let _ = public_key(&b);
        }
    }
}
