#![cfg(windows)]

//! Scans the network this PC is on, whatever the user answered in the app:
//! run it only where you may. `cargo test -p lanhawk-scan -- --ignored`.

use lanhawk_core::ObservationSource;
use lanhawk_scan::win::{NetworkGate, Scanner};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "scans a real LAN"]
async fn live_sweep_finds_gateway() {
    let gate = NetworkGate::new(Default::default());
    let scanner = Arc::new(Scanner::new(gate.clone()));
    scanner.look().await;
    let gws = scanner.gateways();
    assert!(!gws.is_empty(), "no gateway found");
    let networks = gate.networks();
    assert!(!networks.is_empty(), "gateway not confirmed: ping it first");
    for n in networks {
        gate.set_answer(n.gateway, true);
    }
    let (tx, mut reports) = mpsc::channel(64);
    let running = scanner.clone();
    let task = tokio::spawn(async move { running.run(|| Duration::ZERO, tx).await });
    // What the listeners hear during the first sweep names the second.
    let mut sweeps = Vec::new();
    while sweeps.len() < 2 {
        let report = reports.recv().await.expect("the scanner ended");
        if report.complete_sweep {
            sweeps.push(report);
        }
    }
    task.abort();
    let report = &sweeps[1];
    eprintln!("{} devices, gateways {gws:?}", report.observations.len());
    for o in &report.observations {
        eprintln!(
            "  {} {} {:?} {:?} {:?}",
            o.mac, o.ip, o.hostname, o.type_hint.device_type, o.source
        );
    }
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
