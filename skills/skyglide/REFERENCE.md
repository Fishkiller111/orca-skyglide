# SkyGlide Skill Reference

On-demand technical reference for the `skyglide` MCP tool, Skydive Action DSL, declarative `apply`, cross-window `workflow`, bidirectional Live Realtime Voice Bridge (`voice_status`, `voice_start`, `voice_say`, `voice_stop`), and native `skyglide` CLI.

---

## 1. Dual-Track Execution Modes & No-Foreground Contract

| Mode | Behavior | Default Track |
| --- | --- | --- |
| `background` | **Strict No-Foreground Contract**: `NSWorkspaceOpenConfiguration(activates=NO)` + `FocusRestoreGuard`, Tier 1 `AXPress` (with 1–4 `AXParent` ancestor walk), Tier 2 `AXUIElementCopyElementAtPosition` hit-test, Tier 3 PID-targeted `CGEventPostToPid` clicks/keys/scrolls. **Zero screen stealing, zero window raising, zero physical cursor warping, zero foreground overlay, zero `yielded_to_human` conflict**, true multi-lane parallelism across distinct windows! | **Default for MCP & CLI** (`agentDefaultMode: "background"`) |
| `drive` | Active Foreground Skydive mode: visible Frosted Liquid Glass Virtual Pointer & Status HUD, safe unfocused-window raise, `CGEvent` HID pointer/drag/hold/global-hotkey control, and Human Takeover Guard (`yielded_to_human`). | **Default for Live Voice Floating Island & Sidebar Quick Run** (`defaultMode: "drive"`) |
| `preview` | Resolves targets and validates safety guardrails with **zero** UI mutations. | Explicit override (`mode: "preview"`) |

Omitting `mode` on MCP / CLI calls uses `agentDefaultMode` (`background`). Active Voice tools (`skyglide_*` inside Cloud Realtime) and `POST /voice/dispatch` omit `mode` to use `defaultMode` (`drive`). Inspect both via `op: "status"` or `GET /config`, or override via `POST /config` (`{ "agentDefaultMode": "background" | "drive" | "preview" }`).

### Background Refusals (`background_unavailable`)
In `background` mode, SkyGlide **never** silently escalates to `drive`. Focus-stealing shortcuts (`cmd+l`, `cmd+shift+g`, `cmd+tab`, `cmd+space`, `ctrl+space`, Mission Control arrows), window-raising `focus`, and physical `drag`/`hold` return `{ status: "background_unavailable", backgroundUnavailable: true, route: "background_guard", hint: "..." }`. Use `launch({ app, url, newWindow: true })` or DSL `open_url` instead of `cmd+l`.

---

## 2. MCP Operations (`skyglide` tool)

Standalone `POST http://127.0.0.1:17441/mcp` or plugin `POST http://127.0.0.1:17420/mcp` (Streamable HTTP JSON-RPC 2.0).

| `op` | Purpose | Key Arguments |
| --- | --- | --- |
| `status` | Daemon version, macOS Accessibility & Screen Recording status, `defaultMode` + `agentDefaultMode`, `activeLanes` + `activeBackgroundLanes`, pending approval, voice session | *(none)* |
| `lanes` | List active concurrent foreground & background lanes (`session`, `runId`, `op`, `mode`, `app`, `pid`, `windowId`, `startedAtMs`, `currentAction`) + `activeBackgroundLanes` | *(none)* |
| `apps` | Discover running apps, Dock items, and installed macOS apps | `query?`, `installed?` |
| `windows` | List visible windows (`windowId`, `app`, `title`, `bounds`, `windowLayer`, `isPopup`) | `app?`, `pid?`, `bundleId?` |
| `observe` | Snapshot pruned AX tree (modal-first), browser `url`, `scrollInfo`, `menus`, `otherWindowsCount`, Blake3 `frame`, per-session incremental `since` diff (`NO_CHANGE` or `+ #N`/`-`), OCR, and compact JPEG (`<= 1280px`) as standard MCP `[text, image]` | `app?`, `pid?`, `window?`, `windowId?`, `session?` (alias `lane`), `query?` (`\|`-separated), `since?` (`"latest"` or `<frame>`), `maxNodes?`, `includeMenus?`, `table?`, `vision?`, `som?`, `somGrid?`, `ocr?` |
| `launch` | Launch app or open validated URL; in `background` mode uses `NSWorkspaceOpenConfiguration(activates=NO)` + `FocusRestoreGuard` (never `/usr/bin/open -a`); `newWindow: true` opens a dedicated Chromium background window and binds its exact `windowId` + `dedicatedWindow: true` | `app`, `url?`, `newWindow?`, `session?`, `viaDock?`, `mode?`, `observeAfter?`, `observeQuery?`, `observeMaxNodes?`, `observeDiff?` |
| `act` | Execute batched single-line DSL commands (0 LLM latency, single end-of-batch settle, per-`(pid, windowId)` async lock in `background` mode); returns `focusPreserved`, `route`, `backgroundUnavailable?`, `hint?`, `postActionDelta`, `window`, and `afterObservation` | `app?`, `pid?`, `window?`, `windowId?`, `session?`, `plan`, `mode?`, `allowRisky?`, `includeMenus?`, `observeAfter?`, `observeQuery?`, `observeMaxNodes?`, `observeDiff?` |
| `apply` | Declarative batch form, checkbox, menu, ordered `actions`, and line-replace mutation with readback verification + automatic `afterObservation` | `app?`, `session?`, `path?`, `menu?`, `enable?`, `disable?`, `fields?`, `items?`, `actions?`, `replacements?`, `submit?`, `until?`, `mode?`, `allowRisky?`, `observeAfter?`, `observeQuery?`, `observeMaxNodes?`, `observeDiff?` |
| `workflow` | Multi-window / multi-app macro with variable extraction (`{{var}}`), assertions, and end-of-workflow `afterObservation` | `session?`, `workflow: { name?, stopOnError?, mode?, steps: [...] }` (or top-level `steps`), `mode?`, `allowRisky?`, `observeAfter?`, `observeQuery?`, `observeMaxNodes?`, `observeDiff?` |
| `watch` | Event-driven `AXObserver` wait for text or frame change (zero blind polling) | `app?`, `window?`, `session?`, `expect?`, `timeoutMs?` |
| `voice_status` | Inspect Live Voice Floating Island state (`islandOpen`, `phase`), Cloud Realtime connection (`realtimeConnected`, `realtimeProvider`, `realtimeModel`, `realtimeDialect`), and shared `recentTranscripts` ring buffer (up to 24 entries) | `limit?` (default `10`, max `24`) |
| `voice_start` | Idempotently open the Live Voice Floating Island (never toggles off if already open), await readiness, and optionally inject silent `context` and/or speak an opening `say` briefing | `context?`, `say?` (alias `text`), `speak?` (default `true`), `waitReadyMs?` (default `4500`) |
| `voice_say` | Inject context (`speak: false`) or speak aloud (`speak: true`) through active Cloud Realtime WS across all 3 dialects (`DotNotation`, `HyphenatedRelay`, `GeminiLive`) and update island subtitle in `< 5 ms`. **Defaults `autoOpen: false`** (buffers cleanly as `buffered_only` when offline without opening mic) | `text` (alias `say`), `speak?` (default `true`), `autoOpen?` (default `false`), `fallbackTts?` (default `false`), `waitReadyMs?` (default `4000`) |
| `voice_stop` | Cleanly close the Live Voice Floating Island and mark `islandOpen: false` | *(none)* |
| `agents` | List Orca Agent chats (sorted by `updatedAt` desc), active workspace, and installed agents | `workspace?`, `state?`, `limit?` |
| `handoff` | Hand off a task + high-res screenshot & Apple Vision OCR evidence to an Orca Agent chat (`new_chat` default, `active_chat`, or `session`) | `prompt`, `delivery?`, `sessionId?`, `sessionQuery?`, `workspace?`, `agent?`, `app?`, `attachScreen?`, `includeOcr?`, `focus?`, `screenNotes?`, `now?` |
| `agent_read` | Read state (`working`/`done`/`blocked`) and latest assistant reply from an Orca Agent chat (defaults to last handoff session) | `sessionId?`, `sessionQuery?`, `limit?` |
| `stop` | Scoped cancellation: `session` stops ONLY that background lane; `all: true` stops foreground + all background lanes; omitted stops foreground `drive` (or `"default"` lane) and reports remaining `activeBackgroundLanes` | `session?`, `all?`, `reason?` |
| `task` | *(Internal planner — avoid nesting from an already-reasoning agent)* | `goal`, `app?`, `mode?`, `rounds?` |

---

## 3. Live Voice Bridge Semantics & Privacy Rules

| Scenario | Behavior | Return Shape |
| --- | --- | --- |
| `voice_say` while Cloud Realtime WS is active | Pushes `< 5 ms` `agent_voice_say` subtitle to Floating Island, records in transcript ring buffer, and injects into upstream WS (queued safely behind `response_in_progress` with 4 s timeout) | `{ ok: true, voiceActive: true, realtimeConnected: true, deliveredVia: "cloud_realtime", spoken: <speak>, provider, model, dialect }` |
| `voice_say` while Local VAD Floating Island is open | Updates Floating Island subtitle via SSE `agent_voice_say` and records in transcript ring buffer | `{ ok: true, voiceActive: true, islandOpen: true, realtimeConnected: false, deliveredVia: "local_island_subtitle", spoken: false }` |
| `voice_say` while Island is closed & `autoOpen: false` *(default)* | **Does NOT open island or microphone!** Records in transcript ring buffer and emits non-intrusive notice | `{ ok: true, voiceActive: false, islandOpen: false, realtimeConnected: false, deliveredVia: "buffered_only", spoken: false }` |
| `voice_say` with `fallbackTts: true` & `speak: true` when Realtime is offline | Speaks via non-blocking `/usr/bin/say -r 200 -- <text>` (safe direct argv) | `{ ok: true, deliveredVia: "macos_tts", spoken: true }` |
| `voice_start` when Island is already open | Idempotently brings Island to front without restarting or closing, then delivers optional `context`/`say` | `{ ok: true, islandOpen: true, realtimeConnected, deliveredVia, spoken, elapsedMs }` |

---

## 4. Single-Line Action DSL (`op: "act"`)

One command per line in `plan` (newline-separated string or array of strings). Coordinates `x y` are window-normalized `0..999`; `#N` references the latest cached `ObserveFrame` node (or Set-of-Mark box if a SoM snapshot is newer); `frame:<id>:#N` pins a click/hover/type to an exact cached frame and fails cleanly with a re-observe hint if expired or mismatched.

| Verb | Syntax | Semantics |
| --- | --- | --- |
| `open` / `launch` | `open "Safari"` / `launch "Unity"` | Launch app (`NSWorkspaceOpenConfiguration(activates=NO)` + `FocusRestoreGuard` in `background`; foreground activate in `drive`) and switch active target app for subsequent lines |
| `open_url` | `open_url "https://..."` / `open_url "Google Chrome" "https://..."` | Validate scheme (`http://`, `https://`, `file://`, `mailto:`, `orca://`), open URL non-interferingly in `background` (or via `/usr/bin/open -a` in `drive`), and switch active target app |
| `wait_for` | `wait_for "登录\|首页" 5000` | Poll lightweight AX (elements, window title, browser `url`) + late-retry Apple Vision OCR every 120 ms up to `timeout_ms` (default 5000, clamped `200..15000`), returning `waitedMs` or current title/URL on timeout |
| `focus` | `focus` or `focus "Search"` | Raise target window or focus element |
| `invoke` / `press` | `invoke "Save"` / `press #4` / `press frame:<id>:#4` | Trigger native `AXPress` / `AXConfirm` |
| `fill` / `set` | `fill "Email" "a@b.com"` / `set #2 "value"` | Set AX value with readback verification |
| `check` / `uncheck` | `check "Auto Save"` / `uncheck "Telemetry"` | Idempotent checkbox toggle |
| `menu` | `menu "File" "Export" "PDF..."` | Traverse `AXMenuBar` or context menu |
| `find` | `find "Settings"` | Search indexed AX nodes |
| `click` | `click #4` / `click frame:<id>:#4` / `click 520 310` / `click "Submit"` | Click `#N` frame/SoM handle, normalized coords, or named AX/OCR target (`drive`) |
| `double` / `dblclick` | `double #4` / `double frame:<id>:#4` / `double 400 260` | Double-click handle or normalized coords (`drive`) |
| `right` / `rightclick` | `right #4` / `right frame:<id>:#4` / `right 400 260` | Context-click handle or normalized coords (`drive`) |
| `move` / `hover` | `move "Unity"` / `hover #4` / `hover frame:<id>:#4` / `move 500 500` | Move virtual/HID pointer to target, handle, or coords |
| `hold` | `hold 500 500 600` | Press-and-hold at normalized coords for `ms` (default 500) |
| `drag` | `drag 150 200 720 200` | Drag from `(x1, y1)` to `(x2, y2)` (`drive`) |
| `scroll` | `scroll 0 -4` / `scroll 500 500 0 -6` | Line-unit scroll wheel (`dy < 0` scrolls down) |
| `type` | `type "hello"` / `type #3 "hello"` / `type frame:<id>:#3 "hello"` | Type into focused control or target element (`#N`, `frame:<id>:#N`, or label) |
| `paste` / `paste-json` | `paste "multi\nline"` / `paste-json '{"a":1}'` | Clipboard-backed paste |
| `key` / `shortcut` | `key "cmd+s"` / `shortcut "cmd+l"` / `key "return"` | Send key chord (`cmd`, `ctrl`, `alt`/`opt`, `shift`) |
| `replace-lines` | `replace-lines "old line" "new line"` | Plain-text document line replacement |
| `wait` | `wait 400` / `wait 2000 "Saved"` / `wait "Ready"` | Event-driven settle or wait for text (capped at 10 s) |
| `expect` | `expect "Export Complete"` | Assert text is present in current AX tree |
| `vision` / `refresh` / `done` | `vision` / `refresh` / `done "Summary"` | Capture SoM frame, re-observe AX tree, or conclude |

---

## 5. Cross-Window `workflow` Schema

```json
{
  "op": "workflow",
  "mode": "drive",
  "workflow": {
    "name": "Inspect Dock and verify app window",
    "stopOnError": true,
    "steps": [
      {
        "id": "check_dock",
        "app": "Dock",
        "op": "observe",
        "query": "Safari",
        "extract": [{ "var": "dockFrame", "from": "frame" }]
      },
      {
        "id": "open_safari",
        "app": "Safari",
        "op": "launch"
      },
      {
        "id": "verify_safari",
        "app": "Safari",
        "op": "observe",
        "assert": { "contains": "Safari" }
      }
    ]
  }
}
```

- `extract[].from`: `"tree_regex"` (with `pattern`), `"table_cell"` (with `row`, `column`), `"field_value"` (with `field`), or `"frame"`.
- Reference extracted variables in later steps using literal `{{varName}}` interpolation.
- `assert`: `{ "contains"?: string, "notContains"?: string, "varEquals"?: [varName, expected] }`.

---

## 6. Native `skyglide` CLI Reference

`skyglide-daemon` includes a built-in zero-dependency CLI mode invoked either via `~/.local/bin/skyglide` or `skyglide-daemon cli <command>`.

### Global Options
- `--url <URL>`: Override MCP endpoint (defaults to `SKYGLIDE_MCP_URL` or loopback `/mcp` on 17441 for the bundled CLI, 17420 for the plugin).
- `--port <PORT>`: Loopback port shorthand (sets `http://127.0.0.1:<PORT>/mcp`).
- `--compact`: Emit compact single-line JSON instead of pretty-printed JSON.
- `-h`, `--help`: Show CLI usage.

### Subcommands

```sh
# Engine & permissions status / Active concurrent foreground & background lanes
skyglide status
skyglide lanes

# Discover running, Dock, and installed apps
skyglide apps [query] [--installed]

# List visible windows
skyglide windows [app]

# Narrow AX observe, browser URL auto-extraction, per-session incremental diff (`--since`), vision, or SoM
skyglide observe [app] [--window-id <id>] [--session <id>] [--query <q>] [--since <latest|frame>] [--max-nodes <n>] [--som] [--ocr] [--menus] [--vision] [--table] [--save-image <path>]

# Launch app or open URL (background default via NSWorkspace + FocusRestoreGuard; --new-window for dedicated Chrome window)
skyglide launch <app> [--url <url>] [--new-window] [--session <id>] [--mode background|drive|preview] [--via-dock true|false] [--no-observe] [--observe-query <q>] [--observe-max-nodes <n>] [--no-diff]

# Execute batched single-line DSL commands + automatic afterObservation (defaults to background)
skyglide act <app> <plan> [--window-id <id>] [--session <id>] [--mode background|drive|preview] [--allow-risky] [--menus] [--no-observe] [--observe-query <q>] [--observe-max-nodes <n>] [--no-diff]

# Execute Layer 0 declarative batch form/action JSON (inline object/array or @file.json)
skyglide apply <app> <json-or-@file> [--session <id>] [--mode background|drive|preview] [--allow-risky] [--no-observe] [--observe-query <q>] [--observe-max-nodes <n>] [--no-diff]

# Execute natural-language goal via Layer 0/1 planner (avoid double-nesting from an agent)
skyglide task "<goal>" [--app <app>] [--mode background|drive|preview] [--allow-risky]

# Execute a cross-window workflow from inline JSON or @file.json
skyglide workflow <json-or-@file> [--session <id>] [--mode background|drive|preview] [--allow-risky] [--no-observe] [--observe-query <q>] [--observe-max-nodes <n>] [--no-diff]

# Inspect Live Voice island state, Cloud Realtime connection & recent transcripts
skyglide voice-status [--limit <n>]

# Idempotently open Live Voice Floating Island + optional silent context / spoken briefing
skyglide voice-start [--say "<text>"] [--context "<text>"] [--no-speak] [--wait-ms <ms>]

# Close Live Voice Floating Island
skyglide voice-stop

# Speak or inject context through active Live Voice (defaults autoOpen=false for mic privacy)
skyglide voice-say "<text>" [--no-speak] [--auto-open] [--fallback-tts] [--wait-ms <ms>]

# List Orca Agent chats & active workspace
skyglide agents [--workspace <q>] [--state <working|done>] [--limit <n>]

# Hand off a task + crisp screen evidence to an Orca Agent chat
skyglide handoff "<prompt>" [--delivery new_chat|active_chat|session] [--session <id>] [--query <q>] [--workspace <w>] [--agent <id>] [--app <app>] [--no-screen] [--no-ocr] [--no-focus] [--notes "<notes>"] [--now]

# Read status & latest assistant reply from an Orca Agent chat (defaults to last handoff)
skyglide agent-read [session_id] [--query <q>] [--limit <n>]

# Scoped single-lane stop / stop all / foreground emergency stop
skyglide stop [--session <id>] [--all] [--reason <text>]
```

Exit code `0` on success; non-zero with diagnostic error on stderr when the daemon is unreachable, arguments are invalid, or the tool returns `isError: true`.

---

## 7. Failure Recovery Map

| Symptom | Recommended Next Step |
| --- | --- |
| Daemon unreachable (`127.0.0.1:17420`) | Check that the SkyGlide plugin is enabled in Orca, or restart the engine in SkyGlide Settings → Diagnostics. |
| `accessibilityTrusted: false` | Ask the user to enable Accessibility for Orca / `skyglide-daemon` in **System Settings → Privacy & Security → Accessibility**. |
| Empty or sparse AX tree (Canvas / WebGL / Figma / game) | Re-run `observe` with `vision: true` or `som: true` (emits compact JPEG `image/jpeg` MCP block) or `ocr: true`, and act via `click #N`, `#ocr1`, or normalized coordinates `0..999`. |
| Element not in current viewport | Check `scrollInfo` (`SCROLL vertical=...% (canScrollDown=...)`) in `observe`, run `scroll 500 500 0 -6`, then re-observe. |
| Hover-revealed icon or toolbar button missing | Run `hover "Row Title"` (or `hover x y`) first, then `observe` or click the revealed control. |
| `postActionDelta.uiChanged == false` | Read `postActionDelta.hint`: the target may be occluded, disabled, off-screen, or require another click/hover/scroll. Re-observe with `vision: true` or `som: true` to self-correct. |
| Wrong window targeted in multi-window app | Check `otherWindowsCount` in `observe`, run `windows` for the app, and pass exact `windowId`. |
| `voice_say` returned `deliveredVia: "buffered_only"` | Expected when the Live Voice Floating Island is closed (`autoOpen: false` privacy default). Do NOT force `--auto-open` unless the user explicitly asked to start live voice; use `voice_start` when requested. |
| `background_unavailable` (`backgroundUnavailable: true`) | Target refused background input or the command steals foreground focus (e.g. `cmd+l`, `cmd+shift+g`, `drag`, `focus`). Follow `hint` (use `launch({ app, url, newWindow: true })` / DSL `open_url` instead of `cmd+l`) or ask the user before switching to `mode: "drive"`. |
| `approval_required` | Pause and let the user approve (`Return`) or deny (`Esc`) in the floating amber Risk Approval HUD or Orca sidebar. |
| `yielded_to_human` | The user physically moved the mouse or pressed `Esc×2`. Stop and confirm before taking further actions. |
| Action ran in `preview` without changing UI | User's `defaultMode` is `preview`; pass `mode: "background"` or `mode: "drive"` when the user asked to perform the action. |
