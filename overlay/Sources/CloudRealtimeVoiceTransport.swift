#if canImport(AppKit)
import AppKit
#endif
import AVFoundation
import Foundation

/// Outgoing JSON messages sent from Swift Overlay to Rust `skyglide-daemon` `/voice/realtime/ws`.
enum RealtimeClientMessage: Sendable, Equatable {
    case audioChunk(pcm16Base64: String, sampleRate: Int)
    case textInput(text: String)
    case bargeIn
    case mute(muted: Bool)
    case close

    func encodeJSON() throws -> String {
        let obj: [String: Any]
        switch self {
        case .audioChunk(let pcm16Base64, let sampleRate):
            obj = [
                "type": "audio_chunk",
                "pcm16Base64": pcm16Base64,
                "sampleRate": sampleRate
            ]
        case .textInput(let text):
            obj = [
                "type": "text_input",
                "text": text
            ]
        case .bargeIn:
            obj = ["type": "barge_in"]
        case .mute(let muted):
            obj = [
                "type": "mute",
                "muted": muted
            ]
        case .close:
            obj = ["type": "close"]
        }
        let data = try JSONSerialization.data(withJSONObject: obj, options: [.sortedKeys])
        guard let str = String(data: data, encoding: .utf8) else {
            throw NSError(domain: "SkyGlideRealtime", code: -10, userInfo: [NSLocalizedDescriptionKey: "Failed encoding JSON string"])
        }
        return str
    }
}

/// Incoming JSON messages pushed by Rust `skyglide-daemon` `/voice/realtime/ws`.
enum RealtimeServerMessage: Sendable, Equatable {
    case sessionReady(
        provider: String,
        model: String,
        voice: String,
        sampleRateIn: Int,
        sampleRateOut: Int,
        audioOutput: Bool,
        continuousAudio: Bool = false
    )
    case phase(String)
    case userTranscript(text: String, isFinal: Bool)
    case assistantTranscript(text: String, isFinal: Bool)
    case audioDelta(pcm16Base64: String, sampleRate: Int)
    case audioClear
    case toolStatus(tool: String, summary: String, status: String)
    case agentVoiceSay(text: String, speak: Bool)
    case error(message: String, recoverable: Bool)

    static func decode(from text: String) -> RealtimeServerMessage? {
        guard let data = text.data(using: .utf8) else { return nil }
        return decode(from: data)
    }

    static func decode(from data: Data) -> RealtimeServerMessage? {
        guard let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let type = root["type"] as? String else {
            return nil
        }

        switch type {
        case "session_ready":
            let provider = root["provider"] as? String ?? "qwen-omni"
            let model = root["model"] as? String ?? ""
            let voice = root["voice"] as? String ?? ""
            let sampleRateIn = (root["sampleRateIn"] as? NSNumber)?.intValue ?? 16_000
            let sampleRateOut = (root["sampleRateOut"] as? NSNumber)?.intValue ?? 24_000
            let audioOutput = (root["audioOutput"] as? NSNumber)?.boolValue ?? true
            let continuousAudio = (root["continuousAudio"] as? NSNumber)?.boolValue ?? false
            return .sessionReady(
                provider: provider,
                model: model,
                voice: voice,
                sampleRateIn: sampleRateIn,
                sampleRateOut: sampleRateOut,
                audioOutput: audioOutput,
                continuousAudio: continuousAudio
            )

        case "phase":
            guard let phase = root["phase"] as? String else { return nil }
            return .phase(phase)

        case "user_transcript":
            let text = root["text"] as? String ?? ""
            let isFinal = (root["isFinal"] as? NSNumber)?.boolValue ?? false
            return .userTranscript(text: text, isFinal: isFinal)

        case "assistant_transcript":
            let text = root["text"] as? String ?? ""
            let isFinal = (root["isFinal"] as? NSNumber)?.boolValue ?? false
            return .assistantTranscript(text: text, isFinal: isFinal)

        case "audio_delta":
            guard let b64 = root["pcm16Base64"] as? String else { return nil }
            let rate = (root["sampleRate"] as? NSNumber)?.intValue ?? 24_000
            return .audioDelta(pcm16Base64: b64, sampleRate: rate)

        case "audio_clear":
            return .audioClear

        case "tool_status":
            let tool = root["tool"] as? String ?? ""
            let summary = root["summary"] as? String ?? ""
            let status = root["status"] as? String ?? "running"
            return .toolStatus(tool: tool, summary: summary, status: status)

        case "agent_voice_say":
            let text = root["text"] as? String ?? ""
            let speak = (root["speak"] as? NSNumber)?.boolValue ?? true
            return .agentVoiceSay(text: text, speak: speak)

        case "error":
            let message = root["message"] as? String ?? "Realtime error"
            let recoverable = (root["recoverable"] as? NSNumber)?.boolValue ?? false
            return .error(message: message, recoverable: recoverable)

        default:
            return nil
        }
    }
}

/// Deterministic PCM16 little-endian codec for 16kHz / 24kHz realtime voice audio.
enum RealtimePcmCodec {
    static func encodeFloat32ToPcm16Data(_ samples: [Float]) -> Data {
        var data = Data(capacity: samples.count * 2)
        for sample in samples {
            let clamped = max(-1.0, min(1.0, sample))
            let scaled: Int16
            if clamped <= -1.0 {
                scaled = Int16.min
            } else if clamped >= 1.0 {
                scaled = Int16.max
            } else {
                scaled = Int16((clamped * 32767.0).rounded())
            }
            var le = scaled.littleEndian
            withUnsafeBytes(of: &le) { bytes in
                data.append(contentsOf: bytes)
            }
        }
        return data
    }

    static func decodePcm16DataToFloat32(_ data: Data) -> (samples: [Float], rms: Float) {
        let count = data.count / 2
        guard count > 0 else { return ([], 0) }
        var out = [Float](repeating: 0, count: count)
        var sumSq: Double = 0
        data.withUnsafeBytes { raw in
            let ptr = raw.bindMemory(to: Int16.self)
            for i in 0..<count {
                let sample = Float(Int16(littleEndian: ptr[i])) / 32768.0
                out[i] = sample
                sumSq += Double(sample * sample)
            }
        }
        let rms = Float(sqrt(sumSq / Double(count)))
        return (out, rms)
    }

    static func decodePcm16Base64ToFloat32(_ base64: String) -> (samples: [Float], rms: Float)? {
        guard let data = Data(base64Encoded: base64), data.count >= 2 else {
            return nil
        }
        return decodePcm16DataToFloat32(data)
    }

    static func computePcm16Peak(_ data: Data) -> Int16 {
        let count = data.count / 2
        guard count > 0 else { return 0 }
        var peak: Int32 = 0
        data.withUnsafeBytes { raw in
            let ptr = raw.bindMemory(to: Int16.self)
            for i in 0..<count {
                let v = abs(Int32(Int16(littleEndian: ptr[i])))
                if v > peak { peak = v }
            }
        }
        return Int16(min(Int32(Int16.max), peak))
    }

    static func isAudibleOutput(rms: Float, peakPcm16: Int16) -> Bool {
        rms >= RealtimeAudioGateConfig.audibleOutputRmsThreshold
            || peakPcm16 >= RealtimeAudioGateConfig.audibleOutputPeakThreshold
    }

    static func makeAudioBuffer(fromFloat32 samples: [Float], sampleRate: Double) -> AVAudioPCMBuffer? {
        guard !samples.isEmpty, sampleRate >= 8_000, sampleRate <= 48_000 else {
            return nil
        }
        guard let format = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: sampleRate,
            channels: 1,
            interleaved: false
        ) else {
            return nil
        }
        let frameCount = AVAudioFrameCount(samples.count)
        guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frameCount) else {
            return nil
        }
        buffer.frameLength = frameCount
        guard let channelData = buffer.floatChannelData else {
            return nil
        }
        samples.withUnsafeBufferPointer { src in
            if let base = src.baseAddress {
                channelData[0].update(from: base, count: samples.count)
            }
        }
        return buffer
    }

    /// Extracts clean mono Float32 samples from any single- or multi-channel `AVAudioPCMBuffer`
    /// (including macOS VPIO 3-channel deinterleaved `DiscreteInOrder` buffers where CoreAudio's
    /// `AVAudioConverter` downmix silently produces all-zero silence!).
    static func extractMonoFloat32(from buffer: AVAudioPCMBuffer) -> [Float] {
        let frameCount = Int(buffer.frameLength)
        let channels = max(1, Int(buffer.format.channelCount))
        guard frameCount > 0 else { return [] }

        switch buffer.format.commonFormat {
        case .pcmFormatFloat32:
            if !buffer.format.isInterleaved, let ptrs = buffer.floatChannelData {
                var selectedChannel = 0
                if channels > 1 {
                    var ch0Peak: Float = 0
                    let ch0 = ptrs[0]
                    for i in 0..<frameCount {
                        let v = abs(ch0[i])
                        if v > ch0Peak { ch0Peak = v }
                    }
                    if ch0Peak <= 1e-7 {
                        var bestPeak = ch0Peak
                        for ch in 1..<channels {
                            var peak: Float = 0
                            let ptr = ptrs[ch]
                            for i in 0..<frameCount {
                                let v = abs(ptr[i])
                                if v > peak { peak = v }
                            }
                            if peak > bestPeak {
                                bestPeak = peak
                                selectedChannel = ch
                            }
                        }
                    }
                }
                return Array(UnsafeBufferPointer(start: ptrs[selectedChannel], count: frameCount))
            } else if buffer.format.isInterleaved {
                let abl = UnsafeMutableAudioBufferListPointer(buffer.mutableAudioBufferList)
                guard let mData = abl.first?.mData else { return [] }
                let floats = mData.bindMemory(to: Float.self, capacity: frameCount * channels)
                var out = [Float](repeating: 0, count: frameCount)
                for i in 0..<frameCount {
                    out[i] = floats[i * channels]
                }
                return out
            }

        case .pcmFormatInt16:
            if !buffer.format.isInterleaved, let ptrs = buffer.int16ChannelData {
                let ptr = ptrs[0]
                var out = [Float](repeating: 0, count: frameCount)
                for i in 0..<frameCount {
                    out[i] = Float(ptr[i]) / 32768.0
                }
                return out
            } else if buffer.format.isInterleaved {
                let abl = UnsafeMutableAudioBufferListPointer(buffer.mutableAudioBufferList)
                guard let mData = abl.first?.mData else { return [] }
                let ints = mData.bindMemory(to: Int16.self, capacity: frameCount * channels)
                var out = [Float](repeating: 0, count: frameCount)
                for i in 0..<frameCount {
                    out[i] = Float(ints[i * channels]) / 32768.0
                }
                return out
            }

        case .pcmFormatInt32:
            if !buffer.format.isInterleaved, let ptrs = buffer.int32ChannelData {
                let ptr = ptrs[0]
                var out = [Float](repeating: 0, count: frameCount)
                for i in 0..<frameCount {
                    out[i] = Float(ptr[i]) / 2_147_483_648.0
                }
                return out
            } else if buffer.format.isInterleaved {
                let abl = UnsafeMutableAudioBufferListPointer(buffer.mutableAudioBufferList)
                guard let mData = abl.first?.mData else { return [] }
                let ints = mData.bindMemory(to: Int32.self, capacity: frameCount * channels)
                var out = [Float](repeating: 0, count: frameCount)
                for i in 0..<frameCount {
                    out[i] = Float(ints[i * channels]) / 2_147_483_648.0
                }
                return out
            }

        default:
            break
        }
        return []
    }

    /// Deterministic linear-interpolation resampler used as a fallback if `AVAudioConverter`
    /// fails or outputs all-zero frames for non-zero mono audio.
    static func linearResample(_ samples: [Float], fromRate: Double, toRate: Double) -> [Float] {
        guard !samples.isEmpty, fromRate > 0, toRate > 0 else { return [] }
        if abs(fromRate - toRate) < 1.0 {
            return samples
        }
        let ratio = toRate / fromRate
        let outCount = max(1, Int((Double(samples.count) * ratio).rounded()))
        let step = fromRate / toRate
        let maxIdx = samples.count - 1
        var out = [Float](repeating: 0, count: outCount)
        for i in 0..<outCount {
            let srcPos = Double(i) * step
            let idx0 = min(maxIdx, Int(srcPos))
            let idx1 = min(maxIdx, idx0 + 1)
            let frac = Float(srcPos - Double(idx0))
            out[i] = samples[idx0] * (1.0 - frac) + samples[idx1] * frac
        }
        return out
    }

    static func computeRmsAndPeak(_ samples: [Float]) -> (rms: Float, peak: Float) {
        guard !samples.isEmpty else { return (0, 0) }
        var sumSq: Double = 0
        var peak: Float = 0
        for s in samples {
            let a = abs(s)
            if a > peak { peak = a }
            sumSq += Double(s * s)
        }
        return (Float(sqrt(sumSq / Double(samples.count))), peak)
    }
}

/// Converts arbitrary macOS `AVAudioInputNode` tap buffers (including 3-channel deinterleaved VPIO
/// `kAudioChannelLayoutTag_DiscreteInOrder` buffers) into clean mono Float32 samples at a target
/// sample rate (16kHz / 24kHz) without ever letting CoreAudio channel-layout downmix silence audio.
final class RealtimeMonoResampler: @unchecked Sendable {
    let inputSampleRate: Double
    let targetSampleRate: Double
    private let monoInputFormat: AVAudioFormat
    private let targetFormat: AVAudioFormat
    private let converter: AVAudioConverter?
    private var loggedFallbackOnce: Bool = false

    init?(inputSampleRate: Double, targetSampleRate: Double) {
        guard inputSampleRate > 0, targetSampleRate >= 8_000, targetSampleRate <= 48_000 else {
            return nil
        }
        guard let monoIn = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: inputSampleRate,
            channels: 1,
            interleaved: false
        ),
        let monoOut = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: targetSampleRate,
            channels: 1,
            interleaved: false
        ) else {
            return nil
        }
        self.inputSampleRate = inputSampleRate
        self.targetSampleRate = targetSampleRate
        self.monoInputFormat = monoIn
        self.targetFormat = monoOut
        self.converter = (abs(inputSampleRate - targetSampleRate) >= 1.0)
            ? AVAudioConverter(from: monoIn, to: monoOut)
            : nil
    }

    func convertToMonoFloat32(_ buffer: AVAudioPCMBuffer) -> [Float] {
        let monoSamples = RealtimePcmCodec.extractMonoFloat32(from: buffer)
        guard !monoSamples.isEmpty else { return [] }

        let srcRate = buffer.format.sampleRate > 0 ? buffer.format.sampleRate : inputSampleRate
        if abs(srcRate - targetSampleRate) < 1.0 {
            return monoSamples
        }

        let (_, inPeak) = RealtimePcmCodec.computeRmsAndPeak(monoSamples)

        if abs(srcRate - inputSampleRate) < 1.0,
           let converter,
           let monoBuf = RealtimePcmCodec.makeAudioBuffer(fromFloat32: monoSamples, sampleRate: inputSampleRate) {
            let ratio = targetSampleRate / inputSampleRate
            let capacity = max(512, AVAudioFrameCount(Double(monoBuf.frameLength) * ratio) + 64)
            if let outBuf = AVAudioPCMBuffer(pcmFormat: targetFormat, frameCapacity: capacity) {
                var error: NSError?
                var provided = false
                converter.convert(to: outBuf, error: &error) { _, outStatus in
                    if provided {
                        outStatus.pointee = .noDataNow
                        return nil
                    }
                    provided = true
                    outStatus.pointee = .haveData
                    return monoBuf
                }
                if error == nil, outBuf.frameLength > 0, let ptr = outBuf.floatChannelData {
                    let converted = Array(UnsafeBufferPointer(start: ptr[0], count: Int(outBuf.frameLength)))
                    let (_, outPeak) = RealtimePcmCodec.computeRmsAndPeak(converted)
                    // Safety net: if AVAudioConverter outputs pure zeros for non-zero input, fall back!
                    if inPeak <= 1e-6 || outPeak > 0 {
                        return converted
                    }
                    if !loggedFallbackOnce {
                        loggedFallbackOnce = true
                        fputs("[skyglide-overlay] AVAudioConverter output was all-zero for non-zero input (inPeak=\(inPeak)); falling back to linear resampler\n", stderr)
                        fflush(stderr)
                    }
                } else if !loggedFallbackOnce {
                    loggedFallbackOnce = true
                    fputs("[skyglide-overlay] AVAudioConverter failed (err=\(error?.localizedDescription ?? "none"), outFrames=\(outBuf.frameLength)); falling back to linear resampler\n", stderr)
                    fflush(stderr)
                }
            }
        }

        return RealtimePcmCodec.linearResample(monoSamples, fromRate: srcRate, toRate: targetSampleRate)
    }
}

enum MicPermissionResult: Sendable, Equatable {
    case authorized
    case denied
    case restricted
}

@MainActor
enum MicrophonePermissionHelper {
    static func statusName(_ status: AVAuthorizationStatus) -> String {
        switch status {
        case .notDetermined: return "notDetermined"
        case .restricted: return "restricted"
        case .denied: return "denied"
        case .authorized: return "authorized"
        @unknown default: return "unknown(\(status.rawValue))"
        }
    }

    static func ensureAccess(logPrefix: String) async -> MicPermissionResult {
        let initial = AVCaptureDevice.authorizationStatus(for: .audio)
        let bundleId = Bundle.main.bundleIdentifier ?? "none"
        fputs("[\(logPrefix)] mic auth=\(statusName(initial)) bundleId=\(bundleId)\n", stderr)
        fflush(stderr)

        switch initial {
        case .authorized:
            return .authorized
        case .denied:
            return .denied
        case .restricted:
            return .restricted
        case .notDetermined:
            #if canImport(AppKit)
            // Bring accessory app forward momentarily so macOS actually presents the microphone prompt.
            NSApp?.activate(ignoringOtherApps: true)
            #endif
            fputs("[\(logPrefix)] mic auth=notDetermined -> calling AVCaptureDevice.requestAccess(for: .audio)\n", stderr)
            fflush(stderr)
            let granted = await AVCaptureDevice.requestAccess(for: .audio)
            let after = AVCaptureDevice.authorizationStatus(for: .audio)
            fputs("[\(logPrefix)] mic requestAccess granted=\(granted) authAfter=\(statusName(after))\n", stderr)
            fflush(stderr)
            if granted || after == .authorized {
                return .authorized
            }
            return after == .restricted ? .restricted : .denied
        @unknown default:
            return .denied
        }
    }
}

/// Thread-safe PCM16 streaming audio playback queue backed by `AVAudioEngine` + `AVAudioPlayerNode`.
/// Uses `.dataPlayedBack` completion callbacks + a 32 ms chunked RMS envelope timeline synchronized to
/// `playerNode.playerTime(forNodeTime:)` so `RealtimeAudioGate` tracks real-time speaker loudness,
/// supports instant `< 20 ms` flush on `audio_clear` / voice barge-in, and tears down hardware
/// completely on `stop()` for strict 0.0% idle CPU.
final class RealtimeAudioPlaybackQueue: @unchecked Sendable {
    private struct PlaybackEnvelopeSegment {
        let id: UInt64
        let startSample: Int64
        let sampleCount: Int64
        let sampleRate: Double
        let sliceSamples: Int
        let sliceRms: [Float]
        let overallRms: Float
        var estimatedStartUptime: TimeInterval
        var estimatedEndUptime: TimeInterval
    }

    private let lock = NSLock()
    private var engine: AVAudioEngine?
    private var playerNode: AVAudioPlayerNode?
    private var currentSampleRate: Double = 0

    private var _activePlaybackBuffers: Int = 0
    private var _generation: UInt64 = 0
    private var _clearCount: Int = 0
    private var _totalScheduled: Int = 0
    private var _lastActivityTime: TimeInterval = 0
    private var _playbackEndedAt: TimeInterval? = nil
    private var _lastAudibleOutputAt: TimeInterval? = nil
    private var _isAudibleSpeechActive: Bool = false
    private var _recentVisualLevel: Float = 0

    // Real-time 32 ms playback RMS envelope timeline
    private var _envelopeSegments: [PlaybackEnvelopeSegment] = []
    private var _nextSegmentId: UInt64 = 1
    private var _timelineCursorSample: Int64 = 0
    private var _lastEmittedPlaybackRms: Float = 0.0

    private var _onBufferScheduled: (@Sendable (Float, Bool) -> Void)?
    private var _onBufferPlayedBack: (@Sendable () -> Void)?
    private var _onPlaybackDrained: (@Sendable () -> Void)?
    private var _onPlaybackCleared: (@Sendable () -> Void)?

    let echoReverbTailSeconds: TimeInterval
    let audibleHoldSeconds: TimeInterval

    init(
        echoReverbTailSeconds: TimeInterval = 0.160,
        audibleHoldSeconds: TimeInterval = RealtimeAudioGateConfig.audibleOutputHoldSeconds
    ) {
        self.echoReverbTailSeconds = max(0, echoReverbTailSeconds)
        self.audibleHoldSeconds = max(0, audibleHoldSeconds)
    }

    func setCallbacks(
        onBufferScheduled: (@Sendable (Float, Bool) -> Void)? = nil,
        onBufferPlayedBack: (@Sendable () -> Void)? = nil,
        onPlaybackDrained: (@Sendable () -> Void)? = nil,
        onPlaybackCleared: (@Sendable () -> Void)? = nil
    ) {
        lock.lock()
        _onBufferScheduled = onBufferScheduled
        _onBufferPlayedBack = onBufferPlayedBack
        _onPlaybackDrained = onPlaybackDrained
        _onPlaybackCleared = onPlaybackCleared
        lock.unlock()
    }

    var isAudibleServerSpeech: Bool {
        lock.lock()
        defer { lock.unlock() }
        return isAudibleServerSpeechLocked(at: ProcessInfo.processInfo.systemUptime)
    }

    func isAudibleServerSpeech(at now: TimeInterval) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return isAudibleServerSpeechLocked(at: now)
    }

    private func isAudibleServerSpeechLocked(at now: TimeInterval) -> Bool {
        guard _isAudibleSpeechActive, let lastAudible = _lastAudibleOutputAt else {
            return false
        }
        if _activePlaybackBuffers > 0 {
            return true
        }
        return (now - lastAudible) < audibleHoldSeconds
    }

    var activePlaybackBuffers: Int {
        lock.lock()
        defer { lock.unlock() }
        return _activePlaybackBuffers
    }

    var pendingBufferCount: Int { activePlaybackBuffers }

    var hasActiveHardwareBuffers: Bool {
        lock.lock()
        defer { lock.unlock() }
        return _activePlaybackBuffers > 0
    }

    var isActivelyPlaying: Bool {
        lock.lock()
        defer { lock.unlock() }
        if _activePlaybackBuffers > 0 { return true }
        if let endedAt = _playbackEndedAt {
            return (ProcessInfo.processInfo.systemUptime - endedAt) < echoReverbTailSeconds
        }
        return false
    }

    /// Real-time 32 ms speaker playback RMS synchronized to `playerNode.playerTime(forNodeTime:)`
    /// (with monotonic wall-clock fallback for headless/pre-render states). Includes a 1-slice (~32 ms)
    /// causal lookback peak to cover DAC-to-speaker-to-mic acoustic propagation latency cleanly.
    func currentPlaybackRms(at now: TimeInterval = ProcessInfo.processInfo.systemUptime) -> Float {
        lock.lock()
        defer { lock.unlock() }
        return currentPlaybackRmsLocked(at: now)
    }

    /// Playback-derived visual level for the Island orb so AI speech glows cleanly without mic echo.
    var currentPlaybackVisualLevel: Float {
        lock.lock()
        defer { lock.unlock() }
        let now = ProcessInfo.processInfo.systemUptime
        if _activePlaybackBuffers > 0 {
            let liveRms = currentPlaybackRmsLocked(at: now)
            if liveRms > 0.002 {
                let liveVisual = min(1.0, max(0.0, (liveRms - 0.004) / 0.16))
                return max(0.18, liveVisual)
            }
            return max(0.18, _recentVisualLevel * 0.45)
        }
        if let endedAt = _playbackEndedAt, echoReverbTailSeconds > 0 {
            let elapsed = now - endedAt
            if elapsed >= 0 && elapsed < echoReverbTailSeconds {
                let fade = Float(1.0 - (elapsed / echoReverbTailSeconds))
                return max(0.0, _recentVisualLevel * fade * 0.5)
            }
        }
        return 0.0
    }

    var generation: UInt64 {
        lock.lock()
        defer { lock.unlock() }
        return _generation
    }

    var clearCount: Int {
        lock.lock()
        defer { lock.unlock() }
        return _clearCount
    }

    var totalScheduledBuffers: Int {
        lock.lock()
        defer { lock.unlock() }
        return _totalScheduled
    }

    /// Decodes base64 PCM16 audio and schedules it for seamless sequential playback.
    /// Continuous all-zero / sub-threshold silent frames (such as `gpt-live-1.1` idle frames)
    /// are dropped before waking `AVAudioPlayerNode` or activating speaker echo gating unless
    /// arriving inside the short `220 ms` inter-syllable hold window of active audible AI speech.
    /// Returns normalized visual level (0.0...1.0) ONLY for audible speech frames so the Liquid
    /// Glass orb pulses cleanly without phantom `.speaking` flips.
    @discardableResult
    func enqueue(
        pcm16Base64: String,
        sampleRate: Int,
        renderHardware: Bool = true,
        at now: TimeInterval = ProcessInfo.processInfo.systemUptime
    ) -> Float? {
        guard let rawData = Data(base64Encoded: pcm16Base64), rawData.count >= 2 else {
            return nil
        }
        let decoded = RealtimePcmCodec.decodePcm16DataToFloat32(rawData)
        guard !decoded.samples.isEmpty else {
            return nil
        }
        let peakPcm16 = RealtimePcmCodec.computePcm16Peak(rawData)
        let chunkIsAudible = RealtimePcmCodec.isAudibleOutput(rms: decoded.rms, peakPcm16: peakPcm16)

        lock.lock()
        if !chunkIsAudible {
            let withinHoldWindow = _isAudibleSpeechActive
                && _activePlaybackBuffers > 0
                && (_lastAudibleOutputAt.map { (now - $0) < audibleHoldSeconds } ?? false)
            if !withinHoldWindow {
                if _activePlaybackBuffers == 0 {
                    _isAudibleSpeechActive = false
                    _lastAudibleOutputAt = nil
                }
                lock.unlock()
                return nil
            }
        }
        lock.unlock()

        let rate = Double(max(8_000, min(48_000, sampleRate)))
        guard let buffer = RealtimePcmCodec.makeAudioBuffer(fromFloat32: decoded.samples, sampleRate: rate) else {
            return nil
        }

        let sliceSamples = max(128, Int((rate * 0.032).rounded()))
        let sliceRms = Self.computeChunkedRms(decoded.samples, sliceSize: sliceSamples)
        let initialSliceRms = sliceRms.first ?? decoded.rms
        let duration = Double(decoded.samples.count) / rate
        let visualLevel = min(1.0, max(0.0, (decoded.rms - 0.004) / 0.16))

        lock.lock()
        let gen = _generation
        let segId = _nextSegmentId
        _nextSegmentId &+= 1
        _activePlaybackBuffers += 1
        _playbackEndedAt = nil
        _totalScheduled += 1
        _lastActivityTime = now
        if chunkIsAudible {
            _lastAudibleOutputAt = now
            _isAudibleSpeechActive = true
            _recentVisualLevel = max(0.22, visualLevel)
        }
        let scheduledCb = _onBufferScheduled

        if !renderHardware {
            let estStart = _envelopeSegments.last.map { max(now, $0.estimatedEndUptime) } ?? now
            let seg = PlaybackEnvelopeSegment(
                id: segId,
                startSample: _timelineCursorSample,
                sampleCount: Int64(decoded.samples.count),
                sampleRate: rate,
                sliceSamples: sliceSamples,
                sliceRms: sliceRms,
                overallRms: decoded.rms,
                estimatedStartUptime: estStart,
                estimatedEndUptime: estStart + duration
            )
            _timelineCursorSample += Int64(decoded.samples.count)
            _envelopeSegments.append(seg)
            lock.unlock()
            scheduledCb?(initialSliceRms, chunkIsAudible)
            return chunkIsAudible ? visualLevel : nil
        }

        let player: AVAudioPlayerNode
        do {
            player = try ensurePlaybackHardwareLocked(sampleRate: rate)
        } catch {
            _activePlaybackBuffers = max(0, _activePlaybackBuffers - 1)
            lock.unlock()
            fputs("[skyglide-overlay] realtime playback hardware error: \(error.localizedDescription)\n", stderr)
            fflush(stderr)
            return chunkIsAudible ? visualLevel : nil
        }

        // Anchor segment start sample to playerNode's live render clock when starting a fresh burst.
        if _envelopeSegments.isEmpty {
            if player.isPlaying,
               let nodeTime = player.lastRenderTime,
               let playerTime = player.playerTime(forNodeTime: nodeTime),
               playerTime.isSampleTimeValid {
                _timelineCursorSample = max(_timelineCursorSample, max(0, playerTime.sampleTime))
            }
        }
        let estStart = _envelopeSegments.last.map { max(now, $0.estimatedEndUptime) } ?? now
        let seg = PlaybackEnvelopeSegment(
            id: segId,
            startSample: _timelineCursorSample,
            sampleCount: Int64(decoded.samples.count),
            sampleRate: rate,
            sliceSamples: sliceSamples,
            sliceRms: sliceRms,
            overallRms: decoded.rms,
            estimatedStartUptime: estStart,
            estimatedEndUptime: estStart + duration
        )
        _timelineCursorSample += Int64(decoded.samples.count)
        _envelopeSegments.append(seg)
        lock.unlock()

        // Prime the speaker echo envelope BEFORE starting hardware playback so zero echo leaks through.
        scheduledCb?(initialSliceRms, chunkIsAudible)

        player.scheduleBuffer(buffer, completionCallbackType: .dataPlayedBack) { [weak self] _ in
            self?.handleBufferPlayedBack(generation: gen, segmentId: segId)
        }
        if !player.isPlaying {
            player.play()
        }
        return chunkIsAudible ? visualLevel : nil
    }

    private func handleBufferPlayedBack(generation gen: UInt64, segmentId: UInt64) {
        let now = ProcessInfo.processInfo.systemUptime
        lock.lock()
        guard _generation == gen else {
            lock.unlock()
            return
        }
        _activePlaybackBuffers = max(0, _activePlaybackBuffers - 1)
        _lastActivityTime = now
        _envelopeSegments.removeAll { $0.id <= segmentId }
        // Re-anchor remaining segments' wall-clock fallback to actual hardware completion time if drifted.
        if !_envelopeSegments.isEmpty {
            let drift = abs(_envelopeSegments[0].estimatedStartUptime - now)
            if drift > 0.040 {
                var cursor = now
                for idx in _envelopeSegments.indices {
                    let dur = Double(_envelopeSegments[idx].sampleCount) / _envelopeSegments[idx].sampleRate
                    _envelopeSegments[idx].estimatedStartUptime = cursor
                    _envelopeSegments[idx].estimatedEndUptime = cursor + dur
                    cursor += dur
                }
            }
        }
        let drained = _activePlaybackBuffers == 0
        if drained {
            _playbackEndedAt = now
            _isAudibleSpeechActive = false
            _lastAudibleOutputAt = nil
            _envelopeSegments.removeAll(keepingCapacity: true)
            _lastEmittedPlaybackRms = 0.0
        }
        let playedBackCb = _onBufferPlayedBack
        let drainedCb = drained ? _onPlaybackDrained : nil
        lock.unlock()

        playedBackCb?()
        drainedCb?()
    }

    /// Immediately flushes all queued audio buffers (< 20 ms cutoff) for server-side or voice barge-in.
    func clear() {
        lock.lock()
        _generation &+= 1
        _activePlaybackBuffers = 0
        _playbackEndedAt = nil
        _isAudibleSpeechActive = false
        _lastAudibleOutputAt = nil
        _recentVisualLevel = 0
        _clearCount += 1
        _lastActivityTime = 0
        _envelopeSegments.removeAll(keepingCapacity: true)
        _timelineCursorSample = 0
        _lastEmittedPlaybackRms = 0.0
        let player = playerNode
        let clearedCb = _onPlaybackCleared
        lock.unlock()

        if let player {
            player.stop()
            player.reset()
        }
        clearedCb?()
    }

    /// Stops and tears down playback hardware completely (0.0% idle CPU).
    func stop() {
        lock.lock()
        _generation &+= 1
        _activePlaybackBuffers = 0
        _playbackEndedAt = nil
        _isAudibleSpeechActive = false
        _lastAudibleOutputAt = nil
        _recentVisualLevel = 0
        _lastActivityTime = 0
        _envelopeSegments.removeAll(keepingCapacity: true)
        _timelineCursorSample = 0
        _lastEmittedPlaybackRms = 0.0
        let player = playerNode
        let eng = engine
        let clearedCb = _onPlaybackCleared
        playerNode = nil
        engine = nil
        currentSampleRate = 0
        lock.unlock()

        if let player {
            player.stop()
            player.reset()
        }
        if let eng {
            if eng.isRunning {
                eng.stop()
            }
            eng.reset()
        }
        clearedCb?()
    }

    private func currentPlaybackRmsLocked(at now: TimeInterval) -> Float {
        guard _activePlaybackBuffers > 0, !_envelopeSegments.isEmpty else {
            _lastEmittedPlaybackRms = 0.0
            return 0.0
        }

        // 1. Hardware-exact sample position via playerNode.playerTime(forNodeTime:)
        if let player = playerNode,
           player.isPlaying,
           let nodeTime = player.lastRenderTime,
           let playerTime = player.playerTime(forNodeTime: nodeTime),
           playerTime.isSampleTimeValid {
            let playedSample = max(0, playerTime.sampleTime)
            if let seg = _envelopeSegments.first(where: {
                playedSample >= $0.startSample && playedSample < ($0.startSample + $0.sampleCount)
            }), !seg.sliceRms.isEmpty {
                let localSample = Int(playedSample - seg.startSample)
                let idx = min(seg.sliceRms.count - 1, max(0, localSample / max(1, seg.sliceSamples)))
                let current = seg.sliceRms[idx]
                let prev = idx > 0 ? seg.sliceRms[idx - 1] : _lastEmittedPlaybackRms
                let out = max(current, prev)
                _lastEmittedPlaybackRms = current
                return out
            }
        }

        // 2. Monotonic wall-clock timeline fallback (pre-render & unit tests with renderHardware=false)
        let activeSeg = _envelopeSegments.first(where: { now < $0.estimatedEndUptime }) ?? _envelopeSegments.last!
        guard !activeSeg.sliceRms.isEmpty else {
            return activeSeg.overallRms
        }
        let elapsed = max(0.0, now - activeSeg.estimatedStartUptime)
        let sliceDurationSec = Double(activeSeg.sliceSamples) / max(1.0, activeSeg.sampleRate)
        let idx = min(activeSeg.sliceRms.count - 1, max(0, Int(elapsed / max(0.005, sliceDurationSec))))
        let current = activeSeg.sliceRms[idx]
        let prev = idx > 0 ? activeSeg.sliceRms[idx - 1] : _lastEmittedPlaybackRms
        let out = max(current, prev)
        _lastEmittedPlaybackRms = current
        return out
    }

    private static func computeChunkedRms(_ samples: [Float], sliceSize: Int) -> [Float] {
        guard !samples.isEmpty else { return [] }
        let step = max(64, sliceSize)
        var result: [Float] = []
        result.reserveCapacity((samples.count + step - 1) / step)
        var start = 0
        while start < samples.count {
            let end = min(samples.count, start + step)
            var sumSq: Double = 0
            for i in start..<end {
                let v = Double(samples[i])
                sumSq += v * v
            }
            let count = end - start
            result.append(count > 0 ? Float(sqrt(sumSq / Double(count))) : 0.0)
            start = end
        }
        return result
    }

    private func ensurePlaybackHardwareLocked(sampleRate: Double) throws -> AVAudioPlayerNode {
        if let eng = engine, let player = playerNode, abs(currentSampleRate - sampleRate) < 1.0 {
            if !eng.isRunning {
                eng.prepare()
                try eng.start()
            }
            return player
        }

        if let oldPlayer = playerNode {
            oldPlayer.stop()
            oldPlayer.reset()
        }
        if let oldEng = engine {
            if oldEng.isRunning { oldEng.stop() }
            oldEng.reset()
        }

        let eng = AVAudioEngine()
        let player = AVAudioPlayerNode()
        eng.attach(player)

        guard let format = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: sampleRate,
            channels: 1,
            interleaved: false
        ) else {
            throw NSError(domain: "SkyGlideRealtime", code: -20, userInfo: [NSLocalizedDescriptionKey: "Invalid playback format"])
        }

        eng.connect(player, to: eng.mainMixerNode, format: format)
        eng.prepare()
        try eng.start()

        self.engine = eng
        self.playerNode = player
        self.currentSampleRate = sampleRate
        self._timelineCursorSample = 0
        return player
    }
}

/// Captures microphone audio, downmixes/resamples arbitrary N-channel hardware formats
/// to 16kHz/24kHz mono Float32, and routes every frame through `RealtimeAudioGate`
/// (100 Hz HPF -> Adaptive Noise Gate -> Playback-Synchronized Speaker Echo Gate) before
/// encoding PCM16 frames for `/voice/realtime/ws`.
private final class RealtimeMicCaptureBridge: @unchecked Sendable {
    private let stateLock = NSLock()
    private let processingQueue = DispatchQueue(label: "ai.orca.skyglide.realtime.mic", qos: .userInteractive)

    private var audioEngine: AVAudioEngine?
    private var resampler: RealtimeMonoResampler?
    private var audioGate: RealtimeAudioGate?
    private var outputDeviceInfo: AudioOutputDeviceInfo = AudioOutputDeviceInfo(
        name: "Default Speaker",
        transportType: "unknown",
        isHeadset: false
    )
    private var running = false
    private var voiceProcessingEnabled = false
    private var attemptGeneration: UInt64 = 0
    private var watchdogWorkItem: DispatchWorkItem?

    private var targetSampleRate: Double = 24_000
    private var chunkSampleTarget: Int = 1536
    private var tapCallbackCount: UInt64 = 0
    private var nonZeroSampleCount: UInt64 = 0
    private var framesSentCount: UInt64 = 0
    private var nonZeroFramesCount: UInt64 = 0

    // Accessed strictly on processingQueue
    private var queueAttemptGen: UInt64 = 0
    private var sampleAccumulator: [Float] = []
    private var lastLevelEmitTime: TimeInterval = 0

    private var playbackRmsProvider: (@Sendable () -> Float)?
    private var playbackVisualLevel: (@Sendable () -> Float)?
    private var onVoiceBargeIn: (@Sendable (Data, Float, Float, Float) -> Void)?
    private var onPcmChunk: (@Sendable (Data) -> Void)?
    private var onAudioLevel: (@Sendable (Float) -> Void)?
    private var onCaptureError: (@Sendable (String) -> Void)?

    func onPlaybackBufferScheduled(initialRms: Float? = nil, isAudible: Bool? = nil) {
        stateLock.lock()
        let gate = audioGate
        stateLock.unlock()
        gate?.onPlaybackBufferScheduled(initialRms: initialRms, isAudible: isAudible)
    }

    func onPlaybackBufferCompleted() {
        stateLock.lock()
        let gate = audioGate
        stateLock.unlock()
        gate?.onPlaybackBufferCompleted()
    }

    func clearEchoGate(resetSpeechGate: Bool = false) {
        stateLock.lock()
        let gate = audioGate
        stateLock.unlock()
        gate?.clearPlaybackEchoGuard(resetSpeechGate: resetSpeechGate)
        if resetSpeechGate || !(gate?.isGateOpen ?? false) {
            processingQueue.async { [weak self] in
                self?.sampleAccumulator.removeAll(keepingCapacity: true)
            }
        }
    }

    func telemetrySummary() -> (echoGuard: Bool, doubleTalkBargeIn: Bool, outputDevice: String, noiseFloor: Float, echoGain: Float) {
        stateLock.lock()
        let gate = audioGate
        let dev = outputDeviceInfo
        stateLock.unlock()
        return (
            echoGuard: gate?.speakerEchoGuard ?? dev.recommendedEchoGuard,
            doubleTalkBargeIn: gate?.config.doubleTalkBargeInEnabled ?? true,
            outputDevice: dev.name,
            noiseFloor: gate?.noiseFloorRms ?? 0.004,
            echoGain: gate?.echoGain ?? 0.55
        )
    }

    func start(
        sampleRate: Int,
        continuousStream: Bool = false,
        enableEchoCancellation: Bool,
        playbackRmsProvider: @escaping @Sendable () -> Float,
        playbackVisualLevel: @escaping @Sendable () -> Float,
        onVoiceBargeIn: @escaping @Sendable (Data, Float, Float, Float) -> Void,
        onPcmChunk: @escaping @Sendable (Data) -> Void,
        onAudioLevel: @escaping @Sendable (Float) -> Void,
        onCaptureError: @escaping @Sendable (String) -> Void
    ) throws {
        let rate = Double(max(8_000, min(48_000, sampleRate)))
        let chunkFrames = max(512, Int((rate * 0.064).rounded()))

        teardownEngineOnly()

        let detectedOutput = AudioOutputDeviceDetector.detectDefaultOutput()
        var gateConfig = RealtimeAudioGateConfig()
        gateConfig.sampleRate = Int(rate)
        gateConfig.speakerEchoGuard = detectedOutput.recommendedEchoGuard
        gateConfig.doubleTalkBargeInEnabled = true
        gateConfig.throttleIdleSilence = true
        gateConfig.continuousStream = continuousStream
        let gate = RealtimeAudioGate(config: gateConfig)

        stateLock.lock()
        self.targetSampleRate = rate
        self.chunkSampleTarget = chunkFrames
        self.outputDeviceInfo = detectedOutput
        self.audioGate = gate
        self.playbackRmsProvider = playbackRmsProvider
        self.playbackVisualLevel = playbackVisualLevel
        self.onVoiceBargeIn = onVoiceBargeIn
        self.onPcmChunk = onPcmChunk
        self.onAudioLevel = onAudioLevel
        self.onCaptureError = onCaptureError
        self.running = true
        stateLock.unlock()

        fputs(
            "[skyglide-overlay] echoGuard=\(gate.speakerEchoGuard) doubleTalkBargeIn=\(gate.config.doubleTalkBargeInEnabled) continuousStream=\(gate.config.continuousStream) echoTailMs=\(Int((gate.config.echoReverbTailSeconds * 1000.0).rounded())) echoGainPrior=\(String(format: "%.2f", gate.echoGain)) outputDevice=\"\(detectedOutput.name)\" transport=\(detectedOutput.transportType) noiseFloor=\(String(format: "%.4f", gate.noiseFloorRms)) sr=\(Int(rate))Hz\n",
            stderr
        )
        fflush(stderr)

        if enableEchoCancellation {
            do {
                try startCaptureAttempt(rate: rate, useVoiceProcessing: true)
                return
            } catch {
                fputs("[skyglide-overlay] realtime mic VPIO start failed (\(error.localizedDescription)); retrying without VPIO\n", stderr)
                fflush(stderr)
            }
        }

        do {
            try startCaptureAttempt(rate: rate, useVoiceProcessing: false)
        } catch {
            stop()
            throw error
        }
    }

    private func startCaptureAttempt(rate: Double, useVoiceProcessing: Bool) throws {
        teardownEngineOnly()

        let engine = AVAudioEngine()
        let inputNode = engine.inputNode

        var vpEnabled = false
        if useVoiceProcessing {
            try inputNode.setVoiceProcessingEnabled(true)
            vpEnabled = true
        }

        // Inspect inputNode outputFormat AFTER enabling VPIO so 3-ch 48kHz VPIO format matches the tap.
        let inputFormat = inputNode.outputFormat(forBus: 0)
        guard inputFormat.sampleRate > 0, inputFormat.channelCount > 0 else {
            if vpEnabled {
                try? inputNode.setVoiceProcessingEnabled(false)
            }
            throw NSError(
                domain: "SkyGlideRealtime",
                code: -1,
                userInfo: [NSLocalizedDescriptionKey: "No active audio input device detected"]
            )
        }

        guard let monoResampler = RealtimeMonoResampler(
            inputSampleRate: inputFormat.sampleRate,
            targetSampleRate: rate
        ) else {
            if vpEnabled {
                try? inputNode.setVoiceProcessingEnabled(false)
            }
            throw NSError(
                domain: "SkyGlideRealtime",
                code: -2,
                userInfo: [NSLocalizedDescriptionKey: "Unable to create mono resampler for realtime capture"]
            )
        }

        let layoutTag = inputFormat.channelLayout?.layoutTag ?? 0
        fputs(
            "[skyglide-overlay] realtime mic starting vpio=\(vpEnabled) format=(ch=\(inputFormat.channelCount), sr=\(Int(inputFormat.sampleRate)), interleaved=\(inputFormat.isInterleaved), layoutTag=0x\(String(layoutTag, radix: 16))) -> mono \(Int(rate))Hz PCM16\n",
            stderr
        )
        fflush(stderr)

        stateLock.lock()
        guard running else {
            stateLock.unlock()
            if vpEnabled {
                try? inputNode.setVoiceProcessingEnabled(false)
            }
            return
        }
        attemptGeneration &+= 1
        let gen = attemptGeneration
        self.audioEngine = engine
        self.resampler = monoResampler
        self.voiceProcessingEnabled = vpEnabled
        self.tapCallbackCount = 0
        self.nonZeroSampleCount = 0
        self.framesSentCount = 0
        self.nonZeroFramesCount = 0
        stateLock.unlock()

        inputNode.removeTap(onBus: 0)
        inputNode.installTap(onBus: 0, bufferSize: 1024, format: inputFormat) { [weak self] buffer, _ in
            self?.handleTapBuffer(buffer, attemptGen: gen)
        }

        engine.prepare()
        do {
            try engine.start()
        } catch {
            inputNode.removeTap(onBus: 0)
            engine.stop()
            if vpEnabled {
                try? inputNode.setVoiceProcessingEnabled(false)
            }
            engine.reset()
            stateLock.lock()
            if self.audioEngine === engine {
                self.audioEngine = nil
            }
            stateLock.unlock()
            throw error
        }

        fputs("[skyglide-overlay] realtime mic started=true vpio=\(vpEnabled) attemptGen=\(gen)\n", stderr)
        fflush(stderr)

        if vpEnabled {
            let workItem = DispatchWorkItem { [weak self] in
                self?.checkVpioWatchdog(expectedGen: gen)
            }
            stateLock.lock()
            watchdogWorkItem?.cancel()
            watchdogWorkItem = workItem
            stateLock.unlock()
            processingQueue.asyncAfter(deadline: .now() + 0.8, execute: workItem)
        }
    }

    private func checkVpioWatchdog(expectedGen: UInt64) {
        stateLock.lock()
        let active = running && attemptGeneration == expectedGen && voiceProcessingEnabled
        let taps = tapCallbackCount
        let nonZero = nonZeroSampleCount
        let rate = targetSampleRate
        let errorCb = onCaptureError
        stateLock.unlock()

        guard active else { return }
        guard taps == 0 || nonZero == 0 else { return }

        fputs(
            "[skyglide-overlay] realtime mic VPIO watchdog triggered after 800ms (taps=\(taps), nonZeroSamples=\(nonZero)); retrying cleanly without VPIO\n",
            stderr
        )
        fflush(stderr)

        do {
            try startCaptureAttempt(rate: rate, useVoiceProcessing: false)
        } catch {
            fputs("[skyglide-overlay] realtime mic fallback without VPIO failed: \(error.localizedDescription)\n", stderr)
            fflush(stderr)
            stop()
            errorCb?(error.localizedDescription)
        }
    }

    private func handleTapBuffer(_ buffer: AVAudioPCMBuffer, attemptGen: UInt64) {
        stateLock.lock()
        guard running, attemptGeneration == attemptGen, let monoResampler = resampler, let gate = audioGate else {
            stateLock.unlock()
            return
        }
        tapCallbackCount += 1
        let tapIndex = tapCallbackCount
        let vpActive = voiceProcessingEnabled
        let playbackRmsFn = playbackRmsProvider
        let playbackLevelFn = playbackVisualLevel
        let bargeInCb = onVoiceBargeIn
        let chunkCb = onPcmChunk
        let levelCb = onAudioLevel
        let chunkTarget = chunkSampleTarget
        let targetRate = targetSampleRate
        stateLock.unlock()

        let samples = monoResampler.convertToMonoFloat32(buffer)
        guard !samples.isEmpty else {
            if tapIndex <= 3 {
                fputs("[skyglide-overlay] realtime mic tap #\(tapIndex) produced 0 mono samples (inFrames=\(buffer.frameLength), ch=\(buffer.format.channelCount))\n", stderr)
                fflush(stderr)
            }
            return
        }

        let (rawRms, rawPeak) = RealtimePcmCodec.computeRmsAndPeak(samples)
        var nonZeroInBuf: UInt64 = 0
        for s in samples where abs(s) > 1e-6 {
            nonZeroInBuf += 1
        }

        stateLock.lock()
        if running && attemptGeneration == attemptGen {
            nonZeroSampleCount += nonZeroInBuf
        }
        stateLock.unlock()

        if tapIndex == 1 {
            fputs(
                "[skyglide-overlay] realtime mic first tap: inFrames=\(buffer.frameLength) inCh=\(buffer.format.channelCount) inSr=\(Int(buffer.format.sampleRate)) -> outSamples=\(samples.count) outSr=\(Int(targetRate)) rms=\(String(format: "%.5f", rawRms)) peak=\(String(format: "%.5f", rawPeak)) nonZero=\(nonZeroInBuf) vpio=\(vpActive)\n",
                stderr
            )
            fflush(stderr)
        }

        processingQueue.async { [weak self] in
            guard let self else { return }
            self.stateLock.lock()
            let stillActive = self.running && self.attemptGeneration == attemptGen
            self.stateLock.unlock()
            guard stillActive else { return }

            if self.queueAttemptGen != attemptGen {
                self.queueAttemptGen = attemptGen
                self.sampleAccumulator.removeAll(keepingCapacity: true)
                self.lastLevelEmitTime = 0
            }

            let livePlaybackRms = playbackRmsFn?() ?? 0.0
            let gateOutput = gate.process(samples: samples, playbackRms: livePlaybackRms)

            if case .bargeIn(let flushedPcm16) = gateOutput.action {
                // Discard any stale pre-barge-in partial samples before flushing opening speech.
                self.sampleAccumulator.removeAll(keepingCapacity: true)
                bargeInCb?(flushedPcm16, gateOutput.echoEnvelope, gateOutput.echoGain, gateOutput.inputRms)

                if let levelCb {
                    self.lastLevelEmitTime = Date().timeIntervalSinceReferenceDate
                    let visualLevel = min(1.0, max(0.32, (gateOutput.inputRms - 0.004) / 0.12))
                    levelCb(visualLevel)
                }

                // Forward any post-barge-in trailing frames from this same tap buffer right after flush.
                if !gateOutput.outputSamples.isEmpty {
                    self.sampleAccumulator.append(contentsOf: gateOutput.outputSamples)
                }
            } else {
                let now = Date().timeIntervalSinceReferenceDate
                if let levelCb, (now - self.lastLevelEmitTime) >= 0.025 {
                    self.lastLevelEmitTime = now
                    if gateOutput.isEchoBlocked {
                        // Drive speaking orb cleanly from playback RMS, never from desk-mic speaker echo.
                        levelCb(playbackLevelFn?() ?? 0.0)
                    } else if gateOutput.isGateOpen {
                        let visualLevel = min(1.0, max(0.0, (gateOutput.inputRms - 0.004) / 0.12))
                        levelCb(visualLevel)
                    } else {
                        levelCb(0.0)
                    }
                }

                if gateOutput.isEchoBlocked {
                    if gate.config.continuousStream {
                        // In continuous full-duplex mode (`gpt-live-*`), emit equal-length digital
                        // zeros during echo suppression so the 24 kHz 1.0x clock never stalls.
                        if !gateOutput.outputSamples.isEmpty {
                            self.sampleAccumulator.append(contentsOf: gateOutput.outputSamples)
                        }
                    } else {
                        // Turn-based mode: flush residual partial samples so zero echo leaks.
                        if !self.sampleAccumulator.isEmpty {
                            self.sampleAccumulator.removeAll(keepingCapacity: true)
                        }
                        return
                    }
                } else if !gateOutput.outputSamples.isEmpty {
                    self.sampleAccumulator.append(contentsOf: gateOutput.outputSamples)
                } else if !self.sampleAccumulator.isEmpty {
                    // Pad final partial post-hang silence tail to a clean chunk so server VAD endpoints promptly.
                    let padCount = chunkTarget - self.sampleAccumulator.count
                    if padCount > 0 {
                        self.sampleAccumulator.append(contentsOf: repeatElement(Float(0), count: padCount))
                    }
                }
            }

            while self.sampleAccumulator.count >= chunkTarget {
                let slice = Array(self.sampleAccumulator.prefix(chunkTarget))
                self.sampleAccumulator.removeFirst(chunkTarget)
                let (sliceRms, slicePeak) = RealtimePcmCodec.computeRmsAndPeak(slice)
                let pcmData = RealtimePcmCodec.encodeFloat32ToPcm16Data(slice)

                self.stateLock.lock()
                guard self.running && self.attemptGeneration == attemptGen else {
                    self.stateLock.unlock()
                    return
                }
                self.framesSentCount += 1
                if slicePeak > 1e-5 {
                    self.nonZeroFramesCount += 1
                }
                let sentNow = self.framesSentCount
                let nonZeroNow = self.nonZeroFramesCount
                self.stateLock.unlock()

                if sentNow == 1 {
                    fputs(
                        "[skyglide-overlay] realtime mic first gated PCM16 chunk: bytes=\(pcmData.count) sr=\(Int(targetRate)) rms=\(String(format: "%.5f", sliceRms)) noiseFloor=\(String(format: "%.4f", gateOutput.noiseFloorRms))\n",
                        stderr
                    )
                    fflush(stderr)
                } else if sentNow % 100 == 0 {
                    fputs(
                        "[skyglide-overlay] realtime mic heartbeat: framesSent=\(sentNow) nonZeroFrames=\(nonZeroNow) noiseFloor=\(String(format: "%.4f", gateOutput.noiseFloorRms))\n",
                        stderr
                    )
                    fflush(stderr)
                }

                chunkCb?(pcmData)
            }
        }
    }

    private func teardownEngineOnly() {
        stateLock.lock()
        let eng = audioEngine
        let hadVp = voiceProcessingEnabled
        let wd = watchdogWorkItem
        audioEngine = nil
        resampler = nil
        voiceProcessingEnabled = false
        watchdogWorkItem = nil
        stateLock.unlock()

        wd?.cancel()
        if let eng {
            eng.inputNode.removeTap(onBus: 0)
            if eng.isRunning {
                eng.stop()
            }
            if hadVp {
                try? eng.inputNode.setVoiceProcessingEnabled(false)
            }
            eng.reset()
        }
    }

    func stop() {
        stateLock.lock()
        let sent = framesSentCount
        let nonZero = nonZeroFramesCount
        let wasRunning = running
        running = false
        attemptGeneration &+= 1
        audioGate = nil
        playbackRmsProvider = nil
        playbackVisualLevel = nil
        onVoiceBargeIn = nil
        onPcmChunk = nil
        onAudioLevel = nil
        onCaptureError = nil
        stateLock.unlock()

        teardownEngineOnly()

        if wasRunning {
            fputs("[skyglide-overlay] realtime mic stopped (framesSent=\(sent), nonZeroFrames=\(nonZero))\n", stderr)
            fflush(stderr)
        }

        processingQueue.async { [weak self] in
            self?.sampleAccumulator.removeAll(keepingCapacity: false)
        }
    }
}

/// Phase 2 (v1.3b) Cloud Full-Duplex Realtime Voice API transport (Qwen-Omni, Gemini Live, OpenAI Realtime).
/// Bridges mic PCM16 audio & lightweight JSON events with `skyglide-daemon` `/voice/realtime/ws`
/// so API keys NEVER touch Swift memory and desktop tools execute directly in-process inside Rust.
@MainActor
final class CloudRealtimeVoiceTransport: LiveVoiceTransport {
    private let client: OverlayClient
    private let micBridge = RealtimeMicCaptureBridge()
    private let playbackQueue = RealtimeAudioPlaybackQueue()

    private var strings: OverlayStrings
    private var config: DaemonConfigSnapshot?
    private var callbacks: LiveVoiceTransportCallbacks?

    private(set) var phase: LiveVoicePhase = .closed
    private(set) var isMuted: Bool = false
    private(set) var bargeInCount: Int = 0

    private var isStarted: Bool = false
    private var micCaptureFailed: Bool = false
    private var hasFatalServerError: Bool = false
    private var lastErrorMessage: String? = nil
    private var lastErrorShownAt: TimeInterval = 0
    private var deferredListeningAfterPlayback: Bool = false
    private var bargeInAudioSuppressUntil: TimeInterval = 0
    private var lastBargeInUiAt: TimeInterval = 0
    private var sessionGeneration: UInt64 = 0
    private var wsSession: URLSession?
    private var wsTask: URLSessionWebSocketTask?
    private var receiveTask: Task<Void, Never>?
    private var micSampleRateIn: Int = 16_000
    private var audioOutputEnabled: Bool = true
    private var continuousAudioMode: Bool = false
    private var wsSendErrorCount: Int = 0
    private var lastReportedState: VoiceStateUpdate?

    var canInterrupt: Bool {
        isStarted && !isMuted && (
            phase == .speaking
                || phase == .thinking
                || phase == .executing
                || playbackQueue.isAudibleServerSpeech
        )
    }

    var presetLabel: String {
        if let label = config?.activeVoiceLabel, !label.isEmpty {
            return label
        }
        switch config?.realtimeProvider {
        case "gemini-live":
            return "Gemini Live"
        case "openai":
            return "OpenAI Realtime"
        default:
            return "Qwen-Omni Realtime"
        }
    }

    init(client: OverlayClient, locale: String) {
        self.client = client
        self.strings = OverlayStrings(locale: locale)
        let bridge = self.micBridge
        self.playbackQueue.setCallbacks(
            onBufferScheduled: { initialRms, isAudible in
                bridge.onPlaybackBufferScheduled(initialRms: initialRms, isAudible: isAudible)
            },
            onBufferPlayedBack: {
                bridge.onPlaybackBufferCompleted()
            },
            onPlaybackDrained: { [weak self] in
                Task { @MainActor [weak self] in
                    guard let self, self.isStarted, !self.isMuted else { return }
                    if self.deferredListeningAfterPlayback || (self.continuousAudioMode && self.phase == .speaking) {
                        self.deferredListeningAfterPlayback = false
                        self.transition(to: .listening)
                        self.callbacks?.onActionStatus(self.strings.islandListening)
                    }
                }
            },
            onPlaybackCleared: {
                bridge.clearEchoGate(resetSpeechGate: false)
            }
        )
    }

    func setLocale(_ locale: String) {
        strings = OverlayStrings(locale: locale)
    }

    func start(config: DaemonConfigSnapshot?, callbacks: LiveVoiceTransportCallbacks) {
        self.callbacks = callbacks
        if let config {
            self.config = config
            self.audioOutputEnabled = config.realtimeAudioOutput ?? true
        }
        self.isStarted = true
        self.isMuted = false
        self.micCaptureFailed = false
        self.hasFatalServerError = false
        self.lastErrorMessage = nil
        self.lastErrorShownAt = 0
        self.deferredListeningAfterPlayback = false
        self.continuousAudioMode = false
        self.bargeInAudioSuppressUntil = 0
        self.lastBargeInUiAt = 0
        self.wsSendErrorCount = 0
        self.sessionGeneration &+= 1
        let gen = self.sessionGeneration

        transition(to: .connecting)
        callbacks.onActionStatus(strings.islandRealtimeConnecting)

        Task { @MainActor [weak self] in
            guard let self, self.isStarted, self.sessionGeneration == gen else { return }
            if self.config == nil, let status = await self.client.fetchStatus(), let cfg = status.config {
                self.config = cfg
                self.audioOutputEnabled = cfg.realtimeAudioOutput ?? true
            }
            guard self.isStarted, self.sessionGeneration == gen else { return }
            self.openWebSocketConnection(generation: gen)
        }
    }

    func stop() {
        isStarted = false
        isMuted = false
        micCaptureFailed = false
        hasFatalServerError = false
        lastErrorMessage = nil
        lastErrorShownAt = 0
        deferredListeningAfterPlayback = false
        continuousAudioMode = false
        bargeInAudioSuppressUntil = 0
        lastBargeInUiAt = 0
        sessionGeneration &+= 1

        sendClientMessage(.close)
        receiveTask?.cancel()
        receiveTask = nil

        wsTask?.cancel(with: .normalClosure, reason: nil)
        wsTask = nil
        wsSession?.invalidateAndCancel()
        wsSession = nil

        micBridge.stop()
        playbackQueue.stop()

        callbacks?.onAudioLevel(0)
        transition(to: .closed)
        callbacks = nil
    }

    func setMuted(_ muted: Bool) {
        guard isStarted, muted != isMuted else { return }
        isMuted = muted
        sendClientMessage(.mute(muted: muted))

        if muted {
            micBridge.stop()
            playbackQueue.clear()
            callbacks?.onAudioLevel(0)
            transition(to: .muted)
            callbacks?.onActionStatus(strings.islandMuted)
        } else {
            let gen = sessionGeneration
            micCaptureFailed = false
            transition(to: .listening)
            callbacks?.onActionStatus(strings.islandListening)
            Task { @MainActor [weak self] in
                guard let self, self.isStarted, !self.isMuted, self.sessionGeneration == gen else { return }
                await self.startMicrophoneCapture(generation: gen)
            }
        }
    }

    func updateDaemonConfig(_ newConfig: DaemonConfigSnapshot) {
        let prevProvider = config?.realtimeProvider
        let prevModel = config?.realtimeModel
        let prevVoice = config?.realtimeVoice
        let prevAudioOut = config?.realtimeAudioOutput
        self.config = newConfig
        self.audioOutputEnabled = newConfig.realtimeAudioOutput ?? true

        guard isStarted else { return }
        let changed = prevProvider != nil && (
            prevProvider != newConfig.realtimeProvider
                || prevModel != newConfig.realtimeModel
                || prevVoice != newConfig.realtimeVoice
                || prevAudioOut != newConfig.realtimeAudioOutput
        )
        if changed {
            // Reconnect WS cleanly so upstream session picks up updated provider/voice/model/audioOutput.
            let savedCallbacks = callbacks
            stop()
            if let savedCallbacks {
                start(config: newConfig, callbacks: savedCallbacks)
            }
        }
    }

    func setExecuting(_ executing: Bool, statusText: String?) {
        guard isStarted else { return }
        if executing, let statusText, !statusText.isEmpty {
            callbacks?.onActionStatus(statusText)
        }
    }

    func submitTypedCommand(_ text: String) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, isStarted else { return }
        deferredListeningAfterPlayback = false
        if canInterrupt {
            bargeInAudioSuppressUntil = ProcessInfo.processInfo.systemUptime + 0.45
            playbackQueue.clear()
            micBridge.clearEchoGate(resetSpeechGate: true)
            sendClientMessage(.bargeIn)
        } else {
            playbackQueue.clear()
        }
        callbacks?.onSubtitleChanged(nil, trimmed)
        sendClientMessage(.textInput(text: trimmed))
    }

    /// Immediately stops speaker playback (< 20 ms), drops the echo-gate reverb tail,
    /// and notifies the daemon (`barge_in`) so manual orb/keyboard interruption feels instantaneous.
    func interrupt() {
        guard isStarted else { return }
        let now = ProcessInfo.processInfo.systemUptime
        bargeInCount += 1
        deferredListeningAfterPlayback = false
        bargeInAudioSuppressUntil = now + 0.45
        lastBargeInUiAt = now
        playbackQueue.clear()
        micBridge.clearEchoGate(resetSpeechGate: true)
        sendClientMessage(.bargeIn)

        let tel = micBridge.telemetrySummary()
        fputs(
            "[skyglide-overlay] manual interrupt bargeInCount=\(bargeInCount) echoGuard=\(tel.echoGuard) doubleTalkBargeIn=\(tel.doubleTalkBargeIn) outputDevice=\"\(tel.outputDevice)\" noiseFloor=\(String(format: "%.4f", tel.noiseFloor)) echoGain=\(String(format: "%.2f", tel.echoGain))\n",
            stderr
        )
        fflush(stderr)

        if !isMuted {
            transition(to: .listening)
        }
        callbacks?.onAudioLevel(0)
        callbacks?.onBargeInTriggered()
        callbacks?.onActionStatus(strings.islandInterruptedPrompt)
    }

    /// Alias kept for callers using explicit barge-in terminology.
    func triggerBargeIn() {
        interrupt()
    }

    /// Handles automatic natural voice double-talk / clause-pause barge-in triggered by `RealtimeAudioGate`.
    /// Speaker hardware is already stopped before hopping to MainActor; this sends `{"type":"barge_in"}`
    /// followed immediately by the 280 ms pre-roll + triggering speech PCM16 chunks in strict FIFO order.
    private func handleVoiceBargeIn(
        flushedPcm16: Data,
        echoEnvelope: Float,
        echoGain: Float,
        inputRms: Float,
        generation gen: UInt64
    ) {
        guard isStarted, !isMuted, !micCaptureFailed, sessionGeneration == gen else { return }
        let now = ProcessInfo.processInfo.systemUptime
        bargeInCount += 1
        deferredListeningAfterPlayback = false
        bargeInAudioSuppressUntil = now + 0.45
        lastBargeInUiAt = now

        // 1. Ensure playback queue & envelope timeline are completely cleared (< 20 ms cutoff).
        if playbackQueue.hasActiveHardwareBuffers || playbackQueue.isActivelyPlaying {
            playbackQueue.clear()
        }

        // 2. Cancel upstream AI response + halt any active desktop run FIRST.
        sendClientMessage(.bargeIn)

        // 3. Immediately stream flushed pre-roll + triggering speech frames so the cloud model
        //    hears the interrupting sentence cleanly from the very first syllable.
        let chunkBytes = max(1_024, Int((Double(max(8_000, micSampleRateIn)) * 0.064).rounded()) * 2)
        var offset = 0
        while offset < flushedPcm16.count {
            let end = min(flushedPcm16.count, offset + chunkBytes)
            let slice = flushedPcm16.subdata(in: offset..<end)
            sendBinaryAudioChunk(slice)
            offset = end
        }

        let tel = micBridge.telemetrySummary()
        fputs(
            "[skyglide-overlay] voice barge-in bargeInCount=\(bargeInCount) flushedBytes=\(flushedPcm16.count) inputRms=\(String(format: "%.4f", inputRms)) echoEnv=\(String(format: "%.4f", echoEnvelope)) echoGain=\(String(format: "%.2f", echoGain)) noiseFloor=\(String(format: "%.4f", tel.noiseFloor))\n",
            stderr
        )
        fflush(stderr)

        // 4. Transition Island UI cleanly to vibrant listening state (`已打断，正在聆听…`).
        transition(to: .listening)
        callbacks?.onBargeInTriggered()
        callbacks?.onActionStatus(strings.islandBargeIn)
    }

    // MARK: - WebSocket Lifecycle

    private func openWebSocketConnection(generation gen: UInt64) {
        let session = client.makeLoopbackWebSocketSession()
        let request = client.realtimeWebSocketRequest()
        let task = session.webSocketTask(with: request)
        self.wsSession = session
        self.wsTask = task
        task.resume()

        receiveTask?.cancel()
        receiveTask = Task { @MainActor [weak self] in
            guard let self else { return }
            while !Task.isCancelled, self.isStarted, self.sessionGeneration == gen {
                do {
                    let message = try await task.receive()
                    guard self.isStarted, self.sessionGeneration == gen else { break }
                    switch message {
                    case .string(let text):
                        if let parsed = RealtimeServerMessage.decode(from: text) {
                            await self.handleServerMessage(parsed, generation: gen)
                        }
                    case .data(let data):
                        if let parsed = RealtimeServerMessage.decode(from: data) {
                            await self.handleServerMessage(parsed, generation: gen)
                        }
                    @unknown default:
                        break
                    }
                } catch {
                    guard self.isStarted, self.sessionGeneration == gen else { break }
                    self.micBridge.stop()
                    self.playbackQueue.clear()
                    if self.phase != .error || self.lastErrorMessage == nil {
                        let msg = error.localizedDescription
                        fputs("[skyglide-overlay] realtime WS receive error: \(msg)\n", stderr)
                        fflush(stderr)
                        self.hasFatalServerError = true
                        self.lastErrorMessage = msg
                        self.lastErrorShownAt = ProcessInfo.processInfo.systemUptime
                        self.transition(to: .error)
                        self.callbacks?.onActionStatus(msg)
                    }
                    break
                }
            }
        }
    }

    private func handleServerMessage(_ msg: RealtimeServerMessage, generation gen: UInt64) async {
        switch msg {
        case .sessionReady(let provider, let model, _, let sampleRateIn, let sampleRateOut, let audioOutput, let continuousAudio):
            guard !hasFatalServerError else { return }
            fputs("[skyglide-overlay] realtime session_ready provider=\(provider) model=\(model) srIn=\(sampleRateIn) srOut=\(sampleRateOut) audioOut=\(audioOutput) continuousAudio=\(continuousAudio)\n", stderr)
            fflush(stderr)
            micSampleRateIn = sampleRateIn
            audioOutputEnabled = audioOutput
            continuousAudioMode = continuousAudio
            if !isMuted {
                await startMicrophoneCapture(generation: gen)
            }

        case .phase(let rawPhase):
            let mapped = LiveVoicePhase(rawValue: rawPhase) ?? .listening
            // Never let a queued server "listening" phase overwrite a local microphone error or fatal upstream error!
            if (micCaptureFailed || hasFatalServerError) && mapped != .error && mapped != .closed && mapped != .muted {
                return
            }
            // Keep a recent recoverable upstream error visible briefly rather than clobbering it immediately with "Listening...".
            if mapped == .listening && phase == .error && (ProcessInfo.processInfo.systemUptime - lastErrorShownAt) < 4.0 {
                return
            }
            // If server already finished generating audio (response.done -> listening) while AVAudioPlayerNode
            // is still playing queued speaker buffers, stay in .speaking until .dataPlayedBack drains.
            if mapped == .listening && playbackQueue.hasActiveHardwareBuffers && !isMuted {
                deferredListeningAfterPlayback = true
                return
            }
            deferredListeningAfterPlayback = false
            if mapped == .thinking || mapped == .executing {
                // Server accepted the user's new utterance and started a fresh response -> allow audio immediately.
                bargeInAudioSuppressUntil = 0
            }
            if !isMuted || mapped == .muted || mapped == .error || mapped == .closed {
                transition(to: mapped)
                switch mapped {
                case .listening:
                    let sinceBargeIn = ProcessInfo.processInfo.systemUptime - lastBargeInUiAt
                    if sinceBargeIn >= 1.2 {
                        callbacks?.onActionStatus(strings.islandListening)
                    }
                case .thinking:
                    callbacks?.onActionStatus(strings.islandThinking)
                case .executing:
                    callbacks?.onActionStatus(strings.islandExecuting)
                case .muted:
                    callbacks?.onActionStatus(strings.islandMuted)
                default:
                    break
                }
            }

        case .userTranscript(let text, let isFinal):
            let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { return }
            if isFinal {
                bargeInAudioSuppressUntil = 0
                callbacks?.onSubtitleChanged(nil, trimmed)
            } else {
                callbacks?.onSubtitleChanged(trimmed, nil)
            }

        case .assistantTranscript(let text, let isFinal):
            let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { return }
            if isFinal {
                callbacks?.onActionStatus(trimmed)
            } else {
                callbacks?.onSubtitleChanged(trimmed, nil)
            }

        case .audioDelta(let b64, let sampleRate):
            guard audioOutputEnabled, !isMuted else { return }
            // Drop stale in-flight WAN audio frames from a just-cancelled AI response after barge-in.
            if ProcessInfo.processInfo.systemUptime < bargeInAudioSuppressUntil {
                return
            }
            deferredListeningAfterPlayback = false
            if let level = playbackQueue.enqueue(pcm16Base64: b64, sampleRate: sampleRate) {
                if phase != .speaking && phase != .executing && phase != .muted {
                    transition(to: .speaking)
                }
                callbacks?.onAudioLevel(max(0.22, level))
            }

        case .audioClear:
            deferredListeningAfterPlayback = false
            playbackQueue.clear()

        case .toolStatus(_, let summary, let status):
            if !summary.isEmpty {
                callbacks?.onActionStatus(summary)
            }
            if status == "running" {
                transition(to: .executing)
            }

        case .agentVoiceSay(let text, _):
            let formatted = strings.islandAgentVoiceSay(text)
            if !formatted.isEmpty {
                callbacks?.onActionStatus(formatted)
            }

        case .error(let message, let recoverable):
            let concise = message.trimmingCharacters(in: .whitespacesAndNewlines)
            let displayMsg = concise.isEmpty ? "Realtime error" : concise
            fputs("[skyglide-overlay] realtime server error (recoverable=\(recoverable)): \(displayMsg)\n", stderr)
            fflush(stderr)
            lastErrorMessage = displayMsg
            lastErrorShownAt = ProcessInfo.processInfo.systemUptime
            if !recoverable {
                hasFatalServerError = true
                micBridge.stop()
                playbackQueue.clear()
            }
            transition(to: .error)
            callbacks?.onActionStatus(displayMsg)
        }
    }

    private func startMicrophoneCapture(generation gen: UInt64) async {
        let perm = await MicrophonePermissionHelper.ensureAccess(logPrefix: "skyglide-overlay")
        guard isStarted, !isMuted, sessionGeneration == gen else { return }

        switch perm {
        case .denied:
            failMicrophoneCapture(message: strings.islandMicPermissionDenied, generation: gen)
            return
        case .restricted:
            failMicrophoneCapture(message: strings.islandMicRestricted, generation: gen)
            return
        case .authorized:
            break
        }

        let playback = self.playbackQueue
        let bridge = self.micBridge
        let targetSampleRate = self.micSampleRateIn
        let continuousStream = self.continuousAudioMode
        // Pure-Swift RealtimeAudioGate handles 100 Hz HPF + adaptive noise gate + playback-synchronized
        // speaker echo gate cleanly without macOS VPIO's 3-ch silent-downmix bug or 2.3s startup stall.
        let enableAec = false

        // Strictly FIFO main-queue dispatch guarantees `{"type":"barge_in"}` -> `flushedPcm16`
        // -> subsequent live mic chunks always enqueue on `wsTask` in exact chronological order.
        let onVoiceBargeIn: @Sendable (Data, Float, Float, Float) -> Void = { [weak self] flushedPcm16, echoEnv, echoGain, inputRms in
            // Cut off speaker hardware immediately (< 5 ms) on the audio processing queue before hopping to MainActor!
            playback.clear()
            DispatchQueue.main.async {
                MainActor.assumeIsolated { [weak self] in
                    self?.handleVoiceBargeIn(
                        flushedPcm16: flushedPcm16,
                        echoEnvelope: echoEnv,
                        echoGain: echoGain,
                        inputRms: inputRms,
                        generation: gen
                    )
                }
            }
        }
        let onPcmChunk: @Sendable (Data) -> Void = { [weak self] pcmData in
            DispatchQueue.main.async {
                MainActor.assumeIsolated { [weak self] in
                    guard let self, self.isStarted, !self.isMuted, !self.micCaptureFailed, self.sessionGeneration == gen else { return }
                    self.sendBinaryAudioChunk(pcmData)
                }
            }
        }
        let onAudioLevel: @Sendable (Float) -> Void = { [weak self] level in
            Task { @MainActor [weak self] in
                guard let self, self.isStarted, !self.isMuted, !self.micCaptureFailed, self.sessionGeneration == gen else { return }
                self.callbacks?.onAudioLevel(level)
            }
        }
        let onCaptureError: @Sendable (String) -> Void = { [weak self] errMsg in
            Task { @MainActor [weak self] in
                self?.failMicrophoneCapture(message: errMsg, generation: gen)
            }
        }

        do {
            try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
                DispatchQueue.global(qos: .userInitiated).async {
                    do {
                        try bridge.start(
                            sampleRate: targetSampleRate,
                            continuousStream: continuousStream,
                            enableEchoCancellation: enableAec,
                            playbackRmsProvider: { playback.currentPlaybackRms() },
                            playbackVisualLevel: { playback.currentPlaybackVisualLevel },
                            onVoiceBargeIn: onVoiceBargeIn,
                            onPcmChunk: onPcmChunk,
                            onAudioLevel: onAudioLevel,
                            onCaptureError: onCaptureError
                        )
                        continuation.resume()
                    } catch {
                        continuation.resume(throwing: error)
                    }
                }
            }
            guard isStarted, !isMuted, sessionGeneration == gen else {
                bridge.stop()
                return
            }
            micCaptureFailed = false
            if phase == .connecting {
                transition(to: .listening)
                callbacks?.onActionStatus(strings.islandListening)
            }
        } catch {
            guard isStarted, !isMuted, sessionGeneration == gen else { return }
            failMicrophoneCapture(message: error.localizedDescription, generation: gen)
        }
    }

    private func failMicrophoneCapture(message: String, generation gen: UInt64) {
        guard isStarted, sessionGeneration == gen else { return }
        micCaptureFailed = true
        fputs("[skyglide-overlay] realtime mic capture FAILED: \(message)\n", stderr)
        fflush(stderr)

        micBridge.stop()
        playbackQueue.clear()
        sendClientMessage(.close)
        receiveTask?.cancel()
        receiveTask = nil
        wsTask?.cancel(with: .normalClosure, reason: nil)
        wsTask = nil
        wsSession?.invalidateAndCancel()
        wsSession = nil

        callbacks?.onAudioLevel(0)
        transition(to: .error)
        callbacks?.onActionStatus(message)

        let apiClient = client
        let update = VoiceStateUpdate(
            open: true,
            phase: LiveVoicePhase.error.rawValue,
            partialText: message,
            finalText: nil,
            presetLabel: presetLabel,
            bargeInCount: bargeInCount
        )
        Task {
            await apiClient.postVoiceState(update)
        }
    }

    private func sendBinaryAudioChunk(_ pcmData: Data) {
        guard !pcmData.isEmpty else { return }
        wsTask?.send(.data(pcmData)) { [weak self] err in
            if let err {
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    self.wsSendErrorCount += 1
                    if self.wsSendErrorCount <= 3 || self.wsSendErrorCount % 25 == 0 {
                        fputs("[skyglide-overlay] realtime ws audio send error (#\(self.wsSendErrorCount)): \(err.localizedDescription)\n", stderr)
                        fflush(stderr)
                    }
                }
            }
        }
    }

    private func sendClientMessage(_ message: RealtimeClientMessage) {
        guard let task = wsTask, let jsonText = try? message.encodeJSON() else { return }
        task.send(.string(jsonText)) { err in
            if let err {
                fputs("[skyglide-overlay] realtime ws control send error: \(err.localizedDescription)\n", stderr)
                fflush(stderr)
            }
        }
    }

    private func transition(to nextPhase: LiveVoicePhase) {
        let changed = phase != nextPhase
        phase = nextPhase
        if changed {
            callbacks?.onPhaseChanged(nextPhase)
            reportStateToDaemon(open: nextPhase != .closed, phase: nextPhase, partial: nil, final: nil)
        }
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
        if !force && lastReportedState == update {
            return
        }
        lastReportedState = update
        let apiClient = client
        Task {
            await apiClient.postVoiceState(update)
        }
    }
}
