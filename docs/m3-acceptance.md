# M3 acceptance: per-app usage

Milestone M3 (spec section 8): ETW per-app usage with hourly and daily views. Plan: `docs/superpowers/plans/2026-11-24-m3-usage.md`.

## CI gate

Run on `m3-usage` at `16e231d` plus the `Cargo.lock` update below, Windows 11 Home 10.0.26300. The first run failed `cargo deny check`: new advisories RUSTSEC-2026-0650 and RUSTSEC-2026-0659 in `serde_json` 1.0.154 (which parses IPC frames in the helper) and a yanked `pin-project-lite` 0.2.18. `cargo update -p serde_json -p pin-project-lite` (1.0.157, 0.2.19) fixed both; the full gate then passed:

| Check | Result |
|---|---|
| `pnpm --dir ui build` | pass |
| `cargo fmt --all --check` | pass |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | pass |
| `cargo test --workspace --locked` | pass |
| `cargo deny check` | advisories, bans, licenses, sources ok |

## Live tests (elevated)

`cargo test -p lanhawk-usage --test live -- --ignored --nocapture --test-threads 1` from an elevated terminal:

| Test | Result |
|---|---|
| `kernel_network_events_counted` | pass: 31 events handled; 389 bytes in for a 389-byte response |
| `loopback_not_counted` | pass: 0 bytes in, 0 bytes out |
| `stale_session_replaced` | pass |
| `drain_names_this_process` | pass: test exe named with 389 bytes in, 60 bytes out; other apps (Chrome, WebView2) named alongside |
| `stopped_session_is_detected` | pass |

## Manual checks

| Check | Target | Measured | Result |
|---|---|---|---|
| Transfer: adapter byte delta vs the app's bytes in (see below) | within 5% | 50 MB download: `curl.exe` 50,073,920 in, adapter 52,064,029: 3.82% under (TCP/IP headers); 0.148% over the HTTP body (TLS) | pass |
| Helper CPU during a fast download | under 5% of one core | 0.64% of one core over a 59 s, 200 MB download (debug build) | pass |
| Helper RAM | under 50 MB | 34.4 MB working set, 35.3 MB peak, 13.2 MB private (debug build) | pass |
| Restart the helper mid-download | no lost minutes beyond the restart | 20 MB at 300 KB/s, helper force-killed and restarted at 30 s: new session collecting 100 ms later; 17,851,735 of ~20.03 MB counted, ~7 s of traffic lost (the unflushed tally; flush is every 10 s and a kill skips the shutdown flush) | pass |
| App closed 10 min, then reopened | those minutes present | App closed 15:42:56–15:52:33 with a 5 MB download inside: helper recorded 5,012,897 for `curl.exe`; reopened Usage page shows the new total (315.8 MB) | pass |
| Helper stopped | Usage page shows the fallback state | Banner "Background service isn't running", status "Live only", Usage body "Usage history needs the background service"; after a restart the page reconnects and shows history | pass |

### How the manual checks ran

The helper ran as an elevated console helper (debug build) under a wrapper that could restart or stop it on request. App byte counts were read two ways: from `usage_hourly` in the dev database through a read-only SQLite connection (before and after each test, waiting 15 s for the 10 s flush), and from the Usage page text through WebView2 remote debugging (`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`). Cloudflare's `__down` answers 403 at `bytes=100000000` (90 MB is fine), so one request cannot fetch 200 MB; the accuracy run used one 50 MB request.

### Accuracy check method

The plan asked for ~1 GB. 200 MB gives the same answer: the 5% bound is relative, and 200 MB is far above the background traffic that pads the adapter count. Two ways, cheapest first:

- **No internet data:** copy a 200 MB file from another PC's share on the LAN. Compare the copying app's bytes in (Explorer copies land on `System`) with the adapter delta. Loopback is not counted, so the source must be another machine.
- **Internet:** `curl.exe -o NUL "https://speed.cloudflare.com/__down?bytes=50000000"` (repeat for more; one request is capped below 100 MB) and compare `curl.exe`'s bytes in. `-o NUL` writes nothing to disk.

Adapter delta: `(Get-NetAdapterStatistics | Measure-Object ReceivedBytes -Sum).Sum` before and after.
