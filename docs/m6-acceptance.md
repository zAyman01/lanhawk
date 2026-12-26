# M6 acceptance: routers, activity, security page, data plan

Checked on 2026-12-24 on branch `feat/m6-routers-activity`, on Windows 11 Home.
The work is not released.

## CI gate

Run after the last code change.

| Check | Result |
|---|---|
| `pnpm --dir ui build` | passed |
| `pnpm --dir ui test` | 73 passed |
| `cargo fmt --all --check` | passed |
| `cargo clippy --workspace --all-targets -- -D warnings` | passed |
| `cargo test --workspace` | 530 passed, 15 ignored (they need real hardware or a certain network) |
| `cargo deny check` | passed, with the advisory database already on this PC |

## Do the tests notice a fault?

Small faults were put into a copy of the code, one at a time: a turned
condition, a limit off by one, a missing part of a query. The tests ran against
each.

| Part | Faults | Noticed at first | Noticed now |
|---|---|---|---|
| UI modules | 100 | 87 | 99 |
| Rust crates | 386 | 266 | 380 |

The gaps became new or stricter tests. Of the seven faults still unnoticed, six
change nothing that can be seen from outside, and one moves a sanity limit by a
single byte.

Two tests depended on more than the code. One needed a closed port and failed
now and then, when another test took that port; it now keeps the port. The other
pinged this PC, which Windows does not answer on every network; it is now one of
the ignored tests.

## Live runs before the review

Debug builds, on the home network: a ZTE ZXHN H188A router over Wi-Fi.

| Check | Result |
|---|---|
| Scan | 7 devices in 14.0 s, gateway found |
| First start with an empty database | router recognized after 3 s, 8 devices after 11 s, no alert |
| Router detection | "ZTE H188A", without a login |
| Packet loss beside `ping.exe`, 30 s | gateway 30/30 in both; 1.1.1.1 29/30 against 28/30; 8.8.8.8 30/30 in both |
| Data plan alert | 850 MB of 1 GB raised the 80 % alert at the next minute |
| Database from v0.1.0 | a copy moved from schema 3 to 5, `integrity_check` ok |
| Memory | app with WebView2 97 to 174 MB visible, 37 MB in the tray; helper 34 to 39 MB |
| Processor, share of one core | Overview 1 to 2 %, device list 0.3 %, live metrics 5 %, map 26 % in use and 0 % at rest |

## Live runs after the review

Debug builds, on another network, first over Ethernet and then over a weak
Wi-Fi. That network may belong to someone else, so nothing scanned it and no
router was asked anything: the helper was a copy with its sweep, listeners and
router check switched off and made-up devices put in. The app was the real one.

| Check | Result |
|---|---|
| Every page | opens and draws, no error of the app in the console |
| Rights of the window | the app's own commands and event listening work; eight calls to other parts of Tauri were refused |
| Events | a device that left and came back changed the page without a new query |
| Ctrl with +, - and 0 | zooms in, out and back to 100 % |
| Closing and starting again | closing hides the window and the app stays; a second start ends by itself and shows the window |
| Tray text | "3 devices online", then "no internet connection", then "2 devices online" after the events that said so were lost |
| Live mode | one ping per second on the Metrics page, one in ten seconds elsewhere and in the tray |
| Pings and DNS lookups | answered over Ethernet |
| Name, trust, type, merge, data limit, provider's figure | saved and shown; a name of 65 characters, a renewal day of 32 and forgetting a device that is online were refused |
| Change from cable to Wi-Fi | the Wi-Fi details appeared; this PC counted as a second device, because each adapter has its own MAC address, until the two entries were merged |
| A real outage | recorded with 22 s and "The router did not answer"; `ping.exe`, run right after it, lost 5 of 12 to the gateway, to 1.1.1.1 and to 8.8.8.8 |
| Memory | app with WebView2 52 MB on Overview, 86 MB on Metrics, 95 MB on the map |
| Processor, share of one core | Overview 1.4 %, live metrics 2.6 %, map 29 % while it moves; it stops 20 s after the last use and draws no frame until a device comes or goes |

## Found and fixed in the review

Router and service:

- A ZTE router that names a huge lock time, or a MikroTik router that lists an
  interface without a name, made the router task panic. It then stopped until
  the next service start.
- MikroTik answers made of empty sentences had no size limit.
- An SNMPv3 engine id longer than the standard allows made the next request
  too large to build, which also panicked.
- After this PC had slept, the ZTE adapter took its expired visit for another
  person signing in and stayed away for 15 minutes.
- RouterOS before 6.43 failed with a misleading message. It now says to update.
- A panic while reading a router now ends one round only, and panics reach the
  helper's log file.
- The device list and a device's presence history had no size limit. Several
  thousand devices would have exceeded the 1 MiB frame and ended the session.

App and interface:

- The tray went on naming an outage, or an old number of devices, when the app
  had missed the event that ended it.
- The window had more rights in Tauri than it used. It now has two: to start and
  to stop listening for events.
- The network health score fell to -15 when latency, jitter, loss and DNS were all
  bad. v0.1.0 has the same fault.
- The speed page stayed at "running" when the end of a test was missed, or when
  a test failed at once.
- The data plan did not say that counting began in the middle of a cycle, and
  showed "0 B used" before anything was counted.
- A device was named after an address that another device has now.
- "Did not drop" claimed more than Lanhawk can know. It now says that it noticed
  no outage.
- Screen readers got no value for the share bars in the usage tables.

## Asking before a scan

Added after the review and checked on 2026-12-26
([design](superpowers/specs/2026-12-25-ask-before-scanning-design.md)).

CI gate: 554 Rust tests passed and 15 were ignored; 77 UI tests passed; the UI
build, `fmt`, `clippy` and `cargo deny` passed. The Rust commands ran with
`--offline`. Two UI texts changed after the full Rust run; the UI checks,
`fmt`, `clippy` and the app's tests ran again after that.

Tests with a recording network show that nothing is sent without a yes or after
a no, that a no stops a running sweep and router poll, and that only the allowed
one of two networks is scanned.

Live, with debug builds and an empty database, on a Wi-Fi that was never
allowed:

| Check | Result |
|---|---|
| First start | the guide and the banner ask; no device listed; helper and app had no UDP or TCP socket open |
| "Leave it alone" | the banner goes; Overview, Devices, Security, Settings and the status bar say the network is not scanned |
| Helper stopped | the app keeps to the no and opens no UDP socket |
| Helper started again | the no is still there |
| App started without the helper | it asks; the no given there was saved by a helper that came back with an empty database |

A fault found and fixed here: an answer changed while the helper was away lost
against the helper's older one.

## Not checked

- A yes on a real network, and the notification that asks while the window is
  hidden.
- Any login to a real router. Every adapter that needs one was tested only
  against test servers; the ASUS fixture is hand-made.
- The scan, the router detection and the helper's memory after the review fixes.
  Tests cover the changed code.
- Notifications on screen, a denied location permission, and the silent update.
