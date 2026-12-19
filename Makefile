.PHONY: build-daemon install-daemon build-overlay build-all package-release test-daemon test-plugin check-plugin test bench dev-install clean

BIN_CACHE_DIR := $(HOME)/Library/Caches/orca-skyglide/bin
RELEASE_BIN := daemon/target/release/skyglide-daemon

build-daemon:
	cd daemon && cargo build --release

install-daemon: build-daemon
	mkdir -p "$(BIN_CACHE_DIR)"
	rm -f "$(BIN_CACHE_DIR)/skyglide-daemon.tmp"
	cp "$(RELEASE_BIN)" "$(BIN_CACHE_DIR)/skyglide-daemon.tmp"
	codesign --force --sign - "$(BIN_CACHE_DIR)/skyglide-daemon.tmp"
	mv -f "$(BIN_CACHE_DIR)/skyglide-daemon.tmp" "$(BIN_CACHE_DIR)/skyglide-daemon"

build-overlay:
	SKYGLIDE_BIN_CACHE_DIR="$(BIN_CACHE_DIR)" bash overlay/build.sh

build-all: install-daemon build-overlay

package-release:
	bash scripts/package-release.sh

test-daemon:
	cd daemon && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test

check-plugin:
	orca plugin types plugin --json
	orca plugin validate plugin --json
	orca plugin check plugin --json

test-plugin:
	orca plugin test plugin --json

test: test-daemon check-plugin test-plugin

bench: install-daemon
	node bench/run_bench.mjs --port 17429 --iterations 5

# Installs daemon + overlay binaries into user cache and validates plugin (does NOT auto-approve Orca plugin installation).
dev-install: build-all check-plugin
	@echo ""
	@echo "SkyGlide daemon installed to:  $(BIN_CACHE_DIR)/skyglide-daemon"
	@echo "SkyGlide overlay installed to: $(BIN_CACHE_DIR)/SkyGlide Overlay.app"
	@echo "To load and approve the plugin in Orca, run:"
	@echo "  orca plugin dev load $(CURDIR)/plugin --json"
	@echo "  (then inspect the printed grant list and approve with the fingerprint Orca returns)"

clean:
	cd daemon && cargo clean
	rm -rf overlay/build plugin/.orca dist
