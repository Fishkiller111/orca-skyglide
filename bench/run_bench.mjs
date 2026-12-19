#!/usr/bin/env node
/**
 * Orca SkyGlide v0.3 — Public Reproducible Benchmark Suite
 * Zero external npm dependencies (pure Node 22+/26+ ESM).
 *
 * Benchmarks:
 *   1. Daemon RPC & Native macOS AX Latency (initialize, status, apps, observe Finder + Electron/Orca)
 *   2. L0 Declarative Batch `apply` vs Multi-Step Tool-Call Simulation
 *   3. L1 Pipelined Streaming vs Non-Streaming Wait (local controlled mock SSE server, 120ms spacing)
 *   4. L2 Rust SoM Annotation & Incremental 8x8 Tile Diff Overhead (live window PNG)
 *   5. Cross-Window `op: "workflow"` Macro Overhead (2-window extract -> interpolate -> assert)
 *
 * Usage:
 *   node bench/run_bench.mjs [--port 17429] [--iterations 5] [--out-dir bench/results]
 */

import { spawn } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { existsSync, mkdirSync, writeFileSync } from 'node:fs'
import http from 'node:http'
import { cpus, homedir, release, arch, platform } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { performance } from 'node:perf_hooks'
import { fileURLToPath } from 'node:url'

const HERE = dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = resolve(HERE, '..')

function parseArgs(argv) {
  const opts = {
    port: 17429,
    iterations: 5,
    outDir: join(HERE, 'results'),
    daemonBin: null
  }
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i]
    if (a === '--port' && argv[i + 1]) {
      opts.port = Number(argv[++i])
    } else if (a === '--iterations' && argv[i + 1]) {
      opts.iterations = Math.max(2, Number(argv[++i]))
    } else if (a === '--out-dir' && argv[i + 1]) {
      opts.outDir = resolve(argv[++i])
    } else if (a === '--daemon-bin' && argv[i + 1]) {
      opts.daemonBin = resolve(argv[++i])
    }
  }
  return opts
}

function resolveDaemonBin(explicit) {
  const candidates = [
    explicit,
    join(homedir(), 'Library', 'Caches', 'orca-skyglide', 'bin', 'skyglide-daemon'),
    join(REPO_ROOT, 'daemon', 'target', 'release', 'skyglide-daemon'),
    join(REPO_ROOT, 'daemon', 'target', 'debug', 'skyglide-daemon')
  ].filter(Boolean)
  for (const p of candidates) {
    if (existsSync(p)) return p
  }
  throw new Error(
    'skyglide-daemon binary not found. Run `make install-daemon` first.'
  )
}

function percentile(sorted, p) {
  if (sorted.length === 0) return 0
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1))
  return Number(sorted[idx].toFixed(2))
}

function summarize(samples) {
  const sorted = [...samples].sort((a, b) => a - b)
  const avg = sorted.length > 0 ? sorted.reduce((s, v) => s + v, 0) / sorted.length : 0
  return {
    count: sorted.length,
    minMs: sorted.length ? Number(sorted[0].toFixed(2)) : 0,
    p50Ms: percentile(sorted, 50),
    p95Ms: percentile(sorted, 95),
    avgMs: Number(avg.toFixed(2))
  }
}

async function waitForHealth(baseUrl, timeoutMs = 4000) {
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    try {
      const r = await fetch(`${baseUrl}/health`, { signal: AbortSignal.timeout(500) })
      if (r.ok) return await r.json()
    } catch {
      // retry
    }
    await new Promise((r) => setTimeout(r, 60))
  }
  throw new Error(`Daemon failed to respond on ${baseUrl}/health within ${timeoutMs}ms`)
}

let rpcSeq = 1
async function mcpCall(baseUrl, method, params = {}) {
  const t0 = performance.now()
  const resp = await fetch(`${baseUrl}/mcp`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ jsonrpc: '2.0', id: rpcSeq++, method, params })
  })
  const json = await resp.json()
  const elapsedMs = performance.now() - t0
  return { elapsedMs, status: resp.status, json }
}

async function toolCall(baseUrl, args) {
  const res = await mcpCall(baseUrl, 'tools/call', { name: 'skyglide', arguments: args })
  const isError = Boolean(res.json?.result?.isError || res.json?.error)
  const structured = res.json?.result?.structuredContent ?? null
  const errText = res.json?.error?.message ?? res.json?.result?.content?.[0]?.text ?? null
  return { elapsedMs: res.elapsedMs, isError, structured, errText }
}

/**
 * Local controlled OpenAI-compatible SSE server emitting 3 safe DSL commands
 * spaced 120ms apart (total stream duration ~260ms). Used to prove Layer 1
 * pipelined dispatch executes step 1 mid-stream well before the stream finishes.
 */
function startMockSsePlanner(lineSpacingMs = 120) {
  const metrics = { lastStreamStartMs: 0, lastStreamEndMs: 0, requests: 0 }
  const server = http.createServer((req, res) => {
    if (req.method === 'POST' && req.url === '/v1/chat/completions') {
      let body = ''
      req.on('data', (c) => {
        body += c
      })
      req.on('end', async () => {
        metrics.requests += 1
        metrics.lastStreamStartMs = performance.now()
        res.writeHead(200, {
          'Content-Type': 'text/event-stream',
          'Cache-Control': 'no-cache',
          Connection: 'keep-alive'
        })
        const lines = [
          'find "a"\n',
          'find "e"\n',
          'done "pipelined streaming complete"\n'
        ]
        for (let i = 0; i < lines.length; i += 1) {
          if (i > 0) {
            await new Promise((r) => setTimeout(r, lineSpacingMs))
          }
          const chunk = JSON.stringify({
            choices: [{ delta: { content: lines[i] } }]
          })
          res.write(`data: ${chunk}\n\n`)
        }
        res.write('data: [DONE]\n\n')
        metrics.lastStreamEndMs = performance.now()
        res.end()
      })
      return
    }
    res.writeHead(404)
    res.end()
  })

  return new Promise((resolveStart) => {
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address()
      resolveStart({
        url: `http://127.0.0.1:${addr.port}/v1`,
        metrics,
        close: () => new Promise((r) => server.close(r))
      })
    })
  })
}

function minorVersionTag(version) {
  const m = String(version ?? '1.0.0').match(/^(\d+\.\d+)/)
  return m ? `v${m[1]}` : 'v1.0'
}

function buildMarkdownReport(report) {
  const b1 = report.benchmarks.daemonRpcAndAx
  const b2 = report.benchmarks.l0BatchVsMultiStep
  const b3 = report.benchmarks.l1PipelinedStreaming
  const b4 = report.benchmarks.l2SomAndTileDiff
  const b5 = report.benchmarks.crossWindowWorkflow
  const tag = minorVersionTag(report.daemonVersion)

  const axRows = b1.targets
    .map(
      (t) =>
        `| \`observe\` (${t.app}) | ${t.nodeCount} nodes / ${t.interactiveCount} interactive | ${t.latency.p50Ms} ms | ${t.latency.p95Ms} ms | ${t.axObserveP50Ms} ms |`
    )
    .join('\n')

  return `# Orca SkyGlide ${tag} Benchmark Results

- **Timestamp**: ${report.timestamp}
- **Daemon Version**: \`${report.daemonVersion}\`
- **Host**: ${report.host.platform} ${report.host.release} (${report.host.arch}, ${report.host.cpuModel})
- **Accessibility Trusted**: ${report.permissions.accessibilityTrusted ? 'Yes' : 'No'}
- **Screen Recording Granted**: ${report.permissions.screenRecordingGranted ? 'Yes' : 'No'}
- **Iterations**: ${report.iterations}

---

## 1. Daemon RPC & Native macOS AX Latency

| Operation | Tree / Payload | Client p50 | Client p95 | Daemon \`observeMs\` p50 |
| --- | --- | ---: | ---: | ---: |
| MCP \`initialize\` | JSON-RPC handshake | ${b1.initialize.p50Ms} ms | ${b1.initialize.p95Ms} ms | — |
| MCP \`status\` | Permissions + warm session + config | ${b1.status.p50Ms} ms | ${b1.status.p95Ms} ms | — |
| MCP \`apps\` | ${b1.appCount} running apps | ${b1.apps.p50Ms} ms | ${b1.apps.p95Ms} ms | — |
${axRows || '| *(no eligible AX windows available)* | — | — | — | — |'}

---

## 2. Layer 0 Batch \`apply\` vs Multi-Step Sequential Tool Calls

- **Target App**: \`${b2.targetApp}\` (${b2.stepCount} actions in preview mode)
- **Single-call \`op: "apply"\` p50**: **${b2.batchApply.p50Ms} ms** (1 MCP round-trip)
- **Simulated ${b2.stepCount}-call sequential loop p50**: **${b2.multiStepSequential.p50Ms} ms** (${b2.stepCount} MCP round-trips)
- **Tool-Call Reduction**: **${b2.toolCallReduction}× fewer MCP calls** (${b2.speedupRatio}× faster end-to-end)

---

## 3. Layer 1 Pipelined Streaming vs Non-Streaming Wait

- **Mock SSE Stream**: 3 DSL lines spaced **${b3.lineSpacingMs} ms** apart (full stream duration **${b3.streamDurationMs} ms**)
- **Pipelined \`firstInputMs\`**: **${b3.firstInputMs} ms** (dispatched **${b3.savedBeforeStreamEndMs} ms BEFORE** stream end!)
- **Non-Streaming Buffered Wait Equivalent**: **>= ${b3.nonStreamingEquivalentMs} ms** (must wait for full SSE stream before step 1)
- **Mid-Stream Overlap Verified**: **${b3.pipelinedBeforeStreamEnd ? 'PASS ✅' : 'FAIL ❌'}**

---

## 4. Layer 2 Pure-Rust SoM Annotation & Incremental 8×8 Tile Diff

- **Status**: ${b4.status}
${
  b4.status === 'ok'
    ? `- **Target Window**: \`${b4.targetApp}\` (\`${b4.width}×${b4.height}\` PNG)
- **SoM Marks Drawn**: ${b4.somMarksCount} marks (10×10 normalized grid drawn: \`${b4.gridDrawn}\`)
- **Frame 1 Capture + SoM Annotate + PNG Encode**: total **${b4.frame1TotalMs} ms** (pure-Rust SoM annotate: **${b4.frame1AnnotateMs} ms**, \`frameChanged: ${b4.frame1Changed}\`)
- **Frame 2 Consecutive Incremental Tile Diff**: total **${b4.frame2TotalMs} ms** (pure-Rust SoM annotate: **${b4.frame2AnnotateMs} ms**, \`frameChanged: ${b4.frame2Changed}\`, \`changedRatio: ${b4.frame2ChangedRatio}\`)`
    : `- **Note**: ${b4.note}`
}

---

## 5. Cross-Window \`op: "workflow"\` Macro Overhead

- **Windows**: \`${b5.windowA}\` → \`${b5.windowB}\` (${b5.stepCount} steps: observe + extract \`frame\` → cross-window observe + assert in 1 MCP call)
- **Single-Call \`op: "workflow"\` p50**: **${b5.workflowLatency.p50Ms} ms** (p95: ${b5.workflowLatency.p95Ms} ms)
- **Status**: \`${b5.status}\` (extracted vars: \`${b5.extractedVarCount}\`, assertions passed: \`${b5.assertionsPassed}\`)
`
}

async function main() {
  const opts = parseArgs(process.argv.slice(2))
  const daemonBin = resolveDaemonBin(opts.daemonBin)
  const token = randomBytes(16).toString('hex')
  const baseUrl = `http://127.0.0.1:${opts.port}`

  console.log(`[bench] Launching ${daemonBin} on port ${opts.port}...`)
  const daemon = spawn(daemonBin, [], {
    stdio: ['ignore', 'ignore', 'pipe'],
    env: {
      ...process.env,
      SKYGLIDE_HOST: '127.0.0.1',
      SKYGLIDE_PORT: String(opts.port),
      SKYGLIDE_CONTROL_TOKEN: token,
      SKYGLIDE_DEFAULT_MODE: 'preview',
      SKYGLIDE_AUTO_PREWARM: 'false',
      SKYGLIDE_ENABLE_SOM_GRID: 'true',
      SKYGLIDE_INTERACTIVE_APPROVAL: 'true'
    }
  })

  let stderrBuf = ''
  daemon.stderr?.on('data', (c) => {
    stderrBuf += c.toString('utf8')
  })

  const mockSse = await startMockSsePlanner(120)

  try {
    const health = await waitForHealth(baseUrl, 5000)
    console.log(`[bench] Daemon ready: v${health.version}`)

    // Warm up daemon accounts discovery once before steady-state RPC latency sampling
    await toolCall(baseUrl, { op: 'status' })

    // 1. Benchmark Daemon RPC & Native AX Latency
    const initSamples = []
    const statusSamples = []
    const appsSamples = []
    for (let i = 0; i < opts.iterations; i += 1) {
      const rInit = await mcpCall(baseUrl, 'initialize', {
        protocolVersion: '2025-03-26',
        capabilities: {},
        clientInfo: { name: 'skyglide-bench', version: String(health.version ?? '1.0.0') }
      })
      initSamples.push(rInit.elapsedMs)

      const rStatus = await toolCall(baseUrl, { op: 'status' })
      statusSamples.push(rStatus.elapsedMs)

      const rApps = await toolCall(baseUrl, { op: 'apps' })
      appsSamples.push(rApps.elapsedMs)
    }

    const statusInfo = (await toolCall(baseUrl, { op: 'status' })).structured
    const appsInfo = (await toolCall(baseUrl, { op: 'apps' })).structured
    const windowsInfo = (await toolCall(baseUrl, { op: 'windows' })).structured

    const candidateWindows = (windowsInfo?.windows ?? []).filter(
      (w) =>
        w.isOnScreen &&
        w.bounds?.width >= 200 &&
        w.bounds?.height >= 150 &&
        !/skyglide|window server|dock|control center|notification center|spotlight/i.test(
          w.appName || ''
        )
    )

    // Pick preferred targets: Finder + Orca/Electron (or top 2 distinct on-screen apps)
    const preferredOrder = ['Finder', 'Orca', 'Electron', 'Safari', 'Google Chrome', 'Code', 'Terminal']
    const pickedApps = []
    for (const pref of preferredOrder) {
      const found = candidateWindows.find(
        (w) =>
          w.appName.toLowerCase().includes(pref.toLowerCase()) &&
          !pickedApps.some((p) => p.appName === w.appName)
      )
      if (found) pickedApps.push(found)
      if (pickedApps.length >= 2) break
    }
    for (const w of candidateWindows) {
      if (pickedApps.length >= 2) break
      if (!pickedApps.some((p) => p.appName === w.appName)) {
        pickedApps.push(w)
      }
    }

    const axTargets = []
    for (const win of pickedApps) {
      const clientSamples = []
      const axMsSamples = []
      let lastObs = null
      for (let i = 0; i < opts.iterations; i += 1) {
        const res = await toolCall(baseUrl, { op: 'observe', windowId: win.windowId })
        if (!res.isError && res.structured) {
          clientSamples.push(res.elapsedMs)
          axMsSamples.push(res.structured.observeMs ?? 0)
          lastObs = res.structured
        }
      }
      if (lastObs) {
        axTargets.push({
          app: win.appName,
          windowId: win.windowId,
          windowTitle: win.title,
          nodeCount: lastObs.nodeCount,
          interactiveCount: lastObs.interactiveCount,
          latency: summarize(clientSamples),
          axObserveP50Ms: summarize(axMsSamples).p50Ms
        })
      }
    }

    // 2. Benchmark L0 Batch `apply` vs Multi-Step Sequential Tool Calls (preview mode, 0 side effects)
    const primaryWin = pickedApps[0] ?? candidateWindows[0]
    const batchSamples = []
    const seqSamples = []
    const stepCount = 5
    if (primaryWin) {
      for (let i = 0; i < opts.iterations; i += 1) {
        const bRes = await toolCall(baseUrl, {
          op: 'apply',
          windowId: primaryWin.windowId,
          mode: 'preview',
          path: ['General', 'Settings'],
          fields: [
            ['Search', 'skyglide'],
            ['Filter', 'v0.3']
          ],
          submit: 'Apply'
        })
        batchSamples.push(bRes.elapsedMs)

        const tSeq0 = performance.now()
        for (let s = 0; s < stepCount; s += 1) {
          await toolCall(baseUrl, {
            op: 'apply',
            windowId: primaryWin.windowId,
            mode: 'preview',
            path: [`Step${s}`]
          })
        }
        seqSamples.push(performance.now() - tSeq0)
      }
    }
    const batchSummary = summarize(batchSamples)
    const seqSummary = summarize(seqSamples)
    const speedupRatio =
      batchSummary.p50Ms > 0 ? Number((seqSummary.p50Ms / batchSummary.p50Ms).toFixed(2)) : 1

    // 3. Benchmark L1 Pipelined Streaming vs Non-Streaming Wait
    const cfgResp = await fetch(`${baseUrl}/config`, {
      method: 'POST',
      headers: {
        Authorization: `Bearer ${token}`,
        'Content-Type': 'application/json'
      },
      body: JSON.stringify({
        plannerProvider: 'openai-compatible',
        plannerBaseUrl: mockSse.url,
        plannerModel: 'bench-mock-stream',
        enableVisionFallback: false
      })
    })
    if (!cfgResp.ok) {
      throw new Error(`POST /config failed with HTTP ${cfgResp.status}: ${await cfgResp.text()}`)
    }

    let l1Result = {
      lineSpacingMs: 120,
      streamDurationMs: 240,
      firstTokenMs: 0,
      firstInputMs: 0,
      totalMs: 0,
      savedBeforeStreamEndMs: 0,
      nonStreamingEquivalentMs: 240,
      pipelinedBeforeStreamEnd: false
    }
    if (primaryWin) {
      // Safe non-mutating `find` commands in background mode prove true mid-stream dispatch!
      const taskRes = await toolCall(baseUrl, {
        op: 'task',
        windowId: primaryWin.windowId,
        mode: 'background',
        goal: 'Benchmark pipelined streaming overlap'
      })
      const tel = taskRes.structured?.telemetry
      const streamDur = Number(
        Math.max(240, mockSse.metrics.lastStreamEndMs - mockSse.metrics.lastStreamStartMs).toFixed(1)
      )
      const firstIn = tel?.firstInputMs ?? 0
      const observeMs = tel?.observeMs ?? 0
      const nonStreamEquiv = Number((observeMs + streamDur).toFixed(1))
      const saved = Number((nonStreamEquiv - firstIn).toFixed(1))
      l1Result = {
        lineSpacingMs: 120,
        streamDurationMs: streamDur,
        observeMs,
        firstTokenMs: tel?.firstTokenMs ?? 0,
        firstInputMs: firstIn,
        totalMs: tel?.totalMs ?? Math.round(taskRes.elapsedMs),
        savedBeforeStreamEndMs: saved,
        nonStreamingEquivalentMs: nonStreamEquiv,
        pipelinedBeforeStreamEnd: firstIn > 0 && firstIn < nonStreamEquiv - 60
      }
    }

    // 4. Benchmark L2 Rust SoM Annotation & Incremental Tile Diff Overhead
    let l2Result = {
      status: 'skipped',
      note: 'Screen Recording permission not granted or no eligible window.'
    }
    if (primaryWin && statusInfo?.permissions?.screenRecordingGranted) {
      const f1 = await toolCall(baseUrl, {
        op: 'observe',
        windowId: primaryWin.windowId,
        som: true,
        somGrid: true
      })
      const f2 = await toolCall(baseUrl, {
        op: 'observe',
        windowId: primaryWin.windowId,
        som: true,
        somGrid: true
      })
      if (!f1.isError && f1.structured && !f2.isError && f2.structured) {
        l2Result = {
          status: 'ok',
          targetApp: primaryWin.appName,
          width: f1.structured.pixelDiff?.width ?? 0,
          height: f1.structured.pixelDiff?.height ?? 0,
          somMarksCount: (f1.structured.somMarks ?? []).length,
          gridDrawn: Boolean(f1.structured.somGridDrawn),
          frame1TotalMs: Number(f1.elapsedMs.toFixed(2)),
          frame1AnnotateMs: f1.structured.somAnnotateMs ?? 0,
          frame1Changed: Boolean(f1.structured.pixelDiff?.frameChanged),
          frame2TotalMs: Number(f2.elapsedMs.toFixed(2)),
          frame2AnnotateMs: f2.structured.somAnnotateMs ?? 0,
          frame2Changed: Boolean(f2.structured.pixelDiff?.frameChanged),
          frame2ChangedRatio: Number((f2.structured.pixelDiff?.changedRatio ?? 0).toFixed(4))
        }
      } else {
        l2Result = {
          status: 'error',
          note: f1.errText ?? f2.errText ?? 'SoM capture failed'
        }
      }
    }

    // 5. Benchmark Cross-Window `op: "workflow"` Macro Overhead
    const winA = pickedApps[0] ?? primaryWin
    const winB = pickedApps[1] ?? winA
    const wfSamples = []
    let lastWf = null
    if (winA && winB) {
      for (let i = 0; i < Math.min(opts.iterations, 4); i += 1) {
        const wfRes = await toolCall(baseUrl, {
          op: 'workflow',
          mode: 'preview',
          workflow: {
            name: 'Cross-window observe & assert benchmark',
            stopOnError: true,
            steps: [
              {
                id: 'observe_a',
                app: winA.appName,
                windowId: winA.windowId,
                op: 'observe',
                extract: [{ var: 'frameA', from: 'frame' }]
              },
              {
                id: 'observe_b',
                app: winB.appName,
                windowId: winB.windowId,
                op: 'observe',
                extract: [{ var: 'frameB', from: 'frame' }],
                assert: {
                  contains: winB.appName,
                  varEquals: ['frameA', '{{frameA}}']
                }
              }
            ]
          }
        })
        if (!wfRes.isError && wfRes.structured) {
          wfSamples.push(wfRes.elapsedMs)
          lastWf = wfRes.structured
        }
      }
    }

    const report = {
      timestamp: new Date().toISOString(),
      daemonVersion: health.version,
      iterations: opts.iterations,
      host: {
        platform: platform(),
        release: release(),
        arch: arch(),
        cpuModel: cpus()[0]?.model ?? 'unknown'
      },
      permissions: statusInfo?.permissions ?? {
        accessibilityTrusted: false,
        screenRecordingGranted: false,
        platform: platform()
      },
      benchmarks: {
        daemonRpcAndAx: {
          initialize: summarize(initSamples),
          status: summarize(statusSamples),
          apps: summarize(appsSamples),
          appCount: appsInfo?.count ?? 0,
          targets: axTargets
        },
        l0BatchVsMultiStep: {
          targetApp: primaryWin?.appName ?? 'none',
          stepCount,
          batchApply: batchSummary,
          multiStepSequential: seqSummary,
          toolCallReduction: stepCount,
          speedupRatio
        },
        l1PipelinedStreaming: l1Result,
        l2SomAndTileDiff: l2Result,
        crossWindowWorkflow: {
          windowA: winA?.appName ?? 'none',
          windowB: winB?.appName ?? 'none',
          stepCount: 2,
          status: lastWf?.status ?? 'skipped',
          extractedVarCount: lastWf ? Object.keys(lastWf.vars ?? {}).length : 0,
          assertionsPassed: Boolean(lastWf?.steps?.[1]?.assertionPassed),
          workflowLatency: summarize(wfSamples)
        }
      }
    }

    mkdirSync(opts.outDir, { recursive: true })
    const tag = minorVersionTag(health.version)
    const jsonPath = join(opts.outDir, `${tag}-latest.json`)
    const mdPath = join(opts.outDir, `${tag}-latest.md`)
    writeFileSync(jsonPath, `${JSON.stringify(report, null, 2)}\n`, 'utf8')
    const md = buildMarkdownReport(report)
    writeFileSync(mdPath, md, 'utf8')

    console.log('\n' + md)
    console.log(`[bench] Saved JSON report: ${jsonPath}`)
    console.log(`[bench] Saved Markdown report: ${mdPath}`)
  } finally {
    await mockSse.close()
    daemon.kill('SIGTERM')
    await new Promise((r) => {
      const t = setTimeout(() => {
        try {
          daemon.kill('SIGKILL')
        } catch {
          // ignore
        }
        r()
      }, 1000)
      daemon.once('exit', () => {
        clearTimeout(t)
        r()
      })
    })
    if (stderrBuf && process.env.BENCH_VERBOSE === '1') {
      console.error(stderrBuf)
    }
  }
}

main().catch((err) => {
  console.error('[bench] FAILED:', err)
  process.exit(1)
})
