# Lanhawk

*Lanhawk*: a hawk watching over your LAN. A Rust desktop app for Windows 11 that sees everything on your network, measures it, and helps you manage and optimize it, with an AI agent (planned for v0.3) that proposes configuration changes for you to approve.

Status: v0.1.0 is the first release. It has no AI features yet; those come in v0.2 (assistant) and v0.3 (agent). This source is ahead of the release: see [New since v0.1.0](#new-since-v010).

- Requirements: [docs/requirements.md](docs/requirements.md)
- v0.1 spec: [docs/spec-v0.1.md](docs/spec-v0.1.md)
- Making a release: [docs/release.md](docs/release.md)

## Install

Needs 64-bit Windows 11.

1. Download `Lanhawk_0.1.0_x64-setup.exe` from [Releases](https://github.com/zAyman01/lanhawk/releases).
2. Run it and accept the administrator prompt; the installer sets up the background service. The installer is not signed, so SmartScreen may warn first: choose **More info**, then **Run anyway**.
3. Lanhawk opens with a short setup guide. Closing the window keeps it in the tray; **Quit** in the tray menu exits the app, and the service keeps recording. The app also starts with Windows, which you can turn off in Settings.

To uninstall, use Windows **Settings > Apps**. Your history and saved router logins stay in `%ProgramData%\Lanhawk`; delete that folder to remove them.

Limits of v0.1.0:

- **No automatic updates.** Install newer versions by running their installer over this one. Your data is kept.
- **It scans every network this PC joins**, also at work or in a hotel, where scanning may not be allowed, and adds the devices it finds to your list. To prevent that, choose **Quit** in the tray menu and stop the Windows service **Lanhawk Helper** before you join. The next version asks first, see below.
- **Data use per device** needs an OpenWrt router with `nlbwmon`. OpenWrt and SNMP support has been tested against recorded and simulated routers only, not real ones.

## New since v0.1.0

In this source, not released yet. The reasons are in the [M6 design](docs/superpowers/specs/2026-12-23-m6-routers-activity-security-design.md), the checks in [docs/m6-acceptance.md](docs/m6-acceptance.md).

- **It asks before it scans.** Lanhawk scans a network only after you allow it. It asks once per network and remembers the answer. After an update it asks about your home network too, and scanning pauses until you answer. Pings, speed tests and data use per app go on everywhere.
- **More routers.** Logins for ASUS (ASUSWRT, Merlin), DD-WRT, FreshTomato, FRITZ!Box, MikroTik and ZTE beside OpenWrt and SNMP, each with the steps to prepare the router.
- **Activity.** A year of alerts and internet outages, each outage with its length and whether the router or the connection behind it failed.
- **Data plan.** A monthly limit, what is left per day, and a warning at 80% and at 100%.
- **Security.** Checks of the Wi-Fi protection, open ports, the router's page and unknown devices, each with what to do about it.
- **Devices.** Search, filters, your own device type, wake (Wake-on-LAN), forget, trust all, and better names and types.
- **Latency history** for 30 days and a year, CSV export, a theme that follows Windows, Windows contrast themes, zoom with Ctrl and + or -, a tray tooltip with the current state, and one running copy of the app.
- **Fixed.** Packet loss was shown too high, because Windows often stopped waiting for a reply too early; loss recorded before keeps its wrong value. The needle of the speed gauge never moved. The network health score could fall below zero. The device list and the map kept the processor busy without anyone using them.

## Vision

One beautiful window that answers: who is on my network, what are they using, how fast is it, what is wrong, and what could fix it.

## Feature areas

1. **Discovery**: all devices on your network (ARP sweep, mDNS, SSDP, NetBIOS, MAC vendor lookup) and nearby Wi-Fi networks. Live device map and list with names, IPs, vendors, types, online/offline history, trust and alerts.
2. **Metrics**: latency, jitter, packet loss, DNS timing, gateway health, internet outages, Wi-Fi signal, channel, and congestion.
3. **Speed tests**: on demand and scheduled, with history and trend charts.
4. **Usage**: per app on this PC (Windows ETW), for the whole network with a data plan, and per device where the router counts it, by hour and day.
5. **Security**: what Lanhawk can tell about how safely the network is set up. It only reads; it changes nothing and scans no ports.
6. **AI** (v0.2+):
   - **RAG**: ask questions over your own history, logs, and imported router docs ("why was Wi-Fi slow last Tuesday?").
   - **Agent** (Pro, v0.3): diagnoses problems and proposes config changes (DNS, channel, QoS, DHCP reservations). Every change is shown as a diff, needs your approval, is snapshotted, and can be rolled back. It never acts on its own.
7. **GUI**: the headline quality bar. Animated live graphs, smooth transitions, radial device map, dark/light themes, 60 fps.

## Stack

| Layer | Choice |
|---|---|
| Shell | Tauri v2 (system WebView2) |
| UI | React + TypeScript, Vite, Tailwind, Framer Motion, uPlot |
| Core | Rust workspace of domain crates, tokio |
| Background | `lanhawk-helper` Windows service: collects 24/7, owns the database |
| Storage | SQLite (`rusqlite`); `sqlite-vec` for embeddings from v0.2 |
| Network | Win32 IP Helper and Native WiFi APIs, `mdns-sd`, `ferrisetw` (ETW), `russh` (router SSH), `hyper` with the Windows TLS stack (router web interfaces) |
| AI | Pluggable: Ollama (local) or Gemini (cloud), from v0.2 |

## Key decisions

- **Router support is dynamic.** Lanhawk fingerprints the gateway, picks the best adapter, and shows only what that router supports. The adapters are listed under [Development](#development).
- **Plug and play.** One installer sets up the app and a background service. The service keeps recording while the app is closed; the user never manages it. Single UAC prompt at install, silent updates after that (off in v0.1.0).
- **No packet capture.** No Npcap, no traffic interception.
- **Local and private.** All data stays on the PC. No telemetry.
- **AI is pluggable via `.env`** (from v0.2; nothing reads these yet). `LANHAWK_AI_PROVIDER=ollama|gemini`, plus `GEMINI_API_KEY`, `GEMINI_MODEL`, `OLLAMA_HOST`, `OLLAMA_MODEL`. `.env` is gitignored; see `.env.example`. Embeddings follow the provider.
- **Open-source core, paid Pro.** Core licensed MIT OR Apache-2.0. Pro is the AI agent, in separate crates.
- **Windows 11 first.** OS-specific code sits behind traits so ports stay possible.

## Development

Needs Rust (stable, MSVC), Node 24 and pnpm 11.

```powershell
pnpm install
cargo run -p lanhawk-helper -- console   # helper in the foreground, as you (own terminal)
pnpm dev                 # runs the Vite dev server and the Tauri app
pnpm --dir ui test       # UI logic tests
pnpm build               # release helper + NSIS installer in target/release/bundle/nsis/
                         # (tauri.bundle.json adds the helper exe; only this build has it)
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

Without the console helper, the app runs in live-only fallback mode. Console mode stores data in `%LOCALAPPDATA%\Lanhawk-dev` (or `--data-dir PATH`); the installed service uses `%ProgramData%\Lanhawk`.

The Metrics page probes the gateway, `1.1.1.1`, `8.8.8.8` and an optional extra host every second while it is open (every 10 seconds otherwise, recorded by the helper even with the app closed), times DNS lookups, and shows the Wi-Fi panel. Wi-Fi details are read by the app, not the helper, because Windows only shares them with apps that have location permission. The Speed page runs speed tests in the helper, on demand or on a schedule (off by default).

The helper looks at the default gateway and picks a router adapter:

| Adapter | Routers | Reads |
|---|---|---|
| `ssh` | OpenWrt, ASUSWRT and Merlin, DD-WRT, FreshTomato | device names, internet totals; on OpenWrt also port forwards and, with `nlbwmon`, data use per device |
| `fritzbox` | FRITZ!Box, over TR-064 | device names, internet totals, port forwards |
| `mikrotik` | RouterOS 6.43 or later, over its API | device names, internet totals, port forwards; data use per device with Kid Control |
| `zte` | ZTE home routers, over their web page | device names, internet totals on the models that have them |
| `snmp` | routers with SNMP v2c or v3 | internet totals, devices |
| `upnp_igd` | routers with UPnP | internet totals, public address, the port forwards that apps opened |
| `passive` | every router | nothing; Lanhawk uses the PC's own scans |

UPnP also runs beside the other adapters and fills in what they lack. Logins are entered in Settings and stored by the helper only, encrypted with DPAPI. SSH works only with routers that have an Ed25519 or ECDSA host key (OpenWrt from 21.02): Lanhawk does not support RSA.

Live checks that need real hardware are `#[ignore]`d tests:

```powershell
cargo test -p lanhawk-scan --test live -- --ignored --nocapture      # one sweep of the network this PC is on, without asking
cargo test -p lanhawk-router --test live -- --ignored --nocapture    # recognizes the router, without asking; sends no login
cargo test -p lanhawk-metrics --test live -- --ignored --nocapture   # probes and a Cloudflare speed test
cargo test -p lanhawk-wifi --test live -- --ignored --nocapture      # Wi-Fi snapshot
# from an elevated terminal: ETW per-app usage
cargo test -p lanhawk-usage --test live -- --ignored --nocapture --test-threads 1
```

Layout: `crates/` holds the Rust workspace (`lanhawk-app` is the Tauri app, `lanhawk-helper` the service, the rest are domain crates); `ui/` holds the React frontend.

## Before going public

These need the project owner. [docs/release.md](docs/release.md) has the steps.

- **Update key.** `crates/lanhawk-core/update-key.pub` is empty, so updates are off until the owner creates a key. The app reads updates without signing in to GitHub, so this repository must also be public for them to work.
- **Code-signing certificate.** Without one, SmartScreen warns about the installer.
- **Speed test server terms.** Speed tests use Cloudflare's endpoints. Confirm that Cloudflare's terms allow this in a distributed third-party app; otherwise switch the default `SpeedTestServer` to M-Lab ndt7 and say so in onboarding.
- **Device matrix.** Spec section 7 lists the hardware to test on; [docs/m4-m5-acceptance.md](docs/m4-m5-acceptance.md) and [docs/m6-acceptance.md](docs/m6-acceptance.md) say what has been checked so far.

## License

The core is licensed under either of MIT or Apache-2.0, at your option. Pro crates are licensed separately.
