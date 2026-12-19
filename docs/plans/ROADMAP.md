# Orca SkyGlide Product Roadmap

`orca-skyglide` (`skyglide`) is a clean-room, MIT-licensed, OpenAI Skydive-style low-latency streaming macOS Computer-Use plugin built natively for **Orca**. It combines a direct Rust Accessibility/CGEvent daemon, a 3-layer execution engine, a thin native Swift virtual pointer & voice shell, and an Orca `trusted-worker` plugin with zero-API-key Orca account integration.

---

## Release Milestones

### v0.1 — Core Streaming Engine & Orca Plugin (Completed ✅)
- **Native Rust macOS Daemon (`daemon/`)**:
  - Direct `AXUIElement`, `AXObserver`, and `CGEvent` FFI with zero blind sleeps.
  - Blake3 frame hashing, layout-container collapsing, and structured table extraction.
- **Three-Layer Execution Engine**:
  - **Layer 0**: Zero-LLM declarative batch `apply` (forms, checkboxes, multi-item menus, plain-text line replace, readback verification, `repeat-blocked`, and `rename-mismatch` cross-row guards) plus short Chinese/English local shortcuts.
  - **Layer 1**: Real-time pipelined streaming DSL planner with per-line overlapped dispatch and mid-stream modal/window-drift interrupt & replan.
  - **Layer 2**: Automatic window screenshot vision fallback for sparse/canvas AX surfaces.
- **Zero-API-Key Orca Logged-in Account Support**:
  - `Antigravity CLI` (`agy`) persistent warm session plus `claude-cli`, `codex-cli`, `gemini-cli`, and OpenAI-compatible BYOK fallback.
- **Orca `skyglide` Plugin (`plugin/`)**:
  - Streamable HTTP MCP endpoint (`http://127.0.0.1:17420/mcp`), OS Keychain secret storage (`secrets:own`), status bar indicator, live action stream, latency history, and full 5-language UI (`en`, `zh-CN`, `zh-TW`, `es`, `ru`).

---

### v0.2 — Swift Native Virtual Pointer Overlay, Offline Voice Panel & Chromium AX Unlock (Completed ✅)
- **Planning & Engineering Docs (`docs/plans/`)**:
  - Multi-version roadmap and detailed v0.2 technical specification & acceptance checklist.
- **Rust Daemon v0.2 (`daemon/`)**:
  - Automatic Chromium/Electron `AXManualAccessibility` & `AXEnhancedUserInterface` unlock for Chrome, Arc, Edge, VS Code, and Orca.
  - Rich real-time `overlay_hint` SSE event vocabulary (`window_frame`, `target_highlight`, `pointer_move`, `click_ripple`, `hud_status`, `overlay_clear`) and `POST /overlay/test` demo sequence endpoint.
  - `POST /voice/dispatch` (routes voice/quick-run text directly through Layer 0/1 execution) and `POST /voice/transcribe` (authenticated WAV-to-multipart OpenAI-compatible ASR proxy for `Qwen3-ASR-0.6B` / Whisper).
  - Enhanced `POST /stop` broadcasting `hud_status(state: "stopped")` and `overlay_clear`.
- **Thin Native Swift Overlay + Voice App (`overlay/`)**:
  - Transparent click-through virtual pointer with smooth eased glide, expanding click ripples, glowing target highlight box, active window breathing border, and action label pill.
  - Floating compact glass HUD pill (top-center) with live step text, provider badge, elapsed ms, clickable Stop button, and `Esc×2` hint.
  - Global double-Esc emergency stop (`NSEvent` global + local monitors within 450 ms).
  - Floating utility **Voice Command Panel** supporting **Apple on-device `SpeechAnalyzer`** AND **OpenAI-compatible ASR (`Qwen3-ASR-0.6B`)**, with editable transcript, target app/mode pickers, and lazy microphone permission (requested only when recording starts).
- **Orca Plugin v0.2 (`plugin/`)**:
  - Supervises `SkyGlide Overlay.app` from `~/Library/Caches/orca-skyglide/bin/`, forwarding stdin control commands (`show_voice`, `hide_voice`, `set_visible`, `set_locale`, `quit`).
  - New palette commands (`skyglide.toggleOverlay`, `skyglide.openVoice`), Live tab Overlay controls + Quick Run box, Planner tab Voice & ASR card, and complete 5-language parity across `en`, `zh-CN`, `zh-TW`, `es`, and `ru`.

- **Apple-Grade Frosted / Liquid Glass Visual Polish**:
  - Live backdrop-blurred `FrostedGlassCursorView` + `FrostedActionPillView` driven by a 120Hz ProMotion critically-damped spring engine with zero idle CPU, velocity-scaled mist trail, concentric frosted click ripples, and harmonized frosted glass `StatusHudPanel`.

See [v0.2-swift-overlay-voice.md](v0.2-swift-overlay-voice.md) for the full v0.2 engineering plan and verification checklist.

---

### v0.3 — Visual SoM Grounding, Frosted Glass Risk Approval HUD, Cross-Window Workflows & Public Benchmarks (Completed ✅)
- **Incremental Pixel Diff & Pure-Rust Set-of-Mark (SoM) Visual Grounding (`daemon/src/engine/som.rs`)**:
  - Fast pure-Rust PNG decoding/encoding (`png` crate, zero C image deps) with 8×8 tile-grid Blake3 diffing (`frameChanged`, `changedRatio`, `changedTiles`) to skip duplicate screenshot uploads on unchanged frames in Layer 2 vision loops.
  - Pure-Rust 5×7 bitmap-font `#N` bounding-box annotator + automatic 10×10 normalized coordinate grid (`0..999`, labeled `100..900`) for sparse Canvas / Figma / WebGL / custom Electron surfaces, plus `click #N`, `move #N`, and `hover #N` DSL support.
- **Interactive Frosted Glass Floating Risk Approval HUD (`overlay/Sources/ApprovalHudPanel.swift`, `daemon/src/control/mod.rs`, `daemon/src/engine/safety.rs`)**:
  - SSE subscriber-aware Rust approval broker (`POST /approval/respond`, `GET /status` `pendingApproval`, `approval_request` / `approval_resolved` SSE hints) with strict fail-closed fallback when no overlay/panel is connected or on secure password fields.
  - Native Swift amber-rimmed Liquid Glass floating approval sheet below the top HUD with live shrinking countdown bar, 5-language localization, and instant `Return` (Allow Once) / `Esc` (Deny) shortcuts.
- **Cross-Window Multi-App Workflow Engine (`op: "workflow"`, `daemon/src/engine/workflow.rs`)**:
  - Single-MCP-call multi-window macro orchestrator chaining `observe`, `apply`, `act`, `task`, and `watch` with variable extraction (`tree_regex`, `table_cell`, `field_value`, `frame`), single-pass literal `{{varName}}` interpolation, deterministic assertions, and `stopOnError`.
- **Public Reproducible Benchmark Suite (`bench/`) & Orca Plugin v0.3.0 (`plugin/`)**:
  - Zero-dependency Node ESM benchmark suite (`bench/run_bench.mjs`, `make bench`) outputting JSON + Markdown reports in `bench/results/v0.3-latest.{json,md}`.
  - Orca Plugin `0.3.0` adding `interactiveApproval` and `enableSomGrid` settings, inline Live tab Pending Risk Approval card (`skyglide.respondApproval`), Planner guardrail toggles, `pendingApproval` check scenario, and full 5-language parity (`en`, `zh-CN`, `zh-TW`, `es`, `ru`).

See [v0.3-visual-som-and-approval-hud.md](v0.3-visual-som-and-approval-hud.md) for the full v0.3 engineering plan, protocols, and acceptance checklist.

---

### v1.0 — Signed Releases, Automated First-Enable Bootstrap & Open-Source Launch (Release-Ready Locally ✅ · Public Launch Pending Owner)
- **Automated First-Enable Binary Bootstrap (`plugin/src/bootstrap.ts`, `worker.ts`, `panel.tsx`)**:
  - Downloads prebuilt macOS Apple Silicon bundles (`skyglide-macos-arm64-v1.0.0.tar.gz` + `SHA256SUMS.txt`) into `~/Library/Caches/orca-skyglide/bin/` with zero local Rust/Swift toolchain setup.
  - Hardened verification pipeline: strict HTTPS release URL validation, mandatory SHA-256 verification before extraction, tar zip-slip & escaping symlink rejection, `codesign --verify --strict`, atomic swap, `bundle-version.json` version stamp, and live progress / Retry UI in 5 languages (`en`, `zh-CN`, `zh-TW`, `es`, `ru`).
- **Reproducible Packaging & GitHub Actions CI / Release Pipelines (`scripts/package-release.sh`, `.github/workflows/`)**:
  - `make package-release` generates signed `skyglide-macos-arm64-v<version>.tar.gz`, `SHA256SUMS.txt`, and `release-manifest.json`.
  - `.github/workflows/ci.yml` verifies Rust (`fmt`, `clippy`, `test`), Swift 6 overlay compilation & codesign, and plugin schema / 5-language i18n parity / bootstrap security tests on `macos-15`.
  - `.github/workflows/release.yml` supports optional Apple Developer ID signing and `xcrun notarytool` notarization with graceful strict ad-hoc signing fallback.
- **Orca Plugin Directory Polish & Bilingual Open-Source Docs**:
  - Plugin & daemon aligned at `1.0.0` with `1600×1000` dark-mode cover & showcase screenshots passing `orca plugin validate` (0 errors, 0 warnings) and `orca plugin release-entry`.
  - Flagship bilingual docs (`README.md`, `README.zh-CN.md`), usage & DSL guide (`docs/guide.md`), troubleshooting playbook (`docs/troubleshooting.md`), `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, and refreshed Apple M4 v1.0.0 benchmarks (`bench/results/v1.0-latest.md`).
  - Pending owner approval: public GitHub push, `v1.0.0` release tag, `orca-plugin` topic, and Orca Plugin Directory submission.

See [v1.0-release-bootstrap-and-oss-launch.md](v1.0-release-bootstrap-and-oss-launch.md) for the full v1.0 engineering plan, security guarantees, and launch checklist.

---

### v1.0.1 — Real-World Usability & Layer 0 App-Launch Fast-Path (Completed ✅)
- **Zero-LLM App Launch & Dock/Desktop Fast-Paths**:
  - Natural Chinese/English launch utterances (e.g., `"打开 Unity"`, `"open Safari"`) resolve directly via macOS app discovery + LaunchServices or Dock AX without incurring planner latency.
  - Forgiving MCP argument normalization, virtual surface auto-inference (`Dock` / `Desktop` / `Menu Bar`), and inherited daemon `defaultMode` when `mode` is omitted.
  - System proxy bypass for loopback control/SSE traffic in both Swift overlay and daemon HTTP clients.

---

### v1.1 — Orca-Style Voice Model Preset Hub & Local ASR Auto-Discovery (Completed ✅)
- **Zero-Config Orca-Style Voice Models UI (`plugin/src/panel.tsx`, `worker.ts`, `i18n.ts`)**:
  - Segmented **`This Mac` (`这台电脑`)** vs **`Cloud` (`云端`)** tabs, dynamic spoken-language quality ratings (`auto` / `zh-CN` / `zh-TW` / `en` / `es` / `ru`), live SSE download progress bars with `Cancel` and `Delete`, inline Cloud API key entry, and collapsible `Advanced / Custom OpenAI-Compatible` card.
  - Zero `plugin/orca-plugin.json` manifest changes (persists `voicePresetId` and `speechLanguage` in `storage:own` for zero re-consent hot reload) with 100% 5-language parity (`251` keys × `5` locales).
- **Tier 0 Local ASR Auto-Discovery & `mlx_audio.server` NDJSON Hardening (`daemon/src/engine/voice_presets.rs`, `control/mod.rs`)**:
  - Parallel 650 ms loopback probing (`127.0.0.1:17861`, `8000`, `8178`) automatically discovers Orca's local `mlx-community/Qwen3-ASR-0.6B-8bit` service as a top-pinned 1-click preset.
  - Hardened `POST /voice/transcribe` with 60 s cold-load timeout, loopback proxy bypass, omitted `Authorization` on empty keys, and `application/x-ndjson` / `application/json` / `text/plain` response parsing.
- **Native Apple Silicon Metal Offline Whisper Presets (`whisper-rs 0.16` + `metal`)**:
  - Curated 1-click GGML presets (`whisper-large-v3-turbo-q5_0`, `whisper-small-q5_1`, `whisper-tiny-q5_1`) with HTTPS-only transport, HuggingFace + `hf-mirror.com` fallback, pinned LFS SHA-256 verification, atomic `.part` swap, pure-Rust WAV decoding/resampling (zero `ffmpeg`/Python/Homebrew runtime dependency), and cached Metal `WhisperContext` (**57 ms** warm inference on Apple M4).
- **Swift 6 Frosted Voice Panel Sync (`overlay/Sources/VoicePanel.swift`, `OverlayClient.swift`, `OpenAiSpeechEngine.swift`)**:
  - Routes both `local-whisper` and `openai-compatible` through daemon `POST /voice/transcribe` with a 60 s timeout and displays the live-synced active preset label in the frosted glass header.

See [v1.1-voice-preset-hub.md](v1.1-voice-preset-hub.md) for the full v1.1 engineering plan, security invariants, and verified Apple M4 E2E results.

---

### v1.1.1 — Natural-Language App/Location Matching & Agent-First Self-Correction (Completed ✅)
- **Natural-Language Launch & Surface Resolution**:
  - Resolves descriptive Chinese/English app and location phrases (e.g., `"菜单底部的Unity 3D"`) to matching Dock items or installed macOS applications.
- **Agent-First Layer 1 Escalation & Live Step Hygiene**:
  - Improves Layer 1 escalation, self-correction on ambiguous targets, and guarantees `liveSteps` resets cleanly across consecutive runs (`nextLiveStepsState`).

---

### v1.2 & v1.2.1 — Universal `/skyglide` Skill, Built-in CLI Mode & OpenAI Skydive-Inspired Minimalist UI (Completed ✅)
- **Universal Cross-Agent Skill (`skills/skyglide/SKILL.md` + `REFERENCE.md`)**:
  - Works across Antigravity, Claude Code, Codex, and Gemini CLI via `/skyglide` (`/SkyGlide`) with a zero double-LLM nesting loop (direct MCP `launch` / `apps` / `windows` / `observe` / `act` / `apply` / `workflow`, with `skyglide` CLI fallback).
  - 1-click install/uninstall via `scripts/install-skill.sh` and Plugin Settings (`skyglide.getSkillStatus` / `installSkill` / `uninstallSkill`).
- **Built-in Zero-Dependency CLI Mode (`daemon/src/cli.rs`)**:
  - `skyglide` symlink or `skyglide-daemon cli <subcommand>` talks directly to the loopback Streamable HTTP MCP server (`status`, `apps`, `windows`, `observe`, `launch`, `act`, `workflow`, `stop`) with JSON / `--compact` output.
- **OpenAI Skydive-Inspired 3-View Minimalist Luxury Plugin UI (`plugin/src/panel.tsx`)**:
  - Replaces the multi-tab developer dashboard with 3 calm, focused views: **Home** (single elevated `Enter SkyGlide Mode` trigger + `⚙️` icon), **Active Mode** (conversational live activity stream + inline amber Risk Approval card + unified Voice 🎙️ & Text ⌨️ bottom composer capsule), and **Settings** (all v0.1–v1.2 controls cleanly organized behind `← Back`).
  - Zero `plugin/orca-plugin.json` manifest changes and 100% 5-language parity (`en`, `zh-CN`, `zh-TW`, `es`, `ru`).
- **v1.2.1 Stability & Polish**:
  - Hardened live panel feedback, overlay sync, and macOS smoke reliability across consecutive tasks.

See [v1.2-universal-skill-and-skydive-ui.md](v1.2-universal-skill-and-skydive-ui.md) for the full v1.2 engineering plan and verification checklist.

---

### v1.3a — OpenAI Skydive-Style Borderless Live Voice Floating Island & Local Continuous VAD (Completed ✅)
- **Borderless Frosted Liquid Glass Live Voice Floating Island (`overlay/Sources/VoicePanel.swift`)**:
  - Replaces the legacy form-based Voice Command window with a `440 × 68 pt` floating Liquid Glass capsule above the Dock (zero title bar, zero dropdowns, zero textarea, zero manual Record/Execute buttons), with a 60 fps audio-reactive Liquid Glass orb, 2-line live rolling subtitle + preset hint, and 3 circular icon controls (🎙️ Mute, ⌨️ 1-line inline keyboard drawer, ✕ Hang Up).
- **Pure-Swift Adaptive Local VAD & Instant Barge-In (`overlay/Sources/VoiceActivityDetector.swift`, `LiveVoiceTransport.swift`)**:
  - Ambient noise-floor calibration, 350 ms pre-roll ring buffer (zero clipped leading syllables), transient click rejection, 600 ms silence auto-endpointing, and sustained barge-in interruption (`POST /stop` + immediate capture of the user's correction).
  - Reuses the user's active voice preset (`Qwen3-ASR 17861`, Apple Silicon Metal Whisper, or Apple `SpeechAnalyzer`) with 0 MB extra disk usage and strict `0.0%` idle CPU / mic teardown when muted or closed.
- **Bi-Directional Daemon & Orca Plugin Live Call Sync (`daemon/`, `plugin/`)**:
  - `POST /voice/state`, `POST /overlay/voice/toggle`, `POST /overlay/voice/close`, `voice_session_state` SSE events, and `GET /status` `voiceSession` mirroring live call status & subtitles into Orca Active Mode with zero `plugin/orca-plugin.json` changes and full 5-language parity.

---

### v1.3b — Cloud Full-Duplex Realtime Voice API Engine (Completed ✅)
- **Rust Daemon Cloud Realtime Engine (`daemon/src/engine/realtime.rs`, `voice_presets.rs`, `config.rs`, `control/mod.rs`)**:
  - Pre-configured presets for **Alibaba DashScope Qwen-Omni Realtime** (`realtime-qwen-omni`), **Google Gemini Live API** (`realtime-gemini-live` with transparent `goAway` session resumption), and **OpenAI Realtime API** (`realtime-openai`).
  - Authenticated loopback WebSocket bridge (`GET /voice/realtime/ws`) with strict `Host`/`Origin` checks, zero secret exposure to Swift, and direct in-process execution of all 7 SkyGlide desktop tools (`launch`, `apps`, `windows`, `observe`, `act`, `workflow`, `stop`) with full safety/approval guardrail enforcement (`allowRisky` stripped).
- **Swift 6 `CloudRealtimeVoiceTransport` (`overlay/Sources/CloudRealtimeVoiceTransport.swift`, `VoicePanel.swift`)**:
  - Plugs directly into the v1.3a Skydive Live Voice Floating Island via `LiveVoiceTransport`, streaming 16 kHz/24 kHz PCM16 mic audio with macOS hardware Voice Processing AEC, playing incoming AI audio smoothly via `AVAudioPlayerNode`, flushing in `< 20 ms` on `audio_clear`/barge-in, and routing inline keyboard input directly through the live Realtime session.
- **Orca Plugin Cloud Realtime Presets UI (`plugin/src/panel.tsx`, `worker.ts`, `i18n.ts`)**:
  - Settings → Voice Models → Cloud tab adds the curated 3-provider Full-Duplex Realtime section with provider-scoped `secrets:own` API keys, AI Voice Reply playback toggle (`realtimeAudioOutput`), collapsible Voice/Model/Endpoint controls, zero `plugin/orca-plugin.json` changes, and full 5-language parity (`en`, `zh-CN`, `zh-TW`, `es`, `ru`).

See [v1.3-live-voice-island-and-realtime-api.md](v1.3-live-voice-island-and-realtime-api.md) for the full v1.3a & v1.3b specifications, wire-protocol mapping, security model, and live verification results.

---

### v1.3.1 — Custom Base URL Normalization & Unified Relay Realtime Support (Completed ✅)
- **Unified Relay & Custom Endpoint Compatibility (`daemon/src/engine/realtime.rs`)**:
  - Automatic HTTP/HTTPS → WS/WSS normalization, `/v1/realtime` path inference, and automatic wire-dialect detection (`DotNotation` vs `HyphenatedRelay`) for custom relays (`gpt-realtime-*` and `gemini-3.8-live` over unified proxies).

---

### v1.3.2 — Cloud Realtime VPIO 3-Channel Audio Fix & Capture Hardening (Completed ✅)
- **Hardware Voice Processing AEC Hardening (`overlay/Sources/CloudRealtimeVoiceTransport.swift`)**:
  - Fixed Apple Silicon VPIO 3-channel all-zero microphone capture bug and hardened audio engine lifecycle teardown across mute/hangup/reconnect transitions.

---

### v1.3.3 — Deep Viewport-Pruned Web AX Traversal & On-Device Apple Vision OCR Fallback (Completed ✅)
- **Deep Web DOM Compression & Viewport Pruning (`daemon/src/platform/mod.rs`, `macos_ax.rs`)**:
  - Transparent wrapper compression up to depth 36 inside `AXWebArea`, `AXWebArea`-first prioritization over browser chrome, off-screen/zero-size geometry pruning, and query-before-truncate filtering.
- **In-Process On-Device Apple Vision OCR (`daemon/native/macos_vision_ocr.m`, `macos_ocr.rs`)**:
  - Zero-download native `VNRecognizeTextRequest` (`zh-Hans`, `zh-Hant`, `en-US`) with per-character `boundingBox(for:)` sub-range coordinate mapping, 1200 ms window cache with mutation invalidation, and automatic OCR fallback on 0-match `query`.

---

### v1.4 — P0 + P1 Full-Screen Multimodal Vision, System Surfaces, Post-Action Delta & Scroll/Hover Awareness (Completed ✅)
- **P0-1 True Multimodal Vision (`daemon/src/engine/som.rs`, `native/macos_vision_ocr.m`, `mcp/`, `cli.rs`, `engine/realtime.rs`)**:
  - Hardware-accelerated macOS ImageIO compact JPEG pipeline (downscales to `<= 1280px` wide with separable 2-pass Triangle anti-aliasing, JPEG quality 75, typically ~45–110 KB vs ~2.18 MB raw PNG) for both `som: true` and `vision: true`.
  - Standard MCP multi-part `[text, image]` content blocks: strips raw base64 out of `content[0].text` and `structuredContent` (keeping text `< 15 KB` with lightweight metadata) and emits `content[1]` as `{ "type": "image", "data": "<b64>", "mimeType": "image/jpeg" }`. CLI adds `--save-image <path>`.
  - Cloud Realtime multimodal vision injection for Gemini Live (`realtimeInput.mediaChunks`) and official OpenAI Realtime (`conversation.item.create` `input_image`), with safe guardrails on `HyphenatedRelay` and updated multimodal system prompts.
- **P0-2 Whole-Screen View & System Surfaces (`daemon/src/platform/macos_ax.rs`, `snapshot.rs`)**:
  - First-class `observe(app="Screen", vision=true|som=true|ocr=true)` (plus Chinese aliases `屏幕`/`全屏`) listing all visible on-screen windows with z-order, bounds, focus, and popup flags.
  - Upgraded `MenuBar` (left `AXMenuBar` + right-side `AXExtrasMenuBar` status tray icons across `ControlCenter`, `SystemUIServer`, and status-bar apps), first-class `ControlCenter` & `NotificationCenter` surfaces, fixed `includeMenus: true` with dedicated menu budget & structured `menus`, non-layer-0 popup/sheet/extension-bubble window discovery, and modal-first ordering in `compactText`.
- **P0-3 Safe Background Window Raise & Automatic `postActionDelta` (`daemon/src/engine/executor.rs`)**:
  - Automatically activates and raises unfocused target windows (`NSRunningApplication` + `AXFrontmost` + `AXRaise`, 80 ms settle; 0 ms overhead when already focused) before `drive` physical pointer actions.
  - Automatic post-action delta check (~160 ms settle, skipped in `preview` mode) returning `titleBefore`/`titleAfter`, `titleChanged`, `modalAppeared`/`modalTitle`, 8×8 tile `pixelChangePct`, `uiChanged`, and self-correction `hint`.
- **P1 Scroll Awareness, Multi-Window Disambiguation & Hover Guidance (`daemon/src/platform/`, `skills/skyglide/`)**:
  - Structured `scrollInfo` (scrollbar values + oversized `AXWebArea` overlay-scrollbar fallback) with 1-line `SCROLL` summary in `compactText`.
  - Deterministic multi-window selection (`windowId` → `window` substring → `isFocused` → largest on-screen) + `otherWindowsCount`, plus lean updated `/skyglide` skill docs.
- **Zero `plugin/orca-plugin.json` manifest changes** and **0 MB extra model downloads**.

See [v1.4-multimodal-vision-and-full-screen-perception.md](v1.4-multimodal-vision-and-full-screen-perception.md) for the full v1.4 specification, wire contracts, and live Apple M4 verification benchmarks.

---

### v1.4.1 — Parent-Death Watchdog, Clean SSE/agy Shutdown & Stale-Port Self-Healing (Completed ✅)
- Hardened daemon and overlay lifecycle shutdown so SSE streams, warm `agy` sessions, and stale loopback PID files clean up automatically when Orca exits or reloads.

---

### v1.4.2 — Acoustic Echo Gate, Adaptive Noise Suppression & Clean Capsule Masking (Completed ✅)
- Added 100 Hz high-pass filtering, adaptive ambient noise floor tracking, speaker echo gating with room reverb tail suppression, and crisp rounded capsule masking on the Floating Island.

---

### v1.4.3 — Natural Double-Talk Voice Barge-In & Pre-Roll Flush (Completed ✅)
- Added a playback-envelope echo model enabling natural voice barge-in during AI speech and clause pauses with 280 ms pre-roll PCM16 flushing and zero self-interruption.

---

### v1.5 — Native Voice-to-Orca-Agent Chat Bridge (`handoff` / `list` / `read`) (Completed ✅)
- **Fast Pilot ↔ Strong Brain Architecture (`daemon/src/engine/orca_bridge.rs`)**:
  - Connects SkyGlide Voice, MCP, HTTP Control API (`GET /agent/list`, `POST /agent/handoff`, `GET /agent/read`), and CLI (`skyglide agents`, `skyglide handoff`, `skyglide agent-read`, `--port`) directly to Orca's official Agent CLI (`orca agent installed|list|launch|send|read`, `orca worktree show|list`).
  - Default `delivery: "new_chat"` opens a focused Agent chat in `--worktree active` with automatic fallback to the newest regular workspace when the active worktree is `botOwned`, plus targeted `active_chat` and fuzzy `session` (`sessionQuery` / `sessionId`) delivery modes.
  - Automatic high-res screen evidence capture (smart frontmost non-Orca window or `"Screen"`), crisp PNG (`<= 1.4 MB`) or `<= 1920 px` JPEG (`q=90`) saved to `~/Library/Caches/orca-skyglide/handoffs/` (auto-pruned to `<= 15` files / `<= 25 MiB`), warm Apple Vision OCR excerpt, and `read_file` prompt guidance.
- **Realtime Voice Tools, Floating Island Feedback & Plugin UI (`realtime.rs`, `overlay/`, `plugin/`)**:
  - Registers `skyglide_agent_handoff`, `skyglide_agent_list`, and `skyglide_agent_read` (10 total tools, strictly flat primitive schemas) across `DotNotation`, `HyphenatedRelay`, and `GeminiLive`.
  - Broadcasts `agent_handoff` SSE events and exposes `lastHandoff` in `GET /status`; Floating Island displays 1-line transfer confirmation (`↗ 已转交 Orca Agent · <target>`) and Plugin Active Mode displays an optional compact Latest Agent Handoff card across all 5 languages (`en`, `zh-CN`, `zh-TW`, `es`, `ru`) with zero `plugin/orca-plugin.json` changes.

See [v1.5-orca-agent-bridge.md](v1.5-orca-agent-bridge.md) for the full v1.5 architecture, CLI/MCP/Realtime contracts, and verification plan.

---

### v1.6 — Bidirectional `/skyglide` Skydive-Edition CUA & Live Realtime Voice Layer Bridge (Completed ✅)
- **Shared Voice Bridge State & 24-Entry Transcript Ring Buffer (`daemon/src/engine/voice_bridge.rs`, `realtime.rs`, `control/mod.rs`)**:
  - Tracks live Floating Island open/phase status, active Cloud Realtime WS session handle (`provider`, `model`, `dialect`, RAII auto-unregister), `Notify`-based readiness waits, and a bounded 24-entry voice transcript ring buffer populated from Cloud Realtime, local VAD, and Agent injections.
  - Exposes `GET /voice/state`, `POST /overlay/voice/open` (idempotent), `POST /voice/start`, `POST /voice/stop`, and `POST /voice/say` with strict microphone-privacy defaults (`autoOpen: false` -> `buffered_only` when offline; optional explicit `fallbackTts` via safe `/usr/bin/say` argv).
- **3-Dialect Live Realtime Injection & Turn-Collision Queuing (`daemon/src/engine/realtime.rs`)**:
  - Injects Agent context (`speak: false`) and spoken announcements (`speak: true`) across `DotNotation` (`conversation.item.create` + `response.create`), `HyphenatedRelay` (`conversation-item-create` + safe non-Gemini `response-create`), and `GeminiLive` (`clientContent` with `turnComplete`), queuing cleanly behind `response_in_progress` (4 s safety flush) while pushing `< 5 ms` `agent_voice_say` subtitle updates to the Floating Island.
- **Full MCP / CLI / Swift 6 Overlay / `/skyglide` Skill Parity & Bidirectional Loop Closure**:
  - Adds MCP `voice_status`, `voice_start`, `voice_stop`, `voice_say`, CLI `apply`, `task`, `voice-status`, `voice-start`, `voice-stop`, `voice-say`, Swift 6 idempotent `voice_open`/`voice_panel_open` + `agent_voice_say` pill subtitle updates, upgraded Skydive CUA + Live Voice `/skyglide` skill docs, and a closing `voice-say` loop tip in `orca_bridge.rs`, with **zero** `plugin/orca-plugin.json` changes and **0 MB** extra model downloads.

See [v1.6-cua-realtime-voice-bridge.md](v1.6-cua-realtime-voice-bridge.md) for the full v1.6 architecture, 3-dialect wire contracts, privacy rules, and verification plan.

---

### v1.7 — Low-Turn Ultra-Fast Skydive CUA (Beating `cua-driver` End-to-End Speed) (Completed ✅)
- **Browser URL Auto-Extraction & Direct `launch(url)` (`daemon/src/platform/mod.rs`, `macos_ax.rs`, `engine/snapshot.rs`, `executor.rs`)**:
  - Automatically extracts the active browser tab `url` (`AXURL` `CFURLRef` / `AXDocument` + in-memory address-bar fallback) in `< 1 ms` during `observe` without an extra AX crawl, surfacing `url` on `WindowInfo` / `ObserveResult` and `URL "..."` in the `compactText` header line.
  - Adds scheme-validated `url` parameter to `op: "launch"` and CLI `skyglide launch <app> --url <url>` via safe `/usr/bin/open -a <app> <url>` argv, returning `window` + `afterObservation` in a single call.
- **Built-in `observeAfter` & Single End-of-Batch Settle (`daemon/src/engine/executor.rs`, `workflow.rs`)**:
  - Attaches compact `window` + `afterObservation` (`default: true` when `mode != "preview"`, `observeMaxNodes: 40`, `observeDiff: true`; opt-out via `observeAfter: false` / `--no-observe`) directly on `act`, `apply`, `launch`, and `workflow` results, eliminating redundant follow-up `observe` / `windows` turns.
- **`observe(since: "latest" | "<frame>")` Diff Mode & Frame-Bound `#N` Handles (`daemon/src/engine/frame_cache.rs`, `dsl.rs`, `executor.rs`)**:
  - Adds 16-frame LRU `FrameCache`, `NO_CHANGE` / incremental `+ #new_idx` / `-` diffing (with `> 65%` / unrelated-page full-snapshot fallback), and exact `frame:<id>:#N` & bare `#N` targeting (with SoM-recency preservation and expired-frame re-observe hints).
- **Rich Single-Turn DSL Verbs (`launch`, `open_url`, `wait_for`) & Anti-Chatter Instructions (`dsl.rs`, `mcp/`, `cli.rs`, `skills/skyglide/`)**:
  - Enables complete multi-step browser/desktop flows in ONE `act` call (`open_url` + `launch` target-switching + `wait_for` lightweight AX/title/URL/OCR polling), tightens unfiltered web AX observe to **~55 ms** (`since="latest"` **~35 ms / 185 chars** on live Chrome), updates MCP `instructions` / schema / CLI flags, and ships a lean 52-line `/skyglide` `SKILL.md` with **zero** `plugin/orca-plugin.json` changes and **0 MB** extra downloads.

See [v1.7-low-turn-cua-speed.md](v1.7-low-turn-cua-speed.md) for the live bottleneck diagnosis, all 5 turn-compression primitives, and real macOS Chrome benchmark results on isolated port `17429`.

---

### v1.8 — Dual-Track Architecture: True Non-Interfering Background Multi-Lane Agent CUA + Active Foreground Orchestrator (Completed ✅)
- **Dual-Track Mode Defaults (`daemon/src/config.rs`, `mcp/`, `cli.rs`, `realtime.rs`, `orca_bridge.rs`)**:
  - Introduces `agentDefaultMode = "background"` for MCP & CLI calls when `mode` is omitted, while Active Foreground Skydive Mode (Live Voice Floating Island, Realtime desktop tools, Sidebar Quick Run) stays in `defaultMode = "drive"` with the Frosted Liquid Glass Virtual Pointer & live HUD.
  - Updates `orca_bridge.rs` (`compose_handoff_prompt()`) to auto-assign unique `handoff-<id>` background lanes with dedicated Chrome `newWindow: true` guidance, plus updated Realtime prompt, MCP `instructions`, `skills/skyglide/SKILL.md` (50 lines), and `skills/skyglide/REFERENCE.md`.
- **Native macOS Non-Interfering Background Launch & Strict No-Foreground Input Ladder (`daemon/native/macos_bg_launch.m`, `daemon/build.rs`, `platform/macos_ax.rs`, `executor.rs`)**:
  - Adds native `skyglide_launch_background` (`NSWorkspaceOpenConfiguration(activates=NO)` + 4-checkpoint `FocusRestoreGuard`) and `skyglide_frontmost_pid`, plus Chromium `--new-window` dedicated background window binding (`newWindow: true`, `dedicatedWindow: true`).
  - Delivers background actions via Tier 1 `AXPress` (with 1–4 hop `AXParent` ancestor walk), Tier 2 `AXUIElementCopyElementAtPosition` PID-verified hit-test, and Tier 3 PID-targeted `CGEventPostToPid` clicks/keys/scrolls — zero physical cursor warp, zero foreground overlay pointer/HUD, zero `yielded_to_human` conflicts, and structured `background_unavailable` (`backgroundUnavailable: true` + `hint`) refusals for focus-stealing shortcuts (`cmd+l`, `cmd+shift+g`, `cmd+tab`, `cmd+space`).
- **Multi-Lane Session Isolation & Per-Window Concurrency (`daemon/src/engine/session.rs`, `frame_cache.rs`, `control/mod.rs`)**:
  - Expands `FrameCache` to **64** frames keyed by `(session, pid, window_id)` for independent per-session `since: "latest"` baselines.
  - Adds `LaneManager` with per-`(pid, window_id)` async locks (true parallel execution across distinct windows; clean serialization on identical windows), dedicated foreground `drive` lock, live lane visibility (`op: "lanes"`, `GET /lanes`, `skyglide lanes`, `activeBackgroundLanes` in `GET /status`), and scoped `stop({ session })` / `stop({ all: true })` with **zero** `plugin/orca-plugin.json` changes and **0 MB** extra downloads.

See [v1.8-background-multilane-cua.md](v1.8-background-multilane-cua.md) for the full v1.8 Dual-Track specification, Strict No-Foreground Contract, and live macOS multi-lane background proof on isolated port `17429`.

---

### v1.9 — Skydive-Grade Full Visual Overhaul & Voice-First Entry (In Progress)
- **Unified Skydive Aurora Liquid Glass Design System (`overlay/Sources/SkydiveTheme.swift`)**:
  - Centralizes multi-stop aurora gradient tokens (`acting`, `observing`, `approval`, `success`, `stopped`, `scroll`, `fill`), anti-aliased rounded/pill `NSVisualEffectView` masks, display coordinate helpers, curved Bézier trajectory math, and window-glow state mapping.
- **OpenAI Skydive-Grade Active Window Glow Border (`overlay/Sources/WindowGlowOverlay.swift`, `daemon/`)**:
  - Dedicated click-through, non-activating 3-layer optical bezel around the exact foreground target window (soft feathered outer atmospheric bloom + animated rotating conic aurora stroke + razor-sharp inner specular hairline + top-edge frosted status micro-pill) with spring frame interpolation, state transitions (`observing` → `acting` → `approval` → `success` → `stopped`), and `0.0%` idle CPU teardown.
  - Hardens the v1.8 Dual-Track No-Foreground Contract by ensuring `background` calls (`observe`, `act`, `apply`, `task`, `workflow`) emit zero glow borders, zero pointers, and zero HUD spam, and adds `mode: "glow" | "pointer" | "tour"` support to `POST /overlay/test`.
- **Optical Liquid Glass Pointer & Cohesive Floating Islands (`PointerOverlayWindow.swift`, `VoicePanel.swift`, `StatusHudPanel.swift`, `ApprovalHudPanel.swift`)**:
  - Upgrades the cursor with an iridescent rim, indigo-tinted contact shadow, glowing apex hotspot dot at `(0, 0)`, deterministic curved quadratic Bézier arc trajectories, velocity banking, tapered aurora comet trail, spring click dip, refractive dual-wave ripples, and SF-symbol masked trailing action capsule.
  - Harmonizes the Live Voice Floating Island (shimmering conic aurora voice orb), Status HUD pill, and amber-gold Risk Approval sheet with anti-aliased `maskImage` and `invalidateShadow()` so zero corner halos appear over bright surfaces.
- **Voice-First Entry & Orca Plugin Visual Upgrade (`plugin/`)**:
  - Entering SkyGlide Mode defaults directly into Live Voice Mode via idempotent `POST /overlay/voice/open` (and cleanly closes via `POST /overlay/voice/close` on exit) while never opening the mic on startup or reload.
  - Upgrades `hero-emblem.png` and `home` / `active` / `settings` layouts with 100% 5-locale parity (`en`, `zh-CN`, `zh-TW`, `es`, `ru`), `0 MB` extra downloads, and **zero** `plugin/orca-plugin.json` changes.

See [v1.9-skydive-aesthetics-and-voice-first.md](v1.9-skydive-aesthetics-and-voice-first.md) for the full v1.9 design system, optical architecture, and verification plan.

---

### v1.9.1 — Minimalist Settings Redesign & Latest Live / Realtime Model Quick-Select Chips (Completed Locally ✅)
- Replaces the stacked 3-card Cloud Realtime wall with a calm 3-tab Settings layout (`Voice` / `Engine` / `System`), single focused Live provider card, zero loud promo badges, and collapsed progressive disclosures (`Advanced · {host} · {voice}`, `Cloud STT`, `Custom Planner API`, `Control & Safety`, `Diagnostics & Maintenance`).
- Upgrades quick-select chips to the latest OpenAI (`gpt-realtime-2.1`, `gpt-live-1.1`, `gpt-realtime-2`, `gpt-realtime-mini`, `gpt-live-1`), Gemini Live (`gemini-3.8-live`, `gemini-3.8-live-extended-thinking`, `gemini-live-duplex-1`, `gemini-live-1`, `models/gemini-2.5-flash-native-audio-preview-12-2025` displayed as `gemini-2.5-flash-native`), and Qwen-Omni (`qwen3-omni-flash-realtime`, `qwen-omni-turbo-realtime`, `qwen2.5-omni-7b`) models with 1-tap switching on the active provider.
- Zero `plugin/orca-plugin.json` changes, `0 MB` extra downloads, and 100% 5-locale parity (`en`, `zh-CN`, `zh-TW`, `es`, `ru`). See [v1.9.1-minimal-settings-and-live-presets.md](v1.9.1-minimal-settings-and-live-presets.md).

---

### v1.9.2 — Native OpenAI GPT-Live Sessions Protocol (`gpt-live-*` on `/v1/live/sessions`) (Completed Locally ✅)
- Adds `WireDialect::OpenAiLiveSessions` (`"openai_live_sessions"`) with automatic `/v1/live/sessions` URL derivation for `gpt-live-1.1`, `gpt-live-1`, and `openai/gpt-live-*` on both `api.openai.com` and `api.cheaperinference.com`, while preserving `/v1/realtime` (`DotNotation` / `HyphenatedRelay`), native `GeminiLive`, and `Qwen-Omni`.
- Implements full `session.start` → `session.started` → `session.input_audio.append` / `session.output_audio.delta` / `session.*_transcript.*` / `session.delegation.created` (`session.thinking.append` + non-blocking SkyGlide observe/task/Orca Agent handoff/read + `session.commentary.append`) / `session.close` lifecycle, plus v1.6 `POST /voice/say` commentary injection and first-seen unrecognized upstream event telemetry across all 4 dialects.
- Hardens Swift 6 Floating Island upstream error visibility so fatal model/handshake errors never stay blank or revert to `"正在聆听中..."`, with zero `plugin/orca-plugin.json` changes and `0 MB` extra downloads. See [v1.9.2-openai-live-sessions.md](v1.9.2-openai-live-sessions.md).

---

### v1.9.3 — `gpt-live-1.1` Phantom Barge-In Fix & Continuous 24 kHz Full-Duplex Audio Clock (Completed Locally ✅)
- Emits `continuousAudio: true` in `session_ready` for `WireDialect::OpenAiLiveSessions` (`false` for turn-based dialects), keeps `barge_in` strictly local/delegation-safe (never sending `response.cancel` or `session.close` upstream), and logs first-audible output frame + session-close silent/audible frame telemetry in `daemon/src/engine/realtime.rs`.
- Fixes the `echoEnv=0.0000` phantom barge-in loop in `CloudRealtimeVoiceTransport.swift` and `RealtimeAudioGate.swift` via audible-only server speech detection (`rms >= 0.0035 || peak >= 120`, `220 ms` inter-syllable hold), double defense-in-depth barge-in guards, and continuous 1.0× digital-zero silence clock preservation for `gpt-live-*` while preserving 100% of v1.4.3 turn-based behavior.
- Ensures `VoicePanel.swift` smoothly transitions genuine barge-in flashes back into active `listening` state, with zero `plugin/orca-plugin.json` changes and `0 MB` extra downloads. See [v1.9.2-openai-live-sessions.md](v1.9.2-openai-live-sessions.md).
