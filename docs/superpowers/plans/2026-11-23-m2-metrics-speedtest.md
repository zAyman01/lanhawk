# M2: Metrics + Speed Test Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The helper probes latency, jitter, loss and DNS timing 24/7 (1 s while the Metrics page is visible, 10 s otherwise), stores them with hourly and daily rollups, and runs on-demand and scheduled speed tests with history. The app shows a live latency graph, DNS timing, a Wi-Fi panel with the location-permission flow, and a Speed page with an animated gauge, cancel, history and schedule.

**Architecture:** Pure logic (rolling window, probe schedule, DNS codec, speed-test runner, bufferbloat grade, Wi-Fi channel math) lives in OS-agnostic modules with unit tests. Windows-only code (ICMP, WLAN API) sits in `#[cfg(windows)]` modules. The same `Prober` runs in the helper (writes to the store) and in the app's fallback mode (live only), like M1's `Scanner`. The speed-test runner is generic over a `SpeedTestServer` trait so tests drive it with a fake server under paused tokio time; Cloudflare is the development default. Wi-Fi lives in the app only (spec 3: location permission is per-user).

**Tech Stack:** Rust 2024, tokio, tokio-util (`CancellationToken`), reqwest (`native-tls` → SChannel on Windows, `stream`), futures-util, windows (`Win32_NetworkManagement_IpHelper` ICMP, `Win32_NetworkManagement_WiFi`), proptest (dev); React + TypeScript, uPlot for charts, Framer Motion.

**Spec:** [docs/spec-v0.1.md](../../spec-v0.1.md) (sections 3, 3.3, 3.5, 3.6, 4.2, 4.3, 5, 6, 7, 8); [docs/requirements.md](../../requirements.md) FR-6 to FR-8, FR-24 (speed test schedule only). Conventions follow [the M1 plan](2026-11-23-m1-helper-discovery.md).

## Global Constraints

- Everything in M1's Global Constraints still holds (license, CI gate incl. `cargo deny check`, no `unsafe` in parsers, `// SAFETY:` on every FFI block, helper is the only DB opener, `Timestamp` = Unix ms UTC, 1 MiB frame cap).
- Probe targets: gateway, `1.1.1.1`, `8.8.8.8`, one configurable host. Cadence 1 s while the dashboard (Metrics page) is visible, 10 s otherwise, including when the app is closed.
- DNS resolution timing against the system resolver and public resolvers (`1.1.1.1`, `8.8.8.8`).
- Loss and jitter computed over a rolling 60 s window. Live latency graph updates at 1 Hz with no dropped frames.
- Wi-Fi (app, live only): SSID, band, channel, signal, link speed; nearby-network channel congestion. If location permission is denied, the panel explains why and offers a button to open the permission setting.
- Speed test: on demand and scheduled (default off), runs in the helper. Download, upload, latency, loaded latency with a bufferbloat grade. Server behind a `SpeedTestServer` trait; development default Cloudflare. Result within 10% of a reference test on the same link; cancel stops traffic within 1 s.
- **Release gate (not M2 work, do not drop):** confirm Cloudflare's terms allow use in a distributed third-party app; otherwise switch the default to M-Lab ndt7 and say so in onboarding.
- Retention: raw samples 7 days, hourly 90 days, daily forever.
- GUI: uPlot for live charts; chart updates batched on `requestAnimationFrame`; respect `prefers-reduced-motion`; screen-reader summary text on charts; idle UI under 1% CPU.
- IPC protocol version becomes `2` (new command and event variants are not readable by a v1 peer).
- No telemetry. The only outbound traffic M2 adds is ICMP/DNS probes to the listed targets and speed-test traffic to the speed-test server.

## Plan decisions (not in the spec; settled here)

- **Samples schema:** one row per probe: `samples(ts, target, kind, ms, jitter_ms, loss)`. `kind` is `ping` or `dns`. `ms` is `NULL` when the probe was lost. `jitter_ms` and `loss` (fraction 0..1) are the 60 s rolling values at that sample and are `NULL` for DNS rows. This replaces the spec 3.5 column list `rtt, jitter, loss, dns_ms` with an equivalent that has no always-null columns.
- **Target names:** ping targets `gateway`, `1.1.1.1`, `8.8.8.8`, and the custom host string as entered. DNS targets `system`, `1.1.1.1`, `8.8.8.8`. `gateway` and `system` resolve to the first IPv4 default gateway and the first IPv4 DNS server of the selected interfaces from the last sweep. Until the first sweep finishes they are skipped.
- **DNS probe:** a hand-built UDP `A` query for `cloudflare.com` (cached on most resolvers, so it measures resolver round trip, not recursion). Timeout 2 s. `NOERROR` and `NXDOMAIN` count as answered; no response, a wrong txid, or any other RCODE counts as lost. DNS runs every 10 s regardless of live mode.
- **ICMP:** `IcmpSendEcho`, IPv4 only, 32-byte payload, timeout 900 ms (must stay under the 1 s live cadence). A custom host that resolves to no IPv4 address yields a lost sample.
- **Live mode is a lease:** `SetLiveMode { on: true }` makes the helper probe at 1 s for 30 s. The app backend (not the UI) renews every 10 s while the UI says the Metrics page is visible, and sends `on: false` when it is not. A crashed or closed app therefore drops the helper back to 10 s within 30 s.
- **Rollups:** buckets are UTC hours and UTC days. Every hour (and at start) the helper recomputes the last 48 hours and last 3 days with `INSERT OR REPLACE`, so a late or repeated run is harmless, then prunes. Daily averages are weighted by answered probes.
- **Reply caps:** `SamplesRange` spans at most 10 minutes and returns at most 4000 rows (newest kept). `SampleRollups` spans at most 7 days hourly or 400 days daily and returns at most 3000 rows. The custom host is at most 100 chars. With these caps a worst-case reply stays under the 1 MiB frame (tested).
- **Speed test method:** latency = median of 20 sequential tiny requests (time to response headers on a kept-alive connection). Download and upload each run 6 parallel streams for 10 s, each stream looping 25 MB requests; throughput = bytes counted from 2 s to 10 s divided by 8 s. Loaded latency = median of latency probes sent every 250 ms during both load phases. Upload bytes are counted as chunks are handed to the HTTP body (64 KiB chunks).
- **Bufferbloat grade** from `loaded - idle` latency: `< 5 ms` A+, `< 30` A, `< 60` B, `< 200` C, `< 400` D, else F.
- **Schedule:** `speedtest_every_hours ∈ {1, 3, 6, 12, 24}` or off. The helper checks every 60 s and runs when the newest stored test (any trigger) is at least that old. A helper restart therefore does not trigger an extra run.
- **Settings storage:** one JSON row `settings('settings', <json>)`; unknown or unparsable JSON falls back to defaults. The full Settings page is M5; M2 puts the custom host on the Metrics page and the schedule on the Speed page.
- **Fallback mode:** the app runs the `Prober` in-process (no custom host, no history). Speed tests, settings changes and history need the helper and are refused with the M1 `NEEDS_SERVICE` message.
- **Wi-Fi refresh:** while the Metrics page is visible the app backend reads Wi-Fi every 2 s and requests a fresh scan (`WlanScan`) every 30 s, and pushes the result as the Tauri event `lanhawk://wifi`. `ERROR_ACCESS_DENIED` (5) from any WLAN call means location permission is denied; `ERROR_SERVICE_NOT_ACTIVE` (1062) or no interface means no Wi-Fi adapter.
- **Out of M2:** Overview page sparkline (M5 polish), onboarding speed-test notice (M5), M-Lab ndt7 (release gate only).

## Review Focus

1. **A large history request:** a 10-minute raw range or a 7-day hourly range with a 100-char custom host must still fit one 1 MiB frame, or the app's request dies with a protocol error. Tests: `samples_reply_worst_case_fits_frame`, `rollups_reply_worst_case_fits_frame` in Task 4.
2. **App killed while the Metrics page is open:** the helper must not stay at 1 s probing forever. Test: `live_lease_expires_after_30s` in Task 8.
3. **Cancel mid-test, or a second Start while one runs:** traffic stops within 1 s; the second start is rejected, not run in parallel. Tests: `cancel_stops_traffic_within_1s` in Task 6, `second_start_rejected` in Task 8.
4. **No internet / gateway gone / resolver silent / server unreachable:** probes record lost samples (loss 1.0, no jitter, no panic); a speed test against a dead server ends `Failed`, never hangs. Tests: `all_lost_window_reports_full_loss_no_jitter` in Task 2, `dns_timeout_is_lost` in Task 2, `unreachable_server_fails_run` in Task 6.
5. **Location permission denied, or a desktop with no Wi-Fi adapter:** the Wi-Fi panel explains and offers the settings button; the rest of the Metrics page works. Test: `error_codes_map_to_status` in Task 9; manual check in Task 14.

---

## File Structure

```
crates/lanhawk-core/src/
  metrics.rs      Sample, SampleKind, SampleRollup, RollupBucket, target consts, reply caps
  speed.rs        SpeedTest, SpeedPhase, SpeedTrigger, Grade, bufferbloat_grade, SpeedTestProgress, SpeedTestOutcome
  settings.rs     Settings, SPEEDTEST_INTERVALS, PROBE_HOST_MAX
  event.rs        (modify) Sample, SpeedTestProgress, SpeedTestDone variants
crates/lanhawk-metrics/src/
  lib.rs
  window.rs       RollingWindow
  schedule.rs     ProbeSchedule, Due
  probe.rs        ProbeTargets, ping_sample, dns_sample
  dns.rs          build_query, check_response, time_query
  speed/mod.rs    SpeedTestServer trait, SpeedTestConfig, Measured, RunError, run
  speed/cloudflare.rs  CloudflareServer (reqwest)
  win/mod.rs      #[cfg(windows)] Prober
  win/icmp.rs     ping()
crates/lanhawk-metrics/tests/live.rs   #[ignore] probes + Cloudflare against the real network
crates/lanhawk-store/src/
  migrations.rs   (modify) migration 2
  samples.rs      insert_samples, samples
  rollups.rs      rollup_and_prune, rollups
  speedtests.rs   insert_speed_test, speed_tests, last_speed_test_at
  settings.rs     settings, set_settings
crates/lanhawk-ipc/src/{protocol.rs,validate.rs}   (modify) v2 commands
crates/lanhawk-scan/src/{subnet.rs,win/iphlp.rs,win/mod.rs}  (modify) DNS servers on IfInfo, Scanner::dns_servers
crates/lanhawk-helper/src/
  metrics.rs      LiveLease, metrics loop, rollup timer
  speed.rs        SpeedControl, schedule_due, scheduler loop
  handlers.rs, runtime.rs  (modify)
crates/lanhawk-wifi/src/
  lib.rs          Band, WifiLink, WifiNetwork, ChannelLoad, WifiSnapshot, WifiStatus, pure helpers
  win.rs          #[cfg(windows)] snapshot()
crates/lanhawk-app/src/
  backend.rs, fallback.rs, commands.rs, alerts.rs, main.rs  (modify)
  wifi.rs         Wi-Fi watcher task
ui/src/
  api.ts, types.ts, format.ts, App.tsx  (modify)
  metrics.ts, speed.ts, settings.ts, wifi.ts   stores
  live.ts         useLiveMode()
  pages/Metrics.tsx, pages/Speed.tsx
  components/{LatencyChart.tsx,ProbeTiles.tsx,DnsTiles.tsx,HistoryChart.tsx,ProbeHostInput.tsx,
              WifiPanel.tsx,SpeedGauge.tsx,SpeedHistory.tsx,ScheduleSelect.tsx,Chart.tsx}
```

---

### Task 1: Core metric, speed and settings types

**Files:**
- Create: `crates/lanhawk-core/src/{metrics.rs,speed.rs,settings.rs}`
- Modify: `crates/lanhawk-core/src/{lib.rs,event.rs}`

**Interfaces:**
- Produces (all `Serialize, Deserialize, Debug, Clone, PartialEq`; enums `rename_all = "snake_case"`; data-carrying enums adjacently tagged `tag = "type", content = "data"` like `Event`):
  - `metrics.rs`: `pub enum SampleKind { Ping, Dns }` (also `Copy, Eq, Hash`); `pub struct Sample { pub ts: Timestamp, pub target: String, pub kind: SampleKind, pub ms: Option<f64>, pub jitter_ms: Option<f64>, pub loss: Option<f64> }`; `pub enum RollupBucket { Hour, Day }` (`Copy, Eq`); `pub struct SampleRollup { pub start: Timestamp, pub target: String, pub kind: SampleKind, pub count: u32, pub lost: u32, pub avg_ms: Option<f64>, pub min_ms: Option<f64>, pub max_ms: Option<f64>, pub avg_jitter_ms: Option<f64> }`; `pub const TARGET_GATEWAY: &str = "gateway"; pub const TARGET_SYSTEM_DNS: &str = "system"; pub const PUBLIC_TARGETS: [&str; 2] = ["1.1.1.1", "8.8.8.8"]; pub const SAMPLES_REPLY_MAX: usize = 4000; pub const ROLLUPS_REPLY_MAX: usize = 3000;`
  - `speed.rs`: `pub enum SpeedPhase { Latency, Download, Upload }`; `pub enum SpeedTrigger { Manual, Scheduled }`; `pub enum Grade { APlus, A, B, C, D, F }`; `pub fn bufferbloat_grade(idle_ms: f64, loaded_ms: f64) -> Grade`; `pub struct SpeedTest { pub id: i64, pub ts: Timestamp, pub down_bps: f64, pub up_bps: f64, pub latency_ms: f64, pub loaded_latency_ms: f64, pub grade: Grade, pub server: String, pub trigger: SpeedTrigger }`; `pub struct SpeedTestProgress { pub run: u64, pub phase: SpeedPhase, pub fraction: f32, pub current_bps: Option<f64>, pub latency_ms: Option<f64> }`; `pub enum SpeedTestOutcome { Finished { run: u64, result: SpeedTest }, Failed { run: u64, reason: String }, Cancelled { run: u64 } }`.
  - `settings.rs`: `#[derive(Default)] pub struct Settings { #[serde(default)] pub probe_host: Option<String>, #[serde(default)] pub speedtest_every_hours: Option<u32> }`; `pub const SPEEDTEST_INTERVALS: [u32; 5] = [1, 3, 6, 12, 24]; pub const PROBE_HOST_MAX: usize = 100;`
  - `Event` gains `Sample(Sample)`, `SpeedTestProgress(SpeedTestProgress)`, `SpeedTestDone(SpeedTestOutcome)`. `Event` loses its `Eq` derive (it now holds `f64`). Fix the exhaustive `match` in `crates/lanhawk-app/src/alerts.rs` (new variants → `None`) and anything else the compiler flags.
  - `lib.rs` re-exports all of the above.

- [ ] **Step 1: Write failing tests.**
  - `speed.rs` `grade_thresholds`: `(10.0, 14.9)` → `APlus`; `(10.0, 15.0)` → `A`; `(10.0, 39.9)` → `A`; `(10.0, 40.0)` → `B`; `(10.0, 70.0)` → `C`; `(10.0, 210.0)` → `D`; `(10.0, 410.0)` → `F`; `(10.0, 5.0)` (loaded below idle) → `APlus`.
  - `event.rs` `sample_event_json_shape`: `Event::Sample(Sample{ts: Timestamp(1), target: "gateway".into(), kind: SampleKind::Ping, ms: None, jitter_ms: None, loss: Some(1.0)})` → `{"type":"sample","data":{"ts":1,"target":"gateway","kind":"ping","ms":null,"jitter_ms":null,"loss":1.0}}`.
  - `settings.rs` `settings_missing_fields_default`: `serde_json::from_str::<Settings>("{}")` == `Settings::default()`.
  - `speed.rs` `outcome_json_shape`: `SpeedTestOutcome::Cancelled{run: 4}` → `{"type":"cancelled","data":{"run":4}}`; `Grade::APlus` → `"a_plus"`.
- [ ] **Step 2: Run** `cargo test -p lanhawk-core`. Expected: compile FAIL.
- [ ] **Step 3: Implement** the types and `bufferbloat_grade` (increase = `(loaded - idle).max(0.0)`, thresholds in Plan decisions).
- [ ] **Step 4: Run** `cargo test -p lanhawk-core && cargo check --workspace --all-targets`. Expected: pass.
- [ ] **Step 5: Commit** `feat(core): metric, speed test and settings types`.

### Task 2: Metrics pure logic: window, schedule, samples, DNS codec

**Files:**
- Create: `crates/lanhawk-metrics/src/{window.rs,schedule.rs,probe.rs,dns.rs}`
- Modify: `crates/lanhawk-metrics/src/lib.rs`, `crates/lanhawk-metrics/Cargo.toml` (deps: `lanhawk-core`, `tokio` with `net,time`, `tracing`; dev: `proptest`, `tokio` with `macros,rt-multi-thread,net,time`)

**Interfaces:**
- Consumes: Task 1 `Sample`, `SampleKind`.
- Produces:
  - `window.rs`: `pub const WINDOW_MS: i64 = 60_000;` `pub struct RollingWindow` with `pub fn new(span_ms: i64) -> Self`, `pub fn push(&mut self, ts: Timestamp, rtt_ms: Option<f64>)` (evicts points with `ts <= newest - span_ms`), `pub fn loss(&self) -> Option<f64>` (lost / total, `None` when empty), `pub fn jitter(&self) -> Option<f64>` (mean absolute difference between consecutive answered RTTs in arrival order, skipping lost ones; `None` with fewer than 2 answered).
  - `schedule.rs`: `pub const LIVE_PING: Duration = 1 s; pub const IDLE_PING: Duration = 10 s; pub const DNS_EVERY: Duration = 10 s;` `pub struct Due { pub ping: bool, pub dns: bool }`; `#[derive(Default)] pub struct ProbeSchedule`; `pub fn due(&mut self, now: tokio::time::Instant, live: bool) -> Due`: first call → both due; afterwards a kind is due when `now - last >= interval - 50 ms`; marks what it returns as taken. Switching from idle to live makes ping due on the next 1 s tick.
  - `probe.rs`: `#[derive(Debug, Clone, Default, PartialEq)] pub struct ProbeTargets { pub gateway: Option<Ipv4Addr>, pub system_dns: Option<Ipv4Addr>, pub custom: Option<String> }`; `#[derive(Default)] pub struct ProbeWindows(HashMap<String, RollingWindow>)` with `pub fn ping_sample(&mut self, target: &str, at: Timestamp, rtt_ms: Option<f64>) -> Sample` (pushes, then fills `jitter_ms`/`loss` from that target's window) and `pub fn retain(&mut self, targets: &[&str])` (drops windows of targets no longer probed); `pub fn dns_sample(target: &str, at: Timestamp, ms: Option<f64>) -> Sample` (jitter/loss `None`).
  - `dns.rs`: `pub const PROBE_NAME: &str = "cloudflare.com"; pub const DNS_TIMEOUT: Duration = 2 s;` `pub fn build_query(txid: u16, name: &str) -> Option<Vec<u8>>` (RD set, QDCOUNT 1, QTYPE A, QCLASS IN; `None` if a label is empty or > 63 bytes or the name > 253 bytes); `pub fn check_response(resp: &[u8], txid: u16) -> Option<u8>` (RCODE when `len >= 12`, txid matches and QR = 1; else `None`); `pub async fn time_query(server: SocketAddr, timeout: Duration) -> Option<f64>` (binds `0.0.0.0:0`, random txid, ignores datagrams that fail `check_response`, answered = RCODE 0 or 3, returns elapsed ms).

- [ ] **Step 1: Write failing tests.**
  - `window.rs`:
    - `loss_and_jitter_basic`: push 10, 20, None, 15 at t=0,1000,2000,3000 → `loss == Some(0.25)`, `jitter == Some(7.5)` (|20-10| + |15-20| over 2).
    - `evicts_older_than_span`: push lost at t=0, answered at t=60_000 → `loss == Some(0.0)`.
    - `all_lost_window_reports_full_loss_no_jitter`: 5 lost → `loss == Some(1.0)`, `jitter == None`.
  - `schedule.rs` (`#[tokio::test(start_paused = true)]`, advancing `tokio::time`):
    - `idle_pings_every_10s_live_every_1s`: idle over 30 s of 1 s ticks → 3 ping rounds (t=0,10,20) and 3 dns; then live for 5 s → 5 ping rounds, still DNS only at 10 s steps.
  - `probe.rs`: `ping_sample_carries_window_values`; `retain_drops_old_targets`.
  - `dns.rs`:
    - `query_bytes`: `build_query(0x1234, "a.bc")` == `[0x12,0x34,0x01,0x00, 0,1, 0,0, 0,0, 0,0, 1,b'a', 2,b'b',b'c', 0, 0,1, 0,1]`.
    - `query_rejects_bad_names`: `""`, `"a..b"`, 64-byte label, 254-byte name → `None`.
    - `response_checks`: txid mismatch → `None`; QR=0 → `None`; 11 bytes → `None`; valid header with RCODE 3 → `Some(3)`.
    - proptest `check_response_never_panics(bytes in vec(any::<u8>(), 0..2048), txid: u16)`.
    - `time_query_against_loopback_fake`: a task on `127.0.0.1:0` echoes the query back with QR set → `Some(ms)` with `ms < 1000.0`.
    - `dns_timeout_is_lost`: a loopback socket that never answers, timeout 200 ms → `None` within 1 s.
- [ ] **Step 2: Run** `cargo test -p lanhawk-metrics`. Expected: FAIL.
- [ ] **Step 3: Implement.** Bounds-checked slice access only in `check_response`; no `unsafe`.
- [ ] **Step 4: Run** it again. Expected: pass.
- [ ] **Step 5: Commit** `feat(metrics): rolling window, probe schedule, DNS timing`.

### Task 3: Store: samples, rollups, speed tests, settings

**Files:**
- Create: `crates/lanhawk-store/src/{samples.rs,rollups.rs,speedtests.rs,settings.rs}`
- Modify: `crates/lanhawk-store/src/{migrations.rs,lib.rs}`, `Cargo.toml` (dep: `serde_json`)

**Interfaces:**
- Consumes: Task 1 types.
- Produces (methods on `Store`, all `-> Result<_, StoreError>`):
  - `insert_samples(&mut self, samples: &[Sample]) -> Result<(), StoreError>` (one transaction).
  - `samples(&self, from: Timestamp, to: Timestamp) -> Result<Vec<Sample>, StoreError>`: `from <= ts <= to`, ascending by `ts`; when more than `SAMPLES_REPLY_MAX` match, keep the newest.
  - `rollup_and_prune(&mut self, now: Timestamp) -> Result<(), StoreError>` and `rollups(&self, bucket: RollupBucket, from: Timestamp, to: Timestamp) -> Result<Vec<SampleRollup>, StoreError>` (ascending by `start`, newest `ROLLUPS_REPLY_MAX` kept). `pub const RAW_KEEP_MS: i64 = 7 * 86_400_000; pub const HOURLY_KEEP_MS: i64 = 90 * 86_400_000;`
  - `insert_speed_test(&mut self, t: &SpeedTest) -> Result<SpeedTest, StoreError>` (ignores `t.id`, returns the row with its new id); `speed_tests(&self, limit: u32) -> Result<Vec<SpeedTest>, StoreError>` (newest first); `last_speed_test_at(&self) -> Result<Option<Timestamp>, StoreError>`.
  - `settings(&self) -> Result<Settings, StoreError>` (default when the row is missing or its JSON does not parse); `set_settings(&mut self, s: &Settings) -> Result<(), StoreError>`.

Migration 2:

```sql
CREATE TABLE samples (
  ts INTEGER NOT NULL, target TEXT NOT NULL, kind TEXT NOT NULL,
  ms REAL, jitter_ms REAL, loss REAL
);
CREATE INDEX samples_ts ON samples(ts);
CREATE TABLE samples_hourly (
  start INTEGER NOT NULL, target TEXT NOT NULL, kind TEXT NOT NULL,
  count INTEGER NOT NULL, lost INTEGER NOT NULL,
  avg_ms REAL, min_ms REAL, max_ms REAL, avg_jitter_ms REAL,
  PRIMARY KEY (start, target, kind)
);
CREATE TABLE samples_daily (
  start INTEGER NOT NULL, target TEXT NOT NULL, kind TEXT NOT NULL,
  count INTEGER NOT NULL, lost INTEGER NOT NULL,
  avg_ms REAL, min_ms REAL, max_ms REAL, avg_jitter_ms REAL,
  PRIMARY KEY (start, target, kind)
);
CREATE TABLE speedtests (
  id INTEGER PRIMARY KEY, ts INTEGER NOT NULL,
  down_bps REAL NOT NULL, up_bps REAL NOT NULL,
  latency_ms REAL NOT NULL, loaded_latency_ms REAL NOT NULL,
  grade TEXT NOT NULL, server TEXT NOT NULL, trigger TEXT NOT NULL
);
CREATE INDEX speedtests_ts ON speedtests(ts);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
```

`rollup_and_prune(now)`: `hour0 = now - now.rem_euclid(3_600_000)`. Recompute hourly rows for `[hour0 - 48 h, hour0)` from `samples` grouped by `ts / 3_600_000`, `target`, `kind` (`count = COUNT(*)`, `lost = SUM(ms IS NULL)`, `AVG/MIN/MAX(ms)`, `AVG(jitter_ms)`). Recompute daily rows for `[day0 - 3 d, day0)` from `samples_hourly` with `count`/`lost` summed, `min`/`max` of min/max, and `avg_ms`, `avg_jitter_ms` weighted by `count - lost`. Then delete `samples` older than `now - RAW_KEEP_MS` and `samples_hourly` older than `now - HOURLY_KEEP_MS`. One transaction. Enum columns are stored as their serde snake_case names.

- [ ] **Step 1: Write failing tests** (in each new module, `open_in_memory`):
  - `samples_roundtrip_and_range`: insert 3 samples (one lost), query a range that excludes one → 2, ascending, `None` preserved.
  - `samples_range_keeps_newest_4000`: insert 4100 at ts 0..4100 → 4000 rows, first ts 100.
  - `rollup_hourly_math`: pings `gateway` 10, 20, lost at ts 1_000, 2_000, 3_000 plus one at `3_600_000 + 5` → `rollup_and_prune(Timestamp(3_600_000 + 10))`; hourly for hour 0 is `count 3, lost 1, avg 15, min 10, max 20`; the current hour has no row.
  - `rollup_is_idempotent`: running it twice gives identical rows.
  - `daily_weights_by_answered`: hourly rows (count 10, lost 0, avg 10) and (count 10, lost 8, avg 100) in one day → daily `avg_ms == (10*10 + 100*2)/12`.
  - `prune_keeps_7_days_raw_and_90_days_hourly`.
  - `speed_tests_newest_first_and_last_at`: insert at ts 1, 3, 2 → order 3, 2, 1; `limit 2` → 2 rows; `last_speed_test_at == Some(3)`; grade and trigger round-trip.
  - `settings_default_roundtrip_and_garbage`: default when empty; round-trip; raw `UPDATE settings SET value='nope'` → default.
  - `migrate_is_idempotent` (existing, modify): `schema_version() == 2`.
- [ ] **Step 2: Run** `cargo test -p lanhawk-store`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** it again. Expected: pass.
- [ ] **Step 5: Commit** `feat(store): samples, rollups, retention, speed tests, settings`.

### Task 4: IPC protocol v2

**Files:**
- Modify: `crates/lanhawk-ipc/src/{protocol.rs,validate.rs}`, `crates/lanhawk-ipc/tests/pipe.rs` (only if the version bump breaks a fixture)

**Interfaces:**
- Consumes: Task 1 types.
- Produces:
  - `PROTOCOL_VERSION = 2`.
  - `Command` gains `SamplesRange { from: Timestamp, to: Timestamp }`, `SampleRollups { bucket: RollupBucket, from: Timestamp, to: Timestamp }`, `SetLiveMode { on: bool }`, `StartSpeedTest`, `CancelSpeedTest`, `SpeedTests { limit: u32 }`, `GetSettings`, `SetSettings(Settings)`.
  - `Reply` gains `Samples(Vec<Sample>)`, `Rollups(Vec<SampleRollup>)`, `SpeedTestStarted { run: u64 }`, `SpeedTests(Vec<SpeedTest>)`, `Settings(Settings)`. `Reply` and `ServerMsg` lose `Eq`.
  - `validate` rules: `SamplesRange` needs `from <= to` and `to - from <= 600_000`; `SampleRollups` needs `from <= to` and span `<= 7 d` for `Hour`, `<= 400 d` for `Day`; `SpeedTests.limit` in `1..=500`; `SetSettings` normalizes `probe_host` (trim; empty → `None`; at most `PROBE_HOST_MAX` chars; only ASCII alphanumerics, `.`, `-`, `:`; must not start with `-` or `.`) and requires `speedtest_every_hours` to be `None` or in `SPEEDTEST_INTERVALS`.

- [ ] **Step 1: Write failing tests.**
  - `validate.rs`: `samples_range_rules` (inverted rejected, 600_001 ms rejected, 600_000 ok); `rollup_range_rules` (8 d hourly rejected, 401 d daily rejected, 7 d hourly ok); `speed_tests_limit_rules` (0 and 501 rejected); `settings_rules` (`" router.lan "` → `Some("router.lan")`, `"   "` → `None`, `"-x"`, `"a b"`, `"http://x"`, 101 chars rejected, `"fe80::1"` ok, hours 2 rejected, 24 ok).
  - `protocol.rs`: `samples_reply_worst_case_fits_frame`: `serde_json::to_vec(&ServerMsg::Response{id: u64::MAX, result: Ok(Reply::Samples(v))})` where `v` is `SAMPLES_REPLY_MAX` samples with a 100-char target, `ts = i64::MAX`, and `ms`, `jitter_ms`, `loss` all `Some(-123.45678901234567)` → `len() < MAX_FRAME as usize`. `rollups_reply_worst_case_fits_frame`: same idea with `ROLLUPS_REPLY_MAX` rollups, all options `Some(-123.45678901234567)`, `count`/`lost = u32::MAX`.
  - `command_json_shape` (extend): `Command::SetLiveMode{on: true}` → `{"type":"set_live_mode","data":{"on":true}}`.
- [ ] **Step 2: Run** `cargo test -p lanhawk-ipc`. Expected: FAIL.
- [ ] **Step 3: Implement.** If a worst-case test fails, lower the cap constant in core, not the frame size.
- [ ] **Step 4: Run** `cargo test -p lanhawk-ipc && cargo check --workspace --all-targets`. Expected: pass. Until Tasks 8 and 10 land, the helper answers the new commands with `IpcError::Invalid("not supported yet")` and the app fallback with `NEEDS_SERVICE` (no `todo!()`).
- [ ] **Step 5: Commit** `feat(ipc): protocol v2 with metrics, speed test and settings commands`.

### Task 5: Windows probes

**Files:**
- Create: `crates/lanhawk-metrics/src/win/{mod.rs,icmp.rs}`, `crates/lanhawk-metrics/tests/live.rs`
- Modify: `crates/lanhawk-metrics/Cargo.toml` (`[target.'cfg(windows)'.dependencies] windows` with `Win32_Foundation`, `Win32_NetworkManagement_IpHelper`, `Win32_Networking_WinSock`), `crates/lanhawk-scan/src/subnet.rs` (`IfInfo.dns: Vec<Ipv4Addr>`; update fixtures), `crates/lanhawk-scan/src/win/iphlp.rs` (fill `dns` from `FirstDnsServerAddress`, IPv4 only), `crates/lanhawk-scan/src/win/mod.rs` (`Scanner::dns_servers()`)

**Interfaces:**
- Consumes: Task 2 (`ProbeTargets`, `ProbeWindows`, `dns_sample`, `time_query`, `PROBE_NAME`, `DNS_TIMEOUT`).
- Produces:
  - `lanhawk_scan::win::Scanner::dns_servers(&self) -> Vec<Ipv4Addr>`: DNS servers of the selected interfaces seen by the last sweep, in adapter order, deduplicated.
  - `lanhawk_metrics::win::icmp::ping(addr: Ipv4Addr, timeout: Duration) -> io::Result<Option<Duration>>`: blocking; `IcmpCreateFile` / `IcmpSendEcho` / `IcmpCloseHandle` (handle closed by a drop guard); reply buffer owned in a `Vec<u8>` sized `size_of::<ICMP_ECHO_REPLY>() + 32 + 8`; `Ok(None)` on timeout or a non-success status.
  - `pub const PING_TIMEOUT: Duration = Duration::from_millis(900);`
  - `pub struct Prober` (`Default`) with `pub async fn ping_round(&mut self, t: &ProbeTargets, at: Timestamp) -> Vec<Sample>` (targets `gateway`, `1.1.1.1`, `8.8.8.8`, custom; all pinged concurrently on `spawn_blocking`; custom resolved with `tokio::net::lookup_host((host, 0))` to the first IPv4; calls `ProbeWindows::retain` with this round's targets) and `pub async fn dns_round(&mut self, t: &ProbeTargets, at: Timestamp) -> Vec<Sample>` (targets `system` and the two public resolvers on port 53, concurrently).

- [ ] **Step 1: Write the smoke tests** in `tests/live.rs` (`#![cfg(windows)]`, each `#[ignore]`): `live_ping_round_has_public_targets` (round with no gateway → samples for `1.1.1.1` and `8.8.8.8`, at least one answered) and `live_dns_round_answers` (`1.1.1.1` answered under 2000 ms). Unit-test `subnet.rs` fixture changes still compile.
- [ ] **Step 2: Implement.**
- [ ] **Step 3: Run** `cargo test -p lanhawk-metrics -- --ignored live_` on the dev machine. Expected: pass. Record the median RTTs in the commit message.
- [ ] **Step 4: Run** `cargo test -p lanhawk-scan && cargo clippy -p lanhawk-metrics -p lanhawk-scan --all-targets -- -D warnings`. Expected: pass, clean.
- [ ] **Step 5: Commit** `feat(metrics): ICMP and DNS prober; scanner reports DNS servers`.

### Task 6: Speed test runner

**Files:**
- Create: `crates/lanhawk-metrics/src/speed/mod.rs`
- Modify: `crates/lanhawk-metrics/src/lib.rs`, `Cargo.toml` (deps: `tokio-util` for `CancellationToken`, `futures-util`; tokio features `sync`)

**Interfaces:**
- Consumes: Task 1 `SpeedPhase`, `SpeedTestProgress`.
- Produces:

```rust
pub trait SpeedTestServer: Send + Sync + 'static {
    fn name(&self) -> &str;
    /// One tiny request; time until response headers.
    fn latency(&self) -> impl Future<Output = io::Result<Duration>> + Send;
    /// Downloads `bytes`, adding each received chunk's length to `counter`.
    fn download(&self, bytes: u64, counter: &AtomicU64) -> impl Future<Output = io::Result<()>> + Send;
    /// Uploads `bytes`, adding each chunk handed to the transport to `counter`.
    fn upload(&self, bytes: u64, counter: &AtomicU64) -> impl Future<Output = io::Result<()>> + Send;
}
pub struct SpeedTestConfig { pub latency_probes: u32, pub streams: usize, pub phase: Duration,
    pub warmup: Duration, pub request_bytes: u64, pub loaded_probe_every: Duration, pub tick: Duration }
// Default: 20, 6, 10 s, 2 s, 25_000_000, 250 ms, 250 ms
pub struct Measured { pub down_bps: f64, pub up_bps: f64, pub latency_ms: f64, pub loaded_latency_ms: f64 }
pub enum RunError { Cancelled, Failed(String) }
pub async fn run<S: SpeedTestServer>(server: Arc<S>, cfg: &SpeedTestConfig, run: u64,
    cancel: CancellationToken, progress: impl FnMut(SpeedTestProgress) + Send) -> Result<Measured, RunError>;
```

Rules: latency phase fails the run (`Failed("speed test server unreachable")`) when more than half the probes error. Each load phase starts `streams` tasks that call `download`/`upload` with `request_bytes` in a loop until the phase deadline; a stream that errors before its first byte retries up to 3 times, then stops; if no stream ever counted a byte the run fails (`Failed("download failed")` / `Failed("upload failed")`). Every `tick` the runner emits progress (`fraction` = elapsed share of that phase; `current_bps` over the last 1 s). At the deadline, or on `cancel`, all stream and probe futures are dropped (that is what stops traffic). Throughput = `(bytes at phase end - bytes at warmup) * 8 / (phase - warmup)` in bits per second. Loaded latency = median of the probes taken during both load phases (fall back to idle latency if none answered).

- [ ] **Step 1: Write failing tests** with a `FakeServer` in the test module that serves `rate_bps` in 64 KiB chunks paced by `tokio::time::sleep`, has a configurable latency, can fail every call, and exposes its own `AtomicU64` of bytes actually served. All tests `#[tokio::test(start_paused = true)]`, config with `phase 2 s`, `warmup 500 ms`, `latency_probes 5`.
  - `measures_rate_within_5_percent`: fake at 100 Mbit/s down, 20 Mbit/s up, 15 ms latency → `down_bps` and `up_bps` within 5%; `latency_ms` within 1 ms of 15.
  - `loaded_latency_reflects_load`: fake whose latency is 15 ms idle and 80 ms while any transfer is active → `loaded_latency_ms` ≈ 80.
  - `cancel_stops_traffic_within_1s`: cancel 1 s into download → `Err(RunError::Cancelled)` returned within 1 s of the cancel; the fake's served-bytes counter does not grow after that.
  - `unreachable_server_fails_run`: every call errors at once → `Err(RunError::Failed(_))`, wrapped in `tokio::time::timeout(Duration::from_secs(30), ..)` to prove it does not hang.
  - `progress_phases_in_order`: phases seen are `Latency`, then `Download`, then `Upload`; `fraction` never decreases within a phase and stays in `0.0..=1.0`.
- [ ] **Step 2: Run** `cargo test -p lanhawk-metrics speed`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** it again. Expected: pass.
- [ ] **Step 5: Commit** `feat(metrics): speed test runner with cancel and bufferbloat inputs`.

### Task 7: Cloudflare speed test server

**Files:**
- Create: `crates/lanhawk-metrics/src/speed/cloudflare.rs`
- Modify: `crates/lanhawk-metrics/Cargo.toml` (`reqwest` with `default-features = false, features = ["native-tls", "stream"]`; `bytes`), `crates/lanhawk-metrics/tests/live.rs`, `deny.toml` (only if a new license must be allowed; name the crate in a comment)

**Interfaces:**
- Consumes: Task 6 trait.
- Produces: `pub struct CloudflareServer` with `pub fn new() -> io::Result<Self>` (one `reqwest::Client`, user agent `Lanhawk/<version>`, connect timeout 5 s, read timeout 10 s, `pool_max_idle_per_host(8)`), implementing `SpeedTestServer` with `name() == "Cloudflare"`:
  - `latency`: `GET https://speed.cloudflare.com/__down?bytes=0`, time until headers.
  - `download`: `GET https://speed.cloudflare.com/__down?bytes={n}`, stream the body with `bytes_stream()`, add each chunk length.
  - `upload`: `POST https://speed.cloudflare.com/__up` with `Body::wrap_stream` of `n` zero bytes in 64 KiB chunks, counting each chunk as the stream yields it.
  - Non-2xx status → `io::Error::other("HTTP <code>")`.

- [ ] **Step 1: Write the smoke test** `live_cloudflare_speed_test` (`#[ignore]`): `run(Arc::new(CloudflareServer::new()?), &SpeedTestConfig::default(), 1, token, |_| {})` → `Ok`, `down_bps > 0`, `up_bps > 0`.
- [ ] **Step 2: Implement.**
- [ ] **Step 3: Run** `cargo test -p lanhawk-metrics -- --ignored live_cloudflare_speed_test` and compare with speed.cloudflare.com in a browser on the same link. Expected: download and upload within 10% (spec 4.3 acceptance). Record both results in the commit message.
- [ ] **Step 4: Run** `cargo deny check && cargo clippy -p lanhawk-metrics --all-targets -- -D warnings`. Expected: clean.
- [ ] **Step 5: Commit** `feat(metrics): Cloudflare speed test server`.

### Task 8: Helper: metrics loop, live lease, rollups, speed tests, schedule, settings

**Files:**
- Create: `crates/lanhawk-helper/src/{metrics.rs,speed.rs}`
- Modify: `crates/lanhawk-helper/src/{handlers.rs,runtime.rs,main.rs}`, `Cargo.toml` (deps: `lanhawk-metrics`, `tokio-util`)

**Interfaces:**
- Consumes: Tasks 2, 3, 4, 5, 6, 7.
- Produces:
  - `metrics.rs`: `pub const LIVE_LEASE: Duration = Duration::from_secs(30);` `#[derive(Default)] pub struct LiveLease` with `pub fn renew(&self, now: tokio::time::Instant)`, `pub fn clear(&self)`, `pub fn is_live(&self, now: Instant) -> bool`. `pub async fn run(engine: SharedEngine, events: broadcast::Sender<Event>, lease: Arc<LiveLease>, targets: impl Fn() -> ProbeTargets + Send, shutdown: watch::Receiver<bool>)`: 1 s `interval` (`MissedTickBehavior::Skip`) → `ProbeSchedule::due` → rounds from `Prober` → `insert_samples` under the engine lock on `spawn_blocking` → broadcast `Event::Sample` per sample. Calls `rollup_and_prune(Timestamp::now())` at start and every hour.
  - `speed.rs`: `pub struct SpeedControl<S: SpeedTestServer = CloudflareServer>` (generic only so tests can use a stub server) with `pub fn new(rt: tokio::runtime::Handle, server: Arc<S>, engine: SharedEngine, events: broadcast::Sender<Event>) -> Arc<Self>`, `pub fn start(self: &Arc<Self>, trigger: SpeedTrigger) -> Result<u64, IpcError>` (`Err(IpcError::Invalid("a speed test is already running"))` while one runs; run ids count up from 1 per helper process), `pub fn cancel(&self)` (no-op when idle), `pub fn is_running(&self) -> bool`. The spawned run forwards progress as `Event::SpeedTestProgress`, saves a `Finished` result with `insert_speed_test` (grade from `bufferbloat_grade`, `server = server.name()`), and always ends with exactly one `Event::SpeedTestDone`. `pub fn schedule_due(last: Option<Timestamp>, every_hours: Option<u32>, now: Timestamp) -> bool`. `pub async fn run_schedule(control: Arc<SpeedControl>, settings: Arc<RwLock<Settings>>, engine: SharedEngine, shutdown)`: every 60 s, start a `Scheduled` run when due and not running.
  - `Handlers::new(engine, events, lease: Arc<LiveLease>, speed: Option<Arc<SpeedControl>>, settings: Arc<RwLock<Settings>>)` (`None` when `CloudflareServer::new` failed). New commands: `SamplesRange` → `Reply::Samples`; `SampleRollups` → `Reply::Rollups`; `SetLiveMode{on}` → renew or clear, `Reply::Ok`; `StartSpeedTest` → `Reply::SpeedTestStarted{run}`; `CancelSpeedTest` → `Reply::Ok`; `SpeedTests{limit}` → `Reply::SpeedTests`; `GetSettings` → `Reply::Settings` (from memory); `SetSettings(s)` → `set_settings`, update memory, `Reply::Settings(s)`.
  - `runtime.rs`: loads settings once from the store, builds the lease, `SpeedControl`, and spawns `metrics::run` (targets from `scanner.gateways()` first IPv4, `scanner.dns_servers()` first, `settings.probe_host`) and `speed::run_schedule`; aborts both on shutdown. A failure to build `CloudflareServer` is logged and speed commands then return `IpcError::Internal`.

- [ ] **Step 1: Write failing tests.**
  - `metrics.rs`: `live_lease_expires_after_30s` (`renew(t)`; live at `t + 29 s`, not at `t + 30 s`; `clear` ends it at once).
  - `speed.rs`: `schedule_due_rules`: `None` hours → false; never run → true; last 59 min ago with 1 h → false; 60 min → true.
  - `handlers.rs` (extend `setup`): `samples_range_reads_store` (insert two samples through the store, query → both); `set_settings_persists_and_updates_memory`; `set_live_mode_renews_lease`; `speed_commands_without_server_are_internal` (`speed: None` → `StartSpeedTest` returns `IpcError::Internal`).
  - `speed.rs` with a `StallServer` stub whose three methods never complete (`std::future::pending()`), on a multi-thread `#[tokio::test]`: `second_start_rejected` (first `start` → `Ok(1)`; second → `Err(IpcError::Invalid(_))`); `cancel_emits_one_done` (after `cancel`, within 2 s the event receiver gets exactly one `SpeedTestDone(Cancelled{run: 1})`, `is_running()` is false, and a new `start` returns `Ok(2)`).
- [ ] **Step 2: Run** `cargo test -p lanhawk-helper`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p lanhawk-helper`. Expected: pass. Manual: `cargo run -p lanhawk-helper -- console`; after a minute `sqlite3 %LOCALAPPDATA%\Lanhawk-dev\lanhawk.db "select target, kind, count(*) from samples group by 1,2"` shows rows for all ping and DNS targets at roughly 10 s spacing.
- [ ] **Step 5: Commit** `feat(helper): metrics collection, live mode, speed tests and schedule`.

### Task 9: Wi-Fi crate

**Files:**
- Create: `crates/lanhawk-wifi/src/win.rs`
- Modify: `crates/lanhawk-wifi/src/lib.rs`, `Cargo.toml` (deps: `serde` with `derive`; dev: `proptest`, `serde_json`; windows: `windows` with `Win32_Foundation`, `Win32_NetworkManagement_WiFi`)

**Interfaces:**
- Produces (types `Serialize, Debug, Clone, PartialEq`; enums snake_case, adjacently tagged when they carry data):
  - `pub enum Band { #[serde(rename = "2.4")] Ghz2_4, #[serde(rename = "5")] Ghz5, #[serde(rename = "6")] Ghz6 }` (`Copy, Eq, Ord, Hash`).
  - `pub struct WifiLink { pub ssid: Option<String>, pub bssid: String, pub band: Option<Band>, pub channel: Option<u16>, pub signal_dbm: i32, pub signal_quality: u32, pub rx_mbps: Option<u32>, pub tx_mbps: Option<u32>, pub phy: String }`.
  - `pub struct WifiNetwork { pub ssid: Option<String>, pub bssid: String, pub band: Band, pub channel: u16, pub rssi_dbm: i32, pub secured: bool }`.
  - `pub struct ChannelLoad { pub band: Band, pub channel: u16, pub networks: u32, pub overlapping: u32, pub strongest_dbm: i32 }`.
  - `pub struct WifiSnapshot { pub link: Option<WifiLink>, pub nearby: Vec<WifiNetwork>, pub congestion: Vec<ChannelLoad> }`.
  - `pub enum WifiStatus { Ready(WifiSnapshot), NoAdapter, LocationDenied, Error(String) }`.
  - Pure: `pub fn channel_of(freq_khz: u32) -> Option<(Band, u16)>`; `pub fn quality_to_dbm(q: u32) -> i32` (`q.min(100) / 2 - 100`); `pub fn ssid_text(len: u32, bytes: &[u8]) -> Option<String>` (length clamped to `min(len, 32, bytes.len())`, lossy UTF-8, control chars removed, empty → `None`); `pub fn congestion(nets: &[WifiNetwork]) -> Vec<ChannelLoad>` (grouped by band and channel, sorted; `overlapping` counts networks in the same band within ±4 channels on 2.4 GHz and on the same channel elsewhere); `pub fn status_for_error(code: u32) -> WifiStatus` (5 → `LocationDenied`, 1062 → `NoAdapter`, other → `Error("Wi-Fi API error {code}")`).
  - `win.rs`: `pub fn snapshot(scan: bool) -> WifiStatus`: `WlanOpenHandle(2)` (closed by a drop guard), `WlanEnumInterfaces`, pick the first connected interface (else the first): `WlanQueryInterface(wlan_intf_opcode_current_connection)` for link, `WlanGetNetworkBssList(.., None, dot11_BSS_type_any, ..)` for nearby (dedupe by BSSID; the link's band and channel come from the entry whose BSSID matches); `WlanScan` first when `scan` is true. Every returned buffer is released with `WlanFreeMemory` via a guard. No interfaces → `NoAdapter`. Any non-zero return code → `status_for_error(code)`.

- [ ] **Step 1: Write failing tests** in `lib.rs`:
  - `channel_mapping`: 2_412_000 → (2.4, 1); 2_484_000 → (2.4, 14); 5_180_000 → (5, 36); 5_825_000 → (5, 165); 5_955_000 → (6, 1); 6_115_000 → (6, 33); 3_000_000 → `None`.
  - `quality_to_dbm_bounds`: 0 → -100, 100 → -50, 250 → -50.
  - `ssid_text_rules`: len 0 → `None`; len 40 with 32 bytes → 32 chars; `"\u{1}a"` → `"a"`; invalid UTF-8 → lossy.
  - proptest `ssid_text_never_panics(len: u32, bytes in vec(any::<u8>(), 0..64))`.
  - `congestion_overlap_on_2_4`: networks on channels 1, 3, 6, 11 → channel 1 `overlapping 2` (1 and 3), channel 6 `overlapping 2` (3 and 6), channel 11 `overlapping 1`.
  - `error_codes_map_to_status`: 5, 1062, 87.
  - `status_json_shape`: `WifiStatus::LocationDenied` → `{"type":"location_denied"}`.
- [ ] **Step 2: Run** `cargo test -p lanhawk-wifi`. Expected: FAIL.
- [ ] **Step 3: Implement**, `unsafe` only in `win.rs`, each block with a SAFETY comment; read WLAN list entries through `std::slice::from_raw_parts` bounded by `dwNumberOfItems`.
- [ ] **Step 4: Run** `cargo test -p lanhawk-wifi && cargo clippy -p lanhawk-wifi --all-targets -- -D warnings`. Expected: pass, clean.
- [ ] **Step 5: Commit** `feat(wifi): WLAN link, nearby networks and channel congestion`.

### Task 10: App backend: live mode, fallback probes, Wi-Fi watcher, commands

**Files:**
- Create: `crates/lanhawk-app/src/wifi.rs`
- Modify: `crates/lanhawk-app/src/{backend.rs,fallback.rs,commands.rs,main.rs}`, `Cargo.toml` (deps: `lanhawk-metrics`, `lanhawk-wifi`)

**Interfaces:**
- Consumes: Tasks 4, 5, 9.
- Produces:
  - `AppBackend::set_live(&self, on: bool)` and `fn is_live(&self) -> bool` (an `AtomicBool`). While connected, `serve_helper` sends `SetLiveMode{on: true}` immediately when live turns on, every 10 s while it stays on, and `SetLiveMode{on: false}` when it turns off; it re-sends the current state after (re)connecting.
  - In `serve_fallback`, a 1 s tick drives `ProbeSchedule::due(now, self.is_live())` and a local `Prober` (targets from the shared scanner's gateways and DNS servers, no custom host) and emits each sample as `lanhawk://event` `Event::Sample`.
  - `Fallback::handle` answers `SamplesRange`, `SampleRollups` → empty; `SpeedTests` → empty; `GetSettings` → `Settings::default()`; `SetLiveMode` → `Ok`; `StartSpeedTest`, `CancelSpeedTest`, `SetSettings` → `Err(NEEDS_SERVICE)`.
  - `wifi.rs`: `pub const WIFI: &str = "lanhawk://wifi";` (payload `WifiStatus`). `pub async fn watch(app: AppHandle, backend: Arc<AppBackend>)`: every 2 s while `backend.is_live()`, `spawn_blocking(|| lanhawk_wifi::win::snapshot(scan))` with `scan` true on the first read after turning live and then every 30 s; emits `WIFI`. Spawned in `main.rs` setup.
  - Commands (`snake_case`): `set_live(on: bool) -> ()`; `samples_range(from: i64, to: i64) -> Vec<Sample>`; `sample_rollups(bucket: RollupBucket, from: i64, to: i64) -> Vec<SampleRollup>`; `start_speed_test() -> u64`; `cancel_speed_test() -> ()`; `speed_tests(limit: u32) -> Vec<SpeedTest>`; `get_settings() -> Settings`; `set_settings(settings: Settings) -> Settings`; `wifi_snapshot() -> WifiStatus` (one immediate read, no scan); `open_location_settings() -> ()` (`ShellExecuteW` verb `open` on `ms-settings:privacy-location`). All registered in `generate_handler!`.
- [ ] **Step 1: Write failing tests** in `fallback.rs`: `fallback_metrics_commands` (empty samples/rollups/speed tests, default settings, `SetLiveMode` ok) and `fallback_speed_and_settings_refused` (`StartSpeedTest`, `CancelSpeedTest`, `SetSettings` → `NEEDS_SERVICE`).
- [ ] **Step 2: Run** `cargo test -p lanhawk-app`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the tests. Expected: pass. Manual: with the helper in console mode and `pnpm dev`, `await window.__TAURI__.core.invoke("set_live", {on: true})` from devtools raises the helper's sample rate to 1 s within 2 s; closing the app drops it back to 10 s within 30 s.
- [ ] **Step 5: Commit** `feat(app): live mode lease, fallback probes, Wi-Fi watcher, metrics commands`.

### Task 11: Metrics page: live latency graph, tiles, DNS, history, custom host

**Files:**
- Create: `ui/src/{metrics.ts,settings.ts,live.ts}`, `ui/src/pages/Metrics.tsx`, `ui/src/components/{Chart.tsx,LatencyChart.tsx,ProbeTiles.tsx,DnsTiles.tsx,HistoryChart.tsx,ProbeHostInput.tsx}`
- Modify: `ui/src/{api.ts,types.ts,format.ts,store.ts,App.tsx}`, `ui/package.json` (`uplot`)

**Interfaces:**
- Consumes: Task 10 commands and events.
- Produces:
  - `types.ts`: TS mirrors of `Sample`, `SampleKind`, `SampleRollup`, `RollupBucket`, `SpeedTest`, `SpeedPhase`, `SpeedTrigger`, `Grade`, `SpeedTestProgress`, `SpeedTestOutcome`, `Settings`, `WifiStatus` and friends, and the three new `LanEvent` variants (`sample`, `speed_test_progress`, `speed_test_done`). `store.ts` `applyEvent` returns `false` for them.
  - `api.ts`: one wrapper per Task 10 command, plus `onWifi(cb)`.
  - `metrics.ts`: `useSeries(): Map<string, Sample[]>` keyed `${kind}:${target}`, keeping the last 10 minutes; on start and on `lanhawk://resync` it fetches `samples_range(now - 600_000, now)`; `sample` events append. `useLatest(key)` for tiles.
  - `live.ts`: `useLiveMode()` calls `api.setLive(true)` while the calling page is mounted and `document.visibilityState === "visible"`, and `setLive(false)` otherwise and on unmount.
  - `settings.ts`: `useSettings(): Settings | null` and `saveSettings(s): Promise<Settings>`; fetched on start and on resync.
  - `Chart.tsx`: a thin uPlot wrapper: creates the plot once, `setData` batched through one `requestAnimationFrame` per change, resizes with a `ResizeObserver`, destroys on unmount, colours from CSS variables.
  - `LatencyChart`: ping series per target over the last 5 minutes, x axis local time; lost samples are gaps. Below it a visually hidden summary: `Gateway 3 ms, 1.1.1.1 12 ms, 8.8.8.8 14 ms. Loss 0%.`
  - `ProbeTiles`: per ping target the latest RTT, jitter and loss (60 s window values from the latest sample), numbers tweened; `DnsTiles`: latest DNS time per resolver (`System`, `1.1.1.1`, `8.8.8.8`), `Timed out` when lost.
  - `HistoryChart`: toggle `Live | 24 h | 7 d`; 24 h and 7 d use `sample_rollups("hour", …)` and plot `avg_ms` per ping target with loss shown as a second axis; refetched when opened and on resync.
  - `ProbeHostInput`: text input (max 100) saving on Enter or blur through `saveSettings`; errors shown inline; disabled in fallback with the `NEEDS_SERVICE` text.
  - `pages/Metrics.tsx` lays out: heading, `LatencyChart` (with the history toggle), `ProbeTiles`, `DnsTiles`, `ProbeHostInput`, and a slot for the Wi-Fi panel (Task 12). `App.tsx` renders it for `metrics`.
  - `format.ts`: `ms(n: number | null): string` (`"12 ms"`, `"0.8 ms"`, `"—"`), `pct(f: number | null): string`, `bps(n: number): string` (`"940 Mbps"`, `"12.4 Mbps"`, `"850 kbps"`).
- [ ] **Step 1: Run** `pnpm --dir ui install && pnpm --dir ui build`. Expected: PASS.
- [ ] **Step 2: Manual check** (helper in console mode + `pnpm dev`): the graph appends once per second while Metrics is open, no visible stutter; Chrome devtools Performance trace over 10 s shows no long tasks (> 50 ms) and no dropped frames from chart updates; switching to another page drops the helper to 10 s; 24 h history shows hourly points after an hour of running; a custom host appears as a new series within 2 s; disconnecting the network shows loss rising to 100% and gaps in the graph; reduced motion disables number tweening.
- [ ] **Step 3: Commit** `feat(ui): metrics page with live latency graph, DNS and history`.

### Task 12: Wi-Fi panel with the permission flow

**Files:**
- Create: `ui/src/wifi.ts`, `ui/src/components/WifiPanel.tsx`
- Modify: `ui/src/pages/Metrics.tsx`

**Interfaces:**
- Consumes: Task 10 `wifi_snapshot`, `open_location_settings`, `lanhawk://wifi`; Task 11 `useLiveMode` (the watcher only runs while live).
- Produces:
  - `wifi.ts`: `useWifi(): WifiStatus | null`, seeded by `wifi_snapshot` when first used, then updated from `lanhawk://wifi`.
  - `WifiPanel` states:
    - `ready` with a link: SSID (or `Hidden network`), band, channel, signal in dBm with a 4-bar indicator, link speed (`rx / tx Mbps`), PHY. Below: a channel congestion bar chart per band (tabs `2.4 GHz`, `5 GHz`, `6 GHz`, only bands with networks), bars = `overlapping` count, the current channel highlighted; a text summary for screen readers (`Channel 6: 4 networks overlap. Least crowded: 1.`).
    - `ready` without a link: `Not connected to Wi-Fi.` plus the congestion view.
    - `location_denied`: heading `Wi-Fi details need location access`; body `Windows only shares Wi-Fi names and nearby networks with apps that have location permission. Lanhawk uses it only to read Wi-Fi details; your location is never stored or sent.`; button `Open location settings` → `open_location_settings`. The panel flips to `ready` by itself once permission is granted (next 2 s read).
    - `no_adapter`: `No Wi-Fi adapter. Wi-Fi details appear when this PC uses Wi-Fi.`
    - `error`: the message, in muted text.
  - Keyboard: band tabs are a `role="tablist"` with arrow-key navigation.
- [ ] **Step 1: Run** `pnpm --dir ui build`. Expected: PASS.
- [ ] **Step 2: Manual check** on a Wi-Fi laptop: SSID, band, channel, signal and link speed match `netsh wlan show interfaces`; nearby networks roughly match `netsh wlan show networks mode=bssid`; turning off Settings → Privacy & security → Location → "Let desktop apps access your location" shows the denied state within 2 s and the button opens that page; turning it back on restores the panel without reopening the app; on Ethernet with Wi-Fi disabled the panel shows the no-adapter or not-connected text and the rest of the page works.
- [ ] **Step 3: Commit** `feat(ui): Wi-Fi panel with location permission flow`.

### Task 13: Speed page: gauge, cancel, history, schedule

**Files:**
- Create: `ui/src/speed.ts`, `ui/src/pages/Speed.tsx`, `ui/src/components/{SpeedGauge.tsx,SpeedHistory.tsx,ScheduleSelect.tsx}`
- Modify: `ui/src/App.tsx`

**Interfaces:**
- Consumes: Task 10 commands; Task 11 `Chart`, `format.ts`, `settings.ts`.
- Produces:
  - `speed.ts`: `useSpeedRun(): SpeedRunState` where `SpeedRunState = { type: "idle" } | { type: "running"; run: number; phase: SpeedPhase; fraction: number; current_bps: number | null; latency_ms: number | null } | { type: "finished"; result: SpeedTest } | { type: "failed"; reason: string } | { type: "cancelled" }`, driven by `speed_test_progress` and `speed_test_done` events (a progress event for an unknown run also moves to `running`, so a scheduled run started while the page is open shows live); `useSpeedHistory(): SpeedTest[]` from `speed_tests(100)`, refetched on resync, and prepended on `finished`.
  - `SpeedGauge`: SVG arc, log scale 1 Mbps to 2 Gbps, needle and number tweened with a Framer Motion spring (instant under reduced motion); phase label (`Latency`, `Download`, `Upload`) and a phase progress bar; idle shows the last result.
  - `Speed.tsx`: `Start test` button → `start_speed_test` (disabled while running; shows `Cancel`, which calls `cancel_speed_test`); result cards for download, upload, latency, loaded latency and the grade badge (`A+` … `F`) with a one-line explanation (`Latency rose by 42 ms under load.`); `ScheduleSelect` (`Off`, `Every hour`, `Every 3 hours`, `Every 6 hours`, `Every 12 hours`, `Every day`) saving `speedtest_every_hours`; `SpeedHistory`; footnote `Tests use Cloudflare's speed test servers and send real traffic over your connection.` Fallback: Start, Cancel and the schedule are disabled with the `NEEDS_SERVICE` text.
  - `SpeedHistory`: download and upload over time (uPlot) plus a table of the last 10 tests (time, down, up, latency, loaded latency, grade, `Scheduled` badge for scheduled runs).
- [ ] **Step 1: Run** `pnpm --dir ui build`. Expected: PASS.
- [ ] **Step 2: Manual check**: a test runs through all three phases with the gauge animating; the result lands in history and survives an app restart; Cancel during download stops traffic within 1 s (Task Manager → Performance → Ethernet/Wi-Fi throughput drops to idle) and shows `Cancelled`; setting the schedule to every hour with no recent test starts a run within 60 s, and the history row is marked `Scheduled`; navigating away and back mid-test shows the running state.
- [ ] **Step 3: Commit** `feat(ui): speed page with gauge, cancel, history and schedule`.

### Task 14: M2 acceptance

**Files:**
- Modify: `README.md` (Metrics and Speed pages in the dev notes; the Cloudflare release gate under "Before release")

- [ ] **Step 1: Run the full CI gate locally** (Global Constraints, plus `cargo deny check`). Expected: all green.
- [ ] **Step 2: Acceptance on the dev machine** with an installed build (`pnpm build`, install; the user runs the elevated install). Record results in the PR description:
  - Metrics page: the latency graph updates at 1 Hz with no dropped frames (devtools Performance trace); loss and jitter tiles match a manual `ping -n 60 1.1.1.1` within reason; DNS tiles show all three resolvers.
  - Close the app for 30 minutes, reopen: samples exist for the closed period at 10 s spacing (the 24 h history shows them after the next hourly rollup).
  - Stop the helper: the banner shows, the live graph keeps updating from the in-process prober, Start test and the schedule are disabled.
  - Speed test within 10% of speed.cloudflare.com on the same link; cancel stops traffic within 1 s.
  - Wi-Fi panel: permission denied → explanation and working settings button; granted → details.
  - Idle CPU of the app with the Metrics page open and the window visible stays near the spec budget (Task Manager); helper memory stays under 50 MB after an hour.
- [ ] **Step 3: Commit** `docs: M2 acceptance notes`.
