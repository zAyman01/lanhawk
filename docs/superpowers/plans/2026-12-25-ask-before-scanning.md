# Ask Before Scanning Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Lanhawk scans a network only after the user said yes to it, once per network.

**Architecture:** `lanhawk-scan` gets a gate that knows which network each adapter is on and what the user answered. `Scanner::run` is the only loop that looks, listens and sweeps, and the helper and the app's fallback both use it. The helper stores the answers; one query, one command and one event carry them to the UI.

**Tech Stack:** Rust, tokio, `mdns-sd` 0.22, `socket2` 0.6 (already in `Cargo.lock`), Tauri, React.

**Spec:** [2026-12-25-ask-before-scanning-design.md](../specs/2026-12-25-ask-before-scanning-design.md)

## Global Constraints

- The M6 Global Constraints hold, except that IPC `PROTOCOL_VERSION` becomes 6. No migration.
- Build with `--offline` and `CARGO_INCREMENTAL=0`; no release builds.
- No commits, and no `git checkout`, `restore`, `stash` or `clean`: M6 is uncommitted.
- Never scan the network this PC is on: no `tests/live.rs`, and no yes to a real network.

## Review Focus

- Another network with the same gateway address and the same own address: a new question, not the old answer.
- The router restarts: scanning pauses, no device goes offline, no new question.
- A no during a running sweep or router poll: both stop at once.
- Cable at home and Wi-Fi elsewhere on the same address range: only the allowed adapter sends.
- An answer for a network this PC has just left: refused, nothing stored.

## Task 1: Know the network (`lanhawk-core`, `lanhawk-scan`)

**Files:** create `crates/lanhawk-core/src/network.rs`, `crates/lanhawk-scan/src/network.rs`; modify both `lib.rs`, `lanhawk-router/src/lib.rs`, `win/iphlp.rs`.

**Produces:**
- core: `GatewayInfo { ip: Ipv4Addr, mac: Mac }` (moved, re-exported by `lanhawk-router`), `Network { gateway: GatewayInfo, adapters: Vec<String>, scan: Option<bool> }`
- scan: `Answers = HashMap<GatewayInfo, bool>`; `Neighbor { if_index, ip, mac, reachable, confirmed, fixed }`; `Networks::{new(Answers), look(Vec<IfInfo>, &[Neighbor]), list() -> Vec<Network>, set(GatewayInfo, bool), is_here(GatewayInfo) -> bool, allowed() -> Option<Vec<IfInfo>>, router(Option<GatewayInfo>) -> Option<Option<GatewayInfo>>}`. The outer `None` means "cannot tell yet: pause".

- [ ] Tests: unconfirmed entry after a change is not trusted; confirmed is, and stays while stale; another MAC or IP asks again; missing entry pauses; two adapters on one network are one network; mixed yes and no gives only the yes; `router` keeps the last one while it is here.
- [ ] Implement; `cargo test -p lanhawk-scan --offline`.

## Task 2: Gate the scanner (`lanhawk-scan/src/win`)

**Produces:** `NetworkGate::{new(Answers) -> Arc<Self>, look, networks, subscribe() -> watch::Receiver<Vec<Network>>, is_here, answer(GatewayInfo) -> Option<bool>, set_answer(GatewayInfo, bool), allowed, router}`; `trait Lan` with `Windows` and a recording `Fake`; `Scanner::new(Arc<NetworkGate>)`; `Scanner::run(&self, every: impl Fn() -> Duration, news: mpsc::Sender<ScanReport>)`; `gateways()`, `dns_servers()` unchanged.

- [ ] Tests (paused clock, `Fake` records all it sends): nothing in an hour without an answer, and after a no; yes starts sweep, mDNS and SSDP; no stops a running sweep and mDNS; the second of two networks gets nothing; pause sends nothing and reports nothing; an allowed network is swept again when due.
- [ ] Sweep and NetBIOS tasks in a `JoinSet`, so that dropping a sweep stops what is queued. SSDP and NetBIOS bind to the adapter's address; mDNS is limited to the allowed adapters, with its own IP check off.

## Task 3: Service (`lanhawk-store`, `lanhawk-ipc`, `lanhawk-helper`)

**Produces:** `Store::network_answers() -> Answers-like Vec<(GatewayInfo, bool)>`, `Store::set_network_answer(GatewayInfo, bool)`; `Command::Networks`, `Command::AnswerNetwork { gateway, scan }`, `Reply::Networks(Vec<Network>)`, `Event::Networks(Vec<Network>)`; `router::run(watcher, gate, shutdown)`.

- [ ] Tests: answers survive reopening the store; unreadable ones are gone, not yes; an answer for another network is refused and not stored; a yes starts a baseline; the router watcher never detects or logs in without a yes, stops a poll on a no, and signs out.
- [ ] `runtime.rs` uses `Scanner::run`; `find_gateway` goes.

## Task 4: App (`lanhawk-app`)

- [ ] Tests: fallback answers `Networks`, keeps an answer in memory, refuses one for another network; tooltip says "this network is not scanned"; one notification per unanswered network.
- [ ] `serve_fallback` makes a scanner per fallback period and drops it, so its listeners stop when the service is back. `serve_helper` learns the answers and passes on those given meanwhile. Tauri commands `networks`, `answer_network`. `open_router_page` works without a router status.

## Task 5: Interface (`ui`)

**Produces:** `scanState.ts` (pure: `scanState`, `notScanned`, `networkName`), and `useNetworks()` in `networks.ts`.

- [ ] Node tests for `scanState.ts` and the changed `security.ts` texts.
- [ ] `NetworkBanner`, guide step "Your network" before "Your router", Settings rows, texts in Devices, Overview, router panel, status bar, security page.

## Task 6: Docs and checks

- [ ] `README.md`, `docs/requirements.md`, `docs/spec-v0.1.md`, `AGENTS.md`, `docs/m6-acceptance.md`.
- [ ] The CI gate from `AGENTS.md`.
- [ ] The real app and helper on this PC's network, never answered with yes: the question shows, a no is remembered over a restart, and the helper opens no mDNS or SSDP socket.
- [ ] Review of the whole change.
