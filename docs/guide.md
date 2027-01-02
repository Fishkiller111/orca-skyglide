# Orca SkyGlide Usage Guide · 使用指南 (v0.9 Beta)

This guide covers every `skyglide` MCP operation, the single-line Action DSL, cross-window workflows, offline voice setup (Apple `SpeechAnalyzer` & `Qwen3-ASR-0.6B`), the Frosted Glass Approval HUD, and automated binary bootstrap configuration.

本文档涵盖 `skyglide` MCP 全量操作、单行动作 DSL 速查表、跨窗口编排、离线语音配置（Apple `SpeechAnalyzer` 与 `Qwen3-ASR-0.6B`）、毛玻璃风险确认 HUD 及自动二进制引导配置。

---

## 1. Execution Modes · 三种执行模式

Every mutating MCP call (`apply`, `act`, `task`, `workflow`) respects `mode` (defaulting to `agentDefaultMode`, initially `background`):

| Mode | Behavior | 中文说明 |
| --- | --- | --- |
| `preview` | Resolves targets and validates guardrails with **zero** UI mutations | 安全演练：仅定位与校验，不触发真实点击/输入 |
| `background` | AX-first native Accessibility actions (`AXValue`, `AXPress`, `AXMenu`) without hijacking cursor focus where possible | 后台模式：优先使用原生 AX 操作，尽量不抢占焦点 |
| `drive` | Full desktop control including `CGEvent` cursor movement, clicks, drags, key chords, and window raising | 驱动模式：完整键鼠输入、窗口置顶与坐标点击 |

---

## 2. MCP Tool Reference (`skyglide`)

SkyGlide exposes one unified Streamable HTTP MCP tool named **`skyglide`** at `http://127.0.0.1:17441/mcp` for SkyGlide.app or `http://127.0.0.1:17420/mcp` for the plugin (configurable via `port`).

| `op` | Layer | Purpose | Key Parameters |
| --- | --- | --- | --- |
| `observe` | Read | Snapshot a window's pruned AX tree, Blake3 `frame`, structured tables, and optional SoM-annotated PNG | `app`, `windowId`, `windowTitle`, `vision` (`bool`), `som` (`bool`), `maxNodes` |
| `apply` | Layer 0 | Deterministic zero-LLM batch mutation (forms, checkboxes, menus, line replacements, submit + readback) | `app`, `windowId`, `mode`, `apply: { path, menu, enable, disable, fields, replacements, items, submit, until }` |
| `act` | Layer 0 | Execute one or more explicit single-line DSL actions directly without invoking an LLM | `app`, `windowId`, `mode`, `actions: string[]`, `allowRisky` |
| `task` | Layer 1/2 | Stream a natural-language goal through your configured CLI (`agy` / `claude` / `codex` / `gemini`) or BYOK SSE, dispatching each line mid-stream with automatic SoM vision fallback | `goal`, `app`, `windowId`, `mode`, `maxRounds`, `allowRisky` |
| `workflow` | Macro | Chain `observe`, `apply`, `act`, `task`, and `watch` across multiple apps/windows in 1 MCP call with variable extraction (`{{var}}`) and assertions | `mode`, `workflow: { name, stopOnError, steps: [...] }` |
| `watch` | Event | Wait for an `AXObserver` state change (`frame` change, text appearing/disappearing) with zero blind polling | `app`, `windowId`, `untilText`, `timeoutMs` |
| `status` | Control | Inspect daemon version, macOS Accessibility & Screen Recording permissions, active provider/account, warm session state, and pending approval | *(none)* |
| `apps` | Read | List running macOS GUI applications (`pid`, `name`, `bundleId`, `active`) | *(none)* |
| `windows` | Read | List visible desktop windows (`windowId`, `appName`, `title`, `bounds`) | `app` *(optional filter)* |
| `stop` | Safety | Immediately abort any active run, cancel in-flight SSE stream, and clear overlay HUD | `reason` *(optional)* |
| `history` | Telemetry | Return recent runs with per-stage timings (`observeMs`, `firstTokenMs`, `firstInputMs`, `dispatchMs`, `totalMs`) | `limit` *(default 20)* |

### Example: Layer 0 Batch `apply`

```json
{
  "op": "apply",
  "app": "Acme Settings",
  "mode": "background",
  "apply": {
    "fields": { "Project Name": "orca-skyglide" },
    "enable": ["Enable SoM Grid"],
    "submit": "Apply Changes",
    "until": { "text": "Saved" }
  }
}
```

### Example: Cross-Window `workflow`

```json
{
  "op": "workflow",
  "mode": "preview",
  "workflow": {
    "name": "Read from Orca and verify Chrome",
    "stopOnError": true,
    "steps": [
      {
        "id": "read_orca",
        "app": "Orca",
        "op": "observe",
        "extract": [{ "var": "orcaFrame", "from": "frame" }]
      },
      {
        "id": "check_chrome",
        "app": "Google Chrome",
        "op": "observe",
        "assert": { "contains": "Google Chrome", "varEquals": ["orcaFrame", "{{orcaFrame}}"] }
      }
    ]
  }
}
```

---

## 3. Single-Line Action DSL Cheat Sheet

Used by both `op: "act"` and Layer 1 streaming planner bursts (one command per line, no fences):

| Verb | Syntax | Semantics |
| --- | --- | --- |
| `fill` / `set` | `fill "Project Name" "orca-skyglide"` or `set #2 "value"` | Set AX value & verify readback |
| `check` / `uncheck` | `check "Enable Sync"` | Idempotent checkbox toggle |
| `invoke` | `invoke "Apply Changes"` or `invoke #4` | Trigger `AXPress` / `AXConfirm` |
| `menu` | `menu "File" "Export" "PDF"` | Traverse context menu or `AXMenuBar` |
| `find` | `find "Settings"` | Search indexed AX nodes |
| `click` / `double` / `right` | `click #4` or `click 520 310` | Click SoM mark `#N` or normalized `0..999` coords (`drive`) |
| `move` / `hover` / `hold` / `drag` | `hover #4` / `drag 100 200 500 200` | Window-relative pointer control (`drive`) |
| `scroll` | `scroll 0 -3` or `scroll 500 500 0 -5` | Line-unit scroll wheel event |
| `type` / `paste` / `paste-json` | `type "hello"` / `paste "text"` | Unicode typing or clipboard paste |
| `key` | `key "cmd+s"` / `key "return"` | Send key chord |
| `replace-lines` | `replace-lines "old line" "new line"` | Plain-text document line replacement |
| `focus` | `focus "Search"` or `focus` | Focus element or raise target window |
| `wait` / `expect` | `wait 400 "Saved"` / `expect "Ready"` | Event-driven settle or text assertion |
| `vision` / `refresh` / `done` | `vision` / `done "Updated settings"` | Trigger Layer 2 SoM screenshot, re-observe, or finish |

---

## 4. Frosted Glass Overlay, Risk Approval HUD & Emergency Stop

- **120Hz Virtual Pointer & Top HUD**: Driven by `GET /events` (`overlay_hint` SSE) at 0% idle CPU. Toggle via sidebar **Overlay On/Off** or command palette `SkyGlide: Toggle Virtual Pointer Overlay`.
- **Interactive Risk Approval HUD**:
  - When `interactiveApproval` is enabled (default `true`) and an action matches a sensitive keyword (`delete`, `remove`, `send`, `pay`, `transfer`, `purchase`, `drop`, etc.) or dangerous key chord (`cmd+q`, etc.), SkyGlide pauses execution and presents both:
    1. A floating amber-rimmed Liquid Glass sheet below the top HUD with a live countdown bar (**`Return`** = Allow Once, **`Esc`** = Deny).
    2. An inline **Pending Risk Approval** card at the top of the Orca sidebar panel.
  - If neither overlay nor panel is connected, or on `AXSecureTextField` password inputs, SkyGlide **always fails closed** (refuses execution).
- **Emergency Stop**:
  - Press **`Esc` twice within 450 ms** anywhere on macOS (global `NSEvent` monitor).
  - Click **Stop** on the floating top HUD pill or **Emergency Stop** in the Orca sidebar.
  - Move your physical mouse while `yieldOnMouseMove` is enabled (default `true`) to immediately take back control.

---

## 5. Offline Voice Control (`SpeechAnalyzer` & `Qwen3-ASR-0.6B`)

Open the floating Voice Command panel via the sidebar **Voice Panel** button or command palette `SkyGlide: Open Voice Command Panel`. Microphone permission is requested **lazily** only when you click **Start Recording**.

### Engine A: Apple On-Device (`SpeechAnalyzer`)
- Default (`voiceEngine: "apple"`). Works completely offline on macOS 15+ using Apple's built-in on-device speech recognizer—no external server required.

### Engine B: OpenAI-Compatible Local ASR (`Qwen3-ASR-0.6B` / Whisper)
1. Start any OpenAI-compatible local `/v1/audio/transcriptions` server (for example MLX / vLLM / whisper.cpp serving `Qwen3-ASR-0.6B` on `http://127.0.0.1:8000/v1`).
2. In the Orca **SkyGlide → Planner → Voice & Offline ASR** card:
   - Set **Voice Recognition Engine** to `OpenAI-Compatible ASR (Qwen3-ASR / Whisper)`.
   - Set **Speech ASR Base URL** to `http://127.0.0.1:8000/v1`.
   - Set **Speech ASR Model** to `Qwen3-ASR-0.6B` (and optional API key if your server requires auth—stored encrypted via Orca `secrets:own`).
   - Click **Save Voice Settings**.
3. SkyGlide proxies recorded WAV audio through the authenticated loopback `POST /voice/transcribe` endpoint so your ASR API key never enters the Swift overlay process.

---

## 6. Automated Binary Bootstrap & Offline Settings

- **`autoDownloadBinaries`** (default `true`): Downloads the matching published bundle and verifies its SHA-256 digest. The [0.9.3 source preview](releases/0.9.3.md) has no downloadable bundle yet. The published 0.9.2 plugin installs `skyglide-macos-arm64-v0.9.2.tar.gz` into `~/Library/Caches/orca-skyglide/bin/` when no matching binary exists locally.
- **`daemonPath`**: Optional absolute path override (e.g., for custom/offline builds or air-gapped machines). Takes highest priority over cached and dev builds.
- **Version Marker**: Bootstrapped bundles record `~/Library/Caches/orca-skyglide/bin/bundle-version.json` (`version`, `sha256`, `installedAt`). Local `make build-all` installs work alongside it seamlessly.
