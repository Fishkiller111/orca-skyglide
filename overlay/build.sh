#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SOURCES_DIR="$SCRIPT_DIR/Sources"
BUILD_ROOT="$SCRIPT_DIR/build"
APP_NAME="SkyGlide Overlay.app"
BUILD_APP="$BUILD_ROOT/$APP_NAME"
INSTALL_ROOT="${SKYGLIDE_BIN_CACHE_DIR:-$HOME/Library/Caches/orca-skyglide/bin}"
INSTALL_APP="$INSTALL_ROOT/$APP_NAME"

ARCH="$(uname -m)"
if [[ "$ARCH" == "arm64" ]]; then
  TARGET="arm64-apple-macosx15.0"
else
  TARGET="x86_64-apple-macosx15.0"
fi

rm -rf "$BUILD_APP"
mkdir -p "$BUILD_APP/Contents/MacOS"
mkdir -p "$BUILD_APP/Contents/Resources"

cp "$SCRIPT_DIR/Info.plist" "$BUILD_APP/Contents/Info.plist"

echo "[overlay] Compiling SkyGlideOverlay ($TARGET)..."
/usr/bin/swiftc \
  -O \
  -target "$TARGET" \
  -swift-version 6 \
  -framework AppKit \
  -framework Foundation \
  -framework QuartzCore \
  -framework AVFoundation \
  -framework CoreAudio \
  -framework Speech \
  -framework CoreMedia \
  -framework CoreGraphics \
  -o "$BUILD_APP/Contents/MacOS/SkyGlideOverlay" \
  "$SOURCES_DIR/OverlayClient.swift" \
  "$SOURCES_DIR/SkydiveTheme.swift" \
  "$SOURCES_DIR/WindowGlowOverlay.swift" \
  "$SOURCES_DIR/PointerOverlayWindow.swift" \
  "$SOURCES_DIR/StatusHudPanel.swift" \
  "$SOURCES_DIR/ApprovalHudPanel.swift" \
  "$SOURCES_DIR/GlobalStopMonitor.swift" \
  "$SOURCES_DIR/AppleSpeechEngine.swift" \
  "$SOURCES_DIR/OpenAiSpeechEngine.swift" \
  "$SOURCES_DIR/VoiceActivityDetector.swift" \
  "$SOURCES_DIR/RealtimeAudioGate.swift" \
  "$SOURCES_DIR/LiveVoiceTransport.swift" \
  "$SOURCES_DIR/CloudRealtimeVoiceTransport.swift" \
  "$SOURCES_DIR/VoicePanel.swift" \
  "$SOURCES_DIR/main.swift"

echo "[overlay] Ad-hoc signing $BUILD_APP..."
codesign --force --deep --sign - "$BUILD_APP"
codesign --verify --strict --verbose=2 "$BUILD_APP"

echo "[overlay] Atomically installing to $INSTALL_APP..."
mkdir -p "$INSTALL_ROOT"
STAGING_APP="$INSTALL_ROOT/.${APP_NAME}.tmp.$$"
BACKUP_APP="$INSTALL_ROOT/.${APP_NAME}.old.$$"
rm -rf "$STAGING_APP" "$BACKUP_APP"
cp -R "$BUILD_APP" "$STAGING_APP"
codesign --verify --deep --strict "$STAGING_APP"
if [[ -e "$INSTALL_APP" ]]; then
  mv "$INSTALL_APP" "$BACKUP_APP"
fi
mv "$STAGING_APP" "$INSTALL_APP"
rm -rf "$BACKUP_APP"
codesign --verify --deep --strict "$INSTALL_APP"

echo "[overlay] Built & verified: $INSTALL_APP"
