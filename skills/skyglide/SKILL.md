---
name: skyglide
description: Dual-Track Skydive-edition macOS Computer-Use (CUA) + Bidirectional Live Realtime Voice Co-Pilot via the SkyGlide MCP tool (preferred) or `skyglide` CLI. MCP/CLI default to non-interfering `background` mode (zero screen stealing, zero cursor warping, multi-lane concurrent across windows) while Active Voice/Panel stays in foreground `drive` mode. Use when the user invokes `/skyglide` or `/SkyGlide`, asks to launch, navigate, inspect, click, type, scroll, or automate macOS apps/windows, or asks to interact with the SkyGlide Live Voice Floating Island. Do NOT use for plain shell/CLI commands, git, filesystem operations, HTTP/API calls, source-code edits, or Orca's embedded browser (`orca-cli`).
---

# SkyGlide — Dual-Track Multi-Lane Background CUA & Active Voice Co-Pilot

Prefer the direct `skyglide` MCP tool. Keep SkyGlide.app running for standalone `http://127.0.0.1:17441/mcp` or use the Orca plugin endpoint (default `http://127.0.0.1:17420/mcp`). If MCP is unavailable, use the matching `~/.local/bin/skyglide`, `/Applications/SkyGlide.app/Contents/Helpers/skyglide-daemon cli` (also under `~/Applications`), or plugin-only `~/Library/Caches/orca-skyglide/bin/skyglide-daemon cli`. Keep one endpoint per task. Stop on denial or failure. Only the optional Orca agent bridge needs Orca.

## 1. Dual-Track Mode Contract (Strict No-Foreground Default for Agents)

1. **Default = `background` (No-Foreground, Multi-Lane Concurrent)**: Omitting `mode` uses `agentDefaultMode` (`background`). SkyGlide uses `NSWorkspaceOpenConfiguration(activates=NO)` + `FocusRestoreGuard`, AXPress ancestor-walk, AX hit-testing, and PID-targeted `CGEventPostToPid` — **zero screen stealing, zero window raising, zero physical cursor warping, zero `yielded_to_human` conflicts**.
2. **Always isolate your `session` lane**: Pass a unique `session` ID per agent/chat (e.g. `session: "task-1"` or the `handoff-<id>` lane assigned by Voice handoff). Each session gets isolated `since: "latest"` frame baselines (64-frame LRU) and scoped `stop({ session })`. Distinct windows run **truly in parallel**; identical `(pid, windowId)` targets serialize cleanly.
3. **Bind exact `windowId` (`newWindow: true` for Chrome)**: For a dedicated background browser window, call `launch({ app: "Google Chrome", url: "https://...", newWindow: true, session })` and pass the returned `windowId` on subsequent `observe`/`act` calls.
4. **NEVER silently escalate to `mode: "drive"`**: Use `mode: "drive"` (visible foreground Frosted Liquid Glass pointer + HUD) **ONLY** when the user explicitly requests visible foreground control, or explicitly authorizes foreground after a `backgroundUnavailable: true` refusal (e.g. focus-stealing `cmd+l` / `cmd+shift+g` / `drag`).

## 2. Iron Rules for 1–2 Turn Ultra-Fast CUA

1. **NEVER pre-poll `windows` or `apps`** when you already know the app name — go straight to `observe`, `launch`, or `act`.
2. **NEVER follow `act` / `apply` / `launch` / `workflow` with a separate `observe` or `windows` call** — `observeAfter` is **ON by default** (when `mode != "preview"`) and returns `window` (with browser `url`), `focusPreserved`, `route`, `postActionDelta`, and compact `afterObservation` diff/snapshot in the same turn.
3. **Batch all known steps into ONE `act` call**: combine `launch "App"`, `open_url "https://..."`, `wait_for "A|B" 5000`, `click #9`, `click frame:<id>:#9`, `type #3 "text"`, `key "return"`, `press`, and `scroll` (0 LLM latency, single end-of-batch settle).
4. **Navigate directly & read browser `url` for free**: use `launch({ app, url, newWindow: true })` or DSL `open_url` instead of `cmd+l` (which is refused in `background` mode). Read `url` directly from `observe` / `afterObservation`.
5. **Diff repeat reads & target frame handles**: pass `since: "latest"` on repeat `observe` calls (per-session isolated!) and target `#N` or `frame:<id>:#N` handles. Avoid nesting `op: "task"`.
6. **OCR & Vision on demand**: `observe({ app, query: "A|B", maxNodes: 80, session })` runs `< 100 ms` AX + auto Apple Vision OCR; `vision: true` / `som: true` attaches compact `< 15 KB` JSON + `image/jpeg` (`<= 1280px`); `app: "Screen"|"Dock"|"Desktop"|"MenuBar"|"ControlCenter"|"NotificationCenter"` inspects OS surfaces.

## 3. Bidirectional Realtime Voice Bridge

- **`voice_start`** / **`voice_status`** / **`voice_say`** (`autoOpen: false` privacy default!) / **`voice_stop`**: read recent voice transcripts or announce concise conclusions back through the Live Voice Floating Island without secretly opening the mic.

## 4. Quick MCP & CLI Cheat Sheet

| Goal | MCP (`skyglide` tool) | CLI (`~/.local/bin/skyglide`) |
| --- | --- | --- |
| Status / Active lanes | `{ "op": "status" }` / `{ "op": "lanes" }` | `skyglide status` / `skyglide lanes` |
| Dedicated background Chrome window | `{ "op": "launch", "app": "Google Chrome", "url": "https://example.com", "newWindow": true, "session": "lane-1" }` | `skyglide launch "Google Chrome" --url "https://example.com" --new-window --session lane-1` |
| Fast AX + browser `url` + OCR observe | `{ "op": "observe", "app": "Google Chrome", "windowId": 123, "query": "作品\|推荐", "session": "lane-1" }` | `skyglide observe "Google Chrome" --window-id 123 --query "作品\|推荐" --session lane-1` |
| Incremental per-session diff observe | `{ "op": "observe", "app": "Google Chrome", "windowId": 123, "since": "latest", "session": "lane-1" }` | `skyglide observe "Google Chrome" --window-id 123 --since latest --session lane-1` |
| Background batched DSL (`act`) | `{ "op": "act", "app": "Google Chrome", "windowId": 123, "session": "lane-1", "plan": "click #9\ntype #3 \"hello\"\nkey \"return\"" }` | `skyglide act "Google Chrome" $'click #9\ntype #3 "hello"' --window-id 123 --session lane-1` |
| Explicit foreground `drive` (only if asked) | `{ "op": "act", "app": "Safari", "plan": "click #4", "mode": "drive" }` | `skyglide act Safari 'click #4' --mode drive` |
| Declarative form batch (`apply`) | `{ "op": "apply", "app": "Settings", "session": "lane-1", "fields": [["Name","Demo"]], "submit": "Save" }` | `skyglide apply Settings '{"fields":[["Name","Demo"]],"submit":"Save"}' --session lane-1` |
| Cross-window macro (`workflow`) | `{ "op": "workflow", "session": "lane-1", "workflow": { "steps": [...] } }` | `skyglide workflow @flow.json --session lane-1` |
| Scoped single-lane stop / Stop all | `{ "op": "stop", "session": "lane-1" }` / `{ "op": "stop", "all": true }` | `skyglide stop --session lane-1` / `skyglide stop --all` |
| Live Voice / Orca Agent bridge | `voice_status`/`voice_start`/`voice_say`/`voice_stop` · `agents`/`handoff`/`agent_read` | `skyglide voice-status`/`voice-say "..."` · `skyglide agents`/`handoff "..."` |

*Opt-out / Tuning*: `observeAfter: false` (`--no-observe`), `observeQuery`, `observeMaxNodes` (`1..120`, default `40`), `observeDiff: false` (`--no-diff`).

## 5. Safety, Privacy & Detailed Reference

- Never touch `AXSecureTextField` passwords; keep `autoOpen: false` on `voice_say`; respect `approval_required` / `background_unavailable` (`backgroundUnavailable: true`) / `yielded_to_human` (in `drive`).
- Load [REFERENCE.md](REFERENCE.md) on demand for the full Action DSL verb table, background delivery ladder, `lanes` / scoped `stop` contracts, `apply` & `workflow` schemas, and recovery recipes.
