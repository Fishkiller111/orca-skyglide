import { spawn } from 'node:child_process'
import {
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readlinkSync,
  symlinkSync,
  rmSync,
  writeFileSync
} from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { inflateSync } from 'node:zlib'
import { assert, describe, mockHost, mount, mountWorker, test } from 'orca/testing'
import {
  formatWarmSession,
  MESSAGES,
  resolveLocale,
  SUPPORTED_LOCALES,
  t,
  type MessageKey,
  type SupportedLocale
} from '../src/i18n.ts'
import * as panel from '../src/panel.tsx'
import * as worker from '../src/worker.ts'
import type { SkyGlideStateSnapshot } from '../src/protocol.ts'

function sampleState(overrides: Partial<SkyGlideStateSnapshot> = {}): SkyGlideStateSnapshot {
  return {
    daemonState: 'running',
    daemonVersion: '0.9.3',
    daemonPath: '/tmp/skyglide-daemon',
    overlayState: 'running',
    overlayPath: '/tmp/SkyGlideOverlay',
    bootstrapState: {
      status: 'ready',
      installedVersion: '0.9.3',
      expectedVersion: '0.9.3',
      error: null
    },
    skillStatus: {
      installed: false,
      linkedPath: '/tmp/test-skills/skyglide',
      sourcePath: '/repo/skills/skyglide',
      cliInstalled: false,
      cliPath: '/tmp/test-bin/skyglide',
      conflict: null
    },
    mcpUrl: 'http://127.0.0.1:17420/mcp',
    uptimeMs: 1200,
    lastError: null,
    hasApiKey: false,
    hasSpeechApiKey: false,
    permissions: {
      accessibilityTrusted: true,
      screenRecordingGranted: true,
      platform: 'macos'
    },
    config: {
      host: '127.0.0.1',
      port: 17420,
      defaultMode: 'preview',
      plannerProvider: 'auto',
      resolvedPlannerProvider: 'antigravity-cli',
      accountLabel: 'Antigravity CLI (test@example.com)',
      plannerBaseUrl: 'https://api.openai.com/v1',
      plannerModel: 'gemini-4-hydrogen-low',
      configuredPlannerModel: '',
      availableModels: ['gemini-4-hydrogen-low', 'gemini-4-neon-low', 'claude-sonnet-5-5-low'],
      warmSessionState: 'warm',
      warmSessionTurns: 1,
      warmSessionError: null,
      plannerReady: true,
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
      activeVoiceLabel: 'Apple SpeechAnalyzer',
      speechHasApiKey: false
    },
    voicePresets: {
      activePresetId: 'apple-speech',
      activeVoiceLabel: 'Apple SpeechAnalyzer',
      voiceEngine: 'apple',
      speechLanguage: 'auto',
      discoveredCount: 1,
      modelsDir: '/tmp/skyglide-models',
      presets: [
        {
          id: 'discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit',
          tab: 'local',
          kind: 'discovered-local',
          engine: 'openai-compatible',
          name: 'Qwen3-ASR-0.6B (17861)',
          subtitle: 'mlx-community/Qwen3-ASR-0.6B-8bit · http://127.0.0.1:17861/v1',
          badge: 'discovered',
          port: 17861,
          quality: 'excellent',
          sizeBytes: 0,
          status: 'ready',
          active: false,
          downloadable: false,
          deletable: false,
          requiresApiKey: false,
          baseUrl: 'http://127.0.0.1:17861/v1',
          modelId: 'mlx-community/Qwen3-ASR-0.6B-8bit'
        },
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
          active: true,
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
          subtitle: 'Fast multilingual Apple Silicon Metal model',
          badge: 'metal',
          quality: 'excellent',
          sizeBytes: 574041195,
          status: 'not_downloaded',
          active: false,
          downloadable: true,
          deletable: false,
          requiresApiKey: false,
          fileName: 'ggml-large-v3-turbo-q5_0.bin'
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
          status: 'ready',
          active: false,
          downloadable: true,
          deletable: true,
          requiresApiKey: false,
          fileName: 'ggml-tiny-q5_1.bin'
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
          status: 'needs_api_key',
          active: false,
          downloadable: false,
          deletable: false,
          requiresApiKey: true,
          baseUrl: 'https://api.groq.com/openai/v1',
          modelId: 'whisper-large-v3-turbo'
        }
      ]
    },
    activeRun: null,
    pendingApproval: null,
    liveSteps: [],
    history: [],
    ...overrides
  }
}

describe('SkyGlide worker', () => {
  test('registers commands, defaults to auto Orca account provider, supports warm/refresh handlers, and stores optional API key via secrets:own without logging it', async () => {
    process.env.SKYGLIDE_NO_SPAWN = '1'
    try {
      const host = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: {
          port: 17420,
          defaultMode: 'preview',
          plannerProvider: 'auto',
          plannerBaseUrl: 'https://api.openai.com/v1',
          plannerModel: '',
          daemonPath: '',
          enableVisionFallback: true,
          yieldOnMouseMove: true
        }
      })

      const w = await mountWorker(worker, { host })
      assert.equal(w.refusals.length, 0)

      const initial = await w.request('skyglide.getState', {})
      assert.equal(initial.config.defaultMode, 'preview')
      assert.equal(initial.config.plannerProvider, 'auto')
      assert.equal(initial.config.plannerModel, 'gemini-4-hydrogen-low')
      assert.equal(initial.hasApiKey, false)
      assert.ok(typeof initial.hostLocale === 'string' && initial.hostLocale.length > 0)

      // Cycle mode via command
      const cycled = await w.command('skyglide.toggleMode')
      assert.equal(cycled, 'SkyGlide mode: background')
      assert.equal(host.data().settings.defaultMode, 'background')

      // Warm & refresh handlers respond cleanly even when daemon isn't spawned in unit test
      const warmed = await w.request('skyglide.warmPlanner', { reset: true })
      assert.equal(warmed.config.plannerProvider, 'auto')
      const refreshed = await w.request('skyglide.refreshAccounts', {})
      assert.equal(refreshed.config.plannerProvider, 'auto')

      // Save planner provider + optional secret API key
      const secretValue = 'sk-super-secret-key-999'
      const saved = await w.request('skyglide.savePlanner', {
        plannerProvider: 'openai-compatible',
        plannerModel: 'gemini-2.5-flash',
        apiKey: secretValue
      })
      assert.equal(saved.hasApiKey, true)
      assert.equal(saved.config.plannerProvider, 'openai-compatible')
      assert.equal(saved.config.plannerModel, 'gemini-2.5-flash')
      assert.equal(host.data().settings.plannerProvider, 'openai-compatible')
      assert.equal(host.data().secrets.plannerApiKey, secretValue)
      assert.equal(
        w.logs.some((line) => line.includes(secretValue)),
        false
      )

      // Clearing model back to empty restores auto model selection
      const resetAuto = await w.request('skyglide.savePlanner', {
        plannerProvider: 'auto',
        plannerModel: ''
      })
      assert.equal(resetAuto.config.plannerProvider, 'auto')
      assert.equal(resetAuto.config.plannerModel, 'gemini-4-hydrogen-low')

      // Emergency stop command works cleanly
      const stopMsg = await w.command('skyglide.stop')
      assert.equal(typeof stopMsg, 'string')

      // v0.2 overlay toggle, voice open, speech settings & secret storage
      const toggled = await w.request('skyglide.toggleOverlay', { enabled: false })
      assert.equal(toggled.config.overlayEnabled, false)
      assert.equal(host.data().settings.overlayEnabled, false)

      const toggleCmd = await w.command('skyglide.toggleOverlay')
      assert.ok(typeof toggleCmd === 'string' && toggleCmd.includes('enabled'))
      assert.equal(host.data().settings.overlayEnabled, true)

      const openVoiceRes = await w.request('skyglide.openVoice', { locale: 'zh-CN' })
      assert.equal(typeof openVoiceRes.opened, 'boolean')
      const openVoiceCmd = await w.command('skyglide.openVoice')
      assert.equal(typeof openVoiceCmd, 'string')

      const speechSecret = 'sk-speech-secret-777'
      const savedSpeech = await w.request('skyglide.saveSpeech', {
        voiceEngine: 'openai-compatible',
        speechBaseUrl: 'http://127.0.0.1:9000/v1',
        speechModel: 'Qwen3-ASR-0.6B',
        speechApiKey: speechSecret
      })
      assert.equal(savedSpeech.hasSpeechApiKey, true)
      assert.equal(savedSpeech.config.voiceEngine, 'openai-compatible')
      assert.equal(savedSpeech.config.speechBaseUrl, 'http://127.0.0.1:9000/v1')
      assert.equal(savedSpeech.config.speechModel, 'Qwen3-ASR-0.6B')
      assert.equal(host.data().secrets.speechApiKey, speechSecret)
      assert.equal(
        w.logs.some((line) => line.includes(speechSecret)),
        false
      )

      const quickOffline = await w.request('skyglide.runQuickTask', {
        text: 'scroll down 3 lines',
        mode: 'preview'
      })
      assert.equal(quickOffline.status, 'error')

      // v0.3 settings (enableSomGrid, interactiveApproval) & respondApproval handler
      const savedV03 = await w.request('skyglide.savePlanner', {
        enableSomGrid: false,
        interactiveApproval: false
      })
      assert.equal(savedV03.config.enableSomGrid, false)
      assert.equal(savedV03.config.interactiveApproval, false)
      assert.equal(host.data().settings.enableSomGrid, false)
      assert.equal(host.data().settings.interactiveApproval, false)

      const aprRes = await w.request('skyglide.respondApproval', {
        approvalId: 'apr_test1',
        decision: 'deny'
      })
      assert.equal(aprRes.state.pendingApproval, null)

      // v1.0 retryBootstrap handler responds cleanly in test mode
      const bsRes = await w.request('skyglide.retryBootstrap', { force: false })
      assert.equal(bsRes.bootstrapState.expectedVersion, '0.9.3')

      // v1.1 voice preset RPCs persist voicePresetId & speechLanguage in storage:own
      const presets = await w.request('skyglide.getVoicePresets', { refresh: false, lang: 'zh-CN' })
      assert.ok(presets.presets.some((p) => p.id === 'apple-speech'))
      assert.ok(presets.presets.some((p) => p.id === 'whisper-large-v3-turbo-q5_0'))
      assert.ok(presets.presets.some((p) => p.id === 'cloud-groq-whisper-v3-turbo'))

      const langState = await w.request('skyglide.setSpeechLanguage', { language: 'zh-CN' })
      assert.equal(langState.config.speechLanguage, 'zh-CN')
      assert.equal(host.data().storage.speechLanguage, 'zh-CN')

      const cloudKey = 'gsk-voice-preset-secret-42'
      const actCloud = await w.request('skyglide.activateVoicePreset', {
        presetId: 'cloud-groq-whisper-v3-turbo',
        speechApiKey: cloudKey
      })
      assert.equal(actCloud.config.voicePresetId, 'cloud-groq-whisper-v3-turbo')
      assert.equal(actCloud.hasSpeechApiKey, true)
      assert.equal(host.data().storage.voicePresetId, 'cloud-groq-whisper-v3-turbo')
      assert.equal(host.data().secrets.speechApiKey, cloudKey)
      assert.equal(
        w.logs.some((line) => line.includes(cloudKey)),
        false
      )

      const dlRes = await w.request('skyglide.downloadVoicePreset', {
        presetId: 'whisper-tiny-q5_1',
        autoActivate: true
      })
      assert.ok(dlRes.voicePresets)
      const cancelRes = await w.request('skyglide.cancelVoiceDownload', {
        presetId: 'whisper-tiny-q5_1'
      })
      assert.ok(cancelRes.voicePresets)
      const delRes = await w.request('skyglide.deleteVoicePreset', {
        presetId: 'whisper-tiny-q5_1'
      })
      assert.ok(delRes.voicePresets)

      await w.deactivate()
    } finally {
      delete process.env.SKYGLIDE_NO_SPAWN
    }
  })

  test('persists activated discovered-local (17861), local-whisper, and cloud presets in storage:own across config syncs and worker restarts without clobbering to settings defaults', async () => {
    process.env.SKYGLIDE_NO_SPAWN = '1'
    try {
      const defaultSettings = {
        port: 17420,
        defaultMode: 'preview',
        plannerProvider: 'auto',
        plannerBaseUrl: 'https://api.openai.com/v1',
        plannerModel: '',
        daemonPath: '',
        enableVisionFallback: true,
        yieldOnMouseMove: true,
        voiceEngine: 'apple',
        speechBaseUrl: 'http://127.0.0.1:8000/v1',
        speechModel: 'Qwen3-ASR-0.6B'
      }

      // 1. Activate discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit
      const host1 = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: { ...defaultSettings }
      })
      const w1 = await mountWorker(worker, { host: host1 })
      const act17861 = await w1.request('skyglide.activateVoicePreset', {
        presetId: 'discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit'
      })
      assert.equal(act17861.config.voiceEngine, 'openai-compatible')
      assert.equal(
        act17861.config.voicePresetId,
        'discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit'
      )
      assert.equal(act17861.config.speechBaseUrl, 'http://127.0.0.1:17861/v1')
      assert.equal(act17861.config.speechModel, 'mlx-community/Qwen3-ASR-0.6B-8bit')
      assert.equal(act17861.config.activeVoiceLabel, 'Qwen3-ASR-0.6B (17861)')

      // Trigger settings mutation + syncConfigToDaemon via setMode & savePlanner
      const afterMode = await w1.request('skyglide.setMode', { mode: 'background' })
      assert.equal(afterMode.config.speechBaseUrl, 'http://127.0.0.1:17861/v1')
      assert.equal(afterMode.config.speechModel, 'mlx-community/Qwen3-ASR-0.6B-8bit')
      assert.equal(afterMode.config.voiceEngine, 'openai-compatible')

      const afterPlanner = await w1.request('skyglide.savePlanner', { enableSomGrid: false })
      assert.equal(afterPlanner.config.speechBaseUrl, 'http://127.0.0.1:17861/v1')
      assert.equal(afterPlanner.config.speechModel, 'mlx-community/Qwen3-ASR-0.6B-8bit')
      const persistedStorage1 = structuredClone(host1.data().storage) as Record<string, any>
      await w1.deactivate()

      // Simulate worker restart with fresh settings defaults + persisted storage:own
      const host1Restart = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: { ...defaultSettings },
        storage: persistedStorage1
      })
      const w1Restart = await mountWorker(worker, { host: host1Restart })
      const stateAfterRestart1 = await w1Restart.request('skyglide.getState', {})
      assert.equal(stateAfterRestart1.config.voiceEngine, 'openai-compatible')
      assert.equal(
        stateAfterRestart1.config.voicePresetId,
        'discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit'
      )
      assert.equal(stateAfterRestart1.config.speechBaseUrl, 'http://127.0.0.1:17861/v1')
      assert.equal(stateAfterRestart1.config.speechModel, 'mlx-community/Qwen3-ASR-0.6B-8bit')
      assert.equal(stateAfterRestart1.config.activeVoiceLabel, 'Qwen3-ASR-0.6B (17861)')

      // 2. Activate local-whisper (whisper-tiny-q5_1) -> survives sync & restart without reverting to apple
      const actWhisper = await w1Restart.request('skyglide.activateVoicePreset', {
        presetId: 'whisper-tiny-q5_1'
      })
      assert.equal(actWhisper.config.voiceEngine, 'local-whisper')
      assert.equal(actWhisper.config.voicePresetId, 'whisper-tiny-q5_1')
      assert.equal(actWhisper.config.speechModel, 'ggml-tiny-q5_1.bin')
      const afterToggle = await w1Restart.request('skyglide.toggleOverlay', { enabled: false })
      assert.equal(afterToggle.config.voiceEngine, 'local-whisper')
      assert.equal(afterToggle.config.voicePresetId, 'whisper-tiny-q5_1')
      const persistedStorage2 = structuredClone(host1Restart.data().storage) as Record<string, any>
      await w1Restart.deactivate()

      const host2Restart = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: { ...defaultSettings },
        storage: persistedStorage2
      })
      const w2Restart = await mountWorker(worker, { host: host2Restart })
      const stateAfterRestart2 = await w2Restart.request('skyglide.getState', {})
      assert.equal(stateAfterRestart2.config.voiceEngine, 'local-whisper')
      assert.equal(stateAfterRestart2.config.voicePresetId, 'whisper-tiny-q5_1')
      assert.equal(stateAfterRestart2.config.speechModel, 'ggml-tiny-q5_1.bin')

      // 3. Activate cloud-groq-whisper-v3-turbo -> preserves Groq URL & model across sync & restart
      const actGroq = await w2Restart.request('skyglide.activateVoicePreset', {
        presetId: 'cloud-groq-whisper-v3-turbo',
        speechApiKey: 'gsk-regression-test-key'
      })
      assert.equal(actGroq.config.voiceEngine, 'openai-compatible')
      assert.equal(actGroq.config.voicePresetId, 'cloud-groq-whisper-v3-turbo')
      assert.equal(actGroq.config.speechBaseUrl, 'https://api.groq.com/openai/v1')
      assert.equal(actGroq.config.speechModel, 'whisper-large-v3-turbo')
      const persistedStorage3 = structuredClone(host2Restart.data().storage) as Record<string, any>
      const persistedSecrets3 = structuredClone(host2Restart.data().secrets) as Record<string, string>
      await w2Restart.deactivate()

      const host3Restart = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: { ...defaultSettings },
        storage: persistedStorage3,
        secrets: persistedSecrets3
      })
      const w3Restart = await mountWorker(worker, { host: host3Restart })
      const stateAfterRestart3 = await w3Restart.request('skyglide.getState', {})
      assert.equal(stateAfterRestart3.config.voiceEngine, 'openai-compatible')
      assert.equal(stateAfterRestart3.config.voicePresetId, 'cloud-groq-whisper-v3-turbo')
      assert.equal(stateAfterRestart3.config.speechBaseUrl, 'https://api.groq.com/openai/v1')
      assert.equal(stateAfterRestart3.config.speechModel, 'whisper-large-v3-turbo')
      await w3Restart.deactivate()
    } finally {
      delete process.env.SKYGLIDE_NO_SPAWN
    }
  })

  test('manages /skyglide skill install, status, conflict guard, and uninstall inside isolated SKYGLIDE_SKILLS_DIR', async () => {
    const tmpRoot = mkdtempSync(join(tmpdir(), 'skyglide-skill-test-'))
    const tempSkillsDir = join(tmpRoot, 'skills')
    const tempBinDir = join(tmpRoot, 'bin')
    const prevNoSpawn = process.env.SKYGLIDE_NO_SPAWN
    const prevSkillsDir = process.env.SKYGLIDE_SKILLS_DIR
    const prevBinDir = process.env.SKYGLIDE_BIN_DIR

    process.env.SKYGLIDE_NO_SPAWN = '1'
    process.env.SKYGLIDE_SKILLS_DIR = tempSkillsDir
    process.env.SKYGLIDE_BIN_DIR = tempBinDir

    try {
      const host = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: { port: 17420, defaultMode: 'preview' }
      })
      const w = await mountWorker(worker, { host })

      const initialStatus = await w.request('skyglide.getSkillStatus', {})
      assert.equal(initialStatus.installed, false)
      assert.equal(initialStatus.linkedPath, join(tempSkillsDir, 'skyglide'))
      assert.ok(initialStatus.sourcePath && initialStatus.sourcePath.endsWith('skills/skyglide'))
      assert.equal(initialStatus.conflict, null)

      const installed = await w.request('skyglide.installSkill', {})
      assert.equal(installed.installed, true)
      assert.equal(installed.conflict, null)
      assert.ok(lstatSync(installed.linkedPath).isSymbolicLink())
      assert.ok(existsSync(join(installed.linkedPath, 'SKILL.md')))

      // Idempotent reinstall succeeds cleanly
      const reinstalled = await w.request('skyglide.installSkill', {})
      assert.equal(reinstalled.installed, true)
      assert.equal(reinstalled.conflict, null)

      // Uninstall removes symlink cleanly
      const removed = await w.request('skyglide.uninstallSkill', {})
      assert.equal(removed.installed, false)
      assert.equal(existsSync(removed.linkedPath), false)

      const appSkill = join(tmpRoot, 'SkyGlide.app/Contents/Resources/skills/skyglide')
      const appCli = join(tmpRoot, 'SkyGlide.app/Contents/Helpers/skyglide-daemon')
      mkdirSync(tempBinDir, { recursive: true })
      symlinkSync(appSkill, installed.linkedPath)
      symlinkSync(appCli, installed.cliPath)
      await w.request('skyglide.installSkill', {})
      await w.request('skyglide.uninstallSkill', {})
      assert.equal(readlinkSync(installed.linkedPath), appSkill)
      assert.equal(readlinkSync(installed.cliPath), appCli)
      rmSync(installed.linkedPath)
      rmSync(installed.cliPath)

      // Refuses to overwrite an existing non-symlink directory
      mkdirSync(join(tempSkillsDir, 'skyglide'), { recursive: true })
      const conflictStatus = await w.request('skyglide.installSkill', {})
      assert.equal(conflictStatus.installed, false)
      assert.ok(conflictStatus.conflict && conflictStatus.conflict.includes('non-symlink'))

      // Refuses to delete a non-symlink directory on uninstall
      const uninstallConflict = await w.request('skyglide.uninstallSkill', {})
      assert.ok(uninstallConflict.conflict && uninstallConflict.conflict.includes('non-symlink'))
      assert.equal(existsSync(join(tempSkillsDir, 'skyglide')), true)

      await w.deactivate()
    } finally {
      if (prevNoSpawn === undefined) delete process.env.SKYGLIDE_NO_SPAWN
      else process.env.SKYGLIDE_NO_SPAWN = prevNoSpawn
      if (prevSkillsDir === undefined) delete process.env.SKYGLIDE_SKILLS_DIR
      else process.env.SKYGLIDE_SKILLS_DIR = prevSkillsDir
      if (prevBinDir === undefined) delete process.env.SKYGLIDE_BIN_DIR
      else process.env.SKYGLIDE_BIN_DIR = prevBinDir
      rmSync(tmpRoot, { recursive: true, force: true })
    }
  })
})

describe('SkyGlide panel (v1.2 Skydive 3-View UI)', () => {
  test('navigates home -> active -> settings -> active -> home, dispatches voice & text commands, installs skill, and saves planner/BYOK config', async () => {
    let stopCalls = 0
    let warmCalls = 0
    let refreshCalls = 0
    let toggleOverlayCalls = 0
    let openVoiceCalls = 0
    let testOverlayCalls = 0
    let skillInstallCalls = 0
    let skillUninstallCalls = 0
    let dispatchPayload: Record<string, unknown> | null = null
    let savedPayload: Record<string, unknown> | null = null
    let savedSpeechPayload: Record<string, unknown> | null = null

    const host = mockHost({
      capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
      requests: {
        'skyglide.getState': () =>
          sampleState({
            history: [
              {
                runId: 'run_abc1',
                op: 'task',
                mode: 'background',
                goal: 'Update workspace title',
                app: 'Acme Settings',
                status: 'ok',
                startedAtMs: 1700000000000,
                finishedAtMs: 1700000000090,
                telemetry: {
                  observeMs: 12,
                  firstTokenMs: 31,
                  firstInputMs: 38,
                  dispatchMs: 15,
                  totalMs: 90,
                  stepsDispatched: 2,
                  reads: 2,
                  plannerRounds: 1,
                  visionUpgrades: 0,
                  localFastPath: false
                },
                steps: []
              }
            ]
          }),
        'skyglide.stop': () => {
          stopCalls += 1
          return { stopped: true, runId: 'run_live_1' }
        },
        'skyglide.warmPlanner': () => {
          warmCalls += 1
          return sampleState({
            config: {
              ...sampleState().config,
              warmSessionState: 'warming',
              warmSessionTurns: 0
            }
          })
        },
        'skyglide.refreshAccounts': () => {
          refreshCalls += 1
          return sampleState()
        },
        'skyglide.toggleOverlay': () => {
          toggleOverlayCalls += 1
          return sampleState({
            overlayState: 'stopped',
            config: {
              ...sampleState().config,
              overlayEnabled: false
            }
          })
        },
        'skyglide.openVoice': () => {
          openVoiceCalls += 1
          return { opened: true, overlayState: 'running' as const }
        },
        'skyglide.testOverlay': () => {
          testOverlayCalls += 1
          return { ok: true }
        },
        'skyglide.dispatchTask': (input) => {
          dispatchPayload = input as Record<string, unknown>
          return {
            runId: 'run_quick_1',
            status: 'preview',
            mode: 'preview' as const,
            totalMs: 18,
            stepsCount: 1
          }
        },
        'skyglide.installSkill': () => {
          skillInstallCalls += 1
          return {
            installed: true,
            linkedPath: '/tmp/test-skills/skyglide',
            sourcePath: '/repo/skills/skyglide',
            cliInstalled: true,
            cliPath: '/tmp/test-bin/skyglide',
            conflict: null
          }
        },
        'skyglide.uninstallSkill': () => {
          skillUninstallCalls += 1
          return {
            installed: false,
            linkedPath: '/tmp/test-skills/skyglide',
            sourcePath: '/repo/skills/skyglide',
            cliInstalled: false,
            cliPath: '/tmp/test-bin/skyglide',
            conflict: null
          }
        },
        'skyglide.saveSpeech': (input) => {
          savedSpeechPayload = input as Record<string, unknown>
          const req = input as {
            voiceEngine?: 'apple' | 'openai-compatible'
            speechBaseUrl?: string
            speechModel?: string
            speechApiKey?: string
          }
          return sampleState({
            hasSpeechApiKey: Boolean(req.speechApiKey),
            config: {
              ...sampleState().config,
              voiceEngine: req.voiceEngine ?? 'apple',
              speechBaseUrl: req.speechBaseUrl ?? 'http://127.0.0.1:8000/v1',
              speechModel: req.speechModel ?? 'Qwen3-ASR-0.6B',
              speechHasApiKey: Boolean(req.speechApiKey)
            }
          })
        },
        'skyglide.savePlanner': (input) => {
          savedPayload = input as Record<string, unknown>
          const req = input as {
            plannerProvider?: SkyGlideStateSnapshot['config']['plannerProvider']
            plannerModel?: string
            apiKey?: string
          }
          return sampleState({
            hasApiKey: Boolean(req.apiKey),
            config: {
              ...sampleState().config,
              plannerProvider: req.plannerProvider ?? 'auto',
              plannerModel: req.plannerModel || 'gemini-4-hydrogen-low',
              configuredPlannerModel: req.plannerModel ?? '',
              plannerReady: true
            }
          })
        }
      }
    })

    const p = await mount(panel, { host, locale: 'en-US' })
    assert.equal(p.errors.length, 0)
    assert.equal(p.warnings.length, 0)
    assert.equal(p.refusals.length, 0)

    // View 1: Home View shows circular hero emblem (no square icon.png crop), Enter SkyGlide Mode trigger + Settings icon (no tabs!)
    const heroImage = p.find({ type: 'Image' })
    assert.ok(heroImage)
    assert.equal(heroImage.props.src, 'assets/hero-emblem.png')
    assert.equal(heroImage.props.size, 'sm')
    assert.equal(heroImage.props.fit, 'contain')
    assert.equal(heroImage.props.rounded, undefined)
    assert.ok(p.find({ type: 'Button', text: 'Enter SkyGlide Mode' }))
    assert.ok(p.find({ type: 'IconButton', label: 'Settings' }))
    assert.equal(p.find({ type: 'Tabs' }), null)

    // Enter Active SkyGlide Mode
    await p.press({ type: 'Button', text: 'Enter SkyGlide Mode' })
    assert.ok(p.find({ type: 'Input', label: 'SkyGlide instruction' }))
    assert.ok(p.find({ type: 'Button', text: 'Exit' }))

    // Trigger integrated Voice button & Text composer in Active Mode
    await p.press({ type: 'Button', text: '🎙️ Voice' })
    assert.equal(openVoiceCalls, 1)

    await p.type({ type: 'Input', label: 'SkyGlide instruction' }, 'scroll down 3 lines', {
      replace: true
    })
    await p.press({ type: 'IconButton', label: 'Send command' })
    assert.ok(dispatchPayload)
    assert.equal(dispatchPayload.text, 'scroll down 3 lines')

    // Push a live step event into Active Mode stream
    await p.post('skyglide.event', {
      type: 'step',
      runId: 'run_live_1',
      step: {
        index: 0,
        verb: 'fill',
        target: 'Project Name',
        status: 'ok',
        detail: 'set #2=0.1',
        elapsedMs: 5
      }
    })
    assert.ok(p.find({ type: 'ListItem', title: 'fill Project Name' }))

    // Open Settings from Active Mode -> starts on Voice tab; switch to System & Engine tabs
    await p.press({ type: 'IconButton', label: 'Settings' })
    assert.ok(p.find({ type: 'Tabs', label: 'Settings' }))

    // Switch to System tab -> Install & Remove /skyglide skill
    await p.select({ type: 'Tabs', label: 'Settings' }, 'system')
    assert.ok(p.find({ type: 'Card', label: 'Universal Skill (/skyglide)' }))
    await p.press({ type: 'Button', text: 'Sync' })
    assert.equal(skillInstallCalls, 1)
    assert.ok(p.find({ type: 'Badge', text: 'Ready · Type /skyglide' }))
    await p.press({ type: 'Button', text: 'Remove' })
    assert.equal(skillUninstallCalls, 1)

    // Diagnostics & Maintenance collapsed by default -> expand for Demo Pointer & Emergency Stop
    assert.equal(p.find({ type: 'Button', text: 'Emergency Stop' }), null)
    await p.toggle({ type: 'Collapsible', label: 'Diagnostics & Maintenance' })
    await p.press({ type: 'Button', text: 'Demo Pointer' })
    assert.equal(testOverlayCalls, 1)
    await p.press({ type: 'Button', text: 'Emergency Stop' })
    assert.equal(stopCalls, 1)

    // Switch to Engine tab -> Planner actions & discovered model selection
    await p.select({ type: 'Tabs', label: 'Settings' }, 'engine')
    await p.press({ type: 'IconButton', label: 'Refresh Accounts' })
    assert.equal(refreshCalls, 1)
    await p.select({ type: 'Select', label: 'Discovered Models' }, 'gemini-4-neon-low')
    await p.press({ type: 'Button', text: 'Save' })
    assert.ok(savedPayload)
    assert.equal(savedPayload.plannerModel, 'gemini-4-neon-low')

    // Expand Custom Planner API (auto-opens on openai-compatible) and save API key + pre-warm
    await p.select({ type: 'Select', label: 'Planner Provider' }, 'openai-compatible')
    await p.toggle({ type: 'Collapsible', label: 'Custom Planner API' })
    await p.press({ type: 'Button', text: 'Pre-warm / Reset Session' })
    assert.equal(warmCalls, 1)
    await p.type({ type: 'Input', label: 'Planner Model' }, 'gpt-4.1-nano', { replace: true })
    await p.type({ type: 'Input', label: 'Planner API Key' }, 'sk-panel-test-key', {
      replace: true
    })
    await p.press({ type: 'Button', text: 'Save API Settings' })
    assert.ok(savedPayload)
    assert.equal(savedPayload.plannerProvider, 'openai-compatible')
    assert.equal(savedPayload.plannerModel, 'gpt-4.1-nano')
    assert.equal(savedPayload.apiKey, 'sk-panel-test-key')

    // Expand Control & Safety Options -> toggle overlay switch
    await p.toggle({ type: 'Collapsible', label: 'Control & Safety Options' })
    await p.toggle({ type: 'Switch', label: 'Frosted Virtual Pointer Overlay' })
    assert.equal(toggleOverlayCalls, 1)

    // Switch to Voice tab -> Live Cloud -> expand STT & Custom OpenAI-Compatible
    await p.select({ type: 'Tabs', label: 'Settings' }, 'voice')
    await p.press({ type: 'Button', text: 'Live Cloud' })
    await p.toggle({ type: 'Collapsible', label: 'Cloud Speech-to-Text (STT)' })
    await p.toggle({ type: 'Collapsible', label: 'Advanced / Custom OpenAI-Compatible' })
    await p.type({ type: 'Input', label: 'Speech ASR Model' }, 'Qwen3-ASR-0.6B', { replace: true })
    await p.type({ type: 'Input', label: 'Speech API Key' }, 'sk-asr-panel-key', { replace: true })
    await p.press({ type: 'Button', text: 'Save Voice Settings' })
    assert.ok(savedSpeechPayload)
    assert.equal(savedSpeechPayload.voiceEngine, 'openai-compatible')
    assert.equal(savedSpeechPayload.voicePresetId, 'cloud-custom')
    assert.equal(savedSpeechPayload.speechModel, 'Qwen3-ASR-0.6B')
    assert.equal(savedSpeechPayload.speechApiKey, 'sk-asr-panel-key')

    // Back from Settings returns to Active Mode, then Exit returns to Home View
    await p.press({ type: 'Button', text: '← Back' })
    assert.ok(p.find({ type: 'Input', label: 'SkyGlide instruction' }))
    await p.press({ type: 'Button', text: 'Exit' })
    assert.ok(p.find({ type: 'Button', text: 'Enter SkyGlide Mode' }))

    p.unmount()
  })

  test('renders Orca-style Voice Model Preset Hub inside Settings with discovery, 1-click download/cancel/delete, cloud inline key, and spoken language scoring', async () => {
    const activatedIds: Array<{ presetId: string; speechApiKey?: string }> = []
    const downloadedIds: string[] = []
    const cancelledIds: string[] = []
    const deletedIds: string[] = []
    const selectedLangs: string[] = []
    let scanCount = 0

    const host = mockHost({
      capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
      requests: {
        'skyglide.getState': () => sampleState(),
        'skyglide.getVoicePresets': () => {
          scanCount += 1
          return sampleState().voicePresets!
        },
        'skyglide.activateVoicePreset': (input) => {
          const req = input as { presetId: string; speechApiKey?: string }
          activatedIds.push(req)
          const base = sampleState()
          return {
            ...base,
            hasSpeechApiKey: Boolean(req.speechApiKey || base.hasSpeechApiKey),
            config: {
              ...base.config,
              voicePresetId: req.presetId,
              activeVoiceLabel: req.presetId
            },
            voicePresets: {
              ...base.voicePresets!,
              activePresetId: req.presetId,
              activeVoiceLabel: req.presetId,
              presets: base.voicePresets!.presets.map((item) => ({
                ...item,
                active: item.id === req.presetId,
                status:
                  item.id === req.presetId && req.speechApiKey ? ('ready' as const) : item.status
              }))
            }
          }
        },
        'skyglide.downloadVoicePreset': (input) => {
          const req = input as { presetId: string }
          downloadedIds.push(req.presetId)
          const base = sampleState()
          return {
            ...base,
            voicePresets: {
              ...base.voicePresets!,
              presets: base.voicePresets!.presets.map((item) =>
                item.id === req.presetId
                  ? { ...item, status: 'downloading' as const, downloadPercent: 10 }
                  : item
              )
            }
          }
        },
        'skyglide.cancelVoiceDownload': (input) => {
          const req = input as { presetId: string }
          cancelledIds.push(req.presetId)
          return sampleState()
        },
        'skyglide.deleteVoicePreset': (input) => {
          const req = input as { presetId: string }
          deletedIds.push(req.presetId)
          return sampleState()
        },
        'skyglide.setSpeechLanguage': (input) => {
          const req = input as { language: 'auto' | 'zh-CN' | 'zh-TW' | 'en' | 'es' | 'ru' }
          selectedLangs.push(req.language)
          const base = sampleState()
          return {
            ...base,
            config: { ...base.config, speechLanguage: req.language },
            voicePresets: { ...base.voicePresets!, speechLanguage: req.language }
          }
        }
      }
    })

    const p = await mount(panel, { host, locale: 'en-US' })
    assert.equal(p.errors.length, 0)
    assert.equal(p.warnings.length, 0)

    await p.press({ type: 'IconButton', label: 'Settings' })
    assert.ok(p.find({ type: 'Tabs', label: 'Settings' }))
    assert.ok(p.find({ type: 'Button', text: 'Local Offline' }))

    // Scan local ASR services
    await p.press({ type: 'IconButton', label: 'Scan local ASR services' })
    assert.equal(scanCount, 1)

    // 1-click Download Whisper Large v3 Turbo + live SSE progress bar + Cancel
    await p.press({ type: 'Button', text: 'Download' })
    assert.deepEqual(downloadedIds, ['whisper-large-v3-turbo-q5_0'])

    await p.post('skyglide.event', {
      type: 'voice_preset_progress',
      presetId: 'whisper-large-v3-turbo-q5_0',
      downloadStatus: 'downloading',
      downloadPercent: 42,
      downloadedBytes: 241000000,
      totalBytes: 574041195
    })
    assert.ok(p.find({ type: 'Progress', label: 'Voice model download progress' }))

    await p.press({ type: 'Button', text: 'Cancel' })
    assert.deepEqual(cancelledIds, ['whisper-large-v3-turbo-q5_0'])

    // Delete ready local model
    await p.press({ type: 'IconButton', label: 'Delete model' })
    assert.deepEqual(deletedIds, ['whisper-tiny-q5_1'])

    // 1-click Enable discovered Qwen3-ASR
    await p.press({ type: 'Button', text: 'Enable' })
    assert.equal(activatedIds[0]?.presetId, 'discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit')

    // Spoken language selector updates language on Local Offline tab
    await p.select({ type: 'Select', label: 'Spoken Language' }, 'zh-CN')
    assert.deepEqual(selectedLangs, ['zh-CN'])

    // Switch to Live Cloud tab -> expand Cloud STT disclosure -> inline API Key + Save & Enable
    await p.press({ type: 'Button', text: 'Live Cloud' })
    assert.equal(p.find({ type: 'Input', label: 'Speech ASR Base URL' }), null)
    await p.toggle({ type: 'Collapsible', label: 'Cloud Speech-to-Text (STT)' })
    await p.press({ type: 'Button', text: 'Set Key' })
    await p.type({ type: 'Input', label: 'Groq Whisper Large v3 Turbo API Key' }, 'gsk-demo-key', {
      replace: true
    })
    const enabledSaveBtn = p
      .findAll({ type: 'Button', text: 'Save & Enable' })
      .find((el) => !el.disabled)
    assert.ok(enabledSaveBtn, 'Expected enabled Save & Enable button for Groq cloud preset')
    await p.press(enabledSaveBtn)
    assert.deepEqual(activatedIds[1], {
      presetId: 'cloud-groq-whisper-v3-turbo',
      speechApiKey: 'gsk-demo-key'
    })

    await p.unmount()
  })

  test('switches cleanly across all 5 languages (en, zh-CN, zh-TW, es, ru) and persists selection in storage:own', async () => {
    const host = mockHost({
      capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
      requests: {
        'skyglide.getState': () => sampleState()
      }
    })

    const p = await mount(panel, { host, locale: 'en-US' })
    assert.equal(p.errors.length, 0)
    assert.equal(p.warnings.length, 0)
    assert.equal(p.refusals.length, 0)

    // Go to Settings where the Interface Language selector lives
    await p.press({ type: 'IconButton', label: 'Settings' })

    const expectations: Record<
      SupportedLocale,
      {
        enter: string
        settingsTitle: string
        voiceTab: string
        engineTab: string
        systemTab: string
        back: string
      }
    > = {
      en: {
        enter: 'Enter SkyGlide Mode',
        settingsTitle: 'Settings',
        voiceTab: 'Voice',
        engineTab: 'Engine',
        systemTab: 'System',
        back: '← Back'
      },
      'zh-CN': {
        enter: '进入 SkyGlide 模式',
        settingsTitle: '设置',
        voiceTab: '语音',
        engineTab: '执行',
        systemTab: '系统',
        back: '← 返回'
      },
      'zh-TW': {
        enter: '進入 SkyGlide 模式',
        settingsTitle: '設定',
        voiceTab: '語音',
        engineTab: '執行',
        systemTab: '系統',
        back: '← 返回'
      },
      es: {
        enter: 'Entrar en modo SkyGlide',
        settingsTitle: 'Ajustes',
        voiceTab: 'Voz',
        engineTab: 'Motor',
        systemTab: 'Sistema',
        back: '← Volver'
      },
      ru: {
        enter: 'Войти в режим SkyGlide',
        settingsTitle: 'Настройки',
        voiceTab: 'Голос',
        engineTab: 'Движок',
        systemTab: 'Система',
        back: '← Назад'
      }
    }

    for (const loc of SUPPORTED_LOCALES) {
      const exp = expectations[loc]
      await p.select({ testId: 'language-select' }, loc)
      assert.equal(host.data().storage.uiLocale, loc)
      assert.equal(p.errors.length, 0)
      assert.equal(p.warnings.length, 0)

      assert.ok(p.find({ type: 'Tabs', label: exp.settingsTitle }), `missing tabs for ${loc}`)
      assert.ok(p.find({ type: 'Tab', label: exp.voiceTab }), `missing voice tab for ${loc}`)
      assert.ok(p.find({ type: 'Tab', label: exp.engineTab }), `missing engine tab for ${loc}`)
      assert.ok(p.find({ type: 'Tab', label: exp.systemTab }), `missing system tab for ${loc}`)

      // Navigate back to Home View and verify localized hero CTA, then re-open Settings
      await p.press({ type: 'Button', text: exp.back })
      assert.ok(p.find({ type: 'Button', text: exp.enter }), `missing enter button for ${loc}`)
      await p.press({ type: 'IconButton', label: exp.settingsTitle })
    }

    await p.unmount()
  })

  test('auto locale detects Orca env.locale and falls back to worker hostLocale on macOS', async () => {
    const hostTw = mockHost({
      capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
      requests: {
        'skyglide.getState': () => sampleState()
      }
    })
    const panelTw = await mount(panel, { host: hostTw, locale: 'zh-Hant-TW' })
    assert.ok(panelTw.find({ type: 'Button', text: '進入 SkyGlide 模式' }))
    await panelTw.unmount()

    const hostCn = mockHost({
      capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
      requests: {
        'skyglide.getState': () => sampleState({ hostLocale: 'zh-Hans-CN' })
      }
    })
    const panelCn = await mount(panel, { host: hostCn, locale: 'en-US' })
    assert.ok(panelCn.find({ type: 'Button', text: '进入 SkyGlide 模式' }))
    await panelCn.unmount()
  })

  test('renders inline Pending Risk Approval card in Active Mode and sends Allow Once / Deny responses', async () => {
    const responses: Array<{ approvalId: string; decision: string }> = []
    const pending = {
      approvalId: 'apr_ui_01',
      runId: 'run_ui_01',
      action: 'invoke Delete Account',
      code: 'risky-action-blocked',
      reason: 'Blocked sensitive action "Delete Account"',
      app: 'Acme Settings',
      windowTitle: 'Workspace Settings',
      bounds: { x: 310, y: 420, width: 140, height: 34 },
      createdAtMs: 1700000000000,
      expiresAtMs: 1700000030000,
      timeoutMs: 30000
    }

    const host = mockHost({
      capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
      requests: {
        'skyglide.getState': () => sampleState({ pendingApproval: pending }),
        'skyglide.respondApproval': (input) => {
          const req = input as { approvalId: string; decision: 'allow' | 'deny' }
          responses.push(req)
          return { ok: true, state: sampleState({ pendingApproval: null }) }
        }
      }
    })

    const p = await mount(panel, { host, locale: 'en-US' })
    assert.equal(p.errors.length, 0)
    assert.equal(p.warnings.length, 0)
    await p.press({ type: 'Button', text: 'Enter SkyGlide Mode' })
    assert.ok(p.find({ type: 'Button', text: 'Allow Once' }))
    assert.ok(p.find({ type: 'Button', text: 'Deny' }))
    await p.press({ type: 'Button', text: 'Allow Once' })
    assert.equal(responses.length, 1)
    assert.deepEqual(responses[0], { approvalId: 'apr_ui_01', decision: 'allow' })
    await p.unmount()
  })

  test('renders bootstrap progress and error retry banner on Home View only when bootstrapState is active', async () => {
    let retryCalls = 0
    const host = mockHost({
      capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
      requests: {
        'skyglide.getState': () =>
          sampleState({
            daemonState: 'binary_missing',
            bootstrapState: {
              status: 'error',
              stage: 'error',
              installedVersion: null,
              expectedVersion: '0.9.3',
              error: 'Network timeout while fetching SHA256SUMS.txt'
            }
          }),
        'skyglide.retryBootstrap': () => {
          retryCalls += 1
          return sampleState({
            daemonState: 'running',
            bootstrapState: {
              status: 'ready',
              stage: 'ready',
              percent: 100,
              installedVersion: '0.9.3',
              expectedVersion: '0.9.3',
              error: null
            }
          })
        }
      }
    })

    const p = await mount(panel, { host, locale: 'en-US' })
    assert.equal(p.errors.length, 0)
    assert.equal(p.warnings.length, 0)
    assert.ok(p.find({ type: 'Button', text: 'Retry Download' }))

    // Push downloading progress state -> shows Progress bar and hides Retry button
    await p.post(
      'skyglide.state',
      sampleState({
        daemonState: 'starting',
        bootstrapState: {
          status: 'downloading',
          stage: 'downloading_archive',
          percent: 55,
          installedVersion: null,
          expectedVersion: '0.9.3',
          error: null
        }
      })
    )
    assert.ok(p.find({ type: 'Progress', label: 'Binary installation progress' }))

    // Back to error -> click Retry Download
    await p.post(
      'skyglide.state',
      sampleState({
        daemonState: 'binary_missing',
        bootstrapState: {
          status: 'error',
          stage: 'error',
          installedVersion: null,
          expectedVersion: '0.9.3',
          error: 'Checksum mismatch'
        }
      })
    )
    await p.press({ type: 'Button', text: 'Retry Download' })
    assert.equal(retryCalls, 1)
    await p.unmount()
  })

  test('ships a transparent-background Retina RGBA hero-emblem.png so zero square corners can protrude', () => {
    const testDir = dirname(fileURLToPath(import.meta.url))
    const emblemPath = resolve(testDir, '..', 'assets', 'hero-emblem.png')
    assert.ok(existsSync(emblemPath), 'plugin/assets/hero-emblem.png must exist')

    const buf = readFileSync(emblemPath)
    assert.deepEqual(
      Array.from(buf.subarray(0, 8)),
      [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a],
      'hero-emblem.png must have a valid PNG signature'
    )

    let pos = 8
    let width = 0
    let height = 0
    let colorType = 0
    const idatChunks: Buffer[] = []
    while (pos + 8 <= buf.length) {
      const length = buf.readUInt32BE(pos)
      const type = buf.toString('ascii', pos + 4, pos + 8)
      const data = buf.subarray(pos + 8, pos + 8 + length)
      pos += 12 + length
      if (type === 'IHDR') {
        width = data.readUInt32BE(0)
        height = data.readUInt32BE(4)
        colorType = data[9] ?? 0
      } else if (type === 'IDAT') {
        idatChunks.push(data)
      }
    }

    assert.ok(width >= 256 && width === height, `expected Retina square emblem >=256px, got ${width}x${height}`)
    assert.equal(colorType, 6, 'hero-emblem.png must be RGBA (colorType 6) with alpha channel')

    const raw = inflateSync(Buffer.concat(idatChunks))
    const stride = width * 4
    const decodeRow = (rowIndex: number, prevRow: Uint8Array): Uint8Array => {
      const start = rowIndex * (1 + stride)
      const filter = raw[start] ?? 0
      const out = new Uint8Array(stride)
      for (let i = 0; i < stride; i += 1) {
        const x = raw[start + 1 + i] ?? 0
        const a = i >= 4 ? out[i - 4]! : 0
        const b = prevRow[i] ?? 0
        const c = i >= 4 ? prevRow[i - 4]! : 0
        let val = x
        if (filter === 1) val = (x + a) & 0xff
        else if (filter === 2) val = (x + b) & 0xff
        else if (filter === 3) val = (x + ((a + b) >> 1)) & 0xff
        else if (filter === 4) {
          const p = a + b - c
          const pa = Math.abs(p - a)
          const pb = Math.abs(p - b)
          const pc = Math.abs(p - c)
          const pr = pa <= pb && pa <= pc ? a : pb <= pc ? b : c
          val = (x + pr) & 0xff
        }
        out[i] = val
      }
      return out
    }

    let prev = new Uint8Array(stride)
    let firstRow = prev
    for (let y = 0; y < height; y += 1) {
      const row = decodeRow(y, prev)
      if (y === 0) firstRow = row
      prev = row
    }
    const lastRow = prev
    assert.equal(firstRow[3], 0, 'top-left corner must be fully transparent')
    assert.equal(firstRow[stride - 1], 0, 'top-right corner must be fully transparent')
    assert.equal(lastRow[3], 0, 'bottom-left corner must be fully transparent')
    assert.equal(lastRow[stride - 1], 0, 'bottom-right corner must be fully transparent')
  })
})

describe('SkyGlide i18n', () => {
  test('MESSAGES has full key and placeholder parity across all 5 languages', () => {
    const enKeys = Object.keys(MESSAGES.en) as MessageKey[]
    assert.ok(enKeys.length > 50)

    const placeholderPattern = /\{([a-zA-Z0-9_]+)\}/g
    const extractPlaceholders = (text: string): string[] =>
      Array.from(text.matchAll(placeholderPattern), (m) => m[1]).sort()

    for (const loc of SUPPORTED_LOCALES) {
      const catalog = MESSAGES[loc]
      const locKeys = Object.keys(catalog) as MessageKey[]
      assert.deepEqual(
        [...locKeys].sort(),
        [...enKeys].sort(),
        `Locale ${loc} key set mismatch with en`
      )

      for (const key of enKeys) {
        const value = catalog[key]
        assert.equal(typeof value, 'string', `Locale ${loc} key ${key} must be a string`)
        assert.ok(value.trim().length > 0, `Locale ${loc} key ${key} must be non-empty`)
        assert.deepEqual(
          extractPlaceholders(value),
          extractPlaceholders(MESSAGES.en[key]),
          `Locale ${loc} key ${key} placeholders mismatch with en`
        )
      }
    }
  })

  test('resolveLocale handles BCP-47, POSIX suffixes, fallbacks, and explicit overrides', () => {
    // Traditional Chinese variants
    assert.equal(resolveLocale('auto', 'zh-Hant-TW'), 'zh-TW')
    assert.equal(resolveLocale('auto', 'zh-Hant'), 'zh-TW')
    assert.equal(resolveLocale('auto', 'zh-HK'), 'zh-TW')
    assert.equal(resolveLocale('auto', 'zh-MO'), 'zh-TW')
    assert.equal(resolveLocale('auto', 'ZH_TW.UTF-8'), 'zh-TW')

    // Simplified Chinese variants
    assert.equal(resolveLocale('auto', 'zh-Hans-CN'), 'zh-CN')
    assert.equal(resolveLocale('auto', 'zh_CN.UTF-8'), 'zh-CN')
    assert.equal(resolveLocale('auto', 'zh-SG'), 'zh-CN')
    assert.equal(resolveLocale('auto', 'zh'), 'zh-CN')

    // Spanish & Russian variants
    assert.equal(resolveLocale('auto', 'es-419'), 'es')
    assert.equal(resolveLocale('auto', 'es_ES.UTF-8'), 'es')
    assert.equal(resolveLocale('auto', 'ru-RU'), 'ru')
    assert.equal(resolveLocale('auto', 'ru_RU.UTF-8'), 'ru')

    // Unsupported or POSIX locales fall back to English
    assert.equal(resolveLocale('auto', 'fr-FR'), 'en')
    assert.equal(resolveLocale('auto', 'ja-JP'), 'en')
    assert.equal(resolveLocale('auto', 'C.UTF-8'), 'en')
    assert.equal(resolveLocale('auto', 'POSIX'), 'en')
    assert.equal(resolveLocale('auto', null), 'en')
    assert.equal(resolveLocale('auto', undefined), 'en')

    // Host fallback when env.locale is English
    assert.equal(resolveLocale('auto', 'en-US', 'zh-Hans-CN'), 'zh-CN')
    assert.equal(resolveLocale('auto', 'es-ES', 'zh-Hans-CN'), 'es')
    assert.equal(resolveLocale('auto', 'en-US', 'fr-FR'), 'en')

    // Explicit overrides ignore systemLocale
    assert.equal(resolveLocale('en', 'zh-Hans-CN'), 'en')
    assert.equal(resolveLocale('zh-TW', 'en-US'), 'zh-TW')
    assert.equal(resolveLocale('ru', 'es-419'), 'ru')
  })

  test('t interpolates placeholders safely and formatWarmSession pluralizes naturally', () => {
    assert.equal(t('en', 'badge.session', { state: 'warm' }), 'session: warm')
    assert.equal(t('zh-CN', 'badge.session', { state: '已预热' }), '会话：已预热')
    assert.equal(formatWarmSession('en', 'warm', 1), 'warm (1 turn)')
    assert.equal(formatWarmSession('en', 'warm', 3), 'warm (3 turns)')
    assert.equal(formatWarmSession('zh-CN', 'warm', 2), '已预热（2 轮）')
    assert.equal(formatWarmSession('zh-TW', 'warm', 2), '已預熱（2 輪）')
    assert.equal(formatWarmSession('es', 'warm', 1), 'lista (1 turno)')
    assert.equal(formatWarmSession('es', 'warm', 4), 'lista (4 turnos)')
    assert.equal(formatWarmSession('ru', 'warm', 1), 'прогрета (1 ход)')
    assert.equal(formatWarmSession('ru', 'warm', 3), 'прогрета (3 хода)')
    assert.equal(formatWarmSession('ru', 'warm', 5), 'прогрета (5 ходов)')
    assert.equal(formatWarmSession('ru', 'disabled', 2), 'отключена')
  })

  test('nextLiveStepsState resets liveSteps cleanly across consecutive runs without accumulating index 0 entries', () => {
    const step0a = {
      index: 0,
      verb: 'launch',
      target: 'Unity',
      status: 'ok',
      detail: 'pressed Dock item "Unity"',
      elapsedMs: 12
    }
    const step1a = {
      index: 1,
      verb: 'move',
      target: 'Unity',
      status: 'ok',
      detail: 'moved',
      elapsedMs: 5
    }
    const step0b = {
      index: 0,
      verb: 'launch',
      target: 'Finder',
      status: 'ok',
      detail: 'pressed Dock item "Finder"',
      elapsedMs: 9
    }

    // Same run accumulates index 0 then index 1
    const r1 = worker.nextLiveStepsState([], null, 'run_1', step0a)
    assert.equal(r1.liveSteps.length, 1)
    assert.equal(r1.activeStepsRunId, 'run_1')

    const r2 = worker.nextLiveStepsState(r1.liveSteps, r1.activeStepsRunId, 'run_1', step1a)
    assert.equal(r2.liveSteps.length, 2)
    assert.equal(r2.liveSteps[1]?.index, 1)

    // New runId resets liveSteps cleanly even if run_started was missed
    const r3 = worker.nextLiveStepsState(r2.liveSteps, r2.activeStepsRunId, 'run_2', step0b)
    assert.equal(r3.liveSteps.length, 1)
    assert.equal(r3.liveSteps[0]?.target, 'Finder')
    assert.equal(r3.activeStepsRunId, 'run_2')

    // New index 0 with missing runId also resets instead of duplicating index 0
    const r4 = worker.nextLiveStepsState(r3.liveSteps, r3.activeStepsRunId, null, step0a)
    assert.equal(r4.liveSteps.length, 1)
    assert.equal(r4.liveSteps[0]?.target, 'Unity')
  })

  test('Active Mode mirrors live voiceSession state, subtitles, barge-in count, and toggles voice island', async () => {
    let toggleCalls = 0
    const liveVoiceState = sampleState({
      voiceSession: {
        open: true,
        phase: 'speaking',
        partialText: '帮我打开程序坞里的 Unity 3D',
        finalText: null,
        presetLabel: 'Qwen3-ASR-0.6B (17861)',
        bargeInCount: 1,
        updatedAtMs: 1700000002000
      }
    })

    const host = mockHost({
      capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
      storage: {
        uiLocale: 'zh-CN'
      },
      requests: {
        'skyglide.getState': () => liveVoiceState,
        'skyglide.openVoice': () => {
          toggleCalls += 1
          return {
            opened: true,
            toggled: true,
            overlayState: 'running',
            voiceSession: { ...liveVoiceState.voiceSession!, open: false, phase: 'closed' }
          }
        }
      }
    })

    const p = await mount(panel, { host, locale: 'zh-CN' })
    assert.equal(p.errors.length, 0)
    assert.equal(p.warnings.length, 0)
    await p.press({ type: 'Button', text: '进入 SkyGlide 模式' })
    assert.ok(
      p.find({ type: 'Text', text: '🎙️ 实时语音通话' }),
      'Active Mode should render Live Voice Call card title'
    )
    assert.ok(
      p.find({ type: 'Badge', text: '正在说话' }),
      'Active Mode should render speaking phase badge'
    )
    assert.ok(
      p.find({ type: 'Text', text: '帮我打开程序坞里的 Unity 3D' }),
      'Active Mode should render live voice partial subtitle'
    )
    assert.ok(
      p.find({ type: 'Badge', text: '打断 1 次' }),
      'Active Mode should render barge-in badge'
    )
    assert.ok(
      p.find({ type: 'Button', text: '🎙️ 实时通话中' }),
      'Mic button should display Live Call state when open'
    )

    // Live SSE voice_session_state event updates subtitle & phase reactively
    await p.post('skyglide.event', {
      type: 'voice_session_state',
      voiceSession: {
        open: true,
        phase: 'executing',
        partialText: null,
        finalText: '帮我打开程序坞里的 Unity 3D',
        presetLabel: 'Qwen3-ASR-0.6B (17861)',
        bargeInCount: 2,
        updatedAtMs: 1700000003000
      }
    })
    assert.ok(
      p.find({ type: 'Badge', text: '正在执行' }),
      'Phase badge should update to executing'
    )
    assert.ok(
      p.find({ type: 'Badge', text: '打断 2 次' }),
      'Barge-in count should update reactively'
    )

    // Pressing the Live Call button invokes skyglide.openVoice (which calls POST /overlay/voice/toggle)
    await p.press({ type: 'Button', text: '🎙️ 实时通话中' })
    assert.equal(toggleCalls, 1)
    await p.unmount()
  })

  test('persists switching between discovered:17861 and all 3 Cloud Realtime providers across syncs and worker restarts without leaking secrets', async () => {
    process.env.SKYGLIDE_NO_SPAWN = '1'
    const defaultSettings = {
      port: 17420,
      defaultMode: 'preview',
      voiceEngine: 'apple',
      speechBaseUrl: 'http://127.0.0.1:8000/v1',
      speechModel: 'Qwen3-ASR-0.6B'
    }
    try {
      const host1 = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: { ...defaultSettings }
      })
      const w1 = await mountWorker(worker, { host: host1 })

      // 1. Activate discovered:17861
      const sDisc = await w1.request('skyglide.activateVoicePreset', {
        presetId: 'discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit'
      })
      assert.equal(sDisc.config.voiceEngine, 'openai-compatible')
      assert.equal(
        sDisc.config.voicePresetId,
        'discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit'
      )

      // 2. Save & enable Qwen-Omni Realtime with custom international URL + voice
      const sQwen = await w1.request('skyglide.saveRealtimeConfig', {
        provider: 'qwen-omni',
        apiKey: 'sk-dashscope-secret-999',
        voice: 'Ethan',
        baseUrl: 'wss://dashscope-intl.aliyuncs.com/api-ws/v1/realtime',
        audioOutput: true,
        activate: true
      })
      assert.equal(sQwen.config.voiceEngine, 'cloud-realtime')
      assert.equal(sQwen.config.voicePresetId, 'realtime-qwen-omni')
      assert.equal(sQwen.config.realtimeProvider, 'qwen-omni')
      assert.equal(sQwen.config.realtimeVoice, 'Ethan')
      assert.equal(sQwen.config.realtimeBaseUrl, 'wss://dashscope-intl.aliyuncs.com/api-ws/v1/realtime')
      assert.equal(sQwen.config.realtimeHasApiKey, true)
      assert.equal(sQwen.realtimeKeyStatus?.['qwen-omni'], true)
      assert.ok(
        !JSON.stringify(sQwen).includes('sk-dashscope-secret-999'),
        'Plaintext DashScope API key must never appear in state snapshot'
      )

      // Unrelated settings change (setMode) must NOT revert cloud-realtime back to apple
      const sAfterMode = await w1.request('skyglide.setMode', { mode: 'drive' })
      assert.equal(sAfterMode.config.voiceEngine, 'cloud-realtime')
      assert.equal(sAfterMode.config.voicePresetId, 'realtime-qwen-omni')

      // 3. Switch to Google Gemini Live with audioOutput=false
      const sGem = await w1.request('skyglide.saveRealtimeConfig', {
        provider: 'gemini-live',
        apiKey: 'AIza-gemini-secret-888',
        voice: 'Puck',
        audioOutput: false,
        activate: true
      })
      assert.equal(sGem.config.voiceEngine, 'cloud-realtime')
      assert.equal(sGem.config.voicePresetId, 'realtime-gemini-live')
      assert.equal(sGem.config.realtimeProvider, 'gemini-live')
      assert.equal(sGem.config.realtimeVoice, 'Puck')
      assert.equal(sGem.config.realtimeAudioOutput, false)
      assert.equal(sGem.realtimeKeyStatus?.['qwen-omni'], true)
      assert.equal(sGem.realtimeKeyStatus?.['gemini-live'], true)
      assert.ok(!JSON.stringify(sGem).includes('AIza-gemini-secret-888'))

      // 4. Switch to OpenAI Realtime and simulate full worker restart
      const sOai = await w1.request('skyglide.saveRealtimeConfig', {
        provider: 'openai',
        apiKey: 'sk-openai-rt-777',
        model: 'gpt-realtime',
        voice: 'coral',
        audioOutput: true,
        activate: true
      })
      assert.equal(sOai.config.voiceEngine, 'cloud-realtime')
      assert.equal(sOai.config.voicePresetId, 'realtime-openai')
      assert.equal(sOai.config.realtimeModel, 'gpt-realtime')
      assert.equal(sOai.config.realtimeVoice, 'coral')
      assert.equal(sOai.realtimeKeyStatus?.openai, true)
      assert.ok(!JSON.stringify(sOai).includes('sk-openai-rt-777'))

      const savedStorage = structuredClone(host1.data().storage) as Record<string, any>
      const savedSecrets = structuredClone(host1.data().secrets) as Record<string, string>
      assert.equal(savedSecrets['realtimeApiKey:qwen-omni'], 'sk-dashscope-secret-999')
      assert.equal(savedSecrets['realtimeApiKey:gemini-live'], 'AIza-gemini-secret-888')
      assert.equal(savedSecrets['realtimeApiKey:openai'], 'sk-openai-rt-777')
      await w1.deactivate()

      // Restart worker with persisted storage & secrets
      const host2 = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: { ...defaultSettings },
        storage: savedStorage,
        secrets: savedSecrets
      })
      const w2 = await mountWorker(worker, { host: host2 })
      const restarted = await w2.request('skyglide.getState', {})
      assert.equal(restarted.config.voiceEngine, 'cloud-realtime')
      assert.equal(restarted.config.voicePresetId, 'realtime-openai')
      assert.equal(restarted.config.realtimeProvider, 'openai')
      assert.equal(restarted.config.realtimeModel, 'gpt-realtime')
      assert.equal(restarted.config.realtimeVoice, 'coral')
      assert.equal(restarted.config.realtimeHasApiKey, true)
      assert.deepEqual(restarted.realtimeKeyStatus, {
        'qwen-omni': true,
        'gemini-live': true,
        openai: true
      })

      // Clear OpenAI key and switch back to discovered:17861
      const cleared = await w2.request('skyglide.clearRealtimeKey', { provider: 'openai' })
      assert.equal(cleared.realtimeKeyStatus?.openai, false)
      assert.equal(cleared.realtimeKeyStatus?.['qwen-omni'], true)

      const backToDisc = await w2.request('skyglide.activateVoicePreset', {
        presetId: 'discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit'
      })
      assert.equal(backToDisc.config.voiceEngine, 'openai-compatible')
      assert.equal(
        backToDisc.config.voicePresetId,
        'discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit'
      )
      await w2.deactivate()
    } finally {
      delete process.env.SKYGLIDE_NO_SPAWN
    }
  })

  test('renders single focused Cloud Realtime card with provider switcher, zero promo badges, and AI voice reply toggle in zh-CN', async () => {
    let savedRealtimeInput: Record<string, unknown> | null = null
    const baseState = sampleState({
      realtimeKeyStatus: {
        'qwen-omni': true,
        'gemini-live': false,
        openai: false
      },
      config: {
        ...sampleState().config,
        realtimeAudioOutput: true
      }
    })

    const host = mockHost({
      capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
      requests: {
        'skyglide.getState': () => baseState,
        'skyglide.saveRealtimeConfig': (input) => {
          savedRealtimeInput = input as Record<string, unknown>
          return sampleState({
            ...baseState,
            config: {
              ...baseState.config,
              voiceEngine: 'cloud-realtime',
              voicePresetId: 'realtime-qwen-omni',
              realtimeProvider: 'qwen-omni',
              realtimeAudioOutput:
                typeof input?.audioOutput === 'boolean' ? input.audioOutput : true
            }
          })
        }
      }
    })

    const p = await mount(panel, { host, locale: 'zh-CN' })
    assert.equal(p.errors.length, 0)
    assert.equal(p.warnings.length, 0)

    await p.press({ type: 'IconButton', label: '设置' })
    await p.press({ type: 'Button', text: '实时云端' })

    // Sleek single-row AI voice reply toggle
    assert.ok(
      p.find({ type: 'Switch', label: 'AI 语音播报回复' }),
      'Cloud tab should display AI Voice Reply toggle'
    )

    // Defaults to OpenAI when no provider is active; only ONE card visible at a time
    assert.ok(p.find({ type: 'Text', text: 'OpenAI Realtime' }))
    assert.equal(p.find({ type: 'Text', text: 'Google Gemini Live' }), null)
    assert.equal(p.find({ type: 'Text', text: 'Qwen-Omni Realtime (阿里百炼)' }), null)

    // Zero loud red promo badges
    assert.equal(p.find({ type: 'Badge', text: '工具调用天花板' }), null)
    assert.equal(p.find({ type: 'Badge', text: '极速多模态·成本最低' }), null)
    assert.equal(p.find({ type: 'Badge', text: '国内直连 · 中文最强' }), null)

    // Cloud STT is neatly collapsed by default
    assert.ok(p.find({ type: 'Collapsible', label: '云端语音转写 (STT)' }))

    // Switch provider pill to Qwen-Omni (stored key ready) -> one-click Switch Enable
    await p.press({ type: 'Button', text: '◦ Qwen-Omni' })
    assert.ok(p.find({ type: 'Text', text: 'Qwen-Omni Realtime (阿里百炼)' }))
    assert.equal(p.find({ type: 'Text', text: 'OpenAI Realtime' }), null)

    await p.press({ type: 'Button', text: '切换启用' })
    assert.ok(savedRealtimeInput, 'Clicking Switch should call skyglide.saveRealtimeConfig')
    assert.equal(savedRealtimeInput?.['provider'], 'qwen-omni')
    assert.equal(savedRealtimeInput?.['activate'], true)
    await p.unmount()
  })

  test('persists independent per-provider custom realtimeBaseUrl and realtimeModel across switches and worker restarts', async () => {
    process.env.SKYGLIDE_NO_SPAWN = '1'
    const defaultSettings = {
      port: 17420,
      defaultMode: 'preview',
      voiceEngine: 'apple',
      speechBaseUrl: 'http://127.0.0.1:8000/v1',
      speechModel: 'Qwen3-ASR-0.6B'
    }
    try {
      const host1 = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: { ...defaultSettings }
      })
      const w1 = await mountWorker(worker, { host: host1 })

      // 1. Configure OpenAI Realtime with CheaperInference relay + gpt-realtime-2.1
      const sOai = await w1.request('skyglide.saveRealtimeConfig', {
        provider: 'openai',
        apiKey: 'sk-relay-oai-key',
        baseUrl: 'https://api.cheaperinference.com/v1',
        model: 'gpt-realtime-2.1',
        voice: 'marin',
        activate: true
      })
      assert.equal(sOai.config.realtimeProvider, 'openai')
      assert.equal(sOai.config.realtimeBaseUrl, 'https://api.cheaperinference.com/v1')
      assert.equal(sOai.config.realtimeModel, 'gpt-realtime-2.1')

      // 2. Configure Gemini Live with CheaperInference relay + gemini-3.8-live
      const sGem = await w1.request('skyglide.saveRealtimeConfig', {
        provider: 'gemini-live',
        apiKey: 'sk-relay-gem-key',
        baseUrl: 'https://api.cheaperinference.com/v1',
        model: 'gemini-3.8-live',
        voice: 'Aoede',
        activate: true
      })
      assert.equal(sGem.config.realtimeProvider, 'gemini-live')
      assert.equal(sGem.config.realtimeBaseUrl, 'https://api.cheaperinference.com/v1')
      assert.equal(sGem.config.realtimeModel, 'gemini-3.8-live')

      // Verify OpenAI card's custom Base URL & Model are preserved in voicePresets while Gemini is active!
      const oaiPresetWhileGemActive = sGem.voicePresets?.presets.find(
        (pr) => pr.id === 'realtime-openai'
      )
      assert.equal(oaiPresetWhileGemActive?.baseUrl, 'https://api.cheaperinference.com/v1')
      assert.equal(oaiPresetWhileGemActive?.modelId, 'gpt-realtime-2.1')

      // 3. Switch back to OpenAI via activateVoicePreset (no baseUrl/model passed) -> restores OpenAI's custom values!
      const sBackOai = await w1.request('skyglide.activateVoicePreset', {
        presetId: 'realtime-openai'
      })
      assert.equal(sBackOai.config.realtimeProvider, 'openai')
      assert.equal(sBackOai.config.realtimeBaseUrl, 'https://api.cheaperinference.com/v1')
      assert.equal(sBackOai.config.realtimeModel, 'gpt-realtime-2.1')

      // Verify Gemini card's custom Base URL & Model are STILL preserved!
      const gemPresetWhileOaiActive = sBackOai.voicePresets?.presets.find(
        (pr) => pr.id === 'realtime-gemini-live'
      )
      assert.equal(gemPresetWhileOaiActive?.baseUrl, 'https://api.cheaperinference.com/v1')
      assert.equal(gemPresetWhileOaiActive?.modelId, 'gemini-3.8-live')

      // 4. Persist across full worker restart via storage:own
      const savedStorage = structuredClone(host1.data().storage) as Record<string, any>
      const savedSecrets = structuredClone(host1.data().secrets) as Record<string, string>
      await w1.deactivate()

      const host2 = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: { ...defaultSettings },
        storage: savedStorage,
        secrets: savedSecrets
      })
      const w2 = await mountWorker(worker, { host: host2 })
      const restarted = await w2.request('skyglide.getState', {})
      assert.equal(restarted.config.realtimeProvider, 'openai')
      assert.equal(restarted.config.realtimeBaseUrl, 'https://api.cheaperinference.com/v1')
      assert.equal(restarted.config.realtimeModel, 'gpt-realtime-2.1')

      // Switching to Gemini after restart still has its own custom Base URL & Model
      const sGemAfterRestart = await w2.request('skyglide.activateVoicePreset', {
        presetId: 'realtime-gemini-live'
      })
      assert.equal(sGemAfterRestart.config.realtimeProvider, 'gemini-live')
      assert.equal(
        sGemAfterRestart.config.realtimeBaseUrl,
        'https://api.cheaperinference.com/v1'
      )
      assert.equal(sGemAfterRestart.config.realtimeModel, 'gemini-3.8-live')

      // Explicit empty baseUrl resets only that provider to its official URL without touching OpenAI
      const sGemReset = await w2.request('skyglide.saveRealtimeConfig', {
        provider: 'gemini-live',
        baseUrl: '',
        activate: true
      })
      assert.equal(
        sGemReset.config.realtimeBaseUrl,
        'wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent'
      )
      const oaiStillCustom = sGemReset.voicePresets?.presets.find(
        (pr) => pr.id === 'realtime-openai'
      )
      assert.equal(oaiStillCustom?.baseUrl, 'https://api.cheaperinference.com/v1')
      assert.equal(oaiStillCustom?.modelId, 'gpt-realtime-2.1')

      await w2.deactivate()
    } finally {
      delete process.env.SKYGLIDE_NO_SPAWN
    }
  })

  test('v1.9.1 latest Live model presets, 1-tap active switching, and collapsed Advanced disclosure', async () => {
    const savedCalls: Array<Record<string, unknown>> = []
    let currentState = sampleState({
      realtimeKeyStatus: {
        'qwen-omni': true,
        'gemini-live': true,
        openai: true
      },
      config: {
        ...sampleState().config,
        voiceEngine: 'cloud-realtime',
        voicePresetId: 'realtime-openai',
        realtimeProvider: 'openai',
        realtimeModel: 'gpt-realtime-mini',
        realtimeBaseUrl: 'https://api.cheaperinference.com/v1',
        realtimeVoice: 'marin',
        realtimeHasApiKey: true
      },
      voicePresets: {
        ...sampleState().voicePresets!,
        activePresetId: 'realtime-openai',
        activeVoiceLabel: 'OpenAI Realtime',
        voiceEngine: 'cloud-realtime',
        presets: [
          ...sampleState().voicePresets!.presets,
          {
            id: 'realtime-openai',
            tab: 'cloud',
            kind: 'cloud-realtime',
            engine: 'cloud-realtime',
            name: 'OpenAI Realtime',
            subtitle: 'Flagship full-duplex',
            badge: 'realtime',
            quality: 'excellent',
            sizeBytes: 0,
            status: 'ready',
            active: true,
            downloadable: false,
            deletable: false,
            requiresApiKey: true,
            baseUrl: 'https://api.cheaperinference.com/v1',
            modelId: 'gpt-realtime-mini',
            provider: 'openai',
            voice: 'marin',
            voices: ['marin', 'alloy', 'ash'],
            models: [
              'gpt-realtime-2.1',
              'gpt-live-1.1',
              'gpt-realtime-2',
              'gpt-realtime-mini',
              'gpt-live-1'
            ]
          },
          {
            id: 'realtime-gemini-live',
            tab: 'cloud',
            kind: 'cloud-realtime',
            engine: 'cloud-realtime',
            name: 'Google Gemini Live',
            subtitle: 'Multimodal native audio',
            badge: 'realtime',
            quality: 'excellent',
            sizeBytes: 0,
            status: 'ready',
            active: false,
            downloadable: false,
            deletable: false,
            requiresApiKey: true,
            baseUrl: 'https://api.cheaperinference.com/v1',
            modelId: 'gemini-3.8-live',
            provider: 'gemini-live',
            voice: 'Aoede',
            voices: ['Aoede', 'Puck', 'Charon'],
            models: [
              'gemini-3.8-live',
              'gemini-3.8-live-extended-thinking',
              'gemini-live-duplex-1',
              'gemini-live-1',
              'models/gemini-2.5-flash-native-audio-preview-12-2025'
            ]
          },
          {
            id: 'realtime-qwen-omni',
            tab: 'cloud',
            kind: 'cloud-realtime',
            engine: 'cloud-realtime',
            name: 'Qwen-Omni Realtime',
            subtitle: 'Alibaba DashScope',
            badge: 'realtime',
            quality: 'excellent',
            sizeBytes: 0,
            status: 'ready',
            active: false,
            downloadable: false,
            deletable: false,
            requiresApiKey: true,
            baseUrl: 'wss://dashscope.aliyuncs.com/api-ws/v1/realtime',
            modelId: 'qwen3-omni-flash-realtime',
            provider: 'qwen-omni',
            voice: 'Cherry',
            voices: ['Cherry', 'Chelsie', 'Ethan'],
            models: ['qwen3-omni-flash-realtime', 'qwen-omni-turbo-realtime', 'qwen2.5-omni-7b']
          }
        ]
      }
    })

    const host = mockHost({
      capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
      requests: {
        'skyglide.getState': () => currentState,
        'skyglide.saveRealtimeConfig': (input) => {
          savedCalls.push(input as Record<string, unknown>)
          const prov = (input?.provider as 'qwen-omni' | 'gemini-live' | 'openai') ?? 'openai'
          currentState = {
            ...currentState,
            config: {
              ...currentState.config,
              voiceEngine: 'cloud-realtime',
              voicePresetId: `realtime-${prov}`,
              realtimeProvider: prov,
              realtimeBaseUrl:
                typeof input?.baseUrl === 'string'
                  ? input.baseUrl
                  : currentState.config.realtimeBaseUrl,
              realtimeModel:
                typeof input?.model === 'string' ? input.model : currentState.config.realtimeModel
            },
            voicePresets: {
              ...currentState.voicePresets!,
              activePresetId: `realtime-${prov}`,
              presets: currentState.voicePresets!.presets.map((pr) => {
                if (pr.provider === prov) {
                  return {
                    ...pr,
                    active: true,
                    baseUrl:
                      typeof input?.baseUrl === 'string' ? input.baseUrl : pr.baseUrl,
                    modelId:
                      typeof input?.model === 'string' ? input.model : pr.modelId
                  }
                }
                return pr.kind === 'cloud-realtime' ? { ...pr, active: false } : pr
              })
            }
          }
          return currentState
        }
      }
    })

    const p = await mount(panel, { host, locale: 'en-US' })
    assert.equal(p.errors.length, 0)
    assert.equal(p.warnings.length, 0)

    await p.press({ type: 'IconButton', label: 'Settings' })
    await p.press({ type: 'Button', text: 'Live Cloud' })

    // 1. OpenAI (active provider) chips + collapsed Advanced disclosure showing host & voice
    assert.ok(p.find({ type: 'Button', text: 'gpt-realtime-2.1' }))
    assert.ok(p.find({ type: 'Button', text: 'gpt-live-1.1' }))
    assert.ok(p.find({ type: 'Button', text: 'gpt-realtime-2' }))
    assert.ok(p.find({ type: 'Button', text: 'gpt-realtime-mini' }))
    assert.ok(p.find({ type: 'Button', text: 'gpt-live-1' }))
    assert.ok(
      p.find({ type: 'Badge', text: 'Active' }),
      'Active provider status badge should use plain text without a duplicate literal dot prefix'
    )
    assert.equal(p.find({ type: 'Badge', text: '● Active' }), null)
    assert.equal(p.find({ type: 'Input', label: 'OpenAI Realtime Base URL' }), null)
    assert.ok(
      p.find({ type: 'Collapsible', label: 'Advanced · api.cheaperinference.com · marin' })
    )

    // 2. 1-tap switching on ALREADY-ACTIVE provider immediately saves & switches without clicking Save!
    await p.press({ type: 'Button', text: 'gpt-live-1.1' })
    assert.equal(savedCalls.length, 1)
    assert.equal(savedCalls[0]?.['provider'], 'openai')
    assert.equal(savedCalls[0]?.['model'], 'gpt-live-1.1')
    assert.equal(savedCalls[0]?.['baseUrl'], 'https://api.cheaperinference.com/v1')
    assert.ok(p.find({ type: 'Callout', label: 'Switched model to gpt-live-1.1' }))

    // 3. Switch to Gemini Live (inactive provider) -> verify all 5 latest chips + shortened official label
    await p.press({ type: 'Button', text: '◦ Gemini Live' })
    assert.ok(p.find({ type: 'Button', text: 'gemini-3.8-live' }))
    assert.ok(p.find({ type: 'Button', text: 'gemini-3.8-live · thinking' }))
    assert.ok(p.find({ type: 'Button', text: 'gemini-live-duplex-1' }))
    assert.ok(p.find({ type: 'Button', text: 'gemini-live-1' }))
    assert.ok(p.find({ type: 'Button', text: 'gemini-2.5-flash-native' }))

    // Tapping a chip on an INACTIVE provider only updates draft model (no RPC yet!)
    await p.press({ type: 'Button', text: 'gemini-2.5-flash-native' })
    assert.equal(savedCalls.length, 1, 'Inactive provider chip tap should update draft only')
    const gemModelInput = p.find({ type: 'Input', label: 'Google Gemini Live Model ID' })
    assert.equal(
      gemModelInput?.props.value,
      'models/gemini-2.5-flash-native-audio-preview-12-2025'
    )

    // Expand Advanced disclosure -> Base URL + Reset + Voice become visible
    await p.toggle({
      type: 'Collapsible',
      label: 'Advanced · api.cheaperinference.com · Aoede'
    })
    assert.ok(p.find({ type: 'Input', label: 'Google Gemini Live Base URL' }))
    await p.press({ type: 'Button', text: 'Reset' })
    await p.press({ type: 'Button', text: 'Switch' })
    assert.equal(savedCalls.length, 2)
    assert.equal(savedCalls[1]?.['provider'], 'gemini-live')
    assert.equal(
      savedCalls[1]?.['model'],
      'models/gemini-2.5-flash-native-audio-preview-12-2025'
    )
    assert.equal(
      savedCalls[1]?.['baseUrl'],
      'wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent'
    )

    // 4. Switch to Qwen-Omni -> verify latest 3 chips
    await p.press({ type: 'Button', text: '◦ Qwen-Omni' })
    assert.ok(p.find({ type: 'Button', text: 'qwen3-omni-flash-realtime' }))
    assert.ok(p.find({ type: 'Button', text: 'qwen-omni-turbo-realtime' }))
    assert.ok(p.find({ type: 'Button', text: 'qwen2.5-omni-7b' }))

    await p.unmount()
  })
})

async function pickFreePort(): Promise<number> {
  return new Promise<number>((resolvePort, rejectPort) => {
    const srv = createServer()
    srv.once('error', rejectPort)
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address()
      const port = typeof addr === 'object' && addr ? addr.port : 0
      srv.close(() => resolvePort(port))
    })
  })
}

async function waitForHttpOk(url: string, timeoutMs = 4000): Promise<Record<string, unknown>> {
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    try {
      const resp = await fetch(url, { signal: AbortSignal.timeout(300) })
      if (resp.ok) {
        return (await resp.json()) as Record<string, unknown>
      }
    } catch {
      // Retry until ready
    }
    await new Promise((r) => setTimeout(r, 40))
  }
  throw new Error(`Timed out waiting for ${url}`)
}

function isProcessRunning(pid: number): boolean {
  try {
    process.kill(pid, 0)
    return true
  } catch {
    return false
  }
}

function writeFakeSkyGlideDaemonScript(filePath: string): void {
  const script = `#!/usr/bin/env node
import http from 'node:http';

const port = Number(process.env.SKYGLIDE_PORT || '17429');
const token = process.env.SKYGLIDE_CONTROL_TOKEN || '';
const watchParent = process.env.SKYGLIDE_WATCH_PARENT === '1';

const server = http.createServer((req, res) => {
  const url = new URL(req.url || '/', 'http://127.0.0.1');
  if (url.pathname === '/health') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ ok: true, service: 'skyglide-daemon', version: '0.9.3', standalone: process.env.SKYGLIDE_STANDALONE === '1', pid: process.pid }));
    return;
  }
  const auth = req.headers.authorization || '';
  if (token && auth !== 'Bearer ' + token) {
    res.writeHead(401, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ error: 'unauthorized' }));
    return;
  }
  if (url.pathname === '/config') {
    let body = '';
    req.on('data', (c) => { body += c; });
    req.on('end', () => {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({
        host: '127.0.0.1',
        port,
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
        overlayEnabled: false,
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
      }));
    });
    return;
  }
  if (url.pathname === '/status') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({
      version: '0.9.3',
      uptimeMs: 50,
      permissions: { accessibilityTrusted: true, screenRecordingGranted: true, platform: 'macos' },
      config: {
        host: '127.0.0.1',
        port,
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
        overlayEnabled: false,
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
      activeRun: null,
      pendingApproval: null
    }));
    return;
  }
  if (url.pathname === '/history') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ runs: [] }));
    return;
  }
  if (url.pathname === '/voice/presets') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({
      activePresetId: 'apple-speech',
      activeVoiceLabel: 'Apple SpeechAnalyzer',
      voiceEngine: 'apple',
      speechLanguage: 'auto',
      discoveredCount: 0,
      modelsDir: '/tmp',
      presets: []
    }));
    return;
  }
  if (url.pathname === '/events') {
    res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-cache' });
    res.write(': connected\\n\\n');
    req.on('close', () => { res.end(); });
    return;
  }
  res.writeHead(404);
  res.end();
});

function shutdown() {
  server.close(() => process.exit(0));
  setTimeout(() => process.exit(0), 200).unref();
}

process.on('SIGTERM', shutdown);
process.on('SIGINT', shutdown);

if (watchParent) {
  process.stdin.resume();
  process.stdin.on('end', shutdown);
  process.stdin.on('close', shutdown);
}

server.on('error', (err) => {
  process.stderr.write('Failed to bind 127.0.0.1:' + port + ': ' + (err.code === 'EADDRINUSE' ? 'Address already in use' : err.message) + '\\n');
  process.exit(1);
});

server.listen(port, '127.0.0.1');
`
  writeFileSync(filePath, script, 'utf8')
  chmodSync(filePath, 0o755)
}

describe('SkyGlide daemon lifecycle & stale-port self-healing', () => {
  test('leaves a standalone engine alone even when the configured plugin port collides', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'skyglide-standalone-'))
    const binary = join(dir, 'skyglide-daemon')
    writeFakeSkyGlideDaemonScript(binary)
    const port = await pickFreePort()
    const child = spawn(binary, [], {
      stdio: 'ignore',
      env: { ...process.env, SKYGLIDE_PORT: String(port), SKYGLIDE_STANDALONE: '1' }
    })
    try {
      await waitForHttpOk(`http://127.0.0.1:${port}/health`)
      const result = await worker.reclaimStaleDaemon(port)
      assert.equal(result.status, 'occupied_by_other')
      assert.equal(result.reclaimedPids.length, 0)
      assert.equal((await waitForHttpOk(`http://127.0.0.1:${port}/health`)).pid, child.pid)
    } finally {
      child.kill()
      rmSync(dir, { recursive: true, force: true })
    }
  })

  test('reclaims an orphaned skyglide-daemon holding the port and boots fresh daemon to running state', async () => {
    const prevNoSpawn = process.env.SKYGLIDE_NO_SPAWN
    const prevPidDir = process.env.SKYGLIDE_PID_DIR
    const tmpDir = mkdtempSync(join(tmpdir(), 'skyglide-selfheal-'))
    const fakeDaemonPath = join(tmpDir, 'skyglide-daemon')
    writeFakeSkyGlideDaemonScript(fakeDaemonPath)

    const testPort = await pickFreePort()
    process.env.SKYGLIDE_PID_DIR = tmpDir
    delete process.env.SKYGLIDE_NO_SPAWN

    const orphan = spawn(fakeDaemonPath, [], {
      stdio: ['ignore', 'ignore', 'ignore'],
      env: {
        ...process.env,
        SKYGLIDE_PORT: String(testPort),
        SKYGLIDE_CONTROL_TOKEN: 'OLD_ORPHAN_TOKEN',
        SKYGLIDE_WATCH_PARENT: '0'
      }
    })

    let mounted: Awaited<ReturnType<typeof mountWorker>> | null = null
    try {
      const orphanHealth = await waitForHttpOk(`http://127.0.0.1:${testPort}/health`)
      assert.equal(orphanHealth.service, 'skyglide-daemon')
      assert.equal(orphanHealth.pid, orphan.pid)

      const host = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: {
          port: testPort,
          defaultMode: 'preview',
          plannerProvider: 'auto',
          daemonPath: fakeDaemonPath,
          autoDownloadBinaries: false,
          overlayEnabled: false
        }
      })

      mounted = await mountWorker(worker, { host })
      const state = await mounted.request('skyglide.getState', {})

      assert.equal(state.daemonState, 'running')
      assert.equal(state.lastError, null)
      assert.equal(
        isProcessRunning(orphan.pid!),
        false,
        'stale orphaned skyglide-daemon must have been terminated'
      )

      const freshHealth = await waitForHttpOk(`http://127.0.0.1:${testPort}/health`)
      assert.equal(freshHealth.service, 'skyglide-daemon')
      assert.notEqual(
        freshHealth.pid,
        orphan.pid,
        'fresh skyglide-daemon must have a new PID distinct from the reclaimed orphan'
      )

      // PID tracking file records the active daemon PID
      const pidFile = worker.daemonPidFilePath(testPort)
      assert.equal(existsSync(pidFile), true)
      assert.equal(Number.parseInt(readFileSync(pidFile, 'utf8').trim(), 10), freshHealth.pid)

      await mounted.deactivate()
      mounted = null

      // Wait briefly for child cleanup & PID file removal
      const deadline = Date.now() + 1500
      while (Date.now() < deadline && isProcessRunning(Number(freshHealth.pid))) {
        await new Promise((r) => setTimeout(r, 40))
      }
      assert.equal(isProcessRunning(Number(freshHealth.pid)), false)
      assert.equal(existsSync(pidFile), false)
    } finally {
      if (mounted) {
        await mounted.deactivate()
      }
      if (orphan.pid && isProcessRunning(orphan.pid)) {
        try {
          process.kill(orphan.pid, 'SIGKILL')
        } catch {
          // Ignore
        }
      }
      if (prevNoSpawn === undefined) {
        delete process.env.SKYGLIDE_NO_SPAWN
      } else {
        process.env.SKYGLIDE_NO_SPAWN = prevNoSpawn
      }
      if (prevPidDir === undefined) {
        delete process.env.SKYGLIDE_PID_DIR
      } else {
        process.env.SKYGLIDE_PID_DIR = prevPidDir
      }
      rmSync(tmpDir, { recursive: true, force: true })
    }
  })

  test('NEVER kills a non-skyglide process occupying the port and surfaces a clear actionable error', async () => {
    const prevNoSpawn = process.env.SKYGLIDE_NO_SPAWN
    const prevPidDir = process.env.SKYGLIDE_PID_DIR
    const tmpDir = mkdtempSync(join(tmpdir(), 'skyglide-nonkill-'))
    const fakeDaemonPath = join(tmpDir, 'skyglide-daemon')
    const otherServerPath = join(tmpDir, 'unrelated-web-service.mjs')
    writeFakeSkyGlideDaemonScript(fakeDaemonPath)
    writeFileSync(
      otherServerPath,
      `import http from 'node:http';
const port = Number(process.env.TEST_PORT);
const srv = http.createServer((req, res) => {
  res.writeHead(200, { 'Content-Type': 'application/json' });
  res.end(JSON.stringify({ ok: true, service: 'unrelated-app', pid: process.pid }));
});
srv.listen(port, '127.0.0.1');
`,
      'utf8'
    )

    const testPort = await pickFreePort()
    process.env.SKYGLIDE_PID_DIR = tmpDir
    delete process.env.SKYGLIDE_NO_SPAWN

    const otherProc = spawn(process.execPath, [otherServerPath], {
      stdio: ['ignore', 'ignore', 'ignore'],
      env: { ...process.env, TEST_PORT: String(testPort) }
    })

    let mounted: Awaited<ReturnType<typeof mountWorker>> | null = null
    try {
      const otherHealth = await waitForHttpOk(`http://127.0.0.1:${testPort}/health`)
      assert.equal(otherHealth.service, 'unrelated-app')

      const host = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: {
          port: testPort,
          defaultMode: 'preview',
          plannerProvider: 'auto',
          daemonPath: fakeDaemonPath,
          autoDownloadBinaries: false,
          overlayEnabled: false
        }
      })

      mounted = await mountWorker(worker, { host })
      const state = await mounted.request('skyglide.getState', {})

      assert.equal(state.daemonState, 'error')
      assert.ok(
        state.lastError?.includes(`Port ${testPort} is occupied by another process (`),
        `expected clear port-conflict error, got: ${state.lastError}`
      )
      assert.equal(
        isProcessRunning(otherProc.pid!),
        true,
        'non-skyglide process MUST NOT be killed'
      )
      const stillAliveHealth = await waitForHttpOk(`http://127.0.0.1:${testPort}/health`)
      assert.equal(stillAliveHealth.service, 'unrelated-app')
      assert.equal(stillAliveHealth.pid, otherProc.pid)
    } finally {
      if (mounted) {
        await mounted.deactivate()
      }
      if (otherProc.pid && isProcessRunning(otherProc.pid)) {
        try {
          process.kill(otherProc.pid, 'SIGKILL')
        } catch {
          // Ignore
        }
      }
      if (prevNoSpawn === undefined) {
        delete process.env.SKYGLIDE_NO_SPAWN
      } else {
        process.env.SKYGLIDE_NO_SPAWN = prevNoSpawn
      }
      if (prevPidDir === undefined) {
        delete process.env.SKYGLIDE_PID_DIR
      } else {
        process.env.SKYGLIDE_PID_DIR = prevPidDir
      }
      rmSync(tmpDir, { recursive: true, force: true })
    }
  })

  test('captures concise daemon stderr reason in lastError when daemon exits non-zero', async () => {
    const prevNoSpawn = process.env.SKYGLIDE_NO_SPAWN
    const prevPidDir = process.env.SKYGLIDE_PID_DIR
    const tmpDir = mkdtempSync(join(tmpdir(), 'skyglide-stderr-'))
    const failingDaemon = join(tmpDir, 'failing-daemon')
    writeFileSync(
      failingDaemon,
      `#!/bin/sh
echo "starting up..." >&2
echo "Failed to bind 127.0.0.1:\${SKYGLIDE_PORT}: Permission denied" >&2
exit 1
`,
      'utf8'
    )
    chmodSync(failingDaemon, 0o755)

    const testPort = await pickFreePort()
    process.env.SKYGLIDE_PID_DIR = tmpDir
    delete process.env.SKYGLIDE_NO_SPAWN

    let mounted: Awaited<ReturnType<typeof mountWorker>> | null = null
    try {
      const host = mockHost({
        capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
        settings: {
          port: testPort,
          defaultMode: 'preview',
          plannerProvider: 'auto',
          daemonPath: failingDaemon,
          autoDownloadBinaries: false,
          overlayEnabled: false
        }
      })

      mounted = await mountWorker(worker, { host })
      const state = await mounted.request('skyglide.getState', {})

      assert.equal(state.daemonState, 'error')
      assert.equal(
        state.lastError,
        `daemon exited (1): Failed to bind 127.0.0.1:${testPort}: Permission denied`,
        `daemonPath=${state.daemonPath} logs=${JSON.stringify(mounted.logs)}`
      )
    } finally {
      if (mounted) {
        await mounted.deactivate()
      }
      if (prevNoSpawn === undefined) {
        delete process.env.SKYGLIDE_NO_SPAWN
      } else {
        process.env.SKYGLIDE_NO_SPAWN = prevNoSpawn
      }
      if (prevPidDir === undefined) {
        delete process.env.SKYGLIDE_PID_DIR
      } else {
        process.env.SKYGLIDE_PID_DIR = prevPidDir
      }
      rmSync(tmpDir, { recursive: true, force: true })
    }
  })

  test('normalizes and renders lastHandoff in active mode with full 5-locale parity', async () => {
    const normalized = worker.normalizeAgentHandoff({
      delivery: 'new_chat',
      agent: 'antigravity',
      sessionId: 'sess-v15-test',
      workspace: 'orca-skyglide (main)',
      promptPreview: 'Write analytics diagnostic report',
      screenshotPath: '/tmp/handoff-1.png',
      screenshotAttached: true,
      ocrAttached: true,
      sourceApp: 'Google Chrome',
      workspaceFallback: false,
      handedOffAtMs: 1700000005000
    })
    assert.ok(normalized)
    assert.equal(normalized.delivery, 'new_chat')
    assert.equal(normalized.agent, 'antigravity')
    assert.equal(normalized.screenshotAttached, true)
    assert.equal(normalized.ocrAttached, true)
    assert.equal(worker.normalizeAgentHandoff(null), null)

    const host = mockHost({
      capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
      requests: {
        'skyglide.getState': () => sampleState({ lastHandoff: null })
      }
    })
    const p = await mount(panel, { host, locale: 'en-US' })
    try {
      await p.press({ type: 'Button', text: 'Enter SkyGlide Mode' })
      // Initially no handoff card when lastHandoff is null
      assert.equal(p.find({ type: 'Text', text: '↗ Latest Agent Handoff' }), null)

      // Push live agent_handoff event -> renders compact Latest Agent Handoff card
      await p.post('skyglide.event', {
        type: 'agent_handoff',
        lastHandoff: normalized
      })
      assert.ok(p.find({ type: 'Text', text: '↗ Latest Agent Handoff' }))
      assert.ok(p.find({ type: 'Text', text: 'Write analytics diagnostic report' }))
      assert.ok(p.find({ type: 'Badge', text: 'New Chat' }))
      assert.ok(p.find({ type: 'Badge', text: 'Screen attached' }))
      assert.ok(p.find({ type: 'Text', text: 'antigravity · orca-skyglide (main)' }))
    } finally {
      p.unmount()
    }

    // Verify all 5 locales define the v1.5 handoff keys
    const v15Keys: MessageKey[] = [
      'active.handoffTitle',
      'active.handoffDelivery.new_chat',
      'active.handoffDelivery.active_chat',
      'active.handoffDelivery.session',
      'active.handoffScreenshotBadge',
      'active.handoffOcrBadge',
      'active.handoffMeta'
    ]
    for (const loc of SUPPORTED_LOCALES) {
      for (const k of v15Keys) {
        const val = MESSAGES[loc][k]
        assert.ok(typeof val === 'string' && val.trim().length > 0, `missing ${loc}.${k}`)
      }
    }
  })

  test('v1.9 voice-first Enter SkyGlide Mode opens voice idempotently, Exit closes it, and startup never opens mic', async () => {
    let enterVoiceCalls = 0
    let exitVoiceCalls = 0
    const base = sampleState({
      voiceSession: {
        open: false,
        phase: 'closed',
        partialText: null,
        finalText: null,
        presetLabel: 'Qwen3-ASR-0.6B (17861)',
        bargeInCount: 0,
        updatedAtMs: 0
      },
      activeWindowGlow: {
        app: 'Google Chrome',
        windowTitle: 'Skydive Showcase',
        state: 'acting',
        updatedAtMs: 1700000010000
      }
    })

    const host = mockHost({
      capabilities: ['storage:own', 'secrets:own', 'settings:own', 'notifications:show'],
      storage: { uiLocale: 'zh-CN' },
      requests: {
        'skyglide.getState': () => base,
        'skyglide.enterVoiceMode': () => {
          enterVoiceCalls += 1
          return { opened: true, overlayState: 'running' as const }
        },
        'skyglide.exitVoiceMode': () => {
          exitVoiceCalls += 1
          return { closed: true, overlayState: 'running' as const }
        }
      }
    })

    const p = await mount(panel, { host, locale: 'zh-CN' })
    try {
      // Never auto-open voice on startup/mount before user clicks Enter SkyGlide Mode!
      assert.equal(enterVoiceCalls, 0)
      assert.equal(exitVoiceCalls, 0)

      // Click "进入 SkyGlide 模式" -> enters Active Mode & opens Live Voice Mode directly
      await p.press({ type: 'Button', text: '进入 SkyGlide 模式' })
      assert.equal(enterVoiceCalls, 1)
      assert.ok(
        p.find({ type: 'Text', text: '活跃窗口光晕 · Google Chrome' }),
        'Active Mode should render the active window glow status strip'
      )

      // Simulate voice island becoming open, then click Exit -> calls exitVoiceMode
      await p.post('skyglide.event', {
        type: 'voice_session_state',
        voiceSession: {
          open: true,
          phase: 'listening',
          partialText: null,
          finalText: null,
          presetLabel: 'Qwen3-ASR-0.6B (17861)',
          bargeInCount: 0,
          updatedAtMs: 1700000011000
        }
      })
      await p.press({ type: 'Button', text: '退出' })
      assert.equal(exitVoiceCalls, 1)
    } finally {
      p.unmount()
    }
  })
})
