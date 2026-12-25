import {
  atom,
  Badge,
  Box,
  Button,
  Callout,
  Card,
  Code,
  Collapsible,
  EmptyState,
  env,
  Field,
  Heading,
  IconButton,
  Image,
  Input,
  KeyValue,
  List,
  ListItem,
  plugin,
  Progress,
  read,
  RelativeTime,
  Row,
  Select,
  Separator,
  set,
  Spinner,
  Stack,
  Switch,
  Tab,
  Table,
  Tabs,
  Text,
  update,
  type PanelContext,
  type TableColumn,
  type TableRow
} from 'orca'
import {
  asLocalePreference,
  bootstrapStageLabel,
  daemonStateLabel,
  executionModeLabel,
  formatPresetSize,
  formatWarmSession,
  getLanguageOptions,
  getSpeechLanguageOptions,
  overlayStateLabel,
  providerLabel,
  resolveLocale,
  runStatusLabel,
  t,
  voiceBadgeLabel,
  voiceQualityLabel,
  warmStateLabel,
  type LocalePreference,
  type MessageKey,
  type SupportedLocale
} from './i18n.ts'
import type {
  AgentHandoffDelivery,
  ExecutionMode,
  OverlayState,
  PlannerProvider,
  RealtimeProviderId,
  RunRecord,
  SkillStatus,
  SkyGlideStateSnapshot,
  SpeechLanguage,
  StepOutcome,
  VoiceEngine,
  VoicePresetItem,
  VoicePresetQuality,
  VoicePresetTab,
  VoiceSessionPhase,
  WarmSessionState
} from './protocol.ts'

export type PanelView = 'home' | 'active' | 'settings'
export type SettingsTab = 'voice' | 'engine' | 'system'

const INITIAL_STATE: SkyGlideStateSnapshot = {
  daemonState: 'starting',
  daemonPath: null,
  overlayState: 'stopped',
  overlayPath: null,
  bootstrapState: {
    status: 'idle',
    installedVersion: null,
    expectedVersion: '0.9.1',
    error: null
  },
  skillStatus: null,
  mcpUrl: 'http://127.0.0.1:17420/mcp',
  uptimeMs: 0,
  lastError: null,
  hasApiKey: false,
  hasSpeechApiKey: false,
  realtimeKeyStatus: {
    'qwen-omni': false,
    'gemini-live': false,
    openai: false
  },
  hostLocale: null,
  permissions: {
    accessibilityTrusted: false,
    screenRecordingGranted: false,
    platform: 'darwin'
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
  voiceSession: {
    open: false,
    phase: 'closed',
    partialText: null,
    finalText: null,
    presetLabel: null,
    bargeInCount: 0,
    updatedAtMs: 0
  },
  lastHandoff: null,
  activeWindowGlow: null,
  activeRun: null,
  pendingApproval: null,
  liveSteps: [],
  history: []
}

const AUTO_MODEL_OPTION = '__auto__'

const PROVIDER_VALUES: readonly PlannerProvider[] = [
  'auto',
  'antigravity-cli',
  'claude-cli',
  'codex-cli',
  'gemini-cli',
  'openai-compatible'
]

type FeedbackTone = 'success' | 'danger' | 'warning' | 'neutral'

type FeedbackState =
  | { tone: FeedbackTone; kind: 'raw'; message: string }
  | { tone: FeedbackTone; kind: 'key'; key: MessageKey; vars?: Record<string, string | number> }
  | { tone: FeedbackTone; kind: 'daemonState'; state: SkyGlideStateSnapshot['daemonState'] }
  | { tone: FeedbackTone; kind: 'modeUpdated'; mode: ExecutionMode }
  | { tone: FeedbackTone; kind: 'providerUpdated'; provider: PlannerProvider }
  | { tone: FeedbackTone; kind: 'warmTriggered'; state: WarmSessionState }
  | { tone: FeedbackTone; kind: 'overlayToggled'; state: OverlayState }

const stateAtom = atom<SkyGlideStateSnapshot>('skyglide.state', INITIAL_STATE)
const loadingAtom = atom<boolean>('skyglide.loading', true)
const busyAtom = atom<boolean>('skyglide.busy', false)
const feedbackAtom = atom<FeedbackState | null>('skyglide.feedback', null)
const viewAtom = atom<PanelView>('skyglide.view', 'home', { persist: 'plugin' })
const returnViewAtom = atom<'home' | 'active'>('skyglide.returnView', 'home')
const localePrefAtom = atom<LocalePreference>('uiLocale', 'auto', { persist: 'storage' })
const providerDraftAtom = atom<PlannerProvider>('skyglide.providerDraft', 'auto')
const baseUrlDraftAtom = atom<string>('skyglide.baseUrlDraft', 'https://api.openai.com/v1')
const modelDraftAtom = atom<string>('skyglide.modelDraft', '')
const apiKeyDraftAtom = atom<string>('skyglide.apiKeyDraft', '')
const quickRunDraftAtom = atom<string>('skyglide.quickRunDraft', '')
const voiceEngineDraftAtom = atom<VoiceEngine>('skyglide.voiceEngineDraft', 'apple')
const speechBaseUrlDraftAtom = atom<string>('skyglide.speechBaseUrlDraft', 'http://127.0.0.1:8000/v1')
const speechModelDraftAtom = atom<string>('skyglide.speechModelDraft', 'Qwen3-ASR-0.6B')
const speechApiKeyDraftAtom = atom<string>('skyglide.speechApiKeyDraft', '')
const voiceHubTabAtom = atom<VoicePresetTab>('skyglide.voiceHubTab', 'local', {
  persist: 'plugin'
})
const settingsTabAtom = atom<SettingsTab>('skyglide.settingsTab', 'voice', {
  persist: 'plugin'
})
const selectedRealtimeProviderAtom = atom<RealtimeProviderId | null>(
  'skyglide.selectedRealtimeProvider',
  null
)
const cloudKeyPresetIdAtom = atom<string | null>('skyglide.cloudKeyPresetId', null)
const cloudPresetKeyDraftAtom = atom<string>('skyglide.cloudPresetKeyDraft', '')
const voiceScanningAtom = atom<boolean>('skyglide.voiceScanning', false)
const REALTIME_PROVIDER_ORDER: readonly RealtimeProviderId[] = [
  'openai',
  'gemini-live',
  'qwen-omni'
]

const REALTIME_OFFICIAL_URLS: Record<RealtimeProviderId, string> = {
  'qwen-omni': 'wss://dashscope.aliyuncs.com/api-ws/v1/realtime',
  'gemini-live':
    'wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent',
  openai: 'wss://api.openai.com/v1/realtime'
}

export interface RealtimeModelChip {
  id: string
  label: string
}

export const REALTIME_MODEL_PRESETS: Record<RealtimeProviderId, readonly RealtimeModelChip[]> = {
  openai: [
    { id: 'gpt-realtime-2.1', label: 'gpt-realtime-2.1' },
    { id: 'gpt-live-1.1', label: 'gpt-live-1.1' },
    { id: 'gpt-realtime-2', label: 'gpt-realtime-2' },
    { id: 'gpt-realtime-mini', label: 'gpt-realtime-mini' },
    { id: 'gpt-live-1', label: 'gpt-live-1' }
  ],
  'gemini-live': [
    { id: 'gemini-3.8-live', label: 'gemini-3.8-live' },
    {
      id: 'gemini-3.8-live-extended-thinking',
      label: 'gemini-3.8-live · thinking'
    },
    { id: 'gemini-live-duplex-1', label: 'gemini-live-duplex-1' },
    { id: 'gemini-live-1', label: 'gemini-live-1' },
    {
      id: 'models/gemini-2.5-flash-native-audio-preview-12-2025',
      label: 'gemini-2.5-flash-native'
    }
  ],
  'qwen-omni': [
    { id: 'qwen3-omni-flash-realtime', label: 'qwen3-omni-flash-realtime' },
    { id: 'qwen-omni-turbo-realtime', label: 'qwen-omni-turbo-realtime' },
    { id: 'qwen2.5-omni-7b', label: 'qwen2.5-omni-7b' }
  ]
}

function formatRealtimeModelLabel(provider: RealtimeProviderId, modelId: string): string {
  const known = REALTIME_MODEL_PRESETS[provider].find((chip) => chip.id === modelId)
  if (known) return known.label
  return modelId.startsWith('models/') ? modelId.slice('models/'.length) : modelId
}

function getRealtimeModelChips(
  provider: RealtimeProviderId,
  serverModels?: readonly string[] | null
): RealtimeModelChip[] {
  const chips: RealtimeModelChip[] = [...REALTIME_MODEL_PRESETS[provider]]
  const seen = new Set(chips.map((c) => c.id))
  for (const modelId of serverModels ?? []) {
    const trimmed = modelId.trim()
    if (!trimmed || seen.has(trimmed)) continue
    seen.add(trimmed)
    chips.push({ id: trimmed, label: formatRealtimeModelLabel(provider, trimmed) })
  }
  return chips
}

function shortRealtimeProviderLabel(provider: RealtimeProviderId): string {
  switch (provider) {
    case 'gemini-live':
      return 'Gemini Live'
    case 'openai':
      return 'OpenAI'
    default:
      return 'Qwen-Omni'
  }
}

function shortEndpointHost(url: string, officialUrl: string): string | null {
  const trimmed = url.trim()
  if (!trimmed || trimmed === officialUrl) return null
  try {
    return new URL(trimmed).host || trimmed
  } catch {
    return trimmed.replace(/^[a-z]+:\/\//i, '').split('/')[0] || trimmed
  }
}

function asSettingsTab(value: unknown): SettingsTab {
  if (value === 'engine' || value === 'system' || value === 'voice') {
    return value
  }
  return 'voice'
}

function isLoopbackRealtimeUrl(url: string): boolean {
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

const realtimeKeyDraftsAtom = atom<Record<RealtimeProviderId, string>>('skyglide.realtimeKeyDrafts', {
  'qwen-omni': '',
  'gemini-live': '',
  openai: ''
})
const realtimeVoiceDraftsAtom = atom<Record<RealtimeProviderId, string>>('skyglide.realtimeVoiceDrafts', {
  'qwen-omni': 'Cherry',
  'gemini-live': 'Aoede',
  openai: 'marin'
})
const realtimeModelDraftsAtom = atom<Record<RealtimeProviderId, string>>('skyglide.realtimeModelDrafts', {
  'qwen-omni': 'qwen3-omni-flash-realtime',
  'gemini-live': 'models/gemini-2.5-flash-native-audio-preview-12-2025',
  openai: 'gpt-realtime-mini'
})
const realtimeEndpointDraftsAtom = atom<Record<RealtimeProviderId, string>>('skyglide.realtimeEndpointDrafts', {
  'qwen-omni': REALTIME_OFFICIAL_URLS['qwen-omni'],
  'gemini-live': REALTIME_OFFICIAL_URLS['gemini-live'],
  openai: REALTIME_OFFICIAL_URLS.openai
})

function asPanelView(value: unknown): PanelView {
  if (value === 'active' || value === 'settings' || value === 'home') {
    return value
  }
  return 'home'
}

function openSettings(from: 'home' | 'active'): void {
  set(returnViewAtom, from)
  set(feedbackAtom, null)
  set(viewAtom, 'settings')
}

function handleBackFromSettings(): void {
  set(feedbackAtom, null)
  set(viewAtom, read(returnViewAtom))
}

function syncDraftsFromState(snap: SkyGlideStateSnapshot): void {
  set(providerDraftAtom, snap.config.plannerProvider)
  set(baseUrlDraftAtom, snap.config.plannerBaseUrl)
  set(
    modelDraftAtom,
    typeof snap.config.configuredPlannerModel === 'string'
      ? snap.config.configuredPlannerModel
      : ''
  )
  set(voiceEngineDraftAtom, snap.config.voiceEngine ?? 'apple')
  set(speechBaseUrlDraftAtom, snap.config.speechBaseUrl || 'http://127.0.0.1:8000/v1')
  set(speechModelDraftAtom, snap.config.speechModel || 'Qwen3-ASR-0.6B')

  const presets = snap.voicePresets?.presets ?? []
  const nextVoices = { ...read(realtimeVoiceDraftsAtom) }
  const nextModels = { ...read(realtimeModelDraftsAtom) }
  const nextEndpoints = { ...read(realtimeEndpointDraftsAtom) }
  for (const preset of presets) {
    if (preset.kind === 'cloud-realtime' && preset.provider) {
      if (preset.voice) nextVoices[preset.provider] = preset.voice
      if (preset.modelId) nextModels[preset.provider] = preset.modelId
      if (preset.baseUrl) nextEndpoints[preset.provider] = preset.baseUrl
    }
  }
  set(realtimeVoiceDraftsAtom, nextVoices)
  set(realtimeModelDraftsAtom, nextModels)
  set(realtimeEndpointDraftsAtom, nextEndpoints)
}

function setErrorFeedback(err: unknown, fallbackKey: MessageKey): void {
  if (err instanceof Error && err.message.trim().length > 0) {
    set(feedbackAtom, { tone: 'danger', kind: 'raw', message: err.message })
  } else {
    set(feedbackAtom, { tone: 'danger', kind: 'key', key: fallbackKey })
  }
}

function renderFeedbackMessage(locale: SupportedLocale, fb: FeedbackState): string {
  switch (fb.kind) {
    case 'raw':
      return fb.message
    case 'key':
      return t(locale, fb.key, fb.vars)
    case 'daemonState':
      return t(locale, 'feedback.daemonState', { state: daemonStateLabel(locale, fb.state) })
    case 'modeUpdated':
      return t(locale, 'feedback.modeUpdated', { mode: executionModeLabel(locale, fb.mode) })
    case 'providerUpdated':
      return t(locale, 'feedback.providerUpdated', { provider: providerLabel(locale, fb.provider) })
    case 'warmTriggered':
      return t(locale, 'feedback.warmTriggered', { state: warmStateLabel(locale, fb.state) })
    case 'overlayToggled':
      return t(locale, 'feedback.overlayToggled', { state: overlayStateLabel(locale, fb.state) })
  }
}

async function fetchInitialState(signal?: AbortSignal): Promise<void> {
  try {
    const snap = await plugin.request('skyglide.getState', {}, { signal })
    set(stateAtom, snap)
    syncDraftsFromState(snap)
  } catch (err) {
    setErrorFeedback(err, 'feedback.connectFailed')
  } finally {
    set(loadingAtom, false)
  }
}

export function setup(ctx: PanelContext): void {
  ctx.subscriptions.push(
    plugin.on('skyglide.state', (snap) => {
      set(stateAtom, snap)
      set(loadingAtom, false)
    })
  )

  ctx.subscriptions.push(
    plugin.on('skyglide.event', (ev) => {
      if (ev.type === 'emergency_stop') {
        set(
          feedbackAtom,
          ev.reason
            ? { tone: 'warning', kind: 'raw', message: ev.reason }
            : { tone: 'warning', kind: 'key', key: 'feedback.emergencyStopTriggered' }
        )
      } else if (ev.type === 'run_started') {
        update(stateAtom, (prev) => ({
          ...prev,
          liveSteps: []
        }))
      } else if (ev.type === 'step' && ev.step) {
        const incoming = ev.step as StepOutcome
        update(stateAtom, (prev) => ({
          ...prev,
          liveSteps:
            incoming.index === 0 && prev.liveSteps.length > 0
              ? [incoming]
              : [...prev.liveSteps.slice(-49), incoming]
        }))
      } else if (ev.type === 'warm_session_changed' && ev.state) {
        update(stateAtom, (prev) => ({
          ...prev,
          config: {
            ...prev.config,
            warmSessionState: ev.state as WarmSessionState,
            warmSessionTurns:
              typeof ev.turns === 'number' ? ev.turns : prev.config.warmSessionTurns,
            warmSessionError: typeof ev.error === 'string' ? ev.error : null
          }
        }))
      } else if (ev.type === 'agent_handoff' && ev.lastHandoff) {
        update(stateAtom, (prev) => ({
          ...prev,
          lastHandoff: ev.lastHandoff ?? prev.lastHandoff
        }))
      } else if (ev.type === 'window_glow_changed') {
        update(stateAtom, (prev) => ({
          ...prev,
          activeWindowGlow: ev.activeWindowGlow ?? null
        }))
      } else if (ev.type === 'voice_session_state' && ev.voiceSession) {
        update(stateAtom, (prev) => ({
          ...prev,
          voiceSession: ev.voiceSession ?? prev.voiceSession
        }))
      } else if (ev.type === 'voice_preset_progress' && ev.presetId) {
        update(stateAtom, (prev) => {
          if (!prev.voicePresets) return prev
          const dlStatus = ev.downloadStatus ?? ''
          return {
            ...prev,
            voicePresets: {
              ...prev.voicePresets,
              presets: prev.voicePresets.presets.map((p) => {
                if (p.id !== ev.presetId) return p
                if (dlStatus === 'downloading') {
                  return {
                    ...p,
                    status: 'downloading',
                    downloadPercent:
                      typeof ev.downloadPercent === 'number' ? ev.downloadPercent : p.downloadPercent,
                    downloadedBytes:
                      typeof ev.downloadedBytes === 'number' ? ev.downloadedBytes : p.downloadedBytes,
                    totalBytes: typeof ev.totalBytes === 'number' ? ev.totalBytes : p.totalBytes,
                    error: null
                  }
                }
                if (dlStatus === 'ready') {
                  return {
                    ...p,
                    status: 'ready',
                    downloadPercent: 100,
                    deletable: true,
                    error: null
                  }
                }
                if (dlStatus === 'cancelled') {
                  return {
                    ...p,
                    status: 'not_downloaded',
                    downloadPercent: null,
                    error: null
                  }
                }
                if (dlStatus === 'error') {
                  return {
                    ...p,
                    status: 'error',
                    downloadPercent: null,
                    error: ev.error ?? p.error
                  }
                }
                return p
              })
            }
          }
        })
      }
    })
  )

  void fetchInitialState(ctx.signal)
}

function handleLocaleChange(next: string): void {
  set(localePrefAtom, asLocalePreference(next))
}

async function handleEnterSkyGlideMode(locale: SupportedLocale): Promise<void> {
  set(feedbackAtom, null)
  set(viewAtom, 'active')
  const snap = read(stateAtom)
  if (snap.config.overlayEnabled && snap.overlayState === 'stopped') {
    try {
      const updated = await plugin.request('skyglide.toggleOverlay', { enabled: true })
      set(stateAtom, updated)
    } catch {
      // Non-fatal: entering active mode still works even if overlay isn't running
    }
  }
  // v1.9 Voice-First entry: idempotently open Live Voice Mode (never auto-opened before click).
  if (!snap.voiceSession?.open) {
    try {
      await plugin.request('skyglide.enterVoiceMode', { locale })
    } catch {
      // Non-fatal: text fallback composer remains ready inside Active Mode
    }
  }
}

async function handleExitSkyGlideMode(locale: SupportedLocale): Promise<void> {
  set(feedbackAtom, null)
  const snap = read(stateAtom)
  if (snap.voiceSession?.open) {
    try {
      await plugin.request('skyglide.exitVoiceMode', { locale })
    } catch {
      // Non-fatal when closing in offline/test environments
    }
  }
  set(viewAtom, 'home')
}

async function handleEmergencyStop(): Promise<void> {
  set(busyAtom, true)
  try {
    const res = await plugin.request('skyglide.stop', {
      reason: 'Emergency stop clicked in panel'
    })
    set(
      feedbackAtom,
      res.runId
        ? { tone: 'warning', kind: 'key', key: 'feedback.abortedRun', vars: { runId: res.runId } }
        : { tone: 'warning', kind: 'key', key: 'feedback.stopAcknowledged' }
    )
  } catch (err) {
    setErrorFeedback(err, 'feedback.stopFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleRestart(): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.restart', {})
    set(stateAtom, snap)
    syncDraftsFromState(snap)
    set(feedbackAtom, {
      tone: snap.daemonState === 'running' ? 'success' : 'warning',
      kind: 'daemonState',
      state: snap.daemonState
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.restartFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleRetryBootstrap(): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.retryBootstrap', { force: true })
    set(stateAtom, snap)
    syncDraftsFromState(snap)
    if (snap.bootstrapState.status === 'ready') {
      set(feedbackAtom, {
        tone: 'success',
        kind: 'key',
        key: 'feedback.bootstrapReady',
        vars: { version: snap.bootstrapState.installedVersion ?? snap.bootstrapState.expectedVersion }
      })
    } else if (snap.bootstrapState.error) {
      set(feedbackAtom, {
        tone: 'danger',
        kind: 'raw',
        message: snap.bootstrapState.error
      })
    }
  } catch (err) {
    setErrorFeedback(err, 'feedback.bootstrapFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleModeChange(mode: string): Promise<void> {
  if (mode !== 'preview' && mode !== 'background' && mode !== 'drive') return
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.setMode', { mode: mode as ExecutionMode })
    set(stateAtom, snap)
    set(feedbackAtom, {
      tone: 'success',
      kind: 'modeUpdated',
      mode: mode as ExecutionMode
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.modeUpdateFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleProviderChange(next: string): Promise<void> {
  const valid = PROVIDER_VALUES.some((v) => v === next)
  if (!valid) return
  const provider = next as PlannerProvider
  set(providerDraftAtom, provider)
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.savePlanner', {
      plannerProvider: provider
    })
    set(stateAtom, snap)
    set(feedbackAtom, {
      tone: 'success',
      kind: 'providerUpdated',
      provider
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.providerUpdateFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleWarmPlanner(): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.warmPlanner', { reset: true })
    set(stateAtom, snap)
    set(feedbackAtom, {
      tone: 'success',
      kind: 'warmTriggered',
      state: snap.config.warmSessionState
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.warmFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleRefreshAccounts(): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.refreshAccounts', {})
    set(stateAtom, snap)
    syncDraftsFromState(snap)
    set(feedbackAtom, {
      tone: 'success',
      kind: 'key',
      key: 'feedback.accountsRefreshed',
      vars: { account: snap.config.accountLabel ?? snap.config.resolvedPlannerProvider }
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.accountsRefreshFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleSavePlanner(): Promise<void> {
  set(busyAtom, true)
  try {
    const keyDraft = read(apiKeyDraftAtom).trim()
    const snap = await plugin.request('skyglide.savePlanner', {
      plannerProvider: read(providerDraftAtom),
      plannerBaseUrl: read(baseUrlDraftAtom).trim(),
      plannerModel: read(modelDraftAtom).trim(),
      ...(keyDraft.length > 0 ? { apiKey: keyDraft } : {})
    })
    set(stateAtom, snap)
    syncDraftsFromState(snap)
    set(apiKeyDraftAtom, '')
    set(feedbackAtom, {
      tone: 'success',
      kind: 'key',
      key: keyDraft.length > 0 ? 'feedback.plannerAndKeySaved' : 'feedback.plannerSaved'
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.plannerSaveFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleClearApiKey(): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.savePlanner', { clearApiKey: true })
    set(stateAtom, snap)
    set(apiKeyDraftAtom, '')
    set(feedbackAtom, {
      tone: 'neutral',
      kind: 'key',
      key: 'feedback.apiKeyCleared'
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.apiKeyClearFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleToggleFlag(
  flag: 'enableVisionFallback' | 'enableSomGrid' | 'interactiveApproval' | 'yieldOnMouseMove',
  checked: boolean
): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.savePlanner', { [flag]: checked })
    set(stateAtom, snap)
  } catch (err) {
    setErrorFeedback(err, 'feedback.guardrailUpdateFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleRespondApproval(
  approvalId: string,
  decision: 'allow' | 'deny'
): Promise<void> {
  set(busyAtom, true)
  try {
    const res = await plugin.request('skyglide.respondApproval', { approvalId, decision })
    set(stateAtom, res.state)
    set(feedbackAtom, {
      tone: decision === 'allow' ? 'success' : 'warning',
      kind: 'key',
      key: decision === 'allow' ? 'feedback.approvalAllowed' : 'feedback.approvalDenied'
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.approvalFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleToggleOverlay(enabled?: boolean): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request(
      'skyglide.toggleOverlay',
      typeof enabled === 'boolean' ? { enabled } : {}
    )
    set(stateAtom, snap)
    set(feedbackAtom, {
      tone: snap.config.overlayEnabled ? 'success' : 'neutral',
      kind: 'overlayToggled',
      state: snap.overlayState
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.overlayToggleFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleOpenVoice(locale: SupportedLocale): Promise<void> {
  set(busyAtom, true)
  try {
    const wasOpen = Boolean(read(stateAtom).voiceSession?.open)
    const res = await plugin.request('skyglide.openVoice', { locale })
    if (res.opened || res.toggled) {
      set(feedbackAtom, {
        tone: wasOpen ? 'neutral' : 'success',
        kind: 'key',
        key: wasOpen ? 'feedback.voicePanelClosed' : 'feedback.voicePanelOpened'
      })
    } else if (res.message) {
      set(feedbackAtom, { tone: 'warning', kind: 'raw', message: res.message })
    } else {
      set(feedbackAtom, { tone: 'warning', kind: 'key', key: 'feedback.voicePanelUnavailable' })
    }
  } catch (err) {
    setErrorFeedback(err, 'feedback.voicePanelUnavailable')
  } finally {
    set(busyAtom, false)
  }
}

async function handleTestOverlay(): Promise<void> {
  set(busyAtom, true)
  try {
    const res = await plugin.request('skyglide.testOverlay', {})
    set(feedbackAtom, {
      tone: res.ok ? 'success' : 'warning',
      kind: 'key',
      key: res.ok ? 'feedback.demoPointerSent' : 'feedback.demoPointerFailed'
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.demoPointerFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleDispatchInstruction(overrideText?: string): Promise<void> {
  const text = (typeof overrideText === 'string' ? overrideText : read(quickRunDraftAtom)).trim()
  if (!text) return
  set(busyAtom, true)
  try {
    const snap = read(stateAtom)
    const res = await plugin.request('skyglide.dispatchTask', {
      text,
      mode: snap.config.defaultMode
    })
    if (res.status === 'error' && res.reason) {
      set(feedbackAtom, { tone: 'danger', kind: 'raw', message: res.reason })
    } else {
      set(quickRunDraftAtom, '')
      set(feedbackAtom, {
        tone: res.status === 'ok' || res.status === 'preview' ? 'success' : 'warning',
        kind: 'key',
        key: 'feedback.quickRunDone',
        vars: { status: res.status, totalMs: res.totalMs ?? 0 }
      })
    }
  } catch (err) {
    setErrorFeedback(err, 'feedback.quickRunFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleInstallSkill(): Promise<void> {
  set(busyAtom, true)
  try {
    const status = await plugin.request('skyglide.installSkill', {})
    update(stateAtom, (prev) => ({ ...prev, skillStatus: status }))
    if (status.conflict) {
      set(feedbackAtom, { tone: 'warning', kind: 'raw', message: status.conflict })
    } else {
      set(feedbackAtom, { tone: 'success', kind: 'key', key: 'feedback.skillInstalled' })
    }
  } catch (err) {
    setErrorFeedback(err, 'feedback.skillFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleUninstallSkill(): Promise<void> {
  set(busyAtom, true)
  try {
    const status = await plugin.request('skyglide.uninstallSkill', {})
    update(stateAtom, (prev) => ({ ...prev, skillStatus: status }))
    if (status.conflict) {
      set(feedbackAtom, { tone: 'warning', kind: 'raw', message: status.conflict })
    } else {
      set(feedbackAtom, { tone: 'neutral', kind: 'key', key: 'feedback.skillUninstalled' })
    }
  } catch (err) {
    setErrorFeedback(err, 'feedback.skillFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleSaveSpeech(): Promise<void> {
  set(busyAtom, true)
  try {
    const keyDraft = read(speechApiKeyDraftAtom).trim()
    const snap = await plugin.request('skyglide.saveSpeech', {
      voiceEngine: read(voiceEngineDraftAtom),
      voicePresetId: 'cloud-custom',
      speechBaseUrl: read(speechBaseUrlDraftAtom).trim(),
      speechModel: read(speechModelDraftAtom).trim(),
      ...(keyDraft.length > 0 ? { speechApiKey: keyDraft } : {})
    })
    set(stateAtom, snap)
    syncDraftsFromState(snap)
    set(speechApiKeyDraftAtom, '')
    set(feedbackAtom, {
      tone: 'success',
      kind: 'key',
      key: keyDraft.length > 0 ? 'feedback.speechAndKeySaved' : 'feedback.speechSaved'
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.speechSaveFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleClearSpeechKey(): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.saveSpeech', { clearSpeechApiKey: true })
    set(stateAtom, snap)
    set(speechApiKeyDraftAtom, '')
    set(feedbackAtom, { tone: 'neutral', kind: 'key', key: 'feedback.speechKeyCleared' })
  } catch (err) {
    setErrorFeedback(err, 'feedback.speechKeyClearFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleScanVoicePresets(): Promise<void> {
  set(voiceScanningAtom, true)
  try {
    const presets = await plugin.request('skyglide.getVoicePresets', { refresh: true })
    update(stateAtom, (prev) => ({
      ...prev,
      voicePresets: presets,
      config: {
        ...prev.config,
        voicePresetId: presets.activePresetId,
        activeVoiceLabel: presets.activeVoiceLabel,
        voiceEngine: presets.voiceEngine,
        speechLanguage: presets.speechLanguage
      }
    }))
    set(feedbackAtom, {
      tone: 'success',
      kind: 'key',
      key: 'feedback.voiceScanDone',
      vars: { count: presets.discoveredCount }
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.speechSaveFailed')
  } finally {
    set(voiceScanningAtom, false)
  }
}

async function handleDownloadVoicePreset(preset: VoicePresetItem): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.downloadVoicePreset', {
      presetId: preset.id,
      autoActivate: true
    })
    set(stateAtom, snap)
    set(feedbackAtom, {
      tone: 'neutral',
      kind: 'key',
      key: 'feedback.voiceDownloadStarted',
      vars: { name: preset.name }
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.voiceDownloadFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleCancelVoiceDownload(presetId: string): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.cancelVoiceDownload', { presetId })
    set(stateAtom, snap)
    set(feedbackAtom, { tone: 'neutral', kind: 'key', key: 'feedback.voiceDownloadCancelled' })
  } catch (err) {
    setErrorFeedback(err, 'feedback.voiceDownloadFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleActivateVoicePreset(
  preset: VoicePresetItem,
  speechApiKey?: string
): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.activateVoicePreset', {
      presetId: preset.id,
      ...(speechApiKey && speechApiKey.trim().length > 0
        ? { speechApiKey: speechApiKey.trim() }
        : {})
    })
    set(stateAtom, snap)
    syncDraftsFromState(snap)
    set(cloudKeyPresetIdAtom, null)
    set(cloudPresetKeyDraftAtom, '')
    set(feedbackAtom, {
      tone: 'success',
      kind: 'key',
      key: 'feedback.voicePresetActivated',
      vars: { name: preset.name }
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.voicePresetActivateFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleDeleteVoicePreset(presetId: string): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.deleteVoicePreset', { presetId })
    set(stateAtom, snap)
    syncDraftsFromState(snap)
    set(feedbackAtom, { tone: 'neutral', kind: 'key', key: 'feedback.voicePresetDeleted' })
  } catch (err) {
    setErrorFeedback(err, 'feedback.voicePresetDeleteFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleSpeechLanguageChange(next: string): Promise<void> {
  if (
    next !== 'auto' &&
    next !== 'zh-CN' &&
    next !== 'zh-TW' &&
    next !== 'en' &&
    next !== 'es' &&
    next !== 'ru'
  ) {
    return
  }
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.setSpeechLanguage', {
      language: next as SpeechLanguage
    })
    set(stateAtom, snap)
    set(feedbackAtom, { tone: 'success', kind: 'key', key: 'feedback.voiceLanguageUpdated' })
  } catch (err) {
    setErrorFeedback(err, 'feedback.speechSaveFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleSaveRealtimeProvider(
  provider: RealtimeProviderId,
  displayName: string
): Promise<void> {
  const apiKey = read(realtimeKeyDraftsAtom)[provider]?.trim() ?? ''
  const voice = read(realtimeVoiceDraftsAtom)[provider]?.trim() ?? ''
  const model = read(realtimeModelDraftsAtom)[provider]?.trim() ?? ''
  const baseUrl = read(realtimeEndpointDraftsAtom)[provider]?.trim() ?? ''

  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.saveRealtimeConfig', {
      provider,
      ...(apiKey.length > 0 ? { apiKey } : {}),
      ...(voice.length > 0 ? { voice } : {}),
      model,
      baseUrl,
      activate: true
    })
    set(stateAtom, snap)
    syncDraftsFromState(snap)
    set(selectedRealtimeProviderAtom, provider)
    update(realtimeKeyDraftsAtom, (prev) => ({ ...prev, [provider]: '' }))
    set(feedbackAtom, {
      tone: 'success',
      kind: 'key',
      key: 'feedback.realtimeSaved',
      vars: { name: displayName }
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.realtimeFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleQuickSelectRealtimeModel(
  provider: RealtimeProviderId,
  modelId: string,
  isActive: boolean,
  hasStoredKey: boolean,
  endpointUrl: string
): Promise<void> {
  update(realtimeModelDraftsAtom, (prev) => ({
    ...prev,
    [provider]: modelId
  }))
  if (!isActive || (!hasStoredKey && !isLoopbackRealtimeUrl(endpointUrl))) {
    return
  }
  const voice = read(realtimeVoiceDraftsAtom)[provider]?.trim() ?? ''
  const baseUrl = read(realtimeEndpointDraftsAtom)[provider]?.trim() ?? endpointUrl.trim()
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.saveRealtimeConfig', {
      provider,
      ...(voice.length > 0 ? { voice } : {}),
      model: modelId,
      baseUrl,
      activate: true
    })
    set(stateAtom, snap)
    syncDraftsFromState(snap)
    set(feedbackAtom, {
      tone: 'success',
      kind: 'key',
      key: 'feedback.realtimeModelSwitched',
      vars: { model: modelId }
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.realtimeFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleClearRealtimeKey(
  provider: RealtimeProviderId,
  displayName: string
): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.clearRealtimeKey', { provider })
    set(stateAtom, snap)
    update(realtimeKeyDraftsAtom, (prev) => ({ ...prev, [provider]: '' }))
    set(feedbackAtom, {
      tone: 'neutral',
      kind: 'key',
      key: 'feedback.realtimeKeyCleared',
      vars: { name: displayName }
    })
  } catch (err) {
    setErrorFeedback(err, 'feedback.realtimeFailed')
  } finally {
    set(busyAtom, false)
  }
}

async function handleToggleRealtimeAudioOutput(enabled: boolean): Promise<void> {
  set(busyAtom, true)
  try {
    const snap = await plugin.request('skyglide.saveRealtimeConfig', {
      audioOutput: enabled,
      activate: false
    })
    set(stateAtom, snap)
  } catch (err) {
    setErrorFeedback(err, 'feedback.realtimeFailed')
  } finally {
    set(busyAtom, false)
  }
}

function qualityTone(quality: VoicePresetQuality): 'success' | 'accent' | 'neutral' {
  switch (quality) {
    case 'excellent':
      return 'success'
    case 'good':
      return 'accent'
    default:
      return 'neutral'
  }
}

function badgeToneForPreset(
  badge?: string | null
): 'success' | 'accent' | 'warning' | 'neutral' {
  switch (badge) {
    case 'discovered':
      return 'success'
    case 'realtime':
      return 'accent'
    case 'metal':
      return 'accent'
    case 'cloud':
      return 'accent'
    default:
      return 'neutral'
  }
}

function realtimeProviderMeta(
  locale: SupportedLocale,
  provider: RealtimeProviderId
): { name: string; subtitle: string; highlight: string } {
  switch (provider) {
    case 'gemini-live':
      return {
        name: t(locale, 'voice.realtime.provider.geminiName'),
        subtitle: t(locale, 'voice.realtime.provider.geminiSubtitle'),
        highlight: t(locale, 'voice.realtime.provider.geminiHighlight')
      }
    case 'openai':
      return {
        name: t(locale, 'voice.realtime.provider.openaiName'),
        subtitle: t(locale, 'voice.realtime.provider.openaiSubtitle'),
        highlight: t(locale, 'voice.realtime.provider.openaiHighlight')
      }
    default:
      return {
        name: t(locale, 'voice.realtime.provider.qwenName'),
        subtitle: t(locale, 'voice.realtime.provider.qwenSubtitle'),
        highlight: t(locale, 'voice.realtime.provider.qwenHighlight')
      }
  }
}

function localizedPresetSubtitle(locale: SupportedLocale, preset: VoicePresetItem): string {
  if (preset.kind === 'discovered-local') {
    return t(locale, 'voice.hub.subtitle.discovered', { port: preset.port ?? 0 })
  }
  switch (preset.id) {
    case 'apple-speech':
      return t(locale, 'voice.hub.subtitle.apple')
    case 'whisper-large-v3-turbo-q5_0':
      return t(locale, 'voice.hub.subtitle.whisperLarge')
    case 'whisper-small-q5_1':
      return t(locale, 'voice.hub.subtitle.whisperSmall')
    case 'whisper-tiny-q5_1':
      return t(locale, 'voice.hub.subtitle.whisperTiny')
    case 'cloud-groq-whisper-v3-turbo':
      return t(locale, 'voice.hub.subtitle.groq')
    case 'cloud-openai-gpt4o-mini-transcribe':
      return t(locale, 'voice.hub.subtitle.openaiMini')
    case 'cloud-openai-whisper-1':
      return t(locale, 'voice.hub.subtitle.openaiWhisper')
    case 'cloud-custom':
      return t(locale, 'voice.hub.subtitle.custom')
    default:
      return preset.subtitle
  }
}

function fallbackPresetsList(snap: SkyGlideStateSnapshot): VoicePresetItem[] {
  const activeId =
    snap.config.voicePresetId ??
    (snap.config.voiceEngine === 'apple'
      ? 'apple-speech'
      : snap.config.voiceEngine === 'local-whisper'
        ? 'whisper-large-v3-turbo-q5_0'
        : 'cloud-custom')
  return [
    {
      id: 'apple-speech',
      tab: 'local',
      kind: 'apple-speech',
      engine: 'apple',
      name: 'Apple SpeechAnalyzer',
      subtitle: 'macOS on-device speech recognition',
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
      subtitle: '99 languages · Apple Silicon Metal',
      badge: 'metal',
      quality: 'excellent',
      sizeBytes: 574041195,
      status: 'not_downloaded',
      active: activeId === 'whisper-large-v3-turbo-q5_0',
      downloadable: true,
      deletable: false,
      requiresApiKey: false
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
      requiresApiKey: false
    },
    {
      id: 'whisper-tiny-q5_1',
      tab: 'local',
      kind: 'local-whisper',
      engine: 'local-whisper',
      name: 'Whisper Tiny',
      subtitle: 'Smallest fast offline trial download',
      badge: 'metal',
      quality: 'basic',
      sizeBytes: 32152673,
      status: 'not_downloaded',
      active: activeId === 'whisper-tiny-q5_1',
      downloadable: true,
      deletable: false,
      requiresApiKey: false
    },
    {
      id: 'realtime-qwen-omni',
      tab: 'cloud',
      kind: 'cloud-realtime',
      engine: 'cloud-realtime',
      name: 'Qwen-Omni Realtime',
      subtitle: 'Alibaba DashScope full-duplex · Chinese/bilingual excellence',
      badge: 'realtime',
      quality: 'excellent',
      sizeBytes: 0,
      status: snap.realtimeKeyStatus?.['qwen-omni'] ? 'ready' : 'needs_api_key',
      active: activeId === 'realtime-qwen-omni',
      downloadable: false,
      deletable: false,
      requiresApiKey: true,
      baseUrl: 'wss://dashscope.aliyuncs.com/api-ws/v1/realtime',
      modelId: 'qwen3-omni-flash-realtime',
      provider: 'qwen-omni',
      voice: 'Cherry',
      voices: ['Cherry', 'Chelsie', 'Ethan', 'Serena'],
      models: ['qwen3-omni-flash-realtime', 'qwen-omni-turbo-realtime', 'qwen2.5-omni-7b'],
      dialect: 'openai-realtime',
      sampleRateIn: 16000,
      sampleRateOut: 24000
    },
    {
      id: 'realtime-gemini-live',
      tab: 'cloud',
      kind: 'cloud-realtime',
      engine: 'cloud-realtime',
      name: 'Google Gemini Live',
      subtitle: 'Ultra-low-cost multimodal native audio full-duplex',
      badge: 'realtime',
      quality: 'excellent',
      sizeBytes: 0,
      status: snap.realtimeKeyStatus?.['gemini-live'] ? 'ready' : 'needs_api_key',
      active: activeId === 'realtime-gemini-live',
      downloadable: false,
      deletable: false,
      requiresApiKey: true,
      baseUrl:
        'wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent',
      modelId: 'models/gemini-2.5-flash-native-audio-preview-12-2025',
      provider: 'gemini-live',
      voice: 'Aoede',
      voices: ['Aoede', 'Puck', 'Charon', 'Kore', 'Fenrir'],
      models: [
        'gemini-3.8-live',
        'gemini-3.8-live-extended-thinking',
        'gemini-live-duplex-1',
        'gemini-live-1',
        'models/gemini-2.5-flash-native-audio-preview-12-2025'
      ],
      dialect: 'gemini-live',
      sampleRateIn: 16000,
      sampleRateOut: 24000
    },
    {
      id: 'realtime-openai',
      tab: 'cloud',
      kind: 'cloud-realtime',
      engine: 'cloud-realtime',
      name: 'OpenAI Realtime',
      subtitle: 'Flagship full-duplex speech-to-speech & desktop tool calling',
      badge: 'realtime',
      quality: 'excellent',
      sizeBytes: 0,
      status: snap.realtimeKeyStatus?.openai ? 'ready' : 'needs_api_key',
      active: activeId === 'realtime-openai',
      downloadable: false,
      deletable: false,
      requiresApiKey: true,
      baseUrl: 'wss://api.openai.com/v1/realtime',
      modelId: 'gpt-realtime-mini',
      provider: 'openai',
      voice: 'marin',
      voices: ['marin', 'alloy', 'ash', 'coral', 'verse'],
      models: [
        'gpt-realtime-2.1',
        'gpt-live-1.1',
        'gpt-realtime-2',
        'gpt-realtime-mini',
        'gpt-live-1'
      ],
      dialect: 'openai-realtime',
      sampleRateIn: 24000,
      sampleRateOut: 24000
    },
    {
      id: 'cloud-groq-whisper-v3-turbo',
      tab: 'cloud',
      kind: 'cloud-openai',
      engine: 'openai-compatible',
      name: 'Groq Whisper Large v3 Turbo',
      subtitle: 'Ultra-fast hosted Whisper Large v3 Turbo',
      badge: 'cloud',
      quality: 'excellent',
      sizeBytes: 0,
      status: snap.hasSpeechApiKey ? 'ready' : 'needs_api_key',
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
      status: snap.hasSpeechApiKey ? 'ready' : 'needs_api_key',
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
      subtitle: 'Standard OpenAI hosted Whisper API',
      badge: 'cloud',
      quality: 'good',
      sizeBytes: 0,
      status: snap.hasSpeechApiKey ? 'ready' : 'needs_api_key',
      active: activeId === 'cloud-openai-whisper-1',
      downloadable: false,
      deletable: false,
      requiresApiKey: true,
      baseUrl: 'https://api.openai.com/v1',
      modelId: 'whisper-1'
    }
  ]
}

function shortProviderName(provider: PlannerProvider): string {
  switch (provider) {
    case 'antigravity-cli':
      return 'Antigravity'
    case 'claude-cli':
      return 'Claude'
    case 'codex-cli':
      return 'Codex'
    case 'gemini-cli':
      return 'Gemini'
    case 'openai-compatible':
      return 'OpenAI API'
    default:
      return 'Orca'
  }
}

function homeStatusDotTone(snap: SkyGlideStateSnapshot): 'success' | 'warning' | 'danger' | 'neutral' {
  if (
    snap.daemonState === 'error' ||
    snap.daemonState === 'binary_missing' ||
    snap.bootstrapState.status === 'error'
  ) {
    return 'danger'
  }
  if (snap.daemonState === 'running') {
    return snap.permissions.accessibilityTrusted ? 'success' : 'warning'
  }
  if (snap.daemonState === 'starting') {
    return 'warning'
  }
  return 'neutral'
}

function buildHistoryColumns(locale: SupportedLocale): TableColumn[] {
  return [
    { key: 'op', label: t(locale, 'history.col.op'), width: 'xs' },
    { key: 'status', label: t(locale, 'history.col.status'), width: 'sm' },
    { key: 'observe', label: t(locale, 'history.col.observe'), align: 'end', width: 'xs' },
    {
      key: 'firstToken',
      label: t(locale, 'history.col.firstToken'),
      align: 'end',
      width: 'xs',
      hideBelow: 'sm'
    },
    {
      key: 'firstInput',
      label: t(locale, 'history.col.firstInput'),
      align: 'end',
      width: 'xs',
      hideBelow: 'sm'
    },
    { key: 'total', label: t(locale, 'history.col.total'), align: 'end', width: 'xs' },
    { key: 'when', label: t(locale, 'history.col.when'), width: 'sm', hideBelow: 'md' }
  ]
}

function buildHistoryRows(locale: SupportedLocale, history: readonly RunRecord[]): TableRow[] {
  return history.map((run) => ({
    key: run.runId,
    cells: {
      op: `${run.op} (${executionModeLabel(locale, run.mode)})`,
      status: runStatusLabel(locale, run.status === 'ok' ? run.telemetry.completion ?? run.status : run.status),
      observe: `${run.telemetry.observeMs}ms`,
      firstToken:
        typeof run.telemetry.firstTokenMs === 'number'
          ? `${run.telemetry.firstTokenMs}ms`
          : '-',
      firstInput:
        typeof run.telemetry.firstInputMs === 'number'
          ? `${run.telemetry.firstInputMs}ms`
          : '-',
      total: `${run.telemetry.totalMs}ms`,
      when: { type: 'relative', at: run.finishedAtMs, format: 'short' }
    }
  }))
}

function voicePhaseTone(
  phase: VoiceSessionPhase
): 'success' | 'accent' | 'warning' | 'danger' | 'neutral' {
  switch (phase) {
    case 'speaking':
      return 'success'
    case 'transcribing':
      return 'warning'
    case 'thinking':
    case 'executing':
    case 'listening':
    case 'connecting':
      return 'accent'
    case 'error':
      return 'danger'
    default:
      return 'neutral'
  }
}

function voicePhaseLabel(locale: SupportedLocale, phase: VoiceSessionPhase): string {
  switch (phase) {
    case 'connecting':
      return t(locale, 'active.voicePhase.connecting')
    case 'listening':
      return t(locale, 'active.voicePhase.listening')
    case 'speaking':
      return t(locale, 'active.voicePhase.speaking')
    case 'transcribing':
      return t(locale, 'active.voicePhase.transcribing')
    case 'thinking':
      return t(locale, 'active.voicePhase.thinking')
    case 'executing':
      return t(locale, 'active.voicePhase.executing')
    case 'muted':
      return t(locale, 'active.voicePhase.muted')
    case 'error':
      return t(locale, 'active.voicePhase.error')
    default:
      return t(locale, 'active.voicePhase.listening')
  }
}

function handoffDeliveryLabel(locale: SupportedLocale, delivery: AgentHandoffDelivery): string {
  switch (delivery) {
    case 'active_chat':
      return t(locale, 'active.handoffDelivery.active_chat')
    case 'session':
      return t(locale, 'active.handoffDelivery.session')
    default:
      return t(locale, 'active.handoffDelivery.new_chat')
  }
}

function runTone(status: string): 'success' | 'accent' | 'warning' | 'danger' | 'neutral' {
  switch (status) {
    case 'ok':
      return 'success'
    case 'preview':
      return 'accent'
    case 'aborted':
    case 'stopped':
    case 'blocked':
      return 'warning'
    case 'error':
    case 'failed':
      return 'danger'
    default:
      return 'neutral'
  }
}

export default function SkyGlidePanel() {
  const snap = read(stateAtom)
  const loading = read(loadingAtom)
  const busy = read(busyAtom)
  const feedback = read(feedbackAtom)
  const view = asPanelView(read(viewAtom))
  const localePref = asLocalePreference(read(localePrefAtom))
  const providerDraft = read(providerDraftAtom)
  const baseUrlDraft = read(baseUrlDraftAtom)
  const modelDraft = read(modelDraftAtom)
  const apiKeyDraft = read(apiKeyDraftAtom)
  const quickRunDraft = read(quickRunDraftAtom)
  const speechBaseUrlDraft = read(speechBaseUrlDraftAtom)
  const speechModelDraft = read(speechModelDraftAtom)
  const speechApiKeyDraft = read(speechApiKeyDraftAtom)
  const voiceHubTab = read(voiceHubTabAtom)
  const settingsTab = asSettingsTab(read(settingsTabAtom))
  const selectedRealtimeProviderDraft = read(selectedRealtimeProviderAtom)
  const cloudKeyPresetId = read(cloudKeyPresetIdAtom)
  const cloudPresetKeyDraft = read(cloudPresetKeyDraftAtom)
  const voiceScanning = read(voiceScanningAtom)
  const realtimeKeyDrafts = read(realtimeKeyDraftsAtom)
  const realtimeVoiceDrafts = read(realtimeVoiceDraftsAtom)
  const realtimeModelDrafts = read(realtimeModelDraftsAtom)
  const realtimeEndpointDrafts = read(realtimeEndpointDraftsAtom)

  const locale = resolveLocale(localePref, env.locale, snap.hostLocale)
  const tr = (key: MessageKey, vars?: Record<string, string | number>) => t(locale, key, vars)

  if (loading) {
    return (
      <Stack gap="md">
        <Heading level={2}>SkyGlide</Heading>
        <Spinner label={tr('loading.connecting')} />
      </Stack>
    )
  }

  const activeVoiceLabel =
    snap.voicePresets?.activeVoiceLabel ??
    snap.config.activeVoiceLabel ??
    'Apple SpeechAnalyzer'
  const readinessSummary = tr('home.readySummary', {
    voice: activeVoiceLabel,
    provider: shortProviderName(snap.config.resolvedPlannerProvider)
  })
  const dotTone = homeStatusDotTone(snap)
  const isBootstrapping =
    snap.bootstrapState.status === 'downloading' ||
    snap.bootstrapState.status === 'verifying' ||
    snap.bootstrapState.status === 'extracting'

  // ---------------------------------------------------------------------------
  // VIEW 1: ENTRY / HOME VIEW (OpenAI Skydive-Inspired Minimalist Canvas)
  // ---------------------------------------------------------------------------
  if (view === 'home') {
    const needsAccessibility =
      snap.daemonState === 'running' && !snap.permissions.accessibilityTrusted
    const hasEngineError =
      snap.bootstrapState.status === 'error' ||
      snap.daemonState === 'error' ||
      snap.daemonState === 'binary_missing' ||
      Boolean(snap.lastError)

    return (
      <Stack gap="lg">
        {/* Minimal Top Header: Wordmark + Status Dot + Single Settings Icon */}
        <Row justify="between" align="center" gap="xs">
          <Row gap="xs" align="center">
            <Heading level={2}>SkyGlide</Heading>
            <Box width={8} height={8} radius="full" background={dotTone} />
          </Row>
          <IconButton
            icon="settings"
            label={tr('nav.settings')}
            variant="ghost"
            size="sm"
            onPress={() => openSettings('home')}
          />
        </Row>

        {/* Contextual Setup / Bootstrap Alert (only shown when action is needed) */}
        {isBootstrapping && (
          <Callout
            tone="accent"
            title={tr(
              snap.bootstrapState.status === 'downloading'
                ? 'bootstrap.title.downloading'
                : snap.bootstrapState.status === 'verifying'
                  ? 'bootstrap.title.verifying'
                  : 'bootstrap.title.extracting',
              { version: snap.bootstrapState.expectedVersion }
            )}
            icon="download"
          >
            <Stack gap="xs">
              {bootstrapStageLabel(locale, snap.bootstrapState.stage) && (
                <Text size="xs">{bootstrapStageLabel(locale, snap.bootstrapState.stage)}</Text>
              )}
              <Progress
                label={tr('bootstrap.progressLabel')}
                labelHidden
                value={snap.bootstrapState.percent}
              />
            </Stack>
          </Callout>
        )}

        {hasEngineError && !isBootstrapping && (
          <Callout
            tone="danger"
            title={
              snap.bootstrapState.status === 'error'
                ? tr('bootstrap.title.error')
                : tr('callout.daemonNotice')
            }
            icon="warning"
          >
            <Stack gap="xs">
              {(snap.bootstrapState.error || snap.lastError) && (
                <Text size="xs">{snap.bootstrapState.error ?? snap.lastError}</Text>
              )}
              <Row gap="xs" wrap>
                <Button
                  tone="accent"
                  variant="solid"
                  size="xs"
                  icon={snap.bootstrapState.status === 'error' ? 'download' : 'refresh'}
                  disabled={busy}
                  onPress={
                    snap.bootstrapState.status === 'error' ? handleRetryBootstrap : handleRestart
                  }
                >
                  {snap.bootstrapState.status === 'error'
                    ? tr('bootstrap.retryButton')
                    : tr('home.retryButton')}
                </Button>
                <Button
                  variant="outline"
                  size="xs"
                  icon="settings"
                  onPress={() => openSettings('home')}
                >
                  {tr('home.openSettingsButton')}
                </Button>
              </Row>
            </Stack>
          </Callout>
        )}

        {needsAccessibility && !hasEngineError && !isBootstrapping && (
          <Callout tone="warning" title={tr('callout.accessibilityTitle')} icon="warning">
            <Stack gap="xs">
              <Text size="xs">{tr('callout.accessibilityBody')}</Text>
              <Row gap="xs">
                <Button
                  variant="outline"
                  size="xs"
                  icon="settings"
                  onPress={() => openSettings('home')}
                >
                  {tr('home.openSettingsButton')}
                </Button>
              </Row>
            </Stack>
          </Callout>
        )}

        {/* Centerpiece Skydive Aurora Hero Surface */}
        <Box
          border="accent"
          background="card"
          radius="lg"
          padding="lg"
          align="center"
          gap="md"
        >
          <Image src="assets/hero-emblem.png" alt="" size="sm" fit="contain" />
          <Stack gap="xs" align="center">
            <Heading level={2}>{tr('home.heroTitle')}</Heading>
            <Text size="sm" muted>
              {tr('home.heroSubtitle')}
            </Text>
          </Stack>
          <Stack gap="xs" align="center">
            <Button
              tone="accent"
              variant="solid"
              size="md"
              icon="zap"
              disabled={busy}
              onPress={() => void handleEnterSkyGlideMode(locale)}
            >
              {tr('home.enterButton')}
            </Button>
            <Text size="xs" muted>
              {tr('home.voiceFirstHint')}
            </Text>
          </Stack>
        </Box>

        {/* Subtle Readiness & Dual-Track Caption (taps through to Settings) */}
        <Row justify="center" align="center" gap="xs" wrap>
          <Badge tone={snap.daemonState === 'running' ? 'success' : 'neutral'}>
            {tr('home.dualTrackBadge')}
          </Badge>
          <Button variant="ghost" size="xs" onPress={() => openSettings('home')}>
            {readinessSummary}
          </Button>
        </Row>
      </Stack>
    )
  }

  // ---------------------------------------------------------------------------
  // VIEW 2: ACTIVE SKYGLIDE MODE (Voice 🎙️ + Text ⌨️ Dual-Mode Control)
  // ---------------------------------------------------------------------------
  if (view === 'active') {
    const recentRuns = snap.history.slice(0, 4)
    const voiceSession = snap.voiceSession ?? null
    const voiceOpen = Boolean(voiceSession?.open)
    const voicePhase: VoiceSessionPhase = voiceSession?.phase ?? 'closed'
    const liveVoiceSubtitle =
      voiceSession?.partialText?.trim() ||
      voiceSession?.finalText?.trim() ||
      tr('active.voiceWaitingSubtitle')
    const lastHandoff = snap.lastHandoff ?? null
    const windowGlow = snap.activeWindowGlow ?? null
    const hasActivity =
      voiceOpen ||
      Boolean(windowGlow) ||
      Boolean(lastHandoff) ||
      Boolean(snap.activeRun) ||
      snap.liveSteps.length > 0 ||
      recentRuns.length > 0
    const pending = snap.pendingApproval

    return (
      <Stack gap="md">
        {/* Minimal Active Top Bar */}
        <Row justify="between" align="center" gap="xs">
          <Row gap="xs" align="center">
            <Box
              width={8}
              height={8}
              radius="full"
              background={snap.activeRun ? 'accent' : dotTone}
            />
            <Text size="sm" weight="semibold">
              {snap.activeRun ? tr('active.runningLabel') : tr('active.modeLabel')}
            </Text>
            <Badge tone={snap.config.defaultMode === 'drive' ? 'warning' : 'accent'}>
              {executionModeLabel(locale, snap.config.defaultMode)}
            </Badge>
          </Row>
          <Row gap="xs" align="center">
            {snap.activeRun ? (
              <Button
                tone="danger"
                variant="solid"
                size="xs"
                icon="stop"
                disabled={busy}
                onPress={handleEmergencyStop}
              >
                {tr('active.stopButton')}
              </Button>
            ) : (
              <>
                <Button variant="ghost" size="xs" onPress={() => void handleExitSkyGlideMode(locale)}>
                  {tr('nav.exit')}
                </Button>
                <IconButton
                  icon="settings"
                  label={tr('nav.settings')}
                  variant="ghost"
                  size="xs"
                  onPress={() => openSettings('active')}
                />
              </>
            )}
          </Row>
        </Row>

        {/* Inline Frosted Amber Risk Approval Card */}
        {pending && (
          <Box border="warning" background="warning" radius="lg" padding="md" gap="sm">
            <Row justify="between" align="center" gap="xs">
              <Text size="sm" weight="semibold" tone="warning">
                {tr('approval.title')}
              </Text>
              <Badge tone="warning">{`${Math.max(1, Math.round(pending.timeoutMs / 1000))}s`}</Badge>
            </Row>
            <KeyValue
              items={[
                {
                  label: tr('approval.appLabel'),
                  value: pending.windowTitle
                    ? `${pending.app} — ${pending.windowTitle}`
                    : pending.app
                },
                {
                  label: tr('approval.actionLabel'),
                  value: pending.action,
                  code: true,
                  tone: 'warning'
                },
                {
                  label: tr('approval.reasonLabel'),
                  value: pending.reason
                }
              ]}
            />
            <Row gap="xs" wrap>
              <Button
                tone="accent"
                variant="solid"
                size="sm"
                icon="check"
                disabled={busy}
                onPress={() => void handleRespondApproval(pending.approvalId, 'allow')}
              >
                {tr('approval.allowOnceButton')}
              </Button>
              <Button
                tone="danger"
                variant="outline"
                size="sm"
                icon="stop"
                disabled={busy}
                onPress={() => void handleRespondApproval(pending.approvalId, 'deny')}
              >
                {tr('approval.denyButton')}
              </Button>
            </Row>
          </Box>
        )}

        {feedback && (
          <Callout
            tone={feedback.tone}
            title={renderFeedbackMessage(locale, feedback)}
            icon="info"
          />
        )}

        {/* Center Live Activity Stream */}
        <Box grow gap="sm">
          {!hasActivity ? (
            <Box border background="card" radius="lg" padding="md" gap="md">
              <EmptyState
                title={tr('active.idleTitle')}
                description={tr('active.idleSubtitle')}
                icon="zap"
              />
              <Row gap="xs" justify="center" wrap>
                <Button
                  variant="outline"
                  size="xs"
                  disabled={busy}
                  onPress={() => void handleDispatchInstruction(tr('active.suggestion1'))}
                >
                  {tr('active.suggestion1')}
                </Button>
                <Button
                  variant="outline"
                  size="xs"
                  disabled={busy}
                  onPress={() => void handleDispatchInstruction(tr('active.suggestion2'))}
                >
                  {tr('active.suggestion2')}
                </Button>
              </Row>
            </Box>
          ) : (
            <Stack gap="sm">
              {voiceOpen && voiceSession && (
                <Box
                  border={voicePhase === 'muted' ? 'warning' : 'accent'}
                  background="card"
                  radius="lg"
                  padding="sm"
                  gap="xs"
                >
                  <Row justify="between" align="center" gap="xs">
                    <Row gap="xs" align="center">
                      <Image src="assets/voice-orb-active.png" alt="" size="xs" fit="contain" />
                      <Text size="sm" weight="semibold">
                        {`🎙️ ${tr('active.voiceCardTitle')}`}
                      </Text>
                    </Row>
                    <Row gap="xs" align="center">
                      {voiceSession.bargeInCount > 0 && (
                        <Badge tone="warning">
                          {tr('active.voiceBargeInBadge', { count: voiceSession.bargeInCount })}
                        </Badge>
                      )}
                      <Badge tone={voicePhaseTone(voicePhase)}>
                        {voicePhaseLabel(locale, voicePhase)}
                      </Badge>
                    </Row>
                  </Row>
                  <Text size="sm" weight="medium">
                    {liveVoiceSubtitle}
                  </Text>
                  <Text size="xs" muted truncate>
                    {voiceSession.presetLabel || activeVoiceLabel}
                  </Text>
                </Box>
              )}

              {windowGlow && (
                <Box
                  border={windowGlow.state === 'approval' ? 'warning' : 'accent'}
                  background="card"
                  radius="md"
                  padding="sm"
                  gap="xs"
                >
                  <Row justify="between" align="center" gap="xs">
                    <Row gap="xs" align="center">
                      <Box
                        width={8}
                        height={8}
                        radius="full"
                        background={windowGlow.state === 'approval' ? 'warning' : 'accent'}
                      />
                      <Text size="xs" weight="semibold">
                        {`${tr('active.windowGlowLabel')} · ${windowGlow.app}`}
                      </Text>
                    </Row>
                    <Badge tone={windowGlow.state === 'approval' ? 'warning' : 'accent'}>
                      {windowGlow.state === 'approval'
                        ? tr('active.windowGlowState.approval')
                        : windowGlow.state === 'observing'
                          ? tr('active.windowGlowState.observing')
                          : tr('active.windowGlowState.acting')}
                    </Badge>
                  </Row>
                  {windowGlow.windowTitle && (
                    <Text size="xs" muted truncate>
                      {windowGlow.windowTitle}
                    </Text>
                  )}
                </Box>
              )}

              {lastHandoff && (
                <Box border="accent" background="card" radius="lg" padding="sm" gap="xs">
                  <Row justify="between" align="center" gap="xs">
                    <Text size="sm" weight="semibold" truncate>
                      {`↗ ${tr('active.handoffTitle')}`}
                    </Text>
                    <Row gap="xs" align="center">
                      <Badge tone="accent">
                        {handoffDeliveryLabel(locale, lastHandoff.delivery)}
                      </Badge>
                      {lastHandoff.screenshotAttached && (
                        <Badge tone="success">{tr('active.handoffScreenshotBadge')}</Badge>
                      )}
                      {lastHandoff.ocrAttached && (
                        <Badge tone="neutral">{tr('active.handoffOcrBadge')}</Badge>
                      )}
                    </Row>
                  </Row>
                  <Text size="sm" weight="medium" truncate>
                    {lastHandoff.promptPreview}
                  </Text>
                  <Row justify="between" align="center" gap="xs">
                    <Text size="xs" muted truncate>
                      {tr('active.handoffMeta', {
                        agent: lastHandoff.agent,
                        target:
                          lastHandoff.chatTitle || lastHandoff.workspace || lastHandoff.agent
                      })}
                    </Text>
                    <Text size="xs" muted>
                      <RelativeTime at={lastHandoff.handedOffAtMs} format="short" />
                    </Text>
                  </Row>
                </Box>
              )}

              {snap.activeRun && (
                <Box border="accent" background="card" radius="lg" padding="sm" gap="xs">
                  <Row justify="between" align="center" gap="xs">
                    <Box grow>
                      <Text size="sm" weight="medium" truncate>
                        {`⌨️ ${snap.activeRun.goal || snap.activeRun.op}`}
                      </Text>
                    </Box>
                    <Badge tone="accent">{tr('live.runningBadge')}</Badge>
                  </Row>
                  <Text size="xs" muted>
                    {tr('live.startedPrefix')}{' '}
                    <RelativeTime at={snap.activeRun.startedAtMs} format="short" />
                  </Text>
                  {snap.liveSteps.length > 0 && (
                    <List label={tr('live.stepsListLabel')}>
                      {snap.liveSteps.slice(-6).map((step, i) => (
                        <ListItem
                          key={`active-${step.index}-${i}`}
                          title={`${step.verb} ${step.target}`.trim()}
                          description={runStatusLabel(locale, step.status)}
                          icon={
                            step.status === 'ok'
                              ? 'check'
                              : step.status === 'preview'
                                ? 'info'
                                : 'warning'
                          }
                        />
                      ))}
                    </List>
                  )}
                </Box>
              )}

              {!snap.activeRun && snap.liveSteps.length > 0 && recentRuns.length === 0 && (
                <Box border background="card" radius="lg" padding="sm" gap="xs">
                  <List label={tr('live.stepsListLabel')}>
                    {snap.liveSteps.slice(-6).map((step, i) => (
                      <ListItem
                        key={`live-${step.index}-${i}`}
                        title={`${step.verb} ${step.target}`.trim()}
                        description={runStatusLabel(locale, step.status)}
                        icon={
                          step.status === 'ok'
                            ? 'check'
                            : step.status === 'preview'
                              ? 'info'
                              : 'warning'
                        }
                      />
                    ))}
                  </List>
                </Box>
              )}

              {recentRuns.length > 0 && (
                <Stack gap="xs">
                  <Text size="xs" muted weight="medium">
                    {tr('active.recentActivity')}
                  </Text>
                  {recentRuns.map((run, idx) => {
                    const stepsToShow =
                      run.steps.length > 0
                        ? run.steps.slice(-4)
                        : idx === 0 && !snap.activeRun
                          ? snap.liveSteps.slice(-4)
                          : []
                    return (
                      <Box
                        key={run.runId}
                        border
                        background="card"
                        radius="md"
                        padding="sm"
                        gap="xs"
                      >
                        <Row justify="between" align="center" gap="xs">
                          <Box grow>
                            <Text size="sm" weight="medium" truncate>
                              {run.goal || run.op}
                            </Text>
                          </Box>
                          <Badge tone={runTone(run.status)}>
                            {tr('active.runDonePill', {
                              status: runStatusLabel(locale, run.status === 'ok' ? run.telemetry.completion ?? run.status : run.status),
                              totalMs: run.telemetry.totalMs
                            })}
                          </Badge>
                        </Row>
                        {stepsToShow.length > 0 && (
                          <List label={tr('live.stepsListLabel')}>
                            {stepsToShow.map((step, sIdx) => (
                              <ListItem
                                key={`${run.runId}-${step.index}-${sIdx}`}
                                title={`${step.verb} ${step.target}`.trim()}
                                description={runStatusLabel(locale, step.status)}
                                icon={
                                  step.status === 'ok'
                                    ? 'check'
                                    : step.status === 'preview'
                                      ? 'info'
                                      : 'warning'
                                }
                              />
                            ))}
                          </List>
                        )}
                      </Box>
                    )
                  })}
                </Stack>
              )}
            </Stack>
          )}
        </Box>

        {/* Bottom Unified Dual-Mode Composer Capsule (Voice 🎙️ + Text ⌨️) */}
        <Box border background="card" radius="lg" padding="sm" gap="xs">
          <Row gap="xs" align="center">
            <Box grow>
              <Input
                label={tr('active.composerLabel')}
                labelHidden
                value={quickRunDraft}
                placeholder={tr('active.composerPlaceholder')}
                disabled={busy}
                onChange={(v) => set(quickRunDraftAtom, v)}
                onSubmit={() => void handleDispatchInstruction()}
              />
            </Box>
            <Button
              variant={voiceOpen ? 'solid' : 'outline'}
              tone={voiceOpen ? (voicePhase === 'muted' ? 'warning' : 'accent') : 'neutral'}
              size="sm"
              tooltip={
                voiceOpen
                  ? tr('active.voiceLiveTooltip', { preset: activeVoiceLabel })
                  : tr('active.voiceTooltip', { preset: activeVoiceLabel })
              }
              disabled={busy}
              onPress={() => void handleOpenVoice(locale)}
            >
              {voiceOpen ? `🎙️ ${tr('active.voiceLiveButton')}` : `🎙️ ${tr('active.voiceButton')}`}
            </Button>
            {snap.activeRun ? (
              <IconButton
                icon="stop"
                label={tr('active.stopButton')}
                variant="solid"
                tone="danger"
                size="sm"
                disabled={busy}
                onPress={handleEmergencyStop}
              />
            ) : (
              <IconButton
                icon="play"
                label={tr('active.sendButton')}
                variant="solid"
                tone="accent"
                size="sm"
                disabled={busy || quickRunDraft.trim().length === 0}
                onPress={() => void handleDispatchInstruction()}
              />
            )}
          </Row>
          <Text size="xs" muted truncate>
            {tr('active.footerHint', { voice: activeVoiceLabel })}
          </Text>
        </Box>
      </Stack>
    )
  }

  // ---------------------------------------------------------------------------
  // VIEW 3: MINIMALIST SETTINGS VIEW (v1.9.1 Calm Progressive Disclosure)
  // ---------------------------------------------------------------------------
  const isByokMode = providerDraft === 'openai-compatible'
  const discoveredModels = snap.config.availableModels ?? []
  const languageOptions = getLanguageOptions(locale)
  const providerOptions = PROVIDER_VALUES.map((value) => ({
    value,
    label: providerLabel(locale, value)
  }))
  const modelSelectOptions = [
    {
      value: AUTO_MODEL_OPTION,
      label: tr('planner.autoModelOption', { model: 'gemini-4-hydrogen-low' })
    },
    ...discoveredModels.map((m) => ({ value: m, label: m }))
  ]
  const selectedDropdownModel = discoveredModels.includes(modelDraft)
    ? modelDraft
    : AUTO_MODEL_OPTION

  const allVoicePresets = snap.voicePresets?.presets ?? fallbackPresetsList(snap)
  const rawRealtimePresets = allVoicePresets.filter(
    (p) => p.tab === 'cloud' && p.kind === 'cloud-realtime'
  )
  const realtimeVoicePresets =
    rawRealtimePresets.length > 0
      ? rawRealtimePresets
      : fallbackPresetsList(snap).filter((p) => p.kind === 'cloud-realtime')
  const realtimeByProvider = new Map<RealtimeProviderId, VoicePresetItem>()
  for (const preset of realtimeVoicePresets) {
    const pid: RealtimeProviderId =
      preset.provider ??
      (preset.id === 'realtime-gemini-live'
        ? 'gemini-live'
        : preset.id === 'realtime-openai'
          ? 'openai'
          : 'qwen-omni')
    realtimeByProvider.set(pid, preset)
  }

  const defaultProviderId: RealtimeProviderId =
    snap.config.realtimeProvider && realtimeByProvider.has(snap.config.realtimeProvider)
      ? snap.config.realtimeProvider
      : 'openai'
  const focusedProviderId: RealtimeProviderId =
    selectedRealtimeProviderDraft && realtimeByProvider.has(selectedRealtimeProviderDraft)
      ? selectedRealtimeProviderDraft
      : defaultProviderId
  const focusedPreset =
    realtimeByProvider.get(focusedProviderId) ?? realtimeVoicePresets[0]!
  const focusedMeta = realtimeProviderMeta(locale, focusedProviderId)
  const focusedOfficialUrl = REALTIME_OFFICIAL_URLS[focusedProviderId]
  const focusedHasStoredKey =
    Boolean(snap.realtimeKeyStatus?.[focusedProviderId]) || focusedPreset.status === 'ready'
  const focusedKeyDraft = realtimeKeyDrafts[focusedProviderId] ?? ''
  const focusedVoiceDraft = realtimeVoiceDrafts[focusedProviderId] ?? focusedPreset.voice ?? ''
  const focusedModelDraft = realtimeModelDrafts[focusedProviderId] ?? focusedPreset.modelId ?? ''
  const focusedEndpointDraft =
    realtimeEndpointDrafts[focusedProviderId] ?? focusedPreset.baseUrl ?? focusedOfficialUrl
  const focusedVoiceChoices = (focusedPreset.voices ?? [focusedVoiceDraft]).filter(
    (v) => v.length > 0
  )
  const focusedModelChips = getRealtimeModelChips(focusedProviderId, focusedPreset.models)
  const focusedIsCustomUrl = focusedEndpointDraft.trim() !== focusedOfficialUrl
  const focusedHostLabel =
    shortEndpointHost(focusedEndpointDraft, focusedOfficialUrl) ??
    tr('voice.realtime.officialHost')
  const focusedIsActive = focusedPreset.active
  const focusedCanReach = focusedHasStoredKey || isLoopbackRealtimeUrl(focusedEndpointDraft)
  const focusedIsDirty =
    focusedKeyDraft.trim().length > 0 ||
    focusedModelDraft.trim() !== (focusedPreset.modelId ?? '').trim() ||
    focusedEndpointDraft.trim() !== (focusedPreset.baseUrl ?? focusedOfficialUrl).trim() ||
    focusedVoiceDraft.trim() !== (focusedPreset.voice ?? '').trim()
  const focusedCanSaveEnable = focusedCanReach || focusedKeyDraft.trim().length > 0
  const focusedStatusTone: 'success' | 'neutral' | 'warning' = focusedIsActive
    ? 'success'
    : focusedCanReach
      ? 'neutral'
      : 'warning'
  const focusedStatusText = focusedIsActive
    ? tr('voice.realtime.status.active')
    : focusedCanReach
      ? tr('voice.realtime.status.ready')
      : tr('voice.realtime.status.notConfigured')
  const focusedActionLabel = focusedIsActive
    ? focusedIsDirty
      ? tr('voice.realtime.saveUpdateButton')
      : tr('voice.realtime.activeButton')
    : focusedCanReach && focusedKeyDraft.trim().length === 0
      ? tr('voice.realtime.switchEnableButton')
      : tr('voice.realtime.saveEnableButton')
  const focusedActionDisabled =
    busy || (focusedIsActive ? !focusedIsDirty : !focusedCanSaveEnable)
  const focusedAdvancedTitle = focusedHostLabel
    ? tr('voice.realtime.advancedSummary', {
        host: focusedHostLabel,
        voice: focusedVoiceDraft || '—'
      })
    : tr('voice.realtime.advancedSummaryDefault', {
        voice: focusedVoiceDraft || '—'
      })

  const visibleVoicePresets = allVoicePresets.filter(
    (p) => p.tab === voiceHubTab && p.id !== 'cloud-custom' && p.kind !== 'cloud-realtime'
  )
  const realtimeAudioOutputEnabled =
    typeof snap.config.realtimeAudioOutput === 'boolean' ? snap.config.realtimeAudioOutput : true
  const currentSpeechLanguage: SpeechLanguage =
    snap.voicePresets?.speechLanguage ?? snap.config.speechLanguage ?? 'auto'
  const speechLanguageOptions = getSpeechLanguageOptions(locale)
  const skill: SkillStatus | null = snap.skillStatus ?? null
  const missingCorePermission =
    !snap.permissions.accessibilityTrusted || !snap.permissions.screenRecordingGranted

  const renderPresetList = (items: VoicePresetItem[]) => (
    <Stack gap="xs">
      {items.map((preset) => {
        const isDownloading = preset.status === 'downloading'
        const needsKey = preset.status === 'needs_api_key'
        const showingKeyInput = cloudKeyPresetId === preset.id
        const pct = preset.downloadPercent ?? 0
        const sizeText = formatPresetSize(locale, preset.sizeBytes)

        return (
          <Box
            key={preset.id}
            border={preset.active ? 'success' : true}
            background="card"
            radius="md"
            padding="sm"
            gap="xs"
          >
            <Row justify="between" align="center" gap="xs">
              <Box grow>
                <Row gap="xs" align="center" wrap>
                  <Text size="sm" weight="semibold" truncate>
                    {preset.name}
                  </Text>
                  {preset.active && (
                    <Badge tone="success">{tr('voice.hub.action.active')}</Badge>
                  )}
                </Row>
                <Text size="xs" muted truncate>
                  {localizedPresetSubtitle(locale, preset)}
                </Text>
              </Box>
              <Box direction="row" gap="xs" align="center" shrink={false}>
                {preset.sizeBytes > 0 && (
                  <Text size="xs" muted>
                    {sizeText}
                  </Text>
                )}
                {isDownloading ? (
                  <>
                    <Text size="xs" weight="medium">
                      {`${pct}%`}
                    </Text>
                    <Button
                      size="xs"
                      variant="ghost"
                      tone="warning"
                      disabled={busy}
                      onPress={() => void handleCancelVoiceDownload(preset.id)}
                    >
                      {tr('voice.hub.action.cancel')}
                    </Button>
                  </>
                ) : preset.active ? (
                  preset.deletable && (
                    <IconButton
                      icon="delete"
                      label={tr('voice.hub.action.delete')}
                      size="xs"
                      variant="ghost"
                      tone="danger"
                      disabled={busy}
                      onPress={() => void handleDeleteVoicePreset(preset.id)}
                    />
                  )
                ) : preset.status === 'ready' ? (
                  <>
                    <Button
                      size="xs"
                      variant="ghost"
                      tone="accent"
                      disabled={busy}
                      onPress={() => void handleActivateVoicePreset(preset)}
                    >
                      {tr('voice.hub.action.enable')}
                    </Button>
                    {preset.deletable && (
                      <IconButton
                        icon="delete"
                        label={tr('voice.hub.action.delete')}
                        size="xs"
                        variant="ghost"
                        tone="danger"
                        disabled={busy}
                        onPress={() => void handleDeleteVoicePreset(preset.id)}
                      />
                    )}
                  </>
                ) : needsKey ? (
                  <Button
                    size="xs"
                    variant="ghost"
                    tone="accent"
                    disabled={busy}
                    onPress={() => {
                      set(cloudKeyPresetIdAtom, showingKeyInput ? null : preset.id)
                      set(cloudPresetKeyDraftAtom, '')
                    }}
                  >
                    {tr('voice.hub.action.configureKey')}
                  </Button>
                ) : (
                  <Button
                    size="xs"
                    variant="solid"
                    tone="accent"
                    icon="download"
                    disabled={busy}
                    onPress={() => void handleDownloadVoicePreset(preset)}
                  >
                    {tr('voice.hub.action.download')}
                  </Button>
                )}
              </Box>
            </Row>

            {isDownloading && (
              <Progress label={tr('voice.hub.progressLabel')} labelHidden value={pct} />
            )}

            {showingKeyInput && (
              <Row gap="xs" align="center">
                <Box grow>
                  <Input
                    label={`${preset.name} API Key`}
                    labelHidden
                    type="password"
                    value={cloudPresetKeyDraft}
                    placeholder={tr('voice.realtime.apiKeyPlaceholderEmptyShort')}
                    onChange={(v) => set(cloudPresetKeyDraftAtom, v)}
                  />
                </Box>
                <Button
                  size="xs"
                  variant="ghost"
                  onPress={() => {
                    set(cloudKeyPresetIdAtom, null)
                    set(cloudPresetKeyDraftAtom, '')
                  }}
                >
                  {tr('voice.hub.action.cancel')}
                </Button>
                <Button
                  size="xs"
                  variant="solid"
                  tone="accent"
                  disabled={busy || cloudPresetKeyDraft.trim().length === 0}
                  onPress={() => void handleActivateVoicePreset(preset, cloudPresetKeyDraft)}
                >
                  {tr('voice.hub.action.saveEnable')}
                </Button>
              </Row>
            )}

            {preset.error && (
              <Text size="xs" tone="danger">
                {preset.error}
              </Text>
            )}
          </Box>
        )
      })}
    </Stack>
  )

  return (
    <Stack gap="sm">
      {/* Minimal Single-Row Header */}
      <Row justify="between" align="center" gap="xs">
        <Row gap="xs" align="center">
          <Button variant="ghost" size="sm" onPress={handleBackFromSettings}>
            {tr('nav.back')}
          </Button>
          <Heading level={2}>{tr('settings.title')}</Heading>
        </Row>
        <Box width={116} shrink={false}>
          <Select
            key="language-select"
            label={tr('language.label')}
            labelHidden
            value={localePref}
            options={languageOptions}
            onChange={handleLocaleChange}
          />
        </Box>
      </Row>

      {feedback && (
        <Callout
          tone={feedback.tone}
          title={renderFeedbackMessage(locale, feedback)}
          icon="info"
        />
      )}

      {/* 3 Calm Top Tabs */}
      <Tabs
        label={tr('settings.title')}
        value={settingsTab}
        onChange={(next) => set(settingsTabAtom, asSettingsTab(next))}
      >
        {/* TAB 1: VOICE */}
        <Tab value="voice" label={tr('settings.tab.voice')}>
          <Stack gap="sm">
            {/* Compact Cloud / Local Segmented Switch */}
            <Row justify="between" align="center" gap="xs">
              <Box direction="row" gap="xs" padding="xs" background="muted" radius="md">
                <Button
                  size="xs"
                  variant={voiceHubTab === 'cloud' ? 'solid' : 'ghost'}
                  tone={voiceHubTab === 'cloud' ? 'accent' : 'neutral'}
                  onPress={() => set(voiceHubTabAtom, 'cloud')}
                >
                  {tr('voice.hub.tabCloudShort')}
                </Button>
                <Button
                  size="xs"
                  variant={voiceHubTab === 'local' ? 'solid' : 'ghost'}
                  tone={voiceHubTab === 'local' ? 'accent' : 'neutral'}
                  onPress={() => set(voiceHubTabAtom, 'local')}
                >
                  {tr('voice.hub.tabLocalShort')}
                </Button>
              </Box>
              {voiceHubTab === 'local' && (
                <IconButton
                  icon="refresh"
                  label={tr('voice.hub.scanButton')}
                  size="xs"
                  variant="ghost"
                  disabled={busy || voiceScanning}
                  onPress={handleScanVoicePresets}
                />
              )}
            </Row>

            {voiceHubTab === 'cloud' ? (
              <Stack gap="sm">
                {/* Sleek Single-Row AI Voice Reply Toggle (no bulky wrapper box) */}
                <Switch
                  label={tr('voice.realtime.audioOutputSwitch')}
                  checked={realtimeAudioOutputEnabled}
                  disabled={busy}
                  onChange={(checked) => void handleToggleRealtimeAudioOutput(checked)}
                />

                {/* 3-Provider Compact Switcher Bar */}
                <Box direction="row" gap="xs" padding="xs" background="muted" radius="md">
                  {REALTIME_PROVIDER_ORDER.map((pid) => {
                    const pItem = realtimeByProvider.get(pid)
                    const isSelected = focusedProviderId === pid
                    const isRunningProvider = Boolean(pItem?.active)
                    const hasKey =
                      Boolean(snap.realtimeKeyStatus?.[pid]) ||
                      pItem?.status === 'ready' ||
                      isLoopbackRealtimeUrl(
                        realtimeEndpointDrafts[pid] ?? pItem?.baseUrl ?? REALTIME_OFFICIAL_URLS[pid]
                      )
                    const shortLabel = shortRealtimeProviderLabel(pid)
                    const pillLabel = isRunningProvider
                      ? `● ${shortLabel}`
                      : hasKey
                        ? `◦ ${shortLabel}`
                        : shortLabel
                    const pillTooltip = isRunningProvider
                      ? tr('voice.realtime.status.active')
                      : hasKey
                        ? tr('voice.realtime.status.ready')
                        : tr('voice.realtime.status.notConfigured')

                    return (
                      <Box key={`rt-tab-${pid}`} grow align="stretch">
                        <Button
                          size="xs"
                          variant={isSelected ? 'solid' : 'ghost'}
                          tone="neutral"
                          tooltip={pillTooltip}
                          onPress={() => set(selectedRealtimeProviderAtom, pid)}
                        >
                          {pillLabel}
                        </Button>
                      </Box>
                    )
                  })}
                </Box>

                {/* ONE Focused Provider Card */}
                <Box
                  border={focusedIsActive ? 'success' : true}
                  background="card"
                  radius="md"
                  padding="md"
                  gap="sm"
                >
                  {/* Calm Header Row (NO loud promo badges, NO redundant subtitle) */}
                  <Row justify="between" align="center" gap="xs">
                    <Text size="sm" weight="semibold" truncate>
                      {focusedMeta.name}
                    </Text>
                    <Badge tone={focusedStatusTone}>{focusedStatusText}</Badge>
                  </Row>

                  {/* Primary: Latest Live / Realtime Model Quick-Select Chips + Custom Input */}
                  <Stack gap="xs">
                    <Row gap="xs" wrap>
                      {focusedModelChips.map((chip) => {
                        const selected = focusedModelDraft.trim() === chip.id
                        return (
                          <Button
                            key={`${focusedProviderId}-model-${chip.id}`}
                            size="xs"
                            variant={selected ? 'solid' : 'ghost'}
                            tone={selected ? 'accent' : 'neutral'}
                            tooltip={chip.id}
                            disabled={busy}
                            onPress={() =>
                              void handleQuickSelectRealtimeModel(
                                focusedProviderId,
                                chip.id,
                                focusedIsActive,
                                focusedHasStoredKey,
                                focusedEndpointDraft
                              )
                            }
                          >
                            {chip.label}
                          </Button>
                        )
                      })}
                    </Row>
                    <Input
                      label={`${focusedMeta.name} ${tr('voice.realtime.modelLabel')}`}
                      labelHidden
                      value={focusedModelDraft}
                      placeholder={tr('voice.realtime.modelPlaceholder')}
                      onChange={(v) =>
                        update(realtimeModelDraftsAtom, (prev) => ({
                          ...prev,
                          [focusedProviderId]: v
                        }))
                      }
                    />
                  </Stack>

                  {/* Compact Horizontal API Key Row */}
                  <Row gap="xs" align="center">
                    <Box grow>
                      <Input
                        label={`${focusedMeta.name} ${tr('voice.realtime.apiKeyLabel')}`}
                        labelHidden
                        type="password"
                        value={focusedKeyDraft}
                        placeholder={
                          focusedHasStoredKey
                            ? tr('voice.realtime.apiKeyPlaceholderStoredShort')
                            : tr('voice.realtime.apiKeyPlaceholderEmptyShort')
                        }
                        onChange={(v) =>
                          update(realtimeKeyDraftsAtom, (prev) => ({
                            ...prev,
                            [focusedProviderId]: v
                          }))
                        }
                      />
                    </Box>
                    <Button
                      size="xs"
                      variant={focusedIsActive && !focusedIsDirty ? 'ghost' : 'solid'}
                      tone={focusedIsActive && !focusedIsDirty ? 'success' : 'accent'}
                      disabled={focusedActionDisabled}
                      onPress={() =>
                        void handleSaveRealtimeProvider(focusedProviderId, focusedMeta.name)
                      }
                    >
                      {focusedActionLabel}
                    </Button>
                    {focusedHasStoredKey && (
                      <IconButton
                        icon="delete"
                        label={tr('voice.realtime.clearKeyButton')}
                        size="xs"
                        variant="ghost"
                        tone="danger"
                        disabled={busy}
                        onPress={() =>
                          void handleClearRealtimeKey(focusedProviderId, focusedMeta.name)
                        }
                      />
                    )}
                  </Row>

                  {/* Collapsed Advanced Disclosure (Base URL + Reset + Voice) */}
                  <Collapsible title={focusedAdvancedTitle} defaultOpen={false}>
                    <Stack gap="sm">
                      <Row gap="xs" align="center">
                        <Box grow>
                          <Input
                            label={`${focusedMeta.name} ${tr('voice.realtime.baseUrlLabel')}`}
                            labelHidden
                            value={focusedEndpointDraft}
                            placeholder={focusedOfficialUrl}
                            onChange={(v) =>
                              update(realtimeEndpointDraftsAtom, (prev) => ({
                                ...prev,
                                [focusedProviderId]: v
                              }))
                            }
                          />
                        </Box>
                        <Button
                          size="xs"
                          variant="ghost"
                          disabled={busy || !focusedIsCustomUrl}
                          onPress={() =>
                            update(realtimeEndpointDraftsAtom, (prev) => ({
                              ...prev,
                              [focusedProviderId]: focusedOfficialUrl
                            }))
                          }
                        >
                          {tr('voice.realtime.resetUrlButton')}
                        </Button>
                      </Row>
                      <Select
                        label={tr('voice.realtime.voiceLabel')}
                        value={focusedVoiceDraft}
                        disabled={busy}
                        options={focusedVoiceChoices.map((v) => ({ value: v, label: v }))}
                        onChange={(v) =>
                          update(realtimeVoiceDraftsAtom, (prev) => ({
                            ...prev,
                            [focusedProviderId]: v
                          }))
                        }
                      />
                    </Stack>
                  </Collapsible>
                </Box>

                {/* Secondary Cloud STT Presets tucked neatly out of sight */}
                <Collapsible title={tr('voice.hub.sttDisclosureTitle')} defaultOpen={false}>
                  <Stack gap="sm">
                    {renderPresetList(visibleVoicePresets)}
                    <Collapsible
                      title={tr('voice.hub.customTitle')}
                      description={tr('voice.hub.customDescription')}
                    >
                      <Stack gap="sm">
                        <Field label={tr('voice.baseUrlLabel')}>
                          <Input
                            label={tr('voice.baseUrlLabel')}
                            labelHidden
                            value={speechBaseUrlDraft}
                            placeholder="http://127.0.0.1:8000/v1"
                            onChange={(v) => set(speechBaseUrlDraftAtom, v)}
                          />
                        </Field>
                        <Field label={tr('voice.modelLabel')}>
                          <Input
                            label={tr('voice.modelLabel')}
                            labelHidden
                            value={speechModelDraft}
                            placeholder="Qwen3-ASR-0.6B"
                            onChange={(v) => set(speechModelDraftAtom, v)}
                          />
                        </Field>
                        <Field label={tr('voice.apiKeyLabel')}>
                          <Input
                            label={tr('voice.apiKeyLabel')}
                            labelHidden
                            type="password"
                            value={speechApiKeyDraft}
                            placeholder={
                              snap.hasSpeechApiKey
                                ? tr('voice.realtime.apiKeyPlaceholderStoredShort')
                                : tr('voice.realtime.apiKeyPlaceholderEmptyShort')
                            }
                            onChange={(v) => set(speechApiKeyDraftAtom, v)}
                          />
                        </Field>
                        <Row gap="xs">
                          <Button
                            tone="accent"
                            variant="solid"
                            size="sm"
                            icon="check"
                            disabled={busy}
                            onPress={() => {
                              set(voiceEngineDraftAtom, 'openai-compatible')
                              void handleSaveSpeech()
                            }}
                          >
                            {tr('voice.saveButton')}
                          </Button>
                          {snap.hasSpeechApiKey && (
                            <Button
                              variant="ghost"
                              size="sm"
                              icon="delete"
                              disabled={busy}
                              onPress={handleClearSpeechKey}
                            >
                              {tr('voice.clearKeyButton')}
                            </Button>
                          )}
                        </Row>
                      </Stack>
                    </Collapsible>
                  </Stack>
                </Collapsible>
              </Stack>
            ) : (
              <Stack gap="sm">
                {renderPresetList(visibleVoicePresets)}
                <Select
                  label={tr('voice.hub.languageLabel')}
                  value={currentSpeechLanguage}
                  disabled={busy}
                  options={speechLanguageOptions}
                  onChange={(next) => void handleSpeechLanguageChange(next)}
                />
              </Stack>
            )}
          </Stack>
        </Tab>

        {/* TAB 2: ENGINE (Execution Mode + Streaming Planner) */}
        <Tab value="engine" label={tr('settings.tab.engine')}>
          <Stack gap="sm">
            {/* Execution Mode */}
            <Card title={tr('settings.engine.modeTitle')}>
              <Stack gap="xs">
                <Box direction="row" gap="xs" padding="xs" background="muted" radius="md">
                  {(['preview', 'background', 'drive'] as const).map((modeVal) => (
                    <Box key={`mode-${modeVal}`} grow align="stretch">
                      <Button
                        size="xs"
                        variant={snap.config.defaultMode === modeVal ? 'solid' : 'ghost'}
                        tone={snap.config.defaultMode === modeVal ? 'accent' : 'neutral'}
                        disabled={busy}
                        onPress={() => void handleModeChange(modeVal)}
                      >
                        {executionModeLabel(locale, modeVal)}
                      </Button>
                    </Box>
                  ))}
                </Box>
                <Text size="xs" muted>
                  {tr('settings.engine.dualTrackNote')}
                </Text>
              </Stack>
            </Card>

            {/* Streaming Planner */}
            <Card title={tr('settings.engine.plannerTitle')}>
              <Stack gap="sm">
                <Row justify="between" align="center" gap="xs">
                  <Box grow>
                    <Text size="sm" weight="medium" truncate>
                      {snap.config.accountLabel ?? tr('planner.notDetected')}
                    </Text>
                  </Box>
                  <Box direction="row" gap="xs" align="center" shrink={false}>
                    <Badge
                      tone={
                        snap.config.warmSessionState === 'warm'
                          ? 'success'
                          : snap.config.warmSessionState === 'error'
                            ? 'danger'
                            : 'neutral'
                      }
                    >
                      {formatWarmSession(
                        locale,
                        snap.config.warmSessionState,
                        snap.config.warmSessionTurns
                      )}
                    </Badge>
                    <IconButton
                      icon="refresh"
                      label={tr('planner.refreshAccountsButton')}
                      size="xs"
                      variant="ghost"
                      disabled={busy}
                      onPress={handleRefreshAccounts}
                    />
                  </Box>
                </Row>

                {snap.config.warmSessionError && (
                  <Callout tone="warning" title={tr('planner.warmSessionNotice')} icon="warning">
                    <Text size="xs">{snap.config.warmSessionError}</Text>
                  </Callout>
                )}

                <Select
                  label={tr('planner.providerLabel')}
                  value={providerDraft}
                  disabled={busy}
                  options={providerOptions}
                  onChange={handleProviderChange}
                />

                {!isByokMode && discoveredModels.length > 0 && (
                  <Select
                    label={tr('planner.discoveredModelsLabel')}
                    value={selectedDropdownModel}
                    disabled={busy}
                    options={modelSelectOptions}
                    onChange={(next) =>
                      set(modelDraftAtom, next === AUTO_MODEL_OPTION ? '' : next)
                    }
                  />
                )}

                <Row gap="xs" align="center">
                  <Box grow>
                    <Input
                      label={tr('planner.modelLabel')}
                      labelHidden
                      value={modelDraft}
                      placeholder={tr('planner.modelPlaceholder')}
                      onChange={(v) => set(modelDraftAtom, v)}
                    />
                  </Box>
                  <Button
                    tone="accent"
                    variant="solid"
                    size="xs"
                    icon="check"
                    disabled={busy}
                    onPress={handleSavePlanner}
                  >
                    {tr('voice.realtime.saveUpdateButton')}
                  </Button>
                </Row>

                <Collapsible
                  title={tr('settings.engine.customApiTitle')}
                  defaultOpen={isByokMode}
                >
                  <Stack gap="sm">
                    <Field label={tr('byok.baseUrlLabel')}>
                      <Input
                        label={tr('byok.baseUrlLabel')}
                        labelHidden
                        value={baseUrlDraft}
                        placeholder="https://api.openai.com/v1"
                        onChange={(v) => set(baseUrlDraftAtom, v)}
                      />
                    </Field>
                    <Field label={tr('byok.apiKeyLabel')}>
                      <Input
                        label={tr('byok.apiKeyLabel')}
                        labelHidden
                        type="password"
                        value={apiKeyDraft}
                        placeholder={
                          snap.hasApiKey
                            ? tr('voice.realtime.apiKeyPlaceholderStoredShort')
                            : tr('voice.realtime.apiKeyPlaceholderEmptyShort')
                        }
                        onChange={(v) => set(apiKeyDraftAtom, v)}
                      />
                    </Field>
                    <Row gap="xs">
                      <Button
                        variant={isByokMode ? 'solid' : 'ghost'}
                        tone={isByokMode ? 'accent' : 'neutral'}
                        size="xs"
                        icon="check"
                        disabled={busy}
                        onPress={handleSavePlanner}
                      >
                        {tr('byok.saveApiButton')}
                      </Button>
                      <Button
                        variant="ghost"
                        size="xs"
                        icon="zap"
                        disabled={busy}
                        onPress={handleWarmPlanner}
                      >
                        {tr('planner.warmButton')}
                      </Button>
                      {snap.hasApiKey && (
                        <Button
                          variant="ghost"
                          tone="danger"
                          size="xs"
                          icon="delete"
                          disabled={busy}
                          onPress={handleClearApiKey}
                        >
                          {tr('byok.clearKeyButton')}
                        </Button>
                      )}
                    </Row>
                  </Stack>
                </Collapsible>
              </Stack>
            </Card>

            {/* Collapsed Control & Safety Options */}
            <Collapsible title={tr('settings.engine.safetyTitle')} defaultOpen={false}>
              <Stack gap="xs">
                <Switch
                  label={tr('settings.overlaySwitch')}
                  checked={snap.config.overlayEnabled}
                  disabled={busy}
                  onChange={(checked) => void handleToggleOverlay(checked)}
                />
                <Switch
                  label={tr('planner.visionFallbackSwitch')}
                  checked={snap.config.enableVisionFallback}
                  disabled={busy}
                  onChange={(checked) => void handleToggleFlag('enableVisionFallback', checked)}
                />
                <Switch
                  label={tr('planner.somGridSwitch')}
                  checked={snap.config.enableSomGrid}
                  disabled={busy}
                  onChange={(checked) => void handleToggleFlag('enableSomGrid', checked)}
                />
                <Switch
                  label={tr('planner.interactiveApprovalSwitch')}
                  checked={snap.config.interactiveApproval}
                  disabled={busy}
                  onChange={(checked) => void handleToggleFlag('interactiveApproval', checked)}
                />
                <Switch
                  label={tr('planner.yieldOnMouseMoveSwitch')}
                  checked={snap.config.yieldOnMouseMove}
                  disabled={busy}
                  onChange={(checked) => void handleToggleFlag('yieldOnMouseMove', checked)}
                />
              </Stack>
            </Collapsible>
          </Stack>
        </Tab>

        {/* TAB 3: SYSTEM (Permissions, /skyglide Skill, Collapsed Diagnostics) */}
        <Tab value="system" label={tr('settings.tab.system')}>
          <Stack gap="sm">
            {/* macOS Permissions Compact Single Row */}
            <Card title={tr('settings.system.permissionsTitle')}>
              <Stack gap="xs">
                <Row justify="between" align="center" gap="xs">
                  <Row gap="xs" align="center" wrap>
                    <Badge tone={snap.permissions.accessibilityTrusted ? 'success' : 'warning'}>
                      {tr('settings.system.accessibilityShort')}
                    </Badge>
                    <Badge tone={snap.permissions.screenRecordingGranted ? 'success' : 'warning'}>
                      {tr('settings.system.screenShort')}
                    </Badge>
                    <Badge tone="neutral">
                      {`${tr('settings.system.micShort')} · ${tr('settings.system.micOnDemand')}`}
                    </Badge>
                  </Row>
                  <IconButton
                    icon="refresh"
                    label={tr('settings.system.refreshPermissions')}
                    size="xs"
                    variant="ghost"
                    disabled={busy}
                    onPress={() => void fetchInitialState()}
                  />
                </Row>
                {missingCorePermission && (
                  <Text size="xs" tone="warning">
                    {tr('settings.system.permissionsMissingHint')}
                  </Text>
                )}
              </Stack>
            </Card>

            {/* Universal Skill (/skyglide) Compact Row */}
            <Card title={tr('settings.system.skillCompactTitle')}>
              <Stack gap="xs">
                <Row justify="between" align="center" gap="xs" wrap>
                  <Badge
                    tone={skill?.conflict ? 'warning' : skill?.installed ? 'success' : 'neutral'}
                  >
                    {skill?.conflict
                      ? tr('settings.skillConflictBadge')
                      : skill?.installed
                        ? tr('settings.skillReadyBadge')
                        : tr('settings.skillNotInstalledBadge')}
                  </Badge>
                  <Box direction="row" gap="xs" align="center" shrink={false}>
                    <Button
                      tone="accent"
                      variant="solid"
                      size="xs"
                      icon="plug"
                      disabled={busy}
                      onPress={() => void handleInstallSkill()}
                    >
                      {tr('settings.system.skillCompactInstall')}
                    </Button>
                    {skill?.installed && (
                      <Button
                        variant="ghost"
                        size="xs"
                        icon="delete"
                        disabled={busy}
                        onPress={() => void handleUninstallSkill()}
                      >
                        {tr('settings.skillUninstallButton')}
                      </Button>
                    )}
                  </Box>
                </Row>
                {skill?.conflict && (
                  <Text size="xs" tone="warning">
                    {skill.conflict}
                  </Text>
                )}
              </Stack>
            </Card>

            {/* Collapsed Diagnostics & Maintenance */}
            <Collapsible title={tr('settings.system.diagnosticsTitle')} defaultOpen={false}>
              <Stack gap="sm">
                <KeyValue
                  items={[
                    {
                      label: tr('engine.title'),
                      value: daemonStateLabel(locale, snap.daemonState),
                      tone: snap.daemonState === 'running' ? 'success' : 'warning'
                    },
                    {
                      label: tr('settings.system.versionLabel'),
                      value: snap.daemonVersion ?? snap.bootstrapState.expectedVersion,
                      code: true
                    },
                    {
                      label: tr('settings.overlaySwitch'),
                      value: overlayStateLabel(locale, snap.overlayState),
                      tone: snap.overlayState === 'running' ? 'success' : 'neutral'
                    },
                    { label: tr('engine.mcpEndpoint'), value: snap.mcpUrl, code: true }
                  ]}
                />

                <Row gap="xs" wrap>
                  <Button
                    variant="ghost"
                    size="xs"
                    icon="rocket"
                    disabled={busy}
                    onPress={handleTestOverlay}
                  >
                    {tr('overlay.demoPointerButton')}
                  </Button>
                  <Button
                    variant="ghost"
                    size="xs"
                    icon="refresh"
                    disabled={busy}
                    onPress={handleRestart}
                  >
                    {tr('action.restart')}
                  </Button>
                  <Button
                    tone="danger"
                    variant="ghost"
                    size="xs"
                    icon="stop"
                    disabled={busy}
                    onPress={handleEmergencyStop}
                  >
                    {tr('action.emergencyStop')}
                  </Button>
                  {snap.bootstrapState.status === 'error' && (
                    <Button
                      tone="accent"
                      variant="solid"
                      size="xs"
                      icon="download"
                      disabled={busy}
                      onPress={handleRetryBootstrap}
                    >
                      {tr('bootstrap.retryButton')}
                    </Button>
                  )}
                </Row>

                <Separator />

                <Table
                  label={tr('history.tableLabel')}
                  columns={buildHistoryColumns(locale)}
                  rows={buildHistoryRows(locale, snap.history)}
                  emptyText={tr('history.emptyText')}
                  maxHeight="md"
                />
              </Stack>
            </Collapsible>
          </Stack>
        </Tab>
      </Tabs>
    </Stack>
  )
}
