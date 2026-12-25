#!/usr/bin/env bash
# Stage the matching pair together. Replacing files does not stop any processes.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
dest="${SKYGLIDE_BIN_CACHE_DIR:-$HOME/Library/Caches/orca-skyglide/bin}"
mkdir -p "$(dirname "$dest")"
stage="$(mktemp -d "${dest}.stage.XXXXXXXX")"
old="${stage}.previous"
trap 'if [[ -d "$stage" ]]; then rm -rf "$stage"; fi' EXIT
version="$(sed -n 's/^version = "\(.*\)"/\1/p' daemon/Cargo.toml | head -1)"
for file in overlay/Info.plist app/Info.plist; do
  [[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$file")" == "$version" ]]
done
for file in plugin/orca-plugin.json plugin/package.json; do
  [[ "$(plutil -extract version raw "$file")" == "$version" ]]
done
grep -Fq "EXPECTED_BUNDLE_VERSION = '$version'" plugin/src/bootstrap.ts
cp daemon/target/release/skyglide-daemon "$stage/"
codesign --force --sign - "$stage/skyglide-daemon"
codesign --verify --strict "$stage/skyglide-daemon"
[[ "$("$stage/skyglide-daemon" --version)" == "skyglide-daemon $version" ]]
SKYGLIDE_BIN_CACHE_DIR="$stage" bash overlay/build.sh
sha="$(shasum -a 256 "$stage/skyglide-daemon" | cut -d ' ' -f1)"
printf '{"version":"%s","sha256":"%s","installedAt":"%s","local":true}\n' "$version" "$sha" "$(date -u +%FT%TZ)" > "$stage/bundle-version.json"
if [[ -e "$dest" ]]; then
  [[ -d "$dest" && ! -L "$dest" && -x "$dest/skyglide-daemon" ]] || { echo "Refusing unexpected cache path: $dest" >&2; exit 1; }
  mv "$dest" "$old"
fi
if ! mv "$stage" "$dest"; then
  if [[ -d "$old" ]]; then mv "$old" "$dest"; fi
  exit 1
fi
echo "Installed $version in $dest. Previous cache (if present): $old"
