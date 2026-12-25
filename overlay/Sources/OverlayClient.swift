import Foundation

struct OverlayRect: Codable, Sendable, Equatable {
    let x: Double
    let y: Double
    let width: Double
    let height: Double
}

struct OverlayHintEvent: Codable, Sendable {
    let type: String?
    let kind: String
    let app: String?
    let windowTitle: String?
    let windowId: UInt32?
    let bounds: OverlayRect?
    let mode: String?
    let x: Double?
    let y: Double?
    let label: String?
    let role: String?
    let actionKind: String?
    let button: String?
    let runId: String?
    let state: String?
    let stepText: String?
    let elapsedMs: UInt64?
    let provider: String?
    let reason: String?
    let approvalId: String?
    let action: String?
    let expiresAtMs: UInt64?
    let timeoutMs: UInt64?
    let decision: String?
    let at_ms: UInt64?
}

struct DaemonConfigSnapshot: Codable, Sendable {
    let defaultMode: String?
    let overlayEnabled: Bool?
    let voiceEngine: String?
    let voicePresetId: String?
    let speechLanguage: String?
    let speechBaseUrl: String?
    let speechModel: String?
    let activeVoiceLabel: String?
    let speechHasApiKey: Bool?
    let realtimeProvider: String?
    let realtimeBaseUrl: String?
    let realtimeModel: String?
    let realtimeVoice: String?
    let realtimeAudioOutput: Bool?
    let realtimeHasApiKey: Bool?
    let resolvedPlannerProvider: String?
    let plannerModel: String?
}

struct DaemonStatusSnapshot: Codable, Sendable {
    let version: String?
    let config: DaemonConfigSnapshot?
}

struct AppEntry: Codable, Sendable {
    let pid: Int
    let name: String
    let isActive: Bool?
}

struct VoiceDispatchTelemetry: Codable, Sendable {
    let completion: String?
    let observeMs: UInt64?
    let totalMs: UInt64?
    let stepsDispatched: Int?
    let localFastPath: Bool?
}

struct VoiceDispatchResponse: Codable, Sendable {
    let runId: String?
    let status: String?
    let mode: String?
    let summary: String?
    let reason: String?
    let error: String?
    let telemetry: VoiceDispatchTelemetry?
}

struct VoiceTranscribeResponse: Codable, Sendable {
    let ok: Bool?
    let text: String
    let language: String?
    let engine: String?
    let presetId: String?
    let model: String?
    let elapsedMs: UInt64?
    let durationMs: UInt64?
}

struct VoiceStateUpdate: Encodable, Sendable, Equatable {
    let open: Bool
    let phase: String
    let partialText: String?
    let finalText: String?
    let presetLabel: String?
    let bargeInCount: Int
}

struct AgentHandoffSummaryPayload: Codable, Sendable, Equatable {
    let delivery: String
    let agent: String
    let sessionId: String?
    let chatTitle: String?
    let workspace: String?
    let workspacePath: String?
    let promptPreview: String?
    let screenshotPath: String?
    let screenshotAttached: Bool?
    let ocrAttached: Bool?
    let sourceApp: String?
    let workspaceFallback: Bool?
    let fallbackReason: String?
    let handedOffAtMs: UInt64?

    var displayTarget: String {
        if let title = chatTitle?.trimmingCharacters(in: .whitespacesAndNewlines), !title.isEmpty {
            return title
        }
        if let ws = workspace?.trimmingCharacters(in: .whitespacesAndNewlines), !ws.isEmpty {
            return ws
        }
        let ag = agent.trimmingCharacters(in: .whitespacesAndNewlines)
        return ag.isEmpty ? "Orca" : ag
    }
}

struct AgentHandoffEvent: Codable, Sendable, Equatable {
    let type: String?
    let kind: String?
    let handoff: AgentHandoffSummaryPayload
    let at_ms: UInt64?

    static func decode(from data: Data) -> AgentHandoffEvent? {
        try? JSONDecoder().decode(AgentHandoffEvent.self, from: data)
    }

    static func decode(from text: String) -> AgentHandoffEvent? {
        guard let data = text.data(using: .utf8) else { return nil }
        return decode(from: data)
    }
}

struct AgentVoiceSayEvent: Codable, Sendable, Equatable {
    let type: String?
    let text: String
    let speak: Bool
    let at_ms: UInt64?

    static func decode(from data: Data) -> AgentVoiceSayEvent? {
        try? JSONDecoder().decode(AgentVoiceSayEvent.self, from: data)
    }

    static func decode(from text: String) -> AgentVoiceSayEvent? {
        guard let data = text.data(using: .utf8) else { return nil }
        return decode(from: data)
    }
}

enum VoiceIslandCommandAction: Sendable, Equatable {
    case openFresh
    case bringToFrontOnly
    case close
    case noop
}

/// Pure idempotent state transition helper for `voice_open` / `voice_panel_open` / `voice_close` / `voice_toggle`.
struct VoiceIslandOpenPolicy: Sendable, Equatable {
    private(set) var isOpen: Bool = false

    mutating func apply(commandKind: String) -> VoiceIslandCommandAction {
        switch commandKind {
        case "voice_open", "voice_panel_open":
            if isOpen {
                return .bringToFrontOnly
            }
            isOpen = true
            return .openFresh
        case "voice_close", "voice_panel_close":
            guard isOpen else { return .noop }
            isOpen = false
            return .close
        case "voice_toggle", "voice_panel_toggle":
            if isOpen {
                isOpen = false
                return .close
            } else {
                isOpen = true
                return .openFresh
            }
        default:
            return .noop
        }
    }
}

enum DaemonRunEvent: Sendable {
    case runStarted(runId: String?, goal: String, mode: String?)
    case step(runId: String?, verb: String, target: String, status: String)
    case runFinished(runId: String?, status: String, totalMs: UInt64?, summary: String?, reason: String?)
    case emergencyStop(reason: String)
    case agentHandoff(AgentHandoffEvent)
    case agentVoiceSay(AgentVoiceSayEvent)
}

enum OverlayClientError: Error, LocalizedError {
    case httpError(Int, String)
    case invalidResponse

    var errorDescription: String? {
        switch self {
        case .httpError(let code, let message):
            return "HTTP \(code): \(message)"
        case .invalidResponse:
            return "Invalid response from SkyGlide daemon"
        }
    }
}

struct OverlayStrings: Sendable {
    let locale: String

    init(locale: String) {
        self.locale = OverlayStrings.normalize(locale)
    }

    static func normalize(_ raw: String) -> String {
        let cleaned = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            .split(separator: ".").first.map(String.init) ?? raw
        let lower = cleaned.replacingOccurrences(of: "_", with: "-").lowercased()
        if lower.hasPrefix("zh") {
            if lower.contains("hant") || lower.contains("tw") || lower.contains("hk") || lower.contains("mo") {
                return "zh-TW"
            }
            return "zh-CN"
        }
        if lower.hasPrefix("es") { return "es" }
        if lower.hasPrefix("ru") { return "ru" }
        return "en"
    }

    var stopButton: String {
        switch locale {
        case "zh-CN": return "停止"
        case "zh-TW": return "停止"
        case "es": return "Detener"
        case "ru": return "Стоп"
        default: return "Stop"
        }
    }

    var escHint: String {
        switch locale {
        case "zh-CN": return "双击 Esc 停止"
        case "zh-TW": return "連按兩下 Esc 停止"
        case "es": return "Esc×2 para parar"
        case "ru": return "Esc×2 — стоп"
        default: return "Esc×2 to stop"
        }
    }

    var stoppedToast: String {
        switch locale {
        case "zh-CN": return "已紧急停止"
        case "zh-TW": return "已緊急停止"
        case "es": return "Detenido"
        case "ru": return "Остановлено"
        default: return "Stopped"
        }
    }

    var voiceTitle: String {
        switch locale {
        case "zh-CN": return "SkyGlide 语音指令"
        case "zh-TW": return "SkyGlide 語音指令"
        case "es": return "Comando de voz SkyGlide"
        case "ru": return "Голосовая команда SkyGlide"
        default: return "SkyGlide Voice Command"
        }
    }

    var engineLabel: String {
        switch locale {
        case "zh-CN": return "识别引擎"
        case "zh-TW": return "辨識引擎"
        case "es": return "Motor"
        case "ru": return "Движок"
        default: return "Engine"
        }
    }

    var appleEngineOption: String {
        switch locale {
        case "zh-CN": return "Apple 本地离线 (SpeechAnalyzer)"
        case "zh-TW": return "Apple 本機離線 (SpeechAnalyzer)"
        case "es": return "Apple local (SpeechAnalyzer)"
        case "ru": return "Apple локально (SpeechAnalyzer)"
        default: return "Apple Offline (SpeechAnalyzer)"
        }
    }

    var openaiEngineOption: String {
        switch locale {
        case "zh-CN": return "Qwen3-ASR / OpenAI 兼容"
        case "zh-TW": return "Qwen3-ASR / OpenAI 相容"
        case "es": return "Qwen3-ASR / OpenAI Compatible"
        case "ru": return "Qwen3-ASR / OpenAI-совм."
        default: return "Qwen3-ASR / OpenAI-Compatible"
        }
    }

    var languageLabel: String {
        switch locale {
        case "zh-CN": return "语言"
        case "zh-TW": return "語言"
        case "es": return "Idioma"
        case "ru": return "Язык"
        default: return "Language"
        }
    }

    var startRecording: String {
        switch locale {
        case "zh-CN": return "开始录音"
        case "zh-TW": return "開始錄音"
        case "es": return "Grabar"
        case "ru": return "Запись"
        default: return "Start Recording"
        }
    }

    var stopRecording: String {
        switch locale {
        case "zh-CN": return "停止录音"
        case "zh-TW": return "停止錄音"
        case "es": return "Detener"
        case "ru": return "Стоп запись"
        default: return "Stop Recording"
        }
    }

    var targetAppLabel: String {
        switch locale {
        case "zh-CN": return "目标应用"
        case "zh-TW": return "目標應用"
        case "es": return "Aplicación"
        case "ru": return "Приложение"
        default: return "Target App"
        }
    }

    var frontmostAuto: String {
        switch locale {
        case "zh-CN": return "当前前台应用（自动）"
        case "zh-TW": return "目前前景應用（自動）"
        case "es": return "App activa (Auto)"
        case "ru": return "Активное окно (Авто)"
        default: return "Frontmost App (Auto)"
        }
    }

    var modeLabel: String {
        switch locale {
        case "zh-CN": return "模式"
        case "zh-TW": return "模式"
        case "es": return "Modo"
        case "ru": return "Режим"
        default: return "Mode"
        }
    }

    var executeButton: String {
        switch locale {
        case "zh-CN": return "执行"
        case "zh-TW": return "執行"
        case "es": return "Ejecutar"
        case "ru": return "Выполнить"
        default: return "Execute"
        }
    }

    var transcriptPlaceholder: String {
        switch locale {
        case "zh-CN": return "点击“开始录音”或直接输入指令..."
        case "zh-TW": return "點擊「開始錄音」或直接輸入指令..."
        case "es": return "Pulsa Grabar o escribe una instrucción..."
        case "ru": return "Нажмите «Запись» или введите команду..."
        default: return "Click Start Recording or type a desktop instruction..."
        }
    }

    var readyStatus: String {
        switch locale {
        case "zh-CN": return "就绪 · 仅在点击录音时请求麦克风权限"
        case "zh-TW": return "就緒 · 僅在點擊錄音時請求麥克風權限"
        case "es": return "Listo · El micrófono solo se solicita al grabar"
        case "ru": return "Готов · Микрофон запрашивается только при записи"
        default: return "Ready · Mic is requested only when recording"
        }
    }

    var approvalTitle: String {
        switch locale {
        case "zh-CN": return "风险操作确认"
        case "zh-TW": return "風險操作確認"
        case "es": return "Confirmar acción de riesgo"
        case "ru": return "Подтвердите рискованное действие"
        default: return "Confirm Risky Action"
        }
    }

    var approvalAllowOnce: String {
        switch locale {
        case "zh-CN": return "允许一次 (↩)"
        case "zh-TW": return "允許一次 (↩)"
        case "es": return "Permitir una vez (↩)"
        case "ru": return "Разрешить (↩)"
        default: return "Allow Once (↩)"
        }
    }

    var approvalDeny: String {
        switch locale {
        case "zh-CN": return "拒绝 (Esc)"
        case "zh-TW": return "拒絕 (Esc)"
        case "es": return "Rechazar (Esc)"
        case "ru": return "Отклонить (Esc)"
        default: return "Deny (Esc)"
        }
    }

    func approvalExpiresIn(_ seconds: Int) -> String {
        let clamped = max(0, seconds)
        switch locale {
        case "zh-CN": return "\(clamped)秒后自动拒绝"
        case "zh-TW": return "\(clamped)秒後自動拒絕"
        case "es": return "Auto-rechazo en \(clamped)s"
        case "ru": return "Автоотклонение через \(clamped)с"
        default: return "Auto-deny in \(clamped)s"
        }
    }

    var islandConnecting: String {
        switch locale {
        case "zh-CN": return "正在准备麦克风…"
        case "zh-TW": return "正在準備麥克風…"
        case "es": return "Preparando micrófono…"
        case "ru": return "Подготовка микрофона…"
        default: return "Preparing microphone…"
        }
    }

    var islandListening: String {
        switch locale {
        case "zh-CN": return "正在聆听…"
        case "zh-TW": return "正在聆聽…"
        case "es": return "Escuchando…"
        case "ru": return "Слушаю…"
        default: return "Listening…"
        }
    }

    func islandSpeakingElapsed(_ seconds: Double) -> String {
        let formatted = String(format: "%.1fs", max(0.1, seconds))
        switch locale {
        case "zh-CN": return "正在聆听… \(formatted)"
        case "zh-TW": return "正在聆聽… \(formatted)"
        case "es": return "Escuchando… \(formatted)"
        case "ru": return "Слушаю… \(formatted)"
        default: return "Listening… \(formatted)"
        }
    }

    var islandTranscribing: String {
        switch locale {
        case "zh-CN": return "正在转写…"
        case "zh-TW": return "正在轉寫…"
        case "es": return "Transcribiendo…"
        case "ru": return "Распознавание…"
        default: return "Transcribing…"
        }
    }

    var islandThinking: String {
        switch locale {
        case "zh-CN": return "正在思考…"
        case "zh-TW": return "正在思考…"
        case "es": return "Pensando…"
        case "ru": return "Думаю…"
        default: return "Thinking…"
        }
    }

    var islandRealtimeConnecting: String {
        switch locale {
        case "zh-CN": return "正在连接实时语音…"
        case "zh-TW": return "正在連線即時語音…"
        case "es": return "Conectando voz en tiempo real…"
        case "ru": return "Подключение к голосовому API…"
        default: return "Connecting realtime voice…"
        }
    }

    var islandRealtimeHint: String {
        switch locale {
        case "zh-CN": return "实时通话 · Esc×2 急停"
        case "zh-TW": return "即時通話 · Esc×2 急停"
        case "es": return "Tiempo real · Esc×2 parar"
        case "ru": return "Реалтайм · Esc×2 стоп"
        default: return "Realtime · Esc×2 stop"
        }
    }

    var islandExecuting: String {
        switch locale {
        case "zh-CN": return "正在执行…"
        case "zh-TW": return "正在執行…"
        case "es": return "Ejecutando…"
        case "ru": return "Выполняется…"
        default: return "Executing…"
        }
    }

    var islandMuted: String {
        switch locale {
        case "zh-CN": return "已静音 · 点击麦克风继续"
        case "zh-TW": return "已靜音 · 點擊麥克風繼續"
        case "es": return "Silenciado · Pulsa el micrófono"
        case "ru": return "Микрофон выкл. · Нажмите, чтобы продолжить"
        default: return "Muted · Click mic to resume"
        }
    }

    var islandBargeIn: String {
        switch locale {
        case "zh-CN": return "已打断，正在聆听…"
        case "zh-TW": return "已打斷，正在聆聽…"
        case "es": return "Interrumpido, escuchando…"
        case "ru": return "Прервано, слушаю…"
        default: return "Interrupted, listening…"
        }
    }

    var islandInterruptedPrompt: String {
        switch locale {
        case "zh-CN": return "已打断，请说…"
        case "zh-TW": return "已打斷，請說…"
        case "es": return "Interrumpido, habla ahora…"
        case "ru": return "Прервано, говорите…"
        default: return "Interrupted, speak now…"
        }
    }

    var islandOrbInterruptTooltip: String {
        switch locale {
        case "zh-CN": return "点击打断 AI 并直接说话"
        case "zh-TW": return "點擊打斷 AI 並直接說話"
        case "es": return "Haz clic para interrumpir a la IA"
        case "ru": return "Нажмите, чтобы прервать ИИ"
        default: return "Click to interrupt AI and speak"
        }
    }

    var islandAutoEndpointHint: String {
        switch locale {
        case "zh-CN": return "自动断句 · Esc×2 急停"
        case "zh-TW": return "自動斷句 · Esc×2 急停"
        case "es": return "Auto-envío · Esc×2 parar"
        case "ru": return "Автоотправка · Esc×2 стоп"
        default: return "Auto-endpoint · Esc×2 stop"
        }
    }

    var islandKeyboardPlaceholder: String {
        switch locale {
        case "zh-CN": return "输入指令，按回车执行 · Esc 收起"
        case "zh-TW": return "輸入指令，按 Enter 執行 · Esc 收合"
        case "es": return "Escribe una orden, Enter para ejecutar · Esc"
        case "ru": return "Введите команду, Enter — запуск · Esc"
        default: return "Type instruction, press Enter · Esc to collapse"
        }
    }

    func islandDone(ms: UInt64) -> String {
        switch locale {
        case "zh-CN": return "已完成 · \(ms) ms"
        case "zh-TW": return "已完成 · \(ms) ms"
        case "es": return "Completado · \(ms) ms"
        case "ru": return "Готово · \(ms) ms"
        default: return "Done · \(ms) ms"
        }
    }

    func islandAgentHandoff(_ target: String) -> String {
        let trimmed = target.trimmingCharacters(in: .whitespacesAndNewlines)
        let label = trimmed.isEmpty ? "Orca" : trimmed
        switch locale {
        case "zh-CN": return "↗ 已转交 Orca Agent · \(label)"
        case "zh-TW": return "↗ 已轉交 Orca Agent · \(label)"
        case "es": return "↗ Enviado a Orca Agent · \(label)"
        case "ru": return "↗ Передано в Orca Agent · \(label)"
        default: return "↗ Handed off to Orca Agent · \(label)"
        }
    }

    func islandAgentVoiceSay(_ text: String) -> String {
        let oneLine = text
            .replacingOccurrences(of: "\r", with: " ")
            .replacingOccurrences(of: "\n", with: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !oneLine.isEmpty else { return "" }
        switch locale {
        case "zh-CN": return "Agent: \(oneLine)"
        case "zh-TW": return "Agent: \(oneLine)"
        case "es": return "Agente: \(oneLine)"
        case "ru": return "Агент: \(oneLine)"
        default: return "Agent: \(oneLine)"
        }
    }

    var islandMicTooltip: String {
        switch locale {
        case "zh-CN": return "静音 / 取消静音"
        case "zh-TW": return "靜音 / 取消靜音"
        case "es": return "Silenciar / Activar micrófono"
        case "ru": return "Вкл / выкл микрофон"
        default: return "Mute / Unmute microphone"
        }
    }

    var islandKeyboardTooltip: String {
        switch locale {
        case "zh-CN": return "切换键盘输入"
        case "zh-TW": return "切換鍵盤輸入"
        case "es": return "Alternar entrada de teclado"
        case "ru": return "Показать / скрыть ввод с клавиатуры"
        default: return "Toggle keyboard input"
        }
    }

    var islandCloseTooltip: String {
        switch locale {
        case "zh-CN": return "结束语音通话"
        case "zh-TW": return "結束語音通話"
        case "es": return "Cerrar voz en vivo"
        case "ru": return "Завершить голосовой режим"
        default: return "End live voice"
        }
    }

    var islandMicPermissionDenied: String {
        switch locale {
        case "zh-CN": return "需要麦克风权限：请在系统设置 → 隐私与安全性 → 麦克风 中允许 SkyGlide Overlay"
        case "zh-TW": return "需要麥克風權限：請在系統設定 → 隱私權與安全性 → 麥克風 中允許 SkyGlide Overlay"
        case "es": return "Permiso de micrófono requerido: permite SkyGlide Overlay en Ajustes del Sistema → Privacidad y seguridad → Micrófono"
        case "ru": return "Нужен доступ к микрофону: разрешите SkyGlide Overlay в Системных настройках → Конфиденциальность → Микрофон"
        default: return "Microphone permission required: allow SkyGlide Overlay in System Settings → Privacy & Security → Microphone"
        }
    }

    var islandMicRestricted: String {
        switch locale {
        case "zh-CN": return "麦克风访问受系统策略限制"
        case "zh-TW": return "麥克風存取受系統原則限制"
        case "es": return "Acceso al micrófono restringido por el sistema"
        case "ru": return "Доступ к микрофону ограничен системой"
        default: return "Microphone access is restricted by system policy"
        }
    }
}

actor OverlayClient {
    let baseURL: URL
    let controlToken: String
    private let session: URLSession
    private var sseTask: Task<Void, Never>?

    init(port: Int, controlToken: String) {
        self.baseURL = URL(string: "http://127.0.0.1:\(port)")!
        self.controlToken = controlToken
        let config = URLSessionConfiguration.default
        config.timeoutIntervalForRequest = 60
        config.timeoutIntervalForResource = 0
        // Always bypass system/env proxies for loopback 127.0.0.1 control & SSE traffic.
        config.connectionProxyDictionary = [:]
        self.session = URLSession(configuration: config)
    }

    private func authorizedRequest(path: String, method: String = "GET") -> URLRequest {
        let url = baseURL.appendingPathComponent(path)
        var req = URLRequest(url: url)
        req.httpMethod = method
        if !controlToken.isEmpty {
            req.setValue("Bearer \(controlToken)", forHTTPHeaderField: "Authorization")
        }
        return req
    }

    nonisolated func realtimeWebSocketRequest() -> URLRequest {
        var components = URLComponents(url: baseURL.appendingPathComponent("voice/realtime/ws"), resolvingAgainstBaseURL: false)!
        components.scheme = baseURL.scheme == "https" ? "wss" : "ws"
        if !controlToken.isEmpty {
            components.queryItems = [URLQueryItem(name: "token", value: controlToken)]
        }
        var req = URLRequest(url: components.url!)
        if !controlToken.isEmpty {
            req.setValue(controlToken, forHTTPHeaderField: "X-SkyGlide-Token")
            req.setValue("Bearer \(controlToken)", forHTTPHeaderField: "Authorization")
        }
        return req
    }

    nonisolated func makeLoopbackWebSocketSession() -> URLSession {
        let config = URLSessionConfiguration.default
        config.timeoutIntervalForRequest = 60
        config.timeoutIntervalForResource = 0
        // Bypass system proxies for loopback 127.0.0.1 realtime WebSocket bridge.
        config.connectionProxyDictionary = [:]
        return URLSession(configuration: config)
    }

    func startEventStream(
        onHint: @escaping @Sendable (OverlayHintEvent) -> Void,
        onConfigUpdated: (@Sendable (DaemonConfigSnapshot) -> Void)? = nil,
        onRunEvent: (@Sendable (DaemonRunEvent) -> Void)? = nil,
        onConnectionChanged: @escaping @Sendable (Bool) -> Void
    ) {
        sseTask?.cancel()
        sseTask = Task { [weak self] in
            guard let self else { return }
            var backoffSeconds: Double = 0.5

            while !Task.isCancelled {
                do {
                    var req = await self.authorizedRequest(path: "events", method: "GET")
                    req.setValue("text/event-stream", forHTTPHeaderField: "Accept")
                    req.timeoutInterval = TimeInterval.infinity

                    let (bytes, response) = try await self.session.bytes(for: req)
                    guard let http = response as? HTTPURLResponse, http.statusCode == 200 else {
                        onConnectionChanged(false)
                        try? await Task.sleep(nanoseconds: UInt64(backoffSeconds * 1_000_000_000))
                        backoffSeconds = min(backoffSeconds * 2.0, 5.0)
                        continue
                    }

                    backoffSeconds = 0.5
                    onConnectionChanged(true)

                    let decoder = JSONDecoder()
                    for try await rawLine in bytes.lines {
                        if Task.isCancelled { break }
                        let trimmed = rawLine.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard trimmed.hasPrefix("data:") else { continue }
                        let payload = String(trimmed.dropFirst(5)).trimmingCharacters(in: .whitespaces)
                        guard !payload.isEmpty, let data = payload.data(using: .utf8) else { continue }

                        if let rawObj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                           let eventType = rawObj["type"] as? String {
                            if eventType == "overlay_hint",
                               let hint = try? decoder.decode(OverlayHintEvent.self, from: data) {
                                onHint(hint)
                            } else if eventType == "config_updated",
                                      let cfgObj = rawObj["config"],
                                      let cfgData = try? JSONSerialization.data(withJSONObject: cfgObj),
                                      let cfg = try? decoder.decode(DaemonConfigSnapshot.self, from: cfgData) {
                                onConfigUpdated?(cfg)
                            } else if eventType == "run_started" {
                                let runId = rawObj["run_id"] as? String
                                let goal = rawObj["goal"] as? String ?? ""
                                let mode = rawObj["mode"] as? String
                                onRunEvent?(.runStarted(runId: runId, goal: goal, mode: mode))
                            } else if eventType == "step",
                                      let stepObj = rawObj["step"] as? [String: Any] {
                                let runId = rawObj["run_id"] as? String
                                let verb = stepObj["verb"] as? String ?? ""
                                let target = stepObj["target"] as? String ?? ""
                                let status = stepObj["status"] as? String ?? "ok"
                                onRunEvent?(.step(runId: runId, verb: verb, target: target, status: status))
                            } else if eventType == "run_finished",
                                      let rec = rawObj["record"] as? [String: Any] {
                                let runId = rec["runId"] as? String
                                let status = rec["status"] as? String ?? "unverified"
                                let tel = rec["telemetry"] as? [String: Any]
                                let totalMs = (tel?["totalMs"] as? NSNumber)?.uint64Value
                                let summary = rec["summary"] as? String
                                let reason = rec["reason"] as? String
                                onRunEvent?(.runFinished(
                                    runId: runId,
                                    status: status == "ok" ? (tel?["completion"] as? String ?? status) : status,
                                    totalMs: totalMs,
                                    summary: summary,
                                    reason: reason
                                ))
                            } else if eventType == "agent_handoff",
                                      let handoffEvent = try? decoder.decode(AgentHandoffEvent.self, from: data) {
                                onRunEvent?(.agentHandoff(handoffEvent))
                            } else if eventType == "agent_voice_say",
                                      let voiceSayEvent = try? decoder.decode(AgentVoiceSayEvent.self, from: data) {
                                onRunEvent?(.agentVoiceSay(voiceSayEvent))
                            } else if eventType == "emergency_stop" {
                                let reason = rawObj["reason"] as? String ?? "emergency_stop"
                                onRunEvent?(.emergencyStop(reason: reason))
                                let stopHint = OverlayHintEvent(
                                    type: "overlay_hint",
                                    kind: "hud_status",
                                    app: nil,
                                    windowTitle: nil,
                                    windowId: nil,
                                    bounds: nil,
                                    mode: nil,
                                    x: nil,
                                    y: nil,
                                    label: nil,
                                    role: nil,
                                    actionKind: nil,
                                    button: nil,
                                    runId: rawObj["run_id"] as? String,
                                    state: "stopped",
                                    stepText: reason,
                                    elapsedMs: 0,
                                    provider: nil,
                                    reason: reason,
                                    approvalId: nil,
                                    action: nil,
                                    expiresAtMs: nil,
                                    timeoutMs: nil,
                                    decision: nil,
                                    at_ms: nil
                                )
                                onHint(stopHint)
                            }
                        }
                    }
                    onConnectionChanged(false)
                } catch {
                    onConnectionChanged(false)
                    if Task.isCancelled { break }
                    try? await Task.sleep(nanoseconds: UInt64(backoffSeconds * 1_000_000_000))
                    backoffSeconds = min(backoffSeconds * 2.0, 5.0)
                }
            }
        }
    }

    func stopEventStream() {
        sseTask?.cancel()
        sseTask = nil
    }

    func stop(reason: String) async {
        var req = authorizedRequest(path: "stop", method: "POST")
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["reason": reason])
        _ = try? await session.data(for: req)
    }

    @discardableResult
    func respondApproval(approvalId: String, decision: String) async -> Bool {
        var req = authorizedRequest(path: "approval/respond", method: "POST")
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: [
            "approvalId": approvalId,
            "decision": decision
        ])
        guard let (_, resp) = try? await session.data(for: req),
              let http = resp as? HTTPURLResponse else {
            return false
        }
        return http.statusCode >= 200 && http.statusCode < 300
    }

    func fetchStatus() async -> DaemonStatusSnapshot? {
        let req = authorizedRequest(path: "status", method: "GET")
        guard let (data, resp) = try? await session.data(for: req),
              let http = resp as? HTTPURLResponse,
              http.statusCode == 200 else {
            return nil
        }
        return try? JSONDecoder().decode(DaemonStatusSnapshot.self, from: data)
    }

    func fetchApps() async -> [AppEntry] {
        var req = URLRequest(url: baseURL.appendingPathComponent("mcp"))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let body: [String: Any] = [
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": [
                "name": "skyglide",
                "arguments": ["op": "apps"]
            ]
        ]
        req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        guard let (data, resp) = try? await session.data(for: req),
              let http = resp as? HTTPURLResponse,
              http.statusCode == 200,
              let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let result = root["result"] as? [String: Any],
              let structured = result["structuredContent"] as? [String: Any],
              let appsRaw = structured["apps"],
              let appsData = try? JSONSerialization.data(withJSONObject: appsRaw),
              let decoded = try? JSONDecoder().decode([AppEntry].self, from: appsData) else {
            return []
        }
        return decoded.filter { !$0.name.lowercased().contains("skyglide") }
    }

    func postVoiceState(_ state: VoiceStateUpdate) async {
        var req = authorizedRequest(path: "voice/state", method: "POST")
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONEncoder().encode(state)
        _ = try? await session.data(for: req)
    }

    func dispatchVoice(text: String, app: String?, mode: String? = nil) async throws -> VoiceDispatchResponse {
        var req = authorizedRequest(path: "voice/dispatch", method: "POST")
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        var payload: [String: Any] = [
            "text": text
        ]
        if let mode, !mode.isEmpty {
            payload["mode"] = mode
        }
        if let app, !app.isEmpty {
            payload["app"] = app
        }
        req.httpBody = try JSONSerialization.data(withJSONObject: payload)
        let (data, resp) = try await session.data(for: req)
        guard let http = resp as? HTTPURLResponse else {
            throw OverlayClientError.invalidResponse
        }
        if http.statusCode >= 400 {
            let msg = (try? JSONSerialization.jsonObject(with: data) as? [String: Any])?["error"] as? String
                ?? String(data: data, encoding: .utf8)
                ?? "dispatch failed"
            throw OverlayClientError.httpError(http.statusCode, msg)
        }
        return try JSONDecoder().decode(VoiceDispatchResponse.self, from: data)
    }

    func transcribeWav(_ wavData: Data, language: String?) async throws -> VoiceTranscribeResponse {
        var components = URLComponents(url: baseURL.appendingPathComponent("voice/transcribe"), resolvingAgainstBaseURL: false)!
        if let language, !language.isEmpty, language != "auto" {
            components.queryItems = [URLQueryItem(name: "language", value: language)]
        }
        var req = URLRequest(url: components.url!)
        req.httpMethod = "POST"
        req.timeoutInterval = 60
        if !controlToken.isEmpty {
            req.setValue("Bearer \(controlToken)", forHTTPHeaderField: "Authorization")
        }
        req.setValue("audio/wav", forHTTPHeaderField: "Content-Type")
        req.httpBody = wavData
        let (data, resp) = try await session.data(for: req)
        guard let http = resp as? HTTPURLResponse else {
            throw OverlayClientError.invalidResponse
        }
        if http.statusCode >= 400 {
            let msg = (try? JSONSerialization.jsonObject(with: data) as? [String: Any])?["error"] as? String
                ?? String(data: data, encoding: .utf8)
                ?? "transcription failed"
            throw OverlayClientError.httpError(http.statusCode, msg)
        }
        return try JSONDecoder().decode(VoiceTranscribeResponse.self, from: data)
    }
}
