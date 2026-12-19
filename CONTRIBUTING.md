# Contributing to Orca SkyGlide

Thank you for your interest in contributing to **`orca-skyglide`**! This project is clean-room and MIT-licensed.

## Development Prerequisites

- **macOS 15+** on Apple Silicon (`arm64`)
- **Rust** (stable toolchain with `rustfmt` and `clippy`)
- **Xcode Command Line Tools** (`swiftc` Swift 6+)
- **Node.js 22+**
- **Orca CLI** (`orca`) for `orca plugin types / validate / check / test`

## Repository Structure

```text
daemon/     Rust native macOS AXObserver/CGEvent daemon & Streamable HTTP MCP server
overlay/    Zero-dependency Swift 6 frosted Liquid Glass pointer, HUD, Approval & Voice app
plugin/     Orca manifestVersion 2 trusted-worker plugin, bootstrapper & 5-language TSX panel
bench/      Zero-dependency reproducible Apple Silicon benchmark suite
scripts/    Release packager (`package-release.sh`) & CI verification (`ci-check-plugin.mjs`)
docs/       Architecture, usage guide, troubleshooting & multi-version engineering plans
```

## Build & Verification Commands

Run the full verification suite before opening a pull request:

```sh
# Build release Rust daemon + Swift 6 overlay into ~/Library/Caches/orca-skyglide/bin/
make build-all

# 1. Rust formatting, strict clippy, and unit/integration tests
cd daemon && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test

# 2. Swift 6 overlay build & signature verification
bash overlay/build.sh

# 3. Orca plugin typings, strict validation, panel render check, and tests
orca plugin types plugin --json
orca plugin validate plugin --json
orca plugin check plugin --json
orca plugin test plugin --json

# 4. Standalone CI plugin/bootstrap/i18n parity check
node scripts/ci-check-plugin.mjs
```

> **Note**: Do **not** commit generated directories (`plugin/.orca/`, `dist/`, `overlay/build/`, `daemon/target/`).

## Contribution Guidelines

1. **5-Language i18n Parity**: Any new user-facing string in `plugin/src/panel.tsx` must be added to all 5 locales (`en`, `zh-CN`, `zh-TW`, `es`, `ru`) in `plugin/src/i18n.ts` with identical `{placeholder}` names. CI enforces 100% key and placeholder parity.
2. **Security & Safety Invariants**: Never weaken `preview` default mode, `AXSecureTextField` refusal, fail-closed risk approval, HTTPS + SHA-256 pre-extraction verification, or tar path traversal checks.
3. **Zero External Dependencies in Overlay & Bench**: Keep `overlay/` pure macOS Swift frameworks and `bench/` pure Node ESM so anyone can build and benchmark with zero package-manager overhead.
4. **Tests Required**: Include Rust integration tests (`daemon/tests/`) or Node/Orca plugin tests (`plugin/test/`) for every behavioral change or bug fix.
5. **License**: By contributing, you agree your contributions are licensed under the [MIT License](LICENSE).
