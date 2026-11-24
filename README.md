# Lanhawk

*Lanhawk*: a hawk watching over your LAN. A Rust desktop app for Windows 11 that sees everything on your network, measures it, and helps you manage and optimize it, with an AI agent that proposes configuration changes for you to approve.

Status: M0 scaffold done (workspace, Tauri shell with nav, CI). Next: M1.

- Requirements: [docs/requirements.md](docs/requirements.md)
- v0.1 spec: [docs/spec-v0.1.md](docs/spec-v0.1.md)

## Vision

One beautiful window that answers: who is on my network, what are they using, how fast is it, what is wrong, and what could fix it.

## Feature areas

1. **Discovery**: all devices on your network (ARP sweep, mDNS, SSDP, NetBIOS, MAC vendor lookup) and nearby Wi-Fi networks. Live device list with names, IPs, vendors, online/offline history, trust and alerts.
2. **Metrics**: latency, jitter, packet loss, DNS timing, gateway health, Wi-Fi signal, channel, and congestion.
3. **Speed tests**: on demand and scheduled, with history and trend charts.
4. **Usage**: per-app on this PC (Windows ETW) and per-device on the LAN where the router supports it (OpenWrt in v0.1, more brands later), by hour and day.
5. **AI** (v0.2+):
   - **RAG**: ask questions over your own history, logs, and imported router docs ("why was Wi-Fi slow last Tuesday?").
   - **Agent** (Pro, v0.3): diagnoses problems and proposes config changes (DNS, channel, QoS, DHCP reservations). Every change is shown as a diff, needs your approval, is snapshotted, and can be rolled back. It never acts on its own.
6. **GUI**: the headline quality bar. Animated live graphs, smooth transitions, radial device map, dark/light themes, 60 fps.

## Stack

| Layer | Choice |
|---|---|
| Shell | Tauri v2 (system WebView2) |
| UI | React + TypeScript, Vite, Tailwind, Framer Motion, uPlot |
| Core | Rust workspace of domain crates, tokio |
| Background | `lanhawk-helper` Windows service: collects 24/7, owns the database |
| Storage | SQLite (`rusqlite`); `sqlite-vec` for embeddings from v0.2 |
| Network | Win32 IP Helper and Native WiFi APIs, `mdns-sd`, `ferrisetw` (ETW), `russh` (OpenWrt) |
| AI | Pluggable: Ollama (local) or Gemini (cloud), from v0.2 |

## Key decisions

- **Router support is dynamic.** Lanhawk fingerprints the gateway, picks the best adapter, and shows only what that router supports. v0.1 adapters: OpenWrt, SNMP, UPnP IGD, passive.
- **Plug and play.** One installer sets up the app and a background service. The service keeps recording while the app is closed; the user never manages it. Single UAC prompt at install, silent updates after that.
- **No packet capture.** No Npcap, no traffic interception.
- **Local and private.** All data stays on the PC. No telemetry.
- **AI is pluggable via `.env`.** `LANHAWK_AI_PROVIDER=ollama|gemini`, plus `GEMINI_API_KEY`, `GEMINI_MODEL`, `OLLAMA_HOST`, `OLLAMA_MODEL`. `.env` is gitignored; see `.env.example`. Embeddings follow the provider.
- **Open-source core, paid Pro.** Core licensed MIT OR Apache-2.0. Pro is the AI agent, in separate crates.
- **Windows 11 first.** OS-specific code sits behind traits so ports stay possible.

## Development

Needs Rust (stable, MSVC), Node 24 and pnpm 11.

```powershell
pnpm install
cargo run -p lanhawk-helper -- console   # helper in the foreground, as you (own terminal)
pnpm dev                 # runs the Vite dev server and the Tauri app
pnpm build               # release helper + NSIS installer in target/release/bundle/nsis/
                         # (tauri.bundle.json adds the helper exe; only this build has it)
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

Without the console helper, the app runs in live-only fallback mode. Console mode stores data in `%LOCALAPPDATA%\Lanhawk-dev` (or `--data-dir PATH`); the installed service uses `%ProgramData%\Lanhawk`.

The Metrics page probes the gateway, `1.1.1.1`, `8.8.8.8` and an optional extra host every second while it is open (every 10 seconds otherwise, recorded by the helper even with the app closed), times DNS lookups, and shows the Wi-Fi panel. Wi-Fi details are read by the app, not the helper, because Windows only shares them with apps that have location permission. The Speed page runs speed tests in the helper, on demand or on a schedule (off by default).

Live checks that need real hardware are `#[ignore]`d tests: `cargo test -p lanhawk-metrics --test live -- --ignored --nocapture` (probes and a Cloudflare speed test) , `cargo test -p lanhawk-wifi --test live -- --ignored --nocapture` (Wi-Fi snapshot) and, from an elevated terminal, `cargo test -p lanhawk-usage --test live -- --ignored --nocapture --test-threads 1` (ETW per-app usage).

Layout: `crates/` holds the Rust workspace (`lanhawk-app` is the Tauri app, `lanhawk-helper` the service, the rest are domain crates); `ui/` holds the React frontend.

## Before release

- **Speed test server terms.** The development default is Cloudflare's speed test endpoints. Confirm Cloudflare's terms allow use in a distributed third-party app; otherwise switch the default `SpeedTestServer` to M-Lab ndt7 and say so in onboarding.

## Next steps

1. M1: helper + discovery + live device list (see the spec, section 8).
2. M2: metrics, Wi-Fi panel and speed tests (`docs/superpowers/plans/2026-11-23-m2-metrics-speedtest.md`).

## License

The core is licensed under either of MIT or Apache-2.0, at your option. Pro crates are licensed separately.
