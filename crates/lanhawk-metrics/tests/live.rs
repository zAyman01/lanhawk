//! Probes against the real network. Run with `-- --ignored`.
#![cfg(windows)]

use lanhawk_core::{SampleKind, Timestamp};
use lanhawk_metrics::probe::ProbeTargets;
use lanhawk_metrics::win::Prober;

#[tokio::test]
#[ignore = "needs internet access"]
async fn live_ping_round_has_public_targets() {
    let mut p = Prober::default();
    let samples = p
        .ping_round(&ProbeTargets::default(), Timestamp::now())
        .await;
    let targets: Vec<_> = samples.iter().map(|s| s.target.as_str()).collect();
    assert_eq!(targets, ["1.1.1.1", "8.8.8.8"]);
    assert!(samples.iter().all(|s| s.kind == SampleKind::Ping));
    assert!(samples.iter().any(|s| s.ms.is_some()), "{samples:?}");
    eprintln!("{samples:?}");
}

#[tokio::test]
#[ignore = "needs internet access"]
async fn live_dns_round_answers() {
    let mut p = Prober::default();
    let samples = p
        .dns_round(&ProbeTargets::default(), Timestamp::now())
        .await;
    let one = samples.iter().find(|s| s.target == "1.1.1.1").unwrap();
    assert!(one.ms.is_some_and(|ms| ms < 2000.0), "{samples:?}");
    eprintln!("{samples:?}");
}
