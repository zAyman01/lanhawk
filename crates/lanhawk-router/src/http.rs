//! Small HTTP client for one port of the gateway: no redirects, no proxy,
//! capped bodies, short timeouts. It is bound to an address, so nothing a
//! router answers can send it elsewhere.

use crate::RouterError;
use crate::net::{Endpoint, down};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Bytes;
use hyper::client::conn::http1::{self, SendRequest};
use hyper::header::{CONTENT_TYPE, HOST, HeaderMap, HeaderValue, USER_AGENT};
use hyper::{Request, StatusCode};
use hyper_util::rt::TokioIo;
use std::time::Duration;
use tokio::time::{Instant, timeout};

const TIMEOUT: Duration = Duration::from_secs(5);
/// Small web servers drop idle connections without notice.
const REUSE_FOR: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: String,
}

impl Reply {
    /// A header's text, or nothing.
    pub fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
    }
}

pub fn get(path: &str) -> Result<Request<String>, RouterError> {
    Request::get(path)
        .body(String::new())
        .map_err(|e| RouterError::Protocol(e.to_string()))
}

pub fn post(
    path: &str,
    content_type: &'static str,
    body: String,
) -> Result<Request<String>, RouterError> {
    Request::post(path)
        .header(CONTENT_TYPE, content_type)
        .body(body)
        .map_err(|e| RouterError::Protocol(e.to_string()))
}

#[derive(Debug)]
pub struct Client {
    endpoint: Endpoint,
    open: Option<(SendRequest<Full<Bytes>>, Instant)>,
}

impl Client {
    pub fn new(endpoint: Endpoint) -> Client {
        Client {
            endpoint,
            open: None,
        }
    }

    /// The key of an encrypted router page, once seen.
    pub fn pinned(&self) -> Option<String> {
        self.endpoint.pinned()
    }

    /// Sends a request and reads the reply, up to `max` bytes; a longer body
    /// is an error.
    pub async fn send(&mut self, req: Request<String>, max: usize) -> Result<Reply, RouterError> {
        timeout(TIMEOUT, self.exchange(req, max))
            .await
            .map_err(|_| down("timed out"))?
    }

    async fn connect(&mut self) -> Result<SendRequest<Full<Bytes>>, RouterError> {
        let stream = self.endpoint.connect().await?;
        let (sender, connection) = http1::handshake(TokioIo::new(stream)).await.map_err(down)?;
        // Ends when the router closes the connection or `sender` is dropped.
        tokio::spawn(async move {
            let _ = connection.await;
        });
        Ok(sender)
    }

    async fn exchange(
        &mut self,
        mut req: Request<String>,
        max: usize,
    ) -> Result<Reply, RouterError> {
        let addr = self.endpoint.addr;
        let host = if matches!(addr.port(), 80 | 443) {
            addr.ip().to_string()
        } else {
            addr.to_string()
        };
        let headers = req.headers_mut();
        headers.insert(HOST, HeaderValue::from_str(&host).map_err(down)?);
        headers.insert(
            USER_AGENT,
            HeaderValue::from_static(concat!("Lanhawk/", env!("CARGO_PKG_VERSION"))),
        );
        let kept = match self.open.take() {
            Some((mut s, used)) if used.elapsed() < REUSE_FOR => s.ready().await.ok().map(|()| s),
            _ => None,
        };
        let mut sender = match kept {
            Some(s) => s,
            None => self.connect().await?,
        };
        let reply = sender
            .send_request(req.map(|b| Full::new(Bytes::from(b))))
            .await
            .map_err(down)?;
        let (head, body) = reply.into_parts();
        let body = Limited::new(body, max).collect().await.map_err(|e| {
            if e.is::<LengthLimitError>() {
                RouterError::Protocol("reply too large".into())
            } else {
                down(e)
            }
        })?;
        self.open = Some((sender, Instant::now()));
        Ok(Reply {
            status: head.status,
            headers: head.headers,
            body: String::from_utf8_lossy(&body.to_bytes()).into_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{self, ROUTER};
    use std::sync::atomic::Ordering;

    fn client(port: u16) -> Client {
        Client::new(Endpoint::plain(([127, 0, 0, 1], port).into()))
    }

    #[tokio::test]
    async fn reads_status_headers_and_body() {
        let port = fake::serve(None, |req| {
            assert!(
                req.starts_with("POST /a?b=1 HTTP/1.1\r\n") && req.ends_with("\r\n\r\nx=y"),
                "{req}"
            );
            "HTTP/1.1 302 Found\r\nServer: tiny\r\nLocation: http://10.0.0.9/\r\n\
             Content-Length: 2\r\n\r\nok"
                .into()
        })
        .await;
        let req = post("/a?b=1", "text/plain", "x=y".into()).unwrap();
        // The redirect is reported, not followed.
        let r = client(port).send(req, 100).await.unwrap();
        assert_eq!((r.status.as_u16(), r.body.as_str()), (302, "ok"));
        assert_eq!((r.header("server"), r.header("missing")), ("tiny", ""));
    }

    #[tokio::test]
    async fn one_connection_serves_requests_in_a_row() {
        for (close, connections) in [(false, 1), (true, 3)] {
            let (port, seen) = fake::counted(move |_| {
                let extra = if close { "Connection: close\r\n" } else { "" };
                format!("HTTP/1.1 200 OK\r\n{extra}Content-Length: 1\r\n\r\n.")
            })
            .await;
            let mut c = client(port);
            for _ in 0..3 {
                c.send(get("/").unwrap(), 10).await.unwrap();
            }
            assert_eq!(seen.load(Ordering::SeqCst), connections);
        }
    }

    #[tokio::test]
    async fn an_idle_connection_is_not_used_again() {
        let (port, seen) = fake::counted(|_| fake::ok(".")).await;
        let mut c = client(port);
        c.send(get("/").unwrap(), 10).await.unwrap();
        c.open.as_mut().unwrap().1 -= REUSE_FOR;
        c.send(get("/").unwrap(), 10).await.unwrap();
        assert_eq!(seen.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn oversized_body_is_refused() {
        let port = fake::serve(None, |_| fake::ok(&"x".repeat(200))).await;
        let r = client(port).send(get("/").unwrap(), 100).await;
        assert_eq!(
            r.err(),
            Some(RouterError::Protocol("reply too large".into()))
        );
    }

    #[tokio::test]
    async fn works_over_tls() {
        let port = fake::serve(Some(ROUTER), |_| fake::ok("secret")).await;
        let mut c = Client::new(Endpoint::tls(([127, 0, 0, 1], port).into(), None));
        let r = c.send(get("/").unwrap(), 100).await.unwrap();
        assert_eq!(r.body, "secret");
        assert!(c.pinned().is_some());
    }

    #[test]
    fn a_path_cannot_carry_headers() {
        assert!(get("/x\r\nInjected: 1").is_err());
    }
}
