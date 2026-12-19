import { defineCheck } from 'orca/testing'
import type { SkyGlideStateSnapshot, VoicePresetsSnapshot } from './protocol.ts'

const sampleVoicePresets: VoicePresetsSnapshot = {
  activePresetId: 'discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit',
  activeVoiceLabel: 'Qwen3-ASR-0.6B (17861)',
  voiceEngine: 'openai-compatible',
  speechLanguage: 'zh-CN',
  discoveredCount: 1,
  modelsDir: '~/Library/Caches/orca-skyglide/models/asr',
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
      active: true,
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
      active: false,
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
      active: false,
      downloadable: true,
      deletable: false,
      requiresApiKey: false,
      fileName: 'ggml-large-v3-turbo-q5_0.bin'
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
      status: 'ready',
      active: false,
      downloadable: true,
      deletable: true,
      requiresApiKey: false,
      fileName: 'ggml-small-q5_1.bin'
    },
    {
      id: 'whisper-tiny-q5_1',
      tab: 'local',
      kind: 'local-whisper',
      engine: 'local-whisper',
      name: 'Whisper Tiny',
      subtitle: 'Smallest fast offline trial model',
      badge: 'metal',
      quality: 'basic',
      sizeBytes: 32152673,
      status: 'not_downloaded',
      active: false,
      downloadable: true,
      deletable: false,
      requiresApiKey: false,
      fileName: 'ggml-tiny-q5_1.bin'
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
      status: 'ready',
      active: false,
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
      status: 'needs_api_key',
      active: false,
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
      status: 'ready',
      active: false,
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
      status: 'needs_api_key',
      active: false,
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
      status: 'needs_api_key',
      active: false,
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
      status: 'needs_api_key',
      active: false,
      downloadable: false,
      deletable: false,
      requiresApiKey: true,
      baseUrl: 'https://api.openai.com/v1',
      modelId: 'whisper-1'
    }
  ]
}

const runningState: SkyGlideStateSnapshot = {
  daemonState: 'running',
  daemonVersion: '0.9.0-beta.1',
  daemonPath: '~/Library/Caches/orca-skyglide/bin/skyglide-daemon',
  overlayState: 'running',
  overlayPath: '~/Library/Caches/orca-skyglide/bin/SkyGlide Overlay.app/Contents/MacOS/SkyGlideOverlay',
  bootstrapState: {
    status: 'ready',
    installedVersion: '0.9.0-beta.1',
    expectedVersion: '0.9.0-beta.1',
    error: null
  },
  skillStatus: {
    installed: true,
    linkedPath: '~/.agents/skills/skyglide',
    sourcePath: '/repo/skills/skyglide',
    cliInstalled: true,
    cliPath: '~/.local/bin/skyglide',
    conflict: null
  },
  mcpUrl: 'http://127.0.0.1:17420/mcp',
  uptimeMs: 42000,
  lastError: null,
  hasApiKey: false,
  hasSpeechApiKey: false,
  realtimeKeyStatus: {
    'qwen-omni': true,
    'gemini-live': false,
    openai: true
  },
  permissions: {
    accessibilityTrusted: true,
    screenRecordingGranted: true,
    platform: 'macos'
  },
  config: {
    host: '127.0.0.1',
    port: 17420,
    defaultMode: 'drive',
    plannerProvider: 'auto',
    resolvedPlannerProvider: 'antigravity-cli',
    accountLabel: 'Antigravity CLI (you@example.com)',
    plannerBaseUrl: 'https://api.openai.com/v1',
    plannerModel: 'gemini-4-hydrogen-low',
    configuredPlannerModel: '',
    availableModels: ['gemini-4-hydrogen-low', 'gemini-4-neon-low', 'claude-sonnet-5-5-low'],
    warmSessionState: 'warm',
    warmSessionTurns: 2,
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
    voiceEngine: 'openai-compatible',
    voicePresetId: 'discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit',
    speechLanguage: 'zh-CN',
    speechBaseUrl: 'http://127.0.0.1:17861/v1',
    speechModel: 'mlx-community/Qwen3-ASR-0.6B-8bit',
    activeVoiceLabel: 'Qwen3-ASR-0.6B (17861)',
    speechHasApiKey: false,
    realtimeProvider: 'qwen-omni',
    realtimeBaseUrl: 'wss://dashscope.aliyuncs.com/api-ws/v1/realtime',
    realtimeModel: 'qwen3-omni-flash-realtime',
    realtimeVoice: 'Cherry',
    realtimeAudioOutput: true,
    realtimeHasApiKey: true
  },
  voicePresets: sampleVoicePresets,
  voiceSession: {
    open: false,
    phase: 'closed',
    partialText: null,
    finalText: null,
    presetLabel: 'Qwen3-ASR-0.6B (17861)',
    bargeInCount: 0,
    updatedAtMs: 0
  },
  activeRun: null,
  pendingApproval: null,
  liveSteps: [
    {
      index: 0,
      verb: 'launch',
      target: 'Unity',
      status: 'ok',
      detail: 'pressed Dock item "Unity"',
      elapsedMs: 14
    }
  ],
  history: [
    {
      runId: 'run_demo01',
      op: 'launch',
      mode: 'drive',
      goal: '打开程序坞里的 Unity',
      app: 'Dock',
      status: 'ok',
      startedAtMs: 1700000000000,
      finishedAtMs: 1700000000051,
      telemetry: {
        observeMs: 14,
        firstTokenMs: null,
        firstInputMs: 18,
        dispatchMs: 12,
        totalMs: 51,
        stepsDispatched: 1,
        reads: 1,
        plannerRounds: 0,
        visionUpgrades: 0,
        localFastPath: true
      },
      steps: [
        {
          index: 0,
          verb: 'launch',
          target: 'Unity',
          status: 'ok',
          detail: 'pressed Dock item',
          elapsedMs: 14
        }
      ]
    }
  ]
}

export default defineCheck({
  homeReady: {
    persisted: {
      plugin: {
        'skyglide.view': 'home'
      }
    },
    requests: {
      'skyglide.getState': () => runningState
    }
  },
  homeMissingAccessibility: {
    persisted: {
      plugin: {
        'skyglide.view': 'home'
      }
    },
    requests: {
      'skyglide.getState': () => ({
        ...runningState,
        permissions: {
          accessibilityTrusted: false,
          screenRecordingGranted: false,
          platform: 'macos'
        }
      })
    }
  },
  activeModeIdle: {
    persisted: {
      plugin: {
        'skyglide.view': 'active'
      }
    },
    requests: {
      'skyglide.getState': () => ({
        ...runningState,
        activeRun: null,
        liveSteps: [],
        history: []
      })
    }
  },
  activeModeRunning: {
    persisted: {
      plugin: {
        'skyglide.view': 'active'
      }
    },
    requests: {
      'skyglide.getState': () => ({
        ...runningState,
        activeRun: {
          runId: 'run_live_42',
          op: 'task',
          mode: 'drive',
          goal: 'Open Unity from Dock',
          startedAtMs: 1700000001000
        }
      })
    }
  },
  activeModeLiveVoiceCall: {
    persisted: {
      plugin: {
        'skyglide.view': 'active'
      }
    },
    requests: {
      'skyglide.getState': () => ({
        ...runningState,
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
    }
  },
  activeWithHandoff: {
    persisted: {
      plugin: {
        'skyglide.view': 'active'
      }
    },
    requests: {
      'skyglide.getState': () => ({
        ...runningState,
        lastHandoff: {
          delivery: 'new_chat',
          agent: 'antigravity',
          sessionId: 'sess-handoff-01',
          chatTitle: null,
          workspace: 'demo-project (main)',
          workspacePath: '~/code/demo-project',
          promptPreview: 'Analyze the retention chart and write diagnostic.md',
          screenshotPath: '~/Library/Caches/orca-skyglide/handoffs/handoff-1.png',
          screenshotAttached: true,
          ocrAttached: true,
          sourceApp: 'Google Chrome',
          workspaceFallback: false,
          fallbackReason: null,
          handedOffAtMs: 1700000003000
        }
      })
    }
  },
  activeModePendingApproval: {
    persisted: {
      plugin: {
        'skyglide.view': 'active'
      }
    },
    requests: {
      'skyglide.getState': () => ({
        ...runningState,
        pendingApproval: {
          approvalId: 'apr_demo99',
          runId: 'run_demo02',
          action: 'invoke Delete Account',
          code: 'risky-action-blocked',
          reason: 'Blocked sensitive action "Delete Account" (matched keyword `delete`)',
          app: 'Acme Settings',
          windowTitle: 'Workspace Settings',
          bounds: { x: 310, y: 420, width: 140, height: 34 },
          createdAtMs: 1700000000000,
          expiresAtMs: 1700000030000,
          timeoutMs: 30000
        }
      })
    }
  },
  settingsVoiceHub: {
    persisted: {
      plugin: {
        'skyglide.view': 'settings',
        'skyglide.settingsTab': 'voice',
        'skyglide.voiceHubTab': 'local'
      }
    },
    requests: {
      'skyglide.getState': () => runningState
    }
  },
  settingsEngineTab: {
    storage: {
      uiLocale: 'zh-CN'
    },
    persisted: {
      plugin: {
        'skyglide.view': 'settings',
        'skyglide.settingsTab': 'engine'
      }
    },
    requests: {
      'skyglide.getState': () => runningState
    }
  },
  settingsSystemTab: {
    storage: {
      uiLocale: 'zh-CN'
    },
    persisted: {
      plugin: {
        'skyglide.view': 'settings',
        'skyglide.settingsTab': 'system'
      }
    },
    requests: {
      'skyglide.getState': () => runningState
    }
  },
  settingsLocalizedZhCN: {
    storage: {
      uiLocale: 'zh-CN'
    },
    persisted: {
      plugin: {
        'skyglide.view': 'settings',
        'skyglide.voiceHubTab': 'local'
      }
    },
    requests: {
      'skyglide.getState': () => runningState
    }
  },
  settingsLocalizedRu: {
    storage: {
      uiLocale: 'ru'
    },
    persisted: {
      plugin: {
        'skyglide.view': 'settings',
        'skyglide.voiceHubTab': 'local'
      }
    },
    requests: {
      'skyglide.getState': () => runningState
    }
  },
  bootstrapping: {
    persisted: {
      plugin: {
        'skyglide.view': 'home'
      }
    },
    requests: {
      'skyglide.getState': () => ({
        ...runningState,
        daemonState: 'starting',
        bootstrapState: {
          status: 'downloading',
          stage: 'downloading_archive',
          percent: 48,
          installedVersion: null,
          expectedVersion: '0.9.0-beta.1',
          error: null
        }
      })
    }
  },
  bootstrapError: {
    persisted: {
      plugin: {
        'skyglide.view': 'home'
      }
    },
    requests: {
      'skyglide.getState': () => ({
        ...runningState,
        daemonState: 'binary_missing',
        bootstrapState: {
          status: 'error',
          stage: 'error',
          installedVersion: null,
          expectedVersion: '0.9.0-beta.1',
          error: 'SHA-256 verification failed for skyglide-macos-arm64-v0.9.0-beta.1.tar.gz'
        }
      })
    }
  },
  voicePresetsDownloading: {
    persisted: {
      plugin: {
        'skyglide.view': 'settings',
        'skyglide.voiceHubTab': 'local'
      }
    },
    requests: {
      'skyglide.getState': () => ({
        ...runningState,
        voicePresets: {
          ...sampleVoicePresets,
          presets: sampleVoicePresets.presets.map((p) =>
            p.id === 'whisper-large-v3-turbo-q5_0'
              ? {
                  ...p,
                  status: 'downloading' as const,
                  downloadPercent: 42,
                  downloadedBytes: 241000000,
                  totalBytes: 574041195
                }
              : p
          )
        }
      })
    }
  },
  voicePresetsCloudTab: {
    persisted: {
      plugin: {
        'skyglide.view': 'settings',
        'skyglide.voiceHubTab': 'cloud'
      }
    },
    requests: {
      'skyglide.getState': () => runningState
    }
  },
  settingsCloudRealtimeActive: {
    storage: {
      uiLocale: 'zh-CN'
    },
    persisted: {
      plugin: {
        'skyglide.view': 'settings',
        'skyglide.settingsTab': 'voice',
        'skyglide.voiceHubTab': 'cloud'
      }
    },
    requests: {
      'skyglide.getState': () => ({
        ...runningState,
        config: {
          ...runningState.config,
          voiceEngine: 'cloud-realtime',
          voicePresetId: 'realtime-qwen-omni',
          activeVoiceLabel: 'Qwen-Omni Realtime',
          realtimeProvider: 'qwen-omni',
          realtimeAudioOutput: true,
          realtimeHasApiKey: true
        },
        voicePresets: {
          ...sampleVoicePresets,
          activePresetId: 'realtime-qwen-omni',
          activeVoiceLabel: 'Qwen-Omni Realtime',
          voiceEngine: 'cloud-realtime',
          presets: sampleVoicePresets.presets.map((p) => ({
            ...p,
            active: p.id === 'realtime-qwen-omni'
          }))
        }
      })
    }
  }
})
