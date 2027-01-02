import Darwin
import Foundation
import Security

enum DaemonLifecycleState: Sendable, Equatable {
    case stopped
    case starting
    case running(port: Int, version: String)
    case failed(String)
}

/// The app owns its bundled child and stdin writer. The plugin owns a separate endpoint.
@MainActor
final class DaemonManager {
    private var process: Process?
    private var stderrPipe: Pipe?
    private var parentPipe: Pipe?
    private var healthTask: Task<Void, Never>?
    private var isStopping = false

    let port = 17441
    private(set) var controlToken: String
    private(set) var state: DaemonLifecycleState = .stopped
    private(set) var resolvedBinaryPath: String?

    var onStateChanged: (@MainActor (DaemonLifecycleState) -> Void)?

    init() {
        self.controlToken = Self.generateRandomHexToken(byteCount: 32)
    }

    func start(settings: StandaloneSettings, diagnostic: Bool = false) {
        stop()
        isStopping = false
        if FileManager.default.fileExists(atPath: NSHomeDirectory() + "/.skyglide-service/active") {
            updateState(.failed("Shared SkyGlide is managed by launchd. Use its CLI or MCP client."))
            return
        }
        guard Self.isPortFree(port) else {
            updateState(.failed("SkyGlide standalone port 17441 is in use. Check for another copy or a custom plugin port."))
            return
        }
        controlToken = Self.generateRandomHexToken(byteCount: 32)

        guard let binaryURL = Self.locateDaemonBinary() else {
            updateState(.failed("Bundled engine missing. Reinstall SkyGlide.app."))
            return
        }
        resolvedBinaryPath = binaryURL.path
        updateState(.starting)

        let proc = Process()
        proc.executableURL = binaryURL
        proc.arguments = ["--port", String(port)]

        var env = ProcessInfo.processInfo.environment
        // Ensure standard Homebrew & CLI paths are visible to CLI planners (claude/codex/gemini/agy).
        let extraPaths = [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "\(NSHomeDirectory())/.local/bin",
            "\(NSHomeDirectory())/.cargo/bin"
        ]
        let existingPath = env["PATH"] ?? "/usr/bin:/bin:/usr/sbin:/sbin"
        env["PATH"] = (extraPaths + [existingPath]).joined(separator: ":")

        env["SKYGLIDE_STANDALONE"] = "1"
        let cache = (env["HOME"] ?? NSHomeDirectory()) + "/Library/Caches/SkyGlide"
        env["SKYGLIDE_MODELS_DIR"] = env["SKYGLIDE_MODELS_DIR"] ?? cache + "/models/asr"
        env["SKYGLIDE_HANDOFFS_DIR"] = env["SKYGLIDE_HANDOFFS_DIR"] ?? cache + "/handoffs"
        env["SKYGLIDE_HOST"] = "127.0.0.1"
        env["SKYGLIDE_PORT"] = String(port)
        env["SKYGLIDE_CONTROL_TOKEN"] = controlToken
        env["SKYGLIDE_WATCH_PARENT"] = "1"
        env["SKYGLIDE_PARENT_PID"] = String(ProcessInfo.processInfo.processIdentifier)

        env["SKYGLIDE_DEFAULT_MODE"] = settings.defaultMode
        env["SKYGLIDE_PLANNER_PROVIDER"] = settings.plannerProvider
        if !settings.plannerBaseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            env["SKYGLIDE_PLANNER_BASE_URL"] = settings.plannerBaseUrl
        }
        if !settings.plannerModel.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            env["SKYGLIDE_PLANNER_MODEL"] = settings.plannerModel
        }
        if !diagnostic, let key = StandaloneKeychain.load(.plannerApiKey) {
            env["SKYGLIDE_PLANNER_API_KEY"] = key
        }
        env["SKYGLIDE_ENABLE_VISION_FALLBACK"] = settings.enableVisionFallback ? "1" : "0"
        env["SKYGLIDE_ENABLE_SOM_GRID"] = settings.enableSomGrid ? "1" : "0"
        env["SKYGLIDE_OVERLAY_ENABLED"] = settings.overlayEnabled ? "1" : "0"
        env["SKYGLIDE_YIELD_ON_MOUSE_MOVE"] = settings.yieldOnMouseMove ? "1" : "0"
        env["SKYGLIDE_INTERACTIVE_APPROVAL"] = settings.interactiveApproval ? "1" : "0"

        env["SKYGLIDE_VOICE_ENGINE"] = settings.voiceEngine
        env["SKYGLIDE_SPEECH_LANGUAGE"] = settings.speechLanguage
        if !settings.speechBaseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            env["SKYGLIDE_SPEECH_BASE_URL"] = settings.speechBaseUrl
        }
        if !settings.speechModel.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            env["SKYGLIDE_SPEECH_MODEL"] = settings.speechModel
        }
        if !diagnostic, let key = StandaloneKeychain.load(.speechApiKey) {
            env["SKYGLIDE_SPEECH_API_KEY"] = key
        }

        if !settings.realtimeProvider.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            env["SKYGLIDE_REALTIME_PROVIDER"] = settings.realtimeProvider
        }
        if !settings.realtimeBaseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            env["SKYGLIDE_REALTIME_BASE_URL"] = settings.realtimeBaseUrl
        }
        if !settings.realtimeModel.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            env["SKYGLIDE_REALTIME_MODEL"] = settings.realtimeModel
        }
        if !settings.realtimeVoice.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            env["SKYGLIDE_REALTIME_VOICE"] = settings.realtimeVoice
        }
        env["SKYGLIDE_REALTIME_AUDIO_OUTPUT"] = settings.realtimeAudioOutput ? "1" : "0"
        if !diagnostic, let key = StandaloneKeychain.load(.realtimeApiKey) {
            env["SKYGLIDE_REALTIME_API_KEY"] = key
        }

        if diagnostic {
            env["SKYGLIDE_AUTO_PREWARM"] = "0"
            env["SKYGLIDE_AGY_BIN"] = "/dev/null"
        }
        proc.environment = env
        // Finder launches with stdin at EOF. Give the watchdog its own pipe, as the plugin does.
        let parent = Pipe()
        proc.standardInput = parent
        self.parentPipe = parent

        let pipe = Pipe()
        proc.standardError = pipe
        proc.standardOutput = FileHandle.nullDevice
        pipe.fileHandleForReading.readabilityHandler = { handle in
            let data = handle.availableData
            if !data.isEmpty, let line = String(data: data, encoding: .utf8) {
                fputs(line, stderr)
            }
        }
        self.stderrPipe = pipe

        proc.terminationHandler = { [weak self] terminated in
            let code = terminated.terminationStatus
            Task { @MainActor [weak self] in
                guard let self, !self.isStopping, self.process === terminated else { return }
                self.stop()
                self.updateState(.failed("skyglide-daemon exited (code \(code))"))
            }
        }

        do {
            try proc.run()
            self.process = proc
            startHealthPoll(expectedPort: port)
        } catch {
            stop()
            updateState(.failed("Failed to launch daemon: \(error.localizedDescription)"))
        }
    }

    func stop() {
        isStopping = true
        healthTask?.cancel()
        healthTask = nil
        try? parentPipe?.fileHandleForWriting.close()
        parentPipe = nil
        stderrPipe?.fileHandleForReading.readabilityHandler = nil
        stderrPipe = nil
        if let proc = process {
            if proc.isRunning {
                proc.terminate()
                let deadline = Date().addingTimeInterval(1.2)
                while proc.isRunning && Date() < deadline {
                    Thread.sleep(forTimeInterval: 0.05)
                }
                if proc.isRunning {
                    kill(proc.processIdentifier, SIGKILL)
                }
            }
        }
        process = nil
        updateState(.stopped)
    }

    private func startHealthPoll(expectedPort: Int) {
        healthTask?.cancel()
        healthTask = Task { [weak self] in
            guard let self else { return }
            let cfg = URLSessionConfiguration.ephemeral
            cfg.timeoutIntervalForRequest = 1.5
            cfg.connectionProxyDictionary = [:]
            let session = URLSession(configuration: cfg)
            let url = URL(string: "http://127.0.0.1:\(expectedPort)/health")!

            for _ in 0..<60 {
                if Task.isCancelled { return }
                do {
                    let (data, resp) = try await session.data(from: url)
                    if let http = resp as? HTTPURLResponse, http.statusCode == 200 {
                        guard !Task.isCancelled, self.port == expectedPort else { return }
                        let expected = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
                        guard let body = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                              body["service"] as? String == "skyglide-daemon",
                              body["standalone"] as? Bool == true,
                              let ver = body["version"] as? String, ver == expected,
                              let pid = body["pid"] as? Int32, pid == self.process?.processIdentifier else {
                            self.stop()
                            self.updateState(.failed("Daemon identity or version mismatch. Rebuild SkyGlide.app."))
                            return
                        }
                        self.updateState(.running(port: expectedPort, version: ver))
                        return
                    }
                } catch {
                    // Retry while daemon binds
                }
                try? await Task.sleep(nanoseconds: 150_000_000)
            }
            if !Task.isCancelled {
                self.stop()
                self.updateState(.failed("Timed out waiting for skyglide-daemon on :\(expectedPort)"))
            }
        }
    }

    private func updateState(_ next: DaemonLifecycleState) {
        guard state != next else { return }
        state = next
        onStateChanged?(next)
    }

    // MARK: - Binary Discovery & Network Helpers

    static func locateDaemonBinary() -> URL? {
        let url = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/skyglide-daemon")
        return FileManager.default.isExecutableFile(atPath: url.path) ? url : nil
    }

    private static func isPortFree(_ port: Int) -> Bool {
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { return false }
        defer { close(fd) }

        var opt: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &opt, socklen_t(MemoryLayout<Int32>.size))

        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = in_port_t(UInt16(port).bigEndian)
        addr.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))

        let result = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        return result == 0
    }

    static func generateRandomHexToken(byteCount: Int) -> String {
        var bytes = [UInt8](repeating: 0, count: byteCount)
        let status = SecRandomCopyBytes(kSecRandomDefault, byteCount, &bytes)
        if status == errSecSuccess {
            return bytes.map { String(format: "%02x", $0) }.joined()
        }
        return UUID().uuidString.replacingOccurrences(of: "-", with: "")
    }
}
