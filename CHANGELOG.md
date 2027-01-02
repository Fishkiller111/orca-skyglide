# Changelog

All notable changes to **Orca SkyGlide (`orca-skyglide`)** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/).

---

## [0.9.3] — Unreleased · build 94

- [Source preview and upgrade notes](docs/releases/0.9.3.md). The shared macOS service now rejects focused targets, moved buttons, lost press actions, ambiguous labels and stale frame reuse. Cold client attachment skips account discovery. Explicit interactive drive remains available.
- [源码预览与升级说明](docs/releases/0.9.3.md#简体中文)。共享后台服务拒绝前台目标、位置变化、按压能力丢失、同名歧义和旧帧复用。面板冷连接不再主动发现账号，保留明确选择的前台操作。
- Synthetic desktop checks passed. Real desktop and host acceptance remains open. 已通过合成桌面测试，真机与宿主验收尚未完成，当前下载仍为 0.9.2。

## [0.9.2] — 2026-12-30

- SkyGlide.app build 93 keeps its child alive across Finder-style stdin EOF, checks its identity and reconnects stop/approval controls after restart. The standalone MCP endpoint is `http://127.0.0.1:17441/mcp`. The plugin retains port 17420.
- Bundled CLI and skills work without an Orca cache or account discovery. Added the Doubao Work skill, read-only Python observation helper, optional Swift Vision OCR and `--doubao` installer.
- 独立版修复启动即退出和软链接误连插件的问题。安装后请将独立版 MCP 改为 17441，保留插件原端口。豆包技能和两个助手随 App 提供。

## [0.9.1] — 2026-12-25

Core architecture performance, execution evidence reliability, and Chinese browser workflow fixes across `skyglide-daemon`, `SkyGlide Overlay.app`, `SkyGlide.app` (build 92), and the Orca plugin (`v0.9.1`).

### Fixed & Improved
- **Evidence-Separated Task Status & Failure Reason Retention (`daemon/src/engine/evidence.rs`, `executor.rs`, `control/mod.rs`)**:
  - Decouples LLM completion markers from verified UI execution evidence (`verified`, `executed`, `filled`, `unverified`, `failed`); zero-hit plans and unconfirmed `until` goals no longer return false successes.
  - Preserves explicit `reason` strings across run history, workflow history, standalone client, overlay, and plugin panel.
- **Fresh AX Re-Reads, Exact Browser Window Matching & Bounded Readback (`daemon/src/platform/macos_ax.rs`, `frame_cache.rs`, `executor.rs`)**:
  - Invalidates stale frame/vision/text caches on refresh, wait, and mutating steps, and resolves browser windows strictly by system window number (`AXWindowNumber` / `_AXUIElementGetWindow`) without cross-window fallback on identical titles/bounds.
  - Adds bounded post-fill AX readback verification so slow Chrome accessibility updates are re-read rather than blindly re-typed.
- **Session-Scoped Planner Reuse & Timing Breakdown (`daemon/src/engine/planner.rs`, `realtime.rs`)**:
  - Reuses warm planner sessions per session with single-retry reconnect only before the first dispatched action (never auto-replaying already-executed batches).
  - Records `queueMs`, `startupMs`, `inferenceMs`, `modelFirstChunkMs`, `verificationMs`, and `voiceQueueMs` telemetry, and enforces turn deadlines plus scoped stop/disconnect cleanup.
- **Chinese Quick Paths, Readiness Detection & Douyin Comment Box Grounding (`daemon/src/engine/executor.rs`, `dsl.rs`)**:
  - Supports natural Chinese phrasing (possessives, particles, polite prefixes) for local management/first-video/comment quick paths with post-action readiness polling.
  - Tightens Douyin video comment box targeting (process, window, exact URL, active comment tab, unique adjacent empty field, draft continuation, and explicit-submit approval/dedup guards; rejects search/danmaku/reply boxes and unverified edits).
- **Unified `0.9.1` (build 92) Version & Identity Enforcement (`app/`, `overlay/`, `plugin/`, `scripts/install-local.sh`)**:
  - Aligned `daemon/Cargo.toml`, `app/Info.plist`, `overlay/Info.plist`, `plugin/package.json`, `plugin/orca-plugin.json`, and `plugin/src/bootstrap.ts` (`EXPECTED_BUNDLE_VERSION = '0.9.1'`).
  - Verified daemon identity (`service`, `version`, `pid`) and overlay bundle version on startup; added atomic local staging via `scripts/install-local.sh`.

---

## [0.9.0] — 2026-12-24

- Added native standalone macOS client (`SkyGlide.app`, build 91) independent of Orca (`standalone-v0.9.0`).
- Improved echo-gate protection on Bluetooth audio devices (380 ms post-playback guard and extra confirmation frames), expanded Chinese screen-observation phrasing, and retained failure reasons across run/workflow history and Antigravity CLI session restarts.

---

## [0.9.0-beta.1] — 2026-12-20

Public **0.9 Beta** release consolidating every capability shipped across the internal `v1.0`–`v1.9.3` engineering series into a cohesive, privacy-audited macOS Apple Silicon release.

### Highlights
- **Dual-Track Multi-Lane Background CUA**:
  - Background track (`mode: "background"`, default for `/skyglide` MCP & CLI) runs parallel isolated sessions across independent windows using `NSWorkspace(activates=NO)`, 4-checkpoint `FocusRestoreGuard`, `AXPress`, and PID-targeted `CGEventPostToPid` — **zero focus stealing, zero cursor warp, zero HUD/glow spam** (`1.89×` 2-lane parallel speedup measured on Apple M4).
  - 64-frame `(session, pid, windowId)` `FrameCache`, per-window `LaneManager` locks, live `lanes` visibility, and scoped `stop({ session })` / `stop({ all: true })`.
- **Skydive Aurora Liquid Glass Visual Overhaul & Voice-First Entry**:
  - Unified `SkydiveTheme.swift` design system, 3-layer flowing conic aurora window glow border (`WindowGlowOverlay.swift`), sculpted optical Liquid Glass virtual pointer with curved Bézier comet trail and refractive dual-wave click ripples, and harmonized floating islands at `0.0%` idle CPU.
  - Voice-first `Enter SkyGlide Mode` flow (lazy mic activation only after explicit user action) and calm 3-tab minimalist Settings (`Voice` / `Engine` / `System`) with latest Live model quick-select chips.
- **4-Dialect Full-Duplex Live Voice & Local Offline Models**:
  - Cloud Live Voice bridge supporting **OpenAI GPT-Live Sessions** (`/v1/live/sessions`, `gpt-live-1.1` / `gpt-live-1`), **OpenAI Realtime** (`gpt-realtime-2.1` / relays), **Google Gemini Live** (`gemini-3.8-live` / `gemini-live-duplex-1`), and **Alibaba Qwen-Omni** (`qwen3-omni-flash-realtime`), plus `voice_say` bidirectional agent speech return loop.
  - Fixed phantom barge-in on continuous 24 kHz `gpt-live-*` streams via audible-only server speech detection while preserving 1.0× digital-zero frame pacing.
  - Local offline presets: auto-discovered `Qwen3-ASR-0.6B` (MLX), native Apple Metal Whisper (`whisper-rs`, **57 ms** warm on M4, pinned SHA-256), and Apple `SpeechAnalyzer`.
- **Low-Turn Speed Primitives & Multimodal Perception**:
  - `< 1 ms` browser `url` auto-extraction, `launch(url)`, built-in `observeAfter`, `observe(since: "latest")` incremental diff (**35 ms / 185 chars, -90.6%**), frame-bound `#N` handles, and single-turn `open_url` / `wait_for` DSL verbs (**8 turns → 2–3 turns**).
  - Compact ImageIO JPEG multimodal vision (`[text, image]` MCP blocks), whole-screen `"Screen"` / `MenuBar` / `ControlCenter` / `NotificationCenter` surfaces, and in-process on-device Apple Vision OCR.
- **Native Voice-to-Orca-Agent Bridge & Universal `/skyglide` Skill**:
  - `agent_handoff` / `agent_list` / `agent_read` escalating complex work with high-res screenshots and OCR excerpts directly into Orca Agent chats, plus the zero-double-LLM `/skyglide` skill and built-in `skyglide` CLI mode.
- **Release, CI & Documentation**:
  - Unified `0.9.0-beta.1` versioning across daemon, Swift 6 overlay, plugin manifest, bootstrap defaults, and GitHub Actions Pre-Release workflow (`prerelease: true` on tags containing `-`).
  - Reproducible Swift CoreGraphics showcase asset generator (`scripts/generate-showcase-assets.swift`), animated hero banner (`docs/assets/banner.gif`), 4 retina showcase PNGs, and flagship bilingual `README.md` / `README.zh-CN.md`.
  - Complete PII & secret audit across the tracked tree prior to public release.

---

## [1.0.0] — 2026-12-17

### Added
- **Automated First-Enable Binary Bootstrap (`plugin/src/bootstrap.ts`, `worker.ts`, `panel.tsx`)**:
  - Automatic download and installation of prebuilt macOS Apple Silicon bundles (`skyglide-macos-arm64-v1.0.0.tar.gz` + `SHA256SUMS.txt`) into `~/Library/Caches/orca-skyglide/bin/` with zero local Rust/Swift toolchain setup.
  - Hardened security pipeline: strict HTTPS release URL validation (loopback HTTP allowed only in local tests), mandatory pre-extraction SHA-256 digest check, `tar` path traversal & escaping symlink rejection, `codesign --verify --strict`, atomic swap with rollback, and `bundle-version.json` version stamp.
  - New `autoDownloadBinaries` plugin setting (default `true`), `skyglide.retryBootstrap` panel handler, uncluttered progress/error banner in `panel.tsx`, and 100% 5-language parity (`en`, `zh-CN`, `zh-TW`, `es`, `ru`; 203 keys × 5 locales).
  - Comprehensive bootstrap unit & integration test suite (`plugin/test/bootstrap.test.ts`).
- **Reproducible Packaging & GitHub Actions CI/Release Pipelines**:
  - `scripts/package-release.sh` & `make package-release` producing signed `skyglide-macos-arm64-v<version>.tar.gz`, `SHA256SUMS.txt`, and `release-manifest.json`.
  - `.github/workflows/ci.yml` (`macos-15` Rust fmt/clippy/test, Swift 6 overlay build/codesign, Node 22 manifest + i18n + bootstrap verification via `scripts/ci-check-plugin.mjs`).
  - `.github/workflows/release.yml` supporting optional Apple Developer ID signing and `xcrun notarytool` notarization with graceful strict ad-hoc signing fallback.
- **Orca Plugin Directory Metadata & Showcase Assets**:
  - Aligned `daemon/Cargo.toml`, `overlay/Info.plist`, `plugin/package.json`, and `plugin/orca-plugin.json` at `1.0.0`.
  - Added `1600×1000` dark-mode cover (`plugin/assets/cover.png`) and showcase screenshots (`screenshot-overview.png`, `screenshot-benchmarks.png`) plus `docs/catalog-entry.json` template.
- **Bilingual Open-Source Documentation Suite**:
  - Flagship `README.md` and `README.zh-CN.md`, `docs/guide.md`, `docs/troubleshooting.md`, `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `docs/plans/v1.0-release-bootstrap-and-oss-launch.md`, and refreshed Apple M4 benchmarks (`bench/results/v1.0-latest.{json,md}`).

---

## [0.3.0] — 2026-12-17

### Added
- **Pure-Rust Set-of-Mark (SoM) & 8×8 Incremental Tile Diff (`daemon/src/engine/som.rs`)**:
  - 6–8 ms pure-Rust 1080p `#N` target tagging, 10×10 normalized coordinate grid on sparse/canvas surfaces, `click #N` / `move #N` / `hover #N` DSL support, and 8×8 Blake3 tile diffing.
- **Interactive Frosted Glass Risk Approval HUD (`overlay/Sources/ApprovalHudPanel.swift`, `daemon/src/engine/safety.rs`)**:
  - SSE subscriber-aware approval broker (`POST /approval/respond`, `GET /status` `pendingApproval`) with fail-closed fallback, amber-rimmed Liquid Glass floating sheet (`Return` Allow Once / `Esc` Deny), and inline Orca sidebar approval card.
- **Cross-Window Multi-App Workflow Engine (`op: "workflow"`, `daemon/src/engine/workflow.rs`)**:
  - Single-MCP-call macro chaining `observe`, `apply`, `act`, `task`, and `watch` with variable extraction (`tree_regex`, `table_cell`, `field_value`, `frame`), `{{varName}}` interpolation, and assertions.
- **Public Reproducible Benchmark Suite (`bench/run_bench.mjs`, `make bench`)**.

---

## [0.2.0] — 2026-12-17

### Added
- **Thin Native Swift 6 Frosted Liquid Glass Overlay & Voice Shell (`overlay/`)**:
  - 120Hz critically-damped spring frosted virtual pointer, click ripples, target highlight, floating top HUD pill, and global double-`Esc` emergency stop.
  - Dual-engine offline Voice Command panel supporting **Apple on-device `SpeechAnalyzer`** and **OpenAI-compatible ASR (`Qwen3-ASR-0.6B` / Whisper)** via authenticated `/voice/transcribe` and `/voice/dispatch`.
- **Chromium / Electron `AXManualAccessibility` Auto-Unlock** in `daemon/src/platform/macos_ax.rs`.
- **Orca Plugin v0.2 Controls**: `skyglide.toggleOverlay`, `skyglide.openVoice`, Live Quick Run box, and Planner Voice & ASR settings card.

---

## [0.1.0] — 2026-12-16

### Added
- Clean-room Rust macOS daemon (`skyglide-daemon`) with direct `AXUIElement`, `AXObserver`, and `CGEvent` FFI, Blake3 frame hashing, and Streamable HTTP MCP (`http://127.0.0.1:17420/mcp`).
- Three-layer execution engine: Layer 0 declarative batch `apply` & shortcuts, Layer 1 pipelined streaming DSL planner with zero-API-key Orca CLI account support (`agy` warm session, `claude`, `codex`, `gemini`) + BYOK SSE, and Layer 2 automatic window vision fallback.
- Orca `manifestVersion: 2` (`trusted-worker`) plugin with OS Keychain secret storage (`secrets:own`), live action stream, latency telemetry table, and 5-language UI (`en`, `zh-CN`, `zh-TW`, `es`, `ru`).
