# M6 design: more routers, activity, data plan, security

Status: built; this text describes what was built. It was written from the owner's request of 2026-12-23 ("make sure the app is full", "change the icon", "add more features", "accurately and securely", "user friendly and performant", "works with most of the routers"). The choices below are the builder's; the owner has not reviewed them. What was tested is in [m6-acceptance.md](../../m6-acceptance.md).

## Why

An audit of v0.1.0 found the app complete against its own requirements (FR-1 to FR-15, FR-20 to FR-25), but thin in three places:

1. Router support is OpenWrt, SNMP and UPnP. Most homes have none of the first two.
2. The helper records a lot that the UI never shows: alerts, latency beyond 7 days, internet failures.
3. Defects and rough edges (section 6).

## Goals

- Useful on any router, and more useful on many: Linux routers over SSH, FRITZ!Box, MikroTik, ZTE.
- Answer three everyday questions: "was it my provider or my Wi-Fi?", "how much of my data plan is left?", "is my network set up safely?".
- A new icon that reads as a hawk and as a network at 16 px.
- Every audit defect fixed.

## Not goals

- No writes to a router (v0.3, Pro), no port scanning, no packet capture, no telemetry, no multi-network profiles.
- No adapter for a protocol that could not be confirmed from the vendor or from the device itself. UniFi (direction of its byte counters is undocumented), TP-Link, Netgear and Huawei web logins are left out for that reason.

## Approaches considered

**Router support.** (a) One adapter per brand, each built from community reverse engineering: widest list, least certain. (b) Only documented protocols plus UPnP: certain, but leaves out the owner's own router. (c, chosen) Documented protocols, one brand (ZTE) whose login page was confirmed on the owner's router, and UPnP running next to every adapter to fill what it lacks.

**Self-signed router certificates.** (a) Plain HTTP: the login crosses the network readable. (b) Accept any certificate: no better against an active attacker. (c, chosen) Trust on first use, like SSH: the SHA-256 of the public key is pinned with the login and checked before the first HTTP byte is sent. The key, not the certificate, because a router that renews its certificate keeps the key.

**Outages.** (a) Derive them in the UI from samples: lost after 7 days, and no alert while the app is closed. (b, chosen) The helper detects them from its ping rounds and stores each one.

## 1. Routers

| Adapter | Reads | Login |
|---|---|---|
| `ssh` (was `openwrt`) | model, firmware, clients, internet totals; on OpenWrt also port forwards and, with `nlbwmon`, data per device | user + password or key |
| `fritzbox` | model, firmware, clients, internet totals, port forwards, over TR-064 | user + password, over TLS only |
| `mikrotik` | model, firmware, clients, internet totals, port forwards; data per device with Kid Control | user + password, port 8728 or TLS 8729 |
| `zte` | model, firmware, clients, internet totals where the firmware has them | user + password |
| `snmp`, `upnp_igd`, `passive` | as before | as before |

- `ssh` runs one read-only script that works on OpenWrt, ASUSWRT and Merlin, DD-WRT, FreshTomato and other BusyBox firmwares: each section falls back to the next known source.
- UPnP runs beside the chosen adapter unless the user picked "Don't use the router". It supplies internet totals when the adapter has none, plus public address, connection uptime and port forwards.
- Detection recognises the login page of each kind and says which login would help. It also returns the maker, whether the router's page is encrypted, and whether SNMP answers `public`.
- The helper looks for the router every 5 s until it finds one.
- Errors that a person can act on have their own words: refused login, missing right, service turned off, closed port, "later" with the reason.
- Settings has "Open router page", built by the backend from the gateway address.

## 2. Activity

- **Outages.** Three ping rounds in a row, at least 20 s apart from first to last, in which no public host answers. Two proofs are needed first: a public host answered before through this gateway, and this PC still has a network. Scope `router` when the gateway is silent too (and has answered before), else `internet`. The end is the first answer. When the PC sleeps during an outage, the outage ends at the last round before, without a "back" alert. So a PC on Wi-Fi whose router loses power records nothing: it has no network of its own to judge from.
- **Alerts** may exist without a device: `internet_down`, `internet_back` (with its length) and `data_limit` (with its percentage) join the two device kinds.
- **Activity page:** alerts and outages in one list by day, with filters, for 7 days, 30 days or a year.

## 3. Data plan

- Settings: monthly limit in GB, the day it renews, warnings at 80% and 100%, each once per cycle. Changing the plan or the count lets them go out again.
- Counted from the router's internet totals when it reported in this cycle, else from this PC's own internet traffic, without what stays at home. The page always says which.
- "My provider says I have used…" stores that figure with what was counted at that moment. Later traffic is added on top; the next cycle ignores it.
- Internet totals are now stored by hour and by day. This replaces the M4 decision "WAN totals are shown as a rate and are not stored".

## 4. Security page

Read-only checks with a plain explanation and a next step: Wi-Fi protection, port forwards, encryption of the router's page, SNMP answering `public`, UPnP, untrusted devices online, an address shared by the provider (CGNAT) or a second router in front, router software. A check that could not run says so instead of passing.

A forward to Telnet, Windows file sharing, Remote Desktop, VNC or every port is a problem. A database port counts only when it is forwarded alone, because games open wide ranges that contain them.

## 5. Devices, app, look

- Devices: search and filters in map and list, own device type, wake (Wake-on-LAN), forget, copy IP and MAC, trust all untrusted at once after seeing the list.
- This PC is trusted from the start. The first scan ever is a baseline: its devices raise no alerts. The router is not trusted by itself, so a device that takes over its address still raises one.
- CSV export of devices, usage, speed tests and activity. The UI builds the text and WebView2 saves it to Downloads, so no backend command writes files. Cells that a spreadsheet would run as a formula are defused, because device names come from the network.
- Tray tooltip with the current state; one running copy of the app; theme that follows Windows; latency for 30 days and a year, with loss in its own chart instead of a second axis.
- Icon: a hawk's head whose eye is the centre of radar arcs. A simplified drawing serves small sizes.
- **Accessibility:** Windows contrast themes, zoom to 200% (Ctrl and + or -), 3:1 edges on every control, focus that follows each change.
- **Performance:** pages other than Overview load when opened. Nothing animates without end. In the tray the web view is asked for its low memory level.

## 6. Defects fixed on the way

Found by the audit: app icons blocked by the CSP; Wi-Fi signal estimated instead of measured; no empty channel ever suggested on 5 and 6 GHz; devices going offline after one lost reply; type guesses from loose text matches ("Camille-PC" as a camera); names that devices advertise ignored; HTTPS-only OpenWrt not recognised; no speed shown after a 32-bit counter wraps; two copies of the app possible; a crash in one page blanks the window; alerts with no history; no device search; latency history cut at 7 days; no system theme; merge dialog without a focus trap; chart range without arrow keys; duplicated select and message.

Found while testing with the real app:

- **Packet loss too high.** Windows rounds the wait for a ping down to steps of 500 ms, and the first step may end right after the ping went out. Slow answers counted as lost, some after 11 ms. Loss stored before the fix keeps its wrong value.
- **The speed gauge's needle never moved** (since v0.1.0).
- **Router recognised a minute late** when the network came up after the helper.
- **Processor use without a user.** The pulsing dot of each online device cost 36 to 58% of one core with 8 devices, the map 27%, tweened live numbers 11%.
- Names stuck to an address instead of a device after DHCP changes; answers heard during the first sweep were dropped; chart lines bridged times without a measurement; a new page kept the scroll position of the last one.

## Security rules

- Router traffic only to the default gateway's own address (the UPnP search also goes to its multicast group; only the gateway's answer is used); redirects are not followed.
- A password goes to a self-signed page only over TLS with the pinned key. Once a router was reached over TLS there is no way back to plain HTTP.
- MikroTik's port 8728 and a ZTE page without HTTPS send the login readable. The UI says so before saving.
- A login failure stops all retries until the user saves again.
- Everything read from a router or a device is size-capped, parsed without `unsafe`, and covered by a "never panics" property test.
- The helper stays the only owner of secrets, and never returns or logs them.
