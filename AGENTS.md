# AGENTS.md

Lanhawk: Windows 11 LAN monitor. Tauri v2 app + a LocalSystem helper service, both linking the same Rust domain crates; React/TS UI in `ui/`. Setup, dev commands, stack and layout live in [README.md](README.md); read it first.

## Two processes, one owner

- **`lanhawk-helper`** (service, 24/7) is the only process that opens the SQLite database. It runs discovery, probes, outage detection, router polls, the data plan, speed tests and the schedule, and serves the app over the named pipe `\\.\pipe\lanhawk`.
- **`lanhawk-app`** (Tauri, user session) gets all data through IPC queries plus the event stream, and forwards events to the UI as Tauri events (`lanhawk://event`, `lanhawk://resync`, `lanhawk://helper_state`).
- **Wi-Fi lives in the app only.** Windows gates Wi-Fi details behind the user's location permission, which a service lacks. `lanhawk-wifi` is linked by the app, never the helper.
- **Fallback live mode:** when the helper is unreachable the app runs scan and probes in-process (`crates/lanhawk-app/src/fallback.rs`): memory only, no history, and only on networks the user allowed. Queries return empty replies; mutations, settings and speed tests are refused with `NEEDS_SERVICE` (waking a device works).
- **Live mode is a lease:** the app backend (not the UI) renews `SetLiveMode` every 10 s while a live page is visible; the helper drops to 10 s probing 30 s after the last renewal.

## Adding or changing an IPC command

A command crosses every layer. Touch each, in order:

1. `lanhawk-core`: shared types (no I/O in this crate).
2. `lanhawk-ipc/src/protocol.rs`: `Command` / `Reply` / `Event` variants. Bump `PROTOCOL_VERSION` on any incompatible change: app and helper must match exactly.
3. `lanhawk-ipc/src/validate.rs`: validate and normalize every input at the boundary (range caps keep replies under the 1 MiB frame `MAX_FRAME`).
4. `lanhawk-helper/src/handlers.rs`: execute against the store.
5. `lanhawk-app/src/fallback.rs`: answer it in fallback mode (empty reply or `NEEDS_SERVICE`).
6. `lanhawk-app/src/commands.rs` + `tauri::generate_handler!` in `main.rs`: the Tauri command; errors cross as plain strings.
7. `ui/src/types.ts` (hand-written mirrors of serde output, snake_case, timestamps as Unix ms) and `ui/src/api.ts`.

## Invariants

- `Timestamp` is Unix milliseconds UTC, everywhere.
- Store migrations (`lanhawk-store/src/migrations.rs`) are forward-only: append a new entry; existing entries are immutable once committed.
- Every `unsafe` FFI block carries a `// SAFETY:` comment. Parsers of LAN input (mDNS, SSDP, NetBIOS, ...) stay free of `unsafe`: the helper runs as LocalSystem.
- Whatever sends into the LAN by itself (sweep, mDNS, SSDP, NetBIOS, router checks) asks `NetworkGate` in `lanhawk-scan` first: no yes from the user, no packet. Only pings and DNS lookups are free of it. `Scanner::run` is the only scan loop. The live tests skip the question, so run them only on a network the user says is theirs.
- Router traffic goes only to the default gateway's own address (the UPnP search also goes to its multicast group; only the gateway's answer is used). `lanhawk-router` forbids `unsafe`, caps every reply, never follows a redirect, and pins the router's SSH or TLS key at the first login. A new parser there gets a "never panics" proptest.
- UI state is a projection of events plus queries. The UI refetches only at start and on `lanhawk://resync`; live data arrives as events, with chart updates batched on `requestAnimationFrame`.
- Nothing in the UI animates without end, and values that change every second are drawn directly (no `TweenNumber`): one pulsing dot per online device once cost half a processor core.
- Meaning never sits in a background color alone: Windows contrast themes drop it. `styles.css` has the `forced-colors` block, and the edge of a control uses `border-edge` (3:1).
- Local and private: no telemetry. New outbound traffic needs a spec-level reason.
- Windows-only code sits under `#[cfg(windows)]` in a `win` module, behind the crate's portable API.

## Build gotchas

- `lanhawk-app` embeds `ui/dist` at compile time: run `pnpm --dir ui build` before `cargo build`/`clippy`/`test` on a fresh checkout.
- Only `pnpm build` bundles the helper exe into the installer (via `crates/lanhawk-app/tauri.bundle.json`).
- Tests that need real hardware are `#[ignore]`d `tests/live.rs` files; run them deliberately (README lists the commands).
- `pnpm --dir ui test` runs `ui/tests/*.test.ts` directly in Node: a module under test imports others as `./x.ts` (types may omit the ending) and never `api.ts`, `store.ts` or React. Keep logic in such modules.

## Done means

The CI gate passes locally:

```powershell
pnpm --dir ui build
pnpm --dir ui test
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo deny check
```

Commits use Conventional Commits scoped by crate or area: `feat(helper): ...`, `fix(app): ...`, `feat(ui): ...`, `docs: ...`.

## Docs

- [docs/requirements.md](docs/requirements.md): product requirements and decisions; read when a change touches scope or user-facing behavior.
- [docs/spec-v0.1.md](docs/spec-v0.1.md): architecture, data model, security, milestones (section 8); read before adding a crate, table, command or background task.
- `docs/superpowers/plans/`: one plan per milestone. Each has **Global Constraints** and **Plan decisions** (settled choices that override the spec, e.g. samples schema, speed test method, reply caps); read the current milestone's plan before changing metrics, speed tests or the store.
