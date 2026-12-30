#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
DIST_DIR="$REPO_ROOT/dist"

INSTALL_CACHE=0
RAW_VERSION=""

for arg in "$@"; do
  case "$arg" in
    --install)
      INSTALL_CACHE=1
      ;;
    --help|-h)
      echo "Usage: bash scripts/package-release.sh [version] [--install]"
      exit 0
      ;;
    *)
      if [[ -z "$RAW_VERSION" ]]; then
        RAW_VERSION="$arg"
      else
        echo "Unexpected argument: $arg" >&2
        exit 1
      fi
      ;;
  esac
done

CARGO_VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$REPO_ROOT/daemon/Cargo.toml" | head -n 1)"
PLUGIN_VERSION="$(node -e "console.log(JSON.parse(require('fs').readFileSync(process.argv[1],'utf8')).version)" "$REPO_ROOT/plugin/orca-plugin.json")"

if [[ -z "$RAW_VERSION" ]]; then
  VERSION="$CARGO_VERSION"
else
  VERSION="${RAW_VERSION#v}"
fi

if [[ -z "$VERSION" ]]; then
  echo "[package-release] Could not determine release version" >&2
  exit 1
fi

if [[ "$CARGO_VERSION" != "$VERSION" || "$PLUGIN_VERSION" != "$VERSION" ]]; then
  echo "[package-release] ERROR: version mismatch (arg=$VERSION, Cargo.toml=$CARGO_VERSION, orca-plugin.json=$PLUGIN_VERSION)" >&2
  exit 1
fi

ARCH="$(uname -m)"
if [[ "$ARCH" != "arm64" ]]; then
  echo "[package-release] Warning: building on host arch '$ARCH' (release target is macos-arm64)" >&2
fi

ARCHIVE_NAME="skyglide-macos-arm64-v${VERSION}.tar.gz"
ARCHIVE_PATH="$DIST_DIR/$ARCHIVE_NAME"
SHA_PATH="$DIST_DIR/SHA256SUMS.txt"
MANIFEST_PATH="$DIST_DIR/release-manifest.json"

STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/skyglide-pkg-XXXXXX")"
trap 'rm -rf "$STAGE_DIR"' EXIT

echo "[package-release] Building skyglide-daemon (release, --locked)..."
# Keep local account paths out of Rust diagnostics and native assertion strings.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build"
export CFLAGS="${CFLAGS:-} -ffile-prefix-map=$HOME=/build"
export CXXFLAGS="${CXXFLAGS:-} -ffile-prefix-map=$HOME=/build"
(cd "$REPO_ROOT/daemon" && cargo build --release --locked)

DAEMON_SRC="$REPO_ROOT/daemon/target/release/skyglide-daemon"
DAEMON_STAGED="$STAGE_DIR/skyglide-daemon"
cp "$DAEMON_SRC" "$DAEMON_STAGED"
chmod 0755 "$DAEMON_STAGED"

SIGN_ID="${APPLE_DEVELOPER_ID:-}"
if [[ -n "$SIGN_ID" ]]; then
  echo "[package-release] Signing skyglide-daemon with Developer ID..."
  codesign --force --options runtime --timestamp --sign "$SIGN_ID" "$DAEMON_STAGED"
else
  echo "[package-release] Ad-hoc signing skyglide-daemon..."
  codesign --force --sign - "$DAEMON_STAGED"
fi
codesign --verify --strict --verbose=2 "$DAEMON_STAGED"

echo "[package-release] Building SkyGlide Overlay.app..."
SKYGLIDE_BIN_CACHE_DIR="$STAGE_DIR" bash "$REPO_ROOT/overlay/build.sh"

OVERLAY_STAGED="$STAGE_DIR/SkyGlide Overlay.app"
chmod 0755 "$OVERLAY_STAGED/Contents/MacOS/SkyGlideOverlay"

if [[ -n "$SIGN_ID" ]]; then
  echo "[package-release] Signing SkyGlide Overlay.app with Developer ID..."
  codesign --force --deep --options runtime --timestamp --sign "$SIGN_ID" "$OVERLAY_STAGED"
fi
codesign --verify --deep --strict --verbose=2 "$OVERLAY_STAGED"

mkdir -p "$DIST_DIR"
rm -f "$ARCHIVE_PATH" "$SHA_PATH" "$MANIFEST_PATH"

echo "[package-release] Creating $ARCHIVE_PATH..."
COPYFILE_DISABLE=1 tar -czf "$ARCHIVE_PATH" -C "$STAGE_DIR" "skyglide-daemon" "SkyGlide Overlay.app"

# Sanity-check tar entries: strictly relative, no path traversal.
if tar -tzf "$ARCHIVE_PATH" | grep -Eq '(^/|^\.\./|/\.\./|/\.\.$)'; then
  echo "[package-release] ERROR: archive contains unsafe paths!" >&2
  exit 1
fi

echo "[package-release] Generating SHA256SUMS.txt..."
(cd "$DIST_DIR" && shasum -a 256 "$ARCHIVE_NAME" > SHA256SUMS.txt)
(cd "$DIST_DIR" && shasum -a 256 -c SHA256SUMS.txt)

SHA256="$(awk '{print $1}' "$SHA_PATH")"
SIZE_BYTES="$(stat -f%z "$ARCHIVE_PATH")"
BUILT_AT="$(date -u +"%Y-%m-%dT%H:%M:%SZ")"

cat > "$MANIFEST_PATH" <<EOF
{
  "version": "${VERSION}",
  "platform": "darwin",
  "arch": "arm64",
  "archive": "${ARCHIVE_NAME}",
  "sha256": "${SHA256}",
  "sizeBytes": ${SIZE_BYTES},
  "daemonVersion": "${CARGO_VERSION}",
  "builtAt": "${BUILT_AT}"
}
EOF

echo "[package-release] Built release artifacts:"
echo "  Archive:  $ARCHIVE_PATH ($SIZE_BYTES bytes)"
echo "  SHA-256:  $SHA256"
echo "  Manifest: $MANIFEST_PATH"

if [[ "$INSTALL_CACHE" -eq 1 ]]; then
  CACHE_DIR="${SKYGLIDE_BIN_CACHE_DIR:-$HOME/Library/Caches/orca-skyglide/bin}"
  mkdir -p "$CACHE_DIR"
  cp "$DAEMON_STAGED" "$CACHE_DIR/skyglide-daemon.tmp"
  chmod 0755 "$CACHE_DIR/skyglide-daemon.tmp"
  mv -f "$CACHE_DIR/skyglide-daemon.tmp" "$CACHE_DIR/skyglide-daemon"
  rm -rf "$CACHE_DIR/SkyGlide Overlay.app"
  cp -R "$OVERLAY_STAGED" "$CACHE_DIR/SkyGlide Overlay.app"
  codesign --verify --strict "$CACHE_DIR/skyglide-daemon"
  codesign --verify --deep --strict "$CACHE_DIR/SkyGlide Overlay.app"
  cat > "$CACHE_DIR/bundle-version.json" <<EOF
{
  "version": "${VERSION}",
  "sha256": "${SHA256}",
  "installedAt": "${BUILT_AT}"
}
EOF
  echo "[package-release] Installed v${VERSION} bundle into $CACHE_DIR"
fi
