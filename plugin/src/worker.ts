import { execFileSync, spawn, type ChildProcess } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import {
  existsSync,
  lstatSync,
  mkdirSync,
  readFileSync,
  readlinkSync,
  symlinkSync,
  unlinkSync,
  writeFileSync
} from 'node:fs'
import { createServer } from 'node:net'
import { homedir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import type { OrcaWorkerApi } from 'orca/worker'
import {
  bootstrapBinaries,
  checkInstalledBundle,
  defaultBinCacheDir,
  EXPECTED_BUNDLE_VERSION,
  readBundleVersionMarker
} from './bootstrap.ts'
import type {
  AgentHandoffDelivery,
  AgentHandoffSummary,
  BootstrapState,
  DaemonConfigView,
  DaemonEventPayload,
  ExecutionMode,
  OverlayState,
  PendingApprovalInfo,
  PlannerProvider,
  QuickTaskResult,
  RealtimeProviderId,
  RunRecord,
  SavePlannerConfigInput,
  SaveRealtimeConfigInput,
  SaveSpeechConfigInput,
  SkillStatus,
  SkyGlideStateSnapshot,
  SpeechLanguage,
  StepOutcome,
  VoiceEngine,
  VoicePresetsSnapshot,
  VoiceSessionPhase,
  VoiceSessionState,
  WarmSessionState
} from './protocol.ts'

function asVoiceSessionPhase(value: unknown): VoiceSessionPhase {
  switch (value) {
    case 'closed':
    case 'connecting':
    case 'listening':
    case 'speaking':
    case 'transcribing':
    case 'thinking':
    case 'executing':
    case 'muted':
    case 'error':
      return value
    default:
      return 'closed'
  }
}

function defaultVoiceSession(): VoiceSessionState {
  return {
    open: false,
    phase: 'closed',
    partialText: null,
    finalText: null,
    presetLabel: null,
    bargeInCount: 0,
    updatedAtMs: 0
  }
}

function asAgentHandoffDelivery(value: unknown): AgentHandoffDelivery {
  if (value === 'active_chat' || value === 'session' || value === 'new_chat') {
    return value
  }
  return 'new_chat'
}

export function normalizeAgentHandoff(raw: unknown): AgentHandoffSummary | null {
  if (!raw || typeof raw !== 'object') return null
  const obj = raw as Record<string, unknown>
  const agent = typeof obj.agent === 'string' && obj.agent.trim().length > 0 ? obj.agent.trim() : ''
  const promptPreview = typeof obj.promptPreview === 'string' ? obj.promptPreview : ''
  if (!agent && !promptPreview) return null
  return {
    delivery: asAgentHandoffDelivery(obj.delivery),
    agent: agent || 'antigravity',
    sessionId: typeof obj.sessionId === 'string' ? obj.sessionId : null,
    chatTitle: typeof obj.chatTitle === 'string' ? obj.chatTitle : null,
    workspace: typeof obj.workspace === 'string' ? obj.workspace : null,
    workspacePath: typeof obj.workspacePath === 'string' ? obj.workspacePath : null,
    promptPreview,
    screenshotPath: typeof obj.screenshotPath === 'string' ? obj.screenshotPath : null,
    screenshotAttached: Boolean(obj.screenshotAttached),
    ocrAttached: Boolean(obj.ocrAttached),
    sourceApp: typeof obj.sourceApp === 'string' ? obj.sourceApp : null,
    workspaceFallback: Boolean(obj.workspaceFallback),
    fallbackReason: typeof obj.fallbackReason === 'string' ? obj.fallbackReason : null,
    handedOffAtMs: typeof obj.handedOffAtMs === 'number' ? obj.handedOffAtMs : Date.now()
  }
}

const SECRET_API_KEY = 'plannerApiKey'
const SECRET_SPEECH_API_KEY = 'speechApiKey'
const REALTIME_PROVIDERS: readonly RealtimeProviderId[] = ['qwen-omni', 'gemini-live', 'openai']
const STORAGE_VOICE_STATE = 'voiceState'
const STORAGE_VOICE_PRESET_ID = 'voicePresetId'
const STORAGE_SPEECH_LANGUAGE = 'speechLanguage'
const STORAGE_VOICE_ENGINE_OVERRIDE = 'voiceEngineOverride'
const MODE_ORDER: readonly ExecutionMode[] = ['preview', 'background', 'drive']

interface RealtimeProviderDefaults {
  presetId: string
  provider: RealtimeProviderId
  name: string
  subtitle: string
  defaultUrl: string
  defaultModel: string
  models: string[]
  defaultVoice: string
  voices: string[]
  dialect: 'openai-realtime' | 'gemini-live'
  sampleRateIn: number
  sampleRateOut: number
}

const REALTIME_DEFAULTS: Record<RealtimeProviderId, RealtimeProviderDefaults> = {
  'qwen-omni': {
    presetId: 'realtime-qwen-omni',
    provider: 'qwen-omni',
    name: 'Qwen-Omni Realtime',
    subtitle: 'Alibaba DashScope full-duplex · Chinese/bilingual excellence · Mainland direct',
    defaultUrl: 'wss://dashscope.aliyuncs.com/api-ws/v1/realtime',
    defaultModel: 'qwen3-omni-flash-realtime',
    models: ['qwen3-omni-flash-realtime', 'qwen-omni-turbo-realtime', 'qwen2.5-omni-7b'],
    defaultVoice: 'Cherry',
    voices: ['Cherry', 'Chelsie', 'Ethan', 'Serena'],
    dialect: 'openai-realtime',
    sampleRateIn: 16000,
    sampleRateOut: 24000
  },
  'gemini-live': {
    presetId: 'realtime-gemini-live',
    provider: 'gemini-live',
    name: 'Google Gemini Live',
    subtitle: 'Ultra-low-cost multimodal native audio full-duplex',
    defaultUrl:
      'wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent',
    defaultModel: 'models/gemini-2.5-flash-native-audio-preview-12-2025',
    models: [
      'gemini-3.8-live',
      'gemini-3.8-live-extended-thinking',
      'gemini-live-duplex-1',
      'gemini-live-1',
      'models/gemini-2.5-flash-native-audio-preview-12-2025'
    ],
    defaultVoice: 'Aoede',
    voices: ['Aoede', 'Puck', 'Charon', 'Kore', 'Fenrir'],
    dialect: 'gemini-live',
    sampleRateIn: 16000,
    sampleRateOut: 24000
  },
  openai: {
    presetId: 'realtime-openai',
    provider: 'openai',
    name: 'OpenAI Realtime',
    subtitle: 'Flagship full-duplex speech-to-speech & desktop tool calling',
    defaultUrl: 'wss://api.openai.com/v1/realtime',
    defaultModel: 'gpt-realtime-mini',
    models: [
      'gpt-realtime-2.1',
      'gpt-live-1.1',
      'gpt-realtime-2',
      'gpt-realtime-mini',
      'gpt-live-1'
    ],
    defaultVoice: 'marin',
    voices: ['marin', 'alloy', 'ash', 'coral', 'verse'],
    dialect: 'openai-realtime',
    sampleRateIn: 24000,
    sampleRateOut: 24000
  }
}

function realtimeSecretKey(provider: RealtimeProviderId): string {
  return `realtimeApiKey:${provider}`
}

function asRealtimeProvider(value: unknown): RealtimeProviderId | null {
  if (typeof value !== 'string') return null
  const lower = value.trim().toLowerCase()
  if (lower === 'qwen-omni' || lower === 'realtime-qwen-omni' || lower === 'qwen') {
    return 'qwen-omni'
  }
  if (lower === 'gemini-live' || lower === 'realtime-gemini-live' || lower === 'gemini') {
    return 'gemini-live'
  }
  if (lower === 'openai' || lower === 'realtime-openai' || lower === 'openai-realtime') {
    return 'openai'
  }
  return null
}

function isLoopbackRealtimeEndpoint(url?: string | null): boolean {
  if (!url) return false
  const lower = url.trim().toLowerCase()
  return (
    lower.startsWith('http://127.0.0.1') ||
    lower.startsWith('https://127.0.0.1') ||
    lower.startsWith('ws://127.0.0.1') ||
    lower.startsWith('wss://127.0.0.1') ||
    lower.startsWith('http://localhost') ||
    lower.startsWith('https://localhost') ||
    lower.startsWith('ws://localhost') ||
    lower.startsWith('wss://localhost') ||
    lower.startsWith('http://[::1]') ||
    lower.startsWith('ws://[::1]')
  )
}

function defaultRealtimeKeyStatus(): Record<RealtimeProviderId, boolean> {
  return {
    'qwen-omni': false,
    'gemini-live': false,
    openai: false
  }
}

interface RealtimeProviderOverride {
  baseUrl?: string
  model?: string
  voice?: string
}

interface PersistedVoiceState {
  voiceEngine: VoiceEngine
  voicePresetId: string
  speechBaseUrl: string
  speechModel: string
  speechLanguage: SpeechLanguage
  speechModelPath?: string | null
  activeVoiceLabel?: string | null
  realtimeProvider?: RealtimeProviderId | null
  realtimeBaseUrl?: string | null
  realtimeModel?: string | null
  realtimeVoice?: string | null
  realtimeAudioOutput?: boolean
  realtimeOverrides?: Partial<Record<RealtimeProviderId, RealtimeProviderOverride>>
}

interface SettingsSnapshot {
  port: number
  defaultMode: ExecutionMode
  plannerProvider: PlannerProvider
  plannerBaseUrl: string
  plannerModel: string
  daemonPath: string
  autoDownloadBinaries: boolean
  enableVisionFallback: boolean
  enableSomGrid: boolean
  interactiveApproval: boolean
  yieldOnMouseMove: boolean
  overlayEnabled: boolean
  voiceEngine: VoiceEngine
  speechBaseUrl: string
  speechModel: string
}

let activeController: WorkerRuntime | null = null

function expandHome(input: string): string {
  if (input.startsWith('~/')) {
    return join(homedir(), input.slice(2))
  }
  return input
}

function asMode(value: unknown): ExecutionMode {
  if (value === 'background' || value === 'drive' || value === 'preview') {
    return value
  }
  return 'preview'
}

function asProvider(value: unknown): PlannerProvider {
  if (
    value === 'auto' ||
    value === 'antigravity-cli' ||
    value === 'claude-cli' ||
    value === 'codex-cli' ||
    value === 'gemini-cli' ||
    value === 'openai-compatible'
  ) {
    return value
  }
  return 'auto'
}

function asWarmState(value: unknown): WarmSessionState {
  if (
    value === 'disabled' ||
    value === 'cold' ||
    value === 'warming' ||
    value === 'warm' ||
    value === 'busy' ||
    value === 'error'
  ) {
    return value
  }
  return 'disabled'
}

function asVoiceEngine(value: unknown): VoiceEngine {
  if (
    value === 'local-whisper' ||
    value === 'openai-compatible' ||
    value === 'cloud-realtime' ||
    value === 'apple'
  ) {
    return value
  }
  return 'apple'
}

function asSpeechLanguage(value: unknown): SpeechLanguage {
  if (
    value === 'auto' ||
    value === 'zh-CN' ||
    value === 'zh-TW' ||
    value === 'en' ||
    value === 'es' ||
    value === 'ru'
  ) {
    return value
  }
  if (typeof value === 'string') {
    const lower = value.trim().replace(/_/g, '-').toLowerCase()
    if (lower.startsWith('zh')) {
      return lower.includes('tw') || lower.includes('hant') || lower.includes('hk')
        ? 'zh-TW'
        : 'zh-CN'
    }
    if (lower.startsWith('en')) return 'en'
    if (lower.startsWith('es')) return 'es'
    if (lower.startsWith('ru')) return 'ru'
  }
  return 'auto'
}

function buildFallbackVoicePresets(
  config: DaemonConfigView,
  hasSpeechApiKey: boolean,
  realtimeKeyStatus: Record<RealtimeProviderId, boolean> = defaultRealtimeKeyStatus(),
  realtimeOverrides: Partial<Record<RealtimeProviderId, RealtimeProviderOverride>> = {}
): VoicePresetsSnapshot {
  const activeRealtimeProvider = asRealtimeProvider(config.realtimeProvider) ?? 'qwen-omni'
  const activeId =
    config.voicePresetId && config.voicePresetId.trim().length > 0
      ? config.voicePresetId
      : config.voiceEngine === 'apple'
        ? 'apple-speech'
        : config.voiceEngine === 'local-whisper'
          ? 'whisper-large-v3-turbo-q5_0'
          : config.voiceEngine === 'cloud-realtime'
            ? REALTIME_DEFAULTS[activeRealtimeProvider].presetId
            : 'cloud-custom'
  const lang = asSpeechLanguage(config.speechLanguage)
  const modelsDir = join(homedir(), 'Library', 'Caches', 'orca-skyglide', 'models', 'asr')

  const realtimePresetItems = REALTIME_PROVIDERS.map((providerId) => {
    const spec = REALTIME_DEFAULTS[providerId]
    const override = realtimeOverrides[providerId]
    const isActiveProvider = config.realtimeProvider === providerId
    const baseUrl =
      (isActiveProvider ? config.realtimeBaseUrl : undefined) ||
      override?.baseUrl ||
      spec.defaultUrl
    const modelId =
      (isActiveProvider ? config.realtimeModel : undefined) ||
      override?.model ||
      spec.defaultModel
    const voice =
      (isActiveProvider ? config.realtimeVoice : undefined) ||
      override?.voice ||
      spec.defaultVoice
    return {
      id: spec.presetId,
      tab: 'cloud' as const,
      kind: 'cloud-realtime' as const,
      engine: 'cloud-realtime' as const,
      name: spec.name,
      subtitle: spec.subtitle,
      badge: 'realtime',
      quality: 'excellent' as const,
      sizeBytes: 0,
      status:
        realtimeKeyStatus[providerId] || isLoopbackRealtimeEndpoint(baseUrl)
          ? ('ready' as const)
          : ('needs_api_key' as const),
      active: activeId === spec.presetId,
      downloadable: false,
      deletable: false,
      requiresApiKey: true,
      baseUrl,
      modelId,
      provider: providerId,
      voice,
      voices: spec.voices,
      models: spec.models,
      dialect: spec.dialect,
      sampleRateIn: spec.sampleRateIn,
      sampleRateOut: spec.sampleRateOut
    }
  })

  return {
    activePresetId: activeId,
    activeVoiceLabel: config.activeVoiceLabel ?? 'Apple SpeechAnalyzer',
    voiceEngine: config.voiceEngine,
    speechLanguage: lang,
    discoveredCount: 0,
    modelsDir,
    presets: [
      {
        id: 'apple-speech',
        tab: 'local',
        kind: 'apple-speech',
        engine: 'apple',
        name: 'Apple SpeechAnalyzer',
        subtitle: 'macOS on-device speech recognition (zero download)',
        badge: 'system',
        quality: 'good',
        sizeBytes: 0,
        status: 'ready',
        active: activeId === 'apple-speech',
        downloadable: false,
        deletable: false,
        requiresApiKey: false
      },
      {
        id: 'whisper-large-v3-turbo-q5_0',
        tab: 'local',
        kind: 'local-whisper',
        engine: 'local-whisper',
        name: 'Whisper Large v3 Turbo',
        subtitle: 'Fast multilingual Apple Silicon Metal model (99 languages)',
        badge: 'metal',
        quality: 'excellent',
        sizeBytes: 574041195,
        status: 'not_downloaded',
        active: activeId === 'whisper-large-v3-turbo-q5_0',
        downloadable: true,
        deletable: false,
        requiresApiKey: false,
        fileName: 'ggml-large-v3-turbo-q5_0.bin',
        modelId: 'ggml-large-v3-turbo-q5_0.bin'
      },
      {
        id: 'whisper-small-q5_1',
        tab: 'local',
        kind: 'local-whisper',
        engine: 'local-whisper',
        name: 'Whisper Small',
        subtitle: 'Balanced multilingual offline Metal model',
        badge: 'metal',
        quality: 'good',
        sizeBytes: 190085487,
        status: 'not_downloaded',
        active: activeId === 'whisper-small-q5_1',
        downloadable: true,
        deletable: false,
        requiresApiKey: false,
        fileName: 'ggml-small-q5_1.bin',
        modelId: 'ggml-small-q5_1.bin'
      },
      {
        id: 'whisper-tiny-q5_1',
        tab: 'local',
        kind: 'local-whisper',
        engine: 'local-whisper',
        name: 'Whisper Tiny',
        subtitle: 'Ultra-lightweight fast offline trial model',
        badge: 'metal',
        quality: 'basic',
        sizeBytes: 32152673,
        status: 'not_downloaded',
        active: activeId === 'whisper-tiny-q5_1',
        downloadable: true,
        deletable: false,
        requiresApiKey: false,
        fileName: 'ggml-tiny-q5_1.bin',
        modelId: 'ggml-tiny-q5_1.bin'
      },
      ...realtimePresetItems,
      {
        id: 'cloud-groq-whisper-v3-turbo',
        tab: 'cloud',
        kind: 'cloud-openai',
        engine: 'openai-compatible',
        name: 'Groq Whisper Large v3 Turbo',
        subtitle: 'Ultra-fast hosted Whisper Large v3 Turbo via Groq',
        badge: 'cloud',
        quality: 'excellent',
        sizeBytes: 0,
        status: hasSpeechApiKey ? 'ready' : 'needs_api_key',
        active: activeId === 'cloud-groq-whisper-v3-turbo',
        downloadable: false,
        deletable: false,
        requiresApiKey: true,
        baseUrl: 'https://api.groq.com/openai/v1',
        modelId: 'whisper-large-v3-turbo'
      },
      {
        id: 'cloud-openai-gpt4o-mini-transcribe',
        tab: 'cloud',
        kind: 'cloud-openai',
        engine: 'openai-compatible',
        name: 'OpenAI GPT-4o Mini Transcribe',
        subtitle: 'High-accuracy multilingual cloud transcription',
        badge: 'cloud',
        quality: 'excellent',
        sizeBytes: 0,
        status: hasSpeechApiKey ? 'ready' : 'needs_api_key',
        active: activeId === 'cloud-openai-gpt4o-mini-transcribe',
        downloadable: false,
        deletable: false,
        requiresApiKey: true,
        baseUrl: 'https://api.openai.com/v1',
        modelId: 'gpt-4o-mini-transcribe'
      },
      {
        id: 'cloud-openai-whisper-1',
        tab: 'cloud',
        kind: 'cloud-openai',
        engine: 'openai-compatible',
        name: 'OpenAI Whisper-1',
        subtitle: 'Standard OpenAI hosted Whisper endpoint',
        badge: 'cloud',
        quality: 'good',
        sizeBytes: 0,
        status: hasSpeechApiKey ? 'ready' : 'needs_api_key',
        active: activeId === 'cloud-openai-whisper-1',
        downloadable: false,
        deletable: false,
        requiresApiKey: true,
        baseUrl: 'https://api.openai.com/v1',
        modelId: 'whisper-1'
      },
      {
        id: 'cloud-custom',
        tab: 'cloud',
        kind: 'cloud-openai',
        engine: 'openai-compatible',
        name: 'Custom OpenAI-Compatible',
        subtitle: 'Bring your own /v1/audio/transcriptions endpoint',
        badge: 'custom',
        quality: 'good',
        sizeBytes: 0,
        status: 'ready',
        active: activeId === 'cloud-custom',
        downloadable: false,
        deletable: false,
        requiresApiKey: false,
        baseUrl: config.speechBaseUrl,
        modelId: config.speechModel
      }
    ]
  }
}

function isUsableLocaleTag(value?: string | null): value is string {
  if (typeof value !== 'string') return false
  const cleaned = value.trim().split(/[.@]/)[0]?.toLowerCase() ?? ''
  return cleaned.length > 0 && cleaned !== 'c' && cleaned !== 'posix'
}

function isEnglishLocaleTag(value: string): boolean {
  const cleaned = value.trim().split(/[.@]/)[0]?.replace(/_/g, '-').toLowerCase() ?? ''
  return cleaned === 'en' || cleaned.startsWith('en-')
}

function readMacOSAppleLanguage(): string | null {
  if (process.platform !== 'darwin') return null
  try {
    const out = execFileSync('defaults', ['read', '-g', 'AppleLanguages'], {
      encoding: 'utf8',
      timeout: 800,
      stdio: ['ignore', 'pipe', 'ignore']
    })
    const match = out.match(/\(\s*"?([A-Za-z0-9_-]+)"?/)
    const tag = match?.[1]?.trim()
    return isUsableLocaleTag(tag) ? tag : null
  } catch {
    return null
  }
}

export function detectHostLocale(): string {
  const lcAll = process.env.LC_ALL
  if (isUsableLocaleTag(lcAll)) {
    return lcAll.trim()
  }

  const envLocale = [process.env.LC_MESSAGES, process.env.LANG].find(isUsableLocaleTag)?.trim()
  if (envLocale && !isEnglishLocaleTag(envLocale)) {
    return envLocale
  }

  const macLocale = readMacOSAppleLanguage()
  if (macLocale) {
    return macLocale
  }

  if (envLocale) {
    return envLocale
  }

  try {
    const intlLocale = Intl.DateTimeFormat().resolvedOptions().locale
    if (isUsableLocaleTag(intlLocale)) {
      return intlLocale
    }
  } catch {
    // Ignore Intl errors
  }

  return 'en-US'
}

export function resolveDevSiblingDaemonBinary(): string | null {
  const candidates: string[] = []
  try {
    const here = dirname(fileURLToPath(import.meta.url))
    const repoRoot = resolve(here, '..', '..')
    candidates.push(join(repoRoot, 'daemon', 'target', 'release', 'skyglide-daemon'))
    candidates.push(join(repoRoot, 'daemon', 'target', 'debug', 'skyglide-daemon'))
  } catch {
    // Fallback if import.meta.url is virtual
  }

  candidates.push(resolve(process.cwd(), '..', 'daemon', 'target', 'release', 'skyglide-daemon'))
  candidates.push(resolve(process.cwd(), 'daemon', 'target', 'release', 'skyglide-daemon'))

  for (const candidate of candidates) {
    if (existsSync(candidate)) {
      return candidate
    }
  }
  return null
}

export function resolveDaemonBinary(customPath?: string): string | null {
  if (customPath && customPath.trim().length > 0) {
    const expanded = expandHome(customPath.trim())
    if (existsSync(expanded)) {
      return expanded
    }
  }
  const cached = checkInstalledBundle()
  if (cached.daemonPath && cached.upToDate) {
    return cached.daemonPath
  }
  const devSibling = resolveDevSiblingDaemonBinary()
  if (devSibling) {
    return devSibling
  }
  return cached.daemonPath
}

export function resolveOverlayBinary(): string | null {
  const candidates: string[] = [
    join(
      homedir(),
      'Library',
      'Caches',
      'orca-skyglide',
      'bin',
      'SkyGlide Overlay.app',
      'Contents',
      'MacOS',
      'SkyGlideOverlay'
    )
  ]

  try {
    const here = dirname(fileURLToPath(import.meta.url))
    const repoRoot = resolve(here, '..', '..')
    candidates.push(
      join(
        repoRoot,
        'overlay',
        'build',
        'SkyGlide Overlay.app',
        'Contents',
        'MacOS',
        'SkyGlideOverlay'
      )
    )
  } catch {
    // Fallback if import.meta.url is virtual
  }

  candidates.push(
    resolve(
      process.cwd(),
      '..',
      'overlay',
      'build',
      'SkyGlide Overlay.app',
      'Contents',
      'MacOS',
      'SkyGlideOverlay'
    )
  )
  candidates.push(
    resolve(
      process.cwd(),
      'overlay',
      'build',
      'SkyGlide Overlay.app',
      'Contents',
      'MacOS',
      'SkyGlideOverlay'
    )
  )

  for (const candidate of candidates) {
    if (!existsSync(candidate)) continue
    try {
      const plist = readFileSync(join(dirname(candidate), '..', 'Info.plist'), 'utf8')
      const version = plist.match(/<key>CFBundleShortVersionString<\/key>\s*<string>([^<]+)<\/string>/)?.[1]
      if (version === EXPECTED_BUNDLE_VERSION) return candidate
    } catch {
      // Missing or unreadable version metadata cannot establish compatibility.
    }
  }
  return null
}

export function resolveSkillSourceDir(): string | null {
  const candidates: string[] = []
  if (process.env.SKYGLIDE_SKILL_SOURCE_DIR?.trim()) {
    candidates.push(expandHome(process.env.SKYGLIDE_SKILL_SOURCE_DIR.trim()))
  }
  try {
    const here = dirname(fileURLToPath(import.meta.url))
    candidates.push(resolve(here, '..', '..', 'skills', 'skyglide'))
    candidates.push(resolve(here, '..', 'skills', 'skyglide'))
  } catch {
    // Fallback if import.meta.url is virtual
  }
  candidates.push(resolve(process.cwd(), 'skills', 'skyglide'))
  candidates.push(resolve(process.cwd(), '..', 'skills', 'skyglide'))

  for (const candidate of candidates) {
    if (existsSync(join(candidate, 'SKILL.md'))) {
      return candidate
    }
  }
  return null
}

function resolveSkillsDir(): string {
  const envDir = process.env.SKYGLIDE_SKILLS_DIR?.trim()
  if (envDir && envDir.length > 0) {
    return expandHome(envDir)
  }
  return join(homedir(), '.agents', 'skills')
}

function resolveCliBinDir(): string {
  const envDir = process.env.SKYGLIDE_BIN_DIR?.trim()
  if (envDir && envDir.length > 0) {
    return expandHome(envDir)
  }
  return join(homedir(), '.local', 'bin')
}

function isManagedCliSymlink(cliPath: string): boolean {
  try {
    const st = lstatSync(cliPath)
    if (!st.isSymbolicLink()) return false
    const target = readlinkSync(cliPath)
    return target.endsWith('skyglide-daemon') && !target.endsWith('/Contents/Helpers/skyglide-daemon')
  } catch {
    return false
  }
}

export function readSkillStatus(): SkillStatus {
  const skillsDir = resolveSkillsDir()
  const linkedPath = join(skillsDir, 'skyglide')
  const sourcePath = resolveSkillSourceDir()
  const cliDir = resolveCliBinDir()
  const cliPath = join(cliDir, 'skyglide')

  let installed = false
  let conflict: string | null = null

  try {
    const st = lstatSync(linkedPath)
    if (st.isSymbolicLink()) {
      if (existsSync(join(linkedPath, 'SKILL.md'))) {
        installed = true
      } else {
        conflict = `Broken symlink at ${linkedPath}`
      }
    } else {
      conflict = `Existing non-symlink path at ${linkedPath}`
    }
  } catch {
    // Not installed yet
  }

  let cliInstalled = false
  try {
    const cliSt = lstatSync(cliPath)
    if (cliSt.isSymbolicLink() && existsSync(cliPath)) {
      cliInstalled = true
    } else if (!cliSt.isSymbolicLink() && existsSync(cliPath)) {
      cliInstalled = true
    }
  } catch {
    cliInstalled = false
  }

  return {
    installed,
    linkedPath,
    sourcePath,
    cliInstalled,
    cliPath,
    conflict
  }
}

export function installSkillLink(daemonPath?: string | null): SkillStatus {
  const skillsDir = resolveSkillsDir()
  const linkedPath = join(skillsDir, 'skyglide')
  const sourcePath = resolveSkillSourceDir()
  const cliDir = resolveCliBinDir()
  const cliPath = join(cliDir, 'skyglide')

  if (!sourcePath) {
    return {
      installed: false,
      linkedPath,
      sourcePath: null,
      cliInstalled: false,
      cliPath,
      conflict: 'SkyGlide skill source directory (skills/skyglide/SKILL.md) not found'
    }
  }

  mkdirSync(skillsDir, { recursive: true })

  let existingIsSymlink = false
  let existingFound = false
  try {
    const st = lstatSync(linkedPath)
    existingFound = true
    existingIsSymlink = st.isSymbolicLink()
  } catch {
    existingFound = false
  }

  if (existingFound && !existingIsSymlink) {
    return {
      installed: false,
      linkedPath,
      sourcePath,
      cliInstalled: false,
      cliPath,
      conflict: `Refusing to overwrite non-symlink path at ${linkedPath}`
    }
  }

  if (existingIsSymlink) {
    if (readlinkSync(linkedPath).endsWith('/Contents/Resources/skills/skyglide')) {
      return { ...readSkillStatus(), conflict: 'Skill managed by SkyGlide.app' }
    }
    unlinkSync(linkedPath)
  }
  symlinkSync(sourcePath, linkedPath, 'dir')

  // Best-effort optional CLI shim (~/.local/bin/skyglide -> skyglide-daemon)
  const effectiveDaemon = daemonPath ?? resolveDaemonBinary()
  if (effectiveDaemon && existsSync(effectiveDaemon)) {
    try {
      mkdirSync(cliDir, { recursive: true })
      let cliExists = false
      try {
        lstatSync(cliPath)
        cliExists = true
      } catch {
        cliExists = false
      }
      if (!cliExists) {
        symlinkSync(effectiveDaemon, cliPath)
      } else if (isManagedCliSymlink(cliPath)) {
        unlinkSync(cliPath)
        symlinkSync(effectiveDaemon, cliPath)
      }
    } catch {
      // Optional CLI shim; never fail skill install if bin dir is read-only
    }
  }

  return readSkillStatus()
}

export function uninstallSkillLink(): SkillStatus {
  const skillsDir = resolveSkillsDir()
  const linkedPath = join(skillsDir, 'skyglide')
  const cliDir = resolveCliBinDir()
  const cliPath = join(cliDir, 'skyglide')

  try {
    const st = lstatSync(linkedPath)
    if (!st.isSymbolicLink()) {
      return {
        ...readSkillStatus(),
        conflict: `Refusing to remove non-symlink path at ${linkedPath}`
      }
    }
    if (readlinkSync(linkedPath).endsWith('/Contents/Resources/skills/skyglide')) {
      return { ...readSkillStatus(), conflict: 'Skill managed by SkyGlide.app' }
    }
    unlinkSync(linkedPath)
  } catch {
    // Already absent
  }

  try {
    if (isManagedCliSymlink(cliPath)) {
      unlinkSync(cliPath)
    }
  } catch {
    // Ignore CLI cleanup failure
  }

  return readSkillStatus()
}

export function nextLiveStepsState(
  currentSteps: StepOutcome[],
  currentRunId: string | null,
  incomingRunId: string | null,
  step: StepOutcome
): { liveSteps: StepOutcome[]; activeStepsRunId: string | null } {
  const runChanged =
    (incomingRunId !== null && currentRunId !== null && incomingRunId !== currentRunId) ||
    (incomingRunId !== null && currentRunId === null && currentSteps.length > 0)
  const restartedAtZero = step.index === 0 && currentSteps.length > 0
  const base = runChanged || restartedAtZero ? [] : currentSteps.slice(-49)
  return {
    liveSteps: [...base, step],
    activeStepsRunId: incomingRunId ?? currentRunId
  }
}

const ANSI_ESCAPE_RE = new RegExp(`${String.fromCharCode(27)}\\[[0-9;]*[A-Za-z]`, 'g')

function isSpawnDisabled(): boolean {
  return process.env.SKYGLIDE_NO_SPAWN === '1' || Boolean(process.env.ORCA_PLUGIN_CHECK_PANELS)
}

export function resolvePidDir(): string {
  const envDir = process.env.SKYGLIDE_PID_DIR?.trim()
  if (envDir && envDir.length > 0) {
    return expandHome(envDir)
  }
  return join(homedir(), 'Library', 'Caches', 'orca-skyglide')
}

export function daemonPidFilePath(port: number): string {
  return join(resolvePidDir(), `daemon-${port}.pid`)
}

export function overlayPidFilePath(port: number): string {
  return join(resolvePidDir(), `overlay-${port}.pid`)
}

function readPidFile(path: string): number | null {
  try {
    const raw = readFileSync(path, 'utf8').trim()
    if (!raw) return null
    const parsed = Number.parseInt(raw, 10)
    return Number.isInteger(parsed) && parsed > 1 ? parsed : null
  } catch {
    return null
  }
}

function writePidFile(path: string, pid: number | undefined): void {
  if (!pid || !Number.isInteger(pid) || pid <= 1) return
  try {
    mkdirSync(dirname(path), { recursive: true })
    writeFileSync(path, `${pid}\n`, 'utf8')
  } catch {
    // Best-effort PID tracking; never fail startup if cache dir is read-only
  }
}

function removePidFileIfMatches(path: string, expectedPid?: number | null): void {
  try {
    if (typeof expectedPid === 'number') {
      const current = readPidFile(path)
      if (current !== null && current !== expectedPid) {
        return
      }
    }
    unlinkSync(path)
  } catch {
    // Ignore if already removed
  }
}

function isPidAlive(pid: number): boolean {
  if (!Number.isInteger(pid) || pid <= 1) return false
  try {
    process.kill(pid, 0)
    return true
  } catch (err) {
    const code = (err as NodeJS.ErrnoException)?.code
    return code === 'EPERM'
  }
}

function readProcessComm(pid: number): string | null {
  if (process.platform === 'win32') return null
  try {
    const out = execFileSync('ps', ['-o', 'comm=', '-p', String(pid)], {
      encoding: 'utf8',
      timeout: 800,
      stdio: ['ignore', 'pipe', 'ignore']
    }).trim()
    return out.length > 0 ? out : null
  } catch {
    return null
  }
}

function readProcessArgs(pid: number): string | null {
  if (process.platform === 'win32') return null
  try {
    const out = execFileSync('ps', ['-o', 'args=', '-p', String(pid)], {
      encoding: 'utf8',
      timeout: 800,
      stdio: ['ignore', 'pipe', 'ignore']
    }).trim()
    return out.length > 0 ? out : null
  } catch {
    return null
  }
}

function findListeningPidsOnPort(port: number): number[] {
  if (process.platform === 'win32') return []
  try {
    const out = execFileSync('lsof', ['-nP', `-tiTCP:${port}`, '-sTCP:LISTEN'], {
      encoding: 'utf8',
      timeout: 1000,
      stdio: ['ignore', 'pipe', 'ignore']
    })
    const seen = new Set<number>()
    for (const line of out.split(/\r?\n/)) {
      const pid = Number.parseInt(line.trim(), 10)
      if (Number.isInteger(pid) && pid > 1) {
        seen.add(pid)
      }
    }
    return [...seen]
  } catch {
    return []
  }
}

function commandMatchesBinaryName(
  comm: string | null,
  args: string | null,
  binaryName: string,
  allowScriptWrapper: boolean
): boolean {
  if (comm) {
    const commBase = basename(comm.trim())
    if (commBase === binaryName) {
      return true
    }
  }
  if (allowScriptWrapper && args) {
    const tokens = args.trim().split(/\s+/)
    for (const token of tokens) {
      const cleaned = token.replace(/^['"]|['"]$/g, '')
      if (cleaned === binaryName || cleaned.endsWith(`/${binaryName}`)) {
        return true
      }
    }
  }
  return false
}

function isVerifiedSkyGlideDaemonPid(pid: number, allowScriptWrapper: boolean): boolean {
  if (!Number.isInteger(pid) || pid <= 1 || pid === process.pid) return false
  const comm = readProcessComm(pid)
  const args = allowScriptWrapper ? readProcessArgs(pid) : null
  return commandMatchesBinaryName(comm, args, 'skyglide-daemon', allowScriptWrapper)
}

function isVerifiedSkyGlideOverlayPid(pid: number): boolean {
  if (!Number.isInteger(pid) || pid <= 1 || pid === process.pid) return false
  const comm = readProcessComm(pid)
  const args = readProcessArgs(pid)
  return commandMatchesBinaryName(comm, args, 'SkyGlideOverlay', true)
}

async function isPortFree(port: number): Promise<boolean> {
  return new Promise<boolean>((resolveFree) => {
    const srv = createServer()
    srv.unref()
    srv.once('error', () => {
      resolveFree(false)
    })
    srv.once('listening', () => {
      srv.close(() => resolveFree(true))
    })
    try {
      srv.listen(port, '127.0.0.1')
    } catch {
      resolveFree(false)
    }
  })
}

interface HealthProbeResult {
  standalone?: boolean
  busy?: boolean
  reachable: boolean
  isSkyGlideDaemon: boolean
  pid: number | null
}

async function probeDaemonHealth(port: number, timeoutMs = 500): Promise<HealthProbeResult> {
  try {
    const resp = await fetch(`http://127.0.0.1:${port}/health`, {
      signal: AbortSignal.timeout(timeoutMs)
    })
    if (!resp.ok) {
      return { reachable: true, isSkyGlideDaemon: false, pid: null }
    }
    const body = (await resp.json().catch(() => null)) as Record<string, unknown> | null
    const isSkyGlide = body?.service === 'skyglide-daemon'
    const pid =
      typeof body?.pid === 'number' && Number.isInteger(body.pid) && body.pid > 1
        ? body.pid
        : null
    return { reachable: true, isSkyGlideDaemon: isSkyGlide, standalone: body?.standalone === true, busy: body?.busy === true, pid }
  } catch {
    return { reachable: false, isSkyGlideDaemon: false, pid: null }
  }
}

function cleanStderrLine(raw: string): string {
  const withoutAnsi = raw.replace(ANSI_ESCAPE_RE, '').trim()
  return withoutAnsi.length > 220 ? `${withoutAnsi.slice(0, 217)}...` : withoutAnsi
}

function formatDaemonExitError(
  code: number | null,
  signal: NodeJS.Signals | null,
  stderrTail: string[]
): string {
  const label = code ?? signal ?? 'unknown'
  const lastLine = stderrTail.length > 0 ? stderrTail[stderrTail.length - 1] : null
  return lastLine ? `daemon exited (${label}): ${lastLine}` : `daemon exited (${label})`
}

export interface ReclaimDaemonResult {
  status: 'free' | 'reclaimed' | 'occupied_by_other' | 'reclaim_failed'
  reclaimedPids: number[]
  occupierPid?: number
  occupierName?: string
  error?: string
}

export async function reclaimStaleDaemon(
  port: number,
  options?: {
    ownPid?: number | null
    log?: (msg: string) => void
  }
): Promise<ReclaimDaemonResult> {
  const ownPid = options?.ownPid ?? null
  const log = options?.log ?? (() => {})
  const pidPath = daemonPidFilePath(port)
  const recordedPid = readPidFile(pidPath)

  const health = await probeDaemonHealth(port, 500)
  if ((health.isSkyGlideDaemon && health.standalone) || (port === 17441 && !health.reachable && !(await isPortFree(port)))) {
    return { status: 'occupied_by_other', reclaimedPids: [], error: 'SkyGlide.app owns this port. Choose another plugin port.' }
  }
  if (health.isSkyGlideDaemon && health.busy) {
    return { status: 'occupied_by_other', reclaimedPids: [], error: 'SkyGlide has active work. Upgrade deferred.' }
  }
  const allListeningPids = findListeningPidsOnPort(port)
  const externalListeningPids = allListeningPids.filter(
    (pid) => pid !== process.pid && pid !== ownPid
  )

  if (!health.reachable && allListeningPids.length === 0) {
    if (await isPortFree(port)) {
      if (recordedPid && !isPidAlive(recordedPid)) {
        removePidFileIfMatches(pidPath, recordedPid)
      }
      return { status: 'free', reclaimedPids: [] }
    }
    return {
      status: 'occupied_by_other',
      reclaimedPids: [],
      occupierName: 'unknown',
      error: `Port ${port} is occupied by another process (unknown)`
    }
  }

  const candidateSet = new Set<number>(externalListeningPids)
  if (health.isSkyGlideDaemon) {
    if (
      recordedPid &&
      recordedPid !== process.pid &&
      recordedPid !== ownPid &&
      isPidAlive(recordedPid)
    ) {
      candidateSet.add(recordedPid)
    }
    if (
      health.pid &&
      health.pid !== process.pid &&
      health.pid !== ownPid &&
      isPidAlive(health.pid)
    ) {
      candidateSet.add(health.pid)
    }
  }

  const verifiedDaemonPids: number[] = []
  const otherPids: number[] = []

  for (const pid of candidateSet) {
    const allowWrapper = health.isSkyGlideDaemon || pid === recordedPid
    if (isVerifiedSkyGlideDaemonPid(pid, allowWrapper)) {
      verifiedDaemonPids.push(pid)
    } else if (externalListeningPids.includes(pid)) {
      otherPids.push(pid)
    }
  }

  // Never kill a non-skyglide process occupying the port
  if (verifiedDaemonPids.length === 0) {
    const occupierPid = otherPids[0] ?? allListeningPids[0]
    const rawComm = occupierPid ? readProcessComm(occupierPid) : null
    const processName = rawComm ? basename(rawComm) : 'unknown'
    return {
      status: 'occupied_by_other',
      reclaimedPids: [],
      occupierPid,
      occupierName: processName,
      error: `Port ${port} is occupied by another process (${processName})`
    }
  }

  log(
    `[lifecycle] Reclaiming stale skyglide-daemon on port ${port} (PID ${verifiedDaemonPids.join(', ')})`
  )
  for (const pid of verifiedDaemonPids) {
    try {
      process.kill(pid, 'SIGTERM')
    } catch {
      // Already exited
    }
  }

  const startedAt = Date.now()
  const killAfterMs = 1200
  const maxWaitMs = 2000
  let sentSigKill = false

  while (Date.now() - startedAt < maxWaitMs) {
    const allExited = verifiedDaemonPids.every((pid) => !isPidAlive(pid))
    if (allExited && (await isPortFree(port))) {
      for (const pid of verifiedDaemonPids) {
        removePidFileIfMatches(pidPath, pid)
      }
      return { status: 'reclaimed', reclaimedPids: verifiedDaemonPids }
    }

    if (!sentSigKill && Date.now() - startedAt >= killAfterMs) {
      sentSigKill = true
      for (const pid of verifiedDaemonPids) {
        if (isPidAlive(pid)) {
          log(
            `[lifecycle] Stale skyglide-daemon PID ${pid} did not exit on SIGTERM; sending SIGKILL`
          )
          try {
            process.kill(pid, 'SIGKILL')
          } catch {
            // Already exited
          }
        }
      }
    }

    await new Promise((r) => setTimeout(r, 60))
  }

  if (await isPortFree(port)) {
    for (const pid of verifiedDaemonPids) {
      removePidFileIfMatches(pidPath, pid)
    }
    return { status: 'reclaimed', reclaimedPids: verifiedDaemonPids }
  }

  return {
    status: 'reclaim_failed',
    reclaimedPids: verifiedDaemonPids,
    error: `Stale skyglide-daemon (PID ${verifiedDaemonPids.join(', ')}) did not release port ${port} within ${maxWaitMs}ms`
  }
}

export async function reclaimStaleOverlay(
  port: number,
  options?: {
    ownPid?: number | null
    log?: (msg: string) => void
  }
): Promise<number | null> {
  const ownPid = options?.ownPid ?? null
  const log = options?.log ?? (() => {})
  const pidPath = overlayPidFilePath(port)
  const recordedPid = readPidFile(pidPath)
  if (!recordedPid || recordedPid === process.pid || recordedPid === ownPid) {
    return null
  }
  if (!isPidAlive(recordedPid)) {
    removePidFileIfMatches(pidPath, recordedPid)
    return null
  }
  if (!isVerifiedSkyGlideOverlayPid(recordedPid)) {
    // PID was recycled by an unrelated process — never kill it!
    removePidFileIfMatches(pidPath, recordedPid)
    return null
  }

  log(`[lifecycle] Reclaiming stale SkyGlideOverlay (PID ${recordedPid}) for port ${port}`)
  try {
    process.kill(recordedPid, 'SIGTERM')
  } catch {
    removePidFileIfMatches(pidPath, recordedPid)
    return recordedPid
  }

  const startedAt = Date.now()
  let sentKill = false
  while (Date.now() - startedAt < 1000) {
    if (!isPidAlive(recordedPid)) {
      removePidFileIfMatches(pidPath, recordedPid)
      return recordedPid
    }
    if (!sentKill && Date.now() - startedAt >= 600) {
      sentKill = true
      try {
        process.kill(recordedPid, 'SIGKILL')
      } catch {
        // Ignore
      }
    }
    await new Promise((r) => setTimeout(r, 50))
  }
  removePidFileIfMatches(pidPath, recordedPid)
  return recordedPid
}

class WorkerRuntime {
  private readonly orca: OrcaWorkerApi
  private child: ChildProcess | null = null
  private daemonPort: number | null = null
  private overlayChild: ChildProcess | null = null
  private overlayPort: number | null = null
  private sseAbort: AbortController | null = null
  private bootstrapAbort: AbortController | null = null
  private bootstrapInFlight: Promise<string | null> | null = null
  private controlToken: string = randomBytes(24).toString('hex')
  private disposed = false
  private settingsSub: { dispose(): void } | null = null
  private processHooksInstalled = false
  private readonly handleProcessExit = (): void => {
    this.killChildrenSync()
  }
  private readonly handleProcessSigTerm = (): void => {
    this.handleTerminationSignal('SIGTERM')
  }
  private readonly handleProcessSigInt = (): void => {
    this.handleTerminationSignal('SIGINT')
  }
  private suppressingSettingsSync = 0
  private lastSettingsSnapshot: SettingsSnapshot | null = null
  private persistedVoiceState: PersistedVoiceState | null = null
  private activeStepsRunId: string | null = null
  private state: SkyGlideStateSnapshot

  constructor(orca: OrcaWorkerApi) {
    this.orca = orca
    const discoveredOverlay = resolveOverlayBinary()
    const installedMarker = readBundleVersionMarker(defaultBinCacheDir())
    this.state = {
      daemonState: 'stopped',
      daemonVersion: undefined,
      daemonPath: null,
      overlayState: discoveredOverlay ? 'stopped' : 'not_built',
      overlayPath: discoveredOverlay,
      bootstrapState: {
        status: installedMarker?.version === EXPECTED_BUNDLE_VERSION ? 'ready' : 'idle',
        installedVersion: installedMarker?.version ?? null,
        expectedVersion: EXPECTED_BUNDLE_VERSION,
        error: null
      },
      skillStatus: readSkillStatus(),
      mcpUrl: 'http://127.0.0.1:17420/mcp',
      uptimeMs: 0,
      lastError: null,
      hasApiKey: false,
      hasSpeechApiKey: false,
      realtimeKeyStatus: defaultRealtimeKeyStatus(),
      hostLocale: detectHostLocale(),
      permissions: {
        accessibilityTrusted: false,
        screenRecordingGranted: false,
        platform: process.platform
      },
      config: {
        host: '127.0.0.1',
        port: 17420,
        defaultMode: 'preview',
        plannerProvider: 'auto',
        resolvedPlannerProvider: 'antigravity-cli',
        accountLabel: null,
        plannerBaseUrl: 'https://api.openai.com/v1',
        plannerModel: 'gemini-4-hydrogen-low',
        configuredPlannerModel: '',
        availableModels: [],
        warmSessionState: 'cold',
        warmSessionTurns: 0,
        warmSessionError: null,
        plannerReady: false,
        reasoningEffort: null,
        timeoutMs: 45000,
        maxRounds: 4,
        enableVisionFallback: true,
        enableSomGrid: true,
        yieldOnMouseMove: true,
        blockSensitiveActions: true,
        interactiveApproval: true,
        approvalTimeoutMs: 30000,
        overlayEnabled: true,
        voiceEngine: 'apple',
        voicePresetId: 'apple-speech',
        speechLanguage: 'auto',
        speechBaseUrl: 'http://127.0.0.1:8000/v1',
        speechModel: 'Qwen3-ASR-0.6B',
        speechModelPath: null,
        activeVoiceLabel: 'Apple SpeechAnalyzer',
        speechHasApiKey: false,
        realtimeProvider: null,
        realtimeBaseUrl: null,
        realtimeModel: null,
        realtimeVoice: null,
        realtimeAudioOutput: true,
        realtimeHasApiKey: false
      },
      voicePresets: null,
      voiceSession: defaultVoiceSession(),
      lastHandoff: null,
      activeRun: null,
      pendingApproval: null,
      liveSteps: [],
      history: []
    }
  }

  private baseUrl(): string {
    return `http://127.0.0.1:${this.state.config.port}`
  }

  private authHeaders(extra?: Record<string, string>): Record<string, string> {
    return {
      Authorization: `Bearer ${this.controlToken}`,
      ...(extra ?? {})
    }
  }

  async init(): Promise<void> {
    this.installProcessHooks()
    this.registerCommands()
    this.registerPanelHandlers()

    const settings = await this.readSettings()
    this.lastSettingsSnapshot = settings
    await this.loadVoiceStorageIntoState(settings)
    this.applySettingsToLocalState(settings)
    this.state.hasApiKey = Boolean(await this.readApiKey())
    this.state.hasSpeechApiKey = Boolean(await this.readSpeechApiKey())
    this.state.config.speechHasApiKey = this.state.hasSpeechApiKey
    this.state.realtimeKeyStatus = await this.readRealtimeKeyStatus()
    const activeRtProvider = asRealtimeProvider(this.state.config.realtimeProvider)
    this.state.config.realtimeHasApiKey = activeRtProvider
      ? Boolean(this.state.realtimeKeyStatus[activeRtProvider])
      : false
    this.state.voicePresets = buildFallbackVoicePresets(
      this.state.config,
      this.state.hasSpeechApiKey,
      this.state.realtimeKeyStatus,
      this.persistedVoiceState?.realtimeOverrides ?? {}
    )

    this.settingsSub = this.orca.settings.onDidChange(() => {
      void this.onSettingsChanged()
    })

    if (isSpawnDisabled()) {
      this.state.daemonState = 'stopped'
      await this.updateStatusBar()
      return
    }

    await this.startDaemon(settings)
  }

  private registerCommands(): void {
    this.orca.commands.register('skyglide.stop', async () => {
      const res = await this.emergencyStop('stopped via Orca command')
      await this.notify(
        res.runId ? `SkyGlide stopped active run ${res.runId}` : 'SkyGlide emergency stop sent'
      )
      return res.runId ? `Stopped run ${res.runId}` : 'No active run; stop signal sent'
    })

    this.orca.commands.register('skyglide.restart', async () => {
      const snap = await this.restartDaemon()
      return `SkyGlide daemon ${snap.daemonState} on ${snap.mcpUrl}`
    })

    this.orca.commands.register('skyglide.status', async () => {
      const snap = await this.refreshStatus()
      const ax = snap.permissions.accessibilityTrusted ? 'AX OK' : 'AX missing'
      const provider = snap.config.accountLabel ?? snap.config.resolvedPlannerProvider
      return `SkyGlide ${snap.daemonState} (${snap.config.defaultMode}, ${ax}, ${provider}) — ${snap.mcpUrl}`
    })

    this.orca.commands.register('skyglide.toggleMode', async () => {
      const current = this.state.config.defaultMode
      const idx = MODE_ORDER.indexOf(current)
      const next = MODE_ORDER[(idx + 1) % MODE_ORDER.length] ?? 'preview'
      await this.setMode(next)
      await this.notify(`SkyGlide mode switched to ${next}`)
      return `SkyGlide mode: ${next}`
    })

    this.orca.commands.register('skyglide.toggleOverlay', async () => {
      const snap = await this.toggleOverlay()
      const label = snap.config.overlayEnabled ? 'enabled' : 'disabled'
      await this.notify(`SkyGlide virtual pointer overlay ${label} (${snap.overlayState})`)
      return `SkyGlide overlay: ${label} (${snap.overlayState})`
    })

    this.orca.commands.register('skyglide.openVoice', async () => {
      const res = await this.openVoicePanel()
      if (!res.opened && res.message) {
        await this.notify(res.message)
      }
      return res.opened
        ? 'SkyGlide Voice Command panel opened'
        : (res.message ?? `Overlay unavailable (${res.overlayState})`)
    })
  }

  private registerPanelHandlers(): void {
    this.orca.panels.handle('skyglide.getState', async () => {
      if (this.state.daemonState === 'running') {
        await this.refreshStatus()
      }
      this.state.skillStatus = readSkillStatus()
      return this.cloneState()
    })

    this.orca.panels.handle('skyglide.stop', async (input) => {
      return this.emergencyStop(input?.reason ?? 'emergency stop from panel')
    })

    this.orca.panels.handle('skyglide.restart', async () => {
      return this.restartDaemon()
    })

    this.orca.panels.handle('skyglide.setMode', async (input) => {
      return this.setMode(asMode(input?.mode))
    })

    this.orca.panels.handle('skyglide.savePlanner', async (input) => {
      return this.savePlannerConfig(input ?? {})
    })

    this.orca.panels.handle('skyglide.warmPlanner', async (input) => {
      return this.warmPlanner(Boolean(input?.reset))
    })

    this.orca.panels.handle('skyglide.refreshAccounts', async () => {
      return this.refreshAccounts()
    })

    this.orca.panels.handle('skyglide.toggleOverlay', async (input) => {
      return this.toggleOverlay(
        typeof input?.enabled === 'boolean' ? input.enabled : undefined
      )
    })

    this.orca.panels.handle('skyglide.openVoice', async (input) => {
      return this.openVoicePanel(input?.locale)
    })

    this.orca.panels.handle('skyglide.enterVoiceMode', async (input) => {
      return this.openVoicePanelIdempotent(input?.locale)
    })

    this.orca.panels.handle('skyglide.exitVoiceMode', async (input) => {
      return this.closeVoicePanel(input?.locale)
    })

    this.orca.panels.handle('skyglide.testOverlay', async (input) => {
      return this.testOverlay(input?.mode, input?.clearDelayMs)
    })

    this.orca.panels.handle('skyglide.runQuickTask', async (input) => {
      return this.runQuickTask(input?.text ?? '', input?.app, input?.mode)
    })

    this.orca.panels.handle('skyglide.dispatchTask', async (input) => {
      return this.runQuickTask(input?.text ?? '', input?.app, input?.mode)
    })

    this.orca.panels.handle('skyglide.getSkillStatus', async () => {
      const status = readSkillStatus()
      this.state.skillStatus = status
      return status
    })

    this.orca.panels.handle('skyglide.installSkill', async () => {
      const status = installSkillLink(this.state.daemonPath)
      this.state.skillStatus = status
      this.broadcastState()
      return status
    })

    this.orca.panels.handle('skyglide.uninstallSkill', async () => {
      const status = uninstallSkillLink()
      this.state.skillStatus = status
      this.broadcastState()
      return status
    })

    this.orca.panels.handle('skyglide.saveSpeech', async (input) => {
      return this.saveSpeechConfig(input ?? {})
    })

    this.orca.panels.handle('skyglide.saveRealtimeConfig', async (input) => {
      return this.saveRealtimeConfig(input ?? {})
    })

    this.orca.panels.handle('skyglide.clearRealtimeKey', async (input) => {
      const provider = asRealtimeProvider(input?.provider) ?? 'qwen-omni'
      return this.clearRealtimeKey(provider)
    })

    this.orca.panels.handle('skyglide.getVoicePresets', async (input) => {
      return this.getVoicePresets(Boolean(input?.refresh), input?.lang)
    })

    this.orca.panels.handle('skyglide.downloadVoicePreset', async (input) => {
      const presetId = typeof input?.presetId === 'string' ? input.presetId : ''
      const autoActivate = typeof input?.autoActivate === 'boolean' ? input.autoActivate : true
      return this.downloadVoicePreset(presetId, autoActivate)
    })

    this.orca.panels.handle('skyglide.cancelVoiceDownload', async (input) => {
      const presetId = typeof input?.presetId === 'string' ? input.presetId : ''
      return this.cancelVoiceDownload(presetId)
    })

    this.orca.panels.handle('skyglide.activateVoicePreset', async (input) => {
      const presetId = typeof input?.presetId === 'string' ? input.presetId : ''
      return this.activateVoicePreset(presetId, input?.speechApiKey)
    })

    this.orca.panels.handle('skyglide.deleteVoicePreset', async (input) => {
      const presetId = typeof input?.presetId === 'string' ? input.presetId : ''
      return this.deleteVoicePreset(presetId)
    })

    this.orca.panels.handle('skyglide.setSpeechLanguage', async (input) => {
      return this.setSpeechLanguage(asSpeechLanguage(input?.language))
    })

    this.orca.panels.handle('skyglide.respondApproval', async (input) => {
      const approvalId = typeof input?.approvalId === 'string' ? input.approvalId : ''
      const decision = input?.decision === 'allow' ? 'allow' : 'deny'
      return this.respondApproval(approvalId, decision)
    })

    this.orca.panels.handle('skyglide.retryBootstrap', async (input) => {
      return this.retryBootstrap(Boolean(input?.force))
    })
  }

  private async readSettings(): Promise<SettingsSnapshot> {
    const raw = (await this.orca.settings.get()) as Record<string, unknown>
    const portNum =
      typeof raw.port === 'number' && Number.isInteger(raw.port) && raw.port >= 1024
        ? raw.port
        : 17420
    return {
      port: portNum,
      defaultMode: asMode(raw.defaultMode),
      plannerProvider: asProvider(raw.plannerProvider),
      plannerBaseUrl:
        typeof raw.plannerBaseUrl === 'string' && raw.plannerBaseUrl.trim()
          ? raw.plannerBaseUrl.trim()
          : 'https://api.openai.com/v1',
      plannerModel: typeof raw.plannerModel === 'string' ? raw.plannerModel.trim() : '',
      daemonPath: typeof raw.daemonPath === 'string' ? raw.daemonPath.trim() : '',
      autoDownloadBinaries:
        typeof raw.autoDownloadBinaries === 'boolean' ? raw.autoDownloadBinaries : true,
      enableVisionFallback:
        typeof raw.enableVisionFallback === 'boolean' ? raw.enableVisionFallback : true,
      enableSomGrid: typeof raw.enableSomGrid === 'boolean' ? raw.enableSomGrid : true,
      interactiveApproval:
        typeof raw.interactiveApproval === 'boolean' ? raw.interactiveApproval : true,
      yieldOnMouseMove: typeof raw.yieldOnMouseMove === 'boolean' ? raw.yieldOnMouseMove : true,
      overlayEnabled: typeof raw.overlayEnabled === 'boolean' ? raw.overlayEnabled : true,
      voiceEngine: asVoiceEngine(raw.voiceEngine),
      speechBaseUrl:
        typeof raw.speechBaseUrl === 'string' && raw.speechBaseUrl.trim()
          ? raw.speechBaseUrl.trim()
          : 'http://127.0.0.1:8000/v1',
      speechModel:
        typeof raw.speechModel === 'string' && raw.speechModel.trim()
          ? raw.speechModel.trim()
          : 'Qwen3-ASR-0.6B'
    }
  }

  private async readApiKey(): Promise<string | null> {
    try {
      const value = await this.orca.secrets.get(SECRET_API_KEY)
      return value && value.trim().length > 0 ? value.trim() : null
    } catch {
      return null
    }
  }

  private async readSpeechApiKey(): Promise<string | null> {
    try {
      const value = await this.orca.secrets.get(SECRET_SPEECH_API_KEY)
      return value && value.trim().length > 0 ? value.trim() : null
    } catch {
      return null
    }
  }

  private async readRealtimeApiKey(provider?: RealtimeProviderId | null): Promise<string | null> {
    if (!provider) return null
    try {
      const value = await this.orca.secrets.get(realtimeSecretKey(provider))
      return value && value.trim().length > 0 ? value.trim() : null
    } catch {
      return null
    }
  }

  private async readRealtimeKeyStatus(): Promise<Record<RealtimeProviderId, boolean>> {
    const [qwen, gemini, openai] = await Promise.all([
      this.readRealtimeApiKey('qwen-omni'),
      this.readRealtimeApiKey('gemini-live'),
      this.readRealtimeApiKey('openai')
    ])
    return {
      'qwen-omni': Boolean(qwen),
      'gemini-live': Boolean(gemini),
      openai: Boolean(openai)
    }
  }

  private async withSettingsSyncSuppressed<T>(fn: () => Promise<T>): Promise<T> {
    this.suppressingSettingsSync += 1
    try {
      return await fn()
    } finally {
      this.suppressingSettingsSync = Math.max(0, this.suppressingSettingsSync - 1)
    }
  }

  private effectiveVoiceState(settings: SettingsSnapshot): PersistedVoiceState {
    if (this.persistedVoiceState) {
      return { ...this.persistedVoiceState }
    }
    const engine = asVoiceEngine(this.state.config.voiceEngine ?? settings.voiceEngine)
    const rtProvider = asRealtimeProvider(this.state.config.realtimeProvider)
    const presetId =
      this.state.config.voicePresetId && this.state.config.voicePresetId.trim().length > 0
        ? this.state.config.voicePresetId.trim()
        : engine === 'apple'
          ? 'apple-speech'
          : engine === 'local-whisper'
            ? 'whisper-large-v3-turbo-q5_0'
            : engine === 'cloud-realtime'
              ? REALTIME_DEFAULTS[rtProvider ?? 'qwen-omni'].presetId
              : 'cloud-custom'
    return {
      voiceEngine: engine,
      voicePresetId: presetId,
      speechBaseUrl: this.state.config.speechBaseUrl || settings.speechBaseUrl,
      speechModel: this.state.config.speechModel || settings.speechModel,
      speechLanguage: asSpeechLanguage(this.state.config.speechLanguage),
      speechModelPath: this.state.config.speechModelPath ?? null,
      activeVoiceLabel: this.state.config.activeVoiceLabel ?? null,
      realtimeProvider: rtProvider,
      realtimeBaseUrl: this.state.config.realtimeBaseUrl ?? null,
      realtimeModel: this.state.config.realtimeModel ?? null,
      realtimeVoice: this.state.config.realtimeVoice ?? null,
      realtimeAudioOutput:
        typeof this.state.config.realtimeAudioOutput === 'boolean'
          ? this.state.config.realtimeAudioOutput
          : true
    }
  }

  private async loadVoiceStorageIntoState(settings: SettingsSnapshot): Promise<void> {
    try {
      const [blobVal, presetVal, langVal, engineVal] = await Promise.all([
        this.orca.storage.get(STORAGE_VOICE_STATE),
        this.orca.storage.get(STORAGE_VOICE_PRESET_ID),
        this.orca.storage.get(STORAGE_SPEECH_LANGUAGE),
        this.orca.storage.get(STORAGE_VOICE_ENGINE_OVERRIDE)
      ])

      if (blobVal && typeof blobVal === 'object' && !Array.isArray(blobVal)) {
        const rec = blobVal as Record<string, unknown>
        const engine = asVoiceEngine(rec.voiceEngine ?? engineVal ?? settings.voiceEngine)
        const presetId =
          typeof rec.voicePresetId === 'string' && rec.voicePresetId.trim().length > 0
            ? rec.voicePresetId.trim()
            : typeof presetVal === 'string' && presetVal.trim().length > 0
              ? presetVal.trim()
              : engine === 'apple'
                ? 'apple-speech'
                : 'cloud-custom'
        const baseUrl =
          typeof rec.speechBaseUrl === 'string' && rec.speechBaseUrl.trim().length > 0
            ? rec.speechBaseUrl.trim()
            : settings.speechBaseUrl
        const model =
          typeof rec.speechModel === 'string' && rec.speechModel.trim().length > 0
            ? rec.speechModel.trim()
            : settings.speechModel
        const lang = asSpeechLanguage(rec.speechLanguage ?? langVal ?? 'auto')
        const modelPath =
          typeof rec.speechModelPath === 'string' && rec.speechModelPath.trim().length > 0
            ? rec.speechModelPath.trim()
            : null
        const activeLabel =
          typeof rec.activeVoiceLabel === 'string' && rec.activeVoiceLabel.trim().length > 0
            ? rec.activeVoiceLabel.trim()
            : null
        const rtProvider =
          asRealtimeProvider(rec.realtimeProvider) ??
          (engine === 'cloud-realtime' ? asRealtimeProvider(presetId) : null)
        const rtBaseUrl =
          typeof rec.realtimeBaseUrl === 'string' && rec.realtimeBaseUrl.trim().length > 0
            ? rec.realtimeBaseUrl.trim()
            : null
        const rtModel =
          typeof rec.realtimeModel === 'string' && rec.realtimeModel.trim().length > 0
            ? rec.realtimeModel.trim()
            : null
        const rtVoice =
          typeof rec.realtimeVoice === 'string' && rec.realtimeVoice.trim().length > 0
            ? rec.realtimeVoice.trim()
            : null
        const rtAudioOutput =
          typeof rec.realtimeAudioOutput === 'boolean' ? rec.realtimeAudioOutput : true
        const rtOverrides: Partial<Record<RealtimeProviderId, RealtimeProviderOverride>> = {}
        if (rec.realtimeOverrides && typeof rec.realtimeOverrides === 'object' && !Array.isArray(rec.realtimeOverrides)) {
          const rawOverrides = rec.realtimeOverrides as Record<string, unknown>
          for (const pid of REALTIME_PROVIDERS) {
            const entry = rawOverrides[pid]
            if (entry && typeof entry === 'object' && !Array.isArray(entry)) {
              const e = entry as Record<string, unknown>
              rtOverrides[pid] = {
                ...(typeof e.baseUrl === 'string' && e.baseUrl.trim() ? { baseUrl: e.baseUrl.trim() } : {}),
                ...(typeof e.model === 'string' && e.model.trim() ? { model: e.model.trim() } : {}),
                ...(typeof e.voice === 'string' && e.voice.trim() ? { voice: e.voice.trim() } : {})
              }
            }
          }
        }

        this.persistedVoiceState = {
          voiceEngine: engine,
          voicePresetId: presetId,
          speechBaseUrl: baseUrl,
          speechModel: model,
          speechLanguage: lang,
          speechModelPath: modelPath,
          activeVoiceLabel: activeLabel,
          realtimeProvider: rtProvider,
          realtimeBaseUrl: rtBaseUrl,
          realtimeModel: rtModel,
          realtimeVoice: rtVoice,
          realtimeAudioOutput: rtAudioOutput,
          realtimeOverrides: rtOverrides
        }
        return
      }

      // Legacy fallback if only individual storage keys exist
      const hasLegacy =
        (typeof presetVal === 'string' && presetVal.trim().length > 0) ||
        (typeof langVal === 'string' && langVal.trim().length > 0) ||
        (typeof engineVal === 'string' && engineVal.trim().length > 0)
      if (hasLegacy) {
        const engine = asVoiceEngine(engineVal ?? settings.voiceEngine)
        const presetId =
          typeof presetVal === 'string' && presetVal.trim().length > 0
            ? presetVal.trim()
            : engine === 'apple'
              ? 'apple-speech'
              : 'cloud-custom'
        this.persistedVoiceState = {
          voiceEngine: engine,
          voicePresetId: presetId,
          speechBaseUrl: settings.speechBaseUrl,
          speechModel: settings.speechModel,
          speechLanguage: asSpeechLanguage(langVal ?? 'auto'),
          speechModelPath: null,
          activeVoiceLabel: null
        }
      }
    } catch {
      // Ignore storage errors in restricted test environments
    }
  }

  private async persistVoiceState(patch: Partial<PersistedVoiceState>): Promise<void> {
    const base: PersistedVoiceState = this.persistedVoiceState ?? {
      voiceEngine: asVoiceEngine(this.state.config.voiceEngine),
      voicePresetId: this.state.config.voicePresetId?.trim() || 'apple-speech',
      speechBaseUrl: this.state.config.speechBaseUrl || 'http://127.0.0.1:8000/v1',
      speechModel: this.state.config.speechModel || 'Qwen3-ASR-0.6B',
      speechLanguage: asSpeechLanguage(this.state.config.speechLanguage),
      speechModelPath: this.state.config.speechModelPath ?? null,
      activeVoiceLabel: this.state.config.activeVoiceLabel ?? null,
      realtimeProvider: asRealtimeProvider(this.state.config.realtimeProvider),
      realtimeBaseUrl: this.state.config.realtimeBaseUrl ?? null,
      realtimeModel: this.state.config.realtimeModel ?? null,
      realtimeVoice: this.state.config.realtimeVoice ?? null,
      realtimeAudioOutput:
        typeof this.state.config.realtimeAudioOutput === 'boolean'
          ? this.state.config.realtimeAudioOutput
          : true,
      realtimeOverrides: {}
    }

    const mergedOverrides: Partial<Record<RealtimeProviderId, RealtimeProviderOverride>> = {
      ...(base.realtimeOverrides ?? {}),
      ...(patch.realtimeOverrides ?? {})
    }

    const next: PersistedVoiceState = {
      voiceEngine: patch.voiceEngine ? asVoiceEngine(patch.voiceEngine) : base.voiceEngine,
      voicePresetId:
        typeof patch.voicePresetId === 'string' && patch.voicePresetId.trim().length > 0
          ? patch.voicePresetId.trim()
          : base.voicePresetId,
      speechBaseUrl:
        typeof patch.speechBaseUrl === 'string' && patch.speechBaseUrl.trim().length > 0
          ? patch.speechBaseUrl.trim().replace(/\/+$/, '')
          : base.speechBaseUrl,
      speechModel:
        typeof patch.speechModel === 'string' && patch.speechModel.trim().length > 0
          ? patch.speechModel.trim()
          : base.speechModel,
      speechLanguage: patch.speechLanguage
        ? asSpeechLanguage(patch.speechLanguage)
        : base.speechLanguage,
      speechModelPath:
        patch.speechModelPath !== undefined ? patch.speechModelPath : base.speechModelPath,
      activeVoiceLabel:
        patch.activeVoiceLabel !== undefined ? patch.activeVoiceLabel : base.activeVoiceLabel,
      realtimeProvider:
        patch.realtimeProvider !== undefined ? patch.realtimeProvider : base.realtimeProvider,
      realtimeBaseUrl:
        patch.realtimeBaseUrl !== undefined ? patch.realtimeBaseUrl : base.realtimeBaseUrl,
      realtimeModel:
        patch.realtimeModel !== undefined ? patch.realtimeModel : base.realtimeModel,
      realtimeVoice:
        patch.realtimeVoice !== undefined ? patch.realtimeVoice : base.realtimeVoice,
      realtimeAudioOutput:
        typeof patch.realtimeAudioOutput === 'boolean'
          ? patch.realtimeAudioOutput
          : (base.realtimeAudioOutput ?? true),
      realtimeOverrides: mergedOverrides
    }

    this.persistedVoiceState = next
    this.state.config.voiceEngine = next.voiceEngine
    this.state.config.voicePresetId = next.voicePresetId
    this.state.config.speechBaseUrl = next.speechBaseUrl
    this.state.config.speechModel = next.speechModel
    this.state.config.speechLanguage = next.speechLanguage
    this.state.config.speechModelPath = next.speechModelPath ?? null
    this.state.config.realtimeProvider = next.realtimeProvider ?? null
    this.state.config.realtimeBaseUrl = next.realtimeBaseUrl ?? null
    this.state.config.realtimeModel = next.realtimeModel ?? null
    this.state.config.realtimeVoice = next.realtimeVoice ?? null
    this.state.config.realtimeAudioOutput = next.realtimeAudioOutput ?? true
    if (next.activeVoiceLabel) {
      this.state.config.activeVoiceLabel = next.activeVoiceLabel
    }

    try {
      await this.orca.storage.set(STORAGE_VOICE_STATE, {
        voiceEngine: next.voiceEngine,
        voicePresetId: next.voicePresetId,
        speechBaseUrl: next.speechBaseUrl,
        speechModel: next.speechModel,
        speechLanguage: next.speechLanguage,
        speechModelPath: next.speechModelPath ?? null,
        activeVoiceLabel: next.activeVoiceLabel ?? null,
        realtimeProvider: next.realtimeProvider ?? null,
        realtimeBaseUrl: next.realtimeBaseUrl ?? null,
        realtimeModel: next.realtimeModel ?? null,
        realtimeVoice: next.realtimeVoice ?? null,
        realtimeAudioOutput: next.realtimeAudioOutput ?? true,
        realtimeOverrides: next.realtimeOverrides ?? {}
      })
      await this.orca.storage.set(STORAGE_VOICE_PRESET_ID, next.voicePresetId)
      await this.orca.storage.set(STORAGE_SPEECH_LANGUAGE, next.speechLanguage)
      await this.orca.storage.set(STORAGE_VOICE_ENGINE_OVERRIDE, next.voiceEngine)
    } catch {
      // Ignore persistence errors
    }
  }

  private async persistVoiceStateFromConfig(cfg: DaemonConfigView): Promise<void> {
    const rtProvider = asRealtimeProvider(cfg.realtimeProvider)
    const overrides = rtProvider
      ? {
          [rtProvider]: {
            ...(cfg.realtimeBaseUrl ? { baseUrl: cfg.realtimeBaseUrl } : {}),
            ...(cfg.realtimeModel ? { model: cfg.realtimeModel } : {}),
            ...(cfg.realtimeVoice ? { voice: cfg.realtimeVoice } : {})
          }
        }
      : undefined
    await this.persistVoiceState({
      voiceEngine: asVoiceEngine(cfg.voiceEngine),
      voicePresetId: cfg.voicePresetId ?? undefined,
      speechBaseUrl: cfg.speechBaseUrl,
      speechModel: cfg.speechModel,
      speechLanguage: asSpeechLanguage(cfg.speechLanguage),
      speechModelPath: cfg.speechModelPath ?? null,
      activeVoiceLabel: cfg.activeVoiceLabel ?? null,
      realtimeProvider: rtProvider ?? this.persistedVoiceState?.realtimeProvider ?? null,
      realtimeBaseUrl: cfg.realtimeBaseUrl ?? this.persistedVoiceState?.realtimeBaseUrl ?? null,
      realtimeModel: cfg.realtimeModel ?? this.persistedVoiceState?.realtimeModel ?? null,
      realtimeVoice: cfg.realtimeVoice ?? this.persistedVoiceState?.realtimeVoice ?? null,
      realtimeAudioOutput:
        typeof cfg.realtimeAudioOutput === 'boolean'
          ? cfg.realtimeAudioOutput
          : (this.persistedVoiceState?.realtimeAudioOutput ?? true),
      ...(overrides ? { realtimeOverrides: overrides } : {})
    })
  }

  private applySettingsToLocalState(settings: SettingsSnapshot): void {
    this.state.config.port = settings.port
    this.state.config.defaultMode = settings.defaultMode
    this.state.config.plannerProvider = settings.plannerProvider
    this.state.config.plannerBaseUrl = settings.plannerBaseUrl
    this.state.config.configuredPlannerModel = settings.plannerModel
    if (settings.plannerModel.length > 0) {
      this.state.config.plannerModel = settings.plannerModel
    } else if (settings.plannerProvider === 'openai-compatible') {
      this.state.config.plannerModel = 'gpt-4.1-mini'
    } else {
      this.state.config.plannerModel = 'gemini-4-hydrogen-low'
    }
    this.state.config.enableVisionFallback = settings.enableVisionFallback
    this.state.config.enableSomGrid = settings.enableSomGrid
    this.state.config.interactiveApproval = settings.interactiveApproval
    this.state.config.yieldOnMouseMove = settings.yieldOnMouseMove
    this.state.config.overlayEnabled = settings.overlayEnabled
    if (this.persistedVoiceState) {
      this.state.config.voiceEngine = this.persistedVoiceState.voiceEngine
      this.state.config.voicePresetId = this.persistedVoiceState.voicePresetId
      this.state.config.speechBaseUrl = this.persistedVoiceState.speechBaseUrl
      this.state.config.speechModel = this.persistedVoiceState.speechModel
      this.state.config.speechLanguage = this.persistedVoiceState.speechLanguage
      this.state.config.speechModelPath = this.persistedVoiceState.speechModelPath ?? null
      this.state.config.realtimeProvider = this.persistedVoiceState.realtimeProvider ?? null
      this.state.config.realtimeBaseUrl = this.persistedVoiceState.realtimeBaseUrl ?? null
      this.state.config.realtimeModel = this.persistedVoiceState.realtimeModel ?? null
      this.state.config.realtimeVoice = this.persistedVoiceState.realtimeVoice ?? null
      this.state.config.realtimeAudioOutput =
        typeof this.persistedVoiceState.realtimeAudioOutput === 'boolean'
          ? this.persistedVoiceState.realtimeAudioOutput
          : true
      if (this.persistedVoiceState.activeVoiceLabel) {
        this.state.config.activeVoiceLabel = this.persistedVoiceState.activeVoiceLabel
      }
    } else {
      this.state.config.voiceEngine = settings.voiceEngine
      this.state.config.speechBaseUrl = settings.speechBaseUrl
      this.state.config.speechModel = settings.speechModel
    }
    this.state.mcpUrl = `http://127.0.0.1:${settings.port}/mcp`
  }

  private async onSettingsChanged(): Promise<void> {
    if (this.disposed || this.suppressingSettingsSync > 0) return
    const prevPort = this.state.config.port
    const prevSettings = this.lastSettingsSnapshot
    const settings = await this.readSettings()
    this.lastSettingsSnapshot = settings

    // Only update persisted voice state if the user explicitly edited voice settings
    // in Orca's raw Settings UI (not when another setting like defaultMode changed).
    if (
      prevSettings &&
      (settings.voiceEngine !== prevSettings.voiceEngine ||
        settings.speechBaseUrl !== prevSettings.speechBaseUrl ||
        settings.speechModel !== prevSettings.speechModel)
    ) {
      const nextEngine = settings.voiceEngine
      await this.persistVoiceState({
        voiceEngine: nextEngine,
        voicePresetId: nextEngine === 'apple' ? 'apple-speech' : 'cloud-custom',
        speechBaseUrl: settings.speechBaseUrl,
        speechModel: settings.speechModel,
        speechModelPath: null
      })
    }

    this.applySettingsToLocalState(settings)

    if (settings.port !== prevPort && this.child) {
      await this.restartDaemon()
      return
    }
    await this.syncConfigToDaemon(settings)
    await this.syncOverlayProcess(settings)
    await this.updateStatusBar()
    this.broadcastState()
  }

  private setBootstrapState(next: Partial<BootstrapState>): void {
    this.state.bootstrapState = {
      ...this.state.bootstrapState,
      ...next,
      expectedVersion: EXPECTED_BUNDLE_VERSION
    }
    this.broadcastState()
    void this.updateStatusBar()
  }

  private async runBootstrap(): Promise<string | null> {
    if (this.bootstrapInFlight) {
      return this.bootstrapInFlight
    }

    const work = (async (): Promise<string | null> => {
      this.bootstrapAbort?.abort()
      const abort = new AbortController()
      this.bootstrapAbort = abort

      this.setBootstrapState({
        status: 'checking',
        stage: 'checking',
        percent: 0,
        error: null
      })

      try {
        const result = await bootstrapBinaries({
          version: EXPECTED_BUNDLE_VERSION,
          cacheDir: defaultBinCacheDir(),
          signal: abort.signal,
          onProgress: (progress) => {
            this.setBootstrapState({
              status: progress.status,
              stage: progress.stage,
              percent: progress.percent,
              error: null
            })
          }
        })
        this.state.daemonPath = result.daemonPath
        if (result.overlayPath) {
          this.state.overlayPath = result.overlayPath
          if (this.state.overlayState === 'not_built') {
            this.state.overlayState = 'stopped'
          }
        }
        this.setBootstrapState({
          status: 'ready',
          stage: 'ready',
          percent: 100,
          installedVersion: result.version,
          error: null
        })
        this.orca.log(
          `[bootstrap] Installed SkyGlide v${result.version} (sha256=${result.sha256.slice(0, 12)}…)`
        )
        return result.daemonPath
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err)
        this.orca.log(`[bootstrap] Failed: ${message}`)
        this.setBootstrapState({
          status: 'error',
          stage: 'error',
          error: message
        })
        return null
      } finally {
        if (this.bootstrapAbort === abort) {
          this.bootstrapAbort = null
        }
        this.bootstrapInFlight = null
      }
    })()

    this.bootstrapInFlight = work
    return work
  }

  private async resolveOrBootstrapDaemon(cfg: SettingsSnapshot): Promise<string | null> {
    // 1. Explicit user setting `daemonPath`
    if (cfg.daemonPath.trim().length > 0) {
      const explicit = expandHome(cfg.daemonPath.trim())
      if (existsSync(explicit)) {
        return explicit
      }
    }

    // 2. Installed cache (matching version stamp OR locally compiled dev build)
    const cached = checkInstalledBundle({
      cacheDir: defaultBinCacheDir(),
      expectedVersion: EXPECTED_BUNDLE_VERSION
    })
    if (cached.daemonPath && cached.upToDate) {
      this.state.bootstrapState = {
        status: 'ready',
        installedVersion: cached.installedVersion ?? EXPECTED_BUNDLE_VERSION,
        expectedVersion: EXPECTED_BUNDLE_VERSION,
        error: null
      }
      return cached.daemonPath
    }

    // 3. Dev sibling target/{release,debug}/skyglide-daemon
    const devSibling = resolveDevSiblingDaemonBinary()
    if (devSibling) {
      return devSibling
    }

    // 4. Automated first-enable binary bootstrap on macOS Apple Silicon
    const canAutoBootstrap =
      cfg.autoDownloadBinaries &&
      process.platform === 'darwin' &&
      process.arch === 'arm64' &&
      !isSpawnDisabled()

    if (canAutoBootstrap) {
      const bootstrapped = await this.runBootstrap()
      if (bootstrapped) {
        return bootstrapped
      }
    }

    return null
  }

  async retryBootstrap(force = false): Promise<SkyGlideStateSnapshot> {
    const cfg = await this.readSettings()
    this.applySettingsToLocalState(cfg)

    if (isSpawnDisabled() && !process.env.SKYGLIDE_RELEASE_BASE_URL) {
      this.setBootstrapState({
        status: 'error',
        stage: 'error',
        error: 'Binary bootstrap is disabled in test mode (SKYGLIDE_NO_SPAWN=1)'
      })
      return this.cloneState()
    }

    if (process.platform !== 'darwin' || process.arch !== 'arm64') {
      this.setBootstrapState({
        status: 'error',
        stage: 'error',
        error: `Prebuilt binaries are available for macOS Apple Silicon (darwin/arm64); current host is ${process.platform}/${process.arch}`
      })
      return this.cloneState()
    }

    if (!force) {
      const cached = checkInstalledBundle({
        cacheDir: defaultBinCacheDir(),
        expectedVersion: EXPECTED_BUNDLE_VERSION
      })
      if (cached.daemonPath && cached.upToDate && this.state.daemonState === 'running') {
        this.setBootstrapState({
          status: 'ready',
          stage: 'ready',
          percent: 100,
          installedVersion: cached.installedVersion ?? EXPECTED_BUNDLE_VERSION,
          error: null
        })
        return this.cloneState()
      }
    }

    await this.stopOverlayProcess()
    await this.stopChildProcess()

    const daemonPath = await this.runBootstrap()
    if (!daemonPath) {
      if (this.state.daemonState !== 'running') {
        this.state.daemonState = 'binary_missing'
        this.state.lastError =
          this.state.bootstrapState.error ??
          'Failed downloading prebuilt SkyGlide binaries. Check network connection or run `make build-all`.'
        await this.updateStatusBar()
        this.broadcastState()
      }
      return this.cloneState()
    }

    if (isSpawnDisabled()) {
      return this.cloneState()
    }
    return this.startDaemon(cfg)
  }

  async startDaemon(settings?: SettingsSnapshot): Promise<SkyGlideStateSnapshot> {
    const cfg = settings ?? (await this.readSettings())
    this.applySettingsToLocalState(cfg)

    const binary = await this.resolveOrBootstrapDaemon(cfg)
    this.state.daemonPath = binary
    if (!binary) {
      this.state.daemonState = 'binary_missing'
      this.state.lastError =
        this.state.bootstrapState.error ??
        'skyglide-daemon binary not found. Enable Auto-Download Prebuilt Binaries, run `make build-all`, or configure Daemon Binary Path.'
      await this.updateStatusBar()
      this.broadcastState()
      return this.cloneState()
    }

    await this.stopChildProcess()

    // A managed installation owns the engine. Never reclaim its process or
    // start a second engine from a legacy URL-based plugin.
    if (existsSync(join(homedir(), '.skyglide-service', 'active'))) {
      this.state.daemonState = 'stopped'
      this.state.lastError = 'Shared service active. Use the SkyGlide shared MCP plugin.'
      await this.updateStatusBar()
      return this.cloneState()
    }
    const reclaim = await reclaimStaleDaemon(cfg.port, {
      ownPid: this.child?.pid ?? null,
      log: (msg) => this.orca.log(msg)
    })
    if (reclaim.status === 'occupied_by_other' || reclaim.status === 'reclaim_failed') {
      this.state.daemonState = 'error'
      this.state.lastError =
        reclaim.error ?? `Port ${cfg.port} is occupied by another process`
      await this.updateStatusBar()
      this.broadcastState()
      return this.cloneState()
    }

    this.controlToken = randomBytes(24).toString('hex')
    this.state.daemonState = 'starting'
    this.state.lastError = null
    await this.updateStatusBar()
    this.broadcastState()

    const voice = this.effectiveVoiceState(cfg)
    try {
      const child = spawn(binary, [], {
        // Keep stdin pipe open for OS-guaranteed parent-death EOF detection in skyglide-daemon
        stdio: ['pipe', 'pipe', 'pipe'],
        env: {
          ...process.env,
          SKYGLIDE_HOST: '127.0.0.1',
          SKYGLIDE_PORT: String(cfg.port),
          SKYGLIDE_CONTROL_TOKEN: this.controlToken,
          SKYGLIDE_WATCH_PARENT: '1',
          SKYGLIDE_PARENT_PID: String(process.pid),
          SKYGLIDE_DEFAULT_MODE: cfg.defaultMode,
          SKYGLIDE_PLANNER_PROVIDER: cfg.plannerProvider,
          SKYGLIDE_PLANNER_BASE_URL: cfg.plannerBaseUrl,
          SKYGLIDE_PLANNER_MODEL: cfg.plannerModel,
          SKYGLIDE_ENABLE_VISION_FALLBACK: String(cfg.enableVisionFallback),
          SKYGLIDE_ENABLE_SOM_GRID: String(cfg.enableSomGrid),
          SKYGLIDE_INTERACTIVE_APPROVAL: String(cfg.interactiveApproval),
          SKYGLIDE_YIELD_ON_MOUSE_MOVE: String(cfg.yieldOnMouseMove),
          SKYGLIDE_OVERLAY_ENABLED: String(cfg.overlayEnabled),
          SKYGLIDE_VOICE_ENGINE: voice.voiceEngine,
          SKYGLIDE_VOICE_PRESET_ID: voice.voicePresetId,
          SKYGLIDE_SPEECH_LANGUAGE: voice.speechLanguage,
          SKYGLIDE_SPEECH_BASE_URL: voice.speechBaseUrl,
          SKYGLIDE_SPEECH_MODEL: voice.speechModel,
          ...(voice.speechModelPath ? { SKYGLIDE_SPEECH_MODEL_PATH: voice.speechModelPath } : {}),
          ...(voice.realtimeProvider ? { SKYGLIDE_REALTIME_PROVIDER: voice.realtimeProvider } : {}),
          ...(voice.realtimeBaseUrl ? { SKYGLIDE_REALTIME_BASE_URL: voice.realtimeBaseUrl } : {}),
          ...(voice.realtimeModel ? { SKYGLIDE_REALTIME_MODEL: voice.realtimeModel } : {}),
          ...(voice.realtimeVoice ? { SKYGLIDE_REALTIME_VOICE: voice.realtimeVoice } : {}),
          SKYGLIDE_REALTIME_AUDIO_OUTPUT: String(voice.realtimeAudioOutput ?? true)
        }
      })

      this.child = child
      this.daemonPort = cfg.port
      writePidFile(daemonPidFilePath(cfg.port), child.pid)

      // Keep stdin open (never call child.stdin.end() while alive); ignore broken pipe errors on exit
      child.stdin?.on('error', () => {})
      // Drain stdout so the child can never stall on a full pipe buffer
      child.stdout?.resume()

      const stderrTail: string[] = []
      const pushStderrChunk = (chunk: Buffer): void => {
        const text = chunk.toString('utf8')
        for (const rawLine of text.split(/\r?\n/)) {
          const cleaned = cleanStderrLine(rawLine)
          if (cleaned.length > 0) {
            stderrTail.push(cleaned)
            if (stderrTail.length > 10) {
              stderrTail.shift()
            }
            this.orca.log(`[daemon] ${cleaned}`)
          }
        }
      }
      child.stderr?.on('data', pushStderrChunk)

      let exitedCode: number | null = null
      let exitedSignal: NodeJS.Signals | null = null
      let spawnErrorMessage: string | null = null
      let childExited = false
      let resolveClosed!: () => void
      const closedPromise = new Promise<void>((r) => {
        resolveClosed = r
      })

      child.on('error', (err) => {
        spawnErrorMessage = err.message
        childExited = true
        removePidFileIfMatches(daemonPidFilePath(cfg.port), child.pid)
        const wasActive = this.child === child
        if (wasActive) {
          this.child = null
        }
        resolveClosed()
        if (wasActive && !this.disposed) {
          this.state.daemonState = 'error'
          this.state.lastError = `failed spawning daemon: ${err.message}`
          void this.updateStatusBar()
          this.broadcastState()
        }
      })

      child.on('exit', (code, signal) => {
        childExited = true
        exitedCode = code
        exitedSignal = signal
        removePidFileIfMatches(daemonPidFilePath(cfg.port), child.pid)
        const wasActive = this.child === child
        if (wasActive) {
          this.child = null
        }
        if (wasActive && !this.disposed) {
          this.state.daemonState = code === 0 ? 'stopped' : 'error'
          if (code !== 0) {
            this.state.lastError = formatDaemonExitError(code, signal, stderrTail)
          }
          void this.updateStatusBar()
          this.broadcastState()
        }
      })

      child.on('close', (code, signal) => {
        childExited = true
        if (exitedCode === null && exitedSignal === null) {
          exitedCode = code
          exitedSignal = signal
        }
        resolveClosed()
        // If stderr finished flushing between 'exit' and 'close', refine lastError
        if (!this.disposed && this.child === null && this.state.daemonState === 'error' && code !== 0) {
          const refined = formatDaemonExitError(code, signal, stderrTail)
          if (refined !== this.state.lastError) {
            this.state.lastError = refined
            void this.updateStatusBar()
            this.broadcastState()
          }
        }
      })

      const ready = await this.waitForHealth(2500, child, () => childExited)
      if (!ready) {
        if (spawnErrorMessage) {
          this.state.daemonState = 'error'
          this.state.lastError = `failed spawning daemon: ${spawnErrorMessage}`
        } else if (childExited || child.exitCode !== null || child.signalCode !== null) {
          await Promise.race([closedPromise, new Promise((r) => setTimeout(r, 150))])
          this.state.daemonState = 'error'
          this.state.lastError = formatDaemonExitError(
            exitedCode ?? child.exitCode,
            exitedSignal ?? child.signalCode,
            stderrTail
          )
        } else {
          await this.stopChildProcess()
          const detail = stderrTail.length > 0 ? `: ${stderrTail[stderrTail.length - 1]}` : ''
          this.state.daemonState = 'error'
          this.state.lastError ??= `daemon did not answer /health on port ${cfg.port}${detail}`
        }
        await this.updateStatusBar()
        this.broadcastState()
        return this.cloneState()
      }

      this.state.daemonState = 'running'
      this.state.lastError = null
      await this.syncConfigToDaemon(cfg)
      await this.refreshStatus()
      void this.getVoicePresets(false).catch(() => {})
      this.startEventStream()
      await this.syncOverlayProcess(cfg)
      await this.updateStatusBar()
      this.broadcastState()
    } catch (err) {
      this.state.daemonState = 'error'
      this.state.lastError = err instanceof Error ? err.message : String(err)
      await this.updateStatusBar()
      this.broadcastState()
    }

    return this.cloneState()
  }

  async restartDaemon(): Promise<SkyGlideStateSnapshot> {
    if (this.state.daemonState === 'running' && (await probeDaemonHealth(this.state.config.port)).busy) {
      this.state.lastError = 'SkyGlide has active work. Restart deferred.'
      return this.cloneState()
    }
    await this.stopOverlayProcess()
    await this.stopChildProcess()
    if (isSpawnDisabled()) {
      this.state.daemonState = 'stopped'
      await this.updateStatusBar()
      this.broadcastState()
      return this.cloneState()
    }
    return this.startDaemon()
  }

  private async waitForHealth(
    timeoutMs: number,
    child?: ChildProcess,
    hasExited?: () => boolean
  ): Promise<boolean> {
    const deadline = Date.now() + timeoutMs
    while (Date.now() < deadline && !this.disposed) {
      if (hasExited?.() || (child && (child.exitCode !== null || child.signalCode !== null))) {
        return false
      }
      try {
        const resp = await fetch(`${this.baseUrl()}/health`, {
          signal: AbortSignal.timeout(400)
        })
        if (resp.ok) {
          const data = (await resp.json().catch(() => null)) as Record<string, unknown> | null
          if (data?.service !== 'skyglide-daemon' || data.version !== EXPECTED_BUNDLE_VERSION) {
            this.state.lastError = 'Expected SkyGlide ' + EXPECTED_BUNDLE_VERSION + ', got ' + String(data?.version ?? 'unknown')
            return false
          }
          if (
            child?.pid &&
            typeof data?.pid === 'number' &&
            Number.isInteger(data.pid) &&
            data.pid !== child.pid
          ) {
            return false
          }
          return true
        }
      } catch {
        // Retry until ready
      }
      await new Promise((r) => setTimeout(r, 80))
    }
    return false
  }

  private async syncConfigToDaemon(settings?: SettingsSnapshot): Promise<void> {
    if (this.state.daemonState !== 'running') return
    const cfg = settings ?? (await this.readSettings())
    const apiKey = await this.readApiKey()
    const speechApiKey = await this.readSpeechApiKey()
    const realtimeKeyStatus = await this.readRealtimeKeyStatus()
    this.state.hasApiKey = Boolean(apiKey)
    this.state.hasSpeechApiKey = Boolean(speechApiKey)
    this.state.realtimeKeyStatus = realtimeKeyStatus

    const voice = this.effectiveVoiceState(cfg)
    const activeRtProvider =
      voice.realtimeProvider ??
      (voice.voiceEngine === 'cloud-realtime'
        ? (asRealtimeProvider(voice.voicePresetId) ?? 'qwen-omni')
        : null)
    const realtimeApiKey = await this.readRealtimeApiKey(activeRtProvider)
    const payload: Record<string, unknown> = {
      defaultMode: cfg.defaultMode,
      plannerProvider: cfg.plannerProvider,
      plannerBaseUrl: cfg.plannerBaseUrl,
      plannerModel: cfg.plannerModel,
      enableVisionFallback: cfg.enableVisionFallback,
      enableSomGrid: cfg.enableSomGrid,
      interactiveApproval: cfg.interactiveApproval,
      yieldOnMouseMove: cfg.yieldOnMouseMove,
      overlayEnabled: cfg.overlayEnabled,
      voiceEngine: voice.voiceEngine,
      voicePresetId: voice.voicePresetId,
      speechLanguage: voice.speechLanguage,
      speechBaseUrl: voice.speechBaseUrl,
      speechModel: voice.speechModel,
      ...(voice.speechModelPath ? { speechModelPath: voice.speechModelPath } : {}),
      ...(activeRtProvider ? { realtimeProvider: activeRtProvider } : {}),
      ...(voice.realtimeBaseUrl ? { realtimeBaseUrl: voice.realtimeBaseUrl } : {}),
      ...(voice.realtimeModel ? { realtimeModel: voice.realtimeModel } : {}),
      ...(voice.realtimeVoice ? { realtimeVoice: voice.realtimeVoice } : {}),
      realtimeAudioOutput: voice.realtimeAudioOutput ?? true
    }
    if (apiKey) {
      payload.plannerApiKey = apiKey
    } else {
      payload.clearPlannerApiKey = true
    }
    if (speechApiKey) {
      payload.speechApiKey = speechApiKey
    } else {
      payload.clearSpeechApiKey = true
    }
    if (realtimeApiKey) {
      payload.realtimeApiKey = realtimeApiKey
    } else {
      payload.clearRealtimeApiKey = true
    }

    try {
      const resp = await fetch(`${this.baseUrl()}/config`, {
        method: 'POST',
        headers: this.authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify(payload),
        signal: AbortSignal.timeout(15000)
      })
      if (resp.ok) {
        this.state.config = (await resp.json()) as DaemonConfigView
        this.state.lastError = null
      }
    } catch (err) {
      this.orca.log(
        `Failed syncing config to daemon: ${err instanceof Error ? err.message : String(err)}`
      )
    }
  }

  async refreshStatus(): Promise<SkyGlideStateSnapshot> {
    this.state.hasApiKey = Boolean(await this.readApiKey())
    this.state.hasSpeechApiKey = Boolean(await this.readSpeechApiKey())
    this.state.realtimeKeyStatus = await this.readRealtimeKeyStatus()
    if (this.state.daemonState !== 'running') {
      return this.cloneState()
    }
    try {
      const [statusResp, histResp] = await Promise.all([
        fetch(`${this.baseUrl()}/status`, {
          headers: this.authHeaders(),
          signal: AbortSignal.timeout(10000)
        }),
        fetch(`${this.baseUrl()}/history?limit=20`, {
          headers: this.authHeaders(),
          signal: AbortSignal.timeout(10000)
        })
      ])

      if (statusResp.ok) {
        const data = (await statusResp.json()) as {
          version: string
          uptimeMs: number
          permissions: SkyGlideStateSnapshot['permissions']
          config: DaemonConfigView
          activeRun: SkyGlideStateSnapshot['activeRun']
          pendingApproval?: PendingApprovalInfo | null
          voiceSession?: VoiceSessionState | null
          lastHandoff?: AgentHandoffSummary | null
        }
        this.state.daemonVersion = data.version
        this.state.uptimeMs = data.uptimeMs
        this.state.permissions = data.permissions
        this.state.config = data.config
        this.state.activeRun = data.activeRun
        this.state.pendingApproval = data.pendingApproval ?? null
        if ('lastHandoff' in data) {
          this.state.lastHandoff = normalizeAgentHandoff(data.lastHandoff)
        }
        if (data.voiceSession && typeof data.voiceSession === 'object') {
          this.state.voiceSession = {
            open: Boolean(data.voiceSession.open),
            phase: asVoiceSessionPhase(data.voiceSession.phase),
            partialText: data.voiceSession.partialText ?? null,
            finalText: data.voiceSession.finalText ?? null,
            presetLabel: data.voiceSession.presetLabel ?? null,
            bargeInCount: Number(data.voiceSession.bargeInCount ?? 0),
            updatedAtMs: Number(data.voiceSession.updatedAtMs ?? Date.now())
          }
        }
        this.state.lastError = null
      }
      if (histResp.ok) {
        const data = (await histResp.json()) as { runs?: RunRecord[] }
        if (Array.isArray(data.runs)) {
          this.state.history = data.runs
        }
      }
    } catch (err) {
      this.state.lastError = err instanceof Error ? err.message : String(err)
    }

    await this.updateStatusBar()
    this.broadcastState()
    return this.cloneState()
  }

  async warmPlanner(reset: boolean): Promise<SkyGlideStateSnapshot> {
    if (this.state.daemonState !== 'running') {
      return this.cloneState()
    }
    try {
      const resp = await fetch(`${this.baseUrl()}/planner/warm`, {
        method: 'POST',
        headers: this.authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({ reset, wait: false }),
        signal: AbortSignal.timeout(3000)
      })
      if (resp.ok) {
        const data = (await resp.json()) as { config?: DaemonConfigView }
        if (data.config) {
          this.state.config = data.config
        }
      }
    } catch (err) {
      this.state.lastError = err instanceof Error ? err.message : String(err)
    }
    await this.updateStatusBar()
    this.broadcastState()
    return this.cloneState()
  }

  async refreshAccounts(): Promise<SkyGlideStateSnapshot> {
    if (this.state.daemonState !== 'running') {
      return this.cloneState()
    }
    try {
      const resp = await fetch(`${this.baseUrl()}/accounts/refresh`, {
        method: 'POST',
        headers: this.authHeaders(),
        signal: AbortSignal.timeout(8000)
      })
      if (resp.ok) {
        const data = (await resp.json()) as { config?: DaemonConfigView }
        if (data.config) {
          this.state.config = data.config
        }
      }
    } catch (err) {
      this.state.lastError = err instanceof Error ? err.message : String(err)
    }
    await this.updateStatusBar()
    this.broadcastState()
    return this.cloneState()
  }

  async emergencyStop(reason: string): Promise<{ stopped: boolean; runId: string | null }> {
    let runId: string | null = this.state.activeRun?.runId ?? null
    if (this.state.daemonState === 'running') {
      try {
        const resp = await fetch(`${this.baseUrl()}/stop`, {
          method: 'POST',
          headers: this.authHeaders({ 'Content-Type': 'application/json' }),
          body: JSON.stringify({ reason }),
          signal: AbortSignal.timeout(1500)
        })
        if (resp.ok) {
          const data = (await resp.json()) as { runId?: string | null }
          runId = data.runId ?? null
        }
      } catch (err) {
        this.state.lastError = err instanceof Error ? err.message : String(err)
      }
    }
    this.state.activeRun = null
    await this.updateStatusBar()
    this.broadcastState()
    return { stopped: true, runId }
  }

  async setMode(mode: ExecutionMode): Promise<SkyGlideStateSnapshot> {
    await this.withSettingsSyncSuppressed(async () => {
      await this.orca.settings.set('defaultMode', mode)
    })
    this.lastSettingsSnapshot = await this.readSettings()
    this.state.config.defaultMode = mode
    await this.syncConfigToDaemon(this.lastSettingsSnapshot)
    await this.updateStatusBar()
    this.broadcastState()
    return this.cloneState()
  }

  async savePlannerConfig(input: SavePlannerConfigInput): Promise<SkyGlideStateSnapshot> {
    await this.withSettingsSyncSuppressed(async () => {
      if (input.plannerProvider) {
        await this.orca.settings.set('plannerProvider', asProvider(input.plannerProvider))
      }
      if (typeof input.plannerBaseUrl === 'string' && input.plannerBaseUrl.trim().length > 0) {
        await this.orca.settings.set('plannerBaseUrl', input.plannerBaseUrl.trim())
      }
      if (typeof input.plannerModel === 'string') {
        await this.orca.settings.set('plannerModel', input.plannerModel.trim())
      }
      if (input.defaultMode) {
        await this.orca.settings.set('defaultMode', asMode(input.defaultMode))
      }
      if (typeof input.enableVisionFallback === 'boolean') {
        await this.orca.settings.set('enableVisionFallback', input.enableVisionFallback)
      }
      if (typeof input.enableSomGrid === 'boolean') {
        await this.orca.settings.set('enableSomGrid', input.enableSomGrid)
      }
      if (typeof input.interactiveApproval === 'boolean') {
        await this.orca.settings.set('interactiveApproval', input.interactiveApproval)
      }
      if (typeof input.yieldOnMouseMove === 'boolean') {
        await this.orca.settings.set('yieldOnMouseMove', input.yieldOnMouseMove)
      }
    })
    if (input.clearApiKey) {
      await this.orca.secrets.delete(SECRET_API_KEY)
      this.state.hasApiKey = false
    } else if (typeof input.apiKey === 'string' && input.apiKey.trim().length > 0) {
      await this.orca.secrets.set(SECRET_API_KEY, input.apiKey.trim())
      this.state.hasApiKey = true
    }

    const settings = await this.readSettings()
    this.lastSettingsSnapshot = settings
    this.applySettingsToLocalState(settings)
    await this.syncConfigToDaemon(settings)
    await this.updateStatusBar()
    this.broadcastState()
    return this.cloneState()
  }

  async toggleOverlay(explicit?: boolean): Promise<SkyGlideStateSnapshot> {
    const next = typeof explicit === 'boolean' ? explicit : !this.state.config.overlayEnabled
    await this.withSettingsSyncSuppressed(async () => {
      await this.orca.settings.set('overlayEnabled', next)
    })
    const settings = await this.readSettings()
    this.lastSettingsSnapshot = settings
    this.applySettingsToLocalState(settings)
    await this.syncConfigToDaemon(settings)
    await this.syncOverlayProcess(settings)
    await this.updateStatusBar()
    this.broadcastState()
    return this.cloneState()
  }

  async openVoicePanel(locale?: string): Promise<{
    opened: boolean
    toggled?: boolean
    overlayState: OverlayState
    voiceSession?: VoiceSessionState | null
    message?: string
  }> {
    const settings = await this.readSettings()
    if (isSpawnDisabled()) {
      if (this.state.daemonState === 'running') {
        try {
          const resp = await fetch(`${this.baseUrl()}/overlay/voice/toggle`, {
            method: 'POST',
            headers: this.authHeaders({ 'Content-Type': 'application/json' }),
            body: JSON.stringify(
              locale && locale.trim().length > 0 ? { locale: locale.trim() } : {}
            ),
            signal: AbortSignal.timeout(4000)
          })
          if (resp.ok) {
            return {
              opened: true,
              toggled: true,
              overlayState: this.state.overlayState,
              voiceSession: this.state.voiceSession
            }
          }
        } catch {
          // Fall through to test-mode message
        }
      }
      return {
        opened: false,
        overlayState: this.state.overlayState,
        voiceSession: this.state.voiceSession,
        message: 'Overlay spawning is disabled in test mode'
      }
    }
    if (!this.overlayChild) {
      await this.ensureOverlayRunning(settings, true)
    }
    if (!this.overlayChild || this.state.overlayState !== 'running') {
      return {
        opened: false,
        overlayState: this.state.overlayState,
        voiceSession: this.state.voiceSession,
        message:
          this.state.overlayState === 'not_built'
            ? 'SkyGlide Overlay.app is not built yet. Run `make build-overlay` first.'
            : 'SkyGlide Overlay is not running.'
      }
    }
    if (locale && locale.trim().length > 0) {
      this.sendOverlayCommand({ cmd: 'set_locale', locale: locale.trim() })
    }

    let toggledViaDaemon = false
    if (this.state.daemonState === 'running') {
      try {
        const resp = await fetch(`${this.baseUrl()}/overlay/voice/toggle`, {
          method: 'POST',
          headers: this.authHeaders({ 'Content-Type': 'application/json' }),
          body: JSON.stringify(
            locale && locale.trim().length > 0 ? { locale: locale.trim() } : {}
          ),
          signal: AbortSignal.timeout(4000)
        })
        if (resp.ok) {
          const data = (await resp.json()) as { sseSubscribers?: number }
          if (typeof data.sseSubscribers === 'number' && data.sseSubscribers > 0) {
            toggledViaDaemon = true
          }
        }
      } catch {
        // Fallback to direct overlay stdin toggle below
      }
    }

    if (!toggledViaDaemon) {
      this.sendOverlayCommand({ cmd: 'toggle_voice' })
    }

    return {
      opened: true,
      toggled: true,
      overlayState: this.state.overlayState,
      voiceSession: this.state.voiceSession
    }
  }

  async openVoicePanelIdempotent(locale?: string): Promise<{
    opened: boolean
    overlayState: OverlayState
    voiceSession?: VoiceSessionState | null
    message?: string
  }> {
    const settings = await this.readSettings()
    if (isSpawnDisabled()) {
      if (this.state.daemonState === 'running') {
        try {
          const resp = await fetch(`${this.baseUrl()}/overlay/voice/open`, {
            method: 'POST',
            headers: this.authHeaders({ 'Content-Type': 'application/json' }),
            body: JSON.stringify(
              locale && locale.trim().length > 0 ? { locale: locale.trim() } : {}
            ),
            signal: AbortSignal.timeout(4000)
          })
          if (resp.ok) {
            return {
              opened: true,
              overlayState: this.state.overlayState,
              voiceSession: this.state.voiceSession
            }
          }
        } catch {
          // Fall through to test-mode message
        }
      }
      return {
        opened: false,
        overlayState: this.state.overlayState,
        voiceSession: this.state.voiceSession,
        message: 'Overlay spawning is disabled in test mode'
      }
    }
    if (!this.overlayChild) {
      await this.ensureOverlayRunning(settings, true)
    }
    if (!this.overlayChild || this.state.overlayState !== 'running') {
      return {
        opened: false,
        overlayState: this.state.overlayState,
        voiceSession: this.state.voiceSession,
        message:
          this.state.overlayState === 'not_built'
            ? 'SkyGlide Overlay.app is not built yet. Run `make build-overlay` first.'
            : 'SkyGlide Overlay is not running.'
      }
    }
    if (locale && locale.trim().length > 0) {
      this.sendOverlayCommand({ cmd: 'set_locale', locale: locale.trim() })
    }

    let openedViaDaemon = false
    if (this.state.daemonState === 'running') {
      try {
        const resp = await fetch(`${this.baseUrl()}/overlay/voice/open`, {
          method: 'POST',
          headers: this.authHeaders({ 'Content-Type': 'application/json' }),
          body: JSON.stringify(
            locale && locale.trim().length > 0 ? { locale: locale.trim() } : {}
          ),
          signal: AbortSignal.timeout(4000)
        })
        if (resp.ok) {
          const data = (await resp.json()) as { sseSubscribers?: number }
          if (typeof data.sseSubscribers === 'number' && data.sseSubscribers > 0) {
            openedViaDaemon = true
          }
        }
      } catch {
        // Fallback to direct overlay stdin command below
      }
    }

    if (!openedViaDaemon) {
      this.sendOverlayCommand({ cmd: 'show_voice' })
    }

    return {
      opened: true,
      overlayState: this.state.overlayState,
      voiceSession: this.state.voiceSession
    }
  }

  async closeVoicePanel(locale?: string): Promise<{
    closed: boolean
    overlayState: OverlayState
    voiceSession?: VoiceSessionState | null
    message?: string
  }> {
    if (this.state.daemonState === 'running') {
      try {
        const resp = await fetch(`${this.baseUrl()}/overlay/voice/close`, {
          method: 'POST',
          headers: this.authHeaders({ 'Content-Type': 'application/json' }),
          body: JSON.stringify(
            locale && locale.trim().length > 0 ? { locale: locale.trim() } : {}
          ),
          signal: AbortSignal.timeout(4000)
        })
        if (resp.ok) {
          const data = (await resp.json()) as { sseSubscribers?: number }
          if (typeof data.sseSubscribers === 'number' && data.sseSubscribers > 0) {
            return {
              closed: true,
              overlayState: this.state.overlayState,
              voiceSession: this.state.voiceSession
            }
          }
        }
      } catch {
        // Fallback to direct overlay stdin close below
      }
    }
    if (this.overlayChild) {
      this.sendOverlayCommand({ cmd: 'hide_voice' })
    }
    return {
      closed: true,
      overlayState: this.state.overlayState,
      voiceSession: this.state.voiceSession
    }
  }

  async testOverlay(
    mode?: 'tour' | 'glow' | 'pointer',
    clearDelayMs?: number
  ): Promise<{ ok: boolean }> {
    if (this.state.daemonState !== 'running') {
      return { ok: false }
    }
    if (this.state.config.overlayEnabled && !this.overlayChild && !isSpawnDisabled()) {
      const settings = await this.readSettings()
      await this.syncOverlayProcess(settings)
    }
    const payload: Record<string, unknown> = {
      mode: mode ?? 'tour',
      clearDelayMs: typeof clearDelayMs === 'number' ? clearDelayMs : 3600
    }
    try {
      const resp = await fetch(`${this.baseUrl()}/overlay/test`, {
        method: 'POST',
        headers: this.authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify(payload),
        signal: AbortSignal.timeout(4000)
      })
      return { ok: resp.ok }
    } catch {
      return { ok: false }
    }
  }

  async runQuickTask(text: string, app?: string, mode?: ExecutionMode): Promise<QuickTaskResult> {
    const trimmed = text.trim()
    const effectiveMode = mode ?? this.state.config.defaultMode
    if (!trimmed) {
      return {
        status: 'error',
        mode: effectiveMode,
        reason: 'Instruction text must be non-empty'
      }
    }
    if (this.state.daemonState !== 'running') {
      return {
        status: 'error',
        mode: effectiveMode,
        reason: 'SkyGlide daemon is not running'
      }
    }

    this.state.liveSteps = []
    this.activeStepsRunId = null
    this.broadcastState()

    try {
      const payload: Record<string, unknown> = {
        text: trimmed,
        mode: effectiveMode
      }
      if (app && app.trim().length > 0) {
        payload.app = app.trim()
      }
      const resp = await fetch(`${this.baseUrl()}/voice/dispatch`, {
        method: 'POST',
        headers: this.authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify(payload),
        signal: AbortSignal.timeout(60000)
      })
      const data = (await resp.json()) as {
        runId?: string
        status?: string
        mode?: ExecutionMode
        summary?: string | null
        reason?: string | null
        error?: string | null
        telemetry?: { totalMs?: number }
        steps?: unknown[]
      }
      if (!resp.ok) {
        return {
          status: 'error',
          mode: effectiveMode,
          reason: data.error ?? `HTTP ${resp.status}`
        }
      }
      await this.refreshStatus()
      return {
        runId: data.runId ?? null,
        status: data.status ?? 'unverified',
        mode: data.mode ?? effectiveMode,
        summary: data.summary ?? null,
        reason: data.reason ?? null,
        totalMs: data.telemetry?.totalMs,
        stepsCount: Array.isArray(data.steps) ? data.steps.length : 0
      }
    } catch (err) {
      return {
        status: 'error',
        mode: effectiveMode,
        reason: err instanceof Error ? err.message : String(err)
      }
    }
  }

  async saveSpeechConfig(input: SaveSpeechConfigInput): Promise<SkyGlideStateSnapshot> {
    await this.withSettingsSyncSuppressed(async () => {
      if (typeof input.overlayEnabled === 'boolean') {
        await this.orca.settings.set('overlayEnabled', input.overlayEnabled)
      }
      if (input.voiceEngine) {
        const normalizedEngine = asVoiceEngine(input.voiceEngine)
        if (normalizedEngine === 'apple' || normalizedEngine === 'openai-compatible') {
          await this.orca.settings.set('voiceEngine', normalizedEngine)
        }
      }
      if (typeof input.speechBaseUrl === 'string' && input.speechBaseUrl.trim().length > 0) {
        await this.orca.settings.set('speechBaseUrl', input.speechBaseUrl.trim())
      }
      if (typeof input.speechModel === 'string' && input.speechModel.trim().length > 0) {
        await this.orca.settings.set('speechModel', input.speechModel.trim())
      }
    })

    const nextEngine = input.voiceEngine
      ? asVoiceEngine(input.voiceEngine)
      : asVoiceEngine(this.state.config.voiceEngine)
    const nextPresetId =
      typeof input.voicePresetId === 'string' && input.voicePresetId.trim().length > 0
        ? input.voicePresetId.trim()
        : nextEngine === 'apple'
          ? 'apple-speech'
          : nextEngine === 'openai-compatible'
            ? 'cloud-custom'
            : (this.state.config.voicePresetId ?? 'whisper-large-v3-turbo-q5_0')
    await this.persistVoiceState({
      voiceEngine: nextEngine,
      voicePresetId: nextPresetId,
      speechBaseUrl:
        typeof input.speechBaseUrl === 'string' && input.speechBaseUrl.trim().length > 0
          ? input.speechBaseUrl.trim()
          : undefined,
      speechModel:
        typeof input.speechModel === 'string' && input.speechModel.trim().length > 0
          ? input.speechModel.trim()
          : undefined,
      speechLanguage: input.speechLanguage ? asSpeechLanguage(input.speechLanguage) : undefined,
      speechModelPath: nextEngine === 'local-whisper' ? this.state.config.speechModelPath : null
    })

    if (input.clearSpeechApiKey) {
      await this.orca.secrets.delete(SECRET_SPEECH_API_KEY)
      this.state.hasSpeechApiKey = false
      this.state.config.speechHasApiKey = false
    } else if (typeof input.speechApiKey === 'string' && input.speechApiKey.trim().length > 0) {
      await this.orca.secrets.set(SECRET_SPEECH_API_KEY, input.speechApiKey.trim())
      this.state.hasSpeechApiKey = true
      this.state.config.speechHasApiKey = true
    }

    const settings = await this.readSettings()
    this.lastSettingsSnapshot = settings
    this.applySettingsToLocalState(settings)
    await this.syncConfigToDaemon(settings)
    await this.getVoicePresets(false)
    await this.syncOverlayProcess(settings)
    await this.updateStatusBar()
    this.broadcastState()
    return this.cloneState()
  }

  async saveRealtimeConfig(input: SaveRealtimeConfigInput): Promise<SkyGlideStateSnapshot> {
    const provider =
      asRealtimeProvider(input.provider) ??
      asRealtimeProvider(this.state.config.realtimeProvider) ??
      'qwen-omni'
    const spec = REALTIME_DEFAULTS[provider]
    const existingOverride = this.persistedVoiceState?.realtimeOverrides?.[provider] ?? {}

    if (typeof input.apiKey === 'string' && input.apiKey.trim().length > 0) {
      await this.orca.secrets.set(realtimeSecretKey(provider), input.apiKey.trim())
    }
    const keyStatus = await this.readRealtimeKeyStatus()
    this.state.realtimeKeyStatus = keyStatus

    const nextBaseUrl =
      input.baseUrl === undefined
        ? (existingOverride.baseUrl ?? spec.defaultUrl)
        : input.baseUrl.trim().length > 0
          ? input.baseUrl.trim()
          : spec.defaultUrl
    const nextModel =
      input.model === undefined
        ? (existingOverride.model ?? spec.defaultModel)
        : input.model.trim().length > 0
          ? input.model.trim()
          : spec.defaultModel
    const nextVoice =
      input.voice === undefined
        ? (existingOverride.voice ?? spec.defaultVoice)
        : input.voice.trim().length > 0
          ? input.voice.trim()
          : spec.defaultVoice
    const nextAudioOutput =
      typeof input.audioOutput === 'boolean'
        ? input.audioOutput
        : (this.persistedVoiceState?.realtimeAudioOutput ??
          this.state.config.realtimeAudioOutput ??
          true)
    const shouldActivate = input.activate !== false && Boolean(input.provider)

    const patch: Partial<PersistedVoiceState> = {
      realtimeAudioOutput: nextAudioOutput,
      realtimeOverrides: {
        [provider]: {
          baseUrl: nextBaseUrl,
          model: nextModel,
          voice: nextVoice
        }
      }
    }

    if (shouldActivate) {
      patch.voiceEngine = 'cloud-realtime'
      patch.voicePresetId = spec.presetId
      patch.realtimeProvider = provider
      patch.realtimeBaseUrl = nextBaseUrl
      patch.realtimeModel = nextModel
      patch.realtimeVoice = nextVoice
      patch.activeVoiceLabel = spec.name
      patch.speechModelPath = null
    } else if (this.state.config.realtimeProvider === provider) {
      patch.realtimeBaseUrl = nextBaseUrl
      patch.realtimeModel = nextModel
      patch.realtimeVoice = nextVoice
    }

    await this.persistVoiceState(patch)
    this.state.config.realtimeHasApiKey = Boolean(
      keyStatus[asRealtimeProvider(this.state.config.realtimeProvider) ?? provider]
    )

    const settings = await this.readSettings()
    this.lastSettingsSnapshot = settings
    this.applySettingsToLocalState(settings)
    await this.syncConfigToDaemon(settings)
    await this.getVoicePresets(false)
    await this.updateStatusBar()
    this.broadcastState()
    return this.cloneState()
  }

  async clearRealtimeKey(provider: RealtimeProviderId): Promise<SkyGlideStateSnapshot> {
    await this.orca.secrets.delete(realtimeSecretKey(provider))
    const keyStatus = await this.readRealtimeKeyStatus()
    this.state.realtimeKeyStatus = keyStatus
    if (this.state.config.realtimeProvider === provider) {
      this.state.config.realtimeHasApiKey = false
    }
    const settings = await this.readSettings()
    await this.syncConfigToDaemon(settings)
    await this.getVoicePresets(false)
    await this.updateStatusBar()
    this.broadcastState()
    return this.cloneState()
  }

  private enrichVoicePresetsWithRealtimeKeys(snapshot: VoicePresetsSnapshot): VoicePresetsSnapshot {
    const keyStatus = this.state.realtimeKeyStatus ?? defaultRealtimeKeyStatus()
    const overrides = this.persistedVoiceState?.realtimeOverrides ?? {}
    return {
      ...snapshot,
      presets: snapshot.presets.map((preset) => {
        if (preset.kind !== 'cloud-realtime') return preset
        const pid = asRealtimeProvider(preset.provider ?? preset.id)
        if (!pid) return preset
        const ov = overrides[pid]
        const resolvedBaseUrl = preset.active ? preset.baseUrl : (ov?.baseUrl ?? preset.baseUrl)
        return {
          ...preset,
          provider: pid,
          status:
            keyStatus[pid] || isLoopbackRealtimeEndpoint(resolvedBaseUrl)
              ? 'ready'
              : 'needs_api_key',
          baseUrl: resolvedBaseUrl,
          modelId: preset.active ? preset.modelId : (ov?.model ?? preset.modelId),
          voice: preset.active ? preset.voice : (ov?.voice ?? preset.voice)
        }
      })
    }
  }

  async getVoicePresets(refresh = false, lang?: SpeechLanguage): Promise<VoicePresetsSnapshot> {
    const effectiveLang = lang
      ? asSpeechLanguage(lang)
      : asSpeechLanguage(this.state.config.speechLanguage)
    this.state.realtimeKeyStatus = await this.readRealtimeKeyStatus()
    if (this.state.daemonState !== 'running') {
      const fallback = buildFallbackVoicePresets(
        { ...this.state.config, speechLanguage: effectiveLang },
        this.state.hasSpeechApiKey,
        this.state.realtimeKeyStatus,
        this.persistedVoiceState?.realtimeOverrides ?? {}
      )
      this.state.voicePresets = fallback
      return fallback
    }
    try {
      const qs = new URLSearchParams({
        refresh: refresh ? 'true' : 'false',
        lang: effectiveLang
      })
      const resp = await fetch(`${this.baseUrl()}/voice/presets?${qs.toString()}`, {
        headers: this.authHeaders(),
        signal: AbortSignal.timeout(5000)
      })
      if (resp.ok) {
        const raw = (await resp.json()) as VoicePresetsSnapshot
        const data = this.enrichVoicePresetsWithRealtimeKeys(raw)
        this.state.voicePresets = data
        this.state.config.voicePresetId = data.activePresetId
        this.state.config.activeVoiceLabel = data.activeVoiceLabel
        this.state.config.voiceEngine = asVoiceEngine(data.voiceEngine)
        this.state.config.speechLanguage = asSpeechLanguage(data.speechLanguage)
        this.broadcastState()
        return data
      }
    } catch (err) {
      this.orca.log(
        `Failed fetching voice presets: ${err instanceof Error ? err.message : String(err)}`
      )
    }
    const fallback =
      this.state.voicePresets ??
      buildFallbackVoicePresets(
        this.state.config,
        this.state.hasSpeechApiKey,
        this.state.realtimeKeyStatus,
        this.persistedVoiceState?.realtimeOverrides ?? {}
      )
    this.state.voicePresets = fallback
    return fallback
  }

  async downloadVoicePreset(
    presetId: string,
    autoActivate = true
  ): Promise<SkyGlideStateSnapshot> {
    const id = presetId.trim()
    if (!id) return this.cloneState()
    if (this.state.daemonState === 'running') {
      try {
        const resp = await fetch(
          `${this.baseUrl()}/voice/presets/${encodeURIComponent(id)}/download`,
          {
            method: 'POST',
            headers: this.authHeaders({ 'Content-Type': 'application/json' }),
            body: JSON.stringify({ autoActivate }),
            signal: AbortSignal.timeout(10000)
          }
        )
        if (!resp.ok) {
          const errBody = (await resp.json().catch(() => ({}))) as { error?: string }
          this.state.lastError = errBody.error ?? `Download failed (HTTP ${resp.status})`
        } else {
          this.state.lastError = null
        }
      } catch (err) {
        this.state.lastError = err instanceof Error ? err.message : String(err)
      }
      await this.getVoicePresets(false)
    }
    this.broadcastState()
    return this.cloneState()
  }

  async cancelVoiceDownload(presetId: string): Promise<SkyGlideStateSnapshot> {
    const id = presetId.trim()
    if (!id) return this.cloneState()
    if (this.state.daemonState === 'running') {
      try {
        await fetch(`${this.baseUrl()}/voice/presets/${encodeURIComponent(id)}/cancel`, {
          method: 'POST',
          headers: this.authHeaders(),
          signal: AbortSignal.timeout(5000)
        })
      } catch (err) {
        this.state.lastError = err instanceof Error ? err.message : String(err)
      }
      await this.getVoicePresets(false)
    }
    this.broadcastState()
    return this.cloneState()
  }

  async activateVoicePreset(
    presetId: string,
    speechApiKey?: string
  ): Promise<SkyGlideStateSnapshot> {
    const id = presetId.trim()
    if (!id) return this.cloneState()

    const realtimeProvider = id.startsWith('realtime-') ? asRealtimeProvider(id) : null
    if (realtimeProvider) {
      return this.saveRealtimeConfig({
        provider: realtimeProvider,
        ...(typeof speechApiKey === 'string' && speechApiKey.trim().length > 0
          ? { apiKey: speechApiKey.trim() }
          : {}),
        activate: true
      })
    }

    if (typeof speechApiKey === 'string' && speechApiKey.trim().length > 0) {
      await this.orca.secrets.set(SECRET_SPEECH_API_KEY, speechApiKey.trim())
      this.state.hasSpeechApiKey = true
      this.state.config.speechHasApiKey = true
      if (this.state.daemonState === 'running') {
        await this.syncConfigToDaemon()
      }
    }

    if (this.state.daemonState === 'running') {
      try {
        const resp = await fetch(
          `${this.baseUrl()}/voice/presets/${encodeURIComponent(id)}/activate`,
          {
            method: 'POST',
            headers: this.authHeaders(),
            signal: AbortSignal.timeout(10000)
          }
        )
        const data = (await resp.json().catch(() => ({}))) as {
          ok?: boolean
          config?: DaemonConfigView
          error?: string
        }
        if (resp.ok && data.config) {
          this.state.config = data.config
          this.state.lastError = null
          await this.persistVoiceStateFromConfig(data.config)
        } else if (data.error) {
          this.state.lastError = data.error
        }
      } catch (err) {
        this.state.lastError = err instanceof Error ? err.message : String(err)
      }
      await this.getVoicePresets(false)
    } else {
      const fallback =
        this.state.voicePresets ??
        buildFallbackVoicePresets(
          this.state.config,
          this.state.hasSpeechApiKey,
          this.state.realtimeKeyStatus,
          this.persistedVoiceState?.realtimeOverrides ?? {}
        )
      const target = fallback.presets.find((p) => p.id === id)
      if (target) {
        await this.persistVoiceState({
          voiceEngine: target.engine,
          voicePresetId: target.id,
          speechBaseUrl: target.baseUrl ?? undefined,
          speechModel: target.modelId ?? target.fileName ?? undefined,
          speechModelPath: target.localPath ?? null,
          activeVoiceLabel: target.name
        })
        this.state.voicePresets = buildFallbackVoicePresets(
          this.state.config,
          this.state.hasSpeechApiKey,
          this.state.realtimeKeyStatus,
          this.persistedVoiceState?.realtimeOverrides ?? {}
        )
      } else if (id.startsWith('discovered:')) {
        const parts = id.split(':')
        const port = Number(parts[1] ?? '')
        const rawSlug = parts.slice(2).join(':')
        const modelId = rawSlug.replace(/--/g, '/')
        if (Number.isInteger(port) && port > 0 && modelId.length > 0) {
          const baseUrl = `http://127.0.0.1:${port}/v1`
          const leaf = modelId.split('/').pop() ?? modelId
          const cleanName = leaf.replace(/-(8bit|4bit|fp16)$/i, '')
          await this.persistVoiceState({
            voiceEngine: 'openai-compatible',
            voicePresetId: id,
            speechBaseUrl: baseUrl,
            speechModel: modelId,
            speechModelPath: null,
            activeVoiceLabel: `${cleanName} (${port})`
          })
          this.state.voicePresets = buildFallbackVoicePresets(
            this.state.config,
            this.state.hasSpeechApiKey,
            this.state.realtimeKeyStatus,
            this.persistedVoiceState?.realtimeOverrides ?? {}
          )
        }
      }
    }
    this.broadcastState()
    return this.cloneState()
  }

  async deleteVoicePreset(presetId: string): Promise<SkyGlideStateSnapshot> {
    const id = presetId.trim()
    if (!id) return this.cloneState()
    if (this.state.daemonState === 'running') {
      try {
        const resp = await fetch(`${this.baseUrl()}/voice/presets/${encodeURIComponent(id)}`, {
          method: 'DELETE',
          headers: this.authHeaders(),
          signal: AbortSignal.timeout(10000)
        })
        const data = (await resp.json().catch(() => ({}))) as {
          config?: DaemonConfigView
          error?: string
        }
        if (resp.ok && data.config) {
          this.state.config = data.config
          await this.persistVoiceStateFromConfig(data.config)
        } else if (data.error) {
          this.state.lastError = data.error
        }
      } catch (err) {
        this.state.lastError = err instanceof Error ? err.message : String(err)
      }
      await this.getVoicePresets(false)
    }
    this.broadcastState()
    return this.cloneState()
  }

  async setSpeechLanguage(language: SpeechLanguage): Promise<SkyGlideStateSnapshot> {
    const normalized = asSpeechLanguage(language)
    await this.persistVoiceState({ speechLanguage: normalized })
    if (this.state.daemonState === 'running') {
      await this.syncConfigToDaemon()
    }
    await this.getVoicePresets(false, normalized)
    this.broadcastState()
    return this.cloneState()
  }

  async respondApproval(
    approvalId: string,
    decision: 'allow' | 'deny'
  ): Promise<{ ok: boolean; state: SkyGlideStateSnapshot }> {
    let ok = false
    if (this.state.daemonState === 'running' && approvalId.trim().length > 0) {
      try {
        const resp = await fetch(`${this.baseUrl()}/approval/respond`, {
          method: 'POST',
          headers: this.authHeaders({ 'Content-Type': 'application/json' }),
          body: JSON.stringify({ approvalId, decision }),
          signal: AbortSignal.timeout(5000)
        })
        ok = resp.ok
      } catch (err) {
        this.state.lastError = err instanceof Error ? err.message : String(err)
      }
    }
    if (ok || this.state.pendingApproval?.approvalId === approvalId) {
      this.state.pendingApproval = null
    }
    await this.updateStatusBar()
    this.broadcastState()
    return { ok, state: this.cloneState() }
  }

  private sendOverlayCommand(cmd: Record<string, unknown>): void {
    if (!this.overlayChild || this.overlayChild.killed || !this.overlayChild.stdin?.writable) {
      return
    }
    try {
      this.overlayChild.stdin.write(`${JSON.stringify(cmd)}\n`)
    } catch {
      // Ignore write failures if overlay exited
    }
  }

  private async syncOverlayProcess(settings: SettingsSnapshot): Promise<void> {
    const binary = resolveOverlayBinary()
    this.state.overlayPath = binary
    if (!binary) {
      await this.stopOverlayProcess()
      this.state.overlayState = 'not_built'
      return
    }
    if (isSpawnDisabled()) {
      this.state.overlayState = 'stopped'
      return
    }
    if (!settings.overlayEnabled || this.state.daemonState !== 'running') {
      await this.stopOverlayProcess()
      this.state.overlayState = 'stopped'
      return
    }
    await this.ensureOverlayRunning(settings, false)
  }

  private async ensureOverlayRunning(settings: SettingsSnapshot, allowWhenHidden: boolean): Promise<void> {
    const binary = resolveOverlayBinary()
    this.state.overlayPath = binary
    if (!binary) {
      this.state.overlayState = 'not_built'
      return
    }
    if (this.overlayChild && !this.overlayChild.killed) {
      this.sendOverlayCommand({ cmd: 'set_visible', visible: settings.overlayEnabled })
      this.state.overlayState = 'running'
      return
    }
    if (!settings.overlayEnabled && !allowWhenHidden) {
      this.state.overlayState = 'stopped'
      return
    }

    try {
      await reclaimStaleOverlay(settings.port, {
        ownPid: this.overlayChild?.pid ?? null,
        log: (msg) => this.orca.log(msg)
      })

      const overlay = spawn(binary, [], {
        // Keep stdin pipe open for commands + OS-guaranteed parent-death EOF detection
        stdio: ['pipe', 'pipe', 'pipe'],
        env: {
          ...process.env,
          SKYGLIDE_PORT: String(settings.port),
          SKYGLIDE_CONTROL_TOKEN: this.controlToken,
          SKYGLIDE_LOCALE: this.state.hostLocale ?? 'en-US',
          SKYGLIDE_WATCH_PARENT: '1',
          SKYGLIDE_PARENT_PID: String(process.pid)
        }
      })
      this.overlayChild = overlay
      this.overlayPort = settings.port
      writePidFile(overlayPidFilePath(settings.port), overlay.pid)
      this.state.overlayState = 'running'

      overlay.stdin?.on('error', () => {})
      overlay.stdout?.resume()

      overlay.stderr?.on('data', (chunk: Buffer) => {
        const line = chunk.toString('utf8').trim()
        if (line.length > 0) {
          this.orca.log(`[overlay] ${line}`)
        }
      })

      overlay.on('error', (err) => {
        removePidFileIfMatches(overlayPidFilePath(settings.port), overlay.pid)
        const wasActive = this.overlayChild === overlay
        if (wasActive) {
          this.overlayChild = null
        }
        if (wasActive && !this.disposed) {
          this.state.overlayState = 'error'
          this.orca.log(`[overlay] Failed launching SkyGlide Overlay: ${err.message}`)
          this.broadcastState()
        }
      })

      overlay.on('exit', (code, signal) => {
        removePidFileIfMatches(overlayPidFilePath(settings.port), overlay.pid)
        const wasActive = this.overlayChild === overlay
        if (wasActive) {
          this.overlayChild = null
        }
        if (wasActive && !this.disposed) {
          this.state.overlayState = code === 0 || signal === 'SIGTERM' ? 'stopped' : 'error'
          this.broadcastState()
        }
      })

      if (!settings.overlayEnabled) {
        this.sendOverlayCommand({ cmd: 'set_visible', visible: false })
      }
    } catch (err) {
      this.state.overlayState = 'error'
      this.orca.log(
        `Failed launching SkyGlide Overlay: ${err instanceof Error ? err.message : String(err)}`
      )
    }
  }

  private async stopOverlayProcess(): Promise<void> {
    const overlay = this.overlayChild
    const port = this.overlayPort ?? this.state.config.port
    this.overlayChild = null
    if (!overlay || overlay.killed) {
      if (overlay?.pid) {
        removePidFileIfMatches(overlayPidFilePath(port), overlay.pid)
      }
      if (this.state.overlayState === 'running') {
        this.state.overlayState = this.state.overlayPath ? 'stopped' : 'not_built'
      }
      return
    }

    try {
      if (overlay.stdin?.writable) {
        overlay.stdin.write(`${JSON.stringify({ cmd: 'quit' })}\n`)
      }
    } catch {
      // Ignore
    }

    await new Promise<void>((resolveStop) => {
      const timer = setTimeout(() => {
        try {
          overlay.kill('SIGKILL')
        } catch {
          // Ignore
        }
        resolveStop()
      }, 900)

      overlay.once('exit', () => {
        clearTimeout(timer)
        resolveStop()
      })
      try {
        overlay.kill('SIGTERM')
      } catch {
        clearTimeout(timer)
        resolveStop()
      }
    })
    removePidFileIfMatches(overlayPidFilePath(port), overlay.pid)
    this.state.overlayState = this.state.overlayPath ? 'stopped' : 'not_built'
  }

  private startEventStream(): void {
    this.sseAbort?.abort()
    const abort = new AbortController()
    this.sseAbort = abort

    void (async () => {
      try {
        const resp = await fetch(`${this.baseUrl()}/events`, {
          headers: this.authHeaders({ Accept: 'text/event-stream' }),
          signal: abort.signal
        })
        if (!resp.ok || !resp.body) return
        const reader = resp.body.getReader()
        const decoder = new TextDecoder()
        let buf = ''

        while (!abort.signal.aborted && !this.disposed) {
          const { done, value } = await reader.read()
          if (done) break
          buf += decoder.decode(value, { stream: true })
          let nl = buf.indexOf('\n')
          while (nl !== -1) {
            const line = buf.slice(0, nl).trim()
            buf = buf.slice(nl + 1)
            if (line.startsWith('data:')) {
              const jsonText = line.slice(5).trim()
              if (jsonText.length > 0) {
                this.handleDaemonEvent(jsonText)
              }
            }
            nl = buf.indexOf('\n')
          }
        }
      } catch {
        // Ignore abort errors on shutdown/restart
      }
    })()
  }

  private handleDaemonEvent(rawJson: string): void {
    try {
      const ev = JSON.parse(rawJson) as Record<string, unknown>
      const type = String(ev.type ?? '')

      if (type === 'run_started') {
        const runId = String(ev.run_id ?? '')
        this.activeStepsRunId = runId.length > 0 ? runId : null
        this.state.activeRun = {
          runId,
          op: String(ev.op ?? 'task'),
          mode: asMode(ev.mode),
          goal: String(ev.goal ?? ''),
          startedAtMs: Number(ev.at_ms ?? Date.now())
        }
        this.state.liveSteps = []
      } else if (type === 'step' && ev.step && typeof ev.step === 'object') {
        const stepRunId = typeof ev.run_id === 'string' && ev.run_id.length > 0 ? ev.run_id : null
        const next = nextLiveStepsState(
          this.state.liveSteps,
          this.activeStepsRunId,
          stepRunId,
          ev.step as StepOutcome
        )
        this.state.liveSteps = next.liveSteps
        this.activeStepsRunId = next.activeStepsRunId
      } else if (type === 'run_finished' && ev.record && typeof ev.record === 'object') {
        const record = ev.record as RunRecord
        this.state.activeRun = null
        if (record.runId) {
          this.activeStepsRunId = record.runId
        }
        this.state.history = [
          record,
          ...this.state.history.filter((r) => r.runId !== record.runId)
        ].slice(0, 20)
      } else if (type === 'emergency_stop') {
        this.state.activeRun = null
        this.state.pendingApproval = null
      } else if (type === 'config_updated' && ev.config && typeof ev.config === 'object') {
        const updatedCfg = ev.config as DaemonConfigView
        this.state.config = updatedCfg
        void this.persistVoiceStateFromConfig(updatedCfg)
      } else if (type === 'warm_session_changed') {
        this.state.config.warmSessionState = asWarmState(ev.state)
        if (typeof ev.turns === 'number') {
          this.state.config.warmSessionTurns = ev.turns
        }
        this.state.config.warmSessionError = typeof ev.error === 'string' ? ev.error : null
      } else if (type === 'overlay_hint' && ev.kind === 'approval_request') {
        const aid = typeof ev.approvalId === 'string' ? ev.approvalId : ''
        if (aid) {
          this.state.pendingApproval = {
            approvalId: aid,
            runId: typeof ev.runId === 'string' ? ev.runId : '',
            action: typeof ev.action === 'string' ? ev.action : String(ev.stepText ?? ''),
            code: typeof ev.label === 'string' ? ev.label : 'risky-action-blocked',
            reason: typeof ev.reason === 'string' ? ev.reason : '',
            app: typeof ev.app === 'string' ? ev.app : '',
            windowTitle: typeof ev.windowTitle === 'string' ? ev.windowTitle : '',
            bounds:
              ev.bounds && typeof ev.bounds === 'object'
                ? (ev.bounds as PendingApprovalInfo['bounds'])
                : null,
            createdAtMs: typeof ev.at_ms === 'number' ? ev.at_ms : Date.now(),
            expiresAtMs: typeof ev.expiresAtMs === 'number' ? ev.expiresAtMs : Date.now() + 30000,
            timeoutMs: typeof ev.timeoutMs === 'number' ? ev.timeoutMs : 30000
          }
        }
      } else if (type === 'overlay_hint' && ev.kind === 'approval_resolved') {
        const aid = typeof ev.approvalId === 'string' ? ev.approvalId : ''
        if (!aid || this.state.pendingApproval?.approvalId === aid) {
          this.state.pendingApproval = null
        }
      } else if (type === 'overlay_hint' && ev.kind === 'window_frame') {
        const modeStr = typeof ev.mode === 'string' ? ev.mode.toLowerCase() : ''
        const stateStr = typeof ev.state === 'string' ? ev.state.toLowerCase() : 'observing'
        if (modeStr !== 'background') {
          if (stateStr === 'clear' || stateStr === 'success' || stateStr === 'stopped') {
            this.state.activeWindowGlow = null
          } else if (typeof ev.app === 'string' && ev.app.trim().length > 0) {
            this.state.activeWindowGlow = {
              app: ev.app.trim(),
              windowTitle: typeof ev.windowTitle === 'string' ? ev.windowTitle : null,
              state: stateStr || 'acting',
              updatedAtMs: typeof ev.at_ms === 'number' ? ev.at_ms : Date.now()
            }
          }
        }
      } else if (type === 'overlay_hint' && ev.kind === 'overlay_clear') {
        this.state.activeWindowGlow = null
      } else if (type === 'agent_handoff') {
        const normalized = normalizeAgentHandoff(ev.handoff)
        if (normalized) {
          this.state.lastHandoff = normalized
        }
      } else if (type === 'voice_session_state') {
        this.state.voiceSession = {
          open: Boolean(ev.open),
          phase: asVoiceSessionPhase(ev.phase),
          partialText: typeof ev.partialText === 'string' ? ev.partialText : null,
          finalText: typeof ev.finalText === 'string' ? ev.finalText : null,
          presetLabel:
            typeof ev.presetLabel === 'string'
              ? ev.presetLabel
              : (this.state.voiceSession?.presetLabel ?? null),
          bargeInCount:
            typeof ev.bargeInCount === 'number'
              ? ev.bargeInCount
              : (this.state.voiceSession?.bargeInCount ?? 0),
          updatedAtMs: typeof ev.at_ms === 'number' ? ev.at_ms : Date.now()
        }
      } else if (type === 'voice_preset_progress') {
        const pid = typeof ev.presetId === 'string' ? ev.presetId : ''
        const dlStatus = typeof ev.status === 'string' ? ev.status : ''
        const pct = typeof ev.percent === 'number' ? ev.percent : 0
        const dlBytes = typeof ev.downloadedBytes === 'number' ? ev.downloadedBytes : 0
        const totBytes = typeof ev.totalBytes === 'number' ? ev.totalBytes : 0
        const autoAct = Boolean(ev.autoActivated)
        const dlErr = typeof ev.error === 'string' ? ev.error : null
        if (pid && this.state.voicePresets) {
          this.state.voicePresets = {
            ...this.state.voicePresets,
            presets: this.state.voicePresets.presets.map((item) => {
              if (item.id !== pid) return item
              if (dlStatus === 'downloading') {
                return {
                  ...item,
                  status: 'downloading',
                  downloadPercent: pct,
                  downloadedBytes: dlBytes,
                  totalBytes: totBytes,
                  error: null
                }
              }
              if (dlStatus === 'ready') {
                return {
                  ...item,
                  status: 'ready',
                  downloadPercent: 100,
                  downloadedBytes: dlBytes || item.sizeBytes,
                  totalBytes: totBytes || item.sizeBytes,
                  deletable: true,
                  error: null
                }
              }
              if (dlStatus === 'cancelled') {
                return {
                  ...item,
                  status: 'not_downloaded',
                  downloadPercent: null,
                  downloadedBytes: null,
                  error: null
                }
              }
              if (dlStatus === 'error') {
                return {
                  ...item,
                  status: 'error',
                  downloadPercent: null,
                  error: dlErr
                }
              }
              return item
            })
          }
        }
        if (dlStatus === 'ready' || dlStatus === 'cancelled' || dlStatus === 'error') {
          if (autoAct && pid) {
            const matched = this.state.voicePresets?.presets.find((item) => item.id === pid)
            void this.persistVoiceState({
              voiceEngine: 'local-whisper',
              voicePresetId: pid,
              speechModel: matched?.fileName ?? matched?.modelId ?? pid,
              speechModelPath: matched?.localPath ?? undefined,
              activeVoiceLabel: matched?.name ?? undefined
            }).then(() => this.refreshStatus())
          }
          void this.getVoicePresets(false)
        }
      }

      const payload: DaemonEventPayload = {
        type,
        runId:
          typeof ev.run_id === 'string'
            ? ev.run_id
            : typeof ev.runId === 'string'
              ? ev.runId
              : null,
        step: ev.step as StepOutcome | undefined,
        record: ev.record as RunRecord | undefined,
        reason: typeof ev.reason === 'string' ? ev.reason : undefined,
        round: typeof ev.round === 'number' ? ev.round : undefined,
        state: typeof ev.state === 'string' ? asWarmState(ev.state) : undefined,
        turns: typeof ev.turns === 'number' ? ev.turns : undefined,
        model: typeof ev.model === 'string' ? ev.model : null,
        error: typeof ev.error === 'string' ? ev.error : null,
        approvalId: typeof ev.approvalId === 'string' ? ev.approvalId : null,
        decision: typeof ev.decision === 'string' ? ev.decision : null,
        pendingApproval: this.state.pendingApproval,
        voiceSession: this.state.voiceSession ?? null,
        lastHandoff: this.state.lastHandoff ?? null,
        presetId: typeof ev.presetId === 'string' ? ev.presetId : null,
        downloadStatus:
          type === 'voice_preset_progress' && typeof ev.status === 'string' ? ev.status : null,
        downloadPercent: typeof ev.percent === 'number' ? ev.percent : null,
        downloadedBytes: typeof ev.downloadedBytes === 'number' ? ev.downloadedBytes : null,
        totalBytes: typeof ev.totalBytes === 'number' ? ev.totalBytes : null,
        autoActivated: typeof ev.autoActivated === 'boolean' ? ev.autoActivated : undefined,
        atMs: typeof ev.at_ms === 'number' ? ev.at_ms : Date.now()
      }
      this.orca.panels.post('skyglide.event', payload)
      this.broadcastState()
      void this.updateStatusBar()
    } catch {
      // Malformed event ignored
    }
  }

  private async updateStatusBar(): Promise<void> {
    if (!this.orca.host.has('statusBar.update')) return
    let text = 'SkyGlide'
    let tone: 'neutral' | 'accent' | 'success' | 'warning' | 'danger' = 'neutral'
    let tooltip = `SkyGlide MCP: ${this.state.mcpUrl}`

    const bsStatus = this.state.bootstrapState.status
    if (bsStatus === 'downloading' || bsStatus === 'verifying' || bsStatus === 'extracting') {
      text =
        typeof this.state.bootstrapState.percent === 'number'
          ? `SkyGlide · ${this.state.bootstrapState.percent}%`
          : 'SkyGlide · Installing'
      tone = 'accent'
      tooltip = `Installing SkyGlide v${this.state.bootstrapState.expectedVersion} (${bsStatus})`
    } else if (this.state.activeRun) {
      text = `SkyGlide · Running`
      tone = 'accent'
      tooltip = `Active: ${this.state.activeRun.goal}`
    } else if (this.state.daemonState === 'running') {
      const isAgy = this.state.config.resolvedPlannerProvider === 'antigravity-cli'
      const warm = this.state.config.warmSessionState
      if (isAgy && (warm === 'warm' || warm === 'warming' || warm === 'busy')) {
        text = `SkyGlide · agy ${warm}`
      } else {
        text = `SkyGlide · ${this.state.config.defaultMode}`
      }
      tone = this.state.permissions.accessibilityTrusted ? 'success' : 'warning'
      const acct = this.state.config.accountLabel ?? this.state.config.resolvedPlannerProvider
      tooltip = this.state.permissions.accessibilityTrusted
        ? `Ready (${this.state.config.defaultMode}) · ${acct} · ${this.state.config.plannerModel}`
        : `Running, awaiting macOS Accessibility permission (${acct})`
    } else if (this.state.daemonState === 'binary_missing' || this.state.daemonState === 'error') {
      text = 'SkyGlide · Offline'
      tone = 'danger'
      tooltip = this.state.lastError ?? 'Daemon offline'
    }

    try {
      await this.orca.host.call('statusBar.update', {
        id: 'skyglide-status',
        text,
        tone,
        tooltip
      })
    } catch {
      // Ignore if statusBar.update unavailable in test harness
    }
  }

  private async notify(message: string): Promise<void> {
    if (!this.orca.host.has('notifications.show')) return
    try {
      await this.orca.host.call('notifications.show', {
        title: 'SkyGlide',
        body: message
      })
    } catch {
      // Ignore
    }
  }

  private broadcastState(): void {
    try {
      this.orca.panels.post('skyglide.state', this.cloneState())
    } catch {
      // Ignore if no panel subscribed
    }
  }

  private cloneState(): SkyGlideStateSnapshot {
    return JSON.parse(JSON.stringify(this.state)) as SkyGlideStateSnapshot
  }

  private installProcessHooks(): void {
    if (this.processHooksInstalled) return
    this.processHooksInstalled = true
    process.on('exit', this.handleProcessExit)
    process.on('SIGTERM', this.handleProcessSigTerm)
    process.on('SIGINT', this.handleProcessSigInt)
  }

  private removeProcessHooks(): void {
    if (!this.processHooksInstalled) return
    this.processHooksInstalled = false
    process.off('exit', this.handleProcessExit)
    process.off('SIGTERM', this.handleProcessSigTerm)
    process.off('SIGINT', this.handleProcessSigInt)
  }

  private killChildrenSync(): void {
    const overlay = this.overlayChild
    this.overlayChild = null
    if (overlay) {
      try {
        if (!overlay.killed && overlay.exitCode === null) {
          overlay.kill('SIGTERM')
        }
      } catch {
        // Ignore
      }
      if (this.overlayPort !== null) {
        removePidFileIfMatches(overlayPidFilePath(this.overlayPort), overlay.pid)
      }
    }

    const child = this.child
    this.child = null
    if (child) {
      try {
        if (!child.killed && child.exitCode === null) {
          child.kill('SIGTERM')
        }
      } catch {
        // Ignore
      }
      if (this.daemonPort !== null) {
        removePidFileIfMatches(daemonPidFilePath(this.daemonPort), child.pid)
      }
    }
  }

  private handleTerminationSignal(signal: 'SIGTERM' | 'SIGINT'): void {
    const otherListeners = process.listenerCount(signal) - 1
    this.killChildrenSync()
    void this.dispose()
    if (otherListeners <= 0) {
      this.removeProcessHooks()
      try {
        process.kill(process.pid, signal)
      } catch {
        process.exit(0)
      }
    }
  }

  private async stopChildProcess(): Promise<void> {
    this.sseAbort?.abort()
    this.sseAbort = null
    const child = this.child
    const port = this.daemonPort ?? this.state.config.port
    this.child = null
    if (!child || child.killed) {
      if (child?.pid) {
        removePidFileIfMatches(daemonPidFilePath(port), child.pid)
      }
      return
    }

    await new Promise<void>((resolveStop) => {
      const timer = setTimeout(() => {
        try {
          child.kill('SIGKILL')
        } catch {
          // Ignore
        }
        resolveStop()
      }, 1000)

      child.once('exit', () => {
        clearTimeout(timer)
        resolveStop()
      })
      try {
        child.kill('SIGTERM')
      } catch {
        clearTimeout(timer)
        resolveStop()
      }
    })
    removePidFileIfMatches(daemonPidFilePath(port), child.pid)
  }

  async dispose(): Promise<void> {
    this.disposed = true
    this.removeProcessHooks()
    this.bootstrapAbort?.abort()
    this.bootstrapAbort = null
    this.settingsSub?.dispose()
    this.settingsSub = null
    await this.stopOverlayProcess()
    await this.stopChildProcess()
  }
}

export default async function activate(orca: OrcaWorkerApi): Promise<void> {
  if (activeController) {
    await activeController.dispose()
  }
  const runtime = new WorkerRuntime(orca)
  activeController = runtime
  await runtime.init()
}

export async function deactivate(): Promise<void> {
  if (activeController) {
    await activeController.dispose()
    activeController = null
  }
}
