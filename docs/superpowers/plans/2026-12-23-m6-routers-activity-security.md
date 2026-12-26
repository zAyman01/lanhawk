# M6 plan: more routers, activity, data plan, security

Design: [2026-12-23-m6-routers-activity-security-design.md](../specs/2026-12-23-m6-routers-activity-security-design.md). Work happens task by task, tests first where there is behavior to test. Status: tasks 1 to 12 done; results in [m6-acceptance.md](../../m6-acceptance.md).

## Global Constraints

- Everything in the M1 to M5 Global Constraints still holds, except the two decisions replaced below.
- Store migration 5; IPC `PROTOCOL_VERSION` 5. One of each for the whole milestone.
- No new npm packages. New Rust dependencies only from crates already in `Cargo.lock` (such as `hyper`, `hyper-util`, `http-body-util`, `native-tls`, `tokio-native-tls`, `sha2`, `webview2-com`).
- No router writes. SOAP, SSH, API and web calls are read-only.
- App version stays 0.1.0 until the owner releases.

## Plan decisions

- **Replaces "WAN totals are shown as a rate and are not stored" (M4).** They are stored per "meter" by local hour and day; the data plan needs them. A meter is a router, by its MAC, or this PC.
- **Replaces "Selection: ... `wants_login` only for OpenWrt" (M4).** Any recognised adapter that needs a login produces the hint.
- **`AdapterKind::Openwrt` is renamed `Ssh`**, with `openwrt` still accepted when reading stored settings and logins.
- **WAN counters:** a drop is a 32-bit wrap only when the router (or its connection) stayed up for the whole time between the two reads and the other counter did not fall. Otherwise it counts as zero and sets a new baseline, like device counters. The speed is then unknown, not 0.
- **The router crate has one HTTP client** (`hyper`, bound to the gateway's address) and no `reqwest`: redirects, proxies and other hosts are impossible instead of switched off.
- **Device type has a rank:** vendor 1, hostname 2, advertised service 3, gateway 4, user 9. A guess replaces the stored type only when its rank is higher, so sources cannot fight. Rows from before migration 5 get rank 1. New types: watch, server or NAS, switch or access point.
- **A device stays online after one lost ARP reply:** the sweep asks known addresses first, and again up to two times beside the rest of the sweep. Leaves still show within one sweep.
- **Networks** are looked at from the start and every 5 s; joining one starts a sweep at once.
- **First start:** the first sweep of an empty database, and each takeover by the fallback mode, is a baseline without new-device alerts. This PC is trusted from the start, the router is not.
- **Ping timeout:** `win/icmp.rs` asks Windows for up to two steps of 500 ms more than wanted and keeps the wanted timeout itself.
- **Reply limits:** the device list returns at most 1,024 devices (pinned first, then the last seen) and a device's presence at most 4,000 times online (the newest). Both stay inside the 1 MiB frame in the worst case.
- **Alert value:** one integer column. `internet_back`: length in ms. `data_limit`: 80 or 100.
- **Data plan cycle:** local days. A renewal day past the end of a month means its last day.
- **Data plan source:** the router that reported last in this cycle, else this PC's internet traffic without the LAN. Checked once a minute.
- **Data plan correction** is stored as the provider's figure and what was counted at that moment, for one cycle; the next one ignores it.
- **MD5** (required by the FRITZ!Box login digest) is a small safe implementation in `lanhawk-router`, checked against the RFC 1321 vectors. It is used for nothing else.
- **ZTE session:** kept between polls and closed on shutdown (3 s limit) or login change, never after the gateway changed. When the router reports the session ended, the next login waits 15 minutes, so the user's own visit to the router page is not interrupted. A visit that was not used for 3 minutes, such as after this PC slept, is not continued.
- **CSV** is made in the UI and saved by WebView2's own download, to the user's Downloads folder. No backend command, no file dialog plugin.
- **Single instance** uses a named event in the user's session, with its own name for debug builds. No plugin.
- **Outages are not replayed** as notifications when the app starts later; the Activity page lists them.
- **Wi-Fi congestion:** the own network and its other access points are not rivals; 5 and 6 GHz are judged in blocks of 80 MHz.
- **UI motion:** no endless animation, and values that change every second are drawn directly. Both cost whole percents of processor time without telling anything.
- **Charts:** one y-axis each, one palette of eight colors in a fixed order, lines break where nothing was measured.

## Tasks

1. Icon: drawing, small-size variant, all sizes, nav logo, tray.
2. Core types, protocol 5, validation.
3. Store: migration 5, alerts without device, outages, WAN usage, type rank, forget, set type.
4. Scan: type guesses, advertised names, ARP retry, Wake-on-LAN.
5. Metrics: outage detector.
6. Router crate: pinned TLS, `ssh` script, UPnP extras, FRITZ!Box, MikroTik, ZTE, detection.
7. Helper: watcher, outage task, data plan, handlers.
8. Wi-Fi: measured signal, security of the current link.
9. App: fallback, commands, alerts, tray, single instance, export, CSP.
10. UI: router login and guides, devices, activity, data plan, security, settings, latency ranges, lazy pages, error boundary, themes.
11. Docs: README, requirements, spec, AGENTS.
12. Reviews, in-app check, full gate.
