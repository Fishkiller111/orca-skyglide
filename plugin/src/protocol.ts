export type ExecutionMode = 'preview' | 'background' | 'drive'

export type PlannerProvider =
  | 'auto'
  | 'antigravity-cli'
  | 'claude-cli'
  | 'codex-cli'
  | 'gemini-cli'
  | 'openai-compatible'

export type WarmSessionState = 'disabled' | 'cold' | 'warming' | 'warm' | 'busy' | 'error'

export type VoiceEngine = 'apple' | 'local-whisper' | 'openai-compatible' | 'cloud-realtime'

export type RealtimeProviderId = 'qwen-omni' | 'gemini-live' | 'openai'

export type SpeechLanguage = 'auto' | 'zh-CN' | 'zh-TW' | 'en' | 'es' | 'ru'

export type VoicePresetTab = 'local' | 'cloud'

export type VoicePresetKind =
  | 'discovered-local'
  | 'apple-speech'
  | 'local-whisper'
  | 'cloud-openai'
  | 'cloud-realtime'

export type VoicePresetQuality = 'excellent' | 'good' | 'basic'

export type VoicePresetStatus =
  | 'ready'
  | 'not_downloaded'
  | 'downloading'
  | 'needs_api_key'
  | 'error'

export interface VoicePresetItem {
  id: string
  tab: VoicePresetTab
  kind: VoicePresetKind
  engine: VoiceEngine
  name: string
  subtitle: string
  badge?: string | null
  port?: number | null
  quality: VoicePresetQuality
  sizeBytes: number
  status: VoicePresetStatus
  active: boolean
  downloadable: boolean
  deletable: boolean
  requiresApiKey: boolean
  baseUrl?: string | null
  modelId?: string | null
  fileName?: string | null
  localPath?: string | null
  downloadPercent?: number | null
  downloadedBytes?: number | null
  totalBytes?: number | null
  error?: string | null
  provider?: RealtimeProviderId | null
  voice?: string | null
  voices?: string[] | null
  models?: string[] | null
  dialect?: string | null
  sampleRateIn?: number | null
  sampleRateOut?: number | null
}

export interface VoicePresetsSnapshot {
  activePresetId: string
  activeVoiceLabel: string
  voiceEngine: VoiceEngine
  speechLanguage: SpeechLanguage
  presets: VoicePresetItem[]
  discoveredCount: number
  modelsDir: string
}

export type VoiceSessionPhase =
  | 'closed'
  | 'connecting'
  | 'listening'
  | 'speaking'
  | 'transcribing'
  | 'thinking'
  | 'executing'
  | 'muted'
  | 'error'

export interface VoiceSessionState {
  open: boolean
  phase: VoiceSessionPhase
  partialText?: string | null
  finalText?: string | null
  presetLabel?: string | null
  bargeInCount: number
  updatedAtMs?: number
}

export type AgentHandoffDelivery = 'new_chat' | 'active_chat' | 'session'

export interface AgentHandoffSummary {
  delivery: AgentHandoffDelivery
  agent: string
  sessionId?: string | null
  chatTitle?: string | null
  workspace?: string | null
  workspacePath?: string | null
  promptPreview: string
  screenshotPath?: string | null
  screenshotAttached: boolean
  ocrAttached: boolean
  sourceApp?: string | null
  workspaceFallback: boolean
  fallbackReason?: string | null
  handedOffAtMs: number
}

export type OverlayState = 'running' | 'stopped' | 'not_built' | 'error'

export type BootstrapStatus =
  | 'idle'
  | 'checking'
  | 'downloading'
  | 'verifying'
  | 'extracting'
  | 'ready'
  | 'error'

export interface BootstrapState {
  status: BootstrapStatus
  stage?: string
  percent?: number
  installedVersion?: string | null
  expectedVersion: string
  error?: string | null
}

export interface RunTelemetry {
  completion?: string | null
  queueMs?: number
  startupMs?: number
  inferenceMs?: number
  firstActionMs?: number | null
  observeMs: number
  firstTokenMs?: number | null
  firstInputMs?: number | null
  dispatchMs: number
  totalMs: number
  stepsDispatched: number
  reads: number
  plannerRounds: number
  visionUpgrades: number
  localFastPath: boolean
}

export interface StepOutcome {
  index: number
  verb: string
  target: string
  status: string
  detail?: string | null
  elapsedMs: number
}

export interface RunRecord {
  runId: string
  op: string
  mode: ExecutionMode
  goal: string
  app?: string | null
  status: string
  startedAtMs: number
  finishedAtMs: number
  telemetry: RunTelemetry
  steps: StepOutcome[]
}

export interface ActiveRunSummary {
  runId: string
  op: string
  mode: ExecutionMode
  goal: string
  startedAtMs: number
}

export interface PendingApprovalRect {
  x: number
  y: number
  width: number
  height: number
}

export interface PendingApprovalInfo {
  approvalId: string
  runId: string
  action: string
  code: string
  reason: string
  app: string
  windowTitle: string
  bounds?: PendingApprovalRect | null
  createdAtMs: number
  expiresAtMs: number
  timeoutMs: number
}

export interface PermissionStatus {
  accessibilityTrusted: boolean
  screenRecordingGranted: boolean
  platform: string
}

export interface DaemonConfigView {
  host: string
  port: number
  defaultMode: ExecutionMode
  plannerProvider: PlannerProvider
  resolvedPlannerProvider: PlannerProvider
  accountLabel?: string | null
  plannerBaseUrl: string
  plannerModel: string
  configuredPlannerModel?: string
  availableModels: string[]
  warmSessionState: WarmSessionState
  warmSessionTurns: number
  warmSessionError?: string | null
  plannerReady: boolean
  reasoningEffort?: string | null
  timeoutMs: number
  maxRounds: number
  enableVisionFallback: boolean
  enableSomGrid: boolean
  yieldOnMouseMove: boolean
  blockSensitiveActions: boolean
  interactiveApproval: boolean
  approvalTimeoutMs: number
  overlayEnabled: boolean
  voiceEngine: VoiceEngine
  voicePresetId?: string | null
  speechLanguage?: SpeechLanguage
  speechBaseUrl: string
  speechModel: string
  speechModelPath?: string | null
  activeVoiceLabel?: string | null
  speechHasApiKey: boolean
  realtimeProvider?: RealtimeProviderId | null
  realtimeBaseUrl?: string | null
  realtimeModel?: string | null
  realtimeVoice?: string | null
  realtimeAudioOutput?: boolean
  realtimeHasApiKey?: boolean
}

export interface SkillStatus {
  installed: boolean
  linkedPath: string
  sourcePath: string | null
  cliInstalled: boolean
  cliPath: string
  conflict?: string | null
}

export interface ActiveWindowGlowInfo {
  app: string
  windowTitle?: string | null
  state: string
  updatedAtMs: number
}

export interface SkyGlideStateSnapshot {
  daemonState: 'starting' | 'running' | 'stopped' | 'binary_missing' | 'error'
  daemonVersion?: string
  daemonPath?: string | null
  overlayState: OverlayState
  overlayPath?: string | null
  bootstrapState: BootstrapState
  skillStatus?: SkillStatus | null
  mcpUrl: string
  uptimeMs: number
  lastError?: string | null
  hasApiKey: boolean
  hasSpeechApiKey: boolean
  realtimeKeyStatus?: Record<RealtimeProviderId, boolean>
  hostLocale?: string | null
  permissions: PermissionStatus
  config: DaemonConfigView
  voicePresets?: VoicePresetsSnapshot | null
  voiceSession?: VoiceSessionState | null
  lastHandoff?: AgentHandoffSummary | null
  activeWindowGlow?: ActiveWindowGlowInfo | null
  activeRun: ActiveRunSummary | null
  pendingApproval: PendingApprovalInfo | null
  liveSteps: StepOutcome[]
  history: RunRecord[]
}

export interface SavePlannerConfigInput {
  plannerProvider?: PlannerProvider
  plannerBaseUrl?: string
  plannerModel?: string
  apiKey?: string
  clearApiKey?: boolean
  defaultMode?: ExecutionMode
  enableVisionFallback?: boolean
  enableSomGrid?: boolean
  interactiveApproval?: boolean
  yieldOnMouseMove?: boolean
}

export interface SaveSpeechConfigInput {
  overlayEnabled?: boolean
  voiceEngine?: VoiceEngine
  voicePresetId?: string
  speechLanguage?: SpeechLanguage
  speechBaseUrl?: string
  speechModel?: string
  speechApiKey?: string
  clearSpeechApiKey?: boolean
}

export interface SaveRealtimeConfigInput {
  provider?: RealtimeProviderId
  apiKey?: string
  baseUrl?: string
  model?: string
  voice?: string
  audioOutput?: boolean
  activate?: boolean
}

export interface QuickTaskResult {
  runId?: string | null
  status: string
  mode: ExecutionMode
  summary?: string | null
  reason?: string | null
  totalMs?: number
  stepsCount?: number
}

export interface DaemonEventPayload {
  type: string
  runId?: string | null
  step?: StepOutcome
  record?: RunRecord
  reason?: string
  round?: number
  state?: WarmSessionState
  turns?: number
  model?: string | null
  error?: string | null
  approvalId?: string | null
  decision?: string | null
  pendingApproval?: PendingApprovalInfo | null
  voiceSession?: VoiceSessionState | null
  lastHandoff?: AgentHandoffSummary | null
  activeWindowGlow?: ActiveWindowGlowInfo | null
  presetId?: string | null
  downloadStatus?: string | null
  downloadPercent?: number | null
  downloadedBytes?: number | null
  totalBytes?: number | null
  autoActivated?: boolean
  atMs?: number
}

declare module 'orca' {
  interface PluginRequests {
    'skyglide.getState': {
      input: Record<string, never>
      output: SkyGlideStateSnapshot
    }
    'skyglide.stop': {
      input: { reason?: string }
      output: { stopped: boolean; runId: string | null }
    }
    'skyglide.restart': {
      input: Record<string, never>
      output: SkyGlideStateSnapshot
    }
    'skyglide.setMode': {
      input: { mode: ExecutionMode }
      output: SkyGlideStateSnapshot
    }
    'skyglide.savePlanner': {
      input: SavePlannerConfigInput
      output: SkyGlideStateSnapshot
    }
    'skyglide.warmPlanner': {
      input: { reset?: boolean }
      output: SkyGlideStateSnapshot
    }
    'skyglide.refreshAccounts': {
      input: Record<string, never>
      output: SkyGlideStateSnapshot
    }
    'skyglide.toggleOverlay': {
      input: { enabled?: boolean }
      output: SkyGlideStateSnapshot
    }
    'skyglide.openVoice': {
      input: { locale?: string }
      output: {
        opened: boolean
        toggled?: boolean
        overlayState: OverlayState
        voiceSession?: VoiceSessionState | null
        message?: string
      }
    }
    'skyglide.enterVoiceMode': {
      input: { locale?: string }
      output: {
        opened: boolean
        overlayState: OverlayState
        voiceSession?: VoiceSessionState | null
        message?: string
      }
    }
    'skyglide.exitVoiceMode': {
      input: { locale?: string }
      output: {
        closed: boolean
        overlayState: OverlayState
        voiceSession?: VoiceSessionState | null
        message?: string
      }
    }
    'skyglide.testOverlay': {
      input: { mode?: 'tour' | 'glow' | 'pointer'; clearDelayMs?: number }
      output: { ok: boolean }
    }
    'skyglide.runQuickTask': {
      input: { text: string; app?: string; mode?: ExecutionMode }
      output: QuickTaskResult
    }
    'skyglide.dispatchTask': {
      input: { text: string; app?: string; mode?: ExecutionMode }
      output: QuickTaskResult
    }
    'skyglide.getSkillStatus': {
      input: Record<string, never>
      output: SkillStatus
    }
    'skyglide.installSkill': {
      input: Record<string, never>
      output: SkillStatus
    }
    'skyglide.uninstallSkill': {
      input: Record<string, never>
      output: SkillStatus
    }
    'skyglide.saveSpeech': {
      input: SaveSpeechConfigInput
      output: SkyGlideStateSnapshot
    }
    'skyglide.saveRealtimeConfig': {
      input: SaveRealtimeConfigInput
      output: SkyGlideStateSnapshot
    }
    'skyglide.clearRealtimeKey': {
      input: { provider: RealtimeProviderId }
      output: SkyGlideStateSnapshot
    }
    'skyglide.getVoicePresets': {
      input: { refresh?: boolean; lang?: SpeechLanguage }
      output: VoicePresetsSnapshot
    }
    'skyglide.downloadVoicePreset': {
      input: { presetId: string; autoActivate?: boolean }
      output: SkyGlideStateSnapshot
    }
    'skyglide.cancelVoiceDownload': {
      input: { presetId: string }
      output: SkyGlideStateSnapshot
    }
    'skyglide.activateVoicePreset': {
      input: { presetId: string; speechApiKey?: string }
      output: SkyGlideStateSnapshot
    }
    'skyglide.deleteVoicePreset': {
      input: { presetId: string }
      output: SkyGlideStateSnapshot
    }
    'skyglide.setSpeechLanguage': {
      input: { language: SpeechLanguage }
      output: SkyGlideStateSnapshot
    }
    'skyglide.respondApproval': {
      input: { approvalId: string; decision: 'allow' | 'deny' }
      output: { ok: boolean; state: SkyGlideStateSnapshot }
    }
    'skyglide.retryBootstrap': {
      input: { force?: boolean }
      output: SkyGlideStateSnapshot
    }
  }

  interface PluginPanelEvents {
    'skyglide.state': SkyGlideStateSnapshot
    'skyglide.event': DaemonEventPayload
  }
}
