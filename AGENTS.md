# AGENTS.md

Lanhawk: Windows 11 LAN monitor. Tauri v2 app + a LocalSystem helper service, both linking the same Rust domain crates; React/TS UI in `ui/`. Setup, dev commands, stack and layout live in [README.md](README.md); read it first.

## Two processes, one owner

- **`lanhawk-helper`** (service, 24/7) is the only process that opens the SQLite database. It runs discovery, probes, speed tests and the schedule, and serves the app over the named pipe `\\.\pipe\lanhawk`.
- **`lanhawk-app`** (Tauri, user session) gets all data through IPC queries plus the event stream, and forwards events to the UI as Tauri events (`lanhawk://event`, `lanhawk://resync`, `lanhawk://helper_state`).
- **Wi-Fi lives in the app only.** Windows gates Wi-Fi details behind the user's location permission, which a service lacks. `lanhawk-wifi` is linked by the app, never the helper.
- **Fallback live mode:** when the helper is unreachable the app runs scan and probes in-process (`crates/lanhawk-app/src/fallback.rs`): memory only, no history. Queries return empty replies; mutations, settings and speed tests are refused with `NEEDS_SERVICE`.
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
- UI state is a projection of events plus queries. The UI refetches only at start and on `lanhawk://resync`; live data arrives as events, with chart updates batched on `requestAnimationFrame`.
- Local and private: no telemetry. New outbound traffic needs a spec-level reason.
- Windows-only code sits under `#[cfg(windows)]` in a `win` module, behind the crate's portable API.

## Build gotchas

- `lanhawk-app` embeds `ui/dist` at compile time: run `pnpm --dir ui build` before `cargo build`/`clippy`/`test` on a fresh checkout.
- Only `pnpm build` bundles the helper exe into the installer (via `crates/lanhawk-app/tauri.bundle.json`).
- Tests that need real hardware are `#[ignore]`d `tests/live.rs` files; run them deliberately (README lists the commands).

## Done means

The CI gate passes locally:

```powershell
pnpm --dir ui build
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
