//! Recognizes the gateway and picks the adapter for it.

use crate::{GatewayInfo, http, igd, snmp};
use lanhawk_core::{AdapterKind, DetectedAdapter};
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::time::timeout;

const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_PAGE: usize = 256 * 1024;

/// Probes the gateway with every adapter; most confident first. `Passive` is
/// always the last entry.
pub async fn detect(gw: &GatewayInfo) -> Vec<DetectedAdapter> {
    let (luci, dropbear, sys, wan) = tokio::join!(
        has_luci(gw.ip),
        has_dropbear(gw.ip),
        snmp::probe((gw.ip, snmp::PORT).into()),
        igd::discover(gw.ip),
    );
    let mut out = Vec::new();
    if luci || dropbear {
        out.push(DetectedAdapter {
            kind: AdapterKind::Openwrt,
            confidence: if luci { 0.9 } else { 0.5 },
            needs_credentials: true,
            detail: Some(
                if luci {
                    "LuCI web interface"
                } else {
                    "Dropbear SSH"
                }
                .into(),
            ),
        });
    }
    if let Some(descr) = sys {
        out.push(DetectedAdapter {
            kind: AdapterKind::Snmp,
            confidence: 0.6,
            needs_credentials: false,
            detail: Some(descr),
        });
    }
    if let Some(s) = wan {
        out.push(DetectedAdapter {
            kind: AdapterKind::UpnpIgd,
            confidence: 0.4,
            needs_credentials: false,
            detail: s.model,
        });
    }
    out.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    out.push(DetectedAdapter {
        kind: AdapterKind::Passive,
        confidence: 0.0,
        needs_credentials: false,
        detail: None,
    });
    out
}

fn is_luci(page: &str) -> bool {
    page.contains("/cgi-bin/luci") || page.contains("LuCI - Lua Configuration Interface")
}

/// OpenWrt's web interface: its start page points at `/cgi-bin/luci`.
async fn has_luci(ip: Ipv4Addr) -> bool {
    let Ok(client) = http::client() else {
        return false;
    };
    matches!(
        http::send(client.get(format!("http://{ip}/")), MAX_PAGE).await,
        Ok((_, page)) if is_luci(&page)
    )
}

/// Dropbear is OpenWrt's SSH server; other small routers use it too.
async fn has_dropbear(ip: Ipv4Addr) -> bool {
    let banner = async {
        let mut s = TcpStream::connect((ip, 22)).await.ok()?;
        let mut buf = [0u8; 64];
        let n = s.read(&mut buf).await.ok()?;
        Some(buf[..n].starts_with(b"SSH-2.0-dropbear"))
    };
    timeout(PROBE_TIMEOUT, banner)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub kind: AdapterKind,
    /// OpenWrt was recognized but has no login, so something lesser is used.
    pub wants_login: bool,
}

/// The adapter to use: the user's override, else the one with a saved login,
/// else the most confident one that works without a login.
pub fn choose(
    detected: &[DetectedAdapter],
    login: Option<AdapterKind>,
    forced: Option<AdapterKind>,
) -> Choice {
    let kind = forced.or(login).unwrap_or_else(|| {
        detected
            .iter()
            .find(|d| !d.needs_credentials)
            .map_or(AdapterKind::Passive, |d| d.kind)
    });
    let openwrt_seen = detected.iter().any(|d| d.kind == AdapterKind::Openwrt);
    Choice {
        kind,
        wants_login: openwrt_seen
            && login != Some(AdapterKind::Openwrt)
            && forced.is_none_or(|f| f == AdapterKind::Openwrt),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AdapterKind::*;

    fn d(kind: AdapterKind, confidence: f64, needs_credentials: bool) -> DetectedAdapter {
        DetectedAdapter {
            kind,
            confidence,
            needs_credentials,
            detail: None,
        }
    }

    fn pick(login: Option<AdapterKind>, forced: Option<AdapterKind>) -> (AdapterKind, bool) {
        let seen = [
            d(Openwrt, 0.9, true),
            d(UpnpIgd, 0.4, false),
            d(Passive, 0.0, false),
        ];
        let c = choose(&seen, login, forced);
        (c.kind, c.wants_login)
    }

    #[test]
    fn without_login_the_best_free_adapter_is_used() {
        assert_eq!(pick(None, None), (UpnpIgd, true));
    }

    #[test]
    fn saved_login_and_override_win() {
        assert_eq!(pick(Some(Openwrt), None), (Openwrt, false));
        // The login's adapter is used even if this probe missed it.
        assert_eq!(pick(Some(Snmp), None), (Snmp, true));
        assert_eq!(pick(Some(Openwrt), Some(Passive)), (Passive, false));
        assert_eq!(pick(None, Some(Openwrt)), (Openwrt, true));
    }

    #[test]
    fn nothing_detected_is_passive() {
        let c = choose(&[], None, None);
        assert_eq!((c.kind, c.wants_login), (Passive, false));
    }

    #[test]
    fn luci_page_recognized() {
        let page = r#"<meta http-equiv="refresh" content="0; URL=cgi-bin/luci/" /><a href="/cgi-bin/luci/">LuCI</a>"#;
        assert!(is_luci(page));
        assert!(!is_luci("<title>TP-Link</title>"));
    }
}
