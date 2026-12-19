import AVFoundation
import Foundation

/// High-level lifecycle phases of a SkyGlide live voice session.
/// Shared by v1.3a `LocalVadVoiceTransport` and v1.3b `CloudRealtimeVoiceTransport`.
enum LiveVoicePhase: String, Codable, Sendable {
    case closed
    case connecting
    case listening
    case speaking
    case transcribing
    case thinking
    case executing
    case muted
    case error
}

struct LiveVoiceTransportCallbacks: Sendable {
    let onPhaseChanged: @MainActor (LiveVoicePhase) -> Void
    let onAudioLevel: @MainActor (Float) -> Void
    let onSubtitleChanged: @MainActor (_ partial: String?, _ final: String?) -> Void
    let onActionStatus: @MainActor (String?) -> Void
    let onBargeInTriggered: @MainActor () -> Void
}

/// Clean transport abstraction so v1.3a local continuous VAD + ASR presets and
/// v1.3b Cloud Realtime APIs (Qwen-Omni-Realtime, Gemini Live API, OpenAI Realtime API)
/// drive the exact same Skydive Live Voice Floating Island.
@MainActor
protocol LiveVoiceTransport: AnyObject {
    var phase: LiveVoicePhase { get }
    var isMuted: Bool { get }
    var presetLabel: String { get }
    var bargeInCount: Int { get }
    var canInterrupt: Bool { get }

    func setLocale(_ locale: String)
    func start(config: DaemonConfigSnapshot?, callbacks: LiveVoiceTransportCallbacks)
    func stop()
    func setMuted(_ muted: Bool)
    func updateDaemonConfig(_ config: DaemonConfigSnapshot)
    func setExecuting(_ executing: Bool, statusText: String?)
    func submitTypedCommand(_ text: String)
    func interrupt()
}

/// Thread-safe AVAudioEngine + RealtimeMonoResampler bridge converting live microphone input
/// into 16 kHz mono Float32 PCM frames for `VoiceActivityDetector`.
/// Strictly removes the input tap and stops `AVAudioEngine` on `stop()`.
private final class VadAudioCaptureBridge: @unchecked Sendable {
    private let stateLock = NSLock()
    private let processingQueue = DispatchQueue(label: "ai.orca.skyglide.vad.audio", qos: .userInteractive)
    private let vad = VoiceActivityDetector()

    private var audioEngine: AVAudioEngine?
    private var resampler: RealtimeMonoResampler?
    private var running = false
    private var lastLevelEmitTime: TimeInterval = 0

    private var onVadEvents: (@Sendable ([VadEvent]) -> Void)?
    private var onAudioLevel: (@Sendable (Float) -> Void)?

    func setExecuting(_ executing: Bool) {
        processingQueue.async { [weak self] in
            self?.vad.isExecuting = executing
        }
    }

    func start(
        onVadEvents: @escaping @Sendable ([VadEvent]) -> Void,
        onAudioLevel: @escaping @Sendable (Float) -> Void
    ) throws {
        stop()

        let engine = AVAudioEngine()
        let inputNode = engine.inputNode
        let inputFormat = inputNode.outputFormat(forBus: 0)
        guard inputFormat.sampleRate > 0, inputFormat.channelCount > 0 else {
            throw NSError(
                domain: "SkyGlideLocalVad",
                code: -1,
                userInfo: [NSLocalizedDescriptionKey: "No active audio input device detected"]
            )
        }
        guard let monoResampler = RealtimeMonoResampler(
            inputSampleRate: inputFormat.sampleRate,
            targetSampleRate: 16_000
        ) else {
            throw NSError(
                domain: "SkyGlideLocalVad",
                code: -2,
                userInfo: [NSLocalizedDescriptionKey: "Unable to create 16kHz mono resampler"]
            )
        }

        fputs(
            "[skyglide-overlay] local vad mic starting format=(ch=\(inputFormat.channelCount), sr=\(Int(inputFormat.sampleRate)), interleaved=\(inputFormat.isInterleaved)) -> mono 16000Hz\n",
            stderr
        )
        fflush(stderr)

        stateLock.lock()
        self.audioEngine = engine
        self.resampler = monoResampler
        self.onVadEvents = onVadEvents
        self.onAudioLevel = onAudioLevel
        self.running = true
        self.lastLevelEmitTime = 0
        stateLock.unlock()

        processingQueue.sync {
            self.vad.reset(preserveNoiseFloor: false)
            self.vad.isExecuting = false
        }

        inputNode.removeTap(onBus: 0)
        inputNode.installTap(onBus: 0, bufferSize: 1024, format: inputFormat) { [weak self] buffer, _ in
            self?.handleTapBuffer(buffer)
        }

        engine.prepare()
        try engine.start()
    }

    private func handleTapBuffer(_ buffer: AVAudioPCMBuffer) {
        stateLock.lock()
        let active = running
        let monoResampler = resampler
        let eventCb = onVadEvents
        let levelCb = onAudioLevel
        stateLock.unlock()

        guard active, let monoResampler else { return }

        let samples = monoResampler.convertToMonoFloat32(buffer)
        guard !samples.isEmpty else { return }

        processingQueue.async { [weak self] in
            guard let self else { return }
            self.stateLock.lock()
            let stillActive = self.running
            self.stateLock.unlock()
            guard stillActive else { return }

            let (events, rms) = self.vad.process(samples: samples)
            let now = Date().timeIntervalSinceReferenceDate
            if let levelCb, (now - self.lastLevelEmitTime) >= 0.025 {
                self.lastLevelEmitTime = now
                // Normalize RMS to 0.0...1.0 visual scale for the audio orb
                let visualLevel = min(1.0, max(0.0, (rms - 0.004) / 0.14))
                levelCb(visualLevel)
            }
            if !events.isEmpty, let eventCb {
                eventCb(events)
            }
        }
    }

    func stop() {
        stateLock.lock()
        let eng = audioEngine
        running = false
        audioEngine = nil
        resampler = nil
        onVadEvents = nil
        onAudioLevel = nil
        stateLock.unlock()

        if let eng {
            eng.inputNode.removeTap(onBus: 0)
            if eng.isRunning {
                eng.stop()
            }
            eng.reset()
        }
        processingQueue.async { [weak self] in
            self?.vad.reset(preserveNoiseFloor: false)
            self?.vad.isExecuting = false
        }
    }
}

/// Phase 1 (v1.3a) Local Continuous VAD + Existing ASR Preset transport.
/// Seamlessly reuses `Qwen3-ASR 17861`, `Metal Whisper`, or `Apple SpeechAnalyzer` with 0 MB extra disk usage.
@MainActor
final class LocalVadVoiceTransport: LiveVoiceTransport {
    private let client: OverlayClient
    private let vadBridge = VadAudioCaptureBridge()
    private let appleEngine = AppleSpeechEngine()

    private var strings: OverlayStrings
    private var config: DaemonConfigSnapshot?
    private var callbacks: LiveVoiceTransportCallbacks?

    private(set) var phase: LiveVoicePhase = .closed
    private(set) var isMuted: Bool = false
    private(set) var bargeInCount: Int = 0

    var canInterrupt: Bool {
        isStarted && !isMuted && (isExecuting || phase == .executing || phase == .thinking || phase == .transcribing)
    }

    private var isStarted: Bool = false
    private var isExecuting: Bool = false
    private var sessionGeneration: UInt64 = 0
    private var transcribeTask: Task<Void, Never>?
    private var dispatchTask: Task<Void, Never>?
    private var appleEndpointTimer: Timer?
    private var lastAppleText: String = ""
    private var lastReportedState: VoiceStateUpdate?

    var presetLabel: String {
        if let label = config?.activeVoiceLabel, !label.isEmpty {
            return label
        }
        let engine = config?.voiceEngine ?? "apple"
        switch engine {
        case "apple":
            return "Apple SpeechAnalyzer"
        case "local-whisper":
            return config?.speechModel ?? "Whisper (Metal)"
        default:
            return config?.speechModel ?? "Qwen3-ASR"
        }
    }

    init(client: OverlayClient, locale: String) {
        self.client = client
        self.strings = OverlayStrings(locale: locale)
    }

    func setLocale(_ locale: String) {
        strings = OverlayStrings(locale: locale)
    }

    func start(config: DaemonConfigSnapshot?, callbacks: LiveVoiceTransportCallbacks) {
        self.callbacks = callbacks
        if let config {
            self.config = config
        }
        self.isStarted = true
        self.isMuted = false
        self.isExecuting = false
        self.sessionGeneration &+= 1
        let gen = self.sessionGeneration

        transition(to: .connecting, partial: nil, final: nil)
        callbacks.onActionStatus(strings.islandConnecting)

        Task { @MainActor [weak self] in
            guard let self, self.isStarted, self.sessionGeneration == gen else { return }
            if self.config == nil, let status = await self.client.fetchStatus(), let cfg = status.config {
                self.config = cfg
            }
            guard self.isStarted, self.sessionGeneration == gen else { return }
            await self.startActiveAudioCapture(generation: gen)
        }
    }

    func stop() {
        stop(reportClosed: true)
    }

    func stop(reportClosed: Bool) {
        isStarted = false
        isMuted = false
        isExecuting = false
        sessionGeneration &+= 1

        appleEndpointTimer?.invalidate()
        appleEndpointTimer = nil
        transcribeTask?.cancel()
        transcribeTask = nil
        dispatchTask?.cancel()
        dispatchTask = nil

        vadBridge.stop()
        if appleEngine.active {
            Task { @MainActor [weak self] in
                _ = await self?.appleEngine.stopRecording()
            }
        }

        callbacks?.onAudioLevel(0)
        if reportClosed {
            transition(to: .closed, partial: nil, final: nil, forceReport: true)
        } else {
            phase = .closed
        }
        callbacks = nil
    }

    func setMuted(_ muted: Bool) {
        guard isStarted, muted != isMuted else { return }
        isMuted = muted
        sessionGeneration &+= 1
        let gen = sessionGeneration

        appleEndpointTimer?.invalidate()
        appleEndpointTimer = nil

        if muted {
            vadBridge.stop()
            if appleEngine.active {
                Task { @MainActor [weak self] in
                    _ = await self?.appleEngine.stopRecording()
                }
            }
            callbacks?.onAudioLevel(0)
            transition(to: .muted, partial: nil, final: nil)
            callbacks?.onActionStatus(strings.islandMuted)
        } else {
            transition(to: .connecting, partial: nil, final: nil)
            callbacks?.onActionStatus(strings.islandConnecting)
            Task { @MainActor [weak self] in
                guard let self, self.isStarted, !self.isMuted, self.sessionGeneration == gen else { return }
                await self.startActiveAudioCapture(generation: gen)
            }
        }
    }

    func updateDaemonConfig(_ newConfig: DaemonConfigSnapshot) {
        let prevEngine = config?.voiceEngine
        let prevLang = config?.speechLanguage
        let prevPreset = config?.voicePresetId
        self.config = newConfig

        guard isStarted, !isMuted else { return }
        let engineChanged = prevEngine != nil && (prevEngine != newConfig.voiceEngine || prevPreset != newConfig.voicePresetId)
        let appleLangChanged = newConfig.voiceEngine == "apple" && prevLang != newConfig.speechLanguage
        if engineChanged || appleLangChanged {
            sessionGeneration &+= 1
            let gen = sessionGeneration
            stopAudioHardwareOnly()
            Task { @MainActor [weak self] in
                guard let self, self.isStarted, !self.isMuted, self.sessionGeneration == gen else { return }
                await self.startActiveAudioCapture(generation: gen)
            }
        } else {
            reportStateToDaemon(open: true, phase: phase, partial: nil, final: nil)
        }
    }

    func setExecuting(_ executing: Bool, statusText: String?) {
        guard isStarted else { return }
        isExecuting = executing
        vadBridge.setExecuting(executing)

        if executing {
            if !isMuted {
                transition(to: .executing, partial: nil, final: nil)
            }
            if let statusText, !statusText.isEmpty {
                callbacks?.onActionStatus(statusText)
            }
        } else {
            if let statusText, !statusText.isEmpty {
                callbacks?.onActionStatus(statusText)
            }
            if !isMuted && phase == .executing {
                transition(to: .listening, partial: nil, final: nil)
            }
        }
    }

    func submitTypedCommand(_ text: String) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, isStarted else { return }
        if isExecuting {
            interrupt()
        }
        callbacks?.onSubtitleChanged(nil, trimmed)
        dispatchRecognizedUtterance(trimmed)
    }

    func interrupt() {
        guard isStarted else { return }
        bargeInCount += 1
        dispatchTask?.cancel()
        dispatchTask = nil
        transcribeTask?.cancel()
        transcribeTask = nil
        let wasExecuting = isExecuting
        isExecuting = false
        vadBridge.setExecuting(false)
        if wasExecuting {
            let apiClient = client
            Task {
                await apiClient.stop(reason: "voice orb interrupt")
            }
        }
        if !isMuted {
            transition(to: .listening, partial: nil, final: nil, forceReport: true)
        }
        callbacks?.onAudioLevel(0)
        callbacks?.onBargeInTriggered()
        callbacks?.onActionStatus(strings.islandInterruptedPrompt)
    }

    // MARK: - Private Audio Pipeline

    private func stopAudioHardwareOnly() {
        appleEndpointTimer?.invalidate()
        appleEndpointTimer = nil
        vadBridge.stop()
        if appleEngine.active {
            Task { @MainActor [weak self] in
                _ = await self?.appleEngine.stopRecording()
            }
        }
        callbacks?.onAudioLevel(0)
    }

    private func effectiveVoiceEngine() -> String {
        config?.voiceEngine ?? "apple"
    }

    private func effectiveSpeechLanguage() -> String? {
        guard let lang = config?.speechLanguage, !lang.isEmpty, lang != "auto" else {
            return nil
        }
        return lang
    }

    private func appleLocaleIdentifier() -> String? {
        switch config?.speechLanguage {
        case "zh-CN": return "zh-CN"
        case "zh-TW": return "zh-TW"
        case "en": return "en-US"
        case "es": return "es-ES"
        case "ru": return "ru-RU"
        default: return nil
        }
    }

    private func startActiveAudioCapture(generation gen: UInt64) async {
        // Lazily request microphone permission only when Island is open & unmuted
        let perm = await MicrophonePermissionHelper.ensureAccess(logPrefix: "skyglide-overlay")
        guard isStarted, !isMuted, sessionGeneration == gen else { return }
        switch perm {
        case .denied:
            transition(to: .error, partial: strings.islandMicPermissionDenied, final: nil, forceReport: true)
            callbacks?.onActionStatus(strings.islandMicPermissionDenied)
            return
        case .restricted:
            transition(to: .error, partial: strings.islandMicRestricted, final: nil, forceReport: true)
            callbacks?.onActionStatus(strings.islandMicRestricted)
            return
        case .authorized:
            break
        }

        if effectiveVoiceEngine() == "apple" {
            startAppleStreamingCapture(generation: gen)
        } else {
            startLocalVadCapture(generation: gen)
        }
    }

    private func startLocalVadCapture(generation gen: UInt64) {
        do {
            try vadBridge.start(
                onVadEvents: { [weak self] events in
                    Task { @MainActor [weak self] in
                        guard let self, self.isStarted, !self.isMuted, self.sessionGeneration == gen else { return }
                        self.handleVadEvents(events, generation: gen)
                    }
                },
                onAudioLevel: { [weak self] level in
                    Task { @MainActor [weak self] in
                        guard let self, self.isStarted, !self.isMuted, self.sessionGeneration == gen else { return }
                        self.callbacks?.onAudioLevel(level)
                    }
                }
            )
            vadBridge.setExecuting(isExecuting)
            transition(to: isExecuting ? .executing : .listening, partial: nil, final: nil)
            if !isExecuting {
                callbacks?.onActionStatus(strings.islandListening)
            }
        } catch {
            transition(to: .error, partial: nil, final: nil)
            callbacks?.onActionStatus(error.localizedDescription)
        }
    }

    private func startAppleStreamingCapture(generation gen: UInt64) {
        lastAppleText = ""
        appleEngine.startRecording(
            localeIdentifier: appleLocaleIdentifier(),
            onPartial: { [weak self] text in
                guard let self, self.isStarted, !self.isMuted, self.sessionGeneration == gen else { return }
                let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !trimmed.isEmpty else { return }

                // Barge-in when user starts speaking a new utterance while executing
                if self.isExecuting && trimmed != self.lastAppleText {
                    self.triggerBargeIn()
                }

                self.lastAppleText = trimmed
                if self.phase != .speaking {
                    self.transition(to: .speaking, partial: trimmed, final: nil)
                } else {
                    self.reportStateToDaemon(open: true, phase: .speaking, partial: trimmed, final: nil)
                }
                self.callbacks?.onSubtitleChanged(trimmed, nil)
                self.scheduleAppleAutoEndpoint(expectedText: trimmed, generation: gen)
            },
            onStatus: { [weak self] _ in
                guard let self, self.isStarted, !self.isMuted, self.sessionGeneration == gen else { return }
                if self.phase == .connecting {
                    self.transition(to: .listening, partial: nil, final: nil)
                    self.callbacks?.onActionStatus(self.strings.islandListening)
                }
            },
            onError: { [weak self] err in
                guard let self, self.isStarted, self.sessionGeneration == gen else { return }
                self.transition(to: .error, partial: nil, final: nil)
                self.callbacks?.onActionStatus(err)
            },
            onAudioLevel: { [weak self] rms in
                let visualLevel = min(1.0, max(0.0, (rms - 0.004) / 0.14))
                Task { @MainActor [weak self] in
                    guard let self, self.isStarted, !self.isMuted, self.sessionGeneration == gen else { return }
                    self.callbacks?.onAudioLevel(visualLevel)
                }
            }
        )
        transition(to: .listening, partial: nil, final: nil)
        callbacks?.onActionStatus(strings.islandListening)
    }

    private func scheduleAppleAutoEndpoint(expectedText: String, generation gen: UInt64) {
        appleEndpointTimer?.invalidate()
        appleEndpointTimer = Timer.scheduledTimer(withTimeInterval: 0.9, repeats: false) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.isStarted, !self.isMuted, self.sessionGeneration == gen else { return }
                let finalUtterance = self.lastAppleText.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !finalUtterance.isEmpty, finalUtterance == expectedText else { return }
                self.appleEngine.resetTranscriptBuffer()
                self.lastAppleText = ""
                self.callbacks?.onSubtitleChanged(nil, finalUtterance)
                self.dispatchRecognizedUtterance(finalUtterance)
            }
        }
    }

    private func handleVadEvents(_ events: [VadEvent], generation gen: UInt64) {
        for ev in events {
            switch ev {
            case .bargeInDetected:
                triggerBargeIn()

            case .speechStarted:
                transcribeTask?.cancel()
                transition(to: .speaking, partial: strings.islandListening, final: nil)
                callbacks?.onSubtitleChanged(strings.islandListening, nil)

            case .speechProgress(let durationMs, _):
                let secs = Double(durationMs) / 1000.0
                let liveLabel = strings.islandSpeakingElapsed(secs)
                callbacks?.onSubtitleChanged(liveLabel, nil)

            case .utteranceCompleted(let wavData, _):
                handleCompletedVadUtterance(wavData: wavData, generation: gen)

            case .utteranceDiscarded:
                if !isExecuting && !isMuted && phase == .speaking {
                    transition(to: .listening, partial: nil, final: nil)
                    callbacks?.onActionStatus(strings.islandListening)
                }
            }
        }
    }

    private func triggerBargeIn() {
        bargeInCount += 1
        isExecuting = false
        vadBridge.setExecuting(false)
        dispatchTask?.cancel()
        dispatchTask = nil
        callbacks?.onBargeInTriggered()
        callbacks?.onActionStatus(strings.islandBargeIn)
        transition(to: .speaking, partial: strings.islandBargeIn, final: nil, forceReport: true)

        let apiClient = client
        Task {
            await apiClient.stop(reason: "voice barge-in")
        }
    }

    private func handleCompletedVadUtterance(wavData: Data, generation gen: UInt64) {
        transcribeTask?.cancel()
        transition(to: .transcribing, partial: strings.islandTranscribing, final: nil)
        callbacks?.onActionStatus(strings.islandTranscribing)

        let lang = effectiveSpeechLanguage()
        let apiClient = client

        transcribeTask = Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let res = try await apiClient.transcribeWav(wavData, language: lang)
                guard !Task.isCancelled, self.isStarted, self.sessionGeneration == gen else { return }

                let text = res.text.trimmingCharacters(in: .whitespacesAndNewlines)
                if text.isEmpty || Self.isNoiseOnlyTranscript(text) {
                    if !self.isMuted && !self.isExecuting {
                        self.transition(to: .listening, partial: nil, final: nil)
                        self.callbacks?.onActionStatus(self.strings.islandListening)
                    }
                    return
                }

                self.callbacks?.onSubtitleChanged(nil, text)
                self.dispatchRecognizedUtterance(text)
            } catch {
                guard !Task.isCancelled, self.isStarted, self.sessionGeneration == gen else { return }
                self.transition(to: .error, partial: nil, final: nil)
                self.callbacks?.onActionStatus("ASR: \(error.localizedDescription)")
                // Auto-recover back to listening after a short pause so voice call never stalls
                try? await Task.sleep(nanoseconds: 2_200_000_000)
                if !Task.isCancelled, self.isStarted, !self.isMuted, self.sessionGeneration == gen, self.phase == .error {
                    self.transition(to: .listening, partial: nil, final: nil)
                    self.callbacks?.onActionStatus(self.strings.islandListening)
                }
            }
        }
    }

    private func dispatchRecognizedUtterance(_ text: String) {
        dispatchTask?.cancel()
        isExecuting = true
        vadBridge.setExecuting(true)
        transition(to: .executing, partial: nil, final: text, forceReport: true)
        callbacks?.onActionStatus(text)

        let gen = sessionGeneration
        let apiClient = client
        let defaultMode = config?.defaultMode

        dispatchTask = Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let res = try await apiClient.dispatchVoice(text: text, app: nil, mode: defaultMode)
                guard !Task.isCancelled, self.isStarted, self.sessionGeneration == gen else { return }
                self.isExecuting = false
                self.vadBridge.setExecuting(false)

                let totalMs = res.telemetry?.totalMs ?? 0
                let doneText: String
                if res.status == "ok" || res.status == "preview" {
                    doneText = self.strings.islandDone(ms: totalMs)
                } else if let note = res.reason ?? res.summary ?? res.error, !note.isEmpty {
                    doneText = note
                } else {
                    doneText = self.strings.islandDone(ms: totalMs)
                }
                self.callbacks?.onActionStatus(doneText)
                if !self.isMuted {
                    self.transition(to: .listening, partial: nil, final: text, forceReport: true)
                }
            } catch {
                guard !Task.isCancelled, self.isStarted, self.sessionGeneration == gen else { return }
                self.isExecuting = false
                self.vadBridge.setExecuting(false)
                self.transition(to: .error, partial: nil, final: text, forceReport: true)
                self.callbacks?.onActionStatus(error.localizedDescription)
                try? await Task.sleep(nanoseconds: 2_400_000_000)
                if !Task.isCancelled, self.isStarted, !self.isMuted, self.sessionGeneration == gen, self.phase == .error {
                    self.transition(to: .listening, partial: nil, final: text)
                    self.callbacks?.onActionStatus(self.strings.islandListening)
                }
            }
        }
    }

    private func transition(
        to nextPhase: LiveVoicePhase,
        partial: String?,
        final: String?,
        forceReport: Bool = false
    ) {
        let changed = phase != nextPhase
        phase = nextPhase
        if changed {
            callbacks?.onPhaseChanged(nextPhase)
        }
        reportStateToDaemon(
            open: nextPhase != .closed,
            phase: nextPhase,
            partial: partial,
            final: final,
            force: forceReport || changed
        )
    }

    private func reportStateToDaemon(
        open: Bool,
        phase: LiveVoicePhase,
        partial: String?,
        final: String?,
        force: Bool = false
    ) {
        let update = VoiceStateUpdate(
            open: open,
            phase: phase.rawValue,
            partialText: partial,
            finalText: final,
            presetLabel: presetLabel,
            bargeInCount: bargeInCount
        )
        if !force, let last = lastReportedState, last == update {
            return
        }
        lastReportedState = update
        let apiClient = client
        Task {
            await apiClient.postVoiceState(update)
        }
    }

    private static func isNoiseOnlyTranscript(_ text: String) -> Bool {
        let stripped = text.trimmingCharacters(in: CharacterSet.whitespacesAndNewlines.union(.punctuationCharacters))
        if stripped.isEmpty { return true }
        let lower = stripped.lowercased()
        // Common Whisper/ASR empty-breath hallucinations on very short clicks
        return lower == "you" || lower == "thank you" || lower == "thanks" || lower == "嗯" || lower == "啊"
    }
}
