import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  chmodSync,
  cpSync,
  createReadStream,
  createWriteStream,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync
} from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { dirname, join, posix, resolve } from 'node:path'

export const EXPECTED_BUNDLE_VERSION = '0.9.1'
export const DEFAULT_RELEASE_BASE_URL =
  'https://github.com/Fishkiller111/orca-skyglide/releases/download'
export const BUNDLE_VERSION_FILE = 'bundle-version.json'
export const DAEMON_BINARY_NAME = 'skyglide-daemon'
export const OVERLAY_APP_NAME = 'SkyGlide Overlay.app'
export const OVERLAY_EXECUTABLE_REL = join('Contents', 'MacOS', 'SkyGlideOverlay')

export interface BundleVersionMarker {
  version: string
  sha256: string
  installedAt: string
}

export type BootstrapProgressStatus =
  | 'checking'
  | 'downloading'
  | 'verifying'
  | 'extracting'
  | 'ready'
  | 'error'

export interface BootstrapProgress {
  status: BootstrapProgressStatus
  stage: string
  bytesDownloaded?: number
  totalBytes?: number
  percent?: number
  message: string
}

export interface BootstrapOptions {
  version?: string
  cacheDir?: string
  releaseBaseUrl?: string
  verifySignature?: boolean
  signal?: AbortSignal
  onProgress?: (progress: BootstrapProgress) => void
}

export interface BootstrapResult {
  daemonPath: string
  overlayPath: string | null
  version: string
  sha256: string
  installedAt: string
}

export interface InstalledBundleCheck {
  daemonPath: string | null
  overlayPath: string | null
  installedVersion: string | null
  isLocalDevBuild: boolean
  upToDate: boolean
}

export function defaultBinCacheDir(): string {
  return join(homedir(), 'Library', 'Caches', 'orca-skyglide', 'bin')
}

export function archiveFileName(version: string): string {
  return `skyglide-macos-arm64-v${version}.tar.gz`
}

export function isLoopbackHostname(hostname: string): boolean {
  const normalized = hostname.trim().toLowerCase()
  return normalized === '127.0.0.1' || normalized === 'localhost' || normalized === '[::1]'
}

export function validateReleaseBaseUrl(rawUrl: string): string {
  const trimmed = rawUrl.trim()
  if (!trimmed) {
    throw new Error('Release base URL must be non-empty')
  }
  let parsed: URL
  try {
    parsed = new URL(trimmed)
  } catch {
    throw new Error(`Invalid release base URL: ${rawUrl}`)
  }

  if (parsed.username || parsed.password) {
    throw new Error('Release base URL must not contain embedded credentials')
  }

  if (parsed.protocol === 'https:') {
    return trimmed.replace(/\/+$/, '')
  }

  if (parsed.protocol === 'http:' && isLoopbackHostname(parsed.hostname)) {
    return trimmed.replace(/\/+$/, '')
  }

  throw new Error(
    `Insecure release URL rejected (${parsed.protocol}//${parsed.hostname}): only https:// release URLs are allowed`
  )
}

export function parseSha256Sums(content: string, expectedFile: string): string {
  const lines = content.split(/\r?\n/)
  for (const rawLine of lines) {
    const line = rawLine.trim()
    if (!line || line.startsWith('#')) continue
    const match = line.match(/^([a-fA-F0-9]{64})\s+\*?(.+)$/)
    if (!match) continue
    const digest = match[1].toLowerCase()
    const fileField = match[2].trim().replace(/^\.\//, '')
    if (fileField === expectedFile) {
      return digest
    }
  }
  throw new Error(`SHA256SUMS.txt does not contain an entry for ${expectedFile}`)
}

export async function computeFileSha256(filePath: string): Promise<string> {
  return new Promise<string>((resolveHash, rejectHash) => {
    const hash = createHash('sha256')
    const stream = createReadStream(filePath)
    stream.on('data', (chunk) => {
      hash.update(chunk)
    })
    stream.on('error', rejectHash)
    stream.on('end', () => {
      resolveHash(hash.digest('hex'))
    })
  })
}

export function readBundleVersionMarker(
  cacheDir: string = defaultBinCacheDir()
): BundleVersionMarker | null {
  const markerPath = join(cacheDir, BUNDLE_VERSION_FILE)
  if (!existsSync(markerPath)) {
    return null
  }
  try {
    const raw = JSON.parse(readFileSync(markerPath, 'utf8')) as Partial<BundleVersionMarker>
    if (
      typeof raw.version === 'string' &&
      raw.version.trim().length > 0 &&
      typeof raw.sha256 === 'string' &&
      typeof raw.installedAt === 'string'
    ) {
      return {
        version: raw.version.trim(),
        sha256: raw.sha256.trim(),
        installedAt: raw.installedAt.trim()
      }
    }
    return null
  } catch {
    return null
  }
}

export function checkInstalledBundle(options?: {
  cacheDir?: string
  expectedVersion?: string
}): InstalledBundleCheck {
  const cacheDir = options?.cacheDir ?? defaultBinCacheDir()
  const expectedVersion = options?.expectedVersion ?? EXPECTED_BUNDLE_VERSION
  const daemonCandidate = join(cacheDir, DAEMON_BINARY_NAME)
  const overlayCandidate = join(cacheDir, OVERLAY_APP_NAME, OVERLAY_EXECUTABLE_REL)

  const hasDaemon = existsSync(daemonCandidate)
  const hasOverlay = existsSync(overlayCandidate)
  const marker = readBundleVersionMarker(cacheDir)
  const plist = join(cacheDir, OVERLAY_APP_NAME, 'Contents', 'Info.plist')
  const overlayVersion = existsSync(plist)
    ? readFileSync(plist, 'utf8').match(/<key>CFBundleShortVersionString<\/key>\s*<string>([^<]+)<\/string>/)?.[1]
    : null
  const compatible = hasOverlay && overlayVersion === expectedVersion

  if (!hasDaemon) {
    return {
      daemonPath: null,
      overlayPath: hasOverlay ? overlayCandidate : null,
      installedVersion: marker?.version ?? null,
      isLocalDevBuild: false,
      upToDate: false
    }
  }

  // Locally compiled binaries installed via `make build-all` have no bundle-version.json marker.
  if (!marker) {
    return {
      daemonPath: daemonCandidate,
      overlayPath: hasOverlay ? overlayCandidate : null,
      installedVersion: null,
      isLocalDevBuild: true,
      upToDate: compatible
    }
  }

  return {
    daemonPath: daemonCandidate,
    overlayPath: hasOverlay ? overlayCandidate : null,
    installedVersion: marker.version,
    isLocalDevBuild: false,
    upToDate: compatible && marker.version === expectedVersion
  }
}

function isRelativePathInsideRoot(baseRelDir: string, linkTarget: string): boolean {
  if (!linkTarget || linkTarget.startsWith('/') || linkTarget.includes('\0')) {
    return false
  }
  const normalized = posix.normalize(posix.join(baseRelDir, linkTarget))
  if (normalized === '..' || normalized.startsWith('../') || normalized.startsWith('/')) {
    return false
  }
  return true
}

export function verifyTarArchiveSafe(archivePath: string): string[] {
  const listOut = execFileSync('tar', ['-tzf', archivePath], {
    encoding: 'utf8',
    maxBuffer: 8 * 1024 * 1024,
    stdio: ['ignore', 'pipe', 'pipe']
  })
  const entries = listOut
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0)

  if (entries.length === 0) {
    throw new Error('Release archive is empty')
  }

  for (const entry of entries) {
    if (entry.includes('\0') || entry.includes('\\')) {
      throw new Error(`Unsafe tar entry rejected: ${entry}`)
    }
    if (entry.startsWith('/')) {
      throw new Error(`Absolute tar entry path rejected: ${entry}`)
    }
    const segments = entry.split('/')
    if (segments.some((seg) => seg === '..')) {
      throw new Error(`Tar path traversal entry rejected: ${entry}`)
    }
  }

  // Inspect verbose listing to block special devices and escaping symlinks / hardlinks.
  const verboseOut = execFileSync('tar', ['-tvzf', archivePath], {
    encoding: 'utf8',
    maxBuffer: 8 * 1024 * 1024,
    stdio: ['ignore', 'pipe', 'pipe']
  })
  for (const rawLine of verboseOut.split(/\r?\n/)) {
    const line = rawLine.trim()
    if (!line) continue
    const modeChar = line[0]
    if (modeChar === 'b' || modeChar === 'c' || modeChar === 'p') {
      throw new Error(`Special device tar entry rejected: ${line}`)
    }
    if (modeChar === 'l' || modeChar === 'h') {
      const arrowMatch = line.match(/\s([^\s]+)\s+->\s+(.+)$/)
      const hardMatch = line.match(/\s([^\s]+)\s+link to\s+(.+)$/)
      const match = arrowMatch ?? hardMatch
      if (!match) {
        throw new Error(`Unparseable link tar entry rejected: ${line}`)
      }
      const entryPath = match[1].replace(/^\.\//, '')
      const linkTarget = match[2].trim()
      const baseDir = modeChar === 'h' ? '.' : posix.dirname(entryPath)
      if (!isRelativePathInsideRoot(baseDir, linkTarget)) {
        throw new Error(`Tar link escaping staging root rejected: ${entryPath} -> ${linkTarget}`)
      }
    }
  }

  return entries
}

export function verifyAndEnsureCodesign(targetPath: string, deep = false): void {
  const verifyArgs = deep
    ? ['--verify', '--deep', '--strict', targetPath]
    : ['--verify', '--strict', targetPath]
  try {
    execFileSync('codesign', verifyArgs, {
      stdio: ['ignore', 'pipe', 'pipe']
    })
    return
  } catch {
    // Fall back to strict ad-hoc signing only if the binary lacks a valid signature.
  }

  const signArgs = deep
    ? ['--force', '--deep', '--sign', '-', targetPath]
    : ['--force', '--sign', '-', targetPath]
  execFileSync('codesign', signArgs, {
    stdio: ['ignore', 'pipe', 'pipe']
  })
  execFileSync('codesign', verifyArgs, {
    stdio: ['ignore', 'pipe', 'pipe']
  })
}

async function downloadFileWithProgress(
  url: string,
  destPath: string,
  signal: AbortSignal | undefined,
  onChunk: (bytesDownloaded: number, totalBytes?: number) => void
): Promise<void> {
  const resp = await fetch(url, {
    redirect: 'follow',
    signal
  })
  if (!resp.ok) {
    throw new Error(`Download failed (${resp.status} ${resp.statusText}) for ${url}`)
  }
  if (!resp.body) {
    throw new Error(`Empty response body for ${url}`)
  }

  const contentLengthHeader = resp.headers.get('content-length')
  const totalBytes =
    contentLengthHeader && /^\d+$/.test(contentLengthHeader)
      ? Number(contentLengthHeader)
      : undefined

  const writer = createWriteStream(destPath, { mode: 0o600 })
  let bytesDownloaded = 0

  try {
    const reader = resp.body.getReader()
    while (true) {
      const { done, value } = await reader.read()
      if (done) break
      if (value && value.byteLength > 0) {
        bytesDownloaded += value.byteLength
        if (!writer.write(Buffer.from(value))) {
          await new Promise<void>((res, rej) => {
            writer.once('drain', res)
            writer.once('error', rej)
          })
        }
        onChunk(bytesDownloaded, totalBytes)
      }
    }
    await new Promise<void>((res, rej) => {
      writer.end((err?: Error | null) => (err ? rej(err) : res()))
    })
  } catch (err) {
    writer.destroy()
    throw err
  }
}

function moveIntoPlace(sourcePath: string, destPath: string): void {
  try {
    renameSync(sourcePath, destPath)
  } catch (err) {
    const code = (err as NodeJS.ErrnoException)?.code
    if (code !== 'EXDEV') throw err
    cpSync(sourcePath, destPath, { recursive: true, force: true })
    rmSync(sourcePath, { recursive: true, force: true })
  }
}

function atomicInstallFile(sourceFile: string, destFile: string, mode: number): void {
  const tmpDest = `${destFile}.new.${process.pid}.${Date.now()}`
  try {
    cpSync(sourceFile, tmpDest, { force: true })
    chmodSync(tmpDest, mode)
    renameSync(tmpDest, destFile)
  } catch (err) {
    rmSync(tmpDest, { force: true })
    throw err
  }
}

function atomicInstallDirectory(sourceDir: string, destDir: string): void {
  const stamp = `${process.pid}.${Date.now()}`
  const newDest = `${destDir}.new.${stamp}`
  const oldDest = `${destDir}.old.${stamp}`
  let movedOld = false

  try {
    rmSync(newDest, { recursive: true, force: true })
    moveIntoPlace(sourceDir, newDest)

    if (existsSync(destDir)) {
      renameSync(destDir, oldDest)
      movedOld = true
    }
    renameSync(newDest, destDir)
    if (movedOld) {
      rmSync(oldDest, { recursive: true, force: true })
    }
  } catch (err) {
    rmSync(newDest, { recursive: true, force: true })
    if (movedOld && !existsSync(destDir) && existsSync(oldDest)) {
      try {
        renameSync(oldDest, destDir)
      } catch {
        // Best-effort rollback
      }
    }
    throw err
  }
}

function locateExtractedPayload(extractDir: string): {
  daemonSrc: string
  overlayAppSrc: string | null
} {
  const directDaemon = join(extractDir, DAEMON_BINARY_NAME)
  const directOverlay = join(extractDir, OVERLAY_APP_NAME)
  if (existsSync(directDaemon) && statSync(directDaemon).isFile()) {
    return {
      daemonSrc: directDaemon,
      overlayAppSrc: existsSync(directOverlay) ? directOverlay : null
    }
  }

  throw new Error(
    `Extracted archive is missing required binary ${DAEMON_BINARY_NAME} at archive root`
  )
}

export async function bootstrapBinaries(options: BootstrapOptions = {}): Promise<BootstrapResult> {
  const version = (options.version ?? EXPECTED_BUNDLE_VERSION).trim()
  const cacheDir = resolve(options.cacheDir ?? defaultBinCacheDir())
  const rawBaseUrl =
    options.releaseBaseUrl ?? process.env.SKYGLIDE_RELEASE_BASE_URL ?? DEFAULT_RELEASE_BASE_URL
  const verifySignature = options.verifySignature ?? process.platform === 'darwin'
  const emit = (progress: BootstrapProgress) => {
    options.onProgress?.(progress)
  }

  emit({
    status: 'checking',
    stage: 'checking',
    percent: 0,
    message: `Checking release manifest for SkyGlide v${version}`
  })

  const baseUrl = validateReleaseBaseUrl(rawBaseUrl)
  const archiveName = archiveFileName(version)
  const releasePrefix = `${baseUrl}/v${version}`
  const sumsUrl = `${releasePrefix}/SHA256SUMS.txt`
  const archiveUrl = `${releasePrefix}/${archiveName}`

  const cacheParent = dirname(cacheDir)
  mkdirSync(cacheParent, { recursive: true })
  let stagingDir: string
  try {
    stagingDir = mkdtempSync(join(cacheParent, '.skyglide-staging-'))
  } catch {
    stagingDir = mkdtempSync(join(tmpdir(), 'skyglide-staging-'))
  }
  chmodSync(stagingDir, 0o700)

  try {
    emit({
      status: 'downloading',
      stage: 'downloading_checksums',
      percent: 5,
      message: `Fetching SHA256SUMS.txt for v${version}`
    })

    const sumsResp = await fetch(sumsUrl, {
      redirect: 'follow',
      signal: options.signal
    })
    if (!sumsResp.ok) {
      throw new Error(
        `Failed to fetch SHA256SUMS.txt (${sumsResp.status} ${sumsResp.statusText}) from ${sumsUrl}`
      )
    }
    const sumsText = await sumsResp.text()
    const expectedSha256 = parseSha256Sums(sumsText, archiveName)

    const archivePath = join(stagingDir, archiveName)
    emit({
      status: 'downloading',
      stage: 'downloading_archive',
      bytesDownloaded: 0,
      percent: 10,
      message: `Downloading ${archiveName}`
    })

    await downloadFileWithProgress(
      archiveUrl,
      archivePath,
      options.signal,
      (bytesDownloaded, totalBytes) => {
        const ratio =
          totalBytes && totalBytes > 0 ? Math.min(1, bytesDownloaded / totalBytes) : undefined
        const percent = ratio !== undefined ? Math.round(10 + ratio * 60) : undefined
        emit({
          status: 'downloading',
          stage: 'downloading_archive',
          bytesDownloaded,
          totalBytes,
          percent,
          message:
            totalBytes && totalBytes > 0
              ? `Downloading ${archiveName} (${Math.round(ratio! * 100)}%)`
              : `Downloading ${archiveName} (${Math.round(bytesDownloaded / 1024)} KB)`
        })
      }
    )

    emit({
      status: 'verifying',
      stage: 'verifying_sha256',
      percent: 75,
      message: `Verifying SHA-256 digest of ${archiveName}`
    })

    const actualSha256 = await computeFileSha256(archivePath)
    if (actualSha256 !== expectedSha256) {
      throw new Error(
        `SHA-256 verification failed for ${archiveName}: expected ${expectedSha256}, got ${actualSha256}`
      )
    }

    emit({
      status: 'verifying',
      stage: 'verifying_archive',
      percent: 82,
      message: `Inspecting archive entries for path safety`
    })
    verifyTarArchiveSafe(archivePath)

    const extractDir = join(stagingDir, 'extract')
    mkdirSync(extractDir, { recursive: true, mode: 0o700 })

    emit({
      status: 'extracting',
      stage: 'extracting',
      percent: 88,
      message: `Extracting ${archiveName}`
    })

    execFileSync('tar', ['-xzf', archivePath, '-C', extractDir], {
      stdio: ['ignore', 'pipe', 'pipe']
    })

    const { daemonSrc, overlayAppSrc } = locateExtractedPayload(extractDir)
    chmodSync(daemonSrc, 0o755)

    const overlayExecSrc = overlayAppSrc ? join(overlayAppSrc, OVERLAY_EXECUTABLE_REL) : null
    if (overlayExecSrc && existsSync(overlayExecSrc)) {
      chmodSync(overlayExecSrc, 0o755)
    }

    if (verifySignature) {
      emit({
        status: 'verifying',
        stage: 'verifying_signature',
        percent: 93,
        message: 'Verifying macOS code signatures'
      })
      verifyAndEnsureCodesign(daemonSrc, false)
      if (overlayAppSrc) {
        verifyAndEnsureCodesign(overlayAppSrc, true)
      }
    }

    mkdirSync(cacheDir, { recursive: true })
    const finalDaemonPath = join(cacheDir, DAEMON_BINARY_NAME)
    const finalOverlayAppPath = join(cacheDir, OVERLAY_APP_NAME)
    const finalOverlayExecPath = join(finalOverlayAppPath, OVERLAY_EXECUTABLE_REL)

    atomicInstallFile(daemonSrc, finalDaemonPath, 0o755)
    if (overlayAppSrc) {
      atomicInstallDirectory(overlayAppSrc, finalOverlayAppPath)
    }

    const installedAt = new Date().toISOString()
    const marker: BundleVersionMarker = {
      version,
      sha256: actualSha256,
      installedAt
    }
    const markerTmp = join(cacheDir, `.${BUNDLE_VERSION_FILE}.tmp.${process.pid}`)
    writeFileSync(markerTmp, `${JSON.stringify(marker, null, 2)}\n`, 'utf8')
    renameSync(markerTmp, join(cacheDir, BUNDLE_VERSION_FILE))

    emit({
      status: 'ready',
      stage: 'ready',
      percent: 100,
      message: `SkyGlide v${version} binaries ready`
    })

    return {
      daemonPath: finalDaemonPath,
      overlayPath: existsSync(finalOverlayExecPath) ? finalOverlayExecPath : null,
      version,
      sha256: actualSha256,
      installedAt
    }
  } finally {
    rmSync(stagingDir, { recursive: true, force: true })
  }
}
