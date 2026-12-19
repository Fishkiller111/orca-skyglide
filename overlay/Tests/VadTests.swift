import Foundation

private func fail(_ message: String) -> Never {
    fputs("[VadTests] FAIL: \(message)\n", stderr)
    exit(1)
}

private func assertTrue(_ condition: Bool, _ message: String) {
    if !condition {
        fail(message)
    }
}

private func sineFrame(
    frameSize: Int = 512,
    amplitude: Float,
    frequencyHz: Float = 320.0,
    sampleRate: Float = 16_000.0,
    phaseOffset: Int = 0
) -> [Float] {
    var out = [Float](repeating: 0, count: frameSize)
    for i in 0..<frameSize {
        let t = Float(i + phaseOffset) / sampleRate
        out[i] = amplitude * sin(2.0 * Float.pi * frequencyHz * t)
    }
    return out
}

private func steadyNoiseFrame(frameSize: Int = 512, amplitude: Float, seed: UInt64) -> [Float] {
    var out = [Float](repeating: 0, count: frameSize)
    var x = seed == 0 ? 0x9E3779B97F4A7C15 : seed
    for i in 0..<frameSize {
        x ^= x >> 12
        x ^= x << 25
        x ^= x >> 27
        let v = Float(Double(x & 0xFFFF) / 32768.0 - 1.0)
        out[i] = v * amplitude
    }
    return out
}

private func singleClickFrame(frameSize: Int = 512, spikeAmplitude: Float = 0.65) -> [Float] {
    var out = [Float](repeating: 0.001, count: frameSize)
    // Ultra-sharp 2-sample mechanical key click impulse
    out[120] = spikeAmplitude
    out[121] = -spikeAmplitude * 0.8
    return out
}

private func parseWavInt16Samples(_ wav: Data) -> (sampleRate: UInt32, channels: UInt16, bitsPerSample: UInt16, samples: [Int16]) {
    assertTrue(wav.count >= 44, "WAV data shorter than 44-byte header: \(wav.count)")
    let riff = String(data: wav.subdata(in: 0..<4), encoding: .ascii)
    let wave = String(data: wav.subdata(in: 8..<12), encoding: .ascii)
    let fmt = String(data: wav.subdata(in: 12..<16), encoding: .ascii)
    let dataTag = String(data: wav.subdata(in: 36..<40), encoding: .ascii)
    assertTrue(riff == "RIFF", "Expected RIFF header, got \(riff ?? "nil")")
    assertTrue(wave == "WAVE", "Expected WAVE header, got \(wave ?? "nil")")
    assertTrue(fmt == "fmt ", "Expected fmt chunk, got \(fmt ?? "nil")")
    assertTrue(dataTag == "data", "Expected data chunk, got \(dataTag ?? "nil")")

    let channels = wav.subdata(in: 22..<24).withUnsafeBytes { $0.load(as: UInt16.self).littleEndian }
    let sampleRate = wav.subdata(in: 24..<28).withUnsafeBytes { $0.load(as: UInt32.self).littleEndian }
    let bitsPerSample = wav.subdata(in: 34..<36).withUnsafeBytes { $0.load(as: UInt16.self).littleEndian }
    let dataSize = Int(wav.subdata(in: 40..<44).withUnsafeBytes { $0.load(as: UInt32.self).littleEndian })
    assertTrue(wav.count == 44 + dataSize, "WAV byte length mismatch: \(wav.count) vs \(44 + dataSize)")

    let sampleCount = dataSize / 2
    var samples = [Int16](repeating: 0, count: sampleCount)
    wav.subdata(in: 44..<(44 + dataSize)).withUnsafeBytes { raw in
        let ptr = raw.bindMemory(to: Int16.self)
        for i in 0..<sampleCount {
            samples[i] = ptr[i].littleEndian
        }
    }
    return (sampleRate, channels, bitsPerSample, samples)
}

// MARK: - Test 1: Noise floor adaptation (steady low ambient/fan noise does NOT trigger speech)
func testNoiseFloorAdaptation() {
    let vad = VoiceActivityDetector()
    var triggered = false
    for f in 0..<100 {
        let frame = steadyNoiseFrame(amplitude: 0.015, seed: UInt64(f + 1))
        let (events, _) = vad.processFrame(frame)
        for ev in events {
            if case .speechStarted = ev { triggered = true }
            if case .utteranceCompleted = ev { triggered = true }
        }
    }
    assertTrue(!triggered, "Steady low ambient noise should NOT trigger speech")
    assertTrue(vad.state == .silence, "Detector should settle in .silence after calibration")
    assertTrue(vad.noiseFloor > 0.004 && vad.noiseFloor < 0.02, "Noise floor should adapt smoothly, got \(vad.noiseFloor)")
    print("[VadTests] PASS testNoiseFloorAdaptation (noiseFloor=\(String(format: "%.4f", vad.noiseFloor)))")
}

// MARK: - Test 2: Single-frame mechanical click spike ignored
func testSingleClickSpikeIgnored() {
    let vad = VoiceActivityDetector()
    for f in 0..<12 {
        _ = vad.processFrame(steadyNoiseFrame(amplitude: 0.004, seed: UInt64(100 + f)))
    }
    assertTrue(vad.state == .silence, "Expected .silence after calibration")

    let click = singleClickFrame(spikeAmplitude: 0.72)
    let metrics = VoiceActivityDetector.analyzeFrame(click)
    assertTrue(metrics.isClickLike, "Sharp 2-sample mechanical click must be flagged click-like (crest=\(metrics.crestFactor))")

    let (evClick, _) = vad.processFrame(click)
    assertTrue(evClick.isEmpty, "Click frame must not emit speechStarted")
    assertTrue(vad.state == .silence, "State must stay .silence after click spike")

    // Even 3 isolated clicks separated by quiet frames must not trigger
    for f in 0..<6 {
        let frame = (f % 2 == 0) ? singleClickFrame(spikeAmplitude: 0.70) : steadyNoiseFrame(amplitude: 0.004, seed: UInt64(200 + f))
        let (evs, _) = vad.processFrame(frame)
        assertTrue(evs.isEmpty, "Intermittent clicks must not trigger speech")
    }
    print("[VadTests] PASS testSingleClickSpikeIgnored")
}

// MARK: - Test 3: Speech onset after 3 frames retains ~350ms pre-roll & 600ms silence emits valid WAV
func testPreRollAndEndpointingWav() {
    let vad = VoiceActivityDetector()
    // Calibrate over 10 quiet frames (~320 ms)
    for f in 0..<10 {
        _ = vad.processFrame(steadyNoiseFrame(amplitude: 0.004, seed: UInt64(300 + f)))
    }
    assertTrue(vad.state == .silence, "Expected .silence after calibration")

    // Feed 11 distinct low-amplitude pre-roll frames (~352 ms) with a recognizable 0.008 marker tone
    // below onset threshold (0.018), representing soft initial consonant / breath before main syllable.
    for f in 0..<11 {
        let pre = sineFrame(amplitude: 0.008, frequencyHz: 180, phaseOffset: f * 512)
        let (evs, _) = vad.processFrame(pre)
        assertTrue(evs.isEmpty, "Pre-roll below onset threshold must not trigger early")
    }

    // Feed 2 frames above onset — must NOT start yet (hysteresis requires >= 3 frames)
    for f in 0..<2 {
        let (evs, _) = vad.processFrame(sineFrame(amplitude: 0.18, frequencyHz: 320, phaseOffset: f * 512))
        assertTrue(evs.isEmpty, "2 frames should not trigger onset before 3-frame hysteresis")
        assertTrue(vad.state == .silence, "Still .silence at onset frame \(f + 1)")
    }

    // 3rd consecutive frame triggers speechStarted!
    let (onsetEvents, _) = vad.processFrame(sineFrame(amplitude: 0.18, frequencyHz: 320, phaseOffset: 2 * 512))
    let started = onsetEvents.contains {
        if case .speechStarted = $0 { return true }
        return false
    }
    assertTrue(started, "3rd consecutive loud frame must emit .speechStarted")
    assertTrue(vad.state == .speaking, "State must transition to .speaking")

    // Continue speaking for 12 more frames (~384 ms, total voiced = 15 frames = 480 ms)
    for f in 3..<15 {
        let (evs, _) = vad.processFrame(sineFrame(amplitude: 0.20, frequencyHz: 320, phaseOffset: f * 512))
        let hasProgress = evs.contains {
            if case .speechProgress = $0 { return true }
            return false
        }
        assertTrue(hasProgress, "Expected speechProgress during active speech")
    }

    // Feed silence frames until ~608ms (19 frames) auto-endpoints
    var completedWav: Data?
    var completedMs: Int = 0
    for f in 0..<25 {
        let (evs, _) = vad.processFrame(steadyNoiseFrame(amplitude: 0.003, seed: UInt64(500 + f)))
        for ev in evs {
            if case .utteranceCompleted(let wav, let durMs) = ev {
                completedWav = wav
                completedMs = durMs
            }
        }
        if completedWav != nil { break }
    }

    guard let wav = completedWav else {
        fail("Expected .utteranceCompleted after ~600ms silence pause")
    }
    assertTrue(vad.state == .silence, "Detector must return to .silence after endpointing")

    let parsed = parseWavInt16Samples(wav)
    assertTrue(parsed.sampleRate == 16_000, "Expected 16000 Hz WAV, got \(parsed.sampleRate)")
    assertTrue(parsed.channels == 1, "Expected mono WAV, got \(parsed.channels)")
    assertTrue(parsed.bitsPerSample == 16, "Expected 16-bit WAV, got \(parsed.bitsPerSample)")

    // Verify ~350ms pre-roll (11 frames = 5632 samples) + 15 speech frames (7680 samples) + 5 tail frames (2560)
    // = ~15872 samples (~992 ms). Pre-roll presence means total samples MUST be >= 5632 + 7680 = 13312.
    assertTrue(
        parsed.samples.count >= 13_312,
        "Emitted WAV must include ~350ms pre-roll + speech (>= 13312 samples), got \(parsed.samples.count)"
    )

    // Verify leading pre-roll audio actually contains our 0.008 marker tone (non-zero, peak ~262 in Int16)
    let leadingPeak = parsed.samples.prefix(512 * 5).map { abs(Int($0)) }.max() ?? 0
    assertTrue(leadingPeak > 150 && leadingPeak < 1200, "Leading pre-roll should retain the soft 0.008 pre-onset audio, got peak \(leadingPeak)")
    print("[VadTests] PASS testPreRollAndEndpointingWav (wavBytes=\(wav.count), samples=\(parsed.samples.count), durationMs=\(completedMs), leadingPeak=\(leadingPeak))")
}

// MARK: - Test 4: isExecuting = true triggers .bargeInDetected on sustained louder speech
func testBargeInDuringExecution() {
    let vad = VoiceActivityDetector()
    for f in 0..<10 {
        _ = vad.processFrame(steadyNoiseFrame(amplitude: 0.004, seed: UInt64(700 + f)))
    }
    vad.isExecuting = true

    // Soft noise just above normal onset (0.020) but below bargeInMinRms (0.026) must NOT barge-in
    for f in 0..<10 {
        let (evs, _) = vad.processFrame(sineFrame(amplitude: 0.028, frequencyHz: 260, phaseOffset: f * 512)) // rms ~0.0198
        assertTrue(evs.isEmpty, "Soft audio below bargeInMinRms must not trigger barge-in")
    }

    // Sustained louder speech (rms ~0.14) for 5 frames must NOT trigger yet (requires >= 6 frames ~192ms)
    for f in 0..<5 {
        let (evs, _) = vad.processFrame(sineFrame(amplitude: 0.20, frequencyHz: 340, phaseOffset: f * 512))
        assertTrue(evs.isEmpty, "Barge-in requires >= 6 sustained frames (~192ms)")
    }

    // 6th consecutive frame fires .bargeInDetected AND seamlessly starts capturing speech!
    let (evs, _) = vad.processFrame(sineFrame(amplitude: 0.20, frequencyHz: 340, phaseOffset: 5 * 512))
    let gotBargeIn = evs.contains {
        if case .bargeInDetected = $0 { return true }
        return false
    }
    let gotSpeechStart = evs.contains {
        if case .speechStarted = $0 { return true }
        return false
    }
    assertTrue(gotBargeIn, "Expected .bargeInDetected on 6th sustained loud frame during execution")
    assertTrue(gotSpeechStart, "Expected seamless .speechStarted right after barge-in")
    assertTrue(!vad.isExecuting, "isExecuting should flip false once barge-in takes over")
    assertTrue(vad.state == .speaking, "VAD must transition directly to .speaking to capture the interrupting command")
    print("[VadTests] PASS testBargeInDuringExecution")
}

@main
struct VadTestRunner {
    static func main() {
        testNoiseFloorAdaptation()
        testSingleClickSpikeIgnored()
        testPreRollAndEndpointingWav()
        testBargeInDuringExecution()
        print("[VadTests] ALL 4 TESTS PASSED")
    }
}
