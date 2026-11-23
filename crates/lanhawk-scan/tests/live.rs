#![cfg(windows)]

//! Needs a real LAN. Run with `cargo test -p lanhawk-scan -- --ignored`.

use lanhawk_core::ObservationSource;
use lanhawk_scan::win::Scanner;
use std::time::Instant;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a real LAN"]
async fn live_sweep_finds_gateway() {
    let (scanner, _partials) = Scanner::start().await.unwrap();
    let t = Instant::now();
    let report = scanner.sweep().await;
    let took = t.elapsed();
    let gws = scanner.gateways();
    eprintln!(
        "sweep: {} devices in {took:?}, gateways {gws:?}",
        report.observations.len()
    );
    for o in &report.observations {
        eprintln!("  {} {} {:?} {:?}", o.mac, o.ip, o.hostname, o.source);
    }
    assert!(report.complete_sweep);
    assert!(!gws.is_empty(), "no gateway found");
    assert!(
        report.observations.iter().any(|o| gws.contains(&o.ip)),
        "gateway not in sweep"
    );
    assert!(
        report
            .observations
            .iter()
            .any(|o| o.source == ObservationSource::SelfAdapter)
    );
}
