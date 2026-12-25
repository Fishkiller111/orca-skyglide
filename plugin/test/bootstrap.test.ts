import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync
} from 'node:fs'
import http from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { assert, describe, test } from 'orca/testing'
import {
  archiveFileName,
  bootstrapBinaries,
  BUNDLE_VERSION_FILE,
  checkInstalledBundle,
  DAEMON_BINARY_NAME,
  OVERLAY_APP_NAME,
  OVERLAY_EXECUTABLE_REL,
  parseSha256Sums,
  readBundleVersionMarker,
  validateReleaseBaseUrl,
  verifyTarArchiveSafe,
  type BootstrapProgress
} from '../src/bootstrap.ts'

async function startFixtureServer(
  routes: Record<string, { status?: number; body: Buffer | string; contentType?: string }>
): Promise<{ baseUrl: string; close: () => Promise<void> }> {
  const server = http.createServer((req, res) => {
    const key = (req.url ?? '').split('?')[0]
    const route = routes[key]
    if (!route) {
      res.writeHead(404, { 'Content-Type': 'text/plain' })
      res.end('Not found')
      return
    }
    const payload = typeof route.body === 'string' ? Buffer.from(route.body, 'utf8') : route.body
    res.writeHead(route.status ?? 200, {
      'Content-Type': route.contentType ?? 'application/octet-stream',
      'Content-Length': String(payload.byteLength)
    })
    res.end(payload)
  })

  await new Promise<void>((resolve) => {
    server.listen(0, '127.0.0.1', () => resolve())
  })
  const addr = server.address()
  if (!addr || typeof addr === 'string') {
    throw new Error('Failed to bind local test server')
  }
  return {
    baseUrl: `http://127.0.0.1:${addr.port}`,
    close: () =>
      new Promise<void>((resolve) => {
        server.close(() => resolve())
      })
  }
}

function sha256Hex(buf: Buffer): string {
  return createHash('sha256').update(buf).digest('hex')
}

function createGoodArchive(workDir: string, version: string): { archivePath: string; archiveBytes: Buffer } {
  const payloadDir = join(workDir, 'payload')
  const overlayBinDir = join(payloadDir, OVERLAY_APP_NAME, 'Contents', 'MacOS')
  mkdirSync(overlayBinDir, { recursive: true })

  const daemonFile = join(payloadDir, DAEMON_BINARY_NAME)
  writeFileSync(daemonFile, '#!/bin/sh\necho skyglide-daemon-mock\n', 'utf8')
  chmodSync(daemonFile, 0o755)

  const overlayExec = join(payloadDir, OVERLAY_APP_NAME, OVERLAY_EXECUTABLE_REL)
  writeFileSync(overlayExec, '#!/bin/sh\necho skyglide-overlay-mock\n', 'utf8')
  chmodSync(overlayExec, 0o755)
  writeFileSync(
    join(payloadDir, OVERLAY_APP_NAME, 'Contents', 'Info.plist'),
    '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleShortVersionString</key><string>' + version + '</string></dict></plist>\n',
    'utf8'
  )

  const archivePath = join(workDir, archiveFileName(version))
  execFileSync('tar', ['-czf', archivePath, '-C', payloadDir, DAEMON_BINARY_NAME, OVERLAY_APP_NAME])
  return { archivePath, archiveBytes: readFileSync(archivePath) }
}

describe('SkyGlide binary bootstrap', () => {
  test('validates release base URLs strictly (HTTPS or loopback HTTP only)', () => {
    assert.equal(
      validateReleaseBaseUrl('https://github.com/Fishkiller111/orca-skyglide/releases/download/'),
      'https://github.com/Fishkiller111/orca-skyglide/releases/download'
    )
    assert.equal(validateReleaseBaseUrl('http://127.0.0.1:8787/releases/'), 'http://127.0.0.1:8787/releases')
    assert.equal(validateReleaseBaseUrl('http://localhost:9000'), 'http://localhost:9000')

    assert.throws(
      () => validateReleaseBaseUrl('http://example.com/releases'),
      /Insecure release URL rejected/
    )
    assert.throws(
      () => validateReleaseBaseUrl('http://192.168.1.10/releases'),
      /Insecure release URL rejected/
    )
    assert.throws(
      () => validateReleaseBaseUrl('file:///tmp/releases'),
      /Insecure release URL rejected/
    )
    assert.throws(
      () => validateReleaseBaseUrl('https://user:pass@github.com/releases'),
      /embedded credentials/
    )
  })

  test('happy path: downloads over local HTTP, verifies SHA-256, extracts atomically, and writes bundle-version.json', async () => {
    const workDir = mkdtempSync(join(tmpdir(), 'skyglide-bs-ok-'))
    const cacheDir = join(workDir, 'cache', 'bin')
    const version = '1.0.0'
    const archiveName = archiveFileName(version)
    const { archiveBytes } = createGoodArchive(workDir, version)
    const expectedHash = sha256Hex(archiveBytes)

    const server = await startFixtureServer({
      [`/v${version}/SHA256SUMS.txt`]: {
        body: `${expectedHash}  ${archiveName}\n`,
        contentType: 'text/plain'
      },
      [`/v${version}/${archiveName}`]: {
        body: archiveBytes,
        contentType: 'application/gzip'
      }
    })

    try {
      const stages: string[] = []
      const progressEvents: BootstrapProgress[] = []

      const res = await bootstrapBinaries({
        version,
        cacheDir,
        releaseBaseUrl: server.baseUrl,
        verifySignature: false,
        onProgress: (ev) => {
          progressEvents.push(ev)
          stages.push(ev.stage)
        }
      })

      assert.equal(res.version, version)
      assert.equal(res.sha256, expectedHash)
      assert.ok(existsSync(res.daemonPath))
      assert.ok(res.overlayPath && existsSync(res.overlayPath))
      assert.ok(existsSync(join(cacheDir, BUNDLE_VERSION_FILE)))

      const marker = readBundleVersionMarker(cacheDir)
      assert.ok(marker)
      assert.equal(marker.version, version)
      assert.equal(marker.sha256, expectedHash)

      const check = checkInstalledBundle({ cacheDir, expectedVersion: version })
      assert.equal(check.upToDate, true)
      assert.equal(check.isLocalDevBuild, false)
      assert.equal(check.installedVersion, version)

      assert.ok(stages.includes('checking'))
      assert.ok(stages.includes('downloading_checksums'))
      assert.ok(stages.includes('downloading_archive'))
      assert.ok(stages.includes('verifying_sha256'))
      assert.ok(stages.includes('verifying_archive'))
      assert.ok(stages.includes('extracting'))
      assert.equal(stages[stages.length - 1], 'ready')
      assert.equal(progressEvents[progressEvents.length - 1]?.percent, 100)
    } finally {
      await server.close()
      rmSync(workDir, { recursive: true, force: true })
    }
  })

  test('corrupted SHA-256 checksum is strictly rejected BEFORE extraction', async () => {
    const workDir = mkdtempSync(join(tmpdir(), 'skyglide-bs-badhash-'))
    const cacheDir = join(workDir, 'cache', 'bin')
    const version = '1.0.0'
    const archiveName = archiveFileName(version)
    const { archiveBytes } = createGoodArchive(workDir, version)
    const wrongHash = '0'.repeat(64)

    const server = await startFixtureServer({
      [`/v${version}/SHA256SUMS.txt`]: {
        body: `${wrongHash}  ${archiveName}\n`,
        contentType: 'text/plain'
      },
      [`/v${version}/${archiveName}`]: {
        body: archiveBytes,
        contentType: 'application/gzip'
      }
    })

    try {
      let failedMsg = ''
      try {
        await bootstrapBinaries({
          version,
          cacheDir,
          releaseBaseUrl: server.baseUrl,
          verifySignature: false
        })
      } catch (err) {
        failedMsg = err instanceof Error ? err.message : String(err)
      }
      assert.ok(failedMsg.includes('SHA-256 verification failed'), `unexpected error: ${failedMsg}`)
      assert.equal(existsSync(join(cacheDir, DAEMON_BINARY_NAME)), false)
      assert.equal(existsSync(join(cacheDir, BUNDLE_VERSION_FILE)), false)
    } finally {
      await server.close()
      rmSync(workDir, { recursive: true, force: true })
    }
  })

  test('rejects tar archive containing path traversal (../evil) or escaping symlink before extraction', async () => {
    const workDir = mkdtempSync(join(tmpdir(), 'skyglide-bs-zipslip-'))
    const cacheDir = join(workDir, 'cache', 'bin')
    const version = '1.0.0'
    const archiveName = archiveFileName(version)

    // Craft a tar.gz containing a `../evil.txt` entry using python3 tarfile (deterministic & portable on macOS)
    const traversalTar = join(workDir, 'traversal.tar.gz')
    execFileSync('python3', [
      '-c',
      `
import io, tarfile, sys
with tarfile.open(sys.argv[1], 'w:gz') as tf:
    data = b'owned'
    ti = tarfile.TarInfo('../evil.txt')
    ti.size = len(data)
    tf.addfile(ti, io.BytesIO(data))
`,
      traversalTar
    ])
    const traversalBytes = readFileSync(traversalTar)
    const traversalHash = sha256Hex(traversalBytes)

    // Direct verifier check
    assert.throws(() => verifyTarArchiveSafe(traversalTar), /path traversal/i)

    // Also test escaping symlink
    const symDir = join(workDir, 'symroot')
    mkdirSync(symDir, { recursive: true })
    symlinkSync('/etc/passwd', join(symDir, 'escape-link'))
    const symTar = join(workDir, 'symlink-escape.tar.gz')
    execFileSync('tar', ['-czf', symTar, '-C', symDir, 'escape-link'])
    assert.throws(() => verifyTarArchiveSafe(symTar), /escaping staging root/i)

    // End-to-end bootstrap rejects traversal archive even with matching SHA-256
    const server = await startFixtureServer({
      [`/v${version}/SHA256SUMS.txt`]: {
        body: `${traversalHash}  ${archiveName}\n`,
        contentType: 'text/plain'
      },
      [`/v${version}/${archiveName}`]: {
        body: traversalBytes,
        contentType: 'application/gzip'
      }
    })

    try {
      let errMsg = ''
      try {
        await bootstrapBinaries({
          version,
          cacheDir,
          releaseBaseUrl: server.baseUrl,
          verifySignature: false
        })
      } catch (err) {
        errMsg = err instanceof Error ? err.message : String(err)
      }
      assert.ok(/path traversal/i.test(errMsg), `expected path traversal error, got: ${errMsg}`)
      assert.equal(existsSync(join(workDir, 'cache', 'evil.txt')), false)
      assert.equal(existsSync(join(cacheDir, BUNDLE_VERSION_FILE)), false)
    } finally {
      await server.close()
      rmSync(workDir, { recursive: true, force: true })
    }
  })

  test('rejects non-HTTPS non-loopback release URL during bootstrapBinaries', async () => {
    const workDir = mkdtempSync(join(tmpdir(), 'skyglide-bs-url-'))
    try {
      let errMsg = ''
      try {
        await bootstrapBinaries({
          version: '1.0.0',
          cacheDir: join(workDir, 'bin'),
          releaseBaseUrl: 'http://evil.example.com/releases',
          verifySignature: false
        })
      } catch (err) {
        errMsg = err instanceof Error ? err.message : String(err)
      }
      assert.ok(errMsg.includes('Insecure release URL rejected'), `unexpected error: ${errMsg}`)
    } finally {
      rmSync(workDir, { recursive: true, force: true })
    }
  })

  test('parseSha256Sums parses standard shasum formats and rejects missing entries', () => {
    const hash = 'a'.repeat(64)
    assert.equal(parseSha256Sums(`${hash}  skyglide-macos-arm64-v1.0.0.tar.gz\n`, 'skyglide-macos-arm64-v1.0.0.tar.gz'), hash)
    assert.equal(parseSha256Sums(`${hash.toUpperCase()} *./skyglide-macos-arm64-v1.0.0.tar.gz`, 'skyglide-macos-arm64-v1.0.0.tar.gz'), hash)
    assert.throws(() => parseSha256Sums(`${hash}  other.tar.gz\n`, 'skyglide-macos-arm64-v1.0.0.tar.gz'))
  })
})
