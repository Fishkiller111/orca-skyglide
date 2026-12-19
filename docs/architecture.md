# Orca SkyGlide Architecture (v0.1)

`orca-skyglide` is a clean-room, MIT-licensed, low-latency macOS Computer-Use engine designed natively for Orca.

## System Topology

```text
┌──────────────────────────────────────────────────────────────────────┐
│ Orca Desktop (v1.4.312+)                                             │
│  ├── Agents (Claude / Codex / Gemini / etc.)                         │
│  │       └── Streamable HTTP MCP ──► POST http://127.0.0.1:17420/mcp │
│  └── SkyGlide Plugin (`plugin/`, id: `skyglide`, trusted-worker)     │
│          ├── src/worker.ts  (daemon supervisor, secrets:own, status) │
│          └── src/panel.tsx  (live steps, latency, stop, planner UI)  │
└──────────────────────────────────┬───────────────────────────────────┘
                                   │ Loopback Bearer Token
                                   │ GET /status /history /events (SSE)
                                   │ POST /config /stop
                                   ▼
┌──────────────────────────────────────────────────────────────────────┐
│ Rust Native Daemon (`daemon/`, binary: `skyglide-daemon`)            │
│  ├── mcp/          Streamable HTTP JSON-RPC 2.0 + optional --stdio   │
│  ├── control/      Loopback control & SSE telemetry (`/events`)      │
│  ├── engine/                                                         │
│  │    ├── snapshot.rs  AX pruning, Blake3 frame hash, table parser   │
│  │    ├── dsl.rs       Strict single-line DSL + Layer 0 shortcuts    │
│  │    ├── batch.rs     Layer 0 declarative `apply` compiler          │
│  │    ├── planner.rs   Layer 1 OpenAI-compatible SSE streaming       │
│  │    ├── executor.rs  AXObserver settle, interrupt/replan, Layer 2  │
│  │    └── safety.rs    Preview default, sensitive/secure/mouse guard │
│  └── platform/                                                       │
│       ├── macos_ax.rs     Direct CoreFoundation/AX/CGEvent FFI       │
│       ├── macos_screen.rs Fast window PNG capture (ScreenCaptureKit) │
│       └── mock.rs         Deterministic in-memory desktop for tests  │
└──────────────────────────────────┬───────────────────────────────────┘
                                   │ Future v0.2 IPC Hook
                                   ▼
                     GET /events (`overlay_hint` SSE)
             (Thin Swift virtual pointer / highlight / voice UI)
```

## Three-Layer Execution Engine

1. **Layer 0 — Zero-LLM Deterministic Fast Path (`apply` & local shortcuts)**
   - Declarative `op: "apply"` compiles `path`, `menu`, `enable`/`disable` checkboxes, `fields`, `replacements` (plain-text line replace), `items` (homogeneous batch menu operations), and `submit` + `until` receipts directly to native Accessibility actions.
   - Enforces readback verification (`value-mismatch` immediate stop), `repeat-blocked` duplicate submit protection on unchanged Blake3 frames, and `rename-mismatch` cross-row table guards.
   - Common short Chinese/English directives (e.g. `向下滚动 3 行`, `按 cmd+t`, `把 X 改为 Y 并保存`) compile directly with `0ms` planner latency.

2. **Layer 1 — Real-Time Pipelined Streaming Planner (`task`)**
   - Connects to any OpenAI-compatible SSE endpoint (`/chat/completions` or `/responses`).
   - Streams `delta.content` / `response.output_text.delta` through `StreamingLineDecoder`.
   - **Overlapped execution**: the instant `\n` arrives, the DSL command is parsed, safety-checked, resolved against live AX state, and dispatched *before* the model finishes emitting the rest of the burst.
   - **Speculative interrupt & replan**: if an unexpected modal dialog (`AXDialog` / `AXSheet`) appears, the target window changes, or readback fails (`value-mismatch`), the daemon immediately cancels the in-flight HTTP SSE stream via `CancellationToken` and enters the next replan round with fresh AX state.

3. **Layer 2 — Automatic Vision Fallback**
   - Triggers automatically when an observed window has a sparse/empty AX tree (Canvas / WebGL / custom Electron surface), after 2 consecutive no-progress rounds, or when the planner emits `vision`.
   - Captures a window-scoped PNG screenshot and attaches it as a multimodal image block on the next planner burst so the model can act using normalized `0..999` window-relative coordinates.

## Closed Single-Line Action DSL

One command per line, no markdown fences or prose:

| Verb | Arguments | Semantics |
| --- | --- | --- |
| `fill` / `set` | `"<label\|#id>" "<value>"` | Set AX element value + verify readback |
| `check` / `uncheck` | `"<label\|#id>"` | Idempotent checkbox toggle |
| `invoke` | `"<label\|#id>"` | Perform `AXPress` / `AXConfirm` |
| `menu` | `"<item1>" "<item2>" ...` | Traverse context menu or `AXMenuBar` |
| `find` | `"<query>"` | Search indexed AX elements |
| `click` / `double` / `right` | `<x:0..999> <y:0..999> [kind]` | Window-relative pointer click (`drive` mode) |
| `move` / `hold` / `drag` | Normalized `0..999` coords | Window-relative pointer control |
| `scroll` | `[x y] <dx> <dy>` | Line-unit scroll wheel event |
| `type` / `paste` / `paste-json` | `"<text\|json>"` | Unicode typing or clipboard paste |
| `key` | `"<chord>"` | Key chord (e.g. `cmd+k`, `return`) |
| `replace-lines` | `"<old>" "<new>"` | Plain-text document line replacement |
| `focus` | `["<label\|#id>"]` | Focus element or raise window |
| `wait` / `expect` | `[ms] "<text>"` | Wait or verify text presence |
| `vision` / `refresh` / `done` | Optional summary on `done` | Burst control directives |

## Latency Budget & Event-Driven Settle

- **AX Read (`observe`)**: Direct `CoreFoundation` + `ApplicationServices` FFI with smart layout container collapsing and Blake3 frame hashing (~10–100 ms depending on app tree complexity).
- **UI Settle (`watch` / post-action)**: `AXObserver` attached to target PID (`AXValueChanged`, `AXCreated`, `AXUIElementDestroyed`, `AXWindowCreated`, `AXFocusedUIElementChanged`, `AXTitleChanged`) wakes Tokio `Notify` immediately rather than relying on blind sleeps.
- **Telemetry**: Every run records `observeMs`, `firstTokenMs`, `firstInputMs`, `dispatchMs`, `totalMs`, `stepsDispatched`, `reads`, `plannerRounds`, and `visionUpgrades`.

## Security & Safety Guardrails

- **Default Mode**: `preview` (dry-run resolution with zero UI mutations). Explicit `mode: "background"` (AX-first) or `mode: "drive"` (full pointer/focus input) required to act.
- **Secret Handling**: Planner API keys are stored via Orca `secrets:own` (OS Keychain) and pushed over loopback `POST /config` authenticated with a per-launch random `SKYGLIDE_CONTROL_TOKEN` (never passed on CLI argv, never logged, never echoed back).
- **Guardrails**: Refuses `AXSecureTextField`, blocks destructive keywords (`delete`, `send`, `pay`, `transfer`, etc.) and dangerous chords (`cmd+q`, etc.) unless `allowRisky: true`, yields immediately (`yielded_to_human`) if physical mouse movement exceeds threshold, and supports instant cancellation via `POST /stop` or `skyglide.stop`.

## v0.2 Swift Overlay & Voice Extension Hook

`GET /events` streams structured `EngineEvent` JSON payloads over SSE (`event: skyglide`), including a dedicated `overlay_hint` event:

```json
{
  "type": "overlay_hint",
  "kind": "invoke",
  "x": 210.0,
  "y": 437.0,
  "window_id": 5001,
  "label": "Apply Changes",
  "at_ms": 1734420000000
}
```

A future thin v0.2 Swift shell can subscribe directly to `/events` to animate a virtual pointer, draw a window highlight border, and submit voice transcripts to `/mcp` without modifying the Rust core.
