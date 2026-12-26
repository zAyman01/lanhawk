//! A web server for tests: one closure answers every request.

use native_tls::Identity;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket};
use tokio_native_tls::TlsAcceptor;

/// Certificate and key, made for these tests only.
pub type Pem = (&'static [u8], &'static [u8]);

pub const ROUTER: Pem = (
    include_bytes!("../tests/fixtures/tls/router.pem"),
    include_bytes!("../tests/fixtures/tls/router.key"),
);
/// Another certificate for the same key.
pub const RENEWED: Pem = (
    include_bytes!("../tests/fixtures/tls/router-renewed.pem"),
    include_bytes!("../tests/fixtures/tls/router.key"),
);
pub const OTHER: Pem = (
    include_bytes!("../tests/fixtures/tls/other.pem"),
    include_bytes!("../tests/fixtures/tls/other.key"),
);

pub fn ok(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

pub fn status(line: &str) -> String {
    format!("HTTP/1.1 {line}\r\nContent-Length: 0\r\n\r\n")
}

/// A port that is closed, and that no other test can open while the socket
/// lives.
pub fn closed_port() -> (TcpSocket, u16) {
    let taken = TcpSocket::new_v4().unwrap();
    taken.bind(([127, 0, 0, 1], 0).into()).unwrap();
    let port = taken.local_addr().unwrap().port();
    (taken, port)
}

/// Starts a server on localhost; `answer` gets each request as text and
/// returns the whole reply.
pub async fn serve(
    tls: Option<Pem>,
    answer: impl Fn(&str) -> String + Send + Sync + 'static,
) -> u16 {
    start(tls, answer).await.0
}

/// Like `serve`, with the number of connections made.
pub async fn counted(
    answer: impl Fn(&str) -> String + Send + Sync + 'static,
) -> (u16, Arc<AtomicUsize>) {
    start(None, answer).await
}

async fn start(
    tls: Option<Pem>,
    answer: impl Fn(&str) -> String + Send + Sync + 'static,
) -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let acceptor = tls.map(|(cert, key)| {
        let identity = Identity::from_pkcs8(cert, key).unwrap();
        TlsAcceptor::from(native_tls::TlsAcceptor::new(identity).unwrap())
    });
    let connections = Arc::new(AtomicUsize::new(0));
    let (answer, count) = (Arc::new(answer), connections.clone());
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            let (answer, acceptor) = (answer.clone(), acceptor.clone());
            tokio::spawn(async move {
                match acceptor {
                    None => talk(tcp, &*answer).await,
                    // A client that refuses the certificate ends here.
                    Some(a) => {
                        if let Ok(s) = a.accept(tcp).await {
                            talk(s, &*answer).await;
                        }
                    }
                }
            });
        }
    });
    (port, connections)
}

async fn talk(mut s: impl crate::net::Stream, answer: &(dyn Fn(&str) -> String + Send + Sync)) {
    let mut buf = Vec::new();
    loop {
        // One whole request: head, then as many bytes as it announces.
        let end = loop {
            let text = String::from_utf8_lossy(&buf);
            if let Some(head) = text.find("\r\n\r\n") {
                let length: usize = text[..head]
                    .lines()
                    .filter_map(|l| l.split_once(':'))
                    .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
                    .map_or(0, |(_, v)| v.trim().parse().unwrap());
                if buf.len() >= head + 4 + length {
                    break head + 4 + length;
                }
            }
            match s.read_buf(&mut buf).await {
                Ok(n) if n > 0 => {}
                _ => return,
            }
        };
        let request = String::from_utf8_lossy(&buf[..end]).into_owned();
        buf.drain(..end);
        let reply = answer(&request);
        if s.write_all(reply.as_bytes()).await.is_err() || s.flush().await.is_err() {
            return;
        }
        if reply.contains("Connection: close") {
            let _ = s.shutdown().await;
            return;
        }
    }
}
