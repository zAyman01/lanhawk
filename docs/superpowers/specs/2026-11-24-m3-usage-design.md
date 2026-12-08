# M3: Per-App Usage Design

Status: approved approach (2026-11-24). Spec: [spec-v0.1.md](../../spec-v0.1.md) 3.1, 3.3, 3.5, 4.4, 5, 8; [requirements.md](../../requirements.md) R8, D3, FR-9, FR-22. Branch `m3-usage`, cut from `m2-metrics-speedtest` (not yet merged to `main`).

## Intent

Show how much network traffic each app on this PC uses, by hour and by day, as accurately as possible (R8). The helper records it 24/7, so history has no gaps while the app is closed. This is the "where did my bandwidth go" view: the user sees what used the network today, this week, this month, and can drill into one app.

## Goals

- The helper counts bytes in and out per executable from ETW and stores them with no gaps while the app is closed.
- A Usage page with views for today, 7 days and 30 days, sorted by total, with a stacked area chart of the top apps and a drill-down hourly chart per app.
- Shared hosts (`svchost.exe`) are shown by service name.
- Friendly name and icon per app.
- Live totals: the page updates without refetching while it is open.
- Acceptance (spec 4.4): downloading a known 1 GB file with one app is reported for that app within 5% of the file size plus protocol overhead (the adapter byte counter delta over the same period).

## Non-goals

- Per-device (LAN) usage: M4 (router adapters). The Usage page has no device tab in M3.
- Breakdown by remote host, port or protocol.
- Quotas, usage alerts, notifications.
- Overview page "today's top apps": M5 polish.
- Usage in fallback mode (FR-22: no per-app usage without the helper).

## Anti-goals

- Double counting (loopback traffic, or one packet counted as both send and receive).
- Work on the ETW callback thread that can block it (I/O, DB writes, locks held across calls): ETW drops events when its buffers fill.
- Attributing one process's bytes to another after PID reuse.
- Any new outbound traffic (none is needed).

## Constraints

- All M1/M2 Global Constraints hold (CI gate, `// SAFETY:` on every FFI block, helper is the only DB opener, `Timestamp` = Unix ms UTC, 1 MiB frame cap, Windows code under `#[cfg(windows)]` in a `win` module behind a portable API).
- The helper runs as LocalSystem, which may start a real-time ETW session on a kernel provider. The app never collects usage.
- Store migrations are forward-only: usage is migration 3 (schema version 3).
- IPC protocol version becomes `3`.
- Helper stays under 50 MB RAM; idle UI under 1% CPU.

## Approaches

1. **ETW real-time session on `Microsoft-Windows-Kernel-Network` (chosen).** Per-packet send/recv events carry the PID and payload size, for TCP and UDP, IPv4 and IPv6. Fits the spec (`ferrisetw` is already the named dependency) and is accurate.
2. **Per-connection TCP stats (`GetPerTcpConnectionEStats`).** Polling, needs stats enabled per connection, misses UDP (QUIC, DNS, games, calls) and short connections. Rejected: inaccurate.
3. **Packet capture (Npcap/WFP).** Out of scope (spec 6: no packet capture) and needs a driver. Rejected.

## Design

### Collector (`lanhawk-usage`)

- Real-time ETW session named `Lanhawk-Usage` on `Microsoft-Windows-Kernel-Network` (`{7DD42A49-5329-4832-8DFD-43D979153A88}`) via `ferrisetw`, keywords IPv4 (`0x10`) and IPv6 (`0x20`).
- Counted events: TCP send/recv IPv4 (10/11), IPv6 (26/27); UDP send/recv IPv4 (42/43), IPv6 (58/59). Fields used: `PID`, `size`, `saddr`, `daddr`. Send adds to `bytes_out`, receive to `bytes_in`. `size` is the transport payload, so headers are not counted (the acceptance allows protocol overhead).
- Loopback is dropped: an event whose `saddr` or `daddr` is `127.0.0.0/8` or `::1`.
- If a session named `Lanhawk-Usage` already exists at start (a previous helper crashed), stop it and start fresh.
- The callback does only: parse fields, add counts to a per-PID entry in an in-memory map. One short mutex; no I/O, no process or service lookups. A PID seen for the first time is also sent (non-blocking channel) to a resolver thread. *(Plan call.)*
- VPN tunnels and virtual adapters (WSL, Hyper-V, Docker) are counted as they appear: an app's traffic through a VPN is counted for that app, and the VPN client's encrypted copy is counted for the VPN client. No interface filtering in M3; per-app numbers stay right, the sum across apps can exceed the adapter counter. *(Plan call.)*
- **Gate:** the live test (Testing) is the first task. If `Microsoft-Windows-Kernel-Network` does not deliver per-packet events to a private real-time session, or the helper exceeds 5% of one core at 1 Gbit/s, work stops and the approach comes back for a decision. No second backend (NT Kernel Logger) is planned. *(Plan call.)*
- Exact event IDs and field names are verified against the real provider in an `#[ignore]` live test before the parser is trusted (the builder confirms them; the list above is the expected shape).

### Process identity

- The resolver thread, on first sight of a PID, opens the process (`PROCESS_QUERY_LIMITED_INFORMATION`), reads its image path (`QueryFullProcessImageNameW`) and **keeps the handle**. Windows does not reuse a PID while a handle to the process is open, so the PID-to-app mapping cannot go stale.
- At each flush, handles of exited processes (`WaitForSingleObject(h, 0)` signaled) are closed and dropped from the map after their counts are flushed.
- PID 4 is `System`. A PID that cannot be opened (already exited before the resolver reached it, or protected) goes to one `Unknown` app. Counts of a PID not yet resolved at flush time stay in its entry and are flushed once it resolves (or as `Unknown`).
- `svchost.exe`: the service names hosted by that PID (`EnumServicesStatusExW`, `SERVICE_WIN32`, matched on process id), sorted. Key `<path>|<svc1,svc2>`; display name `Service Host: <display names>`. The key is fixed at first sight for the life of the PID; a service started later in the same host is not relabelled (modern Windows runs most services in their own host). *(Plan call.)*
- App key = lowercased full image path (plus the service suffix for `svchost.exe`). Friendly name = `FileDescription` from the file's version info, else the file stem. Resolved once per key and cached.

### Flush and storage (`lanhawk-store`, migration 3)

```
apps(id INTEGER PRIMARY KEY, key TEXT UNIQUE NOT NULL, name TEXT NOT NULL, path TEXT)
usage_hourly(hour INTEGER NOT NULL, app_id INTEGER NOT NULL, bytes_in INTEGER NOT NULL, bytes_out INTEGER NOT NULL,
             PRIMARY KEY (hour, app_id))   -- hour = start of the LOCAL clock hour, as Unix ms
usage_daily(day INTEGER NOT NULL, app_id INTEGER NOT NULL, bytes_in INTEGER NOT NULL, bytes_out INTEGER NOT NULL,
            PRIMARY KEY (day, app_id))     -- day = local midnight, as Unix ms (plan decision; was 'YYYY-MM-DD')
```

- Every 10 s the helper swaps out the accumulated per-app counts and, in one transaction, upserts them (add, not replace) into the current local-hour row and the current local-date row. Writing both directly means no rollup job for usage.
- Hours are local clock hours (stored as the Unix ms of their start) so every hour belongs to exactly one local date, also in half-hour zones (+5:30). The "Today" list and chart therefore cover local midnight to now and always add up to the same total. *(Plan call.)*
- Local date = the helper's system time zone at flush time (same PC as the user). A time-zone change only affects later flushes.
- Retention: hourly 90 days, daily forever, pruned by the existing hourly rollup/prune job. `apps` rows are never deleted.
- On shutdown the helper flushes once more, so a service stop loses at most the events still in ETW buffers.
- If the ETW session cannot start (session limit, access denied), the helper logs it, keeps running everything else, and retries every 60 s.

### IPC v3 (`lanhawk-ipc`, `lanhawk-core`)

- `UsageSummary { days: 1 | 7 | 30 }` → `{ collecting: bool, apps: Vec<AppUsage> }`, `AppUsage { app_id, name, path, bytes_in, bytes_out }`, sorted by total, at most 500 apps. `days: 1` = today's local date (local midnight to now); 7/30 = the last N local dates including today.
- `UsageSeries { days }` → time buckets (hourly for 1 and 7 days from `usage_hourly`, daily for 30 days from `usage_daily`) for the top 8 apps plus one `Other` series. Drives the stacked area chart.
- `UsageApp { app_id, days }` → that app's hourly buckets (daily for 30 days). Drives the drill-down.
- `collecting` is false while the ETW session is down, so the UI can say so instead of showing an empty list as "no usage".
- Event `UsageTick { at, collecting, apps: Vec<AppUsage>, other }`: the per-app deltas of each 10 s flush (only apps with traffic, capped at 200; the rest are summed into `Other`). The UI adds them to the open view. When collection starts or stops (including a session that dies after starting), the helper sends a tick with no bytes, so the page's collecting state follows without a refetch.
- Validation: `days ∈ {1, 7, 30}`; `app_id` must exist. Worst-case replies are tested to fit the 1 MiB frame.
- Fallback mode: all three queries return empty with `collecting: false`; the UI shows the "needs helper" state.

### App and UI

- Tauri commands `usage_summary`, `usage_series`, `usage_app`, plus `app_icon(path)`: the app (user session) extracts the exe's icon (`SHGetFileInfoW`), encodes it to a PNG data URL, and caches it in memory. Unknown, missing or failed icons fall back to a generic icon.
- Usage page in the nav rail: range switch (Today / 7 days / 30 days), a stacked area chart (uPlot) of the top 8 apps plus Other with a hover scrub, and a sortable list (icon, name, in, out, total, share bar). Selecting an app shows its hourly chart.
- Live: the page applies `UsageTick` deltas; it refetches only at start, on range change and on `lanhawk://resync`.
- States: collecting, not collecting (ETW down: plain explanation), needs helper (fallback), no traffic yet.
- Reduced motion, screen-reader summary text on charts, keyboard navigation, as in M2.

## Testing

- Unit: event-to-count mapping (send/recv, IPv4/IPv6, loopback dropped), accumulator swap, svchost key building, store upserts (hourly + daily add up, idempotent per flush, local date boundary), prune, validation, worst-case frame sizes.
- `#[ignore]` live test (`crates/lanhawk-usage/tests/live.rs`): start the session, download a known file with one process, compare its counted bytes with the adapter counter delta (`GetIfEntry2`); confirms the event IDs and field names.
- Manual: the 1 GB acceptance check; helper CPU under 5% of one core during a 1 Gbit/s download; helper restart mid-download; Usage page with the helper stopped.

## Left to the builder

- `ferrisetw` version and exact API; buffer sizes for the ETW session (aim: no lost events at 1 Gbit/s; log the lost-event count).
- Date/time-zone dependency for the local date (prefer one already in the workspace).
- Icon extraction details and size (32 px is enough).
- Chart colors and exact layout within the existing design system.
- Task breakdown and order in the M3 plan.
