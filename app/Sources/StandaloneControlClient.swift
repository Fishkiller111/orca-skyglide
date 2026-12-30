import Foundation

struct StandaloneFullStatus: Sendable {
    let version: String
    let accessibilityTrusted: Bool?
    let screenRecordingGranted: Bool?
    let plannerProvider: String
    let plannerModel: String
    let plannerReady: Bool
    let accountLabel: String?
    let activeVoiceLabel: String
    let defaultMode: String
}

struct StandaloneHistoryEntry: Sendable {
    let goal: String
    let status: String
    let mode: String
    let totalMs: UInt64?
}

/// Lightweight loopback HTTP client for standalone control center actions (`POST /config`,
/// `GET /status`, `GET /history`, `POST /planner/warm`, `POST /accounts/refresh`, `POST /overlay/test`).
actor StandaloneControlClient {
    private var baseURL: URL
    private var controlToken: String
    private let session: URLSession

    init(port: Int, controlToken: String) {
        self.baseURL = URL(string: "http://127.0.0.1:\(port)")!
        self.controlToken = controlToken
        let cfg = URLSessionConfiguration.default
        cfg.timeoutIntervalForRequest = 30
        cfg.connectionProxyDictionary = [:]
        self.session = URLSession(configuration: cfg)
    }

    func updateConnection(port: Int, controlToken: String) {
        self.baseURL = URL(string: "http://127.0.0.1:\(port)")!
        self.controlToken = controlToken
    }

    private func makeRequest(path: String, method: String = "GET") -> URLRequest {
        var req = URLRequest(url: baseURL.appendingPathComponent(path))
        req.httpMethod = method
        if !controlToken.isEmpty {
            req.setValue("Bearer \(controlToken)", forHTTPHeaderField: "Authorization")
        }
        return req
    }

    func fetchFullStatus() async -> StandaloneFullStatus? {
        let req = makeRequest(path: "status", method: "GET")
        guard let (data, resp) = try? await session.data(for: req),
              let http = resp as? HTTPURLResponse,
              http.statusCode == 200,
              let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return nil
        }
        let version = (root["version"] as? String) ?? "0.9"
        let cfg = root["config"] as? [String: Any] ?? [:]
        let provider = (cfg["resolvedPlannerProvider"] as? String) ?? (cfg["plannerProvider"] as? String) ?? "auto"
        let model = (cfg["plannerModel"] as? String) ?? ""
        let ready = (cfg["plannerReady"] as? Bool) ?? false
        let account = cfg["accountLabel"] as? String
        let voiceLabel = (cfg["activeVoiceLabel"] as? String) ?? "Apple SpeechAnalyzer"
        let defaultMode = (cfg["defaultMode"] as? String) ?? "drive"
        let permissions = root["permissions"] as? [String: Any]
        return StandaloneFullStatus(
            version: version,
            accessibilityTrusted: permissions?["accessibilityTrusted"] as? Bool,
            screenRecordingGranted: permissions?["screenRecordingGranted"] as? Bool,
            plannerProvider: provider,
            plannerModel: model,
            plannerReady: ready,
            accountLabel: account,
            activeVoiceLabel: voiceLabel,
            defaultMode: defaultMode
        )
    }

    @discardableResult
    func applySettings(_ settings: StandaloneSettings, secrets: [StandaloneSecretKey: String?]) async -> Bool {
        var req = makeRequest(path: "config", method: "POST")
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")

        var patch: [String: Any] = [
            "defaultMode": settings.defaultMode,
            "plannerProvider": settings.plannerProvider,
            "plannerBaseUrl": settings.plannerBaseUrl,
            "plannerModel": settings.plannerModel,
            "enableVisionFallback": settings.enableVisionFallback,
            "enableSomGrid": settings.enableSomGrid,
            "overlayEnabled": settings.overlayEnabled,
            "yieldOnMouseMove": settings.yieldOnMouseMove,
            "interactiveApproval": settings.interactiveApproval,
            "blockSensitiveActions": settings.blockSensitiveActions,
            "voiceEngine": settings.voiceEngine,
            "speechLanguage": settings.speechLanguage,
            "speechBaseUrl": settings.speechBaseUrl,
            "speechModel": settings.speechModel,
            "realtimeProvider": settings.realtimeProvider,
            "realtimeBaseUrl": settings.realtimeBaseUrl,
            "realtimeModel": settings.realtimeModel,
            "realtimeVoice": settings.realtimeVoice,
            "realtimeAudioOutput": settings.realtimeAudioOutput
        ]

        if let plannerKey = secrets[.plannerApiKey] ?? nil, !plannerKey.isEmpty {
            patch["plannerApiKey"] = plannerKey
        }
        if let speechKey = secrets[.speechApiKey] ?? nil, !speechKey.isEmpty {
            patch["speechApiKey"] = speechKey
        }
        if let realtimeKey = secrets[.realtimeApiKey] ?? nil, !realtimeKey.isEmpty {
            patch["realtimeApiKey"] = realtimeKey
        }

        req.httpBody = try? JSONSerialization.data(withJSONObject: patch)
        guard let (_, resp) = try? await session.data(for: req),
              let http = resp as? HTTPURLResponse else {
            return false
        }
        return http.statusCode >= 200 && http.statusCode < 300
    }

    func fetchHistory(limit: Int = 8) async -> [StandaloneHistoryEntry] {
        var components = URLComponents(url: baseURL.appendingPathComponent("history"), resolvingAgainstBaseURL: false)!
        components.queryItems = [URLQueryItem(name: "limit", value: String(limit))]
        var req = URLRequest(url: components.url!)
        req.httpMethod = "GET"
        if !controlToken.isEmpty {
            req.setValue("Bearer \(controlToken)", forHTTPHeaderField: "Authorization")
        }
        guard let (data, resp) = try? await session.data(for: req),
              let http = resp as? HTTPURLResponse,
              http.statusCode == 200,
              let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let runs = root["runs"] as? [[String: Any]] else {
            return []
        }
        return runs.map { item in
            let goal = (item["goal"] as? String) ?? ""
            let status = (item["status"] as? String) ?? "unknown"
            let mode = (item["mode"] as? String) ?? "drive"
            let tel = item["telemetry"] as? [String: Any]
            let totalMs = (tel?["totalMs"] as? NSNumber)?.uint64Value
            let stage = status == "ok" ? (tel?["completion"] as? String ?? status) : status
            return StandaloneHistoryEntry(goal: goal, status: stage, mode: mode, totalMs: totalMs)
        }
    }

    func warmPlanner() async -> Bool {
        var req = makeRequest(path: "planner/warm", method: "POST")
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["reset": false, "wait": false])
        guard let (_, resp) = try? await session.data(for: req),
              let http = resp as? HTTPURLResponse else {
            return false
        }
        return http.statusCode >= 200 && http.statusCode < 300
    }

    func refreshAccounts() async -> Bool {
        let req = makeRequest(path: "accounts/refresh", method: "POST")
        guard let (_, resp) = try? await session.data(for: req),
              let http = resp as? HTTPURLResponse else {
            return false
        }
        return http.statusCode >= 200 && http.statusCode < 300
    }

    func triggerOverlayTest() async -> Bool {
        var req = makeRequest(path: "overlay/test", method: "POST")
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["mode": "tour"])
        guard let (_, resp) = try? await session.data(for: req),
              let http = resp as? HTTPURLResponse else {
            return false
        }
        return http.statusCode >= 200 && http.statusCode < 300
    }
}
