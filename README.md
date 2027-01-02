<p align="center">
  <img src="docs/assets/banner.gif" alt="Orca SkyGlide v0.9 Beta — Native macOS Computer-Use, Full-Duplex Live Voice & Dual-Track Background Multi-Lane CUA" width="100%" />
</p>

<p align="center">
  <strong>English</strong> &nbsp;·&nbsp; <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <a href="https://github.com/Fishkiller111/orca-skyglide/releases">
    <img src="https://img.shields.io/github/v/release/Fishkiller111/orca-skyglide?include_prereleases&style=flat-square&color=38BDF8&label=Release" alt="Release" />
  </a>
  <a href="https://github.com/Fishkiller111/orca-skyglide/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/Fishkiller111/orca-skyglide/ci.yml?branch=main&style=flat-square&label=CI%20(macOS)" alt="CI (macOS)" />
  </a>
  <img src="https://img.shields.io/badge/macOS-Apple%20Silicon%20%C2%B7%20Rust%20%2B%20Swift%206-818CF8?style=flat-square" alt="macOS Apple Silicon Rust + Swift 6" />
  <img src="https://img.shields.io/badge/Architecture-Dual--Track%20Multi--Lane%20%C2%B7%20Voice--First-34D399?style=flat-square" alt="Dual-Track Multi-Lane Voice-First" />
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-A855F7?style=flat-square" alt="MIT License" />
  </a>
</p>

<h1 align="center">Orca SkyGlide</h1>

<p align="center">
  A clean-room, native macOS Computer-Use engine built for <strong>Orca</strong> — combining a sub-60&nbsp;ms Rust <code>AXObserver</code> daemon, dual-track non-interfering multi-lane automation, Skydive Aurora Liquid Glass window glow &amp; optical pointer, and full-duplex Live Voice across 4 cloud dialects plus local offline models.
</p>

<p align="center">
  <sub>Inspired by the clean-room ergonomics of OpenAI Skydive / <code>dsh-skydive</code>. 100% original Rust, Swift 6, and TypeScript implementation — MIT licensed.</sub>
</p>

> [!NOTE]
> **[0.9.3 · build 94 source preview](docs/releases/0.9.3.md)** covers shared service setup, five background click fixes and rollback. No 0.9.3 download is available yet. Live desktop and host checks remain open. Downloads and historical benchmarks below refer to earlier versions.
>
> **0.9.2 · build 93**　SkyGlide.app now ships with its own engine, universal skill and Doubao Work skill. Keep the app running to use it without installing or starting Orca.

---

## Visual Showcase

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/showcase-aurora-glow.png" alt="Active Skydive Mode — Aurora Window Glow & Optical Liquid Glass Pointer" width="100%" />
      <p><strong>Active Skydive Mode · Aurora Glow &amp; Optical Pointer</strong><br /><sub>3-layer flowing conic bezel around the active target window, curved Bézier comet trail, refractive dual-wave click ripples, non-overlapping action capsule, Status HUD (<code>Esc×2</code>), and borderless <code>440×68pt</code> Live Voice Floating Island.</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/showcase-dual-track.png" alt="Dual-Track Multi-Lane CUA & Bidirectional Voice Loop" width="100%" />
      <p><strong>Dual-Track Multi-Lane CUA &amp; Voice ↔ Agent Loop</strong><br /><sub>Active Foreground Track (<code>drive</code>) hosts voice &amp; visual polish; Background Multi-Lane Track (<code>background</code> default for <code>/skyglide</code>) runs parallel isolated sessions via <code>NSWorkspace(activates=NO)</code> + <code>CGEventPostToPid</code> with zero focus stealing.</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/showcase-panel-settings.png" alt="Voice-First Panel & Minimalist 3-Tab Settings" width="100%" />
      <p><strong>Voice-First Panel &amp; Minimalist 3-Tab Settings</strong><br /><sub>Calm progressive disclosure with a single focused Cloud Realtime card, latest Live model quick-select chips, collapsed <code>Advanced</code> drawer, OS Keychain isolation, and local offline Qwen3-ASR / Apple Metal Whisper presets.</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/showcase-benchmarks.png" alt="Apple M4 Verified Performance & Low-Turn Speed" width="100%" />
      <p><strong>Apple M4 Verified Performance &amp; Low-Turn Speed</strong><br /><sub>55&nbsp;ms unfiltered Chrome AX observe, 35&nbsp;ms / 185-char incremental diff (<code>-90.6%</code>), <code>1.89×</code> 2-lane parallel speedup with zero focus steals, <code>4.51×</code> Layer&nbsp;0 batch <code>apply</code>, 57&nbsp;ms warm Metal Whisper, and <code>0.0%</code> idle overlay CPU.</sub></p>
    </td>
  </tr>
</table>

---

## Why Orca SkyGlide?

| Dimension | Screenshot-Only CUA | Single-Mode AX Drivers | **Orca SkyGlide (`v0.9 Beta`)** |
| --- | --- | --- | --- |
| **Perception Speed** | 500–2,000&nbsp;ms per screenshot | ~150–400&nbsp;ms AX crawl | **`55 ms`** AX + auto URL · **`35 ms`** diff (`-90.6%`) |
| **LLM Turn Count** | 6–12 turns per simple flow | 4–8 turns (separate calls) | **2–3 turns** (`observeAfter` + batch `apply` + `open_url`) |
| **Concurrency** | Locks entire display | Single global cursor lock | **Parallel Multi-Lane** (`1.89×` 2-lane · **0 focus steals**) |
| **Voice Interaction** | None / external dictation | Push-to-talk wrapper | **4-Dialect Full-Duplex Live Voice** + local offline ASR |
| **Visual Feedback** | Blind / harsh debug box | Static highlight or none | **Skydive Aurora Liquid Glass** bezel + 120&nbsp;Hz spring pointer |
| **Privacy & Safety** | Cloud uploads every frame | Often broad focus hijacking | **Local-first**, `AXSecureTextField` block, **fail-closed HUD**, `Esc×2` |

---

## Dual-Track Architecture & Bidirectional Voice ↔ Agent Loop

SkyGlide separates **human-facing foreground orchestration** from **autonomous background execution**, connected by a bidirectional speech-and-evidence loop:

- **Active Foreground Track (`mode: "drive"`)** — Activated explicitly when you enter **SkyGlide Mode** from the Orca sidebar or Live Voice Floating Island. Renders the 3-layer aurora window glow border, optical Liquid Glass virtual pointer, and amber Risk Approval HUD. Complex tasks hand off cleanly to Orca agents via `skyglide_agent_handoff` with a high-res screenshot and warm Apple Vision OCR excerpt.
- **Background track** (default for agent CLI and MCP) isolates sessions and locks each target window. Shared frame clicks require a verified background target, unchanged button and known foreground window. Stop on refusal or takeover.
- **Bidirectional Return Loop (`voice_say`)** — When a background agent finishes, `voice_say` (`POST /voice/say`) injects the summary straight back into the live Realtime session (turn-collision queued across all 4 dialects) and updates the Floating Island subtitle in `< 5 ms`. When voice is closed, announcements safely buffer without touching the microphone.

### Supported Live / Realtime & Local Offline Voice Backends

| Tier | Provider / Engine | Protocol / Transport | Highlights & Quick-Select Models |
| --- | --- | --- | --- |
| **Cloud Live** | **OpenAI GPT-Live Sessions** | `wss://.../v1/live/sessions` (`openai_live_sessions`) | `gpt-live-1.1`, `gpt-live-1` · Continuous 24&nbsp;kHz full-duplex clock & echo-gated barge-in |
| **Cloud Live** | **OpenAI Realtime** | `wss://.../v1/realtime` (`dot` / `hyphenated_relay`) | `gpt-realtime-2.1`, `gpt-realtime-2`, `gpt-realtime-mini` · Official & unified relays |
| **Cloud Live** | **Google Gemini Live** | `BidiGenerateContent` (`gemini_live`) | `gemini-3.8-live`, `gemini-live-duplex-1`, `gemini-2.5-flash-native` · Session resumption |
| **Cloud Live** | **Alibaba Qwen-Omni** | DashScope Realtime (`qwen_omni`) | `qwen3-omni-flash-realtime`, `qwen-omni-turbo-realtime`, `qwen2.5-omni-7b` |
| **Local Offline** | **Qwen3-ASR 0.6B (MLX)** | Loopback auto-discovery (`127.0.0.1:17861/8000/8178`) | Zero cloud keys · Auto-detected when running locally via `mlx_audio.server` |
| **Local Offline** | **Apple Metal Whisper** | In-process `whisper-rs` + Metal (`local-whisper`) | **57&nbsp;ms warm** on M4 · HTTPS download with pinned SHA-256 verification |
| **Local Offline** | **Apple `SpeechAnalyzer`** | Native macOS 15+ on-device | Zero downloads · Instant fallback when offline |

---

## Universal `/skyglide` Skill & MCP / CLI Quick Reference

Works natively inside **Orca**, **Antigravity**, **Claude Code**, **Codex**, and **Gemini CLI** via Streamable HTTP MCP (standalone port `17441`, plugin port `17420`) or the built-in zero-dependency `skyglide` CLI.

| MCP `op` | CLI Equivalent | Default Mode | Purpose |
| --- | --- | --- | --- |
| `observe` | `skyglide observe <app> [--since latest]` | `background` | Pruned AX tree, auto browser `url`, optional Apple Vision OCR / SoM JPEG, or incremental diff |
| `launch` | `skyglide launch <app> [--url <url>]` | `background` | Launch app/URL silently (`activates=NO`) with optional dedicated `--new-window` & `observeAfter` |
| `apply` | `skyglide apply <app> --spec <json>` | `background` | Layer&nbsp;0 deterministic zero-LLM batch forms, checkboxes, menus & readback verification |
| `act` | `skyglide act <app> --plan "..."` | `background` | Multi-step compact DSL burst (`open_url`, `fill`, `click #N`, `wait_for`) with `observeAfter` |
| `workflow` | `skyglide workflow --spec <json>` | `background` | Cross-window macro chaining `observe`, `apply`, `act`, `task`, and `watch` with `{{vars}}` |
| `task` | `skyglide task "<goal>"` | `background` | Layer&nbsp;1 pipelined streaming DSL planner over signed-in Orca CLI accounts or BYOK SSE |
| `lanes` | `skyglide lanes` | read-only | Inspect live background parallel lanes and foreground lock state |
| `voice_say` | `skyglide voice-say "<text>"` | privacy-safe | Speak/inject agent conclusions back into the Live Voice Floating Island |
| `agent_handoff` | `skyglide handoff "<prompt>"` | handoff | Escalate complex reasoning with screenshot + OCR directly to an Orca Agent chat |
| `stop` | `skyglide stop [--session id \| --all]` | safety | Scoped lane cancellation or instant global emergency stop |

> Full DSL syntax and workflow examples live in [`docs/guide.md`](docs/guide.md) and [`skills/skyglide/REFERENCE.md`](skills/skyglide/REFERENCE.md).

---

## Verified Apple M4 Benchmarks

Measured on **Apple M4 (`darwin arm64`)** against real desktop windows (see [`bench/results/v1.0-latest.md`](bench/results/v1.0-latest.md) and engineering verification reports in [`docs/plans/`](docs/plans/)):

| Benchmark | Measured Result | Notes |
| --- | --- | --- |
| MCP `initialize` handshake | **`0.75 ms` p50** | `status`: `7.66 ms` · `apps` (8 apps): `6.10 ms` |
| Unfiltered Chrome AX `observe` | **`55 ms` daemon** | Includes `< 1 ms` auto-extracted active tab `url` (`85.3 ms` HTTP wall) |
| Incremental `observe(since: "latest")` | **`35 ms` · `185 chars`** | **`-90.6%` payload** vs 1,958-char full snapshot |
| Multi-step CUA turn compression | **`8 turns (~60 s) → 2–3 turns (~12–18 s)`** | **~3.5–5× faster end-to-end** with `observeAfter` + `open_url` + `wait_for` |
| 2-Lane concurrent background execution | **`950.9 ms` vs `1,799.8 ms` (`1.89×`)** | Parallel `Orca` + background window · **0 focus steals** |
| Layer&nbsp;0 batch `apply` (5 actions) | **`73.55 ms` vs `331.62 ms` (`4.51×`)** | 1 MCP call replaces 5 sequential round-trips |
| Layer&nbsp;1 pipelined SSE `firstInputMs` | **`80 ms`** | Dispatches first action mid-stream before completion |
| Layer&nbsp;2 pure-Rust 1080p SoM annotate | **`6–8 ms`** | 64 `#N` marks + 10×10 grid + 8×8 Blake3 tile diff |
| Local Apple Metal Whisper (warm) | **`57 ms`** | In-process `whisper-rs` Metal acceleration on M4 |
| Idle overlay CPU | **`0.0%`** | Zero background polling when glow & voice are inactive |

Reproduce core metrics locally with zero external npm dependencies:

```sh
make bench
```

---

## Quick Start

### 1. Install in Orca (Prebuilt Apple Silicon Bundle) or Download Standalone App
- **Standalone macOS App (no Orca required)**: Download `SkyGlide-standalone-v0.9.2-macos-arm64.dmg` from [`standalone-v0.9.2`](https://github.com/Fishkiller111/orca-skyglide/releases/tag/standalone-v0.9.2), verify `SHA256SUMS.txt`, and drag `SkyGlide.app` into Applications (ad-hoc signed, not notarized).
- **Orca Plugin**: Use the [published plugin source](https://github.com/Fishkiller111/orca-skyglide/tree/v0.9.2/plugin) for the matching prebuilt bundle.
- On first enable, the Orca plugin automatically downloads and SHA-256 verifies `skyglide-macos-arm64-v0.9.2.tar.gz` from [`v0.9.2`](https://github.com/Fishkiller111/orca-skyglide/releases/tag/v0.9.2) into `~/Library/Caches/orca-skyglide/bin/` — zero local Rust or Swift toolchain required.

#### Standalone setup and migration

1. Open the installed app and wait for `:17441`. Closing its window leaves the menu bar service running. Quit stops it. Reopen and reconnect at the same address. On a conflict, check for a second copy or a custom plugin port.
2. Register the Streamable HTTP MCP endpoint `http://127.0.0.1:17441/mcp` in your host for the `skyglide` tool. The plugin keeps `http://127.0.0.1:17420/mcp`. Remove stale `SKYGLIDE_MCP_URL` overrides or point them to the new endpoint. Keep one endpoint per task.
3. Install the Doubao Work skill with both read-only helpers and check just version and permissions. For a per-user installation, use `APP="$HOME/Applications/SkyGlide.app"`.

```sh
APP=/Applications/SkyGlide.app
bash "$APP/Contents/Resources/scripts/install-skill.sh" --doubao
"$APP/Contents/Helpers/skyglide-daemon" cli --port 17441 status | python3 -c 'import sys,json; s=json.load(sys.stdin); print(s["version"],s["permissions"])'
```

Alternatively, unpack the entire [Doubao skill ZIP](https://github.com/Fishkiller111/orca-skyglide/releases/download/standalone-v0.9.2/skyglide-doubao-v0.9.2.zip) into the host skills directory. Use local computer mode and reload `/skyglide-doubao` in Doubao Work. The installer links `~/.agents/skills/skyglide-doubao` and supports `--skills-dir`. Back up any old folder or different link outside the skills directory first. Omit `--doubao` to install the universal skill and `~/.local/bin/skyglide`, migrating the old plugin cache link to the app. Append `--status` to inspect or `--uninstall` to unlink. The read-only helper and status filter require Python 3. Optional offline OCR uses Swift and Vision. From source, use `bash scripts/install-skill.sh --doubao`.

Status, observation and explicit actions need no model account. Configure planning and cloud voice separately as needed. Plugin secrets and speech models do not migrate automatically. The plugin panel and Orca session operations (`agents`, `handoff`, `agent_read`) require Orca. With SkyGlide.app closed, `"$APP/Contents/MacOS/SkyGlide" --check-engine` starts, checks and stops the bundled engine.

### 2. Build from Source (macOS 15+ · Apple Silicon)
```sh
git clone https://github.com/Fishkiller111/orca-skyglide.git
cd orca-skyglide
make build-app  # dist/SkyGlide.app
```
With the app closed, `python3 scripts/test-standalone.py` checks the bundled engine and a mock desktop. The optional `make build-all` compiles the release Rust daemon (`skyglide-daemon`) and zero-dependency Swift 6 overlay (`SkyGlide Overlay.app`), ad-hoc codesigns both strictly, and installs them atomically into `~/Library/Caches/orca-skyglide/bin/`.

### 3. Enable the Universal `/skyglide` Skill
```sh
bash scripts/install-skill.sh
```
Orca plugin users can toggle **Install `/skyglide` Skill** directly in **SkyGlide → Settings → System**.

### 4. macOS Permissions Checklist
- **Accessibility** *(Required)* — `System Settings → Privacy & Security → Accessibility` → enable **SkyGlide** for standalone or **Orca** for plugin use. Follow macOS prompts for terminal-hosted services.
- **Screen & System Audio Recording** *(Optional, for Vision / SoM / Handoff screenshots)* — enable the corresponding host, quit and reopen it. Recheck grants after upgrades.
- **Microphone** *(Lazy, Voice Mode only)* — never requested on startup; prompted only when you explicitly click **Enter SkyGlide Mode** / unmute inside the Floating Island.

---

## Safety, Privacy & Human Takeover

- **Zero Silent Mic Activation**: Neither plugin startup, reload, nor background MCP calls ever open the microphone.
- **Background safety**: The shared button path checks focus and uses a single AX press. Treat any focus conflict or unknown outcome as a stop signal.
- **Fail-Closed Risk Approval HUD**: Destructive keywords (`delete`, `remove`, `send`, `pay`, `transfer`, etc.) and dangerous hotkeys (`cmd+q`, etc.) pause behind an amber-rimmed Liquid Glass sheet (`Return` = Allow Once / `Esc` = Deny) and **fail closed** when no UI subscriber is attached. `AXSecureTextField` password inputs are unconditionally refused.
- **Instant Human Takeover**: Double-tap **`Esc` (`Esc×2` within 450&nbsp;ms)** anywhere on macOS, click **Stop** on the floating HUD, or simply move your physical mouse (`yieldOnMouseMove`).
- **Loopback Auth & Keychain Isolation**: Both services bind to loopback. Control requests use a per-launch token. Use MCP only with trusted local clients. The app uses its own Keychain entries, the plugin uses Orca `secrets:own`.

---

## Roadmap

- [x] **`v0.1`–`v0.3`**: Clean-room Rust `AXObserver` daemon, 3-layer engine, pure-Rust SoM, frosted Risk Approval HUD, cross-window workflows
- [x] **`v0.9.0-beta.1` (`0.9 Beta`)**: Automated SHA-256 bootstrap, Local Metal Whisper & `Qwen3-ASR`, universal `/skyglide` skill, 4-dialect full-duplex Live Voice Floating Island (incl. native OpenAI GPT-Live `/v1/live/sessions` + continuous 24&nbsp;kHz echo gate), Dual-Track non-interfering multi-lane CUA, Skydive Aurora Liquid Glass overhaul, minimalist 3-tab Settings
- [x] **`v0.9.1` / `standalone-v0.9.1`**: Native standalone `SkyGlide.app`, evidence-based task status & failure-reason retention, session-scoped planner reuse, exact browser window matching, Chinese shortcut paths & bounded readback verification
- [ ] **`v0.9.x` Beta Feedback**: Public community hardening, Apple Developer ID notarized builds, extended app recipes
- [ ] **`v1.0.0` GA**: Stable catalog release in the Orca Plugin Directory

---

## License & Documentation

- **[MIT License](LICENSE)** — clean-room open-source software.
- **[Usage Guide & DSL Reference](docs/guide.md)** · **[Troubleshooting](docs/troubleshooting.md)** · **[Architecture](docs/architecture.md)** · **[Changelog](CHANGELOG.md)** · **[Security Policy](SECURITY.md)** · **[Contributing](CONTRIBUTING.md)**
