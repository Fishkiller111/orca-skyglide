import Foundation
import Security

struct StandaloneSettings: Codable, Sendable, Equatable {
    var locale: String = StandaloneSettings.defaultLocale()
    var defaultMode: String = "drive"
    var plannerProvider: String = "auto"
    var plannerBaseUrl: String = "https://api.openai.com/v1"
    var plannerModel: String = ""
    var enableVisionFallback: Bool = true
    var enableSomGrid: Bool = true

    var overlayEnabled: Bool = true
    var yieldOnMouseMove: Bool = true
    var interactiveApproval: Bool = true
    var blockSensitiveActions: Bool = true
    var globalHotkeyEnabled: Bool = true

    var voiceEngine: String = "apple"
    var speechLanguage: String = "auto"
    var speechBaseUrl: String = "http://127.0.0.1:8000/v1"
    var speechModel: String = "Qwen3-ASR-0.6B"

    var realtimeProvider: String = "qwen-omni"
    var realtimeBaseUrl: String = ""
    var realtimeModel: String = ""
    var realtimeVoice: String = ""
    var realtimeAudioOutput: Bool = true

    static func defaultLocale() -> String {
        let preferred = Locale.preferredLanguages.first ?? Locale.current.identifier
        return preferred.lowercased().hasPrefix("zh") ? "zh-CN" : "en"
    }
}

enum StandaloneSecretKey: String, CaseIterable, Sendable {
    case plannerApiKey = "planner_api_key"
    case speechApiKey = "speech_api_key"
    case realtimeApiKey = "realtime_api_key"
}

enum StandaloneKeychain {
    private static let service = "com.orca.skyglide.standalone"

    static func load(_ key: StandaloneSecretKey) -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: key.rawValue,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        guard status == errSecSuccess, let data = result as? Data else { return nil }
        let value = String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines)
        return (value?.isEmpty == false) ? value : nil
    }

    @discardableResult
    static func save(_ value: String?, for key: StandaloneSecretKey) -> Bool {
        let trimmed = (value ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            return delete(key)
        }
        guard let data = trimmed.data(using: .utf8) else { return false }

        let baseQuery: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: key.rawValue
        ]
        let attrs: [String: Any] = [
            kSecValueData as String: data
        ]
        let updateStatus = SecItemUpdate(baseQuery as CFDictionary, attrs as CFDictionary)
        if updateStatus == errSecSuccess {
            return true
        }
        var addQuery = baseQuery
        addQuery[kSecValueData as String] = data
        addQuery[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        return SecItemAdd(addQuery as CFDictionary, nil) == errSecSuccess
    }

    @discardableResult
    static func delete(_ key: StandaloneSecretKey) -> Bool {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: key.rawValue
        ]
        let status = SecItemDelete(query as CFDictionary)
        return status == errSecSuccess || status == errSecItemNotFound
    }
}

enum StandaloneConfigStore {
    static var configDirectory: URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support")
        return base.appendingPathComponent("SkyGlide", isDirectory: true)
    }

    static var configFileURL: URL {
        configDirectory.appendingPathComponent("config.json")
    }

    static func load() -> StandaloneSettings {
        guard let data = try? Data(contentsOf: configFileURL),
              let decoded = try? JSONDecoder().decode(StandaloneSettings.self, from: data) else {
            return StandaloneSettings()
        }
        return decoded
    }

    static func save(_ settings: StandaloneSettings) {
        let dir = configDirectory
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        guard let data = try? encoder.encode(settings) else { return }
        let tmp = dir.appendingPathComponent(".config.json.tmp.\(ProcessInfo.processInfo.processIdentifier)")
        do {
            try data.write(to: tmp, options: .atomic)
            _ = try FileManager.default.replaceItemAt(configFileURL, withItemAt: tmp)
        } catch {
            try? data.write(to: configFileURL, options: .atomic)
            try? FileManager.default.removeItem(at: tmp)
        }
    }
}

struct StandaloneStrings: Sendable {
    let isZh: Bool

    init(locale: String) {
        self.isZh = locale.lowercased().hasPrefix("zh")
    }

    var appSubtitle: String {
        isZh ? "独立原生客户端 · 无需 Orca" : "Native Standalone Client · Zero Orca Required"
    }
    var enterSkyGlide: String {
        isZh ? "进入 SkyGlide 模式" : "Enter SkyGlide Mode"
    }
    var exitSkyGlide: String {
        isZh ? "退出 SkyGlide 模式" : "Exit SkyGlide Mode"
    }
    var heroCaptionIdle: String {
        isZh ? "随时呼出实时语音灵动岛与极光视觉引导，快捷键 ⌥ Space" : "Launch Live Voice Floating Island & Aurora overlay anytime · ⌥ Space"
    }
    var heroCaptionActive: String {
        isZh ? "SkyGlide 模式已激活 · 正在聆听语音指令 · 双击 Esc 急停" : "SkyGlide Mode Active · Listening for voice commands · Esc×2 to stop"
    }
    var quickCommandPlaceholder: String {
        isZh ? "直接输入桌面任务指令，回车立即执行…" : "Type any desktop task and press Return to run…"
    }
    var runButton: String { isZh ? "执行" : "Run" }
    var stopButton: String { isZh ? "急停" : "Stop" }
    var targetAuto: String { isZh ? "自动前台应用" : "Auto (Frontmost)" }

    var tabVoice: String { isZh ? "语音 Voice" : "Voice" }
    var tabEngine: String { isZh ? "引擎 Engine" : "Engine" }
    var tabSystem: String { isZh ? "系统 System" : "System" }

    var daemonReady: String { isZh ? "守护进程就绪" : "Daemon Ready" }
    var daemonStarting: String { isZh ? "守护进程启动中…" : "Daemon Starting…" }
    var daemonError: String { isZh ? "守护进程离线" : "Daemon Offline" }
    var axTrusted: String { isZh ? "辅助功能已授权" : "AX Trusted" }
    var axMissing: String { isZh ? "需要辅助功能权限" : "AX Permission Needed" }
    var screenOk: String { isZh ? "录屏权限正常" : "Screen OK" }
    var screenMissing: String { isZh ? "需要录屏权限" : "Screen Permission Needed" }
    var plannerLabel: String { isZh ? "规划引擎" : "Planner" }

    var voiceEngineLabel: String { isZh ? "语音引擎" : "Voice Engine" }
    var speechLanguageLabel: String { isZh ? "识别语言" : "Speech Language" }
    var speechBaseUrlLabel: String { isZh ? "ASR 接口地址" : "ASR Base URL" }
    var speechModelLabel: String { isZh ? "ASR 模型名称" : "ASR Model" }
    var speechApiKeyLabel: String { isZh ? "ASR API Key (钥匙串)" : "ASR API Key (Keychain)" }
    var realtimeProviderLabel: String { isZh ? "实时语音服务商" : "Realtime Provider" }
    var realtimeModelLabel: String { isZh ? "实时模型 (可选)" : "Realtime Model (Optional)" }
    var realtimeVoiceLabel: String { isZh ? "音色名称 (可选)" : "Realtime Voice (Optional)" }
    var realtimeApiKeyLabel: String { isZh ? "实时 API Key (钥匙串)" : "Realtime API Key (Keychain)" }
    var realtimeAudioOutLabel: String { isZh ? "开启 AI 实时语音播报" : "Enable Realtime Audio Output" }
    var testOverlayButton: String { isZh ? "测试极光浮层演示" : "Test Overlay Tour" }

    var plannerProviderLabel: String { isZh ? "规划器提供方" : "Planner Provider" }
    var defaultModeLabel: String { isZh ? "默认执行模式" : "Default Mode" }
    var plannerBaseUrlLabel: String { isZh ? "API Base URL" : "API Base URL" }
    var plannerModelLabel: String { isZh ? "模型 (留空用默认)" : "Model (blank = default)" }
    var plannerApiKeyLabel: String { isZh ? "Planner API Key (钥匙串)" : "Planner API Key (Keychain)" }
    var visionFallbackLabel: String { isZh ? "启用视觉截屏兜底 (Vision Fallback)" : "Enable Vision Fallback" }
    var somGridLabel: String { isZh ? "启用 Rust 1080p SoM 网格标注" : "Enable Rust SoM Grid Overlay" }
    var warmPlannerButton: String { isZh ? "预热规划器" : "Warm Planner" }
    var refreshAccountsButton: String { isZh ? "刷新本地账号" : "Refresh Accounts" }

    var hotkeyLabel: String { isZh ? "全局快捷键 ⌥ Space 一键进入/退出 SkyGlide 模式" : "Global Hotkey ⌥ Space to Toggle SkyGlide Mode" }
    var overlayGlowLabel: String { isZh ? "启用 3 层极光边框与光学指针" : "Enable 3-Layer Aurora Bezel & Optical Pointer" }
    var yieldMouseLabel: String { isZh ? "鼠标移动时自动礼让用户 (Yield on Mouse Move)" : "Yield to User on Mouse Move" }
    var riskGuardLabel: String { isZh ? "高危操作弹窗确认 (Risk Guard)" : "Interactive Risk Guard Approval" }
    var blockSensitiveLabel: String { isZh ? "默认拦截敏感与密码输入操作" : "Block Sensitive & Secure-Field Actions" }
    var recentRunsTitle: String { isZh ? "最近任务记录" : "Recent Runs" }
    var noRunsYet: String { isZh ? "暂无任务记录，点击上方按钮或按 ⌥ Space 开始" : "No runs yet. Click Enter SkyGlide Mode or press ⌥ Space." }
    var restartDaemonButton: String { isZh ? "重启守护进程" : "Restart Daemon" }
    var openSettingsButton: String { isZh ? "打开系统隐私设置" : "Open Privacy Settings" }
    var saveApplyButton: String { isZh ? "保存并生效" : "Save & Apply" }
    var savedToast: String { isZh ? "配置已保存并同步至守护进程" : "Settings saved and synced to daemon" }
    var keyPlaceholderSaved: String { isZh ? "已保存在钥匙串（留空保持不变）" : "Saved in Keychain (leave blank to keep)" }
    var keyPlaceholderEmpty: String { isZh ? "可选，存入 macOS 钥匙串" : "Optional · stored in macOS Keychain" }

    var menuEnter: String { isZh ? "进入 SkyGlide 模式 (⌥ Space)" : "Enter SkyGlide Mode (⌥ Space)" }
    var menuExit: String { isZh ? "退出 SkyGlide 模式 (⌥ Space)" : "Exit SkyGlide Mode (⌥ Space)" }
    var menuOpenWindow: String { isZh ? "打开 SkyGlide 主窗口" : "Open SkyGlide Window" }
    var menuEmergencyStop: String { isZh ? "紧急停止当前任务 (Esc×2)" : "Emergency Stop (Esc×2)" }
    var menuQuit: String { isZh ? "退出 SkyGlide" : "Quit SkyGlide" }
}
