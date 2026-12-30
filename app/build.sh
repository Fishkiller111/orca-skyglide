#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
OVERLAY_SOURCES="$REPO_ROOT/overlay/Sources"
APP_SOURCES="$SCRIPT_DIR/Sources"
BUILD_ROOT="$SCRIPT_DIR/build"
APP_NAME="SkyGlide.app"
BUILD_APP="$BUILD_ROOT/$APP_NAME"
DIST_APP="$REPO_ROOT/dist/$APP_NAME"

ARCH="$(uname -m)"
if [[ "$ARCH" == "arm64" ]]; then
  TARGET="arm64-apple-macosx15.0"
else
  TARGET="x86_64-apple-macosx15.0"
fi

rm -rf "$BUILD_APP"
mkdir -p "$BUILD_APP/Contents/MacOS"
mkdir -p "$BUILD_APP/Contents/Resources"
mkdir -p "$BUILD_APP/Contents/Helpers"

cp "$SCRIPT_DIR/Info.plist" "$BUILD_APP/Contents/Info.plist"

# Build AppIcon.icns from plugin/icon.png if available
ICON_SRC="$REPO_ROOT/plugin/icon.png"
if [[ -f "$ICON_SRC" ]]; then
  cp "$ICON_SRC" "$BUILD_APP/Contents/Resources/AppIcon.png"
  if command -v sips >/dev/null 2>&1; then
    sips -s format icns "$ICON_SRC" --out "$BUILD_APP/Contents/Resources/AppIcon.icns" >/dev/null 2>&1 || true
  fi
fi

SDK_VER="$(xcrun --show-sdk-version 2>/dev/null || echo "0")"
SDK_MAJOR="${SDK_VER%%.*}"
EXTRA_SWIFT_FLAGS=()
if [[ "${SKYGLIDE_FORCE_NO_MACOS26_SPEECH:-0}" != "1" ]] && [[ "$SDK_MAJOR" =~ ^[0-9]+$ ]] && (( SDK_MAJOR >= 26 )); then
  EXTRA_SWIFT_FLAGS+=(-DHAS_MACOS26_SPEECH_ANALYZER)
  echo "[app] macOS SDK $SDK_VER detected: enabling SpeechAnalyzer support."
else
  echo "[app] macOS SDK $SDK_VER: SpeechAnalyzer fallback mode."
fi

echo "[app] Compiling standalone SkyGlide.app ($TARGET)..."
/usr/bin/swiftc \
  -O \
  -target "$TARGET" \
  -swift-version 6 \
  "${EXTRA_SWIFT_FLAGS[@]+"${EXTRA_SWIFT_FLAGS[@]}"}" \
  -framework AppKit \
  -framework Foundation \
  -framework QuartzCore \
  -framework AVFoundation \
  -framework CoreAudio \
  -framework Speech \
  -framework CoreMedia \
  -framework CoreGraphics \
  -framework Security \
  -framework Carbon \
  -framework ApplicationServices \
  -o "$BUILD_APP/Contents/MacOS/SkyGlide" \
  "$OVERLAY_SOURCES/OverlayClient.swift" \
  "$OVERLAY_SOURCES/SkydiveTheme.swift" \
  "$OVERLAY_SOURCES/WindowGlowOverlay.swift" \
  "$OVERLAY_SOURCES/PointerOverlayWindow.swift" \
  "$OVERLAY_SOURCES/StatusHudPanel.swift" \
  "$OVERLAY_SOURCES/ApprovalHudPanel.swift" \
  "$OVERLAY_SOURCES/GlobalStopMonitor.swift" \
  "$OVERLAY_SOURCES/AppleSpeechEngine.swift" \
  "$OVERLAY_SOURCES/OpenAiSpeechEngine.swift" \
  "$OVERLAY_SOURCES/VoiceActivityDetector.swift" \
  "$OVERLAY_SOURCES/RealtimeAudioGate.swift" \
  "$OVERLAY_SOURCES/LiveVoiceTransport.swift" \
  "$OVERLAY_SOURCES/CloudRealtimeVoiceTransport.swift" \
  "$OVERLAY_SOURCES/VoicePanel.swift" \
  "$APP_SOURCES/StandaloneStore.swift" \
  "$APP_SOURCES/GlobalHotkeyMonitor.swift" \
  "$APP_SOURCES/DaemonManager.swift" \
  "$APP_SOURCES/StandaloneControlClient.swift" \
  "$APP_SOURCES/SkyGlideMainWindowController.swift" \
  "$APP_SOURCES/StandaloneMain.swift"

# Never ship a stale or machine-specific cache binary.
DAEMON="$REPO_ROOT/daemon/target/release/skyglide-daemon"
VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$SCRIPT_DIR/Info.plist")"
if [[ ! -x "$DAEMON" || "$("$DAEMON" --version)" != "skyglide-daemon $VERSION" ]]; then
  echo "[app] Matching daemon required. Run make build-daemon." >&2
  exit 1
fi
install -m 755 "$DAEMON" "$BUILD_APP/Contents/Helpers/skyglide-daemon"
codesign --force --sign - "$BUILD_APP/Contents/Helpers/skyglide-daemon"
RES="$BUILD_APP/Contents/Resources"
mkdir -p "$RES/skills/skyglide" "$RES/adapters/doubao/skyglide/scripts" "$RES/scripts"
cp "$REPO_ROOT"/skills/skyglide/{SKILL,REFERENCE}.md "$RES/skills/skyglide/"
cp "$REPO_ROOT/adapters/doubao/skyglide/SKILL.md" "$RES/adapters/doubao/skyglide/"
cp "$REPO_ROOT"/adapters/doubao/skyglide/scripts/{observe.py,recognize.swift} "$RES/adapters/doubao/skyglide/scripts/"
cp "$REPO_ROOT/scripts/install-skill.sh" "$RES/scripts/"

echo "[app] Ad-hoc signing $BUILD_APP..."
codesign --force --deep --sign - "$BUILD_APP"
codesign --verify --deep --strict --verbose=2 "$BUILD_APP"

mkdir -p "$REPO_ROOT/dist"
rm -rf "$DIST_APP"
cp -R "$BUILD_APP" "$DIST_APP"
codesign --verify --deep --strict "$DIST_APP"

echo "[app] Built & verified standalone client: $DIST_APP"
