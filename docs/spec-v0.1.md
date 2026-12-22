# Lanhawk v0.1 Spec

Status: implemented in v0.1.0. Scope and decisions: [requirements.md](requirements.md). Where a milestone plan in `superpowers/plans/` decided something else, the plan wins. [m4-m5-acceptance.md](m4-m5-acceptance.md) lists what has not been tested. v0.1.0 itself is unsigned and has updates turned off; see [release.md](release.md).

## 1. Goal and scope

v0.1 is the free, open-source core: a signed Windows 11 installer that gives a user a beautiful live view of their network, with no setup beyond install, and history that keeps recording while the app is closed.

**In scope (v0.1)**
- Device discovery and live device list, with trust, labels, and merge
- Network metrics (latency, jitter, loss, DNS), Wi-Fi panel, speed tests, with history
- Usage: per-app (this PC) and per-device (OpenWrt routers with `nlbwmon`), by hour and day
- Router adapter framework with capability detection: `openwrt`, `snmp`, `upnp-igd`, `passive`
- Helper service that collects 24/7, tray app, installer, auto-update, onboarding
- GUI shell with the full animation and design system

**Out of scope (v0.1)**: AI chat/RAG (v0.2), AI agent and router config changes (v0.3, Pro), packet capture, Bluetooth, telemetry, Linux/macOS, cloud sync, multi-network profiles.

## 2. Release plan

| Release | Contents | Tier |
|---|---|---|
| v0.1 | Discovery, metrics, speed test, usage, OpenWrt/SNMP/UPnP adapters, GUI, installer | Free |
| v0.2 | `LlmProvider` (Ollama, Gemini), embeddings, RAG chat; adapters for ASUSWRT, UniFi, Fritz!Box (TR-064) | Free |
| v0.3 | Agent: diagnose, propose, approve, apply, rollback; router write support | Pro |

## 3. Architecture

```
┌──────────────── lanhawk-app (Tauri, user session, tray) ────────────────┐
│  React UI ◄── Tauri commands/events ──► Rust backend                    │
│  Wi-Fi panel (Native WiFi API, needs user's location permission)        │
│  Toast notifications · fallback live mode when helper is down           │
└───────────────────────────────┬─────────────────────────────────────────┘
                                │ named pipe \\.\pipe\lanhawk
                                │ (local only, ACL: installing user + Administrators)
┌───────────────────────────────▼─────────────────────────────────────────┐
│ lanhawk-helper (Windows service, LocalSystem, runs 24/7)                │
│  Discovery · metrics probes · speed test scheduler · ETW per-app usage  │
│  Router adapters · store owner (SQLite) · update installer              │
└─────────────────────────────────────────────────────────────────────────┘
      Both binaries link the same domain crates.
```

**Ownership rule:** the helper is the only process that writes or reads the database. The app gets all data through IPC queries and a live event stream. This gives one writer, no file-sharing or ACL problems between user and service, and history that has no gaps when the app is closed.

**Why Wi-Fi lives in the app:** since Windows 11 24H2, SSID and Wi-Fi scan APIs require the user's location permission, which is granted to a user-session app, not to a service. The Wi-Fi panel is a live view only and runs while the app is open.

### 3.1 Crates (Cargo workspace)

| Crate | Responsibility |
|---|---|
| `lanhawk-core` | Shared types (`Device`, `Sample`, `UsageRecord`, events, errors) and OS traits. No I/O. |
| `lanhawk-scan` | Discovery: ARP sweep (`SendARP`), OS neighbor table, mDNS (`mdns-sd`), SSDP, NetBIOS name query, OUI vendor lookup (bundled table), type guess. |
| `lanhawk-metrics` | ICMP ping (`IcmpSendEcho`), jitter/loss, DNS timing, gateway health, speed test. |
| `lanhawk-wifi` | Native WiFi API wrapper: current link, nearby networks, channel congestion. Used by the app only. |
| `lanhawk-usage` | Per-app usage via ETW (`ferrisetw`), aggregated per executable. |
| `lanhawk-router` | `RouterAdapter` trait, capability flags, gateway fingerprinting, adapters. |
| `lanhawk-store` | SQLite (`rusqlite`, WAL), forward-only migrations, rollups, retention. |
| `lanhawk-ipc` | Versioned message protocol, typed command set, named-pipe transport. |
| `lanhawk-helper` | Service binary: hosts collectors, scheduler, store, IPC server, update installer. |
| `lanhawk-app` | Tauri backend: IPC client, tray, notifications, Wi-Fi, fallback live mode. |
| `ui/` | React + TypeScript frontend. |

Pro code (v0.3 agent) lands in separate `lanhawk-pro-*` crates so the core stays cleanly open source. OS-specific code (ETW, service lifecycle, WLAN API, IP Helper) sits behind traits in `lanhawk-core` so a later port only swaps implementations.

### 3.2 Router adapters

Detection is separate from the adapters, so an adapter is created only once it is chosen:

```rust
async fn detect(gw: &GatewayInfo) -> Vec<DetectedAdapter>;   // most confident first, with a needs-credentials flag
fn create(kind: AdapterKind, gateway: &GatewayInfo, login: Option<Login>)
    -> Result<Box<dyn RouterAdapter>, RouterError>;

#[async_trait]
trait RouterAdapter: Send {
    fn kind(&self) -> AdapterKind;
    async fn poll(&mut self) -> Result<RouterReading, RouterError>;   // clients, cumulative traffic counters, WAN totals
    fn host_key(&self) -> Option<String>;                             // SSH host key to pin
}
```

`RouterReading::capabilities()` follows from which parts the router returned.

- At startup and on network change: fingerprint the gateway (web interface start page, UPnP device description, SNMP `sysDescr`, SSH banner), then use the adapter with a saved login, or else the most confident one that needs none. Manual override in Settings.
- The UI renders features from `capabilities()`; unsupported features are hidden, not greyed out with errors.
- Write capabilities exist in the flags but no adapter implements them until v0.3.

**v0.1 adapters**

| Adapter | Transport | Capabilities | Notes |
|---|---|---|---|
| `openwrt` | SSH (`russh`), password or key | `ListClients` (`/tmp/dhcp.leases`, `ip neigh`); `ClientTraffic` if `nlbwmon` is installed (`nlbw -c json -g mac`) | If `nlbwmon` is missing: per-device usage hidden, with a one-line hint to install `luci-app-nlbwmon`. Lanhawk can generate an SSH key and show the line to add on the router. |
| `snmp` | SNMP v2c/v3 | `ListClients` (router ARP table, `ipNetToMediaTable`); WAN totals (IF-MIB) | Rare on consumer routers. |
| `upnp-igd` | UPnP IGD | WAN totals only | IGD has no per-client data. |
| `passive` | none | none | Always available; discovery uses the PC's own scans. |

Per-device traffic counters are polled every 60 s; the store converts cumulative counters to hourly deltas and handles counter resets.

### 3.3 Helper service

- Installed by the NSIS installer (per-machine), start type automatic, recovery set to restart on failure. Single UAC prompt at install; the user never launches it.
- Runs as LocalSystem. Required for ETW kernel-network consumption and for silent updates. Mitigation for the elevated attack surface: no `unsafe` in parsers, fuzzing of every parser that reads LAN input (mDNS, SSDP, UPnP XML, SNMP, NetBIOS, OpenWrt output), and inputs validated at the IPC boundary.
- Data: `%ProgramData%\Lanhawk\lanhawk.db`, folder ACL: SYSTEM and Administrators only.
- Router credentials and SSH keys: encrypted with DPAPI under the service account, in `%ProgramData%\Lanhawk\secrets\`. The app sends credentials once over IPC; they are never returned to it.
- **IPC:** named pipe created with `PIPE_REJECT_REMOTE_CLIENTS`, ACL granting the installing user's SID and Administrators. On connect the helper checks the client token's SID. Protocol handshake carries protocol and app versions; a mismatch triggers repair or update. Fixed typed command set, no arbitrary execution:
  - Queries: devices, device history, samples range, usage range (app or device), speed tests, adapter status, settings.
  - Mutations: label, pin, trust, merge devices, settings, router credentials, start or cancel speed test, set live mode (1 s probes while the dashboard is visible), apply update.
  - Subscription: live event stream.
- **Supervision:** on launch the app checks helper health and offers one-click repair (restart, or reinstall via the bundled installer) if broken.
- **Fallback live mode:** if the helper is unavailable the app runs discovery and metrics collectors in-process (same crates) for a live view, with no history and no per-app usage, and shows a banner.

### 3.4 Updates

- Tauri updater checks a signed update manifest. The app downloads the NSIS installer and passes its path to the helper with `apply update`.
- The helper verifies the update signature against the embedded public key, refuses any version not newer than the installed one, and runs the installer silently. No UAC prompt after the initial install.
- App and helper update together as one package.

### 3.5 Data

| Table | Purpose |
|---|---|
| `devices` | id, MAC, private-MAC flag, last IP, hostname, vendor, type guess, first/last seen, label, pinned, trusted, merged-into |
| `device_presence` | device, online interval start/end |
| `samples` | metric samples (ts, target, rtt, jitter, loss, dns_ms), raw 7 days |
| `speedtests` | ts, down, up, latency, loaded latency, server |
| `usage_device` | device, hour bucket, rx, tx |
| `usage_app` | exe path, hour bucket, rx, tx |
| `alerts` | ts, device, kind, shown flag (for alerts raised while no app is running) |
| `rollups_*` | hourly and daily aggregates; raw data pruned |

- Device identity: primary key is an internal id; MAC is a unique attribute. A merge points the old entry at the surviving one and moves its history.
- Retention defaults: raw samples 7 days, hourly 90 days, daily forever. Configurable.
- Migrations are forward-only and versioned from day one. v0.2 adds `sqlite-vec` tables.

### 3.6 Eventing

Collectors in the helper push typed events (`DeviceSeen`, `DeviceLost`, `NewDevice`, `DeviceUpdated`, `DevicesMerged`, `Sample`, `SpeedTestProgress`, `UsageTick`, `Alert`) into the store and onto the IPC event stream. The app forwards them to the UI as Tauri events. UI state is a projection of events plus queries; no polling loops in the UI.

## 4. Features

### 4.1 Discovery and device list
- Active scan on start and every 60 s (configurable); mDNS and SSDP listeners continuous. Scanning is limited to the PC's own subnet(s).
- Per device: name, IP, MAC, vendor, type guess (phone, PC, TV, IoT, router...), online/offline, first seen, last seen. Private MACs (locally administered bit) are flagged.
- New device: notification and a "new" badge.
- Trust: trusted devices raise no alerts. An untrusted device raises an alert when it comes online, at most once per device per hour.
- User can label, pin, trust, and merge devices.
- Acceptance: a device joining or leaving the LAN changes state in the UI within 15 s if it answers mDNS/SSDP, and within 60 s otherwise.

### 4.2 Metrics
- Probes: gateway, 1.1.1.1, 8.8.8.8, one configurable host. 1 s cadence while the dashboard is visible, 10 s otherwise (including when the app is closed).
- DNS resolution timing against the system resolver and public resolvers.
- Wi-Fi (app, live only): SSID, band, channel, signal, link speed; nearby-network channel congestion view. If location permission is denied, the panel explains why and offers a button to open the permission setting.
- Acceptance: live latency graph updates at 1 Hz with no dropped frames; loss and jitter computed over a rolling 60 s window.

### 4.3 Speed test
- On demand and scheduled (setting; default off). Runs in the helper. Download, upload, latency, loaded latency with a bufferbloat grade.
- Server behind a `SpeedTestServer` trait. Development default: Cloudflare speed endpoints (multi-stream, accurate on fast links). **Release gate:** confirm Cloudflare's terms allow use in a distributed third-party app; if not, switch the default to M-Lab ndt7, whose results (including the client IP) are published as open data, and state that in onboarding.
- Animated gauge during the test; results stored and charted over time.
- Acceptance: result within 10% of a reference test on the same link; cancel stops traffic within 1 s.

### 4.4 Usage
- Per-app (this PC): bytes in/out per process via the ETW kernel-network provider, aggregated per executable, with friendly name and icon. Shared hosts such as `svchost.exe` are shown by service name where available.
- Per-device (LAN): from the router adapter when it has `ClientTraffic` (OpenWrt with `nlbwmon` in v0.1). Otherwise shown as "unavailable on this router" with a short explanation of what would enable it.
- Views: today, 7 days, 30 days; sort by total; drill into an app or device for an hourly chart.
- Acceptance: downloading a known 1 GB file with one app is reported for that app within 5% of the file size plus protocol overhead (measured as the adapter byte counter delta over the same period).

### 4.5 Settings and onboarding
- First run: welcome animation, helper health check, gateway detection with the chosen adapter shown, optional router credentials (OpenWrt SSH or SNMP), Wi-Fi location permission request, speed test server notice, notification preferences.
- Settings: scan interval, retention, theme, accent color, low-effects mode, router override and credentials, start at login (tray, default on), speed test schedule.
- AI provider settings arrive in v0.2. `.env` (development) and Settings (installed users) both supply them; installed users' AI keys are stored in Windows Credential Manager. `.env.example` documents the variable names.

### 4.6 Tray and notifications
- The app starts at login into the tray (setting, default on). Closing the window keeps it in the tray; Quit exits the app while the helper keeps collecting.
- Notifications are Windows toasts shown by the app. Alerts raised while no app is running are stored and shown on next launch.

### 4.7 Distribution
- NSIS installer via the Tauri bundler, per-machine install mode, WebView2 bootstrapper included.
- Code-signed binaries (certificate needed before public release); signed update manifests.

## 5. GUI and design system

Quality bar: smooth, intentional, never janky. Target 60 fps on integrated graphics.

- **Stack:** React + TypeScript, Vite, Tailwind, Framer Motion (layout and page transitions), uPlot for live charts, canvas for the network map.
- **Layout:** left nav rail (Overview, Devices, Usage, Speed, Metrics, Settings; AI in v0.2), top status bar (internet state, helper state, active router adapter), content area.
- **Motion principles:** one shared easing and duration scale; shared-element transitions between list and detail; staggered list entry; numbers tween; charts append smoothly rather than redraw; respect `prefers-reduced-motion`; low-effects setting disables blur, glow, and map animation.
- **Signature views:**
  - Overview: live health ring, latency sparkline, throughput, device count, today's top apps.
  - Devices: animated radial network map plus sortable list; device cards expand into detail with a shared-element transition.
  - Usage: stacked area by app or device, hover scrub, drill-down.
  - Speed: animated gauge and history.
- **Theming:** design tokens in CSS variables; dark default, light supported; accent color setting.
- **Accessibility:** keyboard navigable, visible focus, AA contrast, reduced-motion path, screen-reader summary text on charts.
- **Performance budget (idle):** UI under 1% CPU; chart updates batched on `requestAnimationFrame`; heavy work in Rust; app process plus its WebView2 processes under 200 MB RAM in total; helper under 50 MB.

## 6. Security and privacy

- All data stays local in v0.1. No telemetry.
- Router credentials: DPAPI-encrypted by the helper; never in the database, logs, or plain files; never sent back to the app.
- Helper IPC: local-only pipe, ACL-restricted, client SID checked, fixed typed command set, inputs validated at the boundary.
- Updates: signature verified by the helper, no downgrades.
- Active scanning only on the PC's own subnet(s); no port scanning; no packet capture.
- v0.2+: when a cloud AI provider is selected, the UI states exactly what data is sent; users can restrict it to aggregated summaries; the local provider keeps everything on-device.
- Dependencies pinned and audited (`cargo deny` in CI).

## 7. Testing and quality

- Unit tests for parsers, adapters (recorded fixtures for OpenWrt, SNMP, UPnP responses), counter-delta and rollup math, migrations, device merge.
- Fuzz tests for every parser that reads LAN or router input, and for the IPC protocol.
- Integration tests: collectors against a simulated LAN (loopback fakes), store round-trips, IPC auth (wrong SID rejected, remote rejected, version mismatch).
- UI: component tests, Playwright end-to-end against the Tauri dev build, visual regression on key screens.
- CI (GitHub Actions, Windows runner): fmt, clippy `-D warnings`, tests, installer build.
- Manual device matrix before release: Windows 11 on Ethernet and Wi-Fi, an OpenWrt router with and without `nlbwmon`, at least two other router brands, one machine with the helper stopped, location permission denied.

## 8. Milestones for v0.1

| # | Milestone | Done when |
|---|---|---|
| M0 | Scaffold | Workspace builds; Tauri window opens with design-system shell and nav; CI green; `LICENSE-MIT` and `LICENSE-APACHE` added, every core crate has `license = "MIT OR Apache-2.0"` |
| M1 | Helper + discovery | Helper service installs and runs; IPC with auth; store; live device list with presence history; trust, label, merge; new-device and untrusted alerts; tray; fallback live mode |
| M2 | Metrics + speed test | Live latency graph, DNS timing, Wi-Fi panel with permission flow, speed test with history and schedule |
| M3 | Per-app usage | ETW per-app usage with hourly and daily views |
| M4 | Router adapters | Gateway fingerprint; OpenWrt adapter with per-device usage; SNMP and UPnP adapters |
| M5 | Polish + release | Onboarding, settings, animations pass, signed installer, silent update via helper tested |

M1 is the first thin vertical slice: it exercises the helper, IPC, store, events, Tauri shell, and UI design system end to end.

## 9. Risks

| Risk | Mitigation |
|---|---|
| Per-device usage unavailable on most consumer routers | Capability model hides the feature honestly; more adapters in v0.2 |
| OpenWrt router lacks `nlbwmon` | Detect and show the install hint; client list still works |
| Helper runs as LocalSystem and parses LAN input | Rust, no `unsafe` in parsers, fuzzing, strict IPC boundary |
| Location permission denied | Wi-Fi panel explains and links to the setting; rest of the app unaffected |
| Cloudflare terms disallow third-party use | Release gate; M-Lab ndt7 fallback behind the same trait |
| Code-signing cost and SmartScreen reputation | Budget for an OV/EV certificate before public release |
| Antivirus flagging scanning behavior | Sign binaries, document behavior, submit to vendors, no capture |
| WebView2 missing | Installer bootstraps the WebView2 runtime |
| Animation jank on weak GPUs | Performance budget, reduced motion, low-effects setting |

## 10. Remaining decisions (non-blocking)

- Pro pricing and license-key mechanism (v0.3).
- Name conflicts check for "Lanhawk" before public launch.
