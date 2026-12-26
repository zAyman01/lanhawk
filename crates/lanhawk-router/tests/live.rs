#![cfg(windows)]

//! Looks at the real gateway; no login is sent. Run with
//! `cargo test -p lanhawk-router --test live -- --ignored --nocapture`.

use lanhawk_core::AdapterKind;
use lanhawk_router::{GatewayInfo, detect};
use lanhawk_scan::win::Scanner;
use std::net::IpAddr;
use std::time::Instant;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a real router"]
async fn live_detection() {
    let (scanner, _partials) = Scanner::start().await.unwrap();
    let report = scanner.sweep().await;
    let ip = scanner
        .gateways()
        .into_iter()
        .find_map(|ip| match ip {
            IpAddr::V4(ip) => Some(ip),
            IpAddr::V6(_) => None,
        })
        .expect("no gateway");
    let mac = report
        .observations
        .iter()
        .find(|o| o.ip == IpAddr::V4(ip))
        .expect("the gateway did not answer")
        .mac;
    let t = Instant::now();
    let d = detect(&GatewayInfo { ip, mac }).await;
    eprintln!("detection in {:?}: {d:#?}", t.elapsed());
    assert_eq!(d.adapters.last().unwrap().kind, AdapterKind::Passive);
}
