# Troubleshooting Playbook · 故障排查手册

---

**Standalone 0.9.2+** — Keep the installed SkyGlide.app open. Check `http://127.0.0.1:17441/health` for `standalone: true`. The plugin uses 17420. See [migration](../README.md#standalone-setup-and-migration) or [独立版安装与旧版迁移](../README.zh-CN.md#独立版安装与旧版迁移). A missing bundled engine requires reinstalling the app.

## 1. macOS Accessibility Permission (`Not Trusted`)

**Symptom**: `status` reports `accessibilityTrusted: false` or `observe` returns empty results with a permission warning.

**Fix**:
1. Open **System Settings → Privacy & Security → Accessibility**.
2. Enable **SkyGlide** for standalone or **Orca** for the plugin (and if you invoke `skyglide-daemon` directly from a terminal, also enable your terminal app or `skyglide-daemon`).
3. If Orca was recently updated or re-signed, toggle the switch **off and back on** (or remove `-` and re-add the app), then click **Restart** in the SkyGlide sidebar.
4. Verify in the SkyGlide panel: **Accessibility** should display **Trusted** (green).

---

## 2. Screen Recording Permission (`Missing`)

**Symptom**: Layer 0/1 AX automation works, but `vision: true` or automatic Canvas/SoM visual fallback fails to capture window screenshots.

**Fix**:
1. Open **System Settings → Privacy & Security → Screen & System Audio Recording**.
2. Enable **SkyGlide** for standalone or **Orca** for the plugin (and your terminal app when running `make bench` from CLI).
3. macOS requires restarting the granted app for Screen Recording to take effect.

---

## 3. Electron / Chrome / VS Code Sparse Accessibility Trees

**Symptom**: A Chromium-based app (Google Chrome, Arc, Edge, VS Code, Slack, Figma desktop, Orca) initially returns very few AX nodes.

**How SkyGlide handles it**:
- `skyglide-daemon` automatically sets `AXManualAccessibility = true` and `AXEnhancedUserInterface = true` on Chromium/Electron PIDs during `observe`.
- On the very first call after launching a browser window, Chromium may take ~100–300 ms to hydrate its internal AX tree—re-running `observe` once immediately returns the full tree.
- For pure WebGL / `<canvas>` surfaces (e.g., Figma canvas, remote desktop views, games) where AX has no DOM nodes, ensure **Automatic Vision Fallback** and **Set-of-Mark Visual Grid (SoM)** are enabled in the **Planner** tab so SkyGlide automatically switches to Layer 2 with `#N` target tags and the 10×10 normalized grid.

---

## 4. Orca Account (`agy` / `claude` / `codex` / `gemini`) & Warm Session Tips

**Symptom**: `Detected Orca Account` shows `Not detected`, or first Layer 1 `task` call feels slow.

**Fix**:
1. Make sure you are signed in to at least one supported CLI (`agy`, `claude`, `codex`, or `gemini`) in Orca/terminal, then click **Refresh Accounts** in the **Planner** tab.
2. For lowest Layer 1 latency with Antigravity CLI (`agy`), click **Pre-warm / Reset Session** once—when the badge turns **`session: warm`**, subsequent `task` turns reuse the warm process directly.
3. If `agy` becomes stuck after network sleep or VPN change, click **Pre-warm / Reset Session** to cleanly recycle the warm session.
4. To use a custom OpenAI-compatible endpoint instead, select **OpenAI-Compatible API (BYOK)** in **Planner Provider**, enter your Base URL and API key (stored encrypted in OS Keychain via `secrets:own`), and click **Save API Settings**.

---

## 5. Local `Qwen3-ASR-0.6B` / Whisper Server Check

**Symptom**: Switching **Voice Recognition Engine** to `OpenAI-Compatible ASR` returns a connection or HTTP error when recording.

**Checklist**:
1. Verify your local ASR server is listening and serves `/v1/audio/transcriptions`:
   ```sh
   curl -sS http://127.0.0.1:8000/v1/models
   ```
2. Ensure **Speech ASR Base URL** ends with `/v1` (e.g. `http://127.0.0.1:8000/v1`) and **Speech ASR Model** matches the exact model ID exposed by your server (default `Qwen3-ASR-0.6B`).
3. If the server requires a Bearer token, store it in **Speech API Key** inside the **Voice & Offline ASR** card (never embed tokens in URLs).
4. Want zero external setup? Switch **Voice Recognition Engine** back to **Apple On-Device (SpeechAnalyzer)**.

---

## 6. Binary Bootstrap Errors, Manual Override & Cache Reset

**Symptom**: Panel displays **Binary bootstrap failed** (for example: offline machine, corporate proxy, SHA-256 mismatch, or pre-release repo without published binaries).

**Fixes**:
1. **Retry**: Click **Retry Download** in the panel banner once network access is restored.
2. **Reset local binary cache cleanly**:
   ```sh
   rm -rf ~/Library/Caches/orca-skyglide/bin
   ```
   Then click **Restart** in the SkyGlide sidebar to trigger a clean download and verification.
3. **Build & install locally from source** (works completely offline after Cargo crates are cached):
   ```sh
   make build-all
   ```
   Locally compiled binaries installed into `~/Library/Caches/orca-skyglide/bin/` without `bundle-version.json` are automatically accepted without attempting a network download.
4. **Custom binary path override**: Set **Custom Daemon Binary Path** (`daemonPath`) in Orca plugin settings to any absolute path to `skyglide-daemon`. This always takes highest priority over auto-bootstrap.
5. **Disable auto-download**: Turn off **Auto-Download Prebuilt Binaries** (`autoDownloadBinaries: false`) in Orca plugin settings for strictly offline environments.

---

## 7. Port `17420` Already in Use

**Symptom**: Daemon fails health check on `http://127.0.0.1:17420/health`.

**Fix**:
1. Check what is bound to `17420`:
   ```sh
   lsof -nP -iTCP:17420 -sTCP:LISTEN
   ```
2. Either stop the stale process or change **Daemon Port** (`port`) in Orca plugin settings (e.g., `17421`) and click **Restart**.
