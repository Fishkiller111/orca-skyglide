import Foundation
#if HAS_MACOS26_SPEECH_ANALYZER
import AVFoundation
import CoreMedia
import Speech

/// Non-MainActor audio tap bridge for feeding converted PCM buffers into SpeechAnalyzer's AsyncStream
/// safely under Swift 6 strict concurrency.
@available(macOS 26.0, *)
private final class SpeechAudioTapBridge: @unchecked Sendable {
    private let audioEngine = AVAudioEngine()
    private let lock = NSLock()
    private var continuation: AsyncStream<AnalyzerInput>.Continuation?
    private var converter: AVAudioConverter?
    private var targetFormat: AVAudioFormat?
    private var onAudioLevel: (@Sendable (Float) -> Void)?
    private var running = false

    func start(
        targetFormat: AVAudioFormat,
        continuation: AsyncStream<AnalyzerInput>.Continuation,
        onAudioLevel: (@Sendable (Float) -> Void)? = nil
    ) throws {
        lock.lock()
        self.continuation = continuation
        self.targetFormat = targetFormat
        self.onAudioLevel = onAudioLevel
        lock.unlock()

        let inputNode = audioEngine.inputNode
        let inputFormat = inputNode.outputFormat(forBus: 0)
        guard inputFormat.sampleRate > 0, inputFormat.channelCount > 0 else {
            throw NSError(
                domain: "SkyGlideAppleSpeech",
                code: -1,
                userInfo: [NSLocalizedDescriptionKey: "No active audio input device detected"]
            )
        }

        let conv = AVAudioConverter(from: inputFormat, to: targetFormat)
        lock.lock()
        self.converter = conv
        self.running = true
        lock.unlock()

        inputNode.removeTap(onBus: 0)
        inputNode.installTap(onBus: 0, bufferSize: 4096, format: inputFormat) { [weak self] buffer, _ in
            self?.handleTapBuffer(buffer)
        }

        audioEngine.prepare()
        try audioEngine.start()
    }

    private func handleTapBuffer(_ buffer: AVAudioPCMBuffer) {
        lock.lock()
        let active = running
        let cont = continuation
        let conv = converter
        let outFmt = targetFormat
        let levelCb = onAudioLevel
        lock.unlock()

        guard active, let cont else { return }

        if let levelCb, let floatData = buffer.floatChannelData, buffer.frameLength > 0 {
            let ptr = floatData[0]
            let count = Int(buffer.frameLength)
            var sumSq: Float = 0
            let strideStep = max(1, count / 256)
            var samplesCount = 0
            var idx = 0
            while idx < count {
                let s = ptr[idx]
                sumSq += s * s
                samplesCount += 1
                idx += strideStep
            }
            if samplesCount > 0 {
                levelCb(sqrt(sumSq / Float(samplesCount)))
            }
        }

        if let conv, let outFmt, buffer.format != outFmt {
            let ratio = outFmt.sampleRate / buffer.format.sampleRate
            let capacity = max(1024, AVAudioFrameCount(Double(buffer.frameLength) * ratio) + 64)
            guard let converted = AVAudioPCMBuffer(pcmFormat: outFmt, frameCapacity: capacity) else {
                return
            }
            var error: NSError?
            var provided = false
            conv.convert(to: converted, error: &error) { _, outStatus in
                if provided {
                    outStatus.pointee = .noDataNow
                    return nil
                }
                provided = true
                outStatus.pointee = .haveData
                return buffer
            }
            if error == nil, converted.frameLength > 0 {
                cont.yield(AnalyzerInput(buffer: converted))
            }
        } else {
            cont.yield(AnalyzerInput(buffer: buffer))
        }
    }

    func stop() {
        lock.lock()
        running = false
        let cont = continuation
        continuation = nil
        converter = nil
        onAudioLevel = nil
        lock.unlock()

        audioEngine.inputNode.removeTap(onBus: 0)
        if audioEngine.isRunning {
            audioEngine.stop()
        }
        cont?.finish()
    }
}
#endif

@MainActor
final class AppleSpeechEngine {
    private var isRecording = false
    private var accumulatedFinal = ""
    private var latestPartial = ""
    #if HAS_MACOS26_SPEECH_ANALYZER
    private var resultsTask: Task<Void, Never>?
    private var stopCallback: (@MainActor () async -> Void)?
    #endif

    var active: Bool { isRecording }

    func startRecording(
        localeIdentifier: String?,
        onPartial: @escaping @MainActor (String) -> Void,
        onStatus: @escaping @MainActor (String) -> Void,
        onError: @escaping @MainActor (String) -> Void,
        onAudioLevel: (@Sendable (Float) -> Void)? = nil
    ) {
        guard !isRecording else { return }
        accumulatedFinal = ""
        latestPartial = ""

        #if HAS_MACOS26_SPEECH_ANALYZER
        if #available(macOS 26.0, *) {
            isRecording = true
            Task { @MainActor [weak self] in
                guard let self else { return }
                await self.startModernSpeechAnalyzer(
                    localeIdentifier: localeIdentifier,
                    onPartial: onPartial,
                    onStatus: onStatus,
                    onError: onError,
                    onAudioLevel: onAudioLevel
                )
            }
        } else {
            onError("Apple SpeechAnalyzer requires macOS 26+. Switch to Qwen3-ASR / OpenAI-Compatible engine.")
        }
        #else
        onError("Apple SpeechAnalyzer requires building with the macOS 26+ SDK. Use Qwen3-ASR / Metal Whisper or Cloud Realtime.")
        #endif
    }

    func resetTranscriptBuffer() {
        accumulatedFinal = ""
        latestPartial = ""
    }

    func stopRecording() async -> String {
        guard isRecording else {
            return combinedTranscript()
        }
        isRecording = false
        #if HAS_MACOS26_SPEECH_ANALYZER
        if let stopFn = stopCallback {
            stopCallback = nil
            await stopFn()
        }
        resultsTask?.cancel()
        resultsTask = nil
        #endif
        return combinedTranscript()
    }

    private func combinedTranscript() -> String {
        let joined = [accumulatedFinal, latestPartial]
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
            .joined(separator: " ")
        return joined
    }

    #if HAS_MACOS26_SPEECH_ANALYZER
    @available(macOS 26.0, *)
    private func startModernSpeechAnalyzer(
        localeIdentifier: String?,
        onPartial: @escaping @MainActor (String) -> Void,
        onStatus: @escaping @MainActor (String) -> Void,
        onError: @escaping @MainActor (String) -> Void,
        onAudioLevel: (@Sendable (Float) -> Void)?
    ) async {
        // Request microphone permission ONLY when user explicitly presses Start Recording.
        let micGranted = await AVCaptureDevice.requestAccess(for: .audio)
        guard micGranted else {
            isRecording = false
            onError("Microphone permission denied. Grant access in System Settings -> Privacy & Security -> Microphone.")
            return
        }

        guard SpeechTranscriber.isAvailable else {
            isRecording = false
            onError("Apple on-device SpeechTranscriber is unavailable on this Mac. Switch to Qwen3-ASR / OpenAI-Compatible.")
            return
        }

        let desiredLocale: Locale
        if let localeIdentifier, !localeIdentifier.isEmpty, localeIdentifier != "auto" {
            desiredLocale = Locale(identifier: localeIdentifier)
        } else {
            desiredLocale = Locale.current
        }

        guard let supportedLocale = await SpeechTranscriber.supportedLocale(equivalentTo: desiredLocale) else {
            isRecording = false
            onError("Locale \(desiredLocale.identifier) is not supported by Apple SpeechTranscriber. Switch language or use Qwen3-ASR.")
            return
        }

        let transcriber = SpeechTranscriber(
            locale: supportedLocale,
            transcriptionOptions: [],
            reportingOptions: [.volatileResults, .fastResults],
            attributeOptions: []
        )

        let assetStatus = await AssetInventory.status(forModules: [transcriber])
        switch assetStatus {
        case .installed:
            break
        case .supported, .downloading:
            isRecording = false
            onError("On-device Apple Speech model for \(supportedLocale.identifier) is not installed yet. Download it in macOS Dictation/Speech settings or switch to Qwen3-ASR.")
            return
        case .unsupported:
            isRecording = false
            onError("On-device Apple Speech model is unsupported for \(supportedLocale.identifier). Switch to Qwen3-ASR / OpenAI-Compatible.")
            return
        @unknown default:
            break
        }

        guard let targetFormat = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [transcriber]) else {
            isRecording = false
            onError("Unable to negotiate compatible audio format for Apple SpeechAnalyzer.")
            return
        }

        let analyzer = SpeechAnalyzer(modules: [transcriber])
        let (inputStream, continuation) = AsyncStream<AnalyzerInput>.makeStream()
        let bridge = SpeechAudioTapBridge()

        do {
            try await analyzer.prepareToAnalyze(in: targetFormat)
            try bridge.start(targetFormat: targetFormat, continuation: continuation, onAudioLevel: onAudioLevel)
            try await analyzer.start(inputSequence: inputStream)
        } catch {
            bridge.stop()
            await analyzer.cancelAndFinishNow()
            isRecording = false
            onError("SpeechAnalyzer failed to start: \(error.localizedDescription)")
            return
        }

        onStatus("Listening (Apple Offline · \(supportedLocale.identifier))...")

        stopCallback = {
            bridge.stop()
            try? await analyzer.finalizeAndFinishThroughEndOfInput()
        }

        resultsTask = Task { [weak self] in
            do {
                for try await result in transcriber.results {
                    if Task.isCancelled { break }
                    let piece = String(result.text.characters)
                        .trimmingCharacters(in: .whitespacesAndNewlines)
                    let isFinal = result.isFinal
                    await MainActor.run {
                        guard let self else { return }
                        if isFinal {
                            if !piece.isEmpty {
                                if !self.accumulatedFinal.isEmpty {
                                    self.accumulatedFinal += " "
                                }
                                self.accumulatedFinal += piece
                            }
                            self.latestPartial = ""
                        } else {
                            self.latestPartial = piece
                        }
                        onPartial(self.combinedTranscript())
                    }
                }
            } catch {
                if !Task.isCancelled {
                    await MainActor.run {
                        onError("SpeechAnalyzer stream error: \(error.localizedDescription)")
                    }
                }
            }
        }
    }
    #endif
}
