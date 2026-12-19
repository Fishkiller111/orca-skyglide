#!/usr/bin/env node
/**
 * Standalone Node 22+ plugin verification script for GitHub Actions CI & local checks.
 * Validates:
 *   1. plugin/orca-plugin.json schema, version alignment, and asset existence/size budgets
 *   2. 100% 5-language (en, zh-CN, zh-TW, es, ru) key & placeholder parity in plugin/src/i18n.ts
 *   3. Security & integrity invariants of plugin/src/bootstrap.ts (URL validation, SHA-256, zip-slip)
 */

import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs'
import http from 'node:http'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { MESSAGES, SUPPORTED_LOCALES, resolveLocale } from '../plugin/src/i18n.ts'
import {
  archiveFileName,
  bootstrapBinaries,
  DAEMON_BINARY_NAME,
  OVERLAY_APP_NAME,
  OVERLAY_EXECUTABLE_REL,
  parseSha256Sums,
  validateReleaseBaseUrl,
  verifyTarArchiveSafe
} from '../plugin/src/bootstrap.ts'

const HERE = dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = resolve(HERE, '..')
const PLUGIN_DIR = join(REPO_ROOT, 'plugin')

// 1. Manifest & version parity checks
const manifest = JSON.parse(readFileSync(join(PLUGIN_DIR, 'orca-plugin.json'), 'utf8'))
const pkg = JSON.parse(readFileSync(join(PLUGIN_DIR, 'package.json'), 'utf8'))
const cargoToml = readFileSync(join(REPO_ROOT, 'daemon', 'Cargo.toml'), 'utf8')
const cargoVersion = cargoToml.match(/^version\s*=\s*"([^"]+)"/m)?.[1]

assert.equal(manifest.manifestVersion, 2, 'manifestVersion must be 2')
assert.equal(manifest.execution, 'trusted-worker', 'execution must be trusted-worker')
assert.equal(manifest.id, 'skyglide', 'id must be skyglide')
assert.equal(manifest.license, 'MIT', 'license must be MIT')
assert.equal(manifest.version, cargoVersion, `plugin version (${manifest.version}) must match daemon/Cargo.toml (${cargoVersion})`)
assert.equal(pkg.version, manifest.version, `plugin/package.json (${pkg.version}) must match orca-plugin.json (${manifest.version})`)

for (const rel of [manifest.icon, manifest.main, manifest.cover?.path, ...(manifest.screenshots ?? []).map((s) => s.path)]) {
  if (!rel) continue
  const full = join(PLUGIN_DIR, rel)
  assert.ok(existsSync(full), `manifest asset missing: plugin/${rel}`)
}
if (manifest.cover?.path) {
  const coverBytes = statSync(join(PLUGIN_DIR, manifest.cover.path)).size
  assert.ok(coverBytes <= 1024 * 1024, `cover image exceeds 1024 KB: ${coverBytes} bytes`)
}
for (const shot of manifest.screenshots ?? []) {
  const shotBytes = statSync(join(PLUGIN_DIR, shot.path)).size
  assert.ok(shotBytes <= 1536 * 1024, `screenshot ${shot.path} exceeds 1536 KB: ${shotBytes} bytes`)
}
console.log(`[ci-check-plugin] Manifest v${manifest.version} & assets OK`)

// 2. 5-language i18n parity check
const enKeys = Object.keys(MESSAGES.en)
assert.ok(enKeys.length >= 100, `expected >= 100 i18n keys, got ${enKeys.length}`)
const extractPlaceholders = (s) => Array.from(s.matchAll(/\{([a-zA-Z0-9_]+)\}/g), (m) => m[1]).sort()

for (const loc of SUPPORTED_LOCALES) {
  const cat = MESSAGES[loc]
  assert.deepEqual(Object.keys(cat).sort(), [...enKeys].sort(), `key mismatch in locale ${loc}`)
  for (const key of enKeys) {
    assert.ok(typeof cat[key] === 'string' && cat[key].trim().length > 0, `empty i18n value: ${loc}.${key}`)
    assert.deepEqual(extractPlaceholders(cat[key]), extractPlaceholders(MESSAGES.en[key]), `placeholder mismatch: ${loc}.${key}`)
  }
}
assert.equal(resolveLocale('auto', 'zh-Hans-CN'), 'zh-CN')
assert.equal(resolveLocale('auto', 'zh-Hant-TW'), 'zh-TW')
assert.equal(resolveLocale('auto', 'es-ES'), 'es')
assert.equal(resolveLocale('auto', 'ru-RU'), 'ru')
console.log(`[ci-check-plugin] 5-language i18n parity OK (${enKeys.length} keys × ${SUPPORTED_LOCALES.length} locales)`)

// 3. Bootstrap security & end-to-end checks
assert.throws(() => validateReleaseBaseUrl('http://example.com/releases'), /Insecure release URL rejected/)
assert.equal(validateReleaseBaseUrl('https://github.com/Fishkiller111/orca-skyglide/releases/download/'), 'https://github.com/Fishkiller111/orca-skyglide/releases/download')
assert.equal(parseSha256Sums(`${'a'.repeat(64)}  foo.tar.gz\n`, 'foo.tar.gz'), 'a'.repeat(64))

const workDir = mkdtempSync(join(tmpdir(), 'skyglide-ci-bs-'))
try {
  const payloadDir = join(workDir, 'payload')
  mkdirSync(join(payloadDir, OVERLAY_APP_NAME, 'Contents', 'MacOS'), { recursive: true })
  writeFileSync(join(payloadDir, DAEMON_BINARY_NAME), '#!/bin/sh\necho ok\n')
  chmodSync(join(payloadDir, DAEMON_BINARY_NAME), 0o755)
  writeFileSync(join(payloadDir, OVERLAY_APP_NAME, OVERLAY_EXECUTABLE_REL), '#!/bin/sh\necho ok\n')
  chmodSync(join(payloadDir, OVERLAY_APP_NAME, OVERLAY_EXECUTABLE_REL), 0o755)

  const archiveName = archiveFileName(manifest.version)
  const archivePath = join(workDir, archiveName)
  execFileSync('tar', ['-czf', archivePath, '-C', payloadDir, DAEMON_BINARY_NAME, OVERLAY_APP_NAME])
  verifyTarArchiveSafe(archivePath)
  const archiveBytes = readFileSync(archivePath)
  const hash = createHash('sha256').update(archiveBytes).digest('hex')

  const server = http.createServer((req, res) => {
    if (req.url === `/v${manifest.version}/SHA256SUMS.txt`) {
      res.writeHead(200, { 'Content-Type': 'text/plain' })
      res.end(`${hash}  ${archiveName}\n`)
      return
    }
    if (req.url === `/v${manifest.version}/${archiveName}`) {
      res.writeHead(200, { 'Content-Type': 'application/gzip', 'Content-Length': String(archiveBytes.byteLength) })
      res.end(archiveBytes)
      return
    }
    res.writeHead(404)
    res.end('Not found')
  })
  await new Promise((r) => server.listen(0, '127.0.0.1', r))
  const port = server.address().port

  try {
    const cacheDir = join(workDir, 'cache', 'bin')
    const res = await bootstrapBinaries({
      version: manifest.version,
      cacheDir,
      releaseBaseUrl: `http://127.0.0.1:${port}`,
      verifySignature: false
    })
    assert.equal(res.sha256, hash)
    assert.ok(existsSync(res.daemonPath))
    assert.ok(res.overlayPath && existsSync(res.overlayPath))
  } finally {
    await new Promise((r) => server.close(r))
  }
  console.log('[ci-check-plugin] Bootstrap download/SHA-256/extract verification OK')
} finally {
  rmSync(workDir, { recursive: true, force: true })
}
