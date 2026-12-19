# Orca SkyGlide Public Benchmark Suite

Reproducible, zero-dependency Node.js (ESM) benchmarks measuring real macOS Accessibility latency, Layer 0 batch tool-call reduction, Layer 1 pipelined mid-stream dispatch overlap, Layer 2 pure-Rust Set-of-Mark (SoM) & incremental tile-diff overhead, and cross-window `op: "workflow"` macro performance.

## Quick Start

```bash
# Build release daemon + Swift overlay first
make build-all

# Run the full benchmark suite (default port 17429)
make bench
# or directly:
node bench/run_bench.mjs --port 17429 --iterations 5
```

Reports are written to:
- `bench/results/v0.3-latest.md`
- `bench/results/v0.3-latest.json`

## Benchmark Methodology

1. **Daemon RPC & Native macOS AX Latency**:
   - Measures MCP `initialize`, `status`, `apps`, and live `observe` across Finder and Electron/Orca (with automatic `AXManualAccessibility` & `AXEnhancedUserInterface` unlock) reporting node counts, interactive counts, client p50/p95, and daemon-internal `observeMs`.
2. **Layer 0 Declarative Batch `apply` vs Multi-Step Sequential Tool Calls**:
   - Compares a single 5-action declarative `apply` call (navigation path + form fields + submit in safe `preview` mode) against 5 sequential MCP round-trips, quantifying tool-call reduction (`5×`) and end-to-end latency savings.
3. **Layer 1 Pipelined Streaming vs Non-Streaming Wait**:
   - Starts a controlled local OpenAI-compatible SSE server emitting 3 safe non-mutating DSL commands (`find`, `find`, `done`) spaced **120 ms** apart (~240 ms full stream tail).
   - Verifies that SkyGlide's line-by-line streaming parser dispatches Step 1 (`firstInputMs`) mid-stream **well before** the SSE stream finishes, compared to a non-streaming buffered agent that must wait for stream completion.
4. **Layer 2 Pure-Rust SoM Annotation & Incremental 8×8 Tile Diff**:
   - Captures a live window PNG twice consecutively via `observe` with `som: true, somGrid: true`.
   - Measures pure-Rust PNG decode + 8×8 blake3 tile-grid diff + high-contrast `#N` bitmap-font box rendering + 10×10 normalized coordinate grid drawing + fast PNG encode (`somAnnotateMs`) and verifies `frameChanged` / `changedRatio` on the second capture.
5. **Cross-Window `op: "workflow"` Macro Overhead**:
   - Executes a 2-window workflow macro (`observe` + `extract: frame` on Window A → `observe` + `assert` on Window B) inside a single MCP call, measuring end-to-end aggregate latency.

## Notes
- All live desktop operations in this benchmark run strictly in safe `preview` mode or read-only `observe` / `find` operations—never mutating user documents or application state.
- If macOS Screen Recording permission is not granted (e.g., on headless CI runners), Benchmark 4 records a clean `skipped` status while Benchmarks 1–3 and 5 still execute.
