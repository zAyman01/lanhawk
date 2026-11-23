//! Talks to the real WLAN service. Run by hand:
//! `cargo test -p lanhawk-wifi --test live -- --ignored --nocapture`

#[cfg(windows)]
#[test]
#[ignore = "needs a Wi-Fi adapter and location permission"]
fn live_snapshot() {
    let status = lanhawk_wifi::win::snapshot(false);
    println!("{}", serde_json::to_string_pretty(&status).unwrap());
}

#[cfg(windows)]
#[test]
#[ignore = "needs a Wi-Fi adapter and location permission"]
fn live_scan_then_snapshot() {
    let _ = lanhawk_wifi::win::snapshot(true);
    std::thread::sleep(std::time::Duration::from_secs(5));
    let status = lanhawk_wifi::win::snapshot(false);
    println!("{}", serde_json::to_string_pretty(&status).unwrap());
}
