//! Small plain-HTTP client for the gateway: no redirects, no proxy, capped
//! bodies, short timeouts.

use crate::RouterError;
use reqwest::{Client, RequestBuilder, StatusCode};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(3);

pub fn client() -> Result<Client, RouterError> {
    Client::builder()
        .user_agent(concat!("Lanhawk/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(TIMEOUT)
        .build()
        .map_err(|e| RouterError::Protocol(e.to_string()))
}

/// Status and body, read up to `max` bytes; a longer body is an error.
pub async fn send(req: RequestBuilder, max: usize) -> Result<(StatusCode, String), RouterError> {
    let mut resp = req
        .send()
        .await
        .map_err(|e| RouterError::Unreachable(e.without_url().to_string()))?;
    let status = resp.status();
    let mut body = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| RouterError::Unreachable(e.without_url().to_string()))?
    {
        if body.len() + chunk.len() > max {
            return Err(RouterError::Protocol("reply too large".into()));
        }
        body.extend_from_slice(&chunk);
    }
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}
