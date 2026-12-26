#![cfg(windows)]

//! Looks at the real gateway; no login is sent. Run with
//! `cargo test -p lanhawk-router --test live -- --ignored --nocapture`.

use lanhawk_core::AdapterKind;
use lanhawk_router::detect;
use lanhawk_scan::win::{NetworkGate, Scanner};
use std::time::Instant;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a real router"]
async fn live_detection() {
    let gate = NetworkGate::new(Default::default());
    Scanner::new(gate.clone()).look().await;
    let networks = gate.networks();
    let gateway = networks.first().expect("no confirmed gateway").gateway;
    let t = Instant::now();
    let d = detect(&gateway).await;
    eprintln!("detection in {:?}: {d:#?}", t.elapsed());
    assert_eq!(d.adapters.last().unwrap().kind, AdapterKind::Passive);
}
