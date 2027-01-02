#!/bin/bash
# Synthetic tests only. No connection to the running plugin or external services.
set -euo pipefail
cd "$(dirname "$0")/../../.."
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=4
export CARGO_TARGET_DIR="$PWD/daemon/target" NO_PROXY='*' PYTHONDONTWRITEBYTECODE=1
D=bench/p0/m4
out="$(mktemp -d "${TMPDIR:-/tmp}/skyglide-m4.XXXXXXXX")"
echo "Results $out"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export HOME="$out/home"
mkdir "$HOME"
unset SKYGLIDE_TASK_DIR SKYGLIDE_TASKS SKYGLIDE_MCP_URL
echo 'e23da6cd5115e1edd9ef79a61748b8290ba996cf69fe197ba5e081053806f82d  bench/p0/cases.py
67ab20966c070229823f92ec5c4bf09f8a14f6d08bc334d46e56211733b4a9a8  bench/p0/legacy.py' | shasum -a 256 -c -
cargo build --manifest-path daemon/Cargo.toml --locked --offline --bin skyglide-daemon --example p0_fixture
old="${M4_OLD_FIXTURE:-$PWD/.git/p0-796df8f38abb/p0_fixture}"
if [[ ! -x "$old" ]]; then
    echo 'Missing 61ddf9b mock executable. Use the old fixture from bench/p0/reproduce.sh via M4_OLD_FIXTURE.' >&2
    exit 2
fi
pre="$PWD/.git/m4-7200c781f55d"
if (cd "$pre" 2>/dev/null && echo '2800f7c6cd2a3b195e74550025c1c2a076bdd1fa7f26f8b26ba5f32723293f95  pre-cli
58964fe564d4329d10c36427eaffa235e22c7959480b9781ca5c440ac428199a  pre-fixture' | shasum -a 256 -c -); then
    ln -s "$pre/pre-cli" "$out/pre-cli"
    ln -s "$pre/pre-fixture" "$out/pre-fixture"
else
    python3 -B "$D/profile.py" "$out/plain-before" --before --plain
    ln -s "$out/plain-before/cli" "$out/pre-cli"
    ln -s "$out/plain-before/fixture" "$out/pre-fixture"
fi
python3 -B "$D/profile.py" "$out/probe-before" --before
python3 -B "$D/profile.py" "$out/probe-after"
python3 -B "$D/paired.py" --before "$out" --original "$old" --lanes L,L2,preB,B,preC,C --rounds 3 --out "$out/paired.jsonl"
for state in cold warm; do
    flag=""
    if [[ "$state" == cold ]]; then flag=--cold; fi
    python3 -B "$D/paired.py" --before "$out" --probe "$out/probe-after" --lanes preB,B,preC,C --profile-set --rounds 2 \
        $flag --out "$out/profile-$state.jsonl"
done
python3 -B "$D/summarize.py" "$out" > "$out/summary.json"
echo "Checked $out/summary.json"
