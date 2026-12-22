# M4 Router Adapters and M5 Polish + Release Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Finish v0.1: the helper identifies the router, reads per-device traffic from OpenWrt, client names and WAN totals where the router offers them, and the app gets its Overview, network map, Settings, onboarding and silent signed updates.

**Architecture:** `lanhawk-router` holds detection and four adapters behind one trait; every parser is pure and property-tested. A helper task polls the active adapter every 60 s, turns cumulative counters into local-hour buckets in the store, and broadcasts status and ticks. The app stays a projection of queries plus events. Updates: the app downloads, the helper verifies and installs.

**Tech Stack:** `russh` 0.66 (`ring`, no RSA), `quick-xml`, `reqwest` (plain HTTP on the LAN), `aes`/`hmac`/`sha1`/`sha2` (SNMPv3), `minisign-verify`; React, Framer Motion, canvas.

**Spec:** [spec-v0.1.md](../../spec-v0.1.md) 3.2, 3.3, 3.4, 4.1, 4.4 to 4.7, 5, 8 (M4, M5) and [requirements.md](../../requirements.md) FR-10 to FR-15, FR-20 to FR-25, UI-1 to UI-6.

## Global Constraints

- Everything in the M1 to M3 Global Constraints still holds.
- Router traffic goes only to the default gateway's own address. HTTP redirects are not followed; a UPnP description URL on any other host is refused.
- Per-device counters are polled every 60 s. Probes and polls time out (3 s per probe, 20 s per poll).
- Passwords, community strings and private keys: DPAPI-encrypted in `<data>\secrets\router.bin`; never in the database, logs, events or replies. `Secret` prints as `***`.
- No `unsafe` in `lanhawk-router`. Every reader of router input has a size cap and a proptest.
- Store migration 4; IPC `PROTOCOL_VERSION` 4.
- Few downloads: no new npm packages; new crates only `russh` (with its tree) and `minisign-verify`.

## Plan decisions

- **One `poll()`** instead of three trait methods: OpenWrt answers everything in one SSH session. `RouterReading { clients, traffic, wan }`, each `None` when unsupported.
- **SSH floor is OpenWrt 21.02** (Ed25519 host keys). RSA is left out because the `rsa` crate carries RUSTSEC-2023-0071.
- **Host key is pinned on first login.** A changed key stops the adapter with an error; saving the login again accepts the new key. Certificates are refused.
- **Credentials belong to one gateway MAC**, so a laptop on another network never offers them to that network's router.
- **Selection:** override, else an adapter with saved credentials, else the most confident one that needs none. Confidence: OpenWrt 0.9 (LuCI page) or 0.5 (Dropbear only), SNMP 0.6 (answers `public`), UPnP IGD 0.4, passive 0.
- **Counters that go down count as zero and set a new baseline.** `nlbwmon` can restart from an older saved database, so treating a drop as "reset, add the new value" could add gigabytes that never moved. At most one poll of traffic is lost.
- **First reading of a router is a baseline.** A client that first appears after that counts from zero.
- **Gaps are spread evenly** over the local hours between two polls (PC asleep). Over 35 days: new baseline.
- **Only devices Lanhawk knows get usage.** Counters of unknown MACs are kept as baselines but not shown. The router's client names fill empty hostnames; they never mark a device online, because the sweep would mark it offline again.
- **WAN totals are shown as a rate** (last poll) and are not stored; the spec has no table for them.
- **Settings live in the helper**, including notification choices and the update check. Theme, accent, low effects and "onboarding done" live in the UI (`localStorage`). Start at login is the OS setting itself.
- **Update signature covers the version.** The version is read from the signed trusted comment (`file:Lanhawk_<version>_x64-setup.exe`), never from the manifest, so an old signed installer cannot be replayed as new.
- **The update key is the owner's.** `crates/lanhawk-core/update-key.pub` (read by app and helper) holds the public key; while it is empty, update checks are off and `ApplyUpdate` is refused.
- **Relaunch after update** is done by the newly installed helper in the user's session, only when a marker says the app was running.

## Review Focus

1. **The router reboots or `nlbwmon` restores old data:** no phantom gigabytes. `counter_drop_counts_nothing` (Task 3).
2. **Another network whose gateway looks like OpenWrt:** the saved password is not sent. `credentials_bound_to_gateway` (Task 4).
3. **The PC sleeps overnight:** traffic lands in the hours it spans. `gap_is_spread_over_hours` (Task 3).
4. **A device is merged while it has usage in the same hour:** totals add up. `merge_adds_device_usage` (Task 3).
5. **Wrong password:** a clear error, and no repeated login every minute (Dropbear and fail2ban lock out). `auth_failure_stops_retrying` (Task 4).

---

### Task 1: Core types
**Files:** create `lanhawk-core/src/router.rs`; modify `settings.rs`, `usage.rs`, `event.rs`, `lib.rs`.
**Produces:** `AdapterKind`, `Capabilities`, `Secret`, `RouterCredentials`, `SnmpAuth`, `DetectedAdapter`, `RouterStatus`, `RouterHint`, `RouterClient`, `TrafficCounter`, `WanCounters`, `WanRate`; `DeviceUsage`, `DeviceUsageTick`; `SeriesRow { id: Option<i64>, .. }` (was `AppSeries`); `Event::RouterStatus`, `Event::DeviceUsageTick`; the new `Settings` fields with defaults and allowed values.
- [ ] Tests: `secret_debug_is_redacted`, `settings_missing_fields_default` (scan 60, raw 7, hourly 90, notifications on, update check on), `router_status_json_shape`. Implement. Commit.

### Task 2: Router crate
**Files:** `lanhawk-router/src/{lib,detect,http,openwrt/{mod,parse,ssh},snmp/{mod,ber,usm},igd,xml}.rs`, `tests/{ssh,snmp,igd}.rs`.
**Produces:** `GatewayInfo { ip, mac }`, `detect(&GatewayInfo) -> Vec<DetectedAdapter>`, `choose(..) -> Choice`, `connect(kind, &GatewayInfo, Option<&Login>) -> Result<Box<dyn RouterAdapter>, RouterError>`, `RouterAdapter::{capabilities, poll}`, `ssh::generate_key() -> (private_openssh, public_line)`.
- [ ] Parsers with recorded fixtures and proptests: leases, `ip neigh`, `nlbw` JSON (columns by name), `/proc/net/dev`, BER, IGD XML, SOAP.
- [ ] SNMPv3 against RFC 3414 A.3.2 key vectors and SP 800-38A CFB128.
- [ ] Integration: in-process `russh` server (password, key, wrong password, changed host key), UDP SNMP agent (v2c, v3 authPriv), HTTP IGD. Commit.

### Task 3: Store
**Files:** `migrations.rs` (4), `usage.rs` (shared by apps and devices), new `router.rs`, `mutations.rs` (merge), `rollups.rs` (retention from settings); `lanhawk-usage/src/buckets.rs` `split_hours(from, to)`.
- [ ] Tests: `counter_drop_counts_nothing`, `first_poll_is_baseline`, `new_client_counts_from_zero`, `gap_is_spread_over_hours`, `merge_adds_device_usage`, `retention_follows_settings`, `migration_4_from_3`. Commit.

### Task 4: IPC v4, helper router task, app
**Files:** `protocol.rs`, `validate.rs`, helper `router.rs`, `secrets.rs`, `handlers.rs`, `runtime.rs`; app `fallback.rs`, `commands.rs`, `main.rs`, `alerts.rs`.
**Commands:** `RouterStatus`, `SetRouterCredentials`, `ClearRouterCredentials`, `GenerateRouterKey`, `DetectRouter`, `DeviceUsageSummary`, `DeviceUsageSeries`, `DeviceUsage`.
- [ ] Tests: `credentials_bound_to_gateway`, `auth_failure_stops_retrying`, `secrets_roundtrip_encrypted`, worst-case frames, validation rules, fallback replies. Commit.

### Task 5: UI
**Files:** `prefs.ts`, `router.ts`, `health.ts`, `mapLayout.ts`; pages `Overview`, `Settings`; components `HealthRing`, `NetworkMap`, `RouterPanel`, `RouterLogin`, `Onboarding`, device usage in `Usage` and `DeviceDetail`; `StatusBar`.
- [ ] `node --test` for the pure modules (health score, map layout, device ticks). Low effects and reduced motion stop the map loop. Commit.

### Task 6: Updates and release
**Files:** core `update.rs`, app `update.rs`, helper `update.rs`, `update-key.pub`, `scripts/release.mjs`, CI installer job, `docs/release.md`.
- [ ] Tests: `good_signature_accepted`, `tampered_installer_refused`, `older_version_refused`, `wrong_key_refused`, `no_key_refuses`. Commit.

### Task 7: Gate and acceptance
- [ ] CI gate, a live run of helper and app, installer build, `docs/m4-m5-acceptance.md`, README. Commit.
