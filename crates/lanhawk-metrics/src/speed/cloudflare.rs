//! Cloudflare speed test endpoints, the development default (spec 4.3).
//!
//! Release gate: Cloudflare's terms for distributed third-party apps must be
//! confirmed before public release; M-Lab ndt7 is the fallback.

use super::SpeedTestServer;
use bytes::Bytes;
use futures_util::StreamExt;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::time::{Instant, interval};

const DOWN_URL: &str = "https://speed.cloudflare.com/__down";
const UP_URL: &str = "https://speed.cloudflare.com/__up";
const UPLOAD_CHUNK: usize = 64 * 1024;
/// How often upload progress is copied into the caller's counter.
const UPLOAD_SYNC: Duration = Duration::from_millis(50);

#[derive(Debug, Clone)]
pub struct CloudflareServer {
    client: reqwest::Client,
}

fn io_err(e: reqwest::Error) -> io::Error {
    io::Error::other(e)
}

fn check(resp: reqwest::Response) -> io::Result<reqwest::Response> {
    let status = resp.status();
    if status.is_success() {
        Ok(resp)
    } else {
        Err(io::Error::other(format!("HTTP {}", status.as_u16())))
    }
}

impl CloudflareServer {
    pub fn new() -> io::Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(concat!("Lanhawk/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(5))
            .read_timeout(Duration::from_secs(10))
            .pool_max_idle_per_host(8)
            .build()
            .map_err(io_err)?;
        Ok(CloudflareServer { client })
    }
}

impl SpeedTestServer for CloudflareServer {
    fn name(&self) -> &str {
        "Cloudflare"
    }

    async fn latency(&self) -> io::Result<Duration> {
        let start = Instant::now();
        let resp = self
            .client
            .get(format!("{DOWN_URL}?bytes=0"))
            .send()
            .await
            .map_err(io_err)?;
        let elapsed = start.elapsed();
        // Drain the (empty) body so the connection returns to the pool.
        check(resp)?.bytes().await.map_err(io_err)?;
        Ok(elapsed)
    }

    async fn download(&self, bytes: u64, counter: &AtomicU64) -> io::Result<()> {
        let resp = self
            .client
            .get(format!("{DOWN_URL}?bytes={bytes}"))
            .send()
            .await
            .map_err(io_err)?;
        let mut body = check(resp)?.bytes_stream();
        while let Some(chunk) = body.next().await {
            counter.fetch_add(chunk.map_err(io_err)?.len() as u64, Ordering::Relaxed);
        }
        Ok(())
    }

    async fn upload(&self, bytes: u64, counter: &AtomicU64) -> io::Result<()> {
        // The body stream must be 'static, so it counts into its own atomic,
        // copied into `counter` while the request runs.
        let sent = Arc::new(AtomicU64::new(0));
        let zeros = Bytes::from(vec![0u8; UPLOAD_CHUNK]);
        let body = futures_util::stream::unfold((bytes, sent.clone()), move |(left, sent)| {
            let zeros = zeros.clone();
            async move {
                if left == 0 {
                    return None;
                }
                let n = left.min(UPLOAD_CHUNK as u64);
                sent.fetch_add(n, Ordering::Relaxed);
                Some((
                    Ok::<_, io::Error>(zeros.slice(..n as usize)),
                    (left - n, sent),
                ))
            }
        });
        let request = self
            .client
            .post(UP_URL)
            .header(reqwest::header::CONTENT_LENGTH, bytes)
            .body(reqwest::Body::wrap_stream(body))
            .send();
        tokio::pin!(request);
        let mut synced = 0;
        let mut sync = || {
            let now = sent.load(Ordering::Relaxed);
            counter.fetch_add(now - synced, Ordering::Relaxed);
            synced = now;
        };
        let mut tick = interval(UPLOAD_SYNC);
        loop {
            tokio::select! {
                r = &mut request => {
                    sync();
                    check(r.map_err(io_err)?)?;
                    return Ok(());
                }
                _ = tick.tick() => sync(),
            }
        }
    }
}
