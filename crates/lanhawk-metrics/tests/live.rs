//! Probes against the real network. Run with `-- --ignored`.
#![cfg(windows)]

use lanhawk_core::{SampleKind, Timestamp};
use lanhawk_metrics::probe::ProbeTargets;
use lanhawk_metrics::win::{Prober, dns_round};

#[test]
#[ignore = "needs a PC that answers its own pings"]
fn live_this_pc_answers_itself() {
    use lanhawk_metrics::win::{PING_TIMEOUT, icmp};

    let rtt = icmp::ping(std::net::Ipv4Addr::LOCALHOST, PING_TIMEOUT).unwrap();
    assert!(rtt.is_some_and(|t| t <= PING_TIMEOUT), "{rtt:?}");
}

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

/// The system measures the wait in coarse steps, so when a ping goes out must
/// not matter: a slow host would lose pings that were answered.
#[tokio::test]
#[ignore = "needs a network"]
async fn live_unanswered_pings_wait_the_full_timeout() {
    use lanhawk_metrics::win::{PING_TIMEOUT, icmp};
    use std::net::Ipv4Addr;
    use std::time::{Duration, Instant};

    // Reserved for documentation: nobody answers.
    let nobody = Ipv4Addr::new(192, 0, 2, 1);
    let mut pings = Vec::new();
    for _ in 0..20 {
        pings.push(tokio::task::spawn_blocking(move || {
            let start = Instant::now();
            let answer = icmp::ping(nobody, PING_TIMEOUT).unwrap();
            (answer, start.elapsed())
        }));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for p in pings {
        let (answer, waited) = p.await.unwrap();
        assert_eq!(answer, None);
        assert!(waited >= PING_TIMEOUT, "gave up after {waited:?}");
    }
    // A round itself is over in time for the next one.
    let start = Instant::now();
    let targets = ProbeTargets {
        gateway: Some(nobody),
        ..ProbeTargets::default()
    };
    let samples = Prober::default()
        .ping_round(&targets, Timestamp::now())
        .await;
    assert_eq!(samples[0].ms, None);
    let took = start.elapsed();
    assert!(took < Duration::from_secs(1), "{took:?}");
}

#[tokio::test]
#[ignore = "needs internet access"]
async fn live_dns_round_answers() {
    let samples = dns_round(&ProbeTargets::default(), Timestamp::now()).await;
    let one = samples.iter().find(|s| s.target == "1.1.1.1").unwrap();
    assert!(one.ms.is_some_and(|ms| ms < 2000.0), "{samples:?}");
    eprintln!("{samples:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs internet access; sends real speed test traffic"]
async fn live_cloudflare_speed_test() {
    use lanhawk_metrics::speed::cloudflare::CloudflareServer;
    use lanhawk_metrics::speed::{SpeedTestConfig, run};
    use std::sync::Arc;
    use tokio_util::sync::CancellationToken;

    // Proves the pipeline end to end on a few MB, not a full-size test:
    // 2 streams, 2 MB requests, 2 s phases.
    let config = SpeedTestConfig {
        latency_probes: 5,
        streams: 2,
        phase: std::time::Duration::from_secs(2),
        warmup: std::time::Duration::from_millis(500),
        request_bytes: 2_000_000,
        ..SpeedTestConfig::default()
    };
    let server = Arc::new(CloudflareServer::new().unwrap());
    let m = run(server, &config, 1, CancellationToken::new(), |_| {})
        .await
        .unwrap();
    eprintln!(
        "down {:.1} Mbps, up {:.1} Mbps, latency {:.1} ms, loaded {:.1} ms",
        m.down_bps / 1e6,
        m.up_bps / 1e6,
        m.latency_ms,
        m.loaded_latency_ms
    );
    assert!(m.down_bps > 0.0 && m.up_bps > 0.0);
}
