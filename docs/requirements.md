# Lanhawk Requirements

Consolidated record of everything gathered so far. Source of truth for scope; the architecture and plan are in [spec-v0.1.md](spec-v0.1.md).

## 1. Product statement

Lanhawk is a Rust desktop app that manages the user's network. It sees all devices on the network and nearby Wi-Fi networks, gathers metrics, tests speed, shows usage, and includes AI features (a RAG assistant and an agent) that help optimize the network and its configuration.

## 2. Original requests (from the user)

| ID | Requirement |
|---|---|
| R1 | Desktop app written in Rust |
| R2 | Manage the user's network |
| R3 | See all devices around the user |
| R4 | Gather all network metrics |
| R5 | Test network speed |
| R6 | AI features: a RAG and/or an agent that can optimize the network and configurations |
| R7 | Show currently connected devices |
| R8 | Show device usage by day and by app, as accurately as possible |
| R9 | Highly good-looking GUI with animations and clean transitions |

Added on 2026-12-23, after v0.1.0:

| ID | Requirement |
|---|---|
| R10 | Work with most routers |
| R11 | More features, in an app that is complete, user friendly, fast, accurate and secure |
| R12 | A better, more creative icon |

## 3. Decisions

| ID | Topic | Decision |
|---|---|---|
| D1 | Name | **Lanhawk**. Earlier candidates Netra and Nodus dropped (`nodus` crate exists). Domain and trademark not yet checked. |
| D2 | Router support | Dynamic, not tied to one model. Adapter framework with capability detection; UI shows only what the detected router supports. |
| D3 | Usage scope | Per-device for all LAN devices (needs router support). Per-app only for the PC running Lanhawk. |
| D4 | AI providers | Pluggable. Cloud: **Gemini**. Local: **Ollama**. Selected by `LANHAWK_AI_PROVIDER`. |
| D5 | Agent autonomy | **Propose and approve only.** Every change is shown as a diff, needs explicit approval, is snapshotted, and is reversible. No autonomous or unattended mode. |
| D6 | Privileges | A helper service is installed with the app. The user never launches or manages it. Plug and play. |
| D7 | Frontend | React + TypeScript on Tauri v2 (system WebView2). |
| D8 | Audience | Distributed to others: installer, signing, auto-update, onboarding required. |
| D9 | Embeddings | Follow the AI provider (Gemini embeddings for cloud, Ollama for local). |
| D10 | License | Open-source core under **MIT OR Apache-2.0** (dual license, Rust convention), plus paid Pro tier. Pro = the AI agent (v0.3). |
| D11 | Platform | Windows 11 only for the first release. |
| D12 | "Devices around" | LAN devices plus nearby Wi-Fi networks (for channel congestion). Bluetooth is out of scope. |
| D13 | Background collection | Collection runs 24/7 in the helper service, even when the app window is closed. The helper owns the database. |
| D14 | First router adapter with per-device usage | **OpenWrt** in v0.1 (over SSH, using `nlbwmon` for per-client traffic). Other brands later. |
| D15 | Trusted devices | Trusted devices never raise alerts. Untrusted devices get a badge and an alert when they come online. |
| D16 | No packet capture | No raw capture and no Npcap (its free license forbids bundling). No ARP spoofing or gateway-mode capture. |
| D17 | Installer | NSIS, per-machine install (required for the service). |
| D18 | No telemetry in v0.1 | There is no backend to send it to. Revisit if a backend ever exists. |

Decided by the builder for R10 to R12; the owner has not reviewed them:

| ID | Topic | Decision |
|---|---|---|
| D19 | Which routers get a login | Those whose protocol is documented, or could be confirmed on the device itself: SSH firmwares, FRITZ!Box, MikroTik, ZTE. Other brands get SNMP and UPnP where they have them, because a guessed protocol would show wrong numbers. |
| D20 | What needs no alert (extends D15) | This PC is trusted from the start. The devices found by the first scan after the user allowed a network (D23) raise no alerts, since all of them are new. The router is not trusted by itself: a stranger that takes over its address has to raise an alert. |
| D21 | Data plan | Measured with the router's own counter where it has one, else with this PC's traffic, and the UI says which. The user can enter the provider's figure at any time. |
| D22 | Security page | Read-only checks of facts Lanhawk already has. It never scans ports or tries passwords, and says when a check could not be done. |

Decided by the owner on 2026-12-25:

| ID | Topic | Decision |
|---|---|---|
| D23 | Asking before a scan | Lanhawk scans a network only after the user allowed it, and asks once per network. The setup guide asks on the very first start; an existing installation is asked once too, also at home. |

## 4. Functional requirements

### 4.1 Discovery and devices
- FR-1 Discover devices on the local subnet (ARP sweep, OS neighbor table, mDNS, SSDP, NetBIOS name query) and show a live connected-device list, on networks the user allowed. (R3, R7, D23)
- FR-2 Per device: name, IP, MAC, vendor, type guess, online state, first and last seen. Devices using a private (randomized) MAC are flagged as such.
- FR-3 Online/offline history per device. Notification when a new device appears, except those of the first scan after the user allowed a network. (D20, D23)
- FR-4 User can label, pin, and trust devices, and merge two entries that are the same device (e.g. after a phone changes its private MAC).
- FR-5 Trusted devices raise no alerts. An untrusted device raises an alert when it comes online, at most once per device per hour. (D15, D20)
- FR-26 User can search and filter devices, set a device's type, wake a sleeping one (Wake-on-LAN), forget one that is offline, and trust all untrusted devices at once after seeing the list. (R11)

### 4.2 Metrics and speed
- FR-6 Continuous latency, jitter, packet loss, DNS timing, gateway health. (R4)
- FR-7 Wi-Fi details (SSID, band, channel, signal, link speed) and a nearby-network channel congestion view. Requires Windows location permission; if denied, the panel explains why and offers a button to grant it. (D12)
- FR-8 Speed test (download, upload, latency, loaded latency), on demand and scheduled, with history. Cancel works mid-test. (R5)
- FR-27 Internet outages are detected 24/7 and kept with their length and whether the router or the connection behind it failed. An alert says when one begins and ends. (R11)
- FR-28 Latency and packet loss history for 24 hours, 7 days, 30 days and a year. (R11)

### 4.3 Usage
- FR-9 Per-app usage on this PC by hour and day. (R8)
- FR-10 Per-device usage by hour and day when the router adapter supports it (OpenWrt with `nlbwmon`, MikroTik with Kid Control). Otherwise the UI says it is unavailable on this router and explains what would enable it. (R8, D3, D14)
- FR-11 Views for today, 7 days, 30 days, with drill-down to an hourly chart.
- FR-29 Internet use of the whole network, and a data plan: monthly limit, renewal day, what is left, the pace, and an alert at 80% and at 100%, each once per cycle. (R11, D21)

### 4.4 Router integration
- FR-12 Fingerprint the gateway and select the best adapter automatically, with manual override. (D2)
- FR-13 Capability flags drive the UI: `ListClients`, `ClientTraffic`, `ReadConfig`, `WriteConfig`, `Reboot`. Unsupported features are hidden.
- FR-14 Adapters: `ssh` (OpenWrt, ASUSWRT, DD-WRT, FreshTomato), `fritzbox`, `mikrotik`, `zte`, `snmp`, `upnp_igd`, and `passive` (always available, no router access). v0.1.0 has OpenWrt, `snmp`, `upnp_igd` and `passive`. Spec 3.2 says what each reads. (R10, D19)
- FR-15 Router credentials are stored only by the helper, encrypted with Windows DPAPI under the service account. Never in the database or plain files.

### 4.5 AI (v0.2 and v0.3)
- FR-16 Provider abstraction with Ollama and Gemini, configured by `.env` (development) and in-app settings (installed users). (D4)
- FR-17 RAG assistant answering questions over the user's own history and logs, plus router documents the user imports (PDF, Markdown, text). (R6)
- FR-18 Agent that diagnoses problems and proposes configuration changes (DNS, channel, QoS, DHCP reservations). Propose and approve only, with snapshot and rollback. (R6, D5)
- FR-19 The agent acts only through a fixed set of audited tools.

### 4.6 App behavior and distribution
- FR-20 Helper service installed with the app, auto-started, self-repairing, never launched by the user. It collects 24/7 and owns the database. (D6, D13)
- FR-21 The app starts at login into the system tray (setting, on by default) so notifications work while the window is closed. Alerts raised while no app is running are shown on next launch.
- FR-22 If the helper is unavailable, the app still shows live discovery and metrics (no history, no per-app usage) with a banner and a one-click repair. It scans only networks that the helper said are allowed since the app started, or that the user allows then. (D23)
- FR-23 First-run onboarding: helper check, whether to scan this network, gateway detection and adapter shown, optional router credentials, Wi-Fi location permission, speed test server notice, notification preferences. AI provider choice is added in v0.2.
- FR-24 Settings: whether to scan this network, scan interval, retention, theme, accent color, low-effects mode, router override, start at login, speed test schedule.
- FR-25 Signed NSIS installer, auto-update with no extra UAC prompt, WebView2 bootstrap. (D8, D17)
- FR-30 Activity page: alerts and outages of the last year in one list, with filters. (R11)
- FR-31 Security page: checks of Wi-Fi protection, open ports, the router's page, SNMP, UPnP, shared addresses and untrusted devices, each with a plain explanation and a next step. (R11, D22)
- FR-32 Export of devices, usage, speed tests and activity as CSV. (R11)
- FR-33 One running copy of the app per Windows session; a second start brings its window forward. (R11)
- FR-34 On a network without an answer nothing is scanned and no router is asked. A banner on every page asks, and one notification does while the window is hidden. After a no, the pages, the status bar and the tray say that the network is not scanned. Pings, DNS lookups, speed tests and per-app usage go on. (D23)

## 5. GUI requirements (R9)

- UI-1 Animated live charts, smooth page and shared-element transitions, staggered list entry, tweened numbers.
- UI-2 Radial animated network map of devices, plus sortable list; cards expand into detail.
- UI-3 Dark default, light and "same as Windows" supported, design tokens, accent color setting.
- UI-4 60 fps target on integrated graphics; respect reduced motion; low-effects option. Nothing animates without end: the map rests when nobody uses the app.
- UI-5 Accessible: keyboard navigation, focus states, AA contrast (3:1 for the edges of controls), chart text summaries, Windows contrast themes, zoom up to 200% without losing content.
- UI-6 Performance budget at idle: UI under 1% CPU; app process plus its WebView2 processes under 200 MB RAM in total; helper under 50 MB RAM.

## 6. Non-functional requirements

- NF-1 Privacy: data local by default; no telemetry; cloud AI shows exactly what data it sends and can be limited to aggregated summaries.
- NF-2 Security: helper IPC on a named pipe that rejects remote clients and is ACL-restricted to the installing user and Administrators; fixed, typed command set; inputs validated at the boundary; active scanning only on the user's own subnet, and only on a network the user allowed (D23); no port scanning.
- NF-3 Reversibility: any change applied to a router is snapshotted and can be rolled back.
- NF-4 Extensibility: OS-specific code behind traits so other platforms can be added later; Pro code in separate crates from the open-source core.
- NF-5 Quality: unit, integration, UI and visual regression tests; CI on Windows with fmt, clippy, tests, installer build; dependency audit.

## 7. Technology choices

Rust workspace, tokio, Tauri v2, React + TypeScript + Vite + Tailwind + Framer Motion, uPlot for live charts, canvas for the network map, SQLite (`rusqlite`) with `sqlite-vec` from v0.2, `mdns-sd`, `ferrisetw` (ETW), `russh` (router SSH), `hyper` with `native-tls` (router web interfaces), Win32 IP Helper (`SendARP`, `IcmpSendEcho`, neighbor table) and Native WiFi APIs via the `windows` crate. Details in the spec.

## 8. Release scope

| Release | Contents | Tier |
|---|---|---|
| v0.1 | FR-1 to FR-15, FR-20 to FR-25, all GUI requirements | Free |
| Next (built, number not decided) | FR-26 to FR-34; router adapters `ssh`, `fritzbox`, `mikrotik`, `zte` | Free |
| v0.2 | FR-16, FR-17 (RAG chat); UniFi adapter | Free |
| v0.3 | FR-18, FR-19 (agent, router write support) | Pro |

## 9. Out of scope (for now)

Linux and macOS, cloud sync, multi-network profiles, port scanning, packet capture, Bluetooth devices, unattended agent changes, telemetry, per-app usage for other LAN devices (not observable from one PC), multiple Windows user accounts sharing one helper.

## 10. Risks

- Most consumer routers do not expose per-device traffic. Per-device usage works only with supported adapters; the UI says so plainly elsewhere.
- OpenWrt per-client traffic needs the `nlbwmon` package on the router; the app detects it and shows how to install it if missing.
- ZTE has no public protocol description. That adapter follows the router's own login page and community findings, and models differ.
- Code-signing certificate cost and SmartScreen reputation before public release. v0.1.0 is unsigned.
- Antivirus false positives on scanning behavior.
- The helper runs as LocalSystem and parses data from LAN devices; parsers must be fuzzed and free of `unsafe`.

## 11. Open items (non-blocking for v0.1 development)

- Speed test default server: Cloudflare's terms for third-party apps must be confirmed before public release (see spec 4.3).
- Pro pricing and license-key mechanism (needed by v0.3).
- Domain and trademark check for "Lanhawk" before public launch.
