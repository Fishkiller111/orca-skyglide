#!/bin/bash
# Offline, non-interactive. Only mock drivers, private HOME and ephemeral servers.
set -euo pipefail
cd "$(dirname "$0")/../.."
export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=4 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
export CARGO_TARGET_DIR="$PWD/daemon/target" NO_PROXY='*' PYTHONDONTWRITEBYTECODE=1
base=61ddf9bc452d509d71c85dffa7046f0a255328bc
out="$(mktemp -d "${TMPDIR:-/tmp}/skyglide-p0.XXXXXXXX")"
echo "Evidence $out"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export HOME="$out/home"
mkdir "$HOME"
unset SKYGLIDE_TASK_DIR SKYGLIDE_TASKS SKYGLIDE_MCP_URL
echo "e23da6cd5115e1edd9ef79a61748b8290ba996cf69fe197ba5e081053806f82d  bench/p0/cases.py" | shasum -a 256 -c -
python3 -B bench/p0/cases.py
cargo fmt --manifest-path daemon/Cargo.toml --check
cargo clippy --manifest-path daemon/Cargo.toml --locked --offline --all-targets -- -D warnings
cargo test --manifest-path daemon/Cargo.toml --locked --offline --no-fail-fast 2>&1 | tee "$out/tests.txt"
cargo build --manifest-path daemon/Cargo.toml --locked --offline --bin skyglide-daemon --example p0_fixture
old="$PWD/.git/p0-796df8f38abb"
if ! (cd "$old" 2>/dev/null && echo 'c64172e4ec1c6fd4659f3097797fbaa0e23e52245d541e0193f23b1b8b5d230f  p0_fixture
468bef8cba08a7e61feec70f1df241f6235f745cbe9d518d22ff4c85ddce22d5  baseline' | shasum -a 256 -c -); then
    # Clean checkout: build pristine baseline in its own target. Only strip
    # optional mock fault/trace fields that did not exist in that revision.
    old="$out/old"
    mkdir -p "$old/daemon/examples"
    git archive "$base" daemon | tar -x -C "$old"
    sed -e '/^    #\[cfg(unix)\]/,/^    } else {/d' -e '/^        let _ = input.next_line().await;$/ { n; d; }' -e '/s.deny_accessibility =/d' -e '/s.simulated_memory_pressure =/d' -e '/s.fail_reads_after_action =/d' -e '/if kind == "reorder" {/,/^        }/d' \
        -e 's/s.navigation_windows.iter().any(|\&id|id!=5002)/!s.windows[1].root.children.is_empty()/' \
        -e 's/"navigation_windows":s.navigation_windows,//' \
        daemon/examples/p0_fixture.rs > "$old/daemon/examples/p0_fixture.rs"
    CARGO_TARGET_DIR="$old/target" cargo build --locked --offline --manifest-path "$old/daemon/Cargo.toml" --bin skyglide-daemon --example p0_fixture
    ln -s target/debug/skyglide-daemon "$old/baseline"
    ln -s target/debug/examples/p0_fixture "$old/p0_fixture"
fi
python3 -B bench/p0/run.py --legacy --bin "$old/baseline" --example "$old/p0_fixture" --lanes LABC --out "$out/baseline.jsonl"
python3 -B bench/p0/host.py | tee "$out/hosts.txt"
python3 -B bench/p0/faults.py --old "$old/p0_fixture" | tee "$out/faults.txt"
python3 -B bench/p0/run.py --lanes LABCN --out "$out/final.jsonl"
python3 -B bench/p0/run.py --lanes BC --steps --out "$out/steps-final.jsonl"
for i in 1 2; do
    python3 -B bench/p0/run.py --lanes C --drop-fields --only flow-recovery-007 --out "$out/lost-fixed-$i.jsonl"
done
python3 -B bench/p0/verify.py "$out"
