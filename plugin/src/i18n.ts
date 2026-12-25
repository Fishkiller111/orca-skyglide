import type {
  ExecutionMode,
  OverlayState,
  PlannerProvider,
  SkyGlideStateSnapshot,
  VoiceEngine,
  WarmSessionState
} from './protocol.ts'

export type SupportedLocale = 'en' | 'zh-CN' | 'zh-TW' | 'es' | 'ru'
export type LocalePreference = 'auto' | SupportedLocale

export const SUPPORTED_LOCALES: readonly SupportedLocale[] = [
  'en',
  'zh-CN',
  'zh-TW',
  'es',
  'ru'
]

export const LOCALE_NATIVE_LABELS: Record<SupportedLocale, string> = {
  en: 'English',
  'zh-CN': '简体中文',
  'zh-TW': '繁體中文',
  es: 'Español',
  ru: 'Русский'
}

export interface MessageCatalog {
  // Language switcher
  'language.label': string
  'language.auto': string

  // Loading & Header
  'loading.connecting': string
  'action.emergencyStop': string
  'action.restart': string

  // Daemon states
  'daemon.starting': string
  'daemon.running': string
  'daemon.stopped': string
  'daemon.binary_missing': string
  'daemon.error': string

  // Execution modes (short badge & dropdown options)
  'mode.preview': string
  'mode.background': string
  'mode.drive': string
  'mode.option.preview': string
  'mode.option.background': string
  'mode.option.drive': string

  // Warm session states
  'badge.session': string
  'warm.disabled': string
  'warm.cold': string
  'warm.warming': string
  'warm.warm': string
  'warm.busy': string
  'warm.error': string
  'warm.withTurnsOne': string
  'warm.withTurnsFew': string
  'warm.withTurnsMany': string

  // Callouts
  'callout.daemonNotice': string
  'callout.accessibilityTitle': string
  'callout.accessibilityBody': string

  // Tabs
  'tabs.label': string
  'tab.live': string
  'tab.history': string
  'tab.planner': string

  // Engine Status card
  'engine.title': string
  'engine.description': string
  'engine.mcpEndpoint': string
  'engine.accountProvider': string
  'engine.model': string
  'engine.warmSession': string
  'engine.accessibility': string
  'engine.screenRecording': string
  'engine.executionMode': string
  'status.ready': string
  'status.unconfigured': string
  'permission.trusted': string
  'permission.notTrusted': string
  'permission.granted': string
  'permission.missing': string

  // Live Action Stream card
  'live.title': string
  'live.activeRunTitle': string
  'live.description': string
  'live.runningBadge': string
  'live.startedPrefix': string
  'live.idleTitle': string
  'live.idleDescription': string
  'live.stepsListLabel': string

  // Step / run statuses
  'runStatus.ok': string
  'runStatus.preview': string
  'runStatus.error': string
  'runStatus.failed': string
  'runStatus.aborted': string
  'runStatus.stopped': string
  'runStatus.skipped': string
  'runStatus.blocked': string

  // History tab
  'history.title': string
  'history.description': string
  'history.tableLabel': string
  'history.emptyText': string
  'history.col.op': string
  'history.col.status': string
  'history.col.observe': string
  'history.col.firstToken': string
  'history.col.firstInput': string
  'history.col.total': string
  'history.col.when': string

  // Planner tab
  'planner.title': string
  'planner.description': string
  'planner.providerLabel': string
  'provider.auto': string
  'provider.antigravity-cli': string
  'provider.claude-cli': string
  'provider.codex-cli': string
  'provider.gemini-cli': string
  'provider.openai-compatible': string
  'planner.detectedAccount': string
  'planner.notDetected': string
  'planner.activeProvider': string
  'planner.activeModel': string
  'planner.warmSessionNotice': string
  'planner.warmButton': string
  'planner.refreshAccountsButton': string
  'planner.discoveredModelsLabel': string
  'planner.autoModelOption': string
  'planner.modelLabel': string
  'planner.modelDescription': string
  'planner.modelPlaceholder': string
  'planner.saveSettingsButton': string
  'planner.visionFallbackSwitch': string
  'planner.yieldOnMouseMoveSwitch': string

  // BYOK card
  'byok.titleActive': string
  'byok.titleOptional': string
  'byok.descriptionActive': string
  'byok.descriptionOptional': string
  'byok.baseUrlLabel': string
  'byok.baseUrlDescription': string
  'byok.apiKeyLabel': string
  'byok.apiKeyDescriptionStored': string
  'byok.apiKeyDescriptionEmpty': string
  'byok.apiKeyPlaceholderStored': string
  'byok.apiKeyPlaceholderEmpty': string
  'byok.saveApiButton': string
  'byok.clearKeyButton': string
  'planner.mcpFooter': string

  // Overlay & Quick Run (v0.2)
  'badge.overlay': string
  'overlay.running': string
  'overlay.stopped': string
  'overlay.not_built': string
  'overlay.error': string
  'overlay.onButton': string
  'overlay.offButton': string
  'overlay.voicePanelButton': string
  'overlay.demoPointerButton': string

  'quickRun.title': string
  'quickRun.description': string
  'quickRun.inputLabel': string
  'quickRun.inputPlaceholder': string
  'quickRun.runButton': string

  // Voice & ASR card (v0.2)
  'voice.title': string
  'voice.description': string
  'voice.engineLabel': string
  'voice.engine.apple': string
  'voice.engine.openai-compatible': string
  'voice.baseUrlLabel': string
  'voice.baseUrlDescription': string
  'voice.modelLabel': string
  'voice.modelDescription': string
  'voice.apiKeyLabel': string
  'voice.apiKeyDescriptionStored': string
  'voice.apiKeyDescriptionEmpty': string
  'voice.apiKeyPlaceholderStored': string
  'voice.apiKeyPlaceholderEmpty': string
  'voice.saveButton': string
  'voice.clearKeyButton': string

  // Feedback notices
  'feedback.connectFailed': string
  'feedback.emergencyStopTriggered': string
  'feedback.abortedRun': string
  'feedback.stopAcknowledged': string
  'feedback.stopFailed': string
  'feedback.daemonState': string
  'feedback.restartFailed': string
  'feedback.modeUpdated': string
  'feedback.modeUpdateFailed': string
  'feedback.providerUpdated': string
  'feedback.providerUpdateFailed': string
  'feedback.warmTriggered': string
  'feedback.warmFailed': string
  'feedback.accountsRefreshed': string
  'feedback.accountsRefreshFailed': string
  'feedback.plannerAndKeySaved': string
  'feedback.plannerSaved': string
  'feedback.plannerSaveFailed': string
  'feedback.apiKeyCleared': string
  'feedback.apiKeyClearFailed': string
  'feedback.guardrailUpdateFailed': string
  'feedback.overlayToggled': string
  'feedback.overlayToggleFailed': string
  'feedback.voicePanelOpened': string
  'feedback.voicePanelClosed': string
  'feedback.voicePanelUnavailable': string
  'feedback.demoPointerSent': string
  'feedback.demoPointerFailed': string
  'feedback.quickRunDone': string
  'feedback.quickRunFailed': string
  'feedback.speechSaved': string
  'feedback.speechAndKeySaved': string
  'feedback.speechSaveFailed': string
  'feedback.speechKeyCleared': string
  'feedback.speechKeyClearFailed': string

  // Pending Risk Approval card & v0.3 guardrails
  'approval.title': string
  'approval.description': string
  'approval.appLabel': string
  'approval.actionLabel': string
  'approval.reasonLabel': string
  'approval.allowOnceButton': string
  'approval.denyButton': string
  'planner.somGridSwitch': string
  'planner.interactiveApprovalSwitch': string
  'feedback.approvalAllowed': string
  'feedback.approvalDenied': string
  'feedback.approvalFailed': string

  // Automated binary bootstrap (v1.0)
  'bootstrap.title.downloading': string
  'bootstrap.title.verifying': string
  'bootstrap.title.extracting': string
  'bootstrap.title.error': string
  'bootstrap.progressLabel': string
  'bootstrap.stage.downloading_checksums': string
  'bootstrap.stage.downloading_archive': string
  'bootstrap.stage.verifying_sha256': string
  'bootstrap.stage.verifying_archive': string
  'bootstrap.stage.extracting': string
  'bootstrap.stage.verifying_signature': string
  'bootstrap.retryButton': string
  'feedback.bootstrapReady': string
  'feedback.bootstrapFailed': string

  // Voice Model Preset Hub (v1.1)
  'voice.engine.local-whisper': string
  'voice.hub.title': string
  'voice.hub.description': string
  'voice.hub.tabLocal': string
  'voice.hub.tabCloud': string
  'voice.hub.scanButton': string
  'voice.hub.activeLabel': string
  'voice.hub.badge.discovered': string
  'voice.hub.badge.system': string
  'voice.hub.badge.metal': string
  'voice.hub.badge.cloud': string
  'voice.hub.badge.custom': string
  'voice.hub.quality.excellent': string
  'voice.hub.quality.good': string
  'voice.hub.quality.basic': string
  'voice.hub.action.active': string
  'voice.hub.action.enable': string
  'voice.hub.action.download': string
  'voice.hub.action.cancel': string
  'voice.hub.action.delete': string
  'voice.hub.action.configureKey': string
  'voice.hub.action.saveEnable': string
  'voice.hub.status.needsKey': string
  'voice.hub.progressLabel': string
  'voice.hub.sizeZero': string
  'voice.hub.languageLabel': string
  'voice.hub.languageHint': string
  'voice.hub.languageAuto': string
  'voice.hub.customTitle': string
  'voice.hub.customDescription': string
  'voice.hub.subtitle.discovered': string
  'voice.hub.subtitle.apple': string
  'voice.hub.subtitle.whisperLarge': string
  'voice.hub.subtitle.whisperSmall': string
  'voice.hub.subtitle.whisperTiny': string
  'voice.hub.subtitle.groq': string
  'voice.hub.subtitle.openaiMini': string
  'voice.hub.subtitle.openaiWhisper': string
  'voice.hub.subtitle.custom': string
  'feedback.voicePresetActivated': string
  'feedback.voicePresetActivateFailed': string
  'feedback.voiceDownloadStarted': string
  'feedback.voiceDownloadCancelled': string
  'feedback.voiceDownloadFailed': string
  'feedback.voicePresetDeleted': string
  'feedback.voicePresetDeleteFailed': string
  'feedback.voiceScanDone': string
  'feedback.voiceLanguageUpdated': string

  // v1.2 Skydive-inspired 3-view UI & Universal Skill
  'nav.settings': string
  'nav.back': string
  'nav.exit': string
  'home.heroTitle': string
  'home.heroSubtitle': string
  'home.enterButton': string
  'home.voiceFirstHint': string
  'home.dualTrackBadge': string
  'home.openSettingsButton': string
  'home.retryButton': string
  'home.readySummary': string
  'home.statusReady': string
  'home.statusNeedsSetup': string
  'home.statusStarting': string
  'home.statusError': string
  'active.modeLabel': string
  'active.runningLabel': string
  'active.stopButton': string
  'active.idleTitle': string
  'active.idleSubtitle': string
  'active.suggestion1': string
  'active.suggestion2': string
  'active.composerLabel': string
  'active.composerPlaceholder': string
  'active.voiceButton': string
  'active.voiceTooltip': string
  'active.voiceLiveButton': string
  'active.voiceLiveTooltip': string
  'active.voiceCardTitle': string
  'active.voicePhase.connecting': string
  'active.voicePhase.listening': string
  'active.voicePhase.speaking': string
  'active.voicePhase.transcribing': string
  'active.voicePhase.executing': string
  'active.voicePhase.muted': string
  'active.voicePhase.error': string
  'active.voiceWaitingSubtitle': string
  'active.voiceBargeInBadge': string
  'active.windowGlowLabel': string
  'active.windowGlowState.acting': string
  'active.windowGlowState.observing': string
  'active.windowGlowState.approval': string
  'active.handoffTitle': string
  'active.handoffDelivery.new_chat': string
  'active.handoffDelivery.active_chat': string
  'active.handoffDelivery.session': string
  'active.handoffScreenshotBadge': string
  'active.handoffOcrBadge': string
  'active.handoffMeta': string
  'active.sendButton': string
  'active.footerHint': string
  'active.runDonePill': string
  'active.recentActivity': string
  'settings.title': string
  'settings.skillTitle': string
  'settings.skillDescription': string
  'settings.skillReadyBadge': string
  'settings.skillNotInstalledBadge': string
  'settings.skillConflictBadge': string
  'settings.skillInstallButton': string
  'settings.skillUninstallButton': string
  'settings.skillCliReady': string
  'settings.skillCliMissing': string
  'settings.controlTitle': string
  'settings.controlDescription': string
  'settings.overlaySwitch': string
  'settings.languageTitle': string
  'settings.languageDescription': string
  'settings.diagnosticsTitle': string
  'settings.diagnosticsDescription': string
  'feedback.skillInstalled': string
  'feedback.skillUninstalled': string
  'feedback.skillFailed': string
  'active.voicePhase.thinking': string
  'voice.engine.cloud-realtime': string
  'voice.hub.badge.realtime': string
  'voice.realtime.sectionTitle': string
  'voice.realtime.sectionDescription': string
  'voice.realtime.sttSectionTitle': string
  'voice.realtime.audioOutputSwitch': string
  'voice.realtime.audioOutputHint': string
  'voice.realtime.status.active': string
  'voice.realtime.status.ready': string
  'voice.realtime.status.needsKey': string
  'voice.realtime.provider.qwenName': string
  'voice.realtime.provider.qwenSubtitle': string
  'voice.realtime.provider.qwenHighlight': string
  'voice.realtime.provider.geminiName': string
  'voice.realtime.provider.geminiSubtitle': string
  'voice.realtime.provider.geminiHighlight': string
  'voice.realtime.provider.openaiName': string
  'voice.realtime.provider.openaiSubtitle': string
  'voice.realtime.provider.openaiHighlight': string
  'voice.realtime.apiKeyLabel': string
  'voice.realtime.apiKeyPlaceholderEmpty': string
  'voice.realtime.apiKeyPlaceholderStored': string
  'voice.realtime.advancedTitle': string
  'voice.realtime.voiceLabel': string
  'voice.realtime.modelLabel': string
  'voice.realtime.modelPlaceholder': string
  'voice.realtime.endpointLabel': string
  'voice.realtime.baseUrlLabel': string
  'voice.realtime.baseUrlHint': string
  'voice.realtime.resetUrlButton': string
  'voice.realtime.saveEnableButton': string
  'voice.realtime.clearKeyButton': string
  'feedback.realtimeSaved': string
  'feedback.realtimeKeyCleared': string
  'feedback.realtimeFailed': string
  'feedback.realtimeModelSwitched': string
  'settings.tab.voice': string
  'settings.tab.engine': string
  'settings.tab.system': string
  'settings.engine.modeTitle': string
  'settings.engine.dualTrackNote': string
  'settings.engine.plannerTitle': string
  'settings.engine.customApiTitle': string
  'settings.engine.safetyTitle': string
  'settings.system.permissionsTitle': string
  'settings.system.accessibilityShort': string
  'settings.system.screenShort': string
  'settings.system.micShort': string
  'settings.system.micOnDemand': string
  'settings.system.permissionsMissingHint': string
  'settings.system.refreshPermissions': string
  'settings.system.diagnosticsTitle': string
  'settings.system.versionLabel': string
  'settings.system.skillCompactTitle': string
  'settings.system.skillCompactInstall': string
  'voice.hub.tabCloudShort': string
  'voice.hub.tabLocalShort': string
  'voice.hub.sttDisclosureTitle': string
  'voice.realtime.switchEnableButton': string
  'voice.realtime.saveUpdateButton': string
  'voice.realtime.activeButton': string
  'voice.realtime.advancedSummary': string
  'voice.realtime.advancedSummaryDefault': string
  'voice.realtime.status.notConfigured': string
  'voice.realtime.apiKeyPlaceholderEmptyShort': string
  'voice.realtime.apiKeyPlaceholderStoredShort': string
  'voice.realtime.officialHost': string
}

export type MessageKey = keyof MessageCatalog

export const MESSAGES: Record<SupportedLocale, MessageCatalog> = {
  en: {
    'language.label': 'Language',
    'language.auto': 'Auto',

    'loading.connecting': 'Connecting to SkyGlide engine',
    'action.emergencyStop': 'Emergency Stop',
    'action.restart': 'Restart',

    'daemon.starting': 'starting',
    'daemon.running': 'running',
    'daemon.stopped': 'stopped',
    'daemon.binary_missing': 'binary missing',
    'daemon.error': 'error',

    'mode.preview': 'preview',
    'mode.background': 'background',
    'mode.drive': 'drive',
    'mode.option.preview': 'Preview (Safe Dry-Run)',
    'mode.option.background': 'Background (AX Only)',
    'mode.option.drive': 'Drive (Full Input)',

    'badge.session': 'session: {state}',
    'warm.disabled': 'disabled',
    'warm.cold': 'cold',
    'warm.warming': 'warming',
    'warm.warm': 'warm',
    'warm.busy': 'busy',
    'warm.error': 'error',
    'warm.withTurnsOne': '{state} ({count} turn)',
    'warm.withTurnsFew': '{state} ({count} turns)',
    'warm.withTurnsMany': '{state} ({count} turns)',

    'callout.daemonNotice': 'Daemon notice',
    'callout.accessibilityTitle': 'macOS Accessibility permission needed',
    'callout.accessibilityBody':
      'Grant Accessibility access to Orca / skyglide-daemon in System Settings to inspect and control apps.',

    'tabs.label': 'SkyGlide sections',
    'tab.live': 'Live',
    'tab.history': 'History',
    'tab.planner': 'Planner',

    'engine.title': 'Engine Status',
    'engine.description': 'Local Rust AXObserver + Streamable HTTP MCP',
    'engine.mcpEndpoint': 'MCP Endpoint',
    'engine.accountProvider': 'Account / Provider',
    'engine.model': 'Model',
    'engine.warmSession': 'Warm Session',
    'engine.accessibility': 'Accessibility',
    'engine.screenRecording': 'Screen Recording',
    'engine.executionMode': 'Execution Mode',
    'status.ready': 'ready',
    'status.unconfigured': 'unconfigured',
    'permission.trusted': 'Trusted',
    'permission.notTrusted': 'Not Trusted',
    'permission.granted': 'Granted',
    'permission.missing': 'Missing',

    'live.title': 'Live Action Stream',
    'live.activeRunTitle': 'Active Run · {runId}',
    'live.description': 'Real-time DSL actions dispatched by the streaming engine',
    'live.runningBadge': 'running',
    'live.startedPrefix': 'Started',
    'live.idleTitle': 'Idle',
    'live.idleDescription':
      'Invoke the `skyglide` MCP tool from any Orca agent to observe, batch-apply, or stream actions.',
    'live.stepsListLabel': 'Dispatched steps',

    'runStatus.ok': 'ok',
    'runStatus.preview': 'preview',
    'runStatus.error': 'error',
    'runStatus.failed': 'failed',
    'runStatus.aborted': 'aborted',
    'runStatus.stopped': 'stopped',
    'runStatus.skipped': 'skipped',
    'runStatus.blocked': 'blocked',

    'history.title': 'Recent Runs & Latency',
    'history.description': 'Per-stage timings (observe / first token / first input / total)',
    'history.tableLabel': 'Recent SkyGlide runs',
    'history.emptyText': 'No runs recorded yet.',
    'history.col.op': 'Op',
    'history.col.status': 'Status',
    'history.col.observe': 'Observe',
    'history.col.firstToken': '1st Tok',
    'history.col.firstInput': '1st In',
    'history.col.total': 'Total',
    'history.col.when': 'When',

    'planner.title': 'Orca Account & Streaming Planner',
    'planner.description': 'Uses your signed-in Orca CLI account directly with zero manual API key',
    'planner.providerLabel': 'Planner Provider',
    'provider.auto': 'Auto (Orca Logged-in Account)',
    'provider.antigravity-cli': 'Antigravity CLI (agy)',
    'provider.claude-cli': 'Claude CLI (claude)',
    'provider.codex-cli': 'Codex CLI (codex)',
    'provider.gemini-cli': 'Gemini CLI (gemini)',
    'provider.openai-compatible': 'OpenAI-Compatible API (BYOK)',
    'planner.detectedAccount': 'Detected Orca Account',
    'planner.notDetected': 'Not detected',
    'planner.activeProvider': 'Active Provider',
    'planner.activeModel': 'Active Model',
    'planner.warmSessionNotice': 'Warm session notice',
    'planner.warmButton': 'Pre-warm / Reset Session',
    'planner.refreshAccountsButton': 'Refresh Accounts',
    'planner.discoveredModelsLabel': 'Discovered Models',
    'planner.autoModelOption': 'Auto (Fastest: {model})',
    'planner.modelLabel': 'Planner Model',
    'planner.modelDescription':
      'Optional override. Leave empty to auto-select the fastest model for the active provider.',
    'planner.modelPlaceholder': 'Auto (e.g. gemini-4-hydrogen-low)',
    'planner.saveSettingsButton': 'Save Planner Settings',
    'planner.visionFallbackSwitch': 'Automatic Vision Fallback (empty AX / canvas)',
    'planner.yieldOnMouseMoveSwitch': 'Yield to Human on Physical Mouse Move',

    'byok.titleActive': 'OpenAI-Compatible API (BYOK)',
    'byok.titleOptional': 'Optional: OpenAI-Compatible API (BYOK / Vision)',
    'byok.descriptionActive': 'Primary SSE endpoint; API keys stay encrypted in OS Keychain',
    'byok.descriptionOptional':
      'Not required when using an Orca CLI account. Configure only for custom endpoints or pixel vision fallback.',
    'byok.baseUrlLabel': 'Planner Base URL',
    'byok.baseUrlDescription': 'OpenAI-compatible /v1 endpoint',
    'byok.apiKeyLabel': 'Planner API Key',
    'byok.apiKeyDescriptionStored':
      'Key stored in encrypted Keychain (write-only). Enter a new value to rotate.',
    'byok.apiKeyDescriptionEmpty': 'Optional. Saved via Orca secrets:own and never logged.',
    'byok.apiKeyPlaceholderStored': '•••••••• (stored)',
    'byok.apiKeyPlaceholderEmpty': 'sk-... (optional)',
    'byok.saveApiButton': 'Save API Settings',
    'byok.clearKeyButton': 'Clear Key',
    'planner.mcpFooter': 'MCP endpoint registered for agents:',

    'feedback.connectFailed': 'Failed to connect to SkyGlide worker',
    'feedback.emergencyStopTriggered': 'Emergency stop triggered',
    'feedback.abortedRun': 'Aborted active run {runId}',
    'feedback.stopAcknowledged': 'Stop signal acknowledged',
    'feedback.stopFailed': 'Stop request failed',
    'feedback.daemonState': 'Daemon state: {state}',
    'feedback.restartFailed': 'Restart failed',
    'feedback.modeUpdated': 'Default execution mode set to {mode}',
    'feedback.modeUpdateFailed': 'Failed updating mode',
    'feedback.providerUpdated': 'Planner provider switched to {provider}',
    'feedback.providerUpdateFailed': 'Failed updating planner provider',
    'feedback.warmTriggered': 'Warm planner session triggered ({state})',
    'feedback.warmFailed': 'Failed pre-warming planner session',
    'feedback.accountsRefreshed': 'Refreshed accounts ({account})',
    'feedback.accountsRefreshFailed': 'Failed refreshing accounts',
    'feedback.plannerAndKeySaved': 'Planner configuration & encrypted API key saved',
    'feedback.plannerSaved': 'Planner configuration saved',
    'feedback.plannerSaveFailed': 'Failed saving planner settings',
    'feedback.apiKeyCleared': 'Stored planner API key removed',
    'feedback.apiKeyClearFailed': 'Failed clearing API key',
    'feedback.guardrailUpdateFailed': 'Failed updating guardrail flag',

    'badge.overlay': 'overlay: {state}',
    'overlay.running': 'on',
    'overlay.stopped': 'off',
    'overlay.not_built': 'not built',
    'overlay.error': 'error',
    'overlay.onButton': 'Overlay On',
    'overlay.offButton': 'Overlay Off',
    'overlay.voicePanelButton': 'Voice Panel',
    'overlay.demoPointerButton': 'Demo Pointer',

    'quickRun.title': 'Quick Run',
    'quickRun.description': 'Dispatch a desktop goal directly in the current execution mode',
    'quickRun.inputLabel': 'Desktop instruction',
    'quickRun.inputPlaceholder': 'e.g. Scroll down 3 lines, or click Apply Changes...',
    'quickRun.runButton': 'Run',

    'voice.title': 'Voice & Offline ASR',
    'voice.description': 'Apple on-device SpeechAnalyzer or OpenAI-compatible ASR (Qwen3-ASR 0.6B / Whisper)',
    'voice.engineLabel': 'Voice Recognition Engine',
    'voice.engine.apple': 'Apple On-Device (SpeechAnalyzer)',
    'voice.engine.openai-compatible': 'OpenAI-Compatible ASR (Qwen3-ASR / Whisper)',
    'voice.baseUrlLabel': 'Speech ASR Base URL',
    'voice.baseUrlDescription': 'OpenAI-compatible /v1 endpoint serving /audio/transcriptions',
    'voice.modelLabel': 'Speech ASR Model',
    'voice.modelDescription': 'Model identifier sent to the ASR server (default: Qwen3-ASR-0.6B)',
    'voice.apiKeyLabel': 'Speech API Key',
    'voice.apiKeyDescriptionStored': 'Key stored in encrypted Keychain (write-only). Enter a new value to rotate.',
    'voice.apiKeyDescriptionEmpty': 'Optional for local servers. Stored via Orca secrets:own.',
    'voice.apiKeyPlaceholderStored': '•••••••• (stored)',
    'voice.apiKeyPlaceholderEmpty': 'Optional Bearer key',
    'voice.saveButton': 'Save Voice Settings',
    'voice.clearKeyButton': 'Clear Speech Key',

    'feedback.overlayToggled': 'Virtual pointer overlay: {state}',
    'feedback.overlayToggleFailed': 'Failed toggling overlay',
    'feedback.voicePanelOpened': 'Live Voice Island toggled',
    'feedback.voicePanelClosed': 'Live Voice Island closed',
    'feedback.voicePanelUnavailable': 'Voice Command panel unavailable (build overlay first)',
    'feedback.demoPointerSent': 'Demo virtual pointer sequence triggered',
    'feedback.demoPointerFailed': 'Failed triggering demo pointer',
    'feedback.quickRunDone': 'Quick run finished: {status} ({totalMs}ms)',
    'feedback.quickRunFailed': 'Quick run failed',
    'feedback.speechSaved': 'Voice & ASR settings saved',
    'feedback.speechAndKeySaved': 'Voice settings & encrypted Speech API key saved',
    'feedback.speechSaveFailed': 'Failed saving voice settings',
    'feedback.speechKeyCleared': 'Stored Speech API key removed',
    'feedback.speechKeyClearFailed': 'Failed clearing Speech API key',

    'approval.title': 'Pending Risk Approval',
    'approval.description': 'Confirm or deny this sensitive action before SkyGlide dispatches it',
    'approval.appLabel': 'Target App',
    'approval.actionLabel': 'Action',
    'approval.reasonLabel': 'Risk Reason',
    'approval.allowOnceButton': 'Allow Once',
    'approval.denyButton': 'Deny',
    'planner.somGridSwitch': 'Set-of-Mark visual grid (SoM) on sparse / canvas surfaces',
    'planner.interactiveApprovalSwitch': 'Interactive floating risk approval HUD',
    'feedback.approvalAllowed': 'Risky action approved once',
    'feedback.approvalDenied': 'Risky action denied',
    'feedback.approvalFailed': 'Failed responding to risk approval',

    'bootstrap.title.downloading': 'Downloading SkyGlide v{version} binaries',
    'bootstrap.title.verifying': 'Verifying SkyGlide v{version} integrity',
    'bootstrap.title.extracting': 'Installing SkyGlide v{version} binaries',
    'bootstrap.title.error': 'Binary bootstrap failed',
    'bootstrap.progressLabel': 'Binary installation progress',
    'bootstrap.stage.downloading_checksums': 'Fetching release SHA-256 manifest…',
    'bootstrap.stage.downloading_archive': 'Downloading macOS Apple Silicon bundle…',
    'bootstrap.stage.verifying_sha256': 'Verifying SHA-256 digest before extraction…',
    'bootstrap.stage.verifying_archive': 'Checking archive entries for path safety…',
    'bootstrap.stage.extracting': 'Extracting daemon and frosted overlay app…',
    'bootstrap.stage.verifying_signature': 'Verifying macOS code signatures…',
    'bootstrap.retryButton': 'Retry Download',
    'feedback.bootstrapReady': 'SkyGlide v{version} binaries installed and verified',
    'feedback.bootstrapFailed': 'Failed downloading SkyGlide binaries',

    // Voice Model Preset Hub (v1.1)
    'voice.engine.local-whisper': 'Local Whisper (Apple Metal)',
    'voice.hub.title': 'Voice Models',
    'voice.hub.description':
      'Pick a ready local ASR service, download an Apple Silicon Metal Whisper preset in one click, or connect a cloud model.',
    'voice.hub.tabLocal': 'This Mac',
    'voice.hub.tabCloud': 'Cloud',
    'voice.hub.scanButton': 'Scan local ASR services',
    'voice.hub.activeLabel': 'Active',
    'voice.hub.badge.discovered': 'Detected Locally',
    'voice.hub.badge.system': 'System Built-in',
    'voice.hub.badge.metal': 'Apple Metal',
    'voice.hub.badge.cloud': 'Cloud',
    'voice.hub.badge.custom': 'Custom',
    'voice.hub.quality.excellent': 'Excellent',
    'voice.hub.quality.good': 'Good',
    'voice.hub.quality.basic': 'Basic',
    'voice.hub.action.active': 'Active',
    'voice.hub.action.enable': 'Enable',
    'voice.hub.action.download': 'Download',
    'voice.hub.action.cancel': 'Cancel',
    'voice.hub.action.delete': 'Delete model',
    'voice.hub.action.configureKey': 'Set Key',
    'voice.hub.action.saveEnable': 'Save & Enable',
    'voice.hub.status.needsKey': 'API key needed',
    'voice.hub.progressLabel': 'Voice model download progress',
    'voice.hub.sizeZero': '0 MB',
    'voice.hub.languageLabel': 'Spoken Language',
    'voice.hub.languageHint': 'Quality ratings are scored for the selected language',
    'voice.hub.languageAuto': 'Auto-detect',
    'voice.hub.customTitle': 'Advanced / Custom OpenAI-Compatible',
    'voice.hub.customDescription': 'Manually configure a custom /v1/audio/transcriptions URL, model, or API key.',
    'voice.hub.subtitle.discovered': 'Local OpenAI-compatible ASR on port {port}',
    'voice.hub.subtitle.apple': 'macOS built-in on-device speech recognition',
    'voice.hub.subtitle.whisperLarge': '99 languages · top offline accuracy on Apple Silicon',
    'voice.hub.subtitle.whisperSmall': 'Balanced multilingual speed & accuracy',
    'voice.hub.subtitle.whisperTiny': 'Smallest fast offline download for quick trials',
    'voice.hub.subtitle.groq': 'Ultra-fast hosted Whisper Large v3 Turbo',
    'voice.hub.subtitle.openaiMini': 'High-accuracy multilingual cloud transcription',
    'voice.hub.subtitle.openaiWhisper': 'Classic OpenAI hosted Whisper API',
    'voice.hub.subtitle.custom': 'Custom /v1/audio/transcriptions endpoint',
    'feedback.voicePresetActivated': 'Voice model enabled: {name}',
    'feedback.voicePresetActivateFailed': 'Failed enabling voice model',
    'feedback.voiceDownloadStarted': 'Downloading {name}…',
    'feedback.voiceDownloadCancelled': 'Download cancelled',
    'feedback.voiceDownloadFailed': 'Voice model download failed',
    'feedback.voicePresetDeleted': 'Deleted local voice model',
    'feedback.voicePresetDeleteFailed': 'Failed deleting local voice model',
    'feedback.voiceScanDone': 'Scan complete ({count} local ASR service(s) found)',
    'feedback.voiceLanguageUpdated': 'Spoken language updated',

    // v1.2 Skydive-inspired 3-view UI & Universal Skill
    'nav.settings': 'Settings',
    'nav.back': '← Back',
    'nav.exit': 'Exit',
    'home.heroTitle': 'SkyGlide',
    'home.heroSubtitle': 'Low-latency native macOS desktop control',
    'home.enterButton': 'Enter SkyGlide Mode',
    'home.voiceFirstHint': 'Starts Live Voice Mode directly · text fallback ready',
    'home.dualTrackBadge': 'Dual-Track Ready',
    'home.openSettingsButton': 'Open Settings',
    'home.retryButton': 'Retry',
    'home.readySummary': '{voice} · {provider}',
    'home.statusReady': 'Ready',
    'home.statusNeedsSetup': 'Setup Needed',
    'home.statusStarting': 'Starting',
    'home.statusError': 'Offline',
    'active.modeLabel': 'SkyGlide Mode',
    'active.runningLabel': 'Running…',
    'active.stopButton': 'Stop (Esc×2)',
    'active.idleTitle': 'Speak or type what you want your Mac to do',
    'active.idleSubtitle': 'Voice and text work together with instant Esc×2 stop',
    'active.suggestion1': 'Open an app from the Dock',
    'active.suggestion2': 'Inspect current window elements',
    'active.composerLabel': 'SkyGlide instruction',
    'active.composerPlaceholder': 'Type a command, press Enter to run…',
    'active.voiceButton': 'Voice',
    'active.voiceTooltip': 'Toggle Live Voice Island ({preset})',
    'active.voiceLiveButton': 'Live Call',
    'active.voiceLiveTooltip': 'Live Voice Island active — click to close ({preset})',
    'active.voiceCardTitle': 'Live Voice Call',
    'active.voicePhase.connecting': 'Connecting',
    'active.voicePhase.listening': 'Listening',
    'active.voicePhase.speaking': 'Speaking',
    'active.voicePhase.transcribing': 'Transcribing',
    'active.voicePhase.executing': 'Executing',
    'active.voicePhase.muted': 'Muted',
    'active.voicePhase.error': 'Attention',
    'active.voiceWaitingSubtitle': 'Speak naturally — auto-endpoints on pause',
    'active.voiceBargeInBadge': '{count} barge-in',
    'active.windowGlowLabel': 'Active Window Glow',
    'active.windowGlowState.acting': 'Operating',
    'active.windowGlowState.observing': 'Observing',
    'active.windowGlowState.approval': 'Confirm',
    'active.handoffTitle': 'Latest Agent Handoff',
    'active.handoffDelivery.new_chat': 'New Chat',
    'active.handoffDelivery.active_chat': 'Current Chat',
    'active.handoffDelivery.session': 'Targeted Chat',
    'active.handoffScreenshotBadge': 'Screen attached',
    'active.handoffOcrBadge': 'OCR',
    'active.handoffMeta': '{agent} · {target}',
    'active.sendButton': 'Send command',
    'active.footerHint': '{voice} · Enter to run · Esc×2 stop',
    'active.runDonePill': '{status} · {totalMs}ms',
    'active.recentActivity': 'Recent activity',
    'settings.title': 'Settings',
    'settings.skillTitle': 'Universal Skill (/skyglide)',
    'settings.skillDescription':
      'Type /skyglide in any Orca agent to drive macOS directly with zero double-LLM overhead.',
    'settings.skillReadyBadge': 'Ready · Type /skyglide',
    'settings.skillNotInstalledBadge': 'Not installed',
    'settings.skillConflictBadge': 'Path conflict',
    'settings.skillInstallButton': 'Install / Update Skill',
    'settings.skillUninstallButton': 'Remove',
    'settings.skillCliReady': 'CLI ready',
    'settings.skillCliMissing': 'MCP only',
    'settings.controlTitle': 'Control & Safety',
    'settings.controlDescription':
      'Execution mode, frosted pointer overlay, and safety guardrails.',
    'settings.overlaySwitch': 'Frosted Virtual Pointer Overlay',
    'settings.languageTitle': 'Interface Language',
    'settings.languageDescription':
      'Follows Orca or macOS automatically, or pick a preferred language.',
    'settings.diagnosticsTitle': 'Diagnostics & Run History',
    'settings.diagnosticsDescription':
      'macOS permissions, daemon health, MCP endpoint, and latency telemetry.',
    'feedback.skillInstalled': '/skyglide skill installed',
    'feedback.skillUninstalled': '/skyglide skill removed',
    'feedback.skillFailed': 'Failed to update /skyglide skill',
    'active.voicePhase.thinking': 'Thinking',
    'voice.engine.cloud-realtime': 'Cloud Realtime API',
    'voice.hub.badge.realtime': 'Realtime',
    'voice.realtime.sectionTitle': 'Full-Duplex Realtime Voice (Realtime API · ~300ms)',
    'voice.realtime.sectionDescription':
      'Native speech-to-speech with server-side barge-in and direct in-process desktop tool calling.',
    'voice.realtime.sttSectionTitle': 'Cloud Speech-to-Text (STT)',
    'voice.realtime.audioOutputSwitch': 'AI Voice Reply Playback',
    'voice.realtime.audioOutputHint':
      'On: spoken replies + live subtitles. Off: silent subtitles + fast desktop execution.',
    'voice.realtime.status.active': 'Active',
    'voice.realtime.status.ready': 'Ready',
    'voice.realtime.status.needsKey': 'Key Required',
    'voice.realtime.provider.qwenName': 'Qwen-Omni Realtime (Alibaba DashScope)',
    'voice.realtime.provider.qwenSubtitle': 'Direct mainland access · Best Chinese & bilingual voice',
    'voice.realtime.provider.qwenHighlight': 'Mainland Direct · Best Chinese',
    'voice.realtime.provider.geminiName': 'Google Gemini Live',
    'voice.realtime.provider.geminiSubtitle': 'Ultra-low-cost multimodal native audio full-duplex',
    'voice.realtime.provider.geminiHighlight': 'Multimodal · Lowest Cost',
    'voice.realtime.provider.openaiName': 'OpenAI Realtime',
    'voice.realtime.provider.openaiSubtitle': 'Flagship full-duplex speech & desktop tool calling',
    'voice.realtime.provider.openaiHighlight': 'Flagship Tool Calling',
    'voice.realtime.apiKeyLabel': 'API Key (OS Keychain)',
    'voice.realtime.apiKeyPlaceholderEmpty': 'Paste API key (stored encrypted in OS Keychain)',
    'voice.realtime.apiKeyPlaceholderStored': 'Saved in OS Keychain (enter new key to replace)',
    'voice.realtime.advancedTitle': 'Voice Options',
    'voice.realtime.voiceLabel': 'Voice',
    'voice.realtime.modelLabel': 'Model ID',
    'voice.realtime.modelPlaceholder': 'Enter any official or relay model ID',
    'voice.realtime.endpointLabel': 'WebSocket Endpoint',
    'voice.realtime.baseUrlLabel': 'Base URL',
    'voice.realtime.baseUrlHint':
      'Supports https://.../v1 relay URLs (auto-converted to wss://.../v1/realtime).',
    'voice.realtime.resetUrlButton': 'Reset',
    'voice.realtime.saveEnableButton': 'Save & Enable',
    'voice.realtime.clearKeyButton': 'Clear Key',
    'feedback.realtimeSaved': 'Realtime voice updated: {name}',
    'feedback.realtimeKeyCleared': 'Cleared API key for {name}',
    'feedback.realtimeFailed': 'Failed updating realtime voice configuration',
    'feedback.realtimeModelSwitched': 'Switched model to {model}',
    'settings.tab.voice': 'Voice',
    'settings.tab.engine': 'Engine',
    'settings.tab.system': 'System',
    'settings.engine.modeTitle': 'Execution Mode',
    'settings.engine.dualTrackNote': 'Agent /skyglide defaults to silent background mode.',
    'settings.engine.plannerTitle': 'Streaming Planner',
    'settings.engine.customApiTitle': 'Custom Planner API',
    'settings.engine.safetyTitle': 'Control & Safety Options',
    'settings.system.permissionsTitle': 'macOS Permissions',
    'settings.system.accessibilityShort': 'Accessibility',
    'settings.system.screenShort': 'Screen',
    'settings.system.micShort': 'Mic',
    'settings.system.micOnDemand': 'On demand',
    'settings.system.permissionsMissingHint':
      'Grant missing permissions in macOS System Settings, then refresh.',
    'settings.system.refreshPermissions': 'Refresh permissions',
    'settings.system.diagnosticsTitle': 'Diagnostics & Maintenance',
    'settings.system.versionLabel': 'Version',
    'settings.system.skillCompactTitle': 'Universal Skill (/skyglide)',
    'settings.system.skillCompactInstall': 'Sync',
    'voice.hub.tabCloudShort': 'Live Cloud',
    'voice.hub.tabLocalShort': 'Local Offline',
    'voice.hub.sttDisclosureTitle': 'Cloud Speech-to-Text (STT)',
    'voice.realtime.switchEnableButton': 'Switch',
    'voice.realtime.saveUpdateButton': 'Save',
    'voice.realtime.activeButton': 'Active',
    'voice.realtime.advancedSummary': 'Advanced · {host} · {voice}',
    'voice.realtime.advancedSummaryDefault': 'Advanced · {voice}',
    'voice.realtime.status.notConfigured': 'Not set',
    'voice.realtime.apiKeyPlaceholderEmptyShort': 'Paste API key',
    'voice.realtime.apiKeyPlaceholderStoredShort': 'Saved (leave blank)',
    'voice.realtime.officialHost': 'Official'
  },

  'zh-CN': {
    'language.label': '语言',
    'language.auto': '自动',

    'loading.connecting': '正在连接 SkyGlide 引擎',
    'action.emergencyStop': '紧急停止',
    'action.restart': '重启',

    'daemon.starting': '启动中',
    'daemon.running': '运行中',
    'daemon.stopped': '已停止',
    'daemon.binary_missing': '缺少程序',
    'daemon.error': '错误',

    'mode.preview': '预览',
    'mode.background': '后台',
    'mode.drive': '驱动',
    'mode.option.preview': '预览（安全演练）',
    'mode.option.background': '后台（仅 AX）',
    'mode.option.drive': '驱动（完整输入）',

    'badge.session': '会话：{state}',
    'warm.disabled': '已禁用',
    'warm.cold': '未预热',
    'warm.warming': '预热中',
    'warm.warm': '已预热',
    'warm.busy': '忙碌',
    'warm.error': '异常',
    'warm.withTurnsOne': '{state}（{count} 轮）',
    'warm.withTurnsFew': '{state}（{count} 轮）',
    'warm.withTurnsMany': '{state}（{count} 轮）',

    'callout.daemonNotice': '引擎提示',
    'callout.accessibilityTitle': '需要 macOS 辅助功能权限',
    'callout.accessibilityBody':
      '请在“系统设置”中为 Orca / skyglide-daemon 开启辅助功能权限，以检查并操控应用。',

    'tabs.label': 'SkyGlide 功能区',
    'tab.live': '实时',
    'tab.history': '历史',
    'tab.planner': '规划器',

    'engine.title': '引擎状态',
    'engine.description': '本地 Rust AXObserver + 流式 HTTP MCP',
    'engine.mcpEndpoint': 'MCP 端点',
    'engine.accountProvider': '账号 / 服务商',
    'engine.model': '模型',
    'engine.warmSession': '预热会话',
    'engine.accessibility': '辅助功能',
    'engine.screenRecording': '屏幕录制',
    'engine.executionMode': '执行模式',
    'status.ready': '就绪',
    'status.unconfigured': '未配置',
    'permission.trusted': '已信任',
    'permission.notTrusted': '未信任',
    'permission.granted': '已授权',
    'permission.missing': '未授权',

    'live.title': '实时操作流',
    'live.activeRunTitle': '运行中 · {runId}',
    'live.description': '流式引擎实时下发的 DSL 操作记录',
    'live.runningBadge': '运行中',
    'live.startedPrefix': '开始于',
    'live.idleTitle': '空闲',
    'live.idleDescription':
      '在任意 Orca 智能体中调用 `skyglide` MCP 工具，即可观测、批量应用或流式执行操作。',
    'live.stepsListLabel': '已下发步骤',

    'runStatus.ok': '成功',
    'runStatus.preview': '预览',
    'runStatus.error': '错误',
    'runStatus.failed': '失败',
    'runStatus.aborted': '已中止',
    'runStatus.stopped': '已停止',
    'runStatus.skipped': '已跳过',
    'runStatus.blocked': '已拦截',

    'history.title': '近期运行与延迟',
    'history.description': '各阶段耗时（观测 / 首字 / 首输入 / 总计）',
    'history.tableLabel': '近期 SkyGlide 运行记录',
    'history.emptyText': '暂无运行记录。',
    'history.col.op': '操作',
    'history.col.status': '状态',
    'history.col.observe': '观测',
    'history.col.firstToken': '首字',
    'history.col.firstInput': '首输入',
    'history.col.total': '总耗时',
    'history.col.when': '时间',

    'planner.title': 'Orca 账号与流式规划器',
    'planner.description': '直接使用已登录的 Orca CLI 账号，无需手动配置 API 密钥',
    'planner.providerLabel': '规划服务商',
    'provider.auto': '自动（Orca 已登录账号）',
    'provider.antigravity-cli': 'Antigravity CLI (agy)',
    'provider.claude-cli': 'Claude CLI (claude)',
    'provider.codex-cli': 'Codex CLI (codex)',
    'provider.gemini-cli': 'Gemini CLI (gemini)',
    'provider.openai-compatible': 'OpenAI 兼容 API（BYOK）',
    'planner.detectedAccount': '检测到的 Orca 账号',
    'planner.notDetected': '未检测到',
    'planner.activeProvider': '当前服务商',
    'planner.activeModel': '当前模型',
    'planner.warmSessionNotice': '预热会话提示',
    'planner.warmButton': '预热 / 重置会话',
    'planner.refreshAccountsButton': '刷新账号',
    'planner.discoveredModelsLabel': '已发现模型',
    'planner.autoModelOption': '自动（最快：{model}）',
    'planner.modelLabel': '规划模型',
    'planner.modelDescription': '可选覆盖项。留空则自动选择当前服务商最快的模型。',
    'planner.modelPlaceholder': '自动（如 gemini-4-hydrogen-low）',
    'planner.saveSettingsButton': '保存规划设置',
    'planner.visionFallbackSwitch': '自动视觉回退（AX 为空或画布场景）',
    'planner.yieldOnMouseMoveSwitch': '检测到物理移动鼠标时立即让权',

    'byok.titleActive': 'OpenAI 兼容 API（BYOK）',
    'byok.titleOptional': '可选：OpenAI 兼容 API（BYOK / 视觉回退）',
    'byok.descriptionActive': '主 SSE 端点；API 密钥加密保存在系统钥匙串中',
    'byok.descriptionOptional': '使用 Orca CLI 账号时无需配置。仅用于自定义端点或纯视觉回退。',
    'byok.baseUrlLabel': 'API 基础地址',
    'byok.baseUrlDescription': 'OpenAI 兼容的 /v1 端点',
    'byok.apiKeyLabel': 'API 密钥',
    'byok.apiKeyDescriptionStored': '密钥已加密存入系统钥匙串（仅写）。输入新值即可轮换。',
    'byok.apiKeyDescriptionEmpty': '可选。通过 Orca secrets:own 加密保存，绝不写入日志。',
    'byok.apiKeyPlaceholderStored': '••••••••（已保存）',
    'byok.apiKeyPlaceholderEmpty': 'sk-...（可选）',
    'byok.saveApiButton': '保存 API 设置',
    'byok.clearKeyButton': '清除密钥',
    'planner.mcpFooter': '已为智能体注册 MCP 端点：',

    'feedback.connectFailed': '无法连接到 SkyGlide 后台服务',
    'feedback.emergencyStopTriggered': '已触发紧急停止',
    'feedback.abortedRun': '已中止运行任务 {runId}',
    'feedback.stopAcknowledged': '已确认停止信号',
    'feedback.stopFailed': '停止请求失败',
    'feedback.daemonState': '引擎状态：{state}',
    'feedback.restartFailed': '重启失败',
    'feedback.modeUpdated': '默认执行模式已切换为 {mode}',
    'feedback.modeUpdateFailed': '更新执行模式失败',
    'feedback.providerUpdated': '规划服务商已切换为 {provider}',
    'feedback.providerUpdateFailed': '更新规划服务商失败',
    'feedback.warmTriggered': '已触发规划器预热（{state}）',
    'feedback.warmFailed': '预热规划器会话失败',
    'feedback.accountsRefreshed': '已刷新账号（{account}）',
    'feedback.accountsRefreshFailed': '刷新账号失败',
    'feedback.plannerAndKeySaved': '已保存规划设置与加密 API 密钥',
    'feedback.plannerSaved': '已保存规划设置',
    'feedback.plannerSaveFailed': '保存规划设置失败',
    'feedback.apiKeyCleared': '已移除保存的 API 密钥',
    'feedback.apiKeyClearFailed': '清除 API 密钥失败',
    'feedback.guardrailUpdateFailed': '更新安全开关失败',

    'badge.overlay': '浮层：{state}',
    'overlay.running': '运行中',
    'overlay.stopped': '已关闭',
    'overlay.not_built': '未构建',
    'overlay.error': '异常',
    'overlay.onButton': '开启浮层',
    'overlay.offButton': '关闭浮层',
    'overlay.voicePanelButton': '语音面板',
    'overlay.demoPointerButton': '演示指针',

    'quickRun.title': '快速执行',
    'quickRun.description': '在当前执行模式下直接下发桌面操作指令',
    'quickRun.inputLabel': '桌面指令',
    'quickRun.inputPlaceholder': '例如：向下滚动 3 行，或把项目名改为 SkyGlide...',
    'quickRun.runButton': '执行',

    'voice.title': '语音与离线 ASR',
    'voice.description': '支持 Apple 本地 SpeechAnalyzer 或 OpenAI 兼容 ASR（Qwen3-ASR 0.6B / Whisper）',
    'voice.engineLabel': '语音识别引擎',
    'voice.engine.apple': 'Apple 本地离线（SpeechAnalyzer）',
    'voice.engine.openai-compatible': 'OpenAI 兼容 ASR（Qwen3-ASR / Whisper）',
    'voice.baseUrlLabel': '语音 ASR 基础地址',
    'voice.baseUrlDescription': '提供 /audio/transcriptions 的 OpenAI 兼容 /v1 地址',
    'voice.modelLabel': '语音 ASR 模型',
    'voice.modelDescription': '发送到 ASR 服务的模型名（默认：Qwen3-ASR-0.6B）',
    'voice.apiKeyLabel': '语音 API 密钥',
    'voice.apiKeyDescriptionStored': '密钥已加密保存于系统钥匙串（仅写）。输入新值即可更换。',
    'voice.apiKeyDescriptionEmpty': '本地服务可选。通过 Orca secrets:own 加密保存。',
    'voice.apiKeyPlaceholderStored': '••••••••（已保存）',
    'voice.apiKeyPlaceholderEmpty': '可选 Bearer 密钥',
    'voice.saveButton': '保存语音设置',
    'voice.clearKeyButton': '清除语音密钥',

    'feedback.overlayToggled': '虚拟指针浮层：{state}',
    'feedback.overlayToggleFailed': '切换浮层失败',
    'feedback.voicePanelOpened': '已切换实时语音岛',
    'feedback.voicePanelClosed': '已关闭实时语音岛',
    'feedback.voicePanelUnavailable': '语音面板不可用（请先构建浮层应用）',
    'feedback.demoPointerSent': '已触发虚拟指针演示',
    'feedback.demoPointerFailed': '触发虚拟指针演示失败',
    'feedback.quickRunDone': '快速执行完成：{status}（{totalMs}ms）',
    'feedback.quickRunFailed': '快速执行失败',
    'feedback.speechSaved': '已保存语音与 ASR 设置',
    'feedback.speechAndKeySaved': '已保存语音设置与加密语音密钥',
    'feedback.speechSaveFailed': '保存语音设置失败',
    'feedback.speechKeyCleared': '已移除保存的语音 API 密钥',
    'feedback.speechKeyClearFailed': '清除语音 API 密钥失败',

    'approval.title': '待确认风险操作',
    'approval.description': '请在 SkyGlide 执行此敏感操作前选择允许或拒绝',
    'approval.appLabel': '目标应用',
    'approval.actionLabel': '操作内容',
    'approval.reasonLabel': '风险原因',
    'approval.allowOnceButton': '允许一次',
    'approval.denyButton': '拒绝',
    'planner.somGridSwitch': '在稀疏 / 画布界面启用 Set-of-Mark (SoM) 视觉网格标注',
    'planner.interactiveApprovalSwitch': '启用悬浮风险操作交互确认 HUD',
    'feedback.approvalAllowed': '已允许本次风险操作',
    'feedback.approvalDenied': '已拒绝该风险操作',
    'feedback.approvalFailed': '响应风险操作确认失败',

    'bootstrap.title.downloading': '正在下载 SkyGlide v{version} 二进制组件',
    'bootstrap.title.verifying': '正在校验 SkyGlide v{version} 完整性',
    'bootstrap.title.extracting': '正在安装 SkyGlide v{version} 二进制组件',
    'bootstrap.title.error': '自动下载二进制组件失败',
    'bootstrap.progressLabel': '二进制安装进度',
    'bootstrap.stage.downloading_checksums': '正在获取发行版 SHA-256 校验清单…',
    'bootstrap.stage.downloading_archive': '正在下载 macOS Apple Silicon 预编译包…',
    'bootstrap.stage.verifying_sha256': '正在解压前校验 SHA-256 摘要…',
    'bootstrap.stage.verifying_archive': '正在检查压缩包路径安全性…',
    'bootstrap.stage.extracting': '正在解压后台引擎与毛玻璃浮层应用…',
    'bootstrap.stage.verifying_signature': '正在验证 macOS 代码签名…',
    'bootstrap.retryButton': '重试下载',
    'feedback.bootstrapReady': 'SkyGlide v{version} 二进制组件已安装并通过校验',
    'feedback.bootstrapFailed': '下载 SkyGlide 二进制组件失败',

    // Voice Model Preset Hub (v1.1)
    'voice.engine.local-whisper': '本地 Whisper（Apple Metal）',
    'voice.hub.title': '语音模型',
    'voice.hub.description':
      '自动发现本机语音服务，一键下载 Apple Silicon Metal 离线 Whisper 预设，或直接选用云端模型。',
    'voice.hub.tabLocal': '这台电脑',
    'voice.hub.tabCloud': '云端',
    'voice.hub.scanButton': '扫描本机语音服务',
    'voice.hub.activeLabel': '当前启用',
    'voice.hub.badge.discovered': '本机已发现',
    'voice.hub.badge.system': '系统内置',
    'voice.hub.badge.metal': 'Apple Metal',
    'voice.hub.badge.cloud': '云端',
    'voice.hub.badge.custom': '自定义',
    'voice.hub.quality.excellent': '极佳',
    'voice.hub.quality.good': '良好',
    'voice.hub.quality.basic': '基础',
    'voice.hub.action.active': '已启用',
    'voice.hub.action.enable': '启用',
    'voice.hub.action.download': '下载',
    'voice.hub.action.cancel': '取消',
    'voice.hub.action.delete': '删除模型',
    'voice.hub.action.configureKey': '填 Key',
    'voice.hub.action.saveEnable': '保存并启用',
    'voice.hub.status.needsKey': '需填 API Key',
    'voice.hub.progressLabel': '语音模型下载进度',
    'voice.hub.sizeZero': '0 MB',
    'voice.hub.languageLabel': '语音语言',
    'voice.hub.languageHint': '质量评级按所选语言评估',
    'voice.hub.languageAuto': '自动检测',
    'voice.hub.customTitle': '高级 / 自定义 OpenAI 兼容接口',
    'voice.hub.customDescription': '手动填写自定义 /v1/audio/transcriptions 地址、模型名或密钥。',
    'voice.hub.subtitle.discovered': '已自动发现本机端口 {port} 语音服务',
    'voice.hub.subtitle.apple': 'macOS 系统内置端侧语音识别，免下载',
    'voice.hub.subtitle.whisperLarge': '99 种语言 · Apple Silicon 离线高准确度',
    'voice.hub.subtitle.whisperSmall': '速度与多语种准确度均衡',
    'voice.hub.subtitle.whisperTiny': '体积最小，适合快速体验离线识别',
    'voice.hub.subtitle.groq': 'Groq 极速云端 Whisper Large v3 Turbo',
    'voice.hub.subtitle.openaiMini': 'OpenAI 高精度多语种云端转写',
    'voice.hub.subtitle.openaiWhisper': '经典 OpenAI 云端 Whisper 接口',
    'voice.hub.subtitle.custom': '自定义 /v1/audio/transcriptions 兼容接口',
    'feedback.voicePresetActivated': '已启用语音模型：{name}',
    'feedback.voicePresetActivateFailed': '启用语音模型失败',
    'feedback.voiceDownloadStarted': '正在下载 {name}…',
    'feedback.voiceDownloadCancelled': '已取消模型下载',
    'feedback.voiceDownloadFailed': '下载语音模型失败',
    'feedback.voicePresetDeleted': '已删除本地语音模型',
    'feedback.voicePresetDeleteFailed': '删除本地语音模型失败',
    'feedback.voiceScanDone': '扫描完成（发现 {count} 个本机语音服务）',
    'feedback.voiceLanguageUpdated': '已更新语音识别语言',

    // v1.2 Skydive-inspired 3-view UI & Universal Skill
    'nav.settings': '设置',
    'nav.back': '← 返回',
    'nav.exit': '退出',
    'home.heroTitle': 'SkyGlide',
    'home.heroSubtitle': '低延迟原生 macOS 桌面操控',
    'home.enterButton': '进入 SkyGlide 模式',
    'home.voiceFirstHint': '点击即刻开启实时语音模式 · 保留文字指令兜底',
    'home.dualTrackBadge': '双轨静音就绪',
    'home.openSettingsButton': '打开设置',
    'home.retryButton': '重试',
    'home.readySummary': '{voice} · {provider}',
    'home.statusReady': '已就绪',
    'home.statusNeedsSetup': '需要授权',
    'home.statusStarting': '启动中',
    'home.statusError': '离线',
    'active.modeLabel': 'SkyGlide 模式',
    'active.runningLabel': '正在执行…',
    'active.stopButton': '停止 (Esc×2)',
    'active.idleTitle': '说出或输入你想让电脑做的事',
    'active.idleSubtitle': '语音与文字双模操控，双击 Esc 随时急停',
    'active.suggestion1': '打开程序坞里的应用',
    'active.suggestion2': '查看当前窗口元素',
    'active.composerLabel': 'SkyGlide 指令',
    'active.composerPlaceholder': '输入指令，按回车执行…',
    'active.voiceButton': '语音',
    'active.voiceTooltip': '开启实时语音岛（{preset}）',
    'active.voiceLiveButton': '实时通话中',
    'active.voiceLiveTooltip': '实时语音岛已开启，点击关闭（{preset}）',
    'active.voiceCardTitle': '实时语音通话',
    'active.voicePhase.connecting': '连接中',
    'active.voicePhase.listening': '正在聆听',
    'active.voicePhase.speaking': '正在说话',
    'active.voicePhase.transcribing': '正在转写',
    'active.voicePhase.executing': '正在执行',
    'active.voicePhase.muted': '已静音',
    'active.voicePhase.error': '需要注意',
    'active.voiceWaitingSubtitle': '自然说话即可，停顿后自动断句并执行',
    'active.voiceBargeInBadge': '打断 {count} 次',
    'active.windowGlowLabel': '活跃窗口光晕',
    'active.windowGlowState.acting': '正在操作',
    'active.windowGlowState.observing': '正在观察',
    'active.windowGlowState.approval': '等待确认',
    'active.handoffTitle': '最近转交 Orca Agent',
    'active.handoffDelivery.new_chat': '新建对话',
    'active.handoffDelivery.active_chat': '当前对话',
    'active.handoffDelivery.session': '指定对话',
    'active.handoffScreenshotBadge': '已附截图',
    'active.handoffOcrBadge': 'OCR',
    'active.handoffMeta': '{agent} · {target}',
    'active.sendButton': '发送指令',
    'active.footerHint': '{voice} · 回车执行 · 双击 Esc 急停',
    'active.runDonePill': '{status} · {totalMs}ms',
    'active.recentActivity': '最近执行',
    'settings.title': '设置',
    'settings.skillTitle': '通用 Skill（/skyglide）',
    'settings.skillDescription':
      '在任意 Orca 智能体输入框键入 /skyglide 即可直连操控 macOS，零双重模型嵌套。',
    'settings.skillReadyBadge': '已就绪 · 输入 /skyglide 即可使用',
    'settings.skillNotInstalledBadge': '未安装',
    'settings.skillConflictBadge': '路径冲突',
    'settings.skillInstallButton': '安装 / 更新 Skill',
    'settings.skillUninstallButton': '移除',
    'settings.skillCliReady': 'CLI 已就绪',
    'settings.skillCliMissing': '仅 MCP',
    'settings.controlTitle': '操控与安全',
    'settings.controlDescription': '默认执行模式、毛玻璃虚拟指针浮层与安全护栏。',
    'settings.overlaySwitch': '毛玻璃虚拟指针浮层',
    'settings.languageTitle': '界面语言',
    'settings.languageDescription': '默认跟随 Orca 或 macOS 系统语言，也可手动指定。',
    'settings.diagnosticsTitle': '高级诊断与历史',
    'settings.diagnosticsDescription': 'macOS 权限状态、引擎健康度、MCP 端点与耗时明细。',
    'feedback.skillInstalled': '已安装 /skyglide 通用 Skill',
    'feedback.skillUninstalled': '已移除 /skyglide 通用 Skill',
    'feedback.skillFailed': '更新 /skyglide Skill 失败',
    'active.voicePhase.thinking': '正在思考',
    'voice.engine.cloud-realtime': '云端实时通话 API',
    'voice.hub.badge.realtime': '实时通话',
    'voice.realtime.sectionTitle': '全双工实时通话 (Realtime API · ~300ms)',
    'voice.realtime.sectionDescription':
      '端到端语音对话，支持原生打断与 Rust 进程内零延迟桌面工具调用。',
    'voice.realtime.sttSectionTitle': '云端语音转写 (STT)',
    'voice.realtime.audioOutputSwitch': 'AI 语音播报回复',
    'voice.realtime.audioOutputHint':
      '开启：全双工语音播报 + 实时字幕；关闭：静默字幕 + 极速桌面执行。',
    'voice.realtime.status.active': '已启用',
    'voice.realtime.status.ready': '就绪',
    'voice.realtime.status.needsKey': '需填写 Key',
    'voice.realtime.provider.qwenName': 'Qwen-Omni Realtime (阿里百炼)',
    'voice.realtime.provider.qwenSubtitle': '国内直连 · 中文及中英双语体验最佳',
    'voice.realtime.provider.qwenHighlight': '国内直连 · 中文最强',
    'voice.realtime.provider.geminiName': 'Google Gemini Live',
    'voice.realtime.provider.geminiSubtitle': '原生多模态音频全双工 · 成本最低',
    'voice.realtime.provider.geminiHighlight': '极速多模态 · 成本最低',
    'voice.realtime.provider.openaiName': 'OpenAI Realtime',
    'voice.realtime.provider.openaiSubtitle': '旗舰全双工语音与桌面工具调用能力',
    'voice.realtime.provider.openaiHighlight': '工具调用天花板',
    'voice.realtime.apiKeyLabel': 'API Key（系统钥匙串加密存储）',
    'voice.realtime.apiKeyPlaceholderEmpty': '输入 API Key（安全保存在系统钥匙串）',
    'voice.realtime.apiKeyPlaceholderStored': '已保存在钥匙串（留空沿用或输入新 Key 覆盖）',
    'voice.realtime.advancedTitle': '播报音色选项',
    'voice.realtime.voiceLabel': '播报音色',
    'voice.realtime.modelLabel': '模型 ID',
    'voice.realtime.modelPlaceholder': '输入官方或中转站支持的模型 ID',
    'voice.realtime.endpointLabel': 'WebSocket 地址',
    'voice.realtime.baseUrlLabel': '接口地址 (Base URL)',
    'voice.realtime.baseUrlHint':
      '支持 https://.../v1 中转站地址（将自动转换为 wss://.../v1/realtime）。',
    'voice.realtime.resetUrlButton': '恢复默认',
    'voice.realtime.saveEnableButton': '保存并启用',
    'voice.realtime.clearKeyButton': '清除 Key',
    'feedback.realtimeSaved': '已保存并启用实时语音：{name}',
    'feedback.realtimeKeyCleared': '已清除 {name} 的 API Key',
    'feedback.realtimeFailed': '更新实时语音配置失败',
    'feedback.realtimeModelSwitched': '已切换模型：{model}',
    'settings.tab.voice': '语音',
    'settings.tab.engine': '执行',
    'settings.tab.system': '系统',
    'settings.engine.modeTitle': '执行模式',
    'settings.engine.dualTrackNote': 'Agent /skyglide 默认走后台不抢屏模式。',
    'settings.engine.plannerTitle': '流式规划器',
    'settings.engine.customApiTitle': '自定义规划 API',
    'settings.engine.safetyTitle': '操控与安全选项',
    'settings.system.permissionsTitle': 'macOS 权限',
    'settings.system.accessibilityShort': '辅助功能',
    'settings.system.screenShort': '屏幕录制',
    'settings.system.micShort': '麦克风',
    'settings.system.micOnDemand': '按需授权',
    'settings.system.permissionsMissingHint':
      '请在 macOS 系统设置中授予缺失权限后点击刷新。',
    'settings.system.refreshPermissions': '刷新权限',
    'settings.system.diagnosticsTitle': '诊断与维护',
    'settings.system.versionLabel': '版本',
    'settings.system.skillCompactTitle': '通用 Skill (/skyglide)',
    'settings.system.skillCompactInstall': '安装 / 同步',
    'voice.hub.tabCloudShort': '实时云端',
    'voice.hub.tabLocalShort': '本机离线',
    'voice.hub.sttDisclosureTitle': '云端语音转写 (STT)',
    'voice.realtime.switchEnableButton': '切换启用',
    'voice.realtime.saveUpdateButton': '保存更新',
    'voice.realtime.activeButton': '已启用',
    'voice.realtime.advancedSummary': '高级设置 · {host} · {voice}',
    'voice.realtime.advancedSummaryDefault': '高级设置 · {voice}',
    'voice.realtime.status.notConfigured': '未配置',
    'voice.realtime.apiKeyPlaceholderEmptyShort': '粘贴 API Key',
    'voice.realtime.apiKeyPlaceholderStoredShort': '已保存（留空沿用）',
    'voice.realtime.officialHost': '官方默认'
  },

  'zh-TW': {
    'language.label': '語言',
    'language.auto': '自動',

    'loading.connecting': '正在連線至 SkyGlide 引擎',
    'action.emergencyStop': '緊急停止',
    'action.restart': '重啟',

    'daemon.starting': '啟動中',
    'daemon.running': '執行中',
    'daemon.stopped': '已停止',
    'daemon.binary_missing': '缺少程式',
    'daemon.error': '錯誤',

    'mode.preview': '預覽',
    'mode.background': '背景',
    'mode.drive': '驅動',
    'mode.option.preview': '預覽（安全演練）',
    'mode.option.background': '背景（僅 AX）',
    'mode.option.drive': '驅動（完整輸入）',

    'badge.session': '工作階段：{state}',
    'warm.disabled': '已停用',
    'warm.cold': '未預熱',
    'warm.warming': '預熱中',
    'warm.warm': '已預熱',
    'warm.busy': '忙碌中',
    'warm.error': '異常',
    'warm.withTurnsOne': '{state}（{count} 輪）',
    'warm.withTurnsFew': '{state}（{count} 輪）',
    'warm.withTurnsMany': '{state}（{count} 輪）',

    'callout.daemonNotice': '引擎通知',
    'callout.accessibilityTitle': '需要 macOS 輔助使用權限',
    'callout.accessibilityBody':
      '請至「系統設定」為 Orca / skyglide-daemon 開啟輔助使用權限，以便檢視及操作應用程式。',

    'tabs.label': 'SkyGlide 頁籤',
    'tab.live': '即時',
    'tab.history': '歷史紀錄',
    'tab.planner': '規劃器',

    'engine.title': '引擎狀態',
    'engine.description': '本機 Rust AXObserver + 串流 HTTP MCP',
    'engine.mcpEndpoint': 'MCP 端點',
    'engine.accountProvider': '帳號 / 服務商',
    'engine.model': '模型',
    'engine.warmSession': '預熱工作階段',
    'engine.accessibility': '輔助使用',
    'engine.screenRecording': '螢幕錄製',
    'engine.executionMode': '執行模式',
    'status.ready': '就緒',
    'status.unconfigured': '未設定',
    'permission.trusted': '已信任',
    'permission.notTrusted': '未信任',
    'permission.granted': '已授權',
    'permission.missing': '未授權',

    'live.title': '即時動作串流',
    'live.activeRunTitle': '執行中 · {runId}',
    'live.description': '串流引擎即時派發的 DSL 動作紀錄',
    'live.runningBadge': '執行中',
    'live.startedPrefix': '開始於',
    'live.idleTitle': '閒置中',
    'live.idleDescription':
      '從任何 Orca 代理呼叫 `skyglide` MCP 工具，即可觀測、批次套用或串流執行動作。',
    'live.stepsListLabel': '已派發步驟',

    'runStatus.ok': '成功',
    'runStatus.preview': '預覽',
    'runStatus.error': '錯誤',
    'runStatus.failed': '失敗',
    'runStatus.aborted': '已中止',
    'runStatus.stopped': '已停止',
    'runStatus.skipped': '已略過',
    'runStatus.blocked': '已攔截',

    'history.title': '近期執行與延遲',
    'history.description': '各階段耗時（觀測 / 首字 / 首輸入 / 總計）',
    'history.tableLabel': '近期 SkyGlide 執行紀錄',
    'history.emptyText': '尚無執行紀錄。',
    'history.col.op': '操作',
    'history.col.status': '狀態',
    'history.col.observe': '觀測',
    'history.col.firstToken': '首字',
    'history.col.firstInput': '首輸入',
    'history.col.total': '總耗時',
    'history.col.when': '時間',

    'planner.title': 'Orca 帳號與串流規劃器',
    'planner.description': '直接使用已登入的 Orca CLI 帳號，無須手動輸入 API 金鑰',
    'planner.providerLabel': '規劃服務商',
    'provider.auto': '自動（Orca 已登入帳號）',
    'provider.antigravity-cli': 'Antigravity CLI (agy)',
    'provider.claude-cli': 'Claude CLI (claude)',
    'provider.codex-cli': 'Codex CLI (codex)',
    'provider.gemini-cli': 'Gemini CLI (gemini)',
    'provider.openai-compatible': 'OpenAI 相容 API（BYOK）',
    'planner.detectedAccount': '偵測到的 Orca 帳號',
    'planner.notDetected': '未偵測到',
    'planner.activeProvider': '使用中服務商',
    'planner.activeModel': '使用中模型',
    'planner.warmSessionNotice': '預熱工作階段通知',
    'planner.warmButton': '預熱 / 重設工作階段',
    'planner.refreshAccountsButton': '重新整理帳號',
    'planner.discoveredModelsLabel': '已探索模型',
    'planner.autoModelOption': '自動（最快：{model}）',
    'planner.modelLabel': '規劃模型',
    'planner.modelDescription': '選用覆寫設定。留空將自動選取目前服務商最快的模型。',
    'planner.modelPlaceholder': '自動（例：gemini-4-hydrogen-low）',
    'planner.saveSettingsButton': '儲存規劃設定',
    'planner.visionFallbackSwitch': '自動視覺回退（AX 為空或畫布）',
    'planner.yieldOnMouseMoveSwitch': '實體滑鼠移動時立即交還控制權',

    'byok.titleActive': 'OpenAI 相容 API（BYOK）',
    'byok.titleOptional': '選用：OpenAI 相容 API（BYOK / 視覺）',
    'byok.descriptionActive': '主要 SSE 端點；API 金鑰會加密儲存於系統鑰匙圈',
    'byok.descriptionOptional': '使用 Orca CLI 帳號時無須設定。僅於自訂端點或純視覺回退時設定。',
    'byok.baseUrlLabel': 'API 基底網址',
    'byok.baseUrlDescription': 'OpenAI 相容的 /v1 端點',
    'byok.apiKeyLabel': 'API 金鑰',
    'byok.apiKeyDescriptionStored': '金鑰已加密儲存於鑰匙圈（唯寫）。輸入新值即可輪換。',
    'byok.apiKeyDescriptionEmpty': '選用。透過 Orca secrets:own 安全儲存，絕不寫入日誌。',
    'byok.apiKeyPlaceholderStored': '••••••••（已儲存）',
    'byok.apiKeyPlaceholderEmpty': 'sk-...（選用）',
    'byok.saveApiButton': '儲存 API 設定',
    'byok.clearKeyButton': '清除金鑰',
    'planner.mcpFooter': '已為代理註冊 MCP 端點：',

    'feedback.connectFailed': '無法連線至 SkyGlide 背景服務',
    'feedback.emergencyStopTriggered': '已觸發緊急停止',
    'feedback.abortedRun': '已中止執行任務 {runId}',
    'feedback.stopAcknowledged': '已確認停止訊號',
    'feedback.stopFailed': '停止請求失敗',
    'feedback.daemonState': '引擎狀態：{state}',
    'feedback.restartFailed': '重啟失敗',
    'feedback.modeUpdated': '預設執行模式已設為 {mode}',
    'feedback.modeUpdateFailed': '更新執行模式失敗',
    'feedback.providerUpdated': '規劃服務商已切換為 {provider}',
    'feedback.providerUpdateFailed': '更新規劃服務商失敗',
    'feedback.warmTriggered': '已觸發規劃器預熱（{state}）',
    'feedback.warmFailed': '預熱規劃器工作階段失敗',
    'feedback.accountsRefreshed': '已重新整理帳號（{account}）',
    'feedback.accountsRefreshFailed': '重新整理帳號失敗',
    'feedback.plannerAndKeySaved': '已儲存規劃設定與加密 API 金鑰',
    'feedback.plannerSaved': '已儲存規劃設定',
    'feedback.plannerSaveFailed': '儲存規劃設定失敗',
    'feedback.apiKeyCleared': '已移除儲存的 API 金鑰',
    'feedback.apiKeyClearFailed': '清除 API 金鑰失敗',
    'feedback.guardrailUpdateFailed': '更新安全開關失敗',

    'badge.overlay': '浮層：{state}',
    'overlay.running': '執行中',
    'overlay.stopped': '已關閉',
    'overlay.not_built': '未建置',
    'overlay.error': '異常',
    'overlay.onButton': '開啟浮層',
    'overlay.offButton': '關閉浮層',
    'overlay.voicePanelButton': '語音面板',
    'overlay.demoPointerButton': '示範游標',

    'quickRun.title': '快速執行',
    'quickRun.description': '在目前執行模式下直接派發桌面指令',
    'quickRun.inputLabel': '桌面指令',
    'quickRun.inputPlaceholder': '例如：向下捲動 3 行，或點擊套用變更...',
    'quickRun.runButton': '執行',

    'voice.title': '語音與離線 ASR',
    'voice.description': '支援 Apple 本機 SpeechAnalyzer 或 OpenAI 相容 ASR（Qwen3-ASR 0.6B / Whisper）',
    'voice.engineLabel': '語音辨識引擎',
    'voice.engine.apple': 'Apple 本機離線（SpeechAnalyzer）',
    'voice.engine.openai-compatible': 'OpenAI 相容 ASR（Qwen3-ASR / Whisper）',
    'voice.baseUrlLabel': '語音 ASR 基底網址',
    'voice.baseUrlDescription': '提供 /audio/transcriptions 的 OpenAI 相容 /v1 端點',
    'voice.modelLabel': '語音 ASR 模型',
    'voice.modelDescription': '傳送至 ASR 服務的模型名稱（預設：Qwen3-ASR-0.6B）',
    'voice.apiKeyLabel': '語音 API 金鑰',
    'voice.apiKeyDescriptionStored': '金鑰已加密儲存於鑰匙圈（唯寫）。輸入新值即可輪換。',
    'voice.apiKeyDescriptionEmpty': '本機服務選用。透過 Orca secrets:own 安全儲存。',
    'voice.apiKeyPlaceholderStored': '••••••••（已儲存）',
    'voice.apiKeyPlaceholderEmpty': '選用 Bearer 金鑰',
    'voice.saveButton': '儲存語音設定',
    'voice.clearKeyButton': '清除語音金鑰',

    'feedback.overlayToggled': '虛擬游標浮層：{state}',
    'feedback.overlayToggleFailed': '切換浮層失敗',
    'feedback.voicePanelOpened': '已切換即時語音島',
    'feedback.voicePanelClosed': '已關閉即時語音島',
    'feedback.voicePanelUnavailable': '語音面板無法使用（請先建置浮層）',
    'feedback.demoPointerSent': '已觸發虛擬游標示範',
    'feedback.demoPointerFailed': '觸發虛擬游標示範失敗',
    'feedback.quickRunDone': '快速執行完成：{status}（{totalMs}ms）',
    'feedback.quickRunFailed': '快速執行失敗',
    'feedback.speechSaved': '已儲存語音與 ASR 設定',
    'feedback.speechAndKeySaved': '已儲存語音設定與加密語音金鑰',
    'feedback.speechSaveFailed': '儲存語音設定失敗',
    'feedback.speechKeyCleared': '已移除儲存的語音 API 金鑰',
    'feedback.speechKeyClearFailed': '清除語音 API 金鑰失敗',

    'approval.title': '待確認風險操作',
    'approval.description': '請在 SkyGlide 派發此敏感操作前選擇允許或拒絕',
    'approval.appLabel': '目標應用',
    'approval.actionLabel': '操作內容',
    'approval.reasonLabel': '風險原因',
    'approval.allowOnceButton': '允許一次',
    'approval.denyButton': '拒絕',
    'planner.somGridSwitch': '於稀疏 / 畫布介面啟用 Set-of-Mark (SoM) 視覺網格標註',
    'planner.interactiveApprovalSwitch': '啟用懸浮風險操作互動確認 HUD',
    'feedback.approvalAllowed': '已允許此次風險操作',
    'feedback.approvalDenied': '已拒絕該風險操作',
    'feedback.approvalFailed': '回應風險操作確認失敗',

    'bootstrap.title.downloading': '正在下載 SkyGlide v{version} 二進位元件',
    'bootstrap.title.verifying': '正在驗證 SkyGlide v{version} 完整性',
    'bootstrap.title.extracting': '正在安裝 SkyGlide v{version} 二進位元件',
    'bootstrap.title.error': '自動下載二進位元件失敗',
    'bootstrap.progressLabel': '二進位安裝進度',
    'bootstrap.stage.downloading_checksums': '正在取得發行版 SHA-256 校驗清單…',
    'bootstrap.stage.downloading_archive': '正在下載 macOS Apple Silicon 預編譯封裝…',
    'bootstrap.stage.verifying_sha256': '正在解壓前驗證 SHA-256 摘要…',
    'bootstrap.stage.verifying_archive': '正在檢查封存檔路徑安全性…',
    'bootstrap.stage.extracting': '正在解壓背景引擎與毛玻璃浮層應用…',
    'bootstrap.stage.verifying_signature': '正在驗證 macOS 程式碼簽章…',
    'bootstrap.retryButton': '重試下載',
    'feedback.bootstrapReady': 'SkyGlide v{version} 二進位元件已安裝並通過驗證',
    'feedback.bootstrapFailed': '下載 SkyGlide 二進位元件失敗',

    // Voice Model Preset Hub (v1.1)
    'voice.engine.local-whisper': '本機 Whisper（Apple Metal）',
    'voice.hub.title': '語音模型',
    'voice.hub.description':
      '自動偵測本機語音服務、一鍵下載 Apple Silicon Metal 離線 Whisper 預設，或選用雲端模型。',
    'voice.hub.tabLocal': '這台電腦',
    'voice.hub.tabCloud': '雲端',
    'voice.hub.scanButton': '掃描本機語音服務',
    'voice.hub.activeLabel': '目前啟用',
    'voice.hub.badge.discovered': '本機已發現',
    'voice.hub.badge.system': '系統內建',
    'voice.hub.badge.metal': 'Apple Metal',
    'voice.hub.badge.cloud': '雲端',
    'voice.hub.badge.custom': '自訂',
    'voice.hub.quality.excellent': '極佳',
    'voice.hub.quality.good': '良好',
    'voice.hub.quality.basic': '基礎',
    'voice.hub.action.active': '已啟用',
    'voice.hub.action.enable': '啟用',
    'voice.hub.action.download': '下載',
    'voice.hub.action.cancel': '取消',
    'voice.hub.action.delete': '刪除模型',
    'voice.hub.action.configureKey': '填金鑰',
    'voice.hub.action.saveEnable': '儲存並啟用',
    'voice.hub.status.needsKey': '需填 API 金鑰',
    'voice.hub.progressLabel': '語音模型下載進度',
    'voice.hub.sizeZero': '0 MB',
    'voice.hub.languageLabel': '語音語言',
    'voice.hub.languageHint': '品質評級依所選語言評估',
    'voice.hub.languageAuto': '自動偵測',
    'voice.hub.customTitle': '進階 / 自訂 OpenAI 相容介面',
    'voice.hub.customDescription': '手動填寫自訂 /v1/audio/transcriptions 位址、模型名稱或金鑰。',
    'voice.hub.subtitle.discovered': '已自動偵測本機連接埠 {port} 語音服務',
    'voice.hub.subtitle.apple': 'macOS 系統內建端側語音辨識，免下載',
    'voice.hub.subtitle.whisperLarge': '99 種語言 · Apple Silicon 離線高準確度',
    'voice.hub.subtitle.whisperSmall': '速度與多語種準確度均衡',
    'voice.hub.subtitle.whisperTiny': '體積最小，適合快速體驗離線辨識',
    'voice.hub.subtitle.groq': 'Groq 極速雲端 Whisper Large v3 Turbo',
    'voice.hub.subtitle.openaiMini': 'OpenAI 高精度多語種雲端轉寫',
    'voice.hub.subtitle.openaiWhisper': '經典 OpenAI 雲端 Whisper 介面',
    'voice.hub.subtitle.custom': '自訂 /v1/audio/transcriptions 相容介面',
    'feedback.voicePresetActivated': '已啟用語音模型：{name}',
    'feedback.voicePresetActivateFailed': '啟用語音模型失敗',
    'feedback.voiceDownloadStarted': '正在下載 {name}…',
    'feedback.voiceDownloadCancelled': '已取消模型下載',
    'feedback.voiceDownloadFailed': '下載語音模型失敗',
    'feedback.voicePresetDeleted': '已刪除本機語音模型',
    'feedback.voicePresetDeleteFailed': '刪除本機語音模型失敗',
    'feedback.voiceScanDone': '掃描完成（偵測到 {count} 個本機語音服務）',
    'feedback.voiceLanguageUpdated': '已更新語音辨識語言',

    // v1.2 Skydive-inspired 3-view UI & Universal Skill
    'nav.settings': '設定',
    'nav.back': '← 返回',
    'nav.exit': '退出',
    'home.heroTitle': 'SkyGlide',
    'home.heroSubtitle': '低延遲原生 macOS 桌面操控',
    'home.enterButton': '進入 SkyGlide 模式',
    'home.voiceFirstHint': '點擊即刻開啟即時語音模式 · 保留文字指令備援',
    'home.dualTrackBadge': '雙軌靜音就緒',
    'home.openSettingsButton': '開啟設定',
    'home.retryButton': '重試',
    'home.readySummary': '{voice} · {provider}',
    'home.statusReady': '已就緒',
    'home.statusNeedsSetup': '需要授權',
    'home.statusStarting': '啟動中',
    'home.statusError': '離線',
    'active.modeLabel': 'SkyGlide 模式',
    'active.runningLabel': '正在執行…',
    'active.stopButton': '停止 (Esc×2)',
    'active.idleTitle': '說出或輸入你想讓電腦做的事',
    'active.idleSubtitle': '語音與文字雙模操控，雙擊 Esc 隨時急停',
    'active.suggestion1': '開啟 Dock 中的應用',
    'active.suggestion2': '查看目前視窗元素',
    'active.composerLabel': 'SkyGlide 指令',
    'active.composerPlaceholder': '輸入指令，按 Enter 執行…',
    'active.voiceButton': '語音',
    'active.voiceTooltip': '開啟即時語音島（{preset}）',
    'active.voiceLiveButton': '即時通話中',
    'active.voiceLiveTooltip': '即時語音島已開啟，點擊關閉（{preset}）',
    'active.voiceCardTitle': '即時語音通話',
    'active.voicePhase.connecting': '連線中',
    'active.voicePhase.listening': '正在聆聽',
    'active.voicePhase.speaking': '正在說話',
    'active.voicePhase.transcribing': '正在轉寫',
    'active.voicePhase.executing': '正在執行',
    'active.voicePhase.muted': '已靜音',
    'active.voicePhase.error': '需要注意',
    'active.voiceWaitingSubtitle': '自然說話即可，停頓後自動斷句並執行',
    'active.voiceBargeInBadge': '打斷 {count} 次',
    'active.windowGlowLabel': '活躍視窗光暈',
    'active.windowGlowState.acting': '正在操作',
    'active.windowGlowState.observing': '正在觀察',
    'active.windowGlowState.approval': '等待確認',
    'active.handoffTitle': '最近轉交 Orca Agent',
    'active.handoffDelivery.new_chat': '新建對話',
    'active.handoffDelivery.active_chat': '目前對話',
    'active.handoffDelivery.session': '指定對話',
    'active.handoffScreenshotBadge': '已附截圖',
    'active.handoffOcrBadge': 'OCR',
    'active.handoffMeta': '{agent} · {target}',
    'active.sendButton': '傳送指令',
    'active.footerHint': '{voice} · Enter 執行 · 雙擊 Esc 急停',
    'active.runDonePill': '{status} · {totalMs}ms',
    'active.recentActivity': '最近執行',
    'settings.title': '設定',
    'settings.skillTitle': '通用 Skill（/skyglide）',
    'settings.skillDescription':
      '在任意 Orca 智能體輸入框鍵入 /skyglide 即可直連操控 macOS，零雙重模型巢狀。',
    'settings.skillReadyBadge': '已就緒 · 輸入 /skyglide 即可使用',
    'settings.skillNotInstalledBadge': '未安裝',
    'settings.skillConflictBadge': '路徑衝突',
    'settings.skillInstallButton': '安裝 / 更新 Skill',
    'settings.skillUninstallButton': '移除',
    'settings.skillCliReady': 'CLI 已就緒',
    'settings.skillCliMissing': '僅 MCP',
    'settings.controlTitle': '操控與安全',
    'settings.controlDescription': '預設執行模式、毛玻璃虛擬指標浮層與安全護欄。',
    'settings.overlaySwitch': '毛玻璃虛擬指標浮層',
    'settings.languageTitle': '介面語言',
    'settings.languageDescription': '預設跟隨 Orca 或 macOS 系統語言，亦可手動指定。',
    'settings.diagnosticsTitle': '進階診斷與歷史',
    'settings.diagnosticsDescription': 'macOS 權限狀態、引擎健康度、MCP 端點與耗時明細。',
    'feedback.skillInstalled': '已安裝 /skyglide 通用 Skill',
    'feedback.skillUninstalled': '已移除 /skyglide 通用 Skill',
    'feedback.skillFailed': '更新 /skyglide Skill 失敗',
    'active.voicePhase.thinking': '正在思考',
    'voice.engine.cloud-realtime': '雲端即時通話 API',
    'voice.hub.badge.realtime': '即時通話',
    'voice.realtime.sectionTitle': '全雙工即時通話 (Realtime API · ~300ms)',
    'voice.realtime.sectionDescription':
      '端對端語音對話，支援原生打斷與 Rust 進程內零延遲桌面工具呼叫。',
    'voice.realtime.sttSectionTitle': '雲端語音轉寫 (STT)',
    'voice.realtime.audioOutputSwitch': 'AI 語音播報回覆',
    'voice.realtime.audioOutputHint':
      '開啟：全雙工語音播報 + 即時字幕；關閉：靜默字幕 + 極速桌面執行。',
    'voice.realtime.status.active': '已啟用',
    'voice.realtime.status.ready': '就緒',
    'voice.realtime.status.needsKey': '需填寫 Key',
    'voice.realtime.provider.qwenName': 'Qwen-Omni Realtime (阿里百煉)',
    'voice.realtime.provider.qwenSubtitle': '原生雙語即時語音 · 中文體驗極佳',
    'voice.realtime.provider.qwenHighlight': '直連高速 · 中文最強',
    'voice.realtime.provider.geminiName': 'Google Gemini Live',
    'voice.realtime.provider.geminiSubtitle': '原生多模態音訊全雙工 · 成本最低',
    'voice.realtime.provider.geminiHighlight': '極速多模態 · 成本最低',
    'voice.realtime.provider.openaiName': 'OpenAI Realtime',
    'voice.realtime.provider.openaiSubtitle': '旗艦全雙工語音與桌面工具呼叫能力',
    'voice.realtime.provider.openaiHighlight': '工具呼叫旗艦',
    'voice.realtime.apiKeyLabel': 'API Key（系統鑰匙圈加密儲存）',
    'voice.realtime.apiKeyPlaceholderEmpty': '輸入 API Key（安全儲存於系統鑰匙圈）',
    'voice.realtime.apiKeyPlaceholderStored': '已儲存於鑰匙圈（留空沿用或輸入新 Key 覆蓋）',
    'voice.realtime.advancedTitle': '播報音色選項',
    'voice.realtime.voiceLabel': '播報音色',
    'voice.realtime.modelLabel': '模型 ID',
    'voice.realtime.modelPlaceholder': '輸入官方或中轉站支援的模型 ID',
    'voice.realtime.endpointLabel': 'WebSocket 位址',
    'voice.realtime.baseUrlLabel': '介面位址 (Base URL)',
    'voice.realtime.baseUrlHint':
      '支援 https://.../v1 中轉站位址（將自動轉換為 wss://.../v1/realtime）。',
    'voice.realtime.resetUrlButton': '恢復預設',
    'voice.realtime.saveEnableButton': '儲存並啟用',
    'voice.realtime.clearKeyButton': '清除 Key',
    'feedback.realtimeSaved': '已儲存並啟用即時語音：{name}',
    'feedback.realtimeKeyCleared': '已清除 {name} 的 API Key',
    'feedback.realtimeFailed': '更新即時語音設定失敗',
    'feedback.realtimeModelSwitched': '已切換模型：{model}',
    'settings.tab.voice': '語音',
    'settings.tab.engine': '執行',
    'settings.tab.system': '系統',
    'settings.engine.modeTitle': '執行模式',
    'settings.engine.dualTrackNote': 'Agent /skyglide 預設走背景不搶螢幕模式。',
    'settings.engine.plannerTitle': '串流規劃器',
    'settings.engine.customApiTitle': '自訂規劃 API',
    'settings.engine.safetyTitle': '操控與安全選項',
    'settings.system.permissionsTitle': 'macOS 權限',
    'settings.system.accessibilityShort': '輔助使用',
    'settings.system.screenShort': '螢幕錄製',
    'settings.system.micShort': '麥克風',
    'settings.system.micOnDemand': '按需授權',
    'settings.system.permissionsMissingHint':
      '請在 macOS 系統設定中授予缺少權限後點擊重新整理。',
    'settings.system.refreshPermissions': '重新整理權限',
    'settings.system.diagnosticsTitle': '診斷與維護',
    'settings.system.versionLabel': '版本',
    'settings.system.skillCompactTitle': '通用 Skill (/skyglide)',
    'settings.system.skillCompactInstall': '安裝 / 同步',
    'voice.hub.tabCloudShort': '即時雲端',
    'voice.hub.tabLocalShort': '本機離線',
    'voice.hub.sttDisclosureTitle': '雲端語音轉寫 (STT)',
    'voice.realtime.switchEnableButton': '切換啟用',
    'voice.realtime.saveUpdateButton': '儲存更新',
    'voice.realtime.activeButton': '已啟用',
    'voice.realtime.advancedSummary': '進階設定 · {host} · {voice}',
    'voice.realtime.advancedSummaryDefault': '進階設定 · {voice}',
    'voice.realtime.status.notConfigured': '未設定',
    'voice.realtime.apiKeyPlaceholderEmptyShort': '貼上 API Key',
    'voice.realtime.apiKeyPlaceholderStoredShort': '已儲存（留空沿用）',
    'voice.realtime.officialHost': '官方預設'
  },

  es: {
    'language.label': 'Idioma',
    'language.auto': 'Automático',

    'loading.connecting': 'Conectando con el motor SkyGlide',
    'action.emergencyStop': 'Parada urgente',
    'action.restart': 'Reiniciar',

    'daemon.starting': 'iniciando',
    'daemon.running': 'activo',
    'daemon.stopped': 'detenido',
    'daemon.binary_missing': 'sin binario',
    'daemon.error': 'error',

    'mode.preview': 'vista previa',
    'mode.background': 'segundo plano',
    'mode.drive': 'control total',
    'mode.option.preview': 'Vista previa (simulación)',
    'mode.option.background': 'Segundo plano (solo AX)',
    'mode.option.drive': 'Control total (entrada completa)',

    'badge.session': 'sesión: {state}',
    'warm.disabled': 'inactiva',
    'warm.cold': 'fría',
    'warm.warming': 'calentando',
    'warm.warm': 'lista',
    'warm.busy': 'ocupada',
    'warm.error': 'error',
    'warm.withTurnsOne': '{state} ({count} turno)',
    'warm.withTurnsFew': '{state} ({count} turnos)',
    'warm.withTurnsMany': '{state} ({count} turnos)',

    'callout.daemonNotice': 'Aviso del motor',
    'callout.accessibilityTitle': 'Se requiere permiso de Accesibilidad en macOS',
    'callout.accessibilityBody':
      'Otorga acceso de Accesibilidad a Orca / skyglide-daemon en Ajustes del Sistema para inspeccionar y controlar apps.',

    'tabs.label': 'Secciones de SkyGlide',
    'tab.live': 'En vivo',
    'tab.history': 'Historial',
    'tab.planner': 'Planificador',

    'engine.title': 'Estado del motor',
    'engine.description': 'AXObserver local en Rust + MCP HTTP en streaming',
    'engine.mcpEndpoint': 'Endpoint MCP',
    'engine.accountProvider': 'Cuenta / Proveedor',
    'engine.model': 'Modelo',
    'engine.warmSession': 'Sesión precalentada',
    'engine.accessibility': 'Accesibilidad',
    'engine.screenRecording': 'Grabación de pantalla',
    'engine.executionMode': 'Modo de ejecución',
    'status.ready': 'listo',
    'status.unconfigured': 'sin configurar',
    'permission.trusted': 'Confiable',
    'permission.notTrusted': 'Sin permiso',
    'permission.granted': 'Concedido',
    'permission.missing': 'Faltante',

    'live.title': 'Flujo de acciones en vivo',
    'live.activeRunTitle': 'Ejecución · {runId}',
    'live.description': 'Acciones DSL en tiempo real enviadas por el motor',
    'live.runningBadge': 'en curso',
    'live.startedPrefix': 'Iniciado',
    'live.idleTitle': 'Inactivo',
    'live.idleDescription':
      'Invoca la herramienta MCP `skyglide` desde cualquier agente Orca para observar, aplicar en lote o ejecutar en vivo.',
    'live.stepsListLabel': 'Pasos enviados',

    'runStatus.ok': 'ok',
    'runStatus.preview': 'previa',
    'runStatus.error': 'error',
    'runStatus.failed': 'falló',
    'runStatus.aborted': 'abortado',
    'runStatus.stopped': 'detenido',
    'runStatus.skipped': 'omitido',
    'runStatus.blocked': 'bloqueado',

    'history.title': 'Ejecuciones y latencia',
    'history.description': 'Tiempos por etapa (observar / 1.er token / 1.er input / total)',
    'history.tableLabel': 'Ejecuciones recientes de SkyGlide',
    'history.emptyText': 'Aún no hay ejecuciones registradas.',
    'history.col.op': 'Op',
    'history.col.status': 'Estado',
    'history.col.observe': 'Obs.',
    'history.col.firstToken': '1.er tok',
    'history.col.firstInput': '1.er inp',
    'history.col.total': 'Total',
    'history.col.when': 'Cuándo',

    'planner.title': 'Cuenta Orca y planificador',
    'planner.description': 'Usa tu cuenta CLI de Orca iniciada sin clave API manual',
    'planner.providerLabel': 'Proveedor',
    'provider.auto': 'Auto (cuenta Orca iniciada)',
    'provider.antigravity-cli': 'Antigravity CLI (agy)',
    'provider.claude-cli': 'Claude CLI (claude)',
    'provider.codex-cli': 'Codex CLI (codex)',
    'provider.gemini-cli': 'Gemini CLI (gemini)',
    'provider.openai-compatible': 'API compatible con OpenAI (BYOK)',
    'planner.detectedAccount': 'Cuenta Orca detectada',
    'planner.notDetected': 'No detectada',
    'planner.activeProvider': 'Proveedor activo',
    'planner.activeModel': 'Modelo activo',
    'planner.warmSessionNotice': 'Aviso de sesión precalentada',
    'planner.warmButton': 'Precalentar / Reiniciar',
    'planner.refreshAccountsButton': 'Actualizar cuentas',
    'planner.discoveredModelsLabel': 'Modelos detectados',
    'planner.autoModelOption': 'Auto (más rápido: {model})',
    'planner.modelLabel': 'Modelo del planificador',
    'planner.modelDescription':
      'Opcional. Déjalo vacío para elegir automáticamente el modelo más rápido.',
    'planner.modelPlaceholder': 'Auto (ej. gemini-4-hydrogen-low)',
    'planner.saveSettingsButton': 'Guardar ajustes',
    'planner.visionFallbackSwitch': 'Respaldo visual automático (AX vacío / lienzo)',
    'planner.yieldOnMouseMoveSwitch': 'Ceder control al mover el ratón físico',

    'byok.titleActive': 'API compatible con OpenAI (BYOK)',
    'byok.titleOptional': 'Opcional: API OpenAI (BYOK / Visión)',
    'byok.descriptionActive': 'Endpoint SSE principal; las claves se cifran en el Llavero del SO',
    'byok.descriptionOptional':
      'No se requiere con cuenta CLI de Orca. Configúralo solo para endpoints propios o visión.',
    'byok.baseUrlLabel': 'URL base de API',
    'byok.baseUrlDescription': 'Endpoint /v1 compatible con OpenAI',
    'byok.apiKeyLabel': 'Clave API',
    'byok.apiKeyDescriptionStored':
      'Clave cifrada en el Llavero (solo escritura). Ingresa una nueva para rotarla.',
    'byok.apiKeyDescriptionEmpty': 'Opcional. Se guarda en Orca secrets:own y nunca se registra.',
    'byok.apiKeyPlaceholderStored': '•••••••• (guardada)',
    'byok.apiKeyPlaceholderEmpty': 'sk-... (opcional)',
    'byok.saveApiButton': 'Guardar API',
    'byok.clearKeyButton': 'Borrar clave',
    'planner.mcpFooter': 'Endpoint MCP registrado para agentes:',

    'feedback.connectFailed': 'No se pudo conectar con el worker de SkyGlide',
    'feedback.emergencyStopTriggered': 'Parada urgente activada',
    'feedback.abortedRun': 'Ejecución activa {runId} abortada',
    'feedback.stopAcknowledged': 'Señal de parada confirmada',
    'feedback.stopFailed': 'Error al solicitar parada',
    'feedback.daemonState': 'Estado del motor: {state}',
    'feedback.restartFailed': 'Error al reiniciar',
    'feedback.modeUpdated': 'Modo de ejecución establecido en {mode}',
    'feedback.modeUpdateFailed': 'Error al actualizar el modo',
    'feedback.providerUpdated': 'Proveedor cambiado a {provider}',
    'feedback.providerUpdateFailed': 'Error al actualizar el proveedor',
    'feedback.warmTriggered': 'Precalentamiento iniciado ({state})',
    'feedback.warmFailed': 'Error al precalentar la sesión',
    'feedback.accountsRefreshed': 'Cuentas actualizadas ({account})',
    'feedback.accountsRefreshFailed': 'Error al actualizar cuentas',
    'feedback.plannerAndKeySaved': 'Ajustes y clave API cifrada guardados',
    'feedback.plannerSaved': 'Ajustes del planificador guardados',
    'feedback.plannerSaveFailed': 'Error al guardar ajustes',
    'feedback.apiKeyCleared': 'Clave API guardada eliminada',
    'feedback.apiKeyClearFailed': 'Error al borrar la clave API',
    'feedback.guardrailUpdateFailed': 'Error al actualizar protección',

    'badge.overlay': 'overlay: {state}',
    'overlay.running': 'activo',
    'overlay.stopped': 'inactivo',
    'overlay.not_built': 'sin compilar',
    'overlay.error': 'error',
    'overlay.onButton': 'Activar overlay',
    'overlay.offButton': 'Ocultar overlay',
    'overlay.voicePanelButton': 'Panel de voz',
    'overlay.demoPointerButton': 'Demo puntero',

    'quickRun.title': 'Ejecución rápida',
    'quickRun.description': 'Envía una instrucción de escritorio en el modo actual',
    'quickRun.inputLabel': 'Instrucción de escritorio',
    'quickRun.inputPlaceholder': 'Ej. Desplazar 3 líneas abajo o pulsar Aplicar...',
    'quickRun.runButton': 'Ejecutar',

    'voice.title': 'Voz y ASR local',
    'voice.description': 'Apple SpeechAnalyzer local o ASR compatible con OpenAI (Qwen3-ASR 0.6B / Whisper)',
    'voice.engineLabel': 'Motor de reconocimiento de voz',
    'voice.engine.apple': 'Apple local (SpeechAnalyzer)',
    'voice.engine.openai-compatible': 'ASR compatible con OpenAI (Qwen3-ASR / Whisper)',
    'voice.baseUrlLabel': 'URL base de ASR',
    'voice.baseUrlDescription': 'Endpoint /v1 compatible con OpenAI para /audio/transcriptions',
    'voice.modelLabel': 'Modelo ASR',
    'voice.modelDescription': 'Modelo enviado al servidor ASR (por defecto: Qwen3-ASR-0.6B)',
    'voice.apiKeyLabel': 'Clave API de voz',
    'voice.apiKeyDescriptionStored': 'Clave cifrada en el Llavero (solo escritura). Ingresa una nueva para rotarla.',
    'voice.apiKeyDescriptionEmpty': 'Opcional para servidores locales. Guardada en Orca secrets:own.',
    'voice.apiKeyPlaceholderStored': '•••••••• (guardada)',
    'voice.apiKeyPlaceholderEmpty': 'Clave Bearer opcional',
    'voice.saveButton': 'Guardar voz',
    'voice.clearKeyButton': 'Borrar clave de voz',

    'feedback.overlayToggled': 'Overlay de puntero virtual: {state}',
    'feedback.overlayToggleFailed': 'Error al alternar overlay',
    'feedback.voicePanelOpened': 'Isla de voz en vivo alternada',
    'feedback.voicePanelClosed': 'Isla de voz en vivo cerrada',
    'feedback.voicePanelUnavailable': 'Panel de voz no disponible (compila el overlay primero)',
    'feedback.demoPointerSent': 'Secuencia demo de puntero enviada',
    'feedback.demoPointerFailed': 'Error al lanzar demo de puntero',
    'feedback.quickRunDone': 'Ejecución rápida: {status} ({totalMs}ms)',
    'feedback.quickRunFailed': 'Error en ejecución rápida',
    'feedback.speechSaved': 'Ajustes de voz y ASR guardados',
    'feedback.speechAndKeySaved': 'Ajustes de voz y clave cifrada guardados',
    'feedback.speechSaveFailed': 'Error al guardar ajustes de voz',
    'feedback.speechKeyCleared': 'Clave API de voz eliminada',
    'feedback.speechKeyClearFailed': 'Error al borrar clave de voz',

    'approval.title': 'Aprobación de riesgo pendiente',
    'approval.description': 'Confirma o rechaza esta acción sensible antes de ejecutarla',
    'approval.appLabel': 'Aplicación',
    'approval.actionLabel': 'Acción',
    'approval.reasonLabel': 'Motivo de riesgo',
    'approval.allowOnceButton': 'Permitir una vez',
    'approval.denyButton': 'Rechazar',
    'planner.somGridSwitch': 'Cuadrícula visual Set-of-Mark (SoM) en lienzos / AX vacío',
    'planner.interactiveApprovalSwitch': 'HUD flotante interactivo de aprobación de riesgos',
    'feedback.approvalAllowed': 'Acción de riesgo permitida una vez',
    'feedback.approvalDenied': 'Acción de riesgo rechazada',
    'feedback.approvalFailed': 'Error al responder a la aprobación',

    'bootstrap.title.downloading': 'Descargando binarios de SkyGlide v{version}',
    'bootstrap.title.verifying': 'Verificando integridad de SkyGlide v{version}',
    'bootstrap.title.extracting': 'Instalando binarios de SkyGlide v{version}',
    'bootstrap.title.error': 'Error al descargar los binarios',
    'bootstrap.progressLabel': 'Progreso de instalación de binarios',
    'bootstrap.stage.downloading_checksums': 'Obteniendo manifiesto SHA-256 de la versión…',
    'bootstrap.stage.downloading_archive': 'Descargando paquete macOS Apple Silicon…',
    'bootstrap.stage.verifying_sha256': 'Verificando suma SHA-256 antes de extraer…',
    'bootstrap.stage.verifying_archive': 'Comprobando seguridad de rutas del archivo…',
    'bootstrap.stage.extracting': 'Extrayendo demonio y aplicación de overlay…',
    'bootstrap.stage.verifying_signature': 'Verificando firmas de código de macOS…',
    'bootstrap.retryButton': 'Reintentar descarga',
    'feedback.bootstrapReady': 'Binarios de SkyGlide v{version} instalados y verificados',
    'feedback.bootstrapFailed': 'Error al descargar los binarios de SkyGlide',

    // Voice Model Preset Hub (v1.1)
    'voice.engine.local-whisper': 'Whisper local (Apple Metal)',
    'voice.hub.title': 'Modelos de voz',
    'voice.hub.description':
      'Detecta servicios ASR locales automáticamente, descarga un modelo Whisper Metal en un clic o usa la nube.',
    'voice.hub.tabLocal': 'Este Mac',
    'voice.hub.tabCloud': 'Nube',
    'voice.hub.scanButton': 'Escanear servicios locales',
    'voice.hub.activeLabel': 'Activo',
    'voice.hub.badge.discovered': 'Detectado localmente',
    'voice.hub.badge.system': 'Integrado',
    'voice.hub.badge.metal': 'Apple Metal',
    'voice.hub.badge.cloud': 'Nube',
    'voice.hub.badge.custom': 'Personalizado',
    'voice.hub.quality.excellent': 'Excelente',
    'voice.hub.quality.good': 'Bueno',
    'voice.hub.quality.basic': 'Básico',
    'voice.hub.action.active': 'Activo',
    'voice.hub.action.enable': 'Activar',
    'voice.hub.action.download': 'Descargar',
    'voice.hub.action.cancel': 'Cancelar',
    'voice.hub.action.delete': 'Eliminar modelo',
    'voice.hub.action.configureKey': 'Clave API',
    'voice.hub.action.saveEnable': 'Guardar y activar',
    'voice.hub.status.needsKey': 'Requiere clave API',
    'voice.hub.progressLabel': 'Progreso de descarga del modelo de voz',
    'voice.hub.sizeZero': '0 MB',
    'voice.hub.languageLabel': 'Idioma hablado',
    'voice.hub.languageHint': 'La calidad se evalúa según el idioma seleccionado',
    'voice.hub.languageAuto': 'Detección automática',
    'voice.hub.customTitle': 'Avanzado / OpenAI compatible personalizado',
    'voice.hub.customDescription': 'Configura manualmente una URL /v1/audio/transcriptions, modelo o clave API.',
    'voice.hub.subtitle.discovered': 'Servicio ASR local detectado en el puerto {port}',
    'voice.hub.subtitle.apple': 'Reconocimiento de voz integrado en macOS',
    'voice.hub.subtitle.whisperLarge': '99 idiomas · máxima precisión offline en Apple Silicon',
    'voice.hub.subtitle.whisperSmall': 'Equilibrio multilingüe entre velocidad y precisión',
    'voice.hub.subtitle.whisperTiny': 'Descarga ligera y rápida para pruebas',
    'voice.hub.subtitle.groq': 'Whisper Large v3 Turbo ultrarrápido en Groq',
    'voice.hub.subtitle.openaiMini': 'Transcripción multilingüe de alta precisión',
    'voice.hub.subtitle.openaiWhisper': 'API clásica Whisper alojada en OpenAI',
    'voice.hub.subtitle.custom': 'Endpoint /v1/audio/transcriptions personalizado',
    'feedback.voicePresetActivated': 'Modelo de voz activado: {name}',
    'feedback.voicePresetActivateFailed': 'Error al activar el modelo de voz',
    'feedback.voiceDownloadStarted': 'Descargando {name}…',
    'feedback.voiceDownloadCancelled': 'Descarga cancelada',
    'feedback.voiceDownloadFailed': 'Error al descargar el modelo de voz',
    'feedback.voicePresetDeleted': 'Modelo local eliminado',
    'feedback.voicePresetDeleteFailed': 'Error al eliminar el modelo local',
    'feedback.voiceScanDone': 'Escaneo completo ({count} servicio(s) local(es))',
    'feedback.voiceLanguageUpdated': 'Idioma hablado actualizado',

    // v1.2 Skydive-inspired 3-view UI & Universal Skill
    'nav.settings': 'Ajustes',
    'nav.back': '← Volver',
    'nav.exit': 'Salir',
    'home.heroTitle': 'SkyGlide',
    'home.heroSubtitle': 'Control nativo de macOS de baja latencia',
    'home.enterButton': 'Entrar en modo SkyGlide',
    'home.voiceFirstHint': 'Abre voz en vivo al instante · texto disponible',
    'home.dualTrackBadge': 'Doble vía lista',
    'home.openSettingsButton': 'Abrir ajustes',
    'home.retryButton': 'Reintentar',
    'home.readySummary': '{voice} · {provider}',
    'home.statusReady': 'Listo',
    'home.statusNeedsSetup': 'Requiere permiso',
    'home.statusStarting': 'Iniciando',
    'home.statusError': 'Sin conexión',
    'active.modeLabel': 'Modo SkyGlide',
    'active.runningLabel': 'Ejecutando…',
    'active.stopButton': 'Detener (Esc×2)',
    'active.idleTitle': 'Di o escribe lo que quieres que haga tu Mac',
    'active.idleSubtitle': 'Voz y texto juntos con parada rápida Esc×2',
    'active.suggestion1': 'Abrir una app desde el Dock',
    'active.suggestion2': 'Inspeccionar la ventana actual',
    'active.composerLabel': 'Instrucción de SkyGlide',
    'active.composerPlaceholder': 'Escribe un comando y pulsa Enter…',
    'active.voiceButton': 'Voz',
    'active.voiceTooltip': 'Abrir isla de voz en vivo ({preset})',
    'active.voiceLiveButton': 'En vivo',
    'active.voiceLiveTooltip': 'Isla de voz activa — pulsa para cerrar ({preset})',
    'active.voiceCardTitle': 'Llamada de voz en vivo',
    'active.voicePhase.connecting': 'Conectando',
    'active.voicePhase.listening': 'Escuchando',
    'active.voicePhase.speaking': 'Hablando',
    'active.voicePhase.transcribing': 'Transcribiendo',
    'active.voicePhase.executing': 'Ejecutando',
    'active.voicePhase.muted': 'Silenciado',
    'active.voicePhase.error': 'Atención',
    'active.voiceWaitingSubtitle': 'Habla con naturalidad — se envía al pausar',
    'active.voiceBargeInBadge': '{count} interrupción',
    'active.windowGlowLabel': 'Borde activo',
    'active.windowGlowState.acting': 'Operando',
    'active.windowGlowState.observing': 'Observando',
    'active.windowGlowState.approval': 'Confirmar',
    'active.handoffTitle': 'Último envío al Agente',
    'active.handoffDelivery.new_chat': 'Nuevo chat',
    'active.handoffDelivery.active_chat': 'Chat actual',
    'active.handoffDelivery.session': 'Chat específico',
    'active.handoffScreenshotBadge': 'Captura adjunta',
    'active.handoffOcrBadge': 'OCR',
    'active.handoffMeta': '{agent} · {target}',
    'active.sendButton': 'Enviar comando',
    'active.footerHint': '{voice} · Enter ejecutar · Esc×2 parar',
    'active.runDonePill': '{status} · {totalMs}ms',
    'active.recentActivity': 'Actividad reciente',
    'settings.title': 'Ajustes',
    'settings.skillTitle': 'Skill universal (/skyglide)',
    'settings.skillDescription':
      'Escribe /skyglide en cualquier agente de Orca para controlar macOS sin doble LLM.',
    'settings.skillReadyBadge': 'Listo · Escribe /skyglide',
    'settings.skillNotInstalledBadge': 'No instalado',
    'settings.skillConflictBadge': 'Conflicto de ruta',
    'settings.skillInstallButton': 'Instalar / Actualizar Skill',
    'settings.skillUninstallButton': 'Quitar',
    'settings.skillCliReady': 'CLI listo',
    'settings.skillCliMissing': 'Solo MCP',
    'settings.controlTitle': 'Control y seguridad',
    'settings.controlDescription':
      'Modo de ejecución, puntero esmerilado y barreras de seguridad.',
    'settings.overlaySwitch': 'Puntero virtual esmerilado',
    'settings.languageTitle': 'Idioma de la interfaz',
    'settings.languageDescription':
      'Sigue automáticamente a Orca o macOS, o elige tu idioma.',
    'settings.diagnosticsTitle': 'Diagnóstico e historial',
    'settings.diagnosticsDescription':
      'Permisos de macOS, estado del motor, MCP y telemetría de latencia.',
    'feedback.skillInstalled': 'Skill /skyglide instalado',
    'feedback.skillUninstalled': 'Skill /skyglide eliminado',
    'feedback.skillFailed': 'Error al actualizar el skill /skyglide',
    'active.voicePhase.thinking': 'Pensando',
    'voice.engine.cloud-realtime': 'API de voz en tiempo real',
    'voice.hub.badge.realtime': 'Tiempo real',
    'voice.realtime.sectionTitle': 'Voz dúplex en tiempo real (Realtime API · ~300ms)',
    'voice.realtime.sectionDescription':
      'Voz bidireccional nativa con interrupción en servidor y herramientas de escritorio directas en Rust.',
    'voice.realtime.sttSectionTitle': 'Transcripción en la nube (STT)',
    'voice.realtime.audioOutputSwitch': 'Respuesta hablada de IA',
    'voice.realtime.audioOutputHint':
      'Activado: voz + subtítulos. Desactivado: solo subtítulos y ejecución rápida.',
    'voice.realtime.status.active': 'Activo',
    'voice.realtime.status.ready': 'Listo',
    'voice.realtime.status.needsKey': 'Falta clave',
    'voice.realtime.provider.qwenName': 'Qwen-Omni Realtime (Alibaba DashScope)',
    'voice.realtime.provider.qwenSubtitle': 'Acceso directo · Excelente en chino y bilingüe',
    'voice.realtime.provider.qwenHighlight': 'Directo · Mejor chino',
    'voice.realtime.provider.geminiName': 'Google Gemini Live',
    'voice.realtime.provider.geminiSubtitle': 'Audio nativo multimodal de ultrabajo costo',
    'voice.realtime.provider.geminiHighlight': 'Multimodal · Menor costo',
    'voice.realtime.provider.openaiName': 'OpenAI Realtime',
    'voice.realtime.provider.openaiSubtitle': 'Voz en tiempo real insignia y uso de herramientas',
    'voice.realtime.provider.openaiHighlight': 'Líder en herramientas',
    'voice.realtime.apiKeyLabel': 'Clave API (Llavero del sistema)',
    'voice.realtime.apiKeyPlaceholderEmpty': 'Pega la clave API (cifrada en el llavero)',
    'voice.realtime.apiKeyPlaceholderStored': 'Guardada en el llavero (escribe una nueva para reemplazar)',
    'voice.realtime.advancedTitle': 'Opciones de voz',
    'voice.realtime.voiceLabel': 'Voz',
    'voice.realtime.modelLabel': 'ID del modelo',
    'voice.realtime.modelPlaceholder': 'Ingresa cualquier ID de modelo oficial o relay',
    'voice.realtime.endpointLabel': 'Endpoint WebSocket',
    'voice.realtime.baseUrlLabel': 'URL base',
    'voice.realtime.baseUrlHint':
      'Compatible con relays https://.../v1 (se convierte automáticamente a wss://.../v1/realtime).',
    'voice.realtime.resetUrlButton': 'Restablecer',
    'voice.realtime.saveEnableButton': 'Guardar y activar',
    'voice.realtime.clearKeyButton': 'Borrar clave',
    'feedback.realtimeSaved': 'Voz en tiempo real actualizada: {name}',
    'feedback.realtimeKeyCleared': 'Clave API eliminada para {name}',
    'feedback.realtimeFailed': 'Error al guardar la configuración de voz en tiempo real',
    'feedback.realtimeModelSwitched': 'Modelo cambiado a {model}',
    'settings.tab.voice': 'Voz',
    'settings.tab.engine': 'Motor',
    'settings.tab.system': 'Sistema',
    'settings.engine.modeTitle': 'Modo de ejecución',
    'settings.engine.dualTrackNote': 'Agent /skyglide usa modo en segundo plano por defecto.',
    'settings.engine.plannerTitle': 'Planificador',
    'settings.engine.customApiTitle': 'API personalizada',
    'settings.engine.safetyTitle': 'Opciones de control y seguridad',
    'settings.system.permissionsTitle': 'Permisos de macOS',
    'settings.system.accessibilityShort': 'Accesibilidad',
    'settings.system.screenShort': 'Pantalla',
    'settings.system.micShort': 'Micrófono',
    'settings.system.micOnDemand': 'Bajo demanda',
    'settings.system.permissionsMissingHint':
      'Concede los permisos faltantes en Ajustes del Sistema y actualiza.',
    'settings.system.refreshPermissions': 'Actualizar permisos',
    'settings.system.diagnosticsTitle': 'Diagnóstico y mantenimiento',
    'settings.system.versionLabel': 'Versión',
    'settings.system.skillCompactTitle': 'Skill universal (/skyglide)',
    'settings.system.skillCompactInstall': 'Sincronizar',
    'voice.hub.tabCloudShort': 'Nube en vivo',
    'voice.hub.tabLocalShort': 'Local offline',
    'voice.hub.sttDisclosureTitle': 'Voz a texto en la nube (STT)',
    'voice.realtime.switchEnableButton': 'Cambiar',
    'voice.realtime.saveUpdateButton': 'Guardar',
    'voice.realtime.activeButton': 'Activo',
    'voice.realtime.advancedSummary': 'Avanzado · {host} · {voice}',
    'voice.realtime.advancedSummaryDefault': 'Avanzado · {voice}',
    'voice.realtime.status.notConfigured': 'Sin clave',
    'voice.realtime.apiKeyPlaceholderEmptyShort': 'Pega la API key',
    'voice.realtime.apiKeyPlaceholderStoredShort': 'Guardada (dejar vacío)',
    'voice.realtime.officialHost': 'Oficial'
  },

  ru: {
    'language.label': 'Язык',
    'language.auto': 'Авто',

    'loading.connecting': 'Подключение к движку SkyGlide',
    'action.emergencyStop': 'Аварийный стоп',
    'action.restart': 'Перезапуск',

    'daemon.starting': 'запуск',
    'daemon.running': 'работает',
    'daemon.stopped': 'остановлен',
    'daemon.binary_missing': 'нет бинарника',
    'daemon.error': 'ошибка',

    'mode.preview': 'превью',
    'mode.background': 'фон',
    'mode.drive': 'полный ввод',
    'mode.option.preview': 'Превью (безопасный прогон)',
    'mode.option.background': 'Фон (только AX)',
    'mode.option.drive': 'Полный ввод (мышь и клавиатура)',

    'badge.session': 'сессия: {state}',
    'warm.disabled': 'отключена',
    'warm.cold': 'холодная',
    'warm.warming': 'прогрев',
    'warm.warm': 'прогрета',
    'warm.busy': 'занята',
    'warm.error': 'ошибка',
    'warm.withTurnsOne': '{state} ({count} ход)',
    'warm.withTurnsFew': '{state} ({count} хода)',
    'warm.withTurnsMany': '{state} ({count} ходов)',

    'callout.daemonNotice': 'Уведомление движка',
    'callout.accessibilityTitle': 'Нужен доступ Универсального доступа macOS',
    'callout.accessibilityBody':
      'Разрешите Orca / skyglide-daemon доступ в «Системных настройках → Универсальный доступ» для управления окнами.',

    'tabs.label': 'Разделы SkyGlide',
    'tab.live': 'Онлайн',
    'tab.history': 'История',
    'tab.planner': 'Планировщик',

    'engine.title': 'Статус движка',
    'engine.description': 'Локальный Rust AXObserver + потоковый HTTP MCP',
    'engine.mcpEndpoint': 'MCP-эндпоинт',
    'engine.accountProvider': 'Аккаунт / Провайдер',
    'engine.model': 'Модель',
    'engine.warmSession': 'Тёплая сессия',
    'engine.accessibility': 'Универс. доступ',
    'engine.screenRecording': 'Запись экрана',
    'engine.executionMode': 'Режим работы',
    'status.ready': 'готов',
    'status.unconfigured': 'не настроен',
    'permission.trusted': 'Доверен',
    'permission.notTrusted': 'Нет доступа',
    'permission.granted': 'Разрешено',
    'permission.missing': 'Отсутствует',

    'live.title': 'Поток действий',
    'live.activeRunTitle': 'Задача · {runId}',
    'live.description': 'DSL-действия, выполняемые движком в реальном времени',
    'live.runningBadge': 'выполняется',
    'live.startedPrefix': 'Запущено',
    'live.idleTitle': 'Ожидание',
    'live.idleDescription':
      'Вызовите MCP-инструмент `skyglide` из любого агента Orca для наблюдения или выполнения действий.',
    'live.stepsListLabel': 'Выполненные шаги',

    'runStatus.ok': 'ок',
    'runStatus.preview': 'превью',
    'runStatus.error': 'ошибка',
    'runStatus.failed': 'сбой',
    'runStatus.aborted': 'прервано',
    'runStatus.stopped': 'остановлено',
    'runStatus.skipped': 'пропущено',
    'runStatus.blocked': 'блокировано',

    'history.title': 'История и задержки',
    'history.description': 'Время этапов (наблюдение / 1-й токен / 1-й ввод / всего)',
    'history.tableLabel': 'Недавние запуски SkyGlide',
    'history.emptyText': 'Запусков пока нет.',
    'history.col.op': 'Опер.',
    'history.col.status': 'Статус',
    'history.col.observe': 'Набл.',
    'history.col.firstToken': '1-й ток',
    'history.col.firstInput': '1-й ввод',
    'history.col.total': 'Всего',
    'history.col.when': 'Когда',

    'planner.title': 'Аккаунт Orca и планировщик',
    'planner.description': 'Использует активный CLI-аккаунт Orca без ручного API-ключа',
    'planner.providerLabel': 'Провайдер',
    'provider.auto': 'Авто (аккаунт Orca)',
    'provider.antigravity-cli': 'Antigravity CLI (agy)',
    'provider.claude-cli': 'Claude CLI (claude)',
    'provider.codex-cli': 'Codex CLI (codex)',
    'provider.gemini-cli': 'Gemini CLI (gemini)',
    'provider.openai-compatible': 'OpenAI-совместимый API (BYOK)',
    'planner.detectedAccount': 'Аккаунт Orca',
    'planner.notDetected': 'Не найден',
    'planner.activeProvider': 'Активный провайдер',
    'planner.activeModel': 'Активная модель',
    'planner.warmSessionNotice': 'Уведомление тёплой сессии',
    'planner.warmButton': 'Прогреть / Сбросить',
    'planner.refreshAccountsButton': 'Обновить аккаунты',
    'planner.discoveredModelsLabel': 'Доступные модели',
    'planner.autoModelOption': 'Авто (быстрая: {model})',
    'planner.modelLabel': 'Модель планировщика',
    'planner.modelDescription':
      'Необязательно. Оставьте пустым для автовыбора самой быстрой модели.',
    'planner.modelPlaceholder': 'Авто (напр. gemini-4-hydrogen-low)',
    'planner.saveSettingsButton': 'Сохранить настройки',
    'planner.visionFallbackSwitch': 'Автопереход на зрение (пустой AX / canvas)',
    'planner.yieldOnMouseMoveSwitch': 'Уступать управление при движении мыши',

    'byok.titleActive': 'OpenAI-совместимый API (BYOK)',
    'byok.titleOptional': 'Опционально: OpenAI API (BYOK / Зрение)',
    'byok.descriptionActive': 'Основной SSE-эндпоинт; ключи шифруются в связке ключей ОС',
    'byok.descriptionOptional':
      'Не требуется для CLI-аккаунта Orca. Настройте только для своего API или зрения.',
    'byok.baseUrlLabel': 'Базовый URL API',
    'byok.baseUrlDescription': 'OpenAI-совместимый /v1 эндпоинт',
    'byok.apiKeyLabel': 'API-ключ',
    'byok.apiKeyDescriptionStored':
      'Ключ зашифрован в связке ключей (только запись). Введите новый для замены.',
    'byok.apiKeyDescriptionEmpty': 'Опционально. Хранится в Orca secrets:own и не логируется.',
    'byok.apiKeyPlaceholderStored': '•••••••• (сохранён)',
    'byok.apiKeyPlaceholderEmpty': 'sk-... (опционально)',
    'byok.saveApiButton': 'Сохранить API',
    'byok.clearKeyButton': 'Удалить ключ',
    'planner.mcpFooter': 'MCP-эндпоинт для агентов:',

    'feedback.connectFailed': 'Не удалось подключиться к воркеру SkyGlide',
    'feedback.emergencyStopTriggered': 'Сработал аварийный стоп',
    'feedback.abortedRun': 'Активная задача {runId} прервана',
    'feedback.stopAcknowledged': 'Сигнал остановки принят',
    'feedback.stopFailed': 'Не удалось остановить задачу',
    'feedback.daemonState': 'Статус движка: {state}',
    'feedback.restartFailed': 'Ошибка перезапуска',
    'feedback.modeUpdated': 'Режим работы изменён на: {mode}',
    'feedback.modeUpdateFailed': 'Не удалось изменить режим',
    'feedback.providerUpdated': 'Провайдер изменён на: {provider}',
    'feedback.providerUpdateFailed': 'Не удалось сменить провайдера',
    'feedback.warmTriggered': 'Запущен прогрев сессии ({state})',
    'feedback.warmFailed': 'Ошибка прогрева сессии',
    'feedback.accountsRefreshed': 'Аккаунты обновлены ({account})',
    'feedback.accountsRefreshFailed': 'Ошибка обновления аккаунтов',
    'feedback.plannerAndKeySaved': 'Настройки и зашифрованный ключ API сохранены',
    'feedback.plannerSaved': 'Настройки планировщика сохранены',
    'feedback.plannerSaveFailed': 'Ошибка сохранения настроек',
    'feedback.apiKeyCleared': 'Сохранённый API-ключ удалён',
    'feedback.apiKeyClearFailed': 'Ошибка удаления API-ключа',
    'feedback.guardrailUpdateFailed': 'Ошибка обновления защиты',

    'badge.overlay': 'оверлей: {state}',
    'overlay.running': 'вкл',
    'overlay.stopped': 'выкл',
    'overlay.not_built': 'не собран',
    'overlay.error': 'ошибка',
    'overlay.onButton': 'Вкл оверлей',
    'overlay.offButton': 'Выкл оверлей',
    'overlay.voicePanelButton': 'Голос',
    'overlay.demoPointerButton': 'Демо-курсор',

    'quickRun.title': 'Быстрый запуск',
    'quickRun.description': 'Выполнить команду на рабочем столе в текущем режиме',
    'quickRun.inputLabel': 'Команда для рабочего стола',
    'quickRun.inputPlaceholder': 'Напр.: прокрутить вниз на 3 строки или нажать Сохранить...',
    'quickRun.runButton': 'Запуск',

    'voice.title': 'Голос и локальный ASR',
    'voice.description': 'Локальный Apple SpeechAnalyzer или OpenAI-совместимый ASR (Qwen3-ASR 0.6B / Whisper)',
    'voice.engineLabel': 'Движок распознавания речи',
    'voice.engine.apple': 'Apple локально (SpeechAnalyzer)',
    'voice.engine.openai-compatible': 'OpenAI-совместимый ASR (Qwen3-ASR / Whisper)',
    'voice.baseUrlLabel': 'Базовый URL ASR',
    'voice.baseUrlDescription': 'OpenAI-совместимый /v1 эндпоинт для /audio/transcriptions',
    'voice.modelLabel': 'Модель ASR',
    'voice.modelDescription': 'Имя модели для ASR-сервера (по умолчанию: Qwen3-ASR-0.6B)',
    'voice.apiKeyLabel': 'API-ключ речи',
    'voice.apiKeyDescriptionStored': 'Ключ зашифрован в связке ключей (только запись). Введите новый для замены.',
    'voice.apiKeyDescriptionEmpty': 'Необязательно для локального сервера. Хранится в Orca secrets:own.',
    'voice.apiKeyPlaceholderStored': '•••••••• (сохранён)',
    'voice.apiKeyPlaceholderEmpty': 'Опциональный Bearer-ключ',
    'voice.saveButton': 'Сохранить голос',
    'voice.clearKeyButton': 'Удалить ключ речи',

    'feedback.overlayToggled': 'Оверлей виртуального курсора: {state}',
    'feedback.overlayToggleFailed': 'Не удалось переключить оверлей',
    'feedback.voicePanelOpened': 'Голосовой островок переключён',
    'feedback.voicePanelClosed': 'Голосовой островок закрыт',
    'feedback.voicePanelUnavailable': 'Панель голоса недоступна (сначала соберите оверлей)',
    'feedback.demoPointerSent': 'Запущена демонстрация виртуального курсора',
    'feedback.demoPointerFailed': 'Ошибка запуска демо-курсора',
    'feedback.quickRunDone': 'Готово: {status} ({totalMs}ms)',
    'feedback.quickRunFailed': 'Ошибка быстрого запуска',
    'feedback.speechSaved': 'Настройки голоса и ASR сохранены',
    'feedback.speechAndKeySaved': 'Настройки голоса и зашифрованный ключ сохранены',
    'feedback.speechSaveFailed': 'Ошибка сохранения настроек голоса',
    'feedback.speechKeyCleared': 'Сохранённый API-ключ речи удалён',
    'feedback.speechKeyClearFailed': 'Ошибка удаления ключа речи',

    'approval.title': 'Ожидает подтверждения риска',
    'approval.description': 'Разрешите или отклоните чувствительное действие перед выполнением',
    'approval.appLabel': 'Приложение',
    'approval.actionLabel': 'Действие',
    'approval.reasonLabel': 'Причина риска',
    'approval.allowOnceButton': 'Разрешить один раз',
    'approval.denyButton': 'Отклонить',
    'planner.somGridSwitch': 'Визуальная сетка Set-of-Mark (SoM) для canvas / пустого AX',
    'planner.interactiveApprovalSwitch': 'Интерактивный HUD подтверждения рискованных действий',
    'feedback.approvalAllowed': 'Рискованное действие разрешено один раз',
    'feedback.approvalDenied': 'Рискованное действие отклонено',
    'feedback.approvalFailed': 'Не удалось отправить решение по риску',

    'bootstrap.title.downloading': 'Загрузка бинарников SkyGlide v{version}',
    'bootstrap.title.verifying': 'Проверка целостности SkyGlide v{version}',
    'bootstrap.title.extracting': 'Установка бинарников SkyGlide v{version}',
    'bootstrap.title.error': 'Ошибка загрузки бинарников',
    'bootstrap.progressLabel': 'Прогресс установки бинарников',
    'bootstrap.stage.downloading_checksums': 'Загрузка SHA-256 манифеста релиза…',
    'bootstrap.stage.downloading_archive': 'Загрузка пакета macOS Apple Silicon…',
    'bootstrap.stage.verifying_sha256': 'Проверка SHA-256 до распаковки…',
    'bootstrap.stage.verifying_archive': 'Проверка путей архива на безопасность…',
    'bootstrap.stage.extracting': 'Распаковка демона и оверлея…',
    'bootstrap.stage.verifying_signature': 'Проверка подписей кода macOS…',
    'bootstrap.retryButton': 'Повторить загрузку',
    'feedback.bootstrapReady': 'Бинарники SkyGlide v{version} установлены и проверены',
    'feedback.bootstrapFailed': 'Не удалось загрузить бинарники SkyGlide',

    // Voice Model Preset Hub (v1.1)
    'voice.engine.local-whisper': 'Локальный Whisper (Apple Metal)',
    'voice.hub.title': 'Голосовые модели',
    'voice.hub.description':
      'Автопоиск локальных ASR-сервисов, загрузка моделей Whisper Metal в один клик или облачные пресеты.',
    'voice.hub.tabLocal': 'Этот Mac',
    'voice.hub.tabCloud': 'Облако',
    'voice.hub.scanButton': 'Сканировать локальный ASR',
    'voice.hub.activeLabel': 'Активно',
    'voice.hub.badge.discovered': 'Найден локально',
    'voice.hub.badge.system': 'Системный',
    'voice.hub.badge.metal': 'Apple Metal',
    'voice.hub.badge.cloud': 'Облако',
    'voice.hub.badge.custom': 'Свой',
    'voice.hub.quality.excellent': 'Отлично',
    'voice.hub.quality.good': 'Хорошо',
    'voice.hub.quality.basic': 'Базово',
    'voice.hub.action.active': 'Активно',
    'voice.hub.action.enable': 'Включить',
    'voice.hub.action.download': 'Скачать',
    'voice.hub.action.cancel': 'Отмена',
    'voice.hub.action.delete': 'Удалить модель',
    'voice.hub.action.configureKey': 'Ключ API',
    'voice.hub.action.saveEnable': 'Сохранить и включить',
    'voice.hub.status.needsKey': 'Нужен ключ API',
    'voice.hub.progressLabel': 'Прогресс загрузки голосовой модели',
    'voice.hub.sizeZero': '0 МБ',
    'voice.hub.languageLabel': 'Язык речи',
    'voice.hub.languageHint': 'Оценка качества рассчитывается для выбранного языка',
    'voice.hub.languageAuto': 'Автоопределение',
    'voice.hub.customTitle': 'Дополнительно / Свой OpenAI-совм. сервер',
    'voice.hub.customDescription': 'Ручная настройка URL /v1/audio/transcriptions, модели и ключа API.',
    'voice.hub.subtitle.discovered': 'Локальный ASR-сервис на порту {port}',
    'voice.hub.subtitle.apple': 'Встроенное офлайн-распознавание речи macOS',
    'voice.hub.subtitle.whisperLarge': '99 языков · лучшая офлайн-точность на Apple Silicon',
    'voice.hub.subtitle.whisperSmall': 'Баланс скорости и точности для многих языков',
    'voice.hub.subtitle.whisperTiny': 'Минимальный размер для быстрого старта',
    'voice.hub.subtitle.groq': 'Сверхбыстрый облачный Whisper Large v3 Turbo',
    'voice.hub.subtitle.openaiMini': 'Высокоточная многоязычная облачная транскрипция',
    'voice.hub.subtitle.openaiWhisper': 'Классический облачный API OpenAI Whisper',
    'voice.hub.subtitle.custom': 'Свой совместимый сервер /v1/audio/transcriptions',
    'feedback.voicePresetActivated': 'Голосовая модель включена: {name}',
    'feedback.voicePresetActivateFailed': 'Не удалось включить голосовую модель',
    'feedback.voiceDownloadStarted': 'Загрузка {name}…',
    'feedback.voiceDownloadCancelled': 'Загрузка отменена',
    'feedback.voiceDownloadFailed': 'Ошибка загрузки голосовой модели',
    'feedback.voicePresetDeleted': 'Локальная модель удалена',
    'feedback.voicePresetDeleteFailed': 'Не удалось удалить модель',
    'feedback.voiceScanDone': 'Сканирование завершено (найдено локальных: {count})',
    'feedback.voiceLanguageUpdated': 'Язык речи обновлён',

    // v1.2 Skydive-inspired 3-view UI & Universal Skill
    'nav.settings': 'Настройки',
    'nav.back': '← Назад',
    'nav.exit': 'Выход',
    'home.heroTitle': 'SkyGlide',
    'home.heroSubtitle': 'Нативное управление macOS с минимальной задержкой',
    'home.enterButton': 'Войти в режим SkyGlide',
    'home.voiceFirstHint': 'Сразу открывает голосовой режим · есть ввод текстом',
    'home.dualTrackBadge': 'Тихий фон готов',
    'home.openSettingsButton': 'Открыть настройки',
    'home.retryButton': 'Повторить',
    'home.readySummary': '{voice} · {provider}',
    'home.statusReady': 'Готово',
    'home.statusNeedsSetup': 'Нужна настройка',
    'home.statusStarting': 'Запуск',
    'home.statusError': 'Офлайн',
    'active.modeLabel': 'Режим SkyGlide',
    'active.runningLabel': 'Выполняется…',
    'active.stopButton': 'Стоп (Esc×2)',
    'active.idleTitle': 'Скажите или напишите, что нужно сделать на Mac',
    'active.idleSubtitle': 'Голос и текст вместе с мгновенной остановкой Esc×2',
    'active.suggestion1': 'Открыть приложение из Dock',
    'active.suggestion2': 'Осмотреть элементы текущего окна',
    'active.composerLabel': 'Команда SkyGlide',
    'active.composerPlaceholder': 'Введите команду и нажмите Enter…',
    'active.voiceButton': 'Голос',
    'active.voiceTooltip': 'Открыть голосовой островок ({preset})',
    'active.voiceLiveButton': 'В эфире',
    'active.voiceLiveTooltip': 'Голосовой островок активен — нажмите, чтобы закрыть ({preset})',
    'active.voiceCardTitle': 'Живой голосовой режим',
    'active.voicePhase.connecting': 'Подключение',
    'active.voicePhase.listening': 'Слушаю',
    'active.voicePhase.speaking': 'Речь',
    'active.voicePhase.transcribing': 'Распознавание',
    'active.voicePhase.executing': 'Выполнение',
    'active.voicePhase.muted': 'Без звука',
    'active.voicePhase.error': 'Внимание',
    'active.voiceWaitingSubtitle': 'Говорите естественно — отправка после паузы',
    'active.voiceBargeInBadge': 'Перебиваний: {count}',
    'active.windowGlowLabel': 'Подсветка окна',
    'active.windowGlowState.acting': 'Работаю',
    'active.windowGlowState.observing': 'Наблюдаю',
    'active.windowGlowState.approval': 'Подтвердите',
    'active.handoffTitle': 'Последняя передача агенту',
    'active.handoffDelivery.new_chat': 'Новый чат',
    'active.handoffDelivery.active_chat': 'Текущий чат',
    'active.handoffDelivery.session': 'Выбранный чат',
    'active.handoffScreenshotBadge': 'Скриншот прикреплён',
    'active.handoffOcrBadge': 'OCR',
    'active.handoffMeta': '{agent} · {target}',
    'active.sendButton': 'Отправить команду',
    'active.footerHint': '{voice} · Enter запуск · Esc×2 стоп',
    'active.runDonePill': '{status} · {totalMs}ms',
    'active.recentActivity': 'Недавние действия',
    'settings.title': 'Настройки',
    'settings.skillTitle': 'Универсальный Skill (/skyglide)',
    'settings.skillDescription':
      'Введите /skyglide в любом агенте Orca для прямого управления macOS без двойного LLM.',
    'settings.skillReadyBadge': 'Готово · Введите /skyglide',
    'settings.skillNotInstalledBadge': 'Не установлен',
    'settings.skillConflictBadge': 'Конфликт пути',
    'settings.skillInstallButton': 'Установить / Обновить Skill',
    'settings.skillUninstallButton': 'Удалить',
    'settings.skillCliReady': 'CLI готов',
    'settings.skillCliMissing': 'Только MCP',
    'settings.controlTitle': 'Управление и безопасность',
    'settings.controlDescription':
      'Режим выполнения, оверлей указателя и защитные ограничения.',
    'settings.overlaySwitch': 'Матовый оверлей виртуального курсора',
    'settings.languageTitle': 'Язык интерфейса',
    'settings.languageDescription':
      'Автоматически следует языку Orca или macOS, либо выберите вручную.',
    'settings.diagnosticsTitle': 'Диагностика и история запусков',
    'settings.diagnosticsDescription':
      'Разрешения macOS, состояние движка, MCP и телеметрия задержек.',
    'feedback.skillInstalled': 'Skill /skyglide установлен',
    'feedback.skillUninstalled': 'Skill /skyglide удалён',
    'feedback.skillFailed': 'Не удалось обновить skill /skyglide',
    'active.voicePhase.thinking': 'Думаю',
    'voice.engine.cloud-realtime': 'Облачный Realtime API',
    'voice.hub.badge.realtime': 'Реалтайм',
    'voice.realtime.sectionTitle': 'Дуплексная голосовая связь (Realtime API · ~300мс)',
    'voice.realtime.sectionDescription':
      'Нативный голосовой диалог с перебиванием на сервере и прямым вызовом инструментов рабочего стола в Rust.',
    'voice.realtime.sttSectionTitle': 'Облачное распознавание речи (STT)',
    'voice.realtime.audioOutputSwitch': 'Голосовые ответы ИИ',
    'voice.realtime.audioOutputHint':
      'Вкл.: голосовые ответы и субтитры. Выкл.: только субтитры и быстрое выполнение.',
    'voice.realtime.status.active': 'Активно',
    'voice.realtime.status.ready': 'Готово',
    'voice.realtime.status.needsKey': 'Нужен ключ',
    'voice.realtime.provider.qwenName': 'Qwen-Omni Realtime (Alibaba DashScope)',
    'voice.realtime.provider.qwenSubtitle': 'Прямое подключение · Лучшее качество китайского и двуязычной речи',
    'voice.realtime.provider.qwenHighlight': 'Прямой доступ · Китайский',
    'voice.realtime.provider.geminiName': 'Google Gemini Live',
    'voice.realtime.provider.geminiSubtitle': 'Нативное мультимодальное аудио · Минимальная стоимость',
    'voice.realtime.provider.geminiHighlight': 'Мультимодальный · Выгодный',
    'voice.realtime.provider.openaiName': 'OpenAI Realtime',
    'voice.realtime.provider.openaiSubtitle': 'Флагманская голосовая модель и вызов инструментов',
    'voice.realtime.provider.openaiHighlight': 'Лучшие инструменты',
    'voice.realtime.apiKeyLabel': 'API-ключ (связка ключей ОС)',
    'voice.realtime.apiKeyPlaceholderEmpty': 'Вставьте API-ключ (шифруется в связке ключей ОС)',
    'voice.realtime.apiKeyPlaceholderStored': 'Сохранено в связке ключей (введите новый для замены)',
    'voice.realtime.advancedTitle': 'Настройки голоса',
    'voice.realtime.voiceLabel': 'Голос',
    'voice.realtime.modelLabel': 'ID модели',
    'voice.realtime.modelPlaceholder': 'Введите ID официальной или релей-модели',
    'voice.realtime.endpointLabel': 'WebSocket URL',
    'voice.realtime.baseUrlLabel': 'Базовый URL',
    'voice.realtime.baseUrlHint':
      'Поддерживает релеи https://.../v1 (автоконвертация в wss://.../v1/realtime).',
    'voice.realtime.resetUrlButton': 'Сбросить',
    'voice.realtime.saveEnableButton': 'Сохранить и включить',
    'voice.realtime.clearKeyButton': 'Удалить ключ',
    'feedback.realtimeSaved': 'Голос в реальном времени обновлён: {name}',
    'feedback.realtimeKeyCleared': 'API-ключ очищен для {name}',
    'feedback.realtimeFailed': 'Не удалось обновить настройки голосового API',
    'feedback.realtimeModelSwitched': 'Модель переключена на {model}',
    'settings.tab.voice': 'Голос',
    'settings.tab.engine': 'Движок',
    'settings.tab.system': 'Система',
    'settings.engine.modeTitle': 'Режим выполнения',
    'settings.engine.dualTrackNote': 'Agent /skyglide по умолчанию работает в фоне.',
    'settings.engine.plannerTitle': 'Планировщик',
    'settings.engine.customApiTitle': 'Свой API планировщика',
    'settings.engine.safetyTitle': 'Параметры управления и безопасности',
    'settings.system.permissionsTitle': 'Разрешения macOS',
    'settings.system.accessibilityShort': 'Доступ',
    'settings.system.screenShort': 'Экран',
    'settings.system.micShort': 'Микрофон',
    'settings.system.micOnDemand': 'По запросу',
    'settings.system.permissionsMissingHint':
      'Выдайте недостающие разрешения в настройках macOS и обновите.',
    'settings.system.refreshPermissions': 'Обновить разрешения',
    'settings.system.diagnosticsTitle': 'Диагностика и обслуживание',
    'settings.system.versionLabel': 'Версия',
    'settings.system.skillCompactTitle': 'Универсальный Skill (/skyglide)',
    'settings.system.skillCompactInstall': 'Синхр.',
    'voice.hub.tabCloudShort': 'Облако Live',
    'voice.hub.tabLocalShort': 'Локально',
    'voice.hub.sttDisclosureTitle': 'Облачное STT',
    'voice.realtime.switchEnableButton': 'Выбрать',
    'voice.realtime.saveUpdateButton': 'Сохранить',
    'voice.realtime.activeButton': 'Активно',
    'voice.realtime.advancedSummary': 'Дополнительно · {host} · {voice}',
    'voice.realtime.advancedSummaryDefault': 'Дополнительно · {voice}',
    'voice.realtime.status.notConfigured': 'Нет ключа',
    'voice.realtime.apiKeyPlaceholderEmptyShort': 'Вставьте API-ключ',
    'voice.realtime.apiKeyPlaceholderStoredShort': 'Сохранено (пусто)',
    'voice.realtime.officialHost': 'Официальный'
  }
}

export function isSupportedLocale(value: unknown): value is SupportedLocale {
  return (
    value === 'en' ||
    value === 'zh-CN' ||
    value === 'zh-TW' ||
    value === 'es' ||
    value === 'ru'
  )
}

export function asLocalePreference(value: unknown): LocalePreference {
  if (value === 'auto' || isSupportedLocale(value)) {
    return value
  }
  return 'auto'
}

export function matchLocaleTag(raw?: string | null): SupportedLocale | null {
  if (typeof raw !== 'string') return null
  const cleaned = raw.trim().split(/[.@]/)[0]?.replace(/_/g, '-').toLowerCase() ?? ''
  if (!cleaned || cleaned === 'c' || cleaned === 'posix') return null

  const parts = cleaned.split('-').filter(Boolean)
  const lang = parts[0]
  if (!lang) return null

  if (lang === 'zh') {
    const rest = new Set(parts.slice(1))
    if (rest.has('hant') || rest.has('tw') || rest.has('hk') || rest.has('mo')) {
      return 'zh-TW'
    }
    return 'zh-CN'
  }
  if (lang === 'es') return 'es'
  if (lang === 'ru') return 'ru'
  if (lang === 'en') return 'en'
  return null
}

export function resolveLocale(
  pref: LocalePreference,
  systemLocale?: string | null,
  fallbackLocale?: string | null
): SupportedLocale {
  if (pref !== 'auto' && isSupportedLocale(pref)) {
    return pref
  }
  const primary = matchLocaleTag(systemLocale)
  if (primary && primary !== 'en') {
    return primary
  }
  const secondary = matchLocaleTag(fallbackLocale)
  if (secondary && secondary !== 'en') {
    return secondary
  }
  return primary ?? secondary ?? 'en'
}

export function t(
  locale: SupportedLocale,
  key: MessageKey,
  vars?: Record<string, string | number>
): string {
  const catalog = MESSAGES[locale] ?? MESSAGES.en
  const template = catalog[key] ?? MESSAGES.en[key] ?? key
  if (!vars) return template
  return template.replace(/\{([a-zA-Z0-9_]+)\}/g, (match, name: string) =>
    Object.prototype.hasOwnProperty.call(vars, name) ? String(vars[name]) : match
  )
}

export function daemonStateLabel(
  locale: SupportedLocale,
  state: SkyGlideStateSnapshot['daemonState']
): string {
  const keyMap: Record<SkyGlideStateSnapshot['daemonState'], MessageKey> = {
    starting: 'daemon.starting',
    running: 'daemon.running',
    stopped: 'daemon.stopped',
    binary_missing: 'daemon.binary_missing',
    error: 'daemon.error'
  }
  return t(locale, keyMap[state] ?? 'daemon.error')
}

export function executionModeLabel(locale: SupportedLocale, mode: ExecutionMode): string {
  const keyMap: Record<ExecutionMode, MessageKey> = {
    preview: 'mode.preview',
    background: 'mode.background',
    drive: 'mode.drive'
  }
  return t(locale, keyMap[mode] ?? 'mode.preview')
}

export function warmStateLabel(locale: SupportedLocale, state: WarmSessionState): string {
  const keyMap: Record<WarmSessionState, MessageKey> = {
    disabled: 'warm.disabled',
    cold: 'warm.cold',
    warming: 'warm.warming',
    warm: 'warm.warm',
    busy: 'warm.busy',
    error: 'warm.error'
  }
  return t(locale, keyMap[state] ?? 'warm.cold')
}

export function formatWarmSession(
  locale: SupportedLocale,
  state: WarmSessionState,
  turns: number
): string {
  const label = warmStateLabel(locale, state)
  if (state === 'disabled' || turns <= 0) return label
  if (locale === 'ru') {
    const mod10 = turns % 10
    const mod100 = turns % 100
    if (mod10 === 1 && mod100 !== 11) {
      return t(locale, 'warm.withTurnsOne', { state: label, count: turns })
    }
    if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) {
      return t(locale, 'warm.withTurnsFew', { state: label, count: turns })
    }
    return t(locale, 'warm.withTurnsMany', { state: label, count: turns })
  }
  const key = turns === 1 ? 'warm.withTurnsOne' : 'warm.withTurnsMany'
  return t(locale, key, { state: label, count: turns })
}

export function providerLabel(locale: SupportedLocale, provider: PlannerProvider): string {
  const keyMap: Record<PlannerProvider, MessageKey> = {
    auto: 'provider.auto',
    'antigravity-cli': 'provider.antigravity-cli',
    'claude-cli': 'provider.claude-cli',
    'codex-cli': 'provider.codex-cli',
    'gemini-cli': 'provider.gemini-cli',
    'openai-compatible': 'provider.openai-compatible'
  }
  return t(locale, keyMap[provider] ?? 'provider.auto')
}

export function overlayStateLabel(locale: SupportedLocale, state: OverlayState): string {
  const keyMap: Record<OverlayState, MessageKey> = {
    running: 'overlay.running',
    stopped: 'overlay.stopped',
    not_built: 'overlay.not_built',
    error: 'overlay.error'
  }
  return t(locale, keyMap[state] ?? 'overlay.stopped')
}

export function voiceEngineLabel(locale: SupportedLocale, engine: VoiceEngine): string {
  if (engine === 'local-whisper') {
    return t(locale, 'voice.engine.local-whisper')
  }
  if (engine === 'cloud-realtime') {
    return t(locale, 'voice.engine.cloud-realtime')
  }
  return t(
    locale,
    engine === 'openai-compatible' ? 'voice.engine.openai-compatible' : 'voice.engine.apple'
  )
}

export function voiceBadgeLabel(locale: SupportedLocale, badge?: string | null): string | null {
  switch (badge) {
    case 'discovered':
      return t(locale, 'voice.hub.badge.discovered')
    case 'system':
      return t(locale, 'voice.hub.badge.system')
    case 'metal':
      return t(locale, 'voice.hub.badge.metal')
    case 'realtime':
      return t(locale, 'voice.hub.badge.realtime')
    case 'cloud':
      return t(locale, 'voice.hub.badge.cloud')
    case 'custom':
      return t(locale, 'voice.hub.badge.custom')
    default:
      return null
  }
}

export function voiceQualityLabel(
  locale: SupportedLocale,
  quality: 'excellent' | 'good' | 'basic'
): string {
  switch (quality) {
    case 'excellent':
      return t(locale, 'voice.hub.quality.excellent')
    case 'basic':
      return t(locale, 'voice.hub.quality.basic')
    default:
      return t(locale, 'voice.hub.quality.good')
  }
}

export function formatPresetSize(locale: SupportedLocale, bytes: number): string {
  if (!bytes || bytes <= 0) {
    return t(locale, 'voice.hub.sizeZero')
  }
  const mb = Math.max(1, Math.round(bytes / (1024 * 1024)))
  return locale === 'ru' ? `${mb} МБ` : `${mb} MB`
}

export function getSpeechLanguageOptions(
  locale: SupportedLocale
): { value: 'auto' | 'zh-CN' | 'zh-TW' | 'en' | 'es' | 'ru'; label: string }[] {
  return [
    { value: 'auto', label: t(locale, 'voice.hub.languageAuto') },
    { value: 'zh-CN', label: '简体中文' },
    { value: 'zh-TW', label: '繁體中文' },
    { value: 'en', label: 'English' },
    { value: 'es', label: 'Español' },
    { value: 'ru', label: 'Русский' }
  ]
}

export function runStatusLabel(locale: SupportedLocale, status: string): string {
  const outcomes: Record<string, string> = { draft: '仅草稿', filled: '已填入', executed: '已执行', verified: '已验证', unverified: '未验证', 'unverified-write': '写入未验证', 'sent-unverified': '发送待核实', 'target-changed': '目标已变化', 'target-unverified': '目标未确认', 'duplicate-blocked': '已拦截重复提交', 'timeout': '超时' }
  if (locale.startsWith('zh') && Object.hasOwn(outcomes, status)) return outcomes[status]
  const normalized = status.trim().toLowerCase()
  const keyMap: Record<string, MessageKey> = {
    ok: 'runStatus.ok',
    preview: 'runStatus.preview',
    error: 'runStatus.error',
    failed: 'runStatus.failed',
    aborted: 'runStatus.aborted',
    stopped: 'runStatus.stopped',
    skipped: 'runStatus.skipped',
    blocked: 'runStatus.blocked'
  }
  const key = keyMap[normalized]
  return key ? t(locale, key) : status
}

export function bootstrapStageLabel(locale: SupportedLocale, stage?: string): string | null {
  if (!stage) return null
  const keyMap: Record<string, MessageKey> = {
    downloading_checksums: 'bootstrap.stage.downloading_checksums',
    downloading_archive: 'bootstrap.stage.downloading_archive',
    verifying_sha256: 'bootstrap.stage.verifying_sha256',
    verifying_archive: 'bootstrap.stage.verifying_archive',
    extracting: 'bootstrap.stage.extracting',
    verifying_signature: 'bootstrap.stage.verifying_signature'
  }
  const key = keyMap[stage]
  return key ? t(locale, key) : null
}

export function getLanguageOptions(
  locale: SupportedLocale
): { value: LocalePreference; label: string }[] {
  return [
    { value: 'auto', label: t(locale, 'language.auto') },
    ...SUPPORTED_LOCALES.map((code) => ({
      value: code,
      label: LOCALE_NATIVE_LABELS[code]
    }))
  ]
}
