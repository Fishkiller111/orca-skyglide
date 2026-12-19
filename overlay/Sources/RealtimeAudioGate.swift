#if canImport(CoreAudio)
import CoreAudio
#endif
import Foundation

/// Single 2nd-order Direct Form II Transposed biquad high-pass filter section.
private struct BiquadHighPassSection {
    private let b0: Double
    private let b1: Double
    private let b2: Double
    private let a1: Double
    private let a2: Double

    private var z1: Double = 0
    private var z2: Double = 0

    init(sampleRate: Double, cutoffHz: Double, q: Double) {
        let safeRate = max(1_000.0, sampleRate)
        let clampedCutoff = min(max(10.0, cutoffHz), safeRate * 0.45)
        let safeQ = max(0.1, q)

        let w0 = 2.0 * Double.pi * clampedCutoff / safeRate
        let cosW0 = cos(w0)
        let sinW0 = sin(w0)
        let alpha = sinW0 / (2.0 * safeQ)

        let rawB0 = (1.0 + cosW0) * 0.5
        let rawB1 = -(1.0 + cosW0)
        let rawB2 = (1.0 + cosW0) * 0.5
        let rawA0 = 1.0 + alpha
        let rawA1 = -2.0 * cosW0
        let rawA2 = 1.0 - alpha

        self.b0 = rawB0 / rawA0
        self.b1 = rawB1 / rawA0
        self.b2 = rawB2 / rawA0
        self.a1 = rawA1 / rawA0
        self.a2 = rawA2 / rawA0
    }

    mutating func process(_ x: Double) -> Double {
        let y = b0 * x + z1
        z1 = b1 * x - a1 * y + z2
        z2 = b2 * x - a2 * y
        return y
    }

    mutating func reset() {
        z1 = 0
        z2 = 0
    }
}

/// Pure-Swift 4th-order Butterworth biquad high-pass filter (default 100 Hz).
/// Strongly attenuates 50/60 Hz AC hum, fan rumble, and desk thumps (~-24 dB at 50 Hz)
/// while remaining flat (>99.9%) across the human speech band (>= 250 Hz).
final class HighPassFilter100Hz {
    let sampleRate: Double
    let cutoffHz: Double

    // 4th-order Butterworth Q factors: 1 / (2 * cos(pi/8)) and 1 / (2 * cos(3*pi/8))
    private var stage1: BiquadHighPassSection
    private var stage2: BiquadHighPassSection

    init(sampleRate: Double, cutoffHz: Double = 100.0) {
        self.sampleRate = max(1_000.0, sampleRate)
        self.cutoffHz = cutoffHz
        self.stage1 = BiquadHighPassSection(sampleRate: self.sampleRate, cutoffHz: cutoffHz, q: 0.541196100146197)
        self.stage2 = BiquadHighPassSection(sampleRate: self.sampleRate, cutoffHz: cutoffHz, q: 1.3065629648763766)
    }

    func process(_ samples: [Float]) -> [Float] {
        guard !samples.isEmpty else { return [] }
        var out = [Float](repeating: 0, count: samples.count)
        for i in 0..<samples.count {
            let s1 = stage1.process(Double(samples[i]))
            let s2 = stage2.process(s1)
            out[i] = Float(s2)
        }
        return out
    }

    func reset() {
        stage1.reset()
        stage2.reset()
    }
}

/// Classification of the host's default audio output device for acoustic echo guarding.
struct AudioOutputDeviceInfo: Sendable, Equatable {
    let name: String
    let transportType: String
    let isHeadset: Bool

    /// Speaker setups (Mac mini speaker, MacBook speakers, monitor HDMI/DP speakers, unknown)
    /// require playback-synchronized echo gating (`true`); isolated headsets/headphones have low bleed.
    var recommendedEchoGuard: Bool { !isHeadset }

    static let transportBuiltIn: UInt32 = 0x626C746E      // 'bltn'
    static let transportBluetooth: UInt32 = 0x626C7565    // 'blue'
    static let transportBluetoothLE: UInt32 = 0x626C6561  // 'blea'
    static let transportUSB: UInt32 = 0x75736220          // 'usb '
    static let transportHDMI: UInt32 = 0x68646D69         // 'hdmi'
    static let transportDisplayPort: UInt32 = 0x64707274  // 'dprt'
    static let transportAirPlay: UInt32 = 0x61697270      // 'airp'
    static let transportVirtual: UInt32 = 0x76697274      // 'virt'

    static let dataSourceHeadphones: UInt32 = 0x6864706E  // 'hdpn'
    static let dataSourceInternalSpeaker: UInt32 = 0x6973706B // 'ispk'

    static func transportName(_ transportType: UInt32) -> String {
        switch transportType {
        case transportBuiltIn: return "built-in"
        case transportBluetooth: return "bluetooth"
        case transportBluetoothLE: return "bluetooth-le"
        case transportUSB: return "usb"
        case transportHDMI: return "hdmi"
        case transportDisplayPort: return "displayport"
        case transportAirPlay: return "airplay"
        case transportVirtual: return "virtual"
        default: return "unknown"
        }
    }

    /// Pure deterministic classifier so speaker vs headset heuristics are unit-testable.
    /// Defaults to speaker mode (`isHeadset = false`, `recommendedEchoGuard = true`) whenever ambiguous.
    static func classify(name: String, transportType: UInt32, dataSource: UInt32? = nil) -> AudioOutputDeviceInfo {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let displayName = trimmed.isEmpty ? "Unknown Output" : trimmed
        let lower = displayName.lowercased()
        let transportLabel = transportName(transportType)

        let speakerKeywords = [
            "speaker", "扬声器", "音箱", "soundbar", "homepod", "sonos",
            "marshall", "soundlink", "monitor", "display"
        ]
        let headsetKeywords = [
            "headphone", "headset", "airpods", "earpods", "earphone",
            "earbud", "buds", "beats", "wh-1000", "wf-1000", "qc35",
            "qc45", "耳机", "耳麦"
        ]

        let hasSpeakerKeyword = speakerKeywords.contains { lower.contains($0) }
        let hasHeadsetKeyword = headsetKeywords.contains { lower.contains($0) }

        let isHeadset: Bool
        if hasSpeakerKeyword && !hasHeadsetKeyword {
            isHeadset = false
        } else if dataSource == dataSourceHeadphones {
            isHeadset = true
        } else if hasHeadsetKeyword {
            isHeadset = true
        } else if transportType == transportBluetooth || transportType == transportBluetoothLE {
            isHeadset = true
        } else {
            isHeadset = false
        }

        return AudioOutputDeviceInfo(
            name: displayName,
            transportType: transportLabel,
            isHeadset: isHeadset
        )
    }
}

/// Inspects CoreAudio's default output device to auto-detect isolated headsets vs open speakers.
enum AudioOutputDeviceDetector {
    static func detectDefaultOutput() -> AudioOutputDeviceInfo {
        #if canImport(CoreAudio)
        var deviceID = AudioDeviceID(kAudioObjectUnknown)
        var propSize = UInt32(MemoryLayout<AudioDeviceID>.size)
        var defaultOutAddress = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDefaultOutputDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )

        let status = AudioObjectGetPropertyData(
            AudioObjectID(kAudioObjectSystemObject),
            &defaultOutAddress,
            0,
            nil,
            &propSize,
            &deviceID
        )
        guard status == noErr, deviceID != kAudioObjectUnknown else {
            return AudioOutputDeviceInfo(name: "Unknown Speaker", transportType: "unknown", isHeadset: false)
        }

        // Device name
        var nameValue: Unmanaged<CFString>?
        var nameSize = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
        var nameAddress = AudioObjectPropertyAddress(
            mSelector: kAudioObjectPropertyName,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        let deviceName: String
        if AudioObjectGetPropertyData(deviceID, &nameAddress, 0, nil, &nameSize, &nameValue) == noErr,
           let cfStr = nameValue?.takeRetainedValue() {
            deviceName = cfStr as String
        } else {
            deviceName = "Default Output"
        }

        // Transport type
        var transportType: UInt32 = 0
        var transportSize = UInt32(MemoryLayout<UInt32>.size)
        var transportAddress = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyTransportType,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        _ = AudioObjectGetPropertyData(deviceID, &transportAddress, 0, nil, &transportSize, &transportType)

        // Optional output data source (distinguishes wired 3.5mm 'hdpn' vs built-in 'ispk')
        var dataSource: UInt32 = 0
        var dataSourceSize = UInt32(MemoryLayout<UInt32>.size)
        var dataSourceAddress = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyDataSource,
            mScope: kAudioDevicePropertyScopeOutput,
            mElement: kAudioObjectPropertyElementMain
        )
        let hasDataSource = AudioObjectHasProperty(deviceID, &dataSourceAddress)
            && AudioObjectGetPropertyData(deviceID, &dataSourceAddress, 0, nil, &dataSourceSize, &dataSource) == noErr

        return AudioOutputDeviceInfo.classify(
            name: deviceName,
            transportType: transportType,
            dataSource: hasDataSource ? dataSource : nil
        )
        #else
        return AudioOutputDeviceInfo(name: "Default Speaker", transportType: "unknown", isHeadset: false)
        #endif
    }
}

/// Configuration for `RealtimeAudioGate`.
struct RealtimeAudioGateConfig: Sendable, Equatable {
    /// Minimum RMS energy for an incoming server PCM16 frame to count as real audible AI speech
    /// (prevents continuous all-zero idle frames from `gpt-live-1.1` from triggering echo gating).
    static let audibleOutputRmsThreshold: Float = 0.0035
    /// Minimum peak PCM16 magnitude (out of 32767) to count as real audible AI speech.
    static let audibleOutputPeakThreshold: Int16 = 120
    /// Smooth hold window across brief inter-syllable dips while audible AI speech is playing.
    static let audibleOutputHoldSeconds: TimeInterval = 0.220
    /// Minimum echo envelope floor required for barge-in when audible playback is not confirmed.
    static let minEchoEnvForBargeIn: Float = 0.0015

    var sampleRate: Int = 24_000
    var frameDurationMs: Int = 32
    var highPassCutoffHz: Double = 100.0

    var calibrationDurationMs: Int = 250
    var preRollDurationMs: Int = 280
    var hangTailDurationMs: Int = 500
    var postHangSilenceDurationMs: Int = 700
    /// Crisp post-playback room-reverb tail (160 ms replaces sluggish 500 ms dead-zone).
    var echoReverbTailSeconds: TimeInterval = 0.160

    var onsetConsecutiveFrames: Int = 2
    var minOpenRms: Float = 0.014
    var openMultiplier: Float = 2.8
    var minCloseRms: Float = 0.008
    var closeMultiplier: Float = 1.8

    var initialNoiseFloorRms: Float = 0.004
    var minNoiseFloorRms: Float = 0.0008
    var maxNoiseFloorRms: Float = 0.045
    var noiseFloorAlpha: Float = 0.04

    /// Default `true` so separate speaker + desk USB mic setups never self-interrupt.
    var speakerEchoGuard: Bool = true
    /// Enables real-time playback-envelope echo coupling + dual-path human voice barge-in.
    var doubleTalkBargeInEnabled: Bool = true

    /// Acoustic decay horizon (ms) for `echoEnvelope` (~-20 dB decay across 120 ms).
    var echoEnvelopeDecayMs: Double = 120.0
    /// Initial conservative speaker-to-mic room coupling gain prior.
    var initialEchoGain: Float = 0.55
    var minEchoGain: Float = 0.08
    var maxEchoGain: Float = 1.40
    /// Asymmetric learning rates: slow upward (only when stable) so voice spikes never inflate `echoGain`.
    var echoGainUpAlpha: Float = 0.06
    var echoGainDownAlpha: Float = 0.18
    var echoGainUpMaxRatio: Float = 1.35
    var minEchoEnvelopeForAdaptation: Float = 0.015

    /// Path A — Talking Over AI (Double-Talk): 3 consecutive frames (~96 ms).
    var bargeInEchoMultiplier: Float = 1.55
    var bargeInNoiseMultiplier: Float = 3.0
    var bargeInMinMicRms: Float = 0.024
    var bargeInExcessNoiseMultiplier: Float = 2.2
    var bargeInMinExcessRms: Float = 0.016
    var bargeInDoubleTalkConsecutiveFrames: Int = 3

    /// Path B — Talking During AI's Natural Clause Pause: 2 consecutive frames (~64 ms).
    var clausePauseMaxEchoEnvelope: Float = 0.012
    var clausePauseNoiseMultiplier: Float = 2.6
    var clausePauseMinMicRms: Float = 0.018
    var clausePauseConsecutiveFrames: Int = 2

    /// When `true`, outputs digital zero silence frames during the 700 ms post-hang
    /// server-VAD-commit window and pauses forwarding during idle silence / echo blocking.
    var throttleIdleSilence: Bool = true

    /// When `true` (e.g. `gpt-live-1.1` `/v1/live/sessions`), preserves strict 1:1 sample count
    /// at 1.0× playback speed by emitting equal-length digital zero silence frames whenever the
    /// noise gate is closed or speaker echo is blocked (ZERO dropped frames, ZERO pre-roll bursts).
    var continuousStream: Bool = false

    init() {}

    var frameSize: Int {
        max(128, Int((Double(max(8_000, sampleRate)) * Double(max(10, frameDurationMs)) / 1000.0).rounded()))
    }

    var calibrationFrameCount: Int {
        max(1, Int(ceil(Double(max(0, calibrationDurationMs)) / Double(max(10, frameDurationMs)))))
    }

    var preRollFrameCount: Int {
        max(1, Int(ceil(Double(max(0, preRollDurationMs)) / Double(max(10, frameDurationMs)))))
    }

    var hangTailFrameCount: Int {
        max(1, Int(ceil(Double(max(0, hangTailDurationMs)) / Double(max(10, frameDurationMs)))))
    }

    var postHangSilenceFrameCount: Int {
        max(0, Int(ceil(Double(max(0, postHangSilenceDurationMs)) / Double(max(10, frameDurationMs)))))
    }
}

/// High-level gate action returned alongside frame telemetry in `RealtimeGateOutput`.
enum RealtimeGateAction: Sendable, Equatable {
    /// Quiet-gated or speaker-echo-blocked; no live speech forwarded.
    case silenced
    /// Gate is open (or emitting post-hang commit silence) and forwarding audio.
    case passThrough
    /// Human voice broke through active speaker playback (double-talk or clause pause).
    /// Carries the 280 ms rolling pre-roll + triggering speech frames encoded as PCM16 LE.
    case bargeIn(flushedPcm16: Data)
}

/// Result of processing an audio buffer through `RealtimeAudioGate`.
struct RealtimeGateOutput: Sendable {
    /// High-level gate decision (`.silenced`, `.passThrough`, or `.bargeIn(flushedPcm16:)`).
    let action: RealtimeGateAction
    /// Processed Float32 samples ready for PCM16 encoding.
    /// Contains live speech (plus flushed pre-roll on normal onset), digital zeros during the
    /// post-hang server-VAD-commit window, post-barge-in trailing frames (never duplicating
    /// `bargeInPcm16`), or empty when idle/echo-blocked and throttled.
    let outputSamples: [Float]
    /// High-pass filtered input RMS of the latest analyzed frame.
    let inputRms: Float
    /// RMS of emitted audio (strictly `0.0` when closed or echo-blocked without barge-in).
    let outputRms: Float
    /// Whether the adaptive noise gate is currently open.
    let isGateOpen: Bool
    /// Whether playback-synchronized speaker echo guarding is currently blocking mic audio.
    let isEchoBlocked: Bool
    /// `true` on the frame where speech onset or barge-in opened the gate.
    let didOpenGate: Bool
    /// `true` when double-talk or clause-pause voice barge-in triggered on this call.
    let didTriggerBargeIn: Bool
    /// Non-nil PCM16 LE pre-roll + triggering speech buffer when `didTriggerBargeIn == true`.
    let bargeInPcm16: Data?
    /// Current adapted ambient noise floor RMS.
    let noiseFloorRms: Float
    /// Current fast-attack / 120 ms acoustic-decay speaker playback envelope.
    let echoEnvelope: Float
    /// Current asymmetric-adapted speaker-to-mic room coupling gain.
    let echoGain: Float
    /// Predicted speaker echo RMS (`echoEnvelope * echoGain`) on the latest gated frame.
    let predictedEcho: Float
}

/// Deterministic, zero-dependency pure-Swift audio preprocessor for Cloud Realtime voice:
/// 1. 100 Hz 4th-order Butterworth biquad high-pass filter (removes AC hum, fan rumble, desk thumps)
/// 2. Adaptive ambient noise-floor tracker + hysteresis noise gate with 280 ms pre-roll & 500 ms hang tail
/// 3. Playback-envelope speaker echo coupling model + dual-path natural double-talk & clause-pause barge-in
///    with crisp 160 ms post-playback tail & instant pre-roll flush
final class RealtimeAudioGate: @unchecked Sendable {
    private let lock = NSLock()
    let config: RealtimeAudioGateConfig

    private let hpf: HighPassFilter100Hz
    private var pendingSamples: [Float] = []

    private var isCalibrating: Bool = true
    private var calibrationRmsValues: [Float] = []
    private var _noiseFloorRms: Float

    private var _isGateOpen: Bool = false
    private var preRollRing: [[Float]] = []
    private var onsetCandidateFrames: [[Float]] = []
    private var hangRemainingFrames: Int = 0
    private var postHangSilenceRemainingFrames: Int = 0

    private var _speakerEchoGuard: Bool
    private var _activePlaybackBuffers: Int = 0
    private var _forcedPlaybackActive: Bool = false
    private var _audiblePlaybackActive: Bool = false
    private var _playbackEndedAt: TimeInterval? = nil

    // Playback-envelope echo model & double-talk barge-in state
    private var _echoEnvelope: Float = 0.0
    private var _echoGain: Float
    private var _latestPlaybackRms: Float = 0.0
    private var _hasPlaybackEnvelope: Bool = false
    private var wasEchoBlockedOnLastFrame: Bool = false
    private var doubleTalkCandidateFrames: [[Float]] = []
    private var clausePauseCandidateFrames: [[Float]] = []

    init(config: RealtimeAudioGateConfig = RealtimeAudioGateConfig()) {
        self.config = config
        self.hpf = HighPassFilter100Hz(sampleRate: Double(max(8_000, config.sampleRate)), cutoffHz: config.highPassCutoffHz)
        self._noiseFloorRms = Self.clamp(
            config.initialNoiseFloorRms,
            min: config.minNoiseFloorRms,
            max: config.maxNoiseFloorRms
        )
        self._speakerEchoGuard = config.speakerEchoGuard
        self._echoGain = Self.clamp(
            config.initialEchoGain,
            min: config.minEchoGain,
            max: config.maxEchoGain
        )
    }

    convenience init(continuousStream: Bool, sampleRate: Int = 24_000) {
        var cfg = RealtimeAudioGateConfig()
        cfg.sampleRate = sampleRate
        cfg.continuousStream = continuousStream
        self.init(config: cfg)
    }

    var frameSize: Int { config.frameSize }

    var noiseFloorRms: Float {
        lock.lock()
        defer { lock.unlock() }
        return _noiseFloorRms
    }

    var isGateOpen: Bool {
        lock.lock()
        defer { lock.unlock() }
        return _isGateOpen
    }

    var activePlaybackBuffers: Int {
        lock.lock()
        defer { lock.unlock() }
        return _activePlaybackBuffers
    }

    var isPlayingAssistantAudio: Bool {
        lock.lock()
        defer { lock.unlock() }
        return (_activePlaybackBuffers > 0 || _forcedPlaybackActive) && _audiblePlaybackActive
    }

    var audiblePlaybackActive: Bool {
        lock.lock()
        defer { lock.unlock() }
        return _audiblePlaybackActive
    }

    var echoEnvelope: Float {
        lock.lock()
        defer { lock.unlock() }
        return _echoEnvelope
    }

    var echoGain: Float {
        lock.lock()
        defer { lock.unlock() }
        return _echoGain
    }

    var speakerEchoGuard: Bool {
        get {
            lock.lock()
            defer { lock.unlock() }
            return _speakerEchoGuard
        }
        set {
            lock.lock()
            _speakerEchoGuard = newValue
            lock.unlock()
        }
    }

    /// Call right before scheduling an assistant audio buffer onto `AVAudioPlayerNode`.
    /// Passing `initialRms` primes fast-attack echo envelope tracking before acoustic sound hits the mic.
    /// Silent frames (`initialRms < 0.0035` and `isAudible != true`) NEVER activate speaker echo gating
    /// or phantom barge-in when no audible speech is playing.
    func onPlaybackBufferScheduled(initialRms: Float? = nil, isAudible: Bool? = nil) {
        lock.lock()
        let chunkAudible = isAudible ?? (initialRms.map { $0 >= RealtimeAudioGateConfig.audibleOutputRmsThreshold } ?? true)
        _activePlaybackBuffers += 1
        if chunkAudible {
            _audiblePlaybackActive = true
            _playbackEndedAt = nil
        }
        if let rms = initialRms {
            let safeRms = max(0.0, rms)
            _hasPlaybackEnvelope = true
            _latestPlaybackRms = safeRms
            if safeRms > _echoEnvelope {
                _echoEnvelope = safeRms
            }
        }
        lock.unlock()
    }

    /// Updates real-time playback RMS directly (can also be supplied per call in `process(samples:playbackRms:at:)`).
    func updatePlaybackRms(_ rms: Float) {
        lock.lock()
        let safeRms = max(0.0, rms)
        _hasPlaybackEnvelope = true
        _latestPlaybackRms = safeRms
        if safeRms >= RealtimeAudioGateConfig.audibleOutputRmsThreshold && (_activePlaybackBuffers > 0 || _forcedPlaybackActive) {
            _audiblePlaybackActive = true
        }
        lock.unlock()
    }

    /// Call inside `AVAudioPlayerNode`'s `.dataPlayedBack` completion handler.
    func onPlaybackBufferCompleted(at now: TimeInterval = ProcessInfo.processInfo.systemUptime) {
        lock.lock()
        if _activePlaybackBuffers > 0 {
            _activePlaybackBuffers -= 1
        }
        if _activePlaybackBuffers == 0 && !_forcedPlaybackActive {
            if _audiblePlaybackActive {
                _playbackEndedAt = now
            }
            _audiblePlaybackActive = false
            _latestPlaybackRms = 0.0
        }
        lock.unlock()
    }

    /// Explicit assistant playback toggle (useful for tests or external playback state sync).
    func setAssistantPlaybackActive(_ active: Bool, at now: TimeInterval = ProcessInfo.processInfo.systemUptime) {
        lock.lock()
        if active {
            _forcedPlaybackActive = true
            _audiblePlaybackActive = true
            _playbackEndedAt = nil
        } else {
            let wasAudible = _audiblePlaybackActive && (_forcedPlaybackActive || _activePlaybackBuffers > 0)
            _forcedPlaybackActive = false
            _activePlaybackBuffers = 0
            _audiblePlaybackActive = false
            _latestPlaybackRms = 0.0
            if wasAudible {
                _playbackEndedAt = now
            }
        }
        lock.unlock()
    }

    /// Immediately clears active playback tracking AND the post-playback reverb tail
    /// (used on explicit user interrupt, server `audio_clear`, or voice barge-in).
    /// When `resetSpeechGate == false` (default), preserves an already-open live speech gate
    /// so echoed server `audio_clear` events right after voice barge-in never clip user speech.
    func clearPlaybackEchoGuard(resetSpeechGate: Bool = false) {
        lock.lock()
        _activePlaybackBuffers = 0
        _forcedPlaybackActive = false
        _audiblePlaybackActive = false
        _playbackEndedAt = nil
        _echoEnvelope = 0.0
        _latestPlaybackRms = 0.0
        _hasPlaybackEnvelope = false
        wasEchoBlockedOnLastFrame = false
        doubleTalkCandidateFrames.removeAll(keepingCapacity: true)
        clausePauseCandidateFrames.removeAll(keepingCapacity: true)
        if resetSpeechGate || !_isGateOpen {
            _isGateOpen = false
            hangRemainingFrames = 0
            postHangSilenceRemainingFrames = 0
            preRollRing.removeAll(keepingCapacity: true)
            onsetCandidateFrames.removeAll(keepingCapacity: true)
            if resetSpeechGate {
                pendingSamples.removeAll(keepingCapacity: true)
            }
        }
        lock.unlock()
    }

    /// Resets DSP filter and gate state (optionally preserving the learned ambient noise floor & room coupling).
    func reset(preserveNoiseFloor: Bool = false) {
        lock.lock()
        let savedFloor = _noiseFloorRms
        let savedEchoGain = _echoGain
        hpf.reset()
        pendingSamples.removeAll(keepingCapacity: true)
        calibrationRmsValues.removeAll(keepingCapacity: true)
        preRollRing.removeAll(keepingCapacity: true)
        onsetCandidateFrames.removeAll(keepingCapacity: true)
        doubleTalkCandidateFrames.removeAll(keepingCapacity: true)
        clausePauseCandidateFrames.removeAll(keepingCapacity: true)
        _isGateOpen = false
        hangRemainingFrames = 0
        postHangSilenceRemainingFrames = 0
        _activePlaybackBuffers = 0
        _forcedPlaybackActive = false
        _audiblePlaybackActive = false
        _playbackEndedAt = nil
        _echoEnvelope = 0.0
        _latestPlaybackRms = 0.0
        _hasPlaybackEnvelope = false
        wasEchoBlockedOnLastFrame = false
        if preserveNoiseFloor {
            _noiseFloorRms = savedFloor
            _echoGain = savedEchoGain
            isCalibrating = false
        } else {
            _noiseFloorRms = Self.clamp(
                config.initialNoiseFloorRms,
                min: config.minNoiseFloorRms,
                max: config.maxNoiseFloorRms
            )
            _echoGain = Self.clamp(
                config.initialEchoGain,
                min: config.minEchoGain,
                max: config.maxEchoGain
            )
            isCalibrating = true
        }
        lock.unlock()
    }

    func isEchoBlocked(at now: TimeInterval = ProcessInfo.processInfo.systemUptime) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return isEchoBlockedLocked(at: now)
    }

    /// Filters, noise-gates, and echo-guards mono Float32 samples at `config.sampleRate`.
    /// Supply `playbackRms` (from `RealtimeAudioPlaybackQueue.currentPlaybackRms()`) to enable
    /// real-time playback-envelope echo coupling and dual-path double-talk / clause-pause barge-in.
    func process(
        samples: [Float],
        playbackRms: Float? = nil,
        at now: TimeInterval = ProcessInfo.processInfo.systemUptime
    ) -> RealtimeGateOutput {
        lock.lock()
        defer { lock.unlock() }

        if let explicitPlaybackRms = playbackRms {
            _hasPlaybackEnvelope = true
            _latestPlaybackRms = max(0.0, explicitPlaybackRms)
        }

        let initialEchoBlocked = isEchoBlockedLocked(at: now)
        guard !samples.isEmpty else {
            let predicted = _echoEnvelope * _echoGain
            return RealtimeGateOutput(
                action: _isGateOpen ? .passThrough : .silenced,
                outputSamples: [],
                inputRms: 0,
                outputRms: 0,
                isGateOpen: _isGateOpen,
                isEchoBlocked: initialEchoBlocked,
                didOpenGate: false,
                didTriggerBargeIn: false,
                bargeInPcm16: nil,
                noiseFloorRms: _noiseFloorRms,
                echoEnvelope: _echoEnvelope,
                echoGain: _echoGain,
                predictedEcho: predicted
            )
        }

        // Always keep 100 Hz HPF continuous to avoid phase/step transients on gate transitions.
        let filtered = hpf.process(samples)
        pendingSamples.append(contentsOf: filtered)

        let fSize = config.frameSize
        let preRollMax = config.preRollFrameCount
        let hangMax = config.hangTailFrameCount
        let postHangMax = config.postHangSilenceFrameCount
        let calMax = config.calibrationFrameCount
        let onsetMin = max(1, config.onsetConsecutiveFrames)
        let doubleTalkMin = max(1, config.bargeInDoubleTalkConsecutiveFrames)
        let clausePauseMin = max(1, config.clausePauseConsecutiveFrames)

        var emittedSamples: [Float] = []
        var bargeInFlushedSamples: [Float] = []
        var bargeInPcm16: Data? = nil
        var didTriggerBargeIn = false
        var latestInputRms: Float = 0
        var latestPredictedEcho: Float = _echoEnvelope * _echoGain
        var didOpenGate = false
        var offset = 0

        while pendingSamples.count - offset >= fSize {
            let frame = Array(pendingSamples[offset..<(offset + fSize)])
            offset += fSize
            let frameRms = Self.computeRms(frame)
            latestInputRms = frameRms

            let playingHardwareNow = (_activePlaybackBuffers > 0 || _forcedPlaybackActive) && _audiblePlaybackActive
            if playingHardwareNow {
                if _hasPlaybackEnvelope {
                    updateEchoEnvelopeLocked(playbackRms: _latestPlaybackRms)
                }
            } else {
                // During post-playback tail or idle, speaker emits no new energy -> decay envelope smoothly.
                updateEchoEnvelopeLocked(playbackRms: 0.0)
            }

            let frameEchoBlocked = isEchoBlockedLocked(at: now)
            if frameEchoBlocked {
                wasEchoBlockedOnLastFrame = true
                _isGateOpen = false
                hangRemainingFrames = 0
                postHangSilenceRemainingFrames = 0
                onsetCandidateFrames.removeAll(keepingCapacity: true)

                let canEvaluateBargeIn = config.doubleTalkBargeInEnabled
                    && _hasPlaybackEnvelope
                    && playingHardwareNow
                    && (_audiblePlaybackActive || _echoEnvelope >= RealtimeAudioGateConfig.minEchoEnvForBargeIn)

                if canEvaluateBargeIn {
                    let predictedEcho = _echoEnvelope * _echoGain
                    latestPredictedEcho = predictedEcho

                    // Path A — Talking Over AI (Double-Talk)
                    let pathAThreshold = max(
                        predictedEcho * config.bargeInEchoMultiplier,
                        _noiseFloorRms * config.bargeInNoiseMultiplier,
                        config.bargeInMinMicRms
                    )
                    let excessEnergy = frameRms - predictedEcho
                    let pathAExcessThreshold = max(
                        _noiseFloorRms * config.bargeInExcessNoiseMultiplier,
                        config.bargeInMinExcessRms
                    )
                    let isDoubleTalkFrame = frameRms > pathAThreshold && excessEnergy > pathAExcessThreshold

                    // Path B — Talking During AI's Natural Clause Pause
                    let pathBThreshold = max(
                        _noiseFloorRms * config.clausePauseNoiseMultiplier,
                        config.clausePauseMinMicRms
                    )
                    let isClausePauseFrame = _echoEnvelope < config.clausePauseMaxEchoEnvelope
                        && frameRms > pathBThreshold

                    if isDoubleTalkFrame {
                        doubleTalkCandidateFrames.append(frame)
                    } else {
                        doubleTalkCandidateFrames.removeAll(keepingCapacity: true)
                    }

                    if isClausePauseFrame {
                        clausePauseCandidateFrames.append(frame)
                    } else {
                        clausePauseCandidateFrames.removeAll(keepingCapacity: true)
                    }

                    let triggeredPathA = doubleTalkCandidateFrames.count >= doubleTalkMin
                    let triggeredPathB = clausePauseCandidateFrames.count >= clausePauseMin

                    if triggeredPathA || triggeredPathB {
                        // Instant Voice Barge-In:
                        // - Turn-based mode flushes 280 ms rolling pre-roll + triggering speech frames.
                        // - Continuous 1.0x mode emits the triggering frame (1:1 sample clock conservation)
                        //   so no stale pre-barge-in zeros or duplicate echo pre-roll drift the clock.
                        let flushed: [Float]
                        if config.continuousStream {
                            flushed = frame
                        } else {
                            let winningCandidates = (doubleTalkCandidateFrames.count >= clausePauseCandidateFrames.count)
                                ? doubleTalkCandidateFrames
                                : clausePauseCandidateFrames

                            var combined: [Float] = []
                            combined.reserveCapacity((preRollRing.count + winningCandidates.count) * fSize)
                            for pre in preRollRing {
                                combined.append(contentsOf: pre)
                            }
                            for cand in winningCandidates {
                                combined.append(contentsOf: cand)
                            }
                            flushed = combined
                        }

                        emittedSamples.removeAll(keepingCapacity: true)
                        didTriggerBargeIn = true
                        bargeInFlushedSamples = flushed
                        bargeInPcm16 = Self.encodeFloat32ToPcm16Data(flushed)

                        // Clear echo guard immediately and open speech gate for continuous live streaming.
                        _activePlaybackBuffers = 0
                        _forcedPlaybackActive = false
                        _audiblePlaybackActive = false
                        _playbackEndedAt = nil
                        _echoEnvelope = 0.0
                        _latestPlaybackRms = 0.0
                        _hasPlaybackEnvelope = false
                        wasEchoBlockedOnLastFrame = false
                        isCalibrating = false
                        calibrationRmsValues.removeAll(keepingCapacity: false)
                        _isGateOpen = true
                        didOpenGate = true
                        hangRemainingFrames = hangMax
                        postHangSilenceRemainingFrames = 0
                        preRollRing.removeAll(keepingCapacity: true)
                        doubleTalkCandidateFrames.removeAll(keepingCapacity: true)
                        clausePauseCandidateFrames.removeAll(keepingCapacity: true)
                        onsetCandidateFrames.removeAll(keepingCapacity: true)
                        continue
                    }

                    let isInterruptCandidate = isDoubleTalkFrame || isClausePauseFrame

                    // Asymmetric adaptive room coupling gain: ONLY adapt when speaker is clearly audible
                    // AND user is NOT currently interrupting so human voice spikes NEVER inflate `echoGain`.
                    if _echoEnvelope >= config.minEchoEnvelopeForAdaptation && !isInterruptCandidate {
                        let coupling = frameRms / max(_echoEnvelope, 0.005)
                        if coupling < _echoGain {
                            let alpha = config.echoGainDownAlpha
                            _echoGain = Self.clamp(
                                _echoGain * (1.0 - alpha) + coupling * alpha,
                                min: config.minEchoGain,
                                max: config.maxEchoGain
                            )
                        } else if coupling < _echoGain * config.echoGainUpMaxRatio {
                            let alpha = config.echoGainUpAlpha
                            _echoGain = Self.clamp(
                                _echoGain * (1.0 - alpha) + coupling * alpha,
                                min: config.minEchoGain,
                                max: config.maxEchoGain
                            )
                        }
                    }

                    // Maintain rolling 280 ms pre-roll while gated (ONLY flushed if barge-in triggers!).
                    if !isInterruptCandidate {
                        preRollRing.append(frame)
                        if preRollRing.count > preRollMax {
                            preRollRing.removeFirst(preRollRing.count - preRollMax)
                        }
                    }
                } else {
                    // Legacy conservative echo block or post-playback reverb tail.
                    preRollRing.removeAll(keepingCapacity: true)
                    doubleTalkCandidateFrames.removeAll(keepingCapacity: true)
                    clausePauseCandidateFrames.removeAll(keepingCapacity: true)
                }

                if config.continuousStream || !config.throttleIdleSilence {
                    emittedSamples.append(contentsOf: repeatElement(Float(0), count: fSize))
                }
                continue
            }

            // Not echo-blocked: if tail just expired naturally without barge-in, drop gated speaker-echo pre-roll
            // so gated pre-roll is ONLY flushed when barge-in triggers.
            if wasEchoBlockedOnLastFrame {
                wasEchoBlockedOnLastFrame = false
                preRollRing.removeAll(keepingCapacity: true)
            }
            if !doubleTalkCandidateFrames.isEmpty {
                doubleTalkCandidateFrames.removeAll(keepingCapacity: true)
            }
            if !clausePauseCandidateFrames.isEmpty {
                clausePauseCandidateFrames.removeAll(keepingCapacity: true)
            }
            latestPredictedEcho = _echoEnvelope * _echoGain

            let openThreshold = max(_noiseFloorRms * config.openMultiplier, config.minOpenRms)
            let closeThreshold = max(_noiseFloorRms * config.closeMultiplier, config.minCloseRms)

            if !_isGateOpen {
                if frameRms > openThreshold {
                    onsetCandidateFrames.append(frame)
                    if onsetCandidateFrames.count >= onsetMin {
                        // Sustained speech onset: finish calibration early if needed, flush pre-roll + candidates!
                        isCalibrating = false
                        calibrationRmsValues.removeAll(keepingCapacity: false)
                        _isGateOpen = true
                        didOpenGate = true
                        hangRemainingFrames = hangMax
                        postHangSilenceRemainingFrames = 0

                        if config.continuousStream {
                            // Continuous 1.0x stream: emit exact 1:1 frame count without duplicating
                            // already-transmitted silent frames into the server's real-time clock.
                            emittedSamples.append(contentsOf: frame)
                        } else {
                            for pre in preRollRing {
                                emittedSamples.append(contentsOf: pre)
                            }
                            for cand in onsetCandidateFrames {
                                emittedSamples.append(contentsOf: cand)
                            }
                        }
                        preRollRing.removeAll(keepingCapacity: true)
                        onsetCandidateFrames.removeAll(keepingCapacity: true)
                    } else {
                        emitClosedSilenceIfNeeded(into: &emittedSamples, frameSize: fSize)
                    }
                } else {
                    // Discard isolated single-frame click spikes so they never poison pre-roll or noise floor.
                    onsetCandidateFrames.removeAll(keepingCapacity: true)

                    preRollRing.append(frame)
                    if preRollRing.count > preRollMax {
                        preRollRing.removeFirst(preRollRing.count - preRollMax)
                    }

                    if isCalibrating {
                        calibrationRmsValues.append(min(frameRms, config.maxNoiseFloorRms))
                        if calibrationRmsValues.count >= calMax {
                            let sorted = calibrationRmsValues.sorted()
                            let idx = min(sorted.count - 1, max(0, (sorted.count * 3) / 5))
                            _noiseFloorRms = Self.clamp(
                                sorted[idx],
                                min: config.minNoiseFloorRms,
                                max: config.maxNoiseFloorRms
                            )
                            calibrationRmsValues.removeAll(keepingCapacity: false)
                            isCalibrating = false
                        }
                    } else {
                        let alpha = config.noiseFloorAlpha
                        let updated = _noiseFloorRms * (1.0 - alpha) + frameRms * alpha
                        _noiseFloorRms = Self.clamp(
                            updated,
                            min: config.minNoiseFloorRms,
                            max: config.maxNoiseFloorRms
                        )
                    }

                    emitClosedSilenceIfNeeded(into: &emittedSamples, frameSize: fSize)
                }
            } else {
                // Gate is OPEN: pass filtered speech & natural hang tail cleanly.
                emittedSamples.append(contentsOf: frame)

                if frameRms > closeThreshold {
                    hangRemainingFrames = hangMax
                } else {
                    if hangRemainingFrames > 0 {
                        hangRemainingFrames -= 1
                    }
                    if hangRemainingFrames == 0 {
                        _isGateOpen = false
                        postHangSilenceRemainingFrames = postHangMax
                    }
                }
            }
        }

        if offset > 0 {
            pendingSamples.removeFirst(offset)
        }

        let finalEchoBlocked = isEchoBlockedLocked(at: now)
        let action: RealtimeGateAction
        let outputRms: Float
        if didTriggerBargeIn, let pcm16 = bargeInPcm16 {
            action = .bargeIn(flushedPcm16: pcm16)
            outputRms = Self.computeRms(emittedSamples.isEmpty ? bargeInFlushedSamples : emittedSamples)
        } else if !emittedSamples.isEmpty {
            action = .passThrough
            outputRms = Self.computeRms(emittedSamples)
        } else {
            action = .silenced
            outputRms = 0.0
        }

        return RealtimeGateOutput(
            action: action,
            outputSamples: emittedSamples,
            inputRms: latestInputRms,
            outputRms: outputRms,
            isGateOpen: _isGateOpen,
            isEchoBlocked: finalEchoBlocked,
            didOpenGate: didOpenGate,
            didTriggerBargeIn: didTriggerBargeIn,
            bargeInPcm16: bargeInPcm16,
            noiseFloorRms: _noiseFloorRms,
            echoEnvelope: _echoEnvelope,
            echoGain: _echoGain,
            predictedEcho: latestPredictedEcho
        )
    }

    private func updateEchoEnvelopeLocked(playbackRms: Float) {
        let clampedRms = max(0.0, playbackRms)
        if clampedRms >= _echoEnvelope {
            // Fast attack: rises instantaneously with speaker energy ahead of acoustic propagation.
            _echoEnvelope = clampedRms
        } else {
            // 120 ms acoustic decay (-20 dB over echoEnvelopeDecayMs: exp(-dt * ln(10) / decayMs)).
            let dtMs = Double(max(10, config.frameDurationMs))
            let decayMs = max(20.0, config.echoEnvelopeDecayMs)
            let decayFactor = Float(exp(-dtMs * 2.302585092994046 / decayMs))
            _echoEnvelope = max(clampedRms, _echoEnvelope * decayFactor)
            if _echoEnvelope < 1e-6 {
                _echoEnvelope = 0.0
            }
        }
    }

    private func emitClosedSilenceIfNeeded(into out: inout [Float], frameSize: Int) {
        if config.continuousStream {
            if postHangSilenceRemainingFrames > 0 {
                postHangSilenceRemainingFrames -= 1
            }
            out.append(contentsOf: repeatElement(Float(0), count: frameSize))
        } else if postHangSilenceRemainingFrames > 0 {
            postHangSilenceRemainingFrames -= 1
            out.append(contentsOf: repeatElement(Float(0), count: frameSize))
        } else if !config.throttleIdleSilence {
            out.append(contentsOf: repeatElement(Float(0), count: frameSize))
        }
    }

    private func isEchoBlockedLocked(at now: TimeInterval) -> Bool {
        guard _speakerEchoGuard else { return false }
        if (_activePlaybackBuffers > 0 || _forcedPlaybackActive) && _audiblePlaybackActive {
            return true
        }
        if let endedAt = _playbackEndedAt {
            if (now - endedAt) < config.echoReverbTailSeconds {
                return true
            }
            _playbackEndedAt = nil
        }
        return false
    }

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

    static func computeRms(_ samples: [Float]) -> Float {
        guard !samples.isEmpty else { return 0 }
        var sumSq: Double = 0
        for s in samples {
            sumSq += Double(s) * Double(s)
        }
        return Float(sqrt(sumSq / Double(samples.count)))
    }

    private static func clamp(_ value: Float, min lo: Float, max hi: Float) -> Float {
        Swift.min(hi, Swift.max(lo, value))
    }
}
