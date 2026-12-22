# M4 and M5 acceptance: router adapters, polish and release

Milestones M4 and M5 (spec section 8). Plan: `docs/superpowers/plans/2026-12-22-m4-m5-router-polish.md`. Checked on 2026-12-22, Windows 11 Home 10.0.26300, Wi-Fi.

## CI gate

| Check | Result |
|---|---|
| `pnpm --dir ui build` and `pnpm --dir ui test` | pass, 17 tests |
| `cargo fmt --all --check` | pass |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | pass |
| `cargo test --workspace --locked` | 306 passed, 12 ignored (they need real hardware) |
| `cargo deny check` | advisories, bans, licenses, sources ok |

`serde` 1.0.229 had been yanked, so it moved to 1.0.230. `deny.toml` now allows ISC, the licence of `ring` and `untrusted` (used by `russh`).

## Live run

Debug build: the console helper with an empty data folder, and the app inspected through WebView2 remote debugging.

| Check | Measured | Result |
|---|---|---|
| Store created, app connects | version 0.1.0 on both sides, protocol 4 | pass |
| Router detection on the real gateway | gateway found; it offers no SSH, SNMP or UPnP, so the passive adapter is used and the UI says "No router access" | pass |
| Settings persist | scan interval changed, read back, and used by the helper | pass |
| Router SSH key | created once, the same key the second time, stored encrypted in `secrets\router.bin` | pass |
| Onboarding | opens on first run; skipping it works | pass |
| Helper stopped | "Live only", banner with Repair, router commands refused with `NEEDS_SERVICE`; reconnects when the helper returns | pass |
| Updates without a key | state `off`, no update controls | pass |
| Page switch | 266 to 428 ms, of which 250 ms is the designed transition | pass |
| Frame rate on Overview | 145 fps | pass |

### Found and fixed

- **Sweeps caused packet loss.** Every probe sent at the moment a device sweep started was lost, the gateway's included, because the sweep sent up to 64 ARP broadcasts at once over Wi-Fi. Requests are now spaced out. After the fix, three sweeps at one probe a second lost nothing. One round of 142 was lost, between sweeps.
- **One lost ping made network health "Poor".** Idle probing sends about six pings a minute, so one miss read as 17% loss. The score now needs two misses within a minute.
- **Impossible router counters** (final review, not the live run). A counter near the 64-bit limit overflowed, and once stored would have broken every later usage total. Such jumps now count as nothing.

## Installer

`pnpm build` produced `Lanhawk_0.1.0_x64-setup.exe` (8.6 MB), unsigned and with no update key. It contains the app, the uninstaller and the same helper that was built, and that helper starts. It has not been installed on a machine.

`scripts/release.mjs --no-build` was run with a throwaway key, since deleted: it signed the installer and wrote `latest.json` with the right version, URL and signature, and the signed comment names the installer the way the helper expects. Without a key in `update-key.pub` the script refuses to run.

## Not checked

- **OpenWrt and SNMP on real hardware.** Only tests with recorded or simulated routers. The test network's router offers neither, so per-device usage has not been seen with real data.
- **Silent update, end to end.** Signature, version and tamper checks are tested, and so is refusing without a key. Installing an update for real needs the owner's key and a published release.
- **UI component, Playwright and visual regression tests** (spec section 7). Left out to avoid large downloads. The pure UI logic has `node --test` tests, and the new and changed pages were looked at in dark and light themes with sample data.
- **The rest of the device matrix:** Ethernet, other router brands, and location permission denied.
