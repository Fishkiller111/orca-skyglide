import Foundation

/// Configuration for the pure-Swift adaptive local Voice Activity Detector (16 kHz mono Float PCM).
struct VadConfig: Sendable {
    var sampleRate: Int = 16_000
    var frameSize: Int = 512                  // 32 ms per frame at 16 kHz
    var calibrationFrames: Int = 8            // ~256 ms fast initial noise-floor calibration
    var preRollFrames: Int = 11               // ~352 ms pre-roll ring buffer (prevents clipped leading syllables)
    var onsetConsecutiveFrames: Int = 3       // ~96 ms sustained onset hysteresis
    var minSpeechFrames: Int = 8              // ~256 ms minimum voiced frames to emit
    var endpointSilenceFrames: Int = 19       // ~608 ms silence pause triggers auto-send
    var trailingTailFrames: Int = 5           // ~160 ms natural silence tail kept on emitted WAV
    var maxUtteranceSeconds: Double = 20.0    // 20 s safety cap per utterance
    var minSpeechRms: Float = 0.018
    var onsetMultiplier: Float = 2.8
    var releaseMultiplier: Float = 1.8
    var bargeInMultiplier: Float = 3.4
    var bargeInMinRms: Float = 0.026
    var bargeInConsecutiveFrames: Int = 6     // ~192 ms sustained speech during execution triggers barge-in
    var noiseFloorAlpha: Float = 0.04
    var initialNoiseFloor: Float = 0.004
    var minNoiseFloor: Float = 0.0008
    var maxNoiseFloor: Float = 0.06
    var clickCrestThreshold: Float = 9.5      // Single-frame mechanical key-click impulse rejection
    var clickMaxZcr: Float = 0.45

    init() {}
}

enum VadState: String, Sendable, Equatable {
    case calibrating
    case silence
    case speaking
}

enum VadEvent: Sendable {
    case speechStarted
    case bargeInDetected
    case speechProgress(durationMs: Int, rms: Float)
    case utteranceCompleted(wavData: Data, durationMs: Int)
    case utteranceDiscarded
}

struct VadFrameMetrics: Sendable {
    let rms: Float
    let peak: Float
    let crestFactor: Float
    let zeroCrossingRate: Float
    let isClickLike: Bool
}

/// Deterministic, zero-dependency pure-Swift local VAD engine with:
/// - Fast ambient noise-floor calibration + slow EMA tracking during silence
/// - ~350 ms pre-roll ring buffer so leading syllables are never clipped
/// - 3-frame onset hysteresis + crest-factor/ZCR impulse click rejection
/// - ~600 ms silence auto-endpointing emitting valid 16 kHz mono PCM16 RIFF/WAVE bytes
/// - Dedicated firmer barge-in detection while SkyGlide is executing
final class VoiceActivityDetector {
    let config: VadConfig
    private(set) var state: VadState = .calibrating
    private(set) var noiseFloor: Float
    var isExecuting: Bool = false

    private var pendingSamples: [Float] = []
    private var calibrationRmsValues: [Float] = []
    private var preRollFrames: [[Float]] = []
    private var onsetCandidateFrames: [[Float]] = []

    private var utteranceSamples: [Float] = []
    private var voicedFrames: Int = 0
    private var trailingSilenceFrames: Int = 0

    init(config: VadConfig = VadConfig()) {
        self.config = config
        self.noiseFloor = config.initialNoiseFloor
    }

    /// Resets detector state while optionally preserving the learned ambient noise floor.
    func reset(preserveNoiseFloor: Bool = false) {
        let savedFloor = noiseFloor
        pendingSamples.removeAll(keepingCapacity: true)
        calibrationRmsValues.removeAll(keepingCapacity: true)
        preRollFrames.removeAll(keepingCapacity: true)
        onsetCandidateFrames.removeAll(keepingCapacity: true)
        utteranceSamples.removeAll(keepingCapacity: true)
        voicedFrames = 0
        trailingSilenceFrames = 0
        if preserveNoiseFloor {
            noiseFloor = savedFloor
            state = .silence
        } else {
            noiseFloor = config.initialNoiseFloor
            state = .calibrating
        }
    }

    /// Feeds arbitrary-length 16 kHz mono Float PCM samples in `[-1.0, 1.0]`, returning all
    /// VAD events emitted across the completed frames plus the latest frame RMS.
    func process(samples: [Float]) -> (events: [VadEvent], rms: Float) {
        guard !samples.isEmpty else { return ([], 0) }
        pendingSamples.append(contentsOf: samples)

        var events: [VadEvent] = []
        var latestRms: Float = 0
        let frameSize = max(64, config.frameSize)

        var offset = 0
        while pendingSamples.count - offset >= frameSize {
            let frame = Array(pendingSamples[offset..<(offset + frameSize)])
            offset += frameSize
            let (frameEvents, rms) = processFrame(frame)
            latestRms = rms
            if !frameEvents.isEmpty {
                events.append(contentsOf: frameEvents)
            }
        }
        if offset > 0 {
            pendingSamples.removeFirst(offset)
        }
        return (events, latestRms)
    }

    /// Processes a single fixed-size frame (`config.frameSize` samples).
    func processFrame(_ frame: [Float]) -> (events: [VadEvent], rms: Float) {
        let metrics = Self.analyzeFrame(
            frame,
            clickCrestThreshold: config.clickCrestThreshold,
            clickMaxZcr: config.clickMaxZcr,
            minSpeechRms: config.minSpeechRms
        )

        switch state {
        case .calibrating:
            appendToPreRoll(frame)
            if !metrics.isClickLike {
                calibrationRmsValues.append(min(metrics.rms, config.maxNoiseFloor))
            }
            if calibrationRmsValues.count >= config.calibrationFrames
                || preRollFrames.count >= config.calibrationFrames * 2
            {
                if !calibrationRmsValues.isEmpty {
                    let sorted = calibrationRmsValues.sorted()
                    // Use median / lower-60% value so a single startup bump doesn't bias floor
                    let idx = min(sorted.count - 1, max(0, (sorted.count * 3) / 5))
                    noiseFloor = clamp(sorted[idx], min: config.minNoiseFloor, max: config.maxNoiseFloor)
                }
                calibrationRmsValues.removeAll(keepingCapacity: false)
                state = .silence
            }
            return ([], metrics.rms)

        case .silence:
            return processSilenceFrame(frame, metrics: metrics)

        case .speaking:
            return processSpeakingFrame(frame, metrics: metrics)
        }
    }

    private func processSilenceFrame(_ frame: [Float], metrics: VadFrameMetrics) -> ([VadEvent], Float) {
        if isExecuting {
            let bargeInThreshold = max(noiseFloor * config.bargeInMultiplier, config.bargeInMinRms)
            if !metrics.isClickLike && metrics.rms > bargeInThreshold {
                onsetCandidateFrames.append(frame)
                if onsetCandidateFrames.count >= config.bargeInConsecutiveFrames {
                    beginSpeechFromCandidates()
                    isExecuting = false
                    return ([.bargeInDetected, .speechStarted], metrics.rms)
                }
                return ([], metrics.rms)
            } else {
                flushCandidatesToPreRoll()
                appendToPreRoll(frame)
                let normalOnset = max(noiseFloor * config.onsetMultiplier, config.minSpeechRms)
                if !metrics.isClickLike && metrics.rms < normalOnset {
                    updateNoiseFloor(metrics.rms)
                }
                return ([], metrics.rms)
            }
        }

        let onsetThreshold = max(noiseFloor * config.onsetMultiplier, config.minSpeechRms)
        if !metrics.isClickLike && metrics.rms > onsetThreshold {
            onsetCandidateFrames.append(frame)
            if onsetCandidateFrames.count >= config.onsetConsecutiveFrames {
                beginSpeechFromCandidates()
                return ([.speechStarted], metrics.rms)
            }
            return ([], metrics.rms)
        } else {
            flushCandidatesToPreRoll()
            appendToPreRoll(frame)
            if !metrics.isClickLike && metrics.rms < onsetThreshold {
                updateNoiseFloor(metrics.rms)
            }
            return ([], metrics.rms)
        }
    }

    private func processSpeakingFrame(_ frame: [Float], metrics: VadFrameMetrics) -> ([VadEvent], Float) {
        utteranceSamples.append(contentsOf: frame)

        let releaseThreshold = max(noiseFloor * config.releaseMultiplier, config.minSpeechRms * 0.65)
        if metrics.rms > releaseThreshold {
            voicedFrames += 1
            trailingSilenceFrames = 0
        } else {
            trailingSilenceFrames += 1
        }

        let durationMs = (utteranceSamples.count * 1000) / max(1, config.sampleRate)
        let maxSamples = Int(Double(config.sampleRate) * config.maxUtteranceSeconds)
        var events: [VadEvent] = [.speechProgress(durationMs: durationMs, rms: metrics.rms)]

        if trailingSilenceFrames >= config.endpointSilenceFrames || utteranceSamples.count >= maxSamples {
            let completedEvent = finalizeUtterance()
            events.append(completedEvent)
        }
        return (events, metrics.rms)
    }

    private func beginSpeechFromCandidates() {
        utteranceSamples.removeAll(keepingCapacity: true)
        let totalPreRollSamples = preRollFrames.reduce(0) { $0 + $1.count }
        let totalCandSamples = onsetCandidateFrames.reduce(0) { $0 + $1.count }
        utteranceSamples.reserveCapacity(totalPreRollSamples + totalCandSamples + config.sampleRate * 3)

        for pre in preRollFrames {
            utteranceSamples.append(contentsOf: pre)
        }
        for cand in onsetCandidateFrames {
            utteranceSamples.append(contentsOf: cand)
        }
        voicedFrames = onsetCandidateFrames.count
        trailingSilenceFrames = 0
        preRollFrames.removeAll(keepingCapacity: true)
        onsetCandidateFrames.removeAll(keepingCapacity: true)
        state = .speaking
    }

    private func finalizeUtterance() -> VadEvent {
        let shouldEmit = voicedFrames >= config.minSpeechFrames
        let result: VadEvent

        if shouldEmit {
            // Trim excess trailing silence beyond a natural tail so ASR endpoints crisply
            let excessSilenceFrames = max(0, trailingSilenceFrames - config.trailingTailFrames)
            let trimSamples = min(excessSilenceFrames * config.frameSize, max(0, utteranceSamples.count - config.frameSize))
            let finalSlice: [Float]
            if trimSamples > 0 {
                finalSlice = Array(utteranceSamples.dropLast(trimSamples))
            } else {
                finalSlice = utteranceSamples
            }
            let wav = Self.encodePcm16MonoWav(
                floatSamples: finalSlice,
                sampleRate: UInt32(config.sampleRate)
            )
            let durationMs = (finalSlice.count * 1000) / max(1, config.sampleRate)
            result = .utteranceCompleted(wavData: wav, durationMs: durationMs)
        } else {
            result = .utteranceDiscarded
        }

        utteranceSamples.removeAll(keepingCapacity: false)
        voicedFrames = 0
        trailingSilenceFrames = 0
        preRollFrames.removeAll(keepingCapacity: true)
        onsetCandidateFrames.removeAll(keepingCapacity: true)
        state = .silence
        return result
    }

    private func appendToPreRoll(_ frame: [Float]) {
        preRollFrames.append(frame)
        if preRollFrames.count > config.preRollFrames {
            preRollFrames.removeFirst(preRollFrames.count - config.preRollFrames)
        }
    }

    private func flushCandidatesToPreRoll() {
        guard !onsetCandidateFrames.isEmpty else { return }
        for cand in onsetCandidateFrames {
            appendToPreRoll(cand)
        }
        onsetCandidateFrames.removeAll(keepingCapacity: true)
    }

    private func updateNoiseFloor(_ rms: Float) {
        let alpha = config.noiseFloorAlpha
        let updated = noiseFloor * (1.0 - alpha) + rms * alpha
        noiseFloor = clamp(updated, min: config.minNoiseFloor, max: config.maxNoiseFloor)
    }

    private func clamp(_ value: Float, min minVal: Float, max maxVal: Float) -> Float {
        Swift.max(minVal, Swift.min(maxVal, value))
    }

    static func analyzeFrame(
        _ frame: [Float],
        clickCrestThreshold: Float = 9.5,
        clickMaxZcr: Float = 0.45,
        minSpeechRms: Float = 0.018
    ) -> VadFrameMetrics {
        let count = frame.count
        guard count > 0 else {
            return VadFrameMetrics(rms: 0, peak: 0, crestFactor: 0, zeroCrossingRate: 0, isClickLike: false)
        }

        var sumSq: Float = 0
        var peak: Float = 0
        var zeroCrossings = 0
        var prev = frame[0]

        for i in 0..<count {
            let s = frame[i]
            sumSq += s * s
            let absS = abs(s)
            if absS > peak {
                peak = absS
            }
            if i > 0 {
                if (prev >= 0 && s < 0) || (prev < 0 && s >= 0) {
                    zeroCrossings += 1
                }
                prev = s
            }
        }

        let rms = sqrt(sumSq / Float(count))
        let crest = rms > 1e-6 ? (peak / rms) : 0
        let zcr = count > 1 ? Float(zeroCrossings) / Float(count - 1) : 0

        // Single-frame mechanical key clicks exhibit extreme crest factor (sharp transient impulse)
        // or pure ultra-high-frequency click noise without sustained speech energy.
        let extremeImpulse = crest >= clickCrestThreshold && rms < (minSpeechRms * 5.0)
        let highFreqTap = crest >= (clickCrestThreshold * 0.72) && zcr > clickMaxZcr
        let isClickLike = extremeImpulse || highFreqTap

        return VadFrameMetrics(
            rms: rms,
            peak: peak,
            crestFactor: crest,
            zeroCrossingRate: zcr,
            isClickLike: isClickLike
        )
    }

    /// Encodes normalized mono Float32 samples `[-1.0, 1.0]` as a 16-bit PCM RIFF/WAVE file.
    static func encodePcm16MonoWav(floatSamples: [Float], sampleRate: UInt32 = 16_000) -> Data {
        var pcm16 = [Int16](repeating: 0, count: floatSamples.count)
        for i in 0..<floatSamples.count {
            let clamped = max(-1.0 as Float, min(1.0 as Float, floatSamples[i]))
            let scaled = clamped * 32767.0
            pcm16[i] = Int16(scaled.rounded())
        }
        return encodePcm16MonoWav(samples: pcm16, sampleRate: sampleRate)
    }

    static func encodePcm16MonoWav(samples: [Int16], sampleRate: UInt32 = 16_000) -> Data {
        let numChannels: UInt16 = 1
        let bitsPerSample: UInt16 = 16
        let byteRate: UInt32 = sampleRate * UInt32(numChannels) * UInt32(bitsPerSample / 8)
        let blockAlign: UInt16 = numChannels * (bitsPerSample / 8)
        let dataByteCount = UInt32(samples.count * 2)
        let riffChunkSize = 36 + dataByteCount

        var data = Data(capacity: Int(44 + dataByteCount))
        data.append(contentsOf: [0x52, 0x49, 0x46, 0x46]) // "RIFF"
        appendLittleEndian(&data, riffChunkSize)
        data.append(contentsOf: [0x57, 0x41, 0x56, 0x45]) // "WAVE"
        data.append(contentsOf: [0x66, 0x6D, 0x74, 0x20]) // "fmt "
        appendLittleEndian(&data, UInt32(16))             // PCM subchunk size
        appendLittleEndian(&data, UInt16(1))              // PCM format = 1
        appendLittleEndian(&data, numChannels)
        appendLittleEndian(&data, sampleRate)
        appendLittleEndian(&data, byteRate)
        appendLittleEndian(&data, blockAlign)
        appendLittleEndian(&data, bitsPerSample)
        data.append(contentsOf: [0x64, 0x61, 0x74, 0x61]) // "data"
        appendLittleEndian(&data, dataByteCount)

        samples.withUnsafeBufferPointer { ptr in
            if let base = ptr.baseAddress {
                let raw = UnsafeRawBufferPointer(start: base, count: samples.count * 2)
                data.append(contentsOf: raw)
            }
        }
        return data
    }

    private static func appendLittleEndian<T: FixedWidthInteger>(_ data: inout Data, _ value: T) {
        var le = value.littleEndian
        withUnsafeBytes(of: &le) { bytes in
            data.append(contentsOf: bytes)
        }
    }
}
