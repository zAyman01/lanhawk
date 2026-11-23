# M1: Helper + Discovery Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** First vertical slice: the `lanhawk-helper` Windows service discovers LAN devices 24/7, stores them with presence history, and serves them over an authenticated named pipe to the Tauri app. The app shows a live device list with trust, label, pin and merge, raises new-device and untrusted alerts, lives in the tray, and falls back to an in-process live view when the helper is down.

**Architecture:** Pure logic (types, presence engine, parsers, protocol) lives in OS-agnostic modules with unit tests. Windows-only code (IP Helper, named pipe security, service host, tray) sits behind small functions in `#[cfg(windows)]` modules. One `DiscoveryEngine` turns scan reports into events. It runs against the SQLite `Store` in the helper and against an in-memory `MemoryRegistry` in the app's fallback mode. The helper is the only process that opens the database.

**Tech Stack:** Rust 2024, tokio, serde/serde_json, thiserror, tracing + tracing-appender, rusqlite (`bundled`), windows (Win32 IP Helper, Security, Pipes, Threading), windows-service, mdns-sd, proptest (dev), tempfile (dev); Tauri v2 with `tray-icon`, tauri-plugin-notification and tauri-plugin-autostart; React + TypeScript UI.

**Spec:** [docs/spec-v0.1.md](../../spec-v0.1.md) (sections 3, 3.3, 3.5, 3.6, 4.1, 4.6, 6, 7, 8); [docs/requirements.md](../../requirements.md) FR-1 to FR-5, FR-20 to FR-22.

## Global Constraints

- License `MIT OR Apache-2.0` on every crate (inherited from the workspace). New dependencies must pass `cargo deny check`.
- CI gate: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `pnpm --dir ui build`.
- Do not use `unsafe` in any parser that reads LAN input (SSDP, NetBIOS, IPC frames). `unsafe` is allowed only in `#[cfg(windows)]` FFI wrappers, and each block needs a `// SAFETY:` comment.
- Data: `%ProgramData%\Lanhawk\lanhawk.db`, folder ACL SYSTEM + Administrators only. SQLite in WAL mode. Migrations are forward-only and versioned through `PRAGMA user_version`.
- Pipe `\\.\pipe\lanhawk`: `PIPE_REJECT_REMOTE_CLIENTS`; the ACL grants SYSTEM, Administrators and the installing user's SID; the helper checks the client token SID on connect.
- Active scanning only on the PC's own IPv4 subnet(s). No port scanning, no packet capture.
- Discovery: active sweep on start and every 60 s; mDNS and SSDP listeners run continuously. Joins show up within 15 s (mDNS/SSDP) or 60 s (other devices). Leaves show up within 60 s.
- Private MAC = locally administered bit (`0x02` of the first octet).
- Trusted devices raise no alerts. An untrusted device raises at most one alert per device per hour.
- All timestamps are `Timestamp(i64)` Unix milliseconds, UTC.
- Protocol version `1`. Frames are a 4-byte little-endian length followed by a UTF-8 JSON body; maximum body is 1 MiB.

## Plan decisions (not in the spec; settled here)

- **Leaving:** a device goes offline when it is missing from a completed sweep. The sweep covers the whole subnet, so leaves are detected within one interval (60 s).
- **New events:** `DeviceUpdated` and `DevicesMerged` are added to the spec 3.6 list, so the UI can project user edits without polling.
- **Merge rule:** the surviving device keeps its own fields and takes `label` and `hostname` from the merged one only where its own are empty. `trusted` and `pinned` are OR-ed. Presence intervals and alerts move to the survivor. The merged row stays, with `merged_into` set, so its MAC resolves to the survivor from then on.
- **New devices:** a new device raises exactly one `new_device` alert. That alert counts toward the one-per-hour limit.
- **Sweep cap:** on a subnet larger than /22, only the /22 that contains the PC's own address is swept (at most 1022 hosts).
- **Interfaces:** only adapters that are up, have IPv4 and a default gateway, and are Ethernet (`IfType 6`) or Wi-Fi (`IfType 71`) are scanned.
- **Installing user's SID:** `lanhawk-helper install` records the SID of the token that runs it into `%ProgramData%\Lanhawk\helper.json`. Known limitation: if UAC was satisfied with a different admin account, that account's SID is recorded instead. Revisit in M5.
- **Dev mode:** `lanhawk-helper console [--data-dir <path>]` runs the helper in the foreground as the current user. It uses the same pipe and allows the current user's SID. The default data directory is `%LOCALAPPDATA%\Lanhawk-dev`.
- **Fuzzing:** M1 uses proptest "never panics, never over-allocates" tests on arbitrary bytes for every parser. cargo-fuzz targets are a follow-up, since the parsers are OS-agnostic and can run on a Linux runner.

## Review Focus

1. **Large or corporate subnet (/16):** the sweep must stay at ≤1022 targets in the PC's own /22 and must not flood the network. Test: `sweep_targets_caps_large_subnet` in Task 4.
2. **Phone rotating its private MAC:** each new MAC shows as a new, flagged device; after a merge, the old MAC must resolve to the survivor and must not create a third entry. Test: `observe_after_merge_resolves_to_survivor` in Task 3.
3. **Helper killed or rebooted while devices are online:** open presence intervals must be closed at each device's `last_seen` on start, not left open forever. Test: `close_dangling_presence_on_open` in Task 2.
4. **Hostile LAN or pipe input** (oversized, truncated, garbage SSDP, NetBIOS or IPC frames): no panic, frames over 1 MiB rejected before allocating. Tests: proptests in Tasks 5 and 7, plus `oversized_frame_rejected_without_alloc` in Task 7.
5. **Untrusted device flapping online and offline every minute:** at most one alert per hour. Test: `untrusted_flapping_alerts_once_per_hour` in Task 3.

---

## File Structure

```
crates/lanhawk-core/src/
  lib.rs          re-exports
  time.rs         Timestamp
  mac.rs          Mac (parse, Display, is_private)
  device.rs       DeviceId, Device, DeviceType, Observation, ObservationSource
  event.rs        Event, Alert, AlertKind
  registry.rs     DeviceRegistry trait, MemoryRegistry
crates/lanhawk-store/src/
  lib.rs          Store (open, open_in_memory), StoreError
  migrations.rs   MIGRATIONS: &[&str], migrate()
  devices.rs      observe, resolve, list, mutations, merge
  presence.rs     presence intervals, close_dangling
  alerts.rs       record_alert, last_alert_at, unshown, mark_shown
  registry.rs     impl DeviceRegistry for Store
crates/lanhawk-scan/src/
  lib.rs
  engine.rs       DiscoveryEngine (report -> events, alert policy)
  report.rs       ScanReport, Enrichment
  subnet.rs       Ipv4Net, sweep_targets, select_interfaces, IfInfo
  oui.rs          vendor lookup (build.rs-generated table from data/oui.csv)
  typeguess.rs    guess_type
  ssdp.rs         parse_ssdp_response, M_SEARCH
  netbios.rs      build_nbstat_query, parse_nbstat_response
  win/mod.rs      #[cfg(windows)] Scanner
  win/iphlp.rs    adapters, SendARP sweep, neighbor table
  win/listeners.rs mDNS + SSDP background listeners, NetBIOS query
crates/lanhawk-scan/data/oui.csv   IEEE MA-L registry, trimmed to "prefix,vendor"
crates/lanhawk-scan/build.rs
crates/lanhawk-ipc/src/
  lib.rs
  protocol.rs     PROTOCOL_VERSION, ClientMsg, ServerMsg, Command, Reply, IpcError
  frame.rs        read_frame, write_frame, MAX_FRAME
  validate.rs     validate(&Command)
  win/server.rs   PipeServer (ACL, SID check, accept loop)
  win/client.rs   PipeClient (connect, request, events)
  win/security.rs pipe SDDL, token SID helpers
crates/lanhawk-helper/src/
  main.rs         CLI: service | console | install | uninstall | repair
  service.rs      windows-service host
  paths.rs        data dir, ACL, helper.json
  runtime.rs      starts store, engine loop, IPC server; graceful shutdown
  handlers.rs     Command -> Reply against Store
crates/lanhawk-app/src/
  main.rs         builder, plugins, tray, setup
  backend.rs      Backend enum { Helper(PipeClient), Fallback(FallbackHandle) }
  fallback.rs     in-process Scanner + DiscoveryEngine<MemoryRegistry>
  commands.rs     #[tauri::command]s
  tray.rs         tray icon + menu, close-to-tray
  alerts.rs       toasts, unshown-alert replay
crates/lanhawk-app/windows/hooks.nsh   NSIS post-install/pre-uninstall hooks
ui/src/
  api.ts          typed invoke wrappers + event subscription
  store.ts        device projection (useSyncExternalStore)
  types.ts        TS mirrors of core types
  pages/Devices.tsx, components/DeviceList.tsx, components/DeviceDetail.tsx,
  components/PresenceTimeline.tsx, components/MergeDialog.tsx,
  components/FallbackBanner.tsx; StatusBar.tsx (modify)
```

---

### Task 1: Core domain types

**Files:**
- Create: `crates/lanhawk-core/src/{time.rs,mac.rs,device.rs,event.rs}`
- Modify: `crates/lanhawk-core/src/lib.rs`, `crates/lanhawk-core/Cargo.toml` (deps: `serde` with `derive`, `thiserror`)

**Interfaces:**
- Produces:
  - `pub struct Timestamp(pub i64)` with `fn now() -> Timestamp` and `fn saturating_sub_ms(self, ms: i64) -> Timestamp`; derives `Copy, Ord, Serialize, Deserialize, Debug, Hash`.
  - `pub struct Mac([u8; 6])` with `FromStr` (accepts `aa:bb:cc:dd:ee:ff` and `AA-BB-CC-DD-EE-FF`), `Display` as lowercase colon form, `fn is_private(&self) -> bool`, `fn oui(&self) -> [u8; 3]`, `fn is_unicast(&self) -> bool`. Serde serializes it as the display string.
  - `pub struct DeviceId(pub i64)`.
  - `pub enum DeviceType { Router, Pc, Phone, Tablet, Tv, Printer, Speaker, Camera, Console, Iot, Unknown }`, serialized `snake_case`.
  - `pub enum ObservationSource { Arp, Neighbor, Mdns, Ssdp, Netbios, SelfAdapter }`.
  - `pub struct Observation { mac: Mac, ip: IpAddr, hostname: Option<String>, vendor: Option<String>, type_hint: Option<DeviceType>, source: ObservationSource }`.
  - `pub struct ObserveOutcome { pub device: Device, pub is_new: bool, pub came_online: bool }`.
  - `pub struct Device { id, mac, private_mac: bool, ip: Option<IpAddr>, hostname: Option<String>, vendor: Option<String>, device_type: DeviceType, first_seen: Timestamp, last_seen: Timestamp, online: bool, label: Option<String>, pinned: bool, trusted: bool, merged_into: Option<DeviceId> }`, all `pub`.
  - `pub enum AlertKind { NewDevice, UntrustedOnline }`; `pub struct Alert { id: i64, ts: Timestamp, device: DeviceId, kind: AlertKind, shown: bool }`.
  - `pub enum Event { DeviceSeen(Device), NewDevice(Device), DeviceLost { id: DeviceId, at: Timestamp }, DeviceUpdated(Device), DevicesMerged { from: DeviceId, into: DeviceId }, Alert(Alert) }`, serde-tagged `#[serde(tag = "type", content = "data", rename_all = "snake_case")]`.

- [ ] **Step 1: Write failing tests** in `mac.rs`:

```rust
#[test] fn parses_colon_and_dash_forms() {
    let a: Mac = "AA-BB-CC-00-11-22".parse().unwrap();
    assert_eq!(a.to_string(), "aa:bb:cc:00:11:22");
    assert_eq!(a, "aa:bb:cc:00:11:22".parse().unwrap());
}
#[test] fn rejects_bad_input() {
    for s in ["", "aa:bb", "zz:bb:cc:00:11:22", "aa:bb:cc:00:11:22:33"] { assert!(s.parse::<Mac>().is_err(), "{s}"); }
}
#[test] fn private_bit() {
    assert!("da:00:00:00:00:01".parse::<Mac>().unwrap().is_private());
    assert!(!"d8:00:00:00:00:01".parse::<Mac>().unwrap().is_private());
}
#[test] fn serde_roundtrip_is_string() {
    let m: Mac = "aa:bb:cc:00:11:22".parse().unwrap();
    assert_eq!(serde_json::to_string(&m).unwrap(), "\"aa:bb:cc:00:11:22\"");
}
```

In `event.rs`: `event_json_shape`: `serde_json::to_value(Event::DeviceLost{id: DeviceId(3), at: Timestamp(5)})` equals `{"type":"device_lost","data":{"id":3,"at":5}}`.

- [ ] **Step 2: Run** `cargo test -p lanhawk-core`. Expected: compile FAIL (types missing).
- [ ] **Step 3: Implement** the types above. `serde_json` is a dev-dependency only.
- [ ] **Step 4: Run** `cargo test -p lanhawk-core`. Expected: all pass.
- [ ] **Step 5: Commit** `feat(core): device, mac, event types`.

### Task 2: Store: schema, observe, presence

**Files:**
- Create: `crates/lanhawk-store/src/{migrations.rs,devices.rs,presence.rs}`
- Modify: `crates/lanhawk-store/src/lib.rs`, `Cargo.toml` (deps: `lanhawk-core`, `rusqlite` with `bundled`, `thiserror`; dev: `tempfile`)

**Interfaces:**
- Consumes: Task 1 types.
- Produces:
  - `pub struct Store` (owns a `rusqlite::Connection`; `!Sync`, so callers wrap it in a `Mutex`).
  - `Store::open(path: &Path) -> Result<Store, StoreError>`: sets WAL, `foreign_keys=ON`, runs `migrate`, then `close_dangling_presence()`.
  - `Store::open_in_memory() -> Result<Store, StoreError>`.
  - `pub enum StoreError { Sqlite(#[from] rusqlite::Error), NotFound(DeviceId), Invalid(&'static str) }`.
  - `fn observe(&mut self, obs: &Observation, device_type: DeviceType, now: Timestamp) -> Result<ObserveOutcome, StoreError>` (`ObserveOutcome` is defined in Task 1).
  - `fn mark_offline(&mut self, id: DeviceId, at: Timestamp) -> Result<(), StoreError>`.
  - `fn online_devices(&self) -> Result<Vec<DeviceId>, StoreError>`.
  - `fn list_devices(&self) -> Result<Vec<Device>, StoreError>`: excludes merged rows; ordered pinned first, then `last_seen` descending.
  - `fn get_device(&self, id: DeviceId) -> Result<Device, StoreError>`.
  - `fn presence(&self, id: DeviceId, from: Timestamp, to: Timestamp) -> Result<Vec<(Timestamp, Option<Timestamp>)>, StoreError>`: `None` end means still online.
  - `fn close_dangling_presence(&mut self) -> Result<usize, StoreError>`.

Schema (migration 1):

```sql
CREATE TABLE devices (
  id INTEGER PRIMARY KEY,
  mac TEXT NOT NULL UNIQUE,
  private_mac INTEGER NOT NULL,
  ip TEXT, hostname TEXT, vendor TEXT,
  device_type TEXT NOT NULL DEFAULT 'unknown',
  first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL,
  online INTEGER NOT NULL DEFAULT 0,
  label TEXT, pinned INTEGER NOT NULL DEFAULT 0, trusted INTEGER NOT NULL DEFAULT 0,
  merged_into INTEGER REFERENCES devices(id)
);
CREATE TABLE device_presence (
  device INTEGER NOT NULL REFERENCES devices(id),
  start INTEGER NOT NULL, end INTEGER
);
CREATE INDEX device_presence_device ON device_presence(device, start);
CREATE TABLE alerts (
  id INTEGER PRIMARY KEY, ts INTEGER NOT NULL,
  device INTEGER NOT NULL REFERENCES devices(id),
  kind TEXT NOT NULL, shown INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX alerts_device_ts ON alerts(device, ts);
```

`observe` semantics: resolve the MAC (following `merged_into` to the root). Insert if unknown (`is_new = true`). Otherwise update `ip`, `last_seen`, and `hostname`/`vendor` when the observation has them, and `device_type` only when the stored value is `unknown`. If the device was offline, set `online = 1` and open a presence interval (`came_online = true`); a new device also opens an interval and has `came_online = true`.

- [ ] **Step 1: Write failing tests** (`crates/lanhawk-store/src/devices.rs` `#[cfg(test)]`, using `open_in_memory`):
  - `new_mac_creates_online_device`: `is_new && came_online`, `online`, `private_mac` matches the MAC, one open presence interval.
  - `repeat_observation_is_not_new`: second `observe` returns `is_new == false`, `came_online == false`, and `last_seen` is updated.
  - `offline_then_seen_opens_new_interval`: observe at t=0, `mark_offline` at t=60_000, observe at t=120_000 → `came_online`; `presence(..)` == `[(0, Some(60_000)), (120_000, None)]`.
  - `hostname_not_cleared_by_empty_observation`.
  - `close_dangling_presence_on_open`: use a `tempfile` path; observe, drop the store without `mark_offline`, reopen → that interval's end == device `last_seen` and the device is `online == false`.
  - `migrate_is_idempotent`: open the same file twice; `PRAGMA user_version` == 1.
- [ ] **Step 2: Run** `cargo test -p lanhawk-store`. Expected: FAIL.
- [ ] **Step 3: Implement** `migrations.rs` (`MIGRATIONS: &[&str]`; `migrate` applies the entries above `user_version` in one transaction each), then `devices.rs` and `presence.rs`. Write all of `observe` in a single transaction.
- [ ] **Step 4: Run** `cargo test -p lanhawk-store`. Expected: pass.
- [ ] **Step 5: Commit** `feat(store): schema, observe, presence history`.

### Task 3: Device mutations, merge, alerts, and the discovery engine

**Files:**
- Create: `crates/lanhawk-core/src/registry.rs`, `crates/lanhawk-store/src/{alerts.rs,registry.rs}`, `crates/lanhawk-scan/src/{engine.rs,report.rs}`
- Modify: `crates/lanhawk-store/src/devices.rs`, `crates/lanhawk-scan/Cargo.toml` (dep: `lanhawk-core`)

**Interfaces:**
- Consumes: Task 1 and Task 2 types.
- Produces in `lanhawk-core::registry`:

```rust
pub trait DeviceRegistry {
    type Error: std::error::Error + Send + Sync + 'static;
    fn observe(&mut self, obs: &Observation, device_type: DeviceType, now: Timestamp) -> Result<ObserveOutcome, Self::Error>;
    fn mark_offline(&mut self, id: DeviceId, at: Timestamp) -> Result<(), Self::Error>;
    fn online_devices(&self) -> Result<Vec<DeviceId>, Self::Error>;
    fn last_alert_at(&self, id: DeviceId) -> Result<Option<Timestamp>, Self::Error>;
    fn record_alert(&mut self, id: DeviceId, kind: AlertKind, at: Timestamp) -> Result<Alert, Self::Error>;
}
pub struct MemoryRegistry { /* HashMap<Mac, Device>, ids from a counter, alerts Vec */ }
```

- `MemoryRegistry::devices(&self) -> Vec<Device>` (used by fallback mode).
- Store also implements the trait. It adds `alerts.rs`: `record_alert`, `last_alert_at`, `unshown_alerts() -> Vec<Alert>`, `mark_alerts_shown(&[i64])`.
- Store user mutations in `devices.rs`, each returning the updated `Device`:
  - `set_label(id, Option<String>)`
  - `set_pinned(id, bool)`
  - `set_trusted(id, bool)`
  - `merge(from: DeviceId, into: DeviceId) -> Result<Device, StoreError>`: errors with `Invalid("merge into itself")`, `Invalid("already merged")`, or `NotFound`.
- `lanhawk-scan::report`: `pub struct ScanReport { pub observations: Vec<Observation>, pub complete_sweep: bool, pub at: Timestamp }`. `complete_sweep` is true only for the 60 s active sweep, false for listener-driven partial reports.
- `lanhawk-scan::engine`: `pub struct DiscoveryEngine<R: DeviceRegistry> { registry: R }` with `fn new(registry: R) -> Self`, `fn registry(&self) -> &R`, `fn registry_mut(&mut self) -> &mut R`, `fn apply(&mut self, report: &ScanReport) -> Result<Vec<Event>, R::Error>`.

`apply` algorithm (in order):
1. For each observation, `guess_type` comes from Task 6; until then, pass `obs.type_hint.unwrap_or(DeviceType::Unknown)`, so Task 6 only swaps that call.
2. `observe`. If `is_new`, emit `NewDevice` and alert `NewDevice`, unless trusted (new devices never are). Else if `came_online`, emit `DeviceSeen`. If `came_online` and `!is_new` and `!trusted`, and `last_alert_at` is `None` or older than 3_600_000 ms, record and emit `Alert(UntrustedOnline)`.
3. If `complete_sweep`: every id in `online_devices()` not touched by this report gets `mark_offline(id, report.at)` and emits `DeviceLost`.

- [ ] **Step 1: Write failing tests.**
  - In store `devices.rs`:
    - `merge_moves_history_and_fills_empty_fields`: device A has label "Phone"; B has no label and `trusted`. `merge(A, B)` → B has label "Phone" and is trusted, B's presence includes A's intervals, A has `merged_into == Some(B)`, and `list_devices` excludes A.
    - `merge_rejects_self_and_double_merge`.
    - `observe_after_merge_resolves_to_survivor`: observing A's MAC after the merge updates B, and the device count stays at 2 rows.
  - In `engine.rs`, against `MemoryRegistry`:
    - `new_device_emits_new_and_one_alert`.
    - `trusted_device_never_alerts`.
    - `untrusted_flapping_alerts_once_per_hour`: an untrusted known device goes offline and online every 60 s for 59 cycles → exactly 1 `UntrustedOnline` alert; on the cycle at +3_600_000 ms → a second alert.
    - `partial_report_never_marks_offline`.
    - `complete_sweep_marks_missing_offline`.
- [ ] **Step 2: Run** `cargo test -p lanhawk-store -p lanhawk-scan -p lanhawk-core`. Expected: FAIL.
- [ ] **Step 3: Implement** the registry trait, `MemoryRegistry`, the store alerts and mutations, `impl DeviceRegistry for Store`, and the engine. Run `merge` in one transaction: `UPDATE device_presence SET device=into WHERE device=from`, do the same for alerts, fill fields, set `merged_into`, and also re-point any rows whose `merged_into = from`.
- [ ] **Step 4: Run** the same command. Expected: pass.
- [ ] **Step 5: Commit** `feat: device merge, alerts, discovery engine`.

### Task 4: Subnet selection and sweep targets

**Files:**
- Create: `crates/lanhawk-scan/src/subnet.rs`

**Interfaces:**
- Produces:
  - `pub struct Ipv4Net { pub addr: Ipv4Addr, pub prefix: u8 }`.
  - `pub struct IfInfo { pub index: u32, pub if_type: u32, pub up: bool, pub mac: Option<Mac>, pub ipv4: Vec<Ipv4Net>, pub gateway: Option<Ipv4Addr>, pub name: String }`.
  - `pub fn select_interfaces(all: &[IfInfo]) -> Vec<&IfInfo>`.
  - `pub fn sweep_targets(net: Ipv4Net) -> Vec<Ipv4Addr>`.

- [ ] **Step 1: Write failing tests.**
  - `sweep_targets_slash24`: `192.168.1.37/24` → 254 addresses, excludes `.0` and `.255`, includes `.37`. The PC's own address stays in, because the engine needs an `Observation` for it with source `SelfAdapter`, and that observation comes from the adapter MAC, not from ARP. The Windows sweep (Task 6) skips own addresses when calling `SendARP`.
  - `sweep_targets_caps_large_subnet`: `10.20.130.5/16` → 1022 addresses, all inside `10.20.128.0/22`.
  - `sweep_targets_point_to_point_is_empty`: /31 and /32 → empty.
  - `select_interfaces_filters`: a fixture with an Ethernet up+gateway adapter (kept), Wi-Fi up+gateway (kept), Hyper-V vEthernet type 6 without gateway (dropped), a VPN with `if_type` 53 (dropped), loopback 24 (dropped), and Ethernet down (dropped).
- [ ] **Step 2: Run** `cargo test -p lanhawk-scan subnet`. Expected: FAIL.
- [ ] **Step 3: Implement.** For prefixes shorter than 22, mask the address to /22 first.
- [ ] **Step 4: Run** it again. Expected: pass.
- [ ] **Step 5: Commit** `feat(scan): subnet selection and sweep targets`.

### Task 5: SSDP and NetBIOS parsers

**Files:**
- Create: `crates/lanhawk-scan/src/{ssdp.rs,netbios.rs}`
- Modify: `crates/lanhawk-scan/Cargo.toml` (dev: `proptest`)

**Interfaces:**
- Produces:
  - `pub const M_SEARCH: &[u8]`: `M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: "ssdp:discover"\r\nMX: 2\r\nST: ssdp:all\r\n\r\n`.
  - `pub struct SsdpInfo { pub server: Option<String>, pub location: Option<String>, pub st: Option<String>, pub usn: Option<String> }`.
  - `pub fn parse_ssdp(datagram: &[u8]) -> Option<SsdpInfo>`: accepts `HTTP/1.1 200 OK` responses and `NOTIFY * HTTP/1.1` with `NTS: ssdp:alive`. Header names are case-insensitive. Each header value is capped at 256 bytes, and the whole datagram at 8 KiB (larger → `None`).
  - `pub fn build_nbstat_query(txid: u16) -> [u8; 50]`: an NBSTAT query for name `*` padded per RFC 1002 (first-level encoding of `*` + 15 NULs).
  - `pub fn parse_nbstat(resp: &[u8], txid: u16) -> Option<NbstatInfo>`, where `pub struct NbstatInfo { pub name: Option<String>, pub group: Option<String>, pub mac: Option<Mac> }`. `name` is the first unique name with suffix `0x00`; `group` is the first group name with suffix `0x00`; `mac` is the unit ID that follows the name table. Names are trimmed of trailing spaces. Wrong txid → `None`.

- [ ] **Step 1: Write failing tests.**
  - `ssdp_parses_200_ok` with a router-like fixture (`SERVER: Linux/5.4 UPnP/1.0 MiniUPnPd/2.3`, `LOCATION: http://192.168.1.1:5000/rootDesc.xml`).
  - `ssdp_ignores_byebye` (`NTS: ssdp:byebye` → `None`).
  - `ssdp_rejects_msearch_echo` (our own query → `None`).
  - `nbstat_query_bytes`: header `[txid hi, txid lo, 0x00, 0x00, 0x00, 0x01, 0,0, 0,0, 0,0]`, then `0x20`, then `CKAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA`, then `0x00`, then type `0x0021`, then class `0x0001`.
  - `nbstat_parses_fixture`: a hand-built response with names `DESKTOP-ABC<00>` unique and `WORKGROUP<00>` group, with unit ID `00:11:22:33:44:55`.
  - proptests `ssdp_never_panics(bytes in vec(any::<u8>(), 0..16384))` and `nbstat_never_panics(bytes in vec(any::<u8>(), 0..2048), txid: u16)`.
- [ ] **Step 2: Run** `cargo test -p lanhawk-scan ssdp netbios`. Expected: FAIL.
- [ ] **Step 3: Implement** with slice `get(..)` bounds checks only. No indexing that can panic, no `unsafe`.
- [ ] **Step 4: Run** it again. Expected: pass.
- [ ] **Step 5: Commit** `feat(scan): SSDP and NetBIOS parsers`.

### Task 6: OUI vendor table and type guess

**Files:**
- Create: `crates/lanhawk-scan/data/oui.csv`, `crates/lanhawk-scan/build.rs`, `crates/lanhawk-scan/src/{oui.rs,typeguess.rs}`, `crates/lanhawk-scan/data/README.md` (source, date, how to refresh)
- Modify: `crates/lanhawk-scan/src/engine.rs` (call `guess_type`)

**Interfaces:**
- Produces:
  - `pub fn vendor(mac: &Mac) -> Option<&'static str>`: `None` for private MACs.
  - `pub fn guess_type(vendor: Option<&str>, hostname: Option<&str>, hint: Option<DeviceType>, is_gateway: bool) -> DeviceType`.

Data: download the IEEE MA-L CSV once (`https://standards-oui.ieee.org/oui/oui.csv`). Reduce it to `AABBCC,Vendor Name` lines, sorted by prefix, and commit the result. `build.rs` turns it into a sorted `static OUI: &[([u8;3], &str)]` in `OUT_DIR`; lookup is a binary search. The table is public registry data, so record its source in the data README.

`guess_type` precedence: `is_gateway` → `Router`; then `hint`; then hostname rules, case-insensitive substring (`iphone|android|galaxy|pixel` → Phone, `ipad|tab` → Tablet, `desktop-|laptop-|macbook|imac` → Pc, `tv|roku|chromecast|bravia|webos` → Tv, `printer|epson|brother|hp[a-z0-9]{6}` → Printer, `echo|sonos|homepod` → Speaker, `ps5|ps4|xbox|switch` → Console, `cam|ring-|wyze` → Camera); then vendor rules (`Espressif|Tuya|Shelly|Tp-Link Smart` → Iot); else `Unknown`. Hints come from listeners: mDNS `_googlecast._tcp` → Tv, `_ipp._tcp`/`_printer._tcp` → Printer, `_airplay._tcp` → Tv, `_companion-link._tcp` → Phone, `_hap._tcp` → Iot, `_spotify-connect._tcp` → Speaker.

- [ ] **Step 1: Write failing tests.**
  - `vendor_known_prefix`: `00:00:0c:..` contains `Cisco`.
  - `vendor_none_for_private`.
  - `guess_gateway_wins`.
  - `guess_hostname_rules` (table-driven, one case per rule).
  - `guess_hint_beats_vendor`.
- [ ] **Step 2: Run** `cargo test -p lanhawk-scan oui typeguess`. Expected: FAIL.
- [ ] **Step 3: Implement**, and wire `guess_type` into `DiscoveryEngine::apply`. The engine needs a gateway set: add `DiscoveryEngine::set_gateways(&mut self, gws: Vec<IpAddr>)`.
- [ ] **Step 4: Run** `cargo test -p lanhawk-scan`. Expected: pass.
- [ ] **Step 5: Commit** `feat(scan): OUI vendor lookup and device type guess`.

### Task 7: IPC protocol, framing, validation

**Files:**
- Create: `crates/lanhawk-ipc/src/{protocol.rs,frame.rs,validate.rs}`
- Modify: `crates/lanhawk-ipc/Cargo.toml` (deps: `lanhawk-core`, `serde`, `serde_json`, `tokio` with `io-util`, `thiserror`; dev: `proptest`, `tokio` with `macros,rt`)

**Interfaces:**
- Produces:
  - `pub const PROTOCOL_VERSION: u32 = 1; pub const MAX_FRAME: u32 = 1 << 20;`
  - `pub enum ClientMsg { Hello { protocol: u32, app_version: String }, Request { id: u64, command: Command } }`.
  - `pub enum ServerMsg { HelloOk { helper_version: String }, VersionMismatch { helper_protocol: u32, helper_version: String }, Response { id: u64, result: Result<Reply, IpcError> }, Event(Event), Resync }` (`Resync` = events were dropped; client must re-query).
  - `pub enum Command { ListDevices, DevicePresence { id: DeviceId, from: Timestamp, to: Timestamp }, SetLabel { id: DeviceId, label: Option<String> }, SetPinned { id: DeviceId, pinned: bool }, SetTrusted { id: DeviceId, trusted: bool }, MergeDevices { from: DeviceId, into: DeviceId }, UnshownAlerts, MarkAlertsShown { ids: Vec<i64> }, Subscribe }`.
  - `pub enum Reply { Devices(Vec<Device>), Device(Device), Presence(Vec<(Timestamp, Option<Timestamp>)>), Alerts(Vec<Alert>), Ok }`.
  - `pub enum IpcError { Invalid(String), NotFound, Internal }`. These derive `Serialize, Deserialize`, and all enums are adjacently tagged like `Event`.
  - `pub async fn write_frame<W: AsyncWrite + Unpin, T: Serialize>(w: &mut W, msg: &T) -> io::Result<()>`.
  - `pub async fn read_frame<R: AsyncRead + Unpin, T: DeserializeOwned>(r: &mut R) -> io::Result<T>`: errors with `InvalidData` when the length is over `MAX_FRAME`, before it allocates.
  - `pub fn validate(cmd: Command) -> Result<Command, IpcError>`, returning the normalized command. Rules: a label is at most 64 chars after trim, contains no control chars, and an empty label becomes `None`. Merge requires `from != into`. Presence requires `from <= to` and a range of at most 400 days. `MarkAlertsShown` takes at most 1000 ids.

- [ ] **Step 1: Write failing tests.**
  - `frame_roundtrip` over `tokio::io::duplex`.
  - `oversized_frame_rejected_without_alloc`: write the header `u32::MAX`; `read_frame` errors with `InvalidData` immediately.
  - `truncated_frame_errors` (`UnexpectedEof`).
  - proptest `read_frame_never_panics(bytes in vec(any::<u8>(), 0..4096))`.
  - Validate cases: label of 65 chars rejected, `"\u{7}"` rejected, `"  "` normalized to `None`, self-merge rejected, inverted range rejected.
  - JSON shape: `Command::SetPinned{id: DeviceId(1), pinned: true}` → `{"type":"set_pinned","data":{"id":1,"pinned":true}}`.
- [ ] **Step 2: Run** `cargo test -p lanhawk-ipc`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** it again. Expected: pass.
- [ ] **Step 5: Commit** `feat(ipc): protocol, framing, validation`.

### Task 8: Named pipe server and client with auth

**Files:**
- Create: `crates/lanhawk-ipc/src/win/{mod.rs,server.rs,client.rs,security.rs}`
- Modify: `crates/lanhawk-ipc/Cargo.toml`: `[target.'cfg(windows)'.dependencies]` adds `tokio` (`net,rt,sync,time`) and `windows` (features `Win32_Foundation`, `Win32_Security`, `Win32_Security_Authorization`, `Win32_System_Pipes`, `Win32_System_Threading`, `Win32_Storage_FileSystem`).

**Interfaces:**
- Consumes: Task 7.
- Produces:
  - `pub const PIPE_NAME: &str = r"\\.\pipe\lanhawk";`
  - `pub fn current_user_sid() -> io::Result<String>`: string SID of the process token user.
  - `pub fn pipe_sddl(allowed_user_sid: &str) -> String`: returns exactly `format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;{sid})")`. Validate the SID first with `ConvertStringSidToSidW`; reject an invalid one.
  - `pub fn client_sid(pipe: &NamedPipeServer) -> io::Result<String>`: uses `GetNamedPipeClientProcessId` → `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` → `OpenProcessToken` → `TokenUser`.
  - `pub trait Handler: Send + Sync + 'static { fn handle(&self, cmd: Command) -> Result<Reply, IpcError>; fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Event>; }`.
  - `pub async fn serve(name: &str, allowed_sids: Vec<String>, handler: Arc<dyn Handler>, shutdown: tokio::sync::watch::Receiver<bool>) -> io::Result<()>`. The server is created with `ServerOptions::new().reject_remote_clients(true)` and `create_with_security_attributes_raw`, using the SDDL descriptor (`unsafe` with a SAFETY comment). Allowed SIDs = the configured user + `S-1-5-18` (SYSTEM); Administrators membership is enforced by the ACL. Per connection: a SID check (mismatch → drop the connection and log at `warn`), then a mandatory `Hello` within 5 s. On a version mismatch it replies `VersionMismatch` and closes. Commands pass through `validate` → `handler.handle` (on `spawn_blocking`). After `Subscribe`, events are forwarded on the same pipe, interleaved with responses. When the broadcast receiver lags, the server sends `ServerMsg::Resync` and the client re-queries `ListDevices`.
  - `pub struct PipeClient` with:
    - `pub async fn connect(name: &str, app_version: &str) -> Result<PipeClient, ClientError>`: retries `ERROR_PIPE_BUSY` for 2 s.
    - `pub async fn request(&self, cmd: Command) -> Result<Reply, ClientError>`: request ids are correlated by a reader task.
    - `pub fn events(&self) -> broadcast::Receiver<ServerMsg>`: carries `Event` and `Resync`.
  - `pub enum ClientError { NotRunning, VersionMismatch { helper_protocol: u32, helper_version: String }, Io(io::Error), Ipc(IpcError), Closed }`.

- [ ] **Step 1: Write failing tests** in `crates/lanhawk-ipc/tests/pipe.rs` (`#![cfg(windows)]`). Use a unique pipe name per test, `\\.\pipe\lanhawk-test-{pid}-{n}`.
  - `pipe_sddl_format` (unit test in `security.rs`).
  - `invalid_sid_rejected`.
  - `hello_and_list_devices`: a fake `Handler` returns two devices; the client gets them.
  - `version_mismatch_reported`: a raw client sends `Hello{protocol: 99}` → `VersionMismatch`.
  - `no_hello_times_out`: a raw client sends nothing; the server closes within 6 s.
  - `wrong_sid_rejected`: start the server with `allowed_sids = ["S-1-5-21-1-2-3-1000"]`; the connection is closed without a `HelloOk`.
  - `events_forwarded_after_subscribe`.
  - `invalid_command_returns_error`: a label of 65 chars → `IpcError::Invalid`.
- [ ] **Step 2: Run** `cargo test -p lanhawk-ipc --test pipe`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** it again. Expected: pass.
- [ ] **Step 5: Commit** `feat(ipc): authenticated named-pipe server and client`.

### Task 9: Windows scanner

**Files:**
- Create: `crates/lanhawk-scan/src/win/{mod.rs,iphlp.rs,listeners.rs}`
- Modify: `crates/lanhawk-scan/Cargo.toml`: windows deps `windows` (features `Win32_NetworkManagement_IpHelper`, `Win32_NetworkManagement_Ndis`, `Win32_Networking_WinSock`, `Win32_Foundation`), `mdns-sd`, `tokio` (`net,rt,sync,time`), `tracing`.

**Interfaces:**
- Consumes: Tasks 4 to 6.
- Produces:
  - `pub fn interfaces() -> io::Result<Vec<IfInfo>>`: from `GetAdaptersAddresses(AF_INET, GAA_FLAG_INCLUDE_GATEWAYS)`.
  - `pub async fn arp_sweep(targets: Vec<Ipv4Addr>, src: Ipv4Addr, concurrency: usize) -> Vec<(Ipv4Addr, Mac)>`: `SendARP` on `spawn_blocking` with a `Semaphore` of `concurrency` (use 64). Skips `src`.
  - `pub fn neighbor_table() -> io::Result<Vec<(IpAddr, Mac)>>`: `GetIpNetTable2(AF_INET)`, keeping only `Reachable`, `Stale`, `Delay` and `Probe` states with unicast MACs.
  - `pub struct Scanner` with:
    - `pub async fn start() -> io::Result<(Scanner, mpsc::Receiver<ScanReport>)>`: spawns the listeners. mDNS uses `mdns-sd` to browse `_services._dns-sd._udp.local.`, then each service type found, with names from instance/host names. SSDP joins `239.255.255.250:1900`, sends `M_SEARCH` on every sweep, and parses responses. Each listener hit resolves IP → MAC through `neighbor_table()` (unresolved hits are dropped until the next sweep) and pushes a partial `ScanReport` within 2 s, debounced.
    - `pub async fn sweep(&self) -> ScanReport`: `complete_sweep = true`. For each selected interface it sweeps, merges in neighbor-table entries for that subnet, adds a `SelfAdapter` observation (adapter MAC + own IP, hostname = the computer name), then sends NetBIOS queries (UDP 137, 500 ms timeout, concurrency 32) to IPv4 hosts that have no hostname yet, to fill `hostname`.
    - `pub fn gateways(&self) -> Vec<IpAddr>`.
- [ ] **Step 1: Write a smoke test** `crates/lanhawk-scan/tests/live.rs`, marked `#[ignore]` (it needs a real LAN): `live_sweep_finds_gateway` asserts that the sweep contains an observation whose IP is in `gateways()`. Unit tests for the pure parts already exist.
- [ ] **Step 2: Implement.** Keep every `unsafe` block small, with a SAFETY comment, and free buffers by owning them in `Vec<u8>`.
- [ ] **Step 3: Run** `cargo test -p lanhawk-scan -- --ignored live_sweep_finds_gateway` on the dev machine. Expected: pass. Record the device count and the sweep duration (it must be under 15 s on a /24) in the commit message.
- [ ] **Step 4: Run** `cargo clippy -p lanhawk-scan --all-targets -- -D warnings`. Expected: clean.
- [ ] **Step 5: Commit** `feat(scan): Windows scanner (ARP, neighbors, mDNS, SSDP, NetBIOS)`.

### Task 10: Helper runtime, service host, install

**Files:**
- Create: `crates/lanhawk-helper/src/{service.rs,paths.rs,runtime.rs,handlers.rs}`
- Modify: `crates/lanhawk-helper/src/main.rs`, `Cargo.toml` (deps: core, scan, store, ipc, `tokio` full, `tracing`, `tracing-subscriber`, `tracing-appender`, `serde_json`, `windows-service`, `windows` (security APIs for the folder ACL))

**Interfaces:**
- Consumes: Tasks 2, 3, 8 and 9.
- Produces:
  - CLI (hand-parsed `std::env::args`, no clap): `lanhawk-helper service` (SCM entry), `console [--data-dir P]`, `install`, `uninstall`, `repair`.
  - `paths.rs`: `fn data_dir(console: Option<PathBuf>) -> PathBuf`; `fn secure_data_dir(p: &Path) -> io::Result<()>` sets SDDL `D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)` through `SetNamedSecurityInfoW` (service mode only); `struct HelperConfig { allowed_user_sid: String }` read from and written to `helper.json`.
  - `runtime.rs`: `pub async fn run(data_dir: PathBuf, allowed_sid: String, shutdown: watch::Receiver<bool>) -> io::Result<()>`. It opens `Store` behind `Arc<Mutex<_>>`, wraps it in `DiscoveryEngine` (the engine owns the `Store` inside the mutex: `Arc<Mutex<DiscoveryEngine<Store>>>`), starts the `Scanner`, runs a sweep at start and then every 60 s (`tokio::time::interval`, `MissedTickBehavior::Skip`), applies partial reports as they arrive, broadcasts events (capacity 1024), and serves IPC.
  - `handlers.rs`: `struct Handlers { engine: Arc<Mutex<DiscoveryEngine<Store>>>, events: broadcast::Sender<Event> }` implements `Handler`. Mutations broadcast `DeviceUpdated` or `DevicesMerged`.
  - `service.rs`: a `windows-service` dispatcher; `Stop` and `Shutdown` set the watch to true; reports `Running`/`Stopped`.
  - `install`: registers the service `Lanhawk Helper` (name `lanhawk-helper`, `AutoStart`, account LocalSystem), sets failure actions to restart after 5 s, 3 times, with a reset period of 1 day, writes `helper.json` with `current_user_sid()`, and starts the service. Idempotent.
  - `uninstall`: stops and deletes the service, and leaves the data in place.
  - `repair`: install if missing, else start if stopped.
  - Logs go to `<data_dir>\logs\helper.log`, rolling daily, keeping 7 files.

- [ ] **Step 1: Write failing tests** in `handlers.rs`:
  - `set_label_broadcasts_device_updated`.
  - `merge_broadcasts_merged`.
  - `unknown_device_returns_not_found` (`StoreError::NotFound` → `IpcError::NotFound`; other store errors → `Internal`, logged).
- [ ] **Step 2: Run** `cargo test -p lanhawk-helper`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p lanhawk-helper`. Expected: pass. Then do a manual check: `cargo run -p lanhawk-helper -- console`; the log shows a sweep, and devices appear in `%LOCALAPPDATA%\Lanhawk-dev\lanhawk.db` (`sqlite3 ... "select mac,ip,hostname,vendor,device_type from devices"`).
- [ ] **Step 5: Manual service check** in an elevated shell: `target\debug\lanhawk-helper.exe install`, then `sc query lanhawk-helper` shows `RUNNING`; `icacls %ProgramData%\Lanhawk` shows only SYSTEM and Administrators; `uninstall` removes it.
- [ ] **Step 6: Commit** `feat(helper): service host, runtime, IPC handlers, install`.

### Task 11: App backend: helper client, fallback, commands

**Files:**
- Create: `crates/lanhawk-app/src/{backend.rs,fallback.rs,commands.rs}`
- Modify: `crates/lanhawk-app/src/main.rs`, `Cargo.toml` (deps: core, scan, ipc, `tokio`, `serde`, `tracing`)

**Interfaces:**
- Consumes: Tasks 3, 8 and 9.
- Produces:
  - `pub enum HelperState { Connected { helper_version: String }, Fallback { reason: FallbackReason }, Connecting }`, serialized for the UI, where `FallbackReason = NotRunning | VersionMismatch | Error(String)`.
  - `pub struct AppBackend` (Tauri managed state):
    - At start it tries `PipeClient::connect`. On success it forwards `ServerMsg::Event(e)` as the Tauri event `"lanhawk://event"` (payload `Event`) and `Resync` as `"lanhawk://resync"`.
    - On failure it starts fallback: the `Scanner` plus `DiscoveryEngine<MemoryRegistry>`, sweeping every 60 s and emitting the same events.
    - Every 10 s it retries the helper while in fallback, and every 10 s it retries after a dropped connection. Switching mode emits `"lanhawk://helper_state"` and `"lanhawk://resync"`.
  - Commands, named `snake_case` for `invoke`:
    - `helper_state() -> HelperState`
    - `list_devices() -> Vec<Device>`
    - `device_presence(id: i64, from: i64, to: i64) -> Vec<(i64, Option<i64>)>`
    - `set_label(id: i64, label: Option<String>) -> Device`
    - `set_pinned(id: i64, pinned: bool) -> Device`
    - `set_trusted(id: i64, trusted: bool) -> Device`
    - `merge_devices(from: i64, into: i64) -> Device`
    - `repair_helper() -> ()`: `ShellExecuteW` with the `runas` verb on `<exe dir>\lanhawk-helper.exe repair`.
    - In fallback, the mutation commands return `Err("Needs the background service. Repair it to save changes.")` and `device_presence` returns an empty list.
  - Errors cross to the UI as `String`.
- [ ] **Step 1: Write failing tests** in `fallback.rs`: `fallback_list_reflects_reports` (feed a `ScanReport` into the fallback engine and check that `list_devices` contains it) and `fallback_mutations_refused`.
- [ ] **Step 2: Run** `cargo test -p lanhawk-app`. Expected: FAIL.
- [ ] **Step 3: Implement.** The scanner is created once per process and shared between the helper-retry loop and fallback.
- [ ] **Step 4: Run** the tests. Expected: pass. Manual check: with the helper running in console mode, `pnpm dev` connects; stop the helper and the state flips to fallback within 10 s; restart it and it flips back.
- [ ] **Step 5: Commit** `feat(app): helper client, fallback live mode, commands`.

### Task 12: Tray, autostart, notifications, alert replay

**Files:**
- Create: `crates/lanhawk-app/src/{tray.rs,alerts.rs}`
- Modify: `crates/lanhawk-app/src/main.rs`, `Cargo.toml` (`tauri` feature `tray-icon`; `tauri-plugin-notification`, `tauri-plugin-autostart`), `capabilities/default.json` (`notification:default`), `ui/package.json` (no JS plugin packages needed; the notifications are fired from Rust).

**Interfaces:**
- Consumes: Task 11's `AppBackend`.
- Produces:
  - A tray icon with the tooltip `Lanhawk` and a menu with `Open Lanhawk` and `Quit`. Left click shows and focuses the main window.
  - Closing the window hides it (`WindowEvent::CloseRequested` → `api.prevent_close()` + `hide()`). `Quit` exits; the helper keeps running.
  - Autostart is enabled on first run with the args `["--minimized"]`, and the app starts hidden when that arg is present. It uses a marker file `autostart_initialized` in the app's local data dir, so a user who later disables it is not overridden. The Settings toggle comes in M5.
  - `alerts.rs`: `fn notify(app, alert: &Alert, device: &Device)` shows a toast. New device: title `New device on your network`, body `{label or hostname or vendor or mac} ({ip})`. Untrusted: title `Untrusted device online`, same body. On connect to the helper: fetch `UnshownAlerts`, toast at most 3 of them (with a summary toast `+N more alerts` if there are more), then `MarkAlertsShown`. Live `Alert` events toast immediately and are then marked shown. In fallback mode, alerts toast and are not persisted.
- [ ] **Step 1: Write a failing test**: `alert_body_prefers_label` (pure function `alert_text(&Alert, &Device) -> (String, String)`), with cases for label, hostname, vendor, and MAC-only.
- [ ] **Step 2: Run** `cargo test -p lanhawk-app alerts`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the tests. Expected: pass. Manual check: closing the window leaves the tray icon; `Open Lanhawk` restores it; joining a phone to Wi-Fi produces a toast within 15 s (mDNS) or 60 s.
- [ ] **Step 5: Commit** `feat(app): tray, autostart, alert toasts and replay`.

### Task 13: Devices UI

**Files:**
- Create: `ui/src/{api.ts,store.ts,types.ts}`, `ui/src/pages/Devices.tsx`, `ui/src/components/{DeviceList.tsx,DeviceDetail.tsx,PresenceTimeline.tsx,MergeDialog.tsx,FallbackBanner.tsx}`
- Modify: `ui/src/App.tsx` (render `Devices` for the `devices` page and `FallbackBanner` above `main`), `ui/src/components/StatusBar.tsx` (live helper state)

**Interfaces:**
- Consumes: Task 11 commands and events.
- Produces:
  - `types.ts` mirrors `Device`, `Event`, `HelperState` (field names exactly as serde emits them).
  - `store.ts`: `useDevices(): Device[]` and `useHelperState(): HelperState`, built on `useSyncExternalStore`. On start and on `lanhawk://resync` it runs `list_devices`. It applies events by id: `device_seen`/`new_device`/`device_updated` → upsert; `device_lost` → `online=false`, `last_seen=at`; `devices_merged` → remove `from`. There are no polling loops.
  - Device list: columns Name (label, hostname, vendor or MAC; with a private-MAC badge, a `New` badge for devices whose `first_seen` is within 24 h, and an `Untrusted` badge when not trusted), IP, Vendor, Type, Last seen. Clicking a header sorts; pinned devices stay on top. The online dot is animated. Rows enter staggered (Framer Motion, 30 ms stagger, using the `motion.ts` scale). Keyboard: arrow keys move focus, Enter opens the detail view.
  - Detail panel: a shared-element `layoutId={"device-" + id}` from the row, a label input (save on Enter or blur, max 64), pin and trust toggles, a `Merge into…` button opening `MergeDialog` (search by name or MAC, excluding self), and a 7-day `PresenceTimeline` (SVG bars from `device_presence`, with a text summary for screen readers: "Online 14 h 20 m in the last 7 days").
  - `FallbackBanner`: shown when the state is `fallback`. Text: `Background service isn't running. Showing a live view only; history and changes are paused.` Button: `Repair`.
  - Status bar Helper item: `Connected`, `Live only` or `Connecting…`, with good, warn or muted dot colours.
- [ ] **Step 1: Run** `pnpm --dir ui build`. Expected: PASS (strict TypeScript catches type mismatches).
- [ ] **Step 2: Manual check** with the helper in console mode plus `pnpm dev`: the list populates within one sweep; label, pin and trust persist across an app restart; merging two entries leaves one and the timeline shows both histories; the banner appears when the helper is stopped and Repair triggers a UAC prompt; reduced motion (Windows setting "Animation effects" off) disables the stagger and the shared-element animation.
- [ ] **Step 3: Commit** `feat(ui): live device list, detail, merge, fallback banner`.

### Task 14: Installer wiring and M1 acceptance

**Files:**
- Create: `crates/lanhawk-app/windows/hooks.nsh`
- Modify: `crates/lanhawk-app/tauri.conf.json` (`bundle.resources` maps `../../target/release/lanhawk-helper.exe` to `lanhawk-helper.exe`; `bundle.windows.nsis.installerHooks`: `./windows/hooks.nsh`), root `package.json` (script `"build": "cargo build -p lanhawk-helper --release && tauri build"`), `README.md` (dev: run `cargo run -p lanhawk-helper -- console` next to `pnpm dev`)

**Interfaces:**
- `hooks.nsh`:
  - `NSIS_HOOK_POSTINSTALL`: `ExecWait '"$INSTDIR\lanhawk-helper.exe" install'`.
  - `NSIS_HOOK_PREUNINSTALL`: `ExecWait '"$INSTDIR\lanhawk-helper.exe" uninstall'`.
  - `NSIS_HOOK_PREINSTALL`: stop the service if present (`ExecWait 'sc stop lanhawk-helper'`), so the exe can be replaced on upgrade.
- [ ] **Step 1: Build** with `pnpm build`. Expected: the NSIS installer exists in `target/release/bundle/nsis/`.
- [ ] **Step 2: Acceptance on the dev machine** (record results in the PR description):
  - Install → a single UAC prompt; `sc query lanhawk-helper` shows RUNNING; the app opens connected.
  - A phone joining Wi-Fi shows in the list within 15 s if it answers mDNS, else within 60 s; leaving is shown within 60 s.
  - Close the app, toggle the phone off and on, reopen → presence history covers the closed period, and pending alerts toast once.
  - Stop the service → banner within 10 s; Repair → UAC → connected again.
  - Reboot → the helper runs and the app starts in the tray.
  - Uninstall → the service is removed and `%ProgramData%\Lanhawk` remains.
- [ ] **Step 3: Run the full CI gate locally** (Global Constraints). Expected: all green.
- [ ] **Step 4: Commit** `feat: installer installs helper service; M1 acceptance`.
