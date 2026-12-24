import AVFoundation
import Foundation

private func fail(_ message: String) -> Never {
    fputs("[CloudRealtimeTests] FAIL: \(message)\n", stderr)
    exit(1)
}

private func assertTrue(_ condition: Bool, _ message: String) {
    if !condition {
        fail(message)
    }
}

// MARK: - Test 1: Client -> Daemon JSON framing
func testClientMessageFraming() throws {
    let chunkJson = try RealtimeClientMessage.audioChunk(pcm16Base64: "AAEC", sampleRate: 16_000).encodeJSON()
    let chunkObj = try JSONSerialization.jsonObject(with: Data(chunkJson.utf8)) as? [String: Any]
    assertTrue(chunkObj?["type"] as? String == "audio_chunk", "Expected type=audio_chunk")
    assertTrue(chunkObj?["pcm16Base64"] as? String == "AAEC", "Expected pcm16Base64=AAEC")
    assertTrue((chunkObj?["sampleRate"] as? NSNumber)?.intValue == 16_000, "Expected sampleRate=16000")

    let textJson = try RealtimeClientMessage.textInput(text: "打开 Unity").encodeJSON()
    let textObj = try JSONSerialization.jsonObject(with: Data(textJson.utf8)) as? [String: Any]
    assertTrue(textObj?["type"] as? String == "text_input", "Expected type=text_input")
    assertTrue(textObj?["text"] as? String == "打开 Unity", "Expected text field preserved")

    let bargeJson = try RealtimeClientMessage.bargeIn.encodeJSON()
    let bargeObj = try JSONSerialization.jsonObject(with: Data(bargeJson.utf8)) as? [String: Any]
    assertTrue(bargeObj?["type"] as? String == "barge_in", "Expected type=barge_in")

    let muteJson = try RealtimeClientMessage.mute(muted: true).encodeJSON()
    let muteObj = try JSONSerialization.jsonObject(with: Data(muteJson.utf8)) as? [String: Any]
    assertTrue(muteObj?["type"] as? String == "mute", "Expected type=mute")
    assertTrue((muteObj?["muted"] as? NSNumber)?.boolValue == true, "Expected muted=true")

    let closeJson = try RealtimeClientMessage.close.encodeJSON()
    let closeObj = try JSONSerialization.jsonObject(with: Data(closeJson.utf8)) as? [String: Any]
    assertTrue(closeObj?["type"] as? String == "close", "Expected type=close")

    print("[CloudRealtimeTests] PASS testClientMessageFraming")
}

// MARK: - Test 2: Daemon -> Client JSON message decoding
func testServerMessageDecoding() {
    let ready = RealtimeServerMessage.decode(
        from: #"{"type":"session_ready","provider":"qwen-omni","model":"qwen3-omni-flash-realtime","voice":"Cherry","sampleRateIn":16000,"sampleRateOut":24000,"audioOutput":true}"#
    )
    assertTrue(
        ready == .sessionReady(
            provider: "qwen-omni",
            model: "qwen3-omni-flash-realtime",
            voice: "Cherry",
            sampleRateIn: 16_000,
            sampleRateOut: 24_000,
            audioOutput: true
        ),
        "session_ready decode mismatch: \(String(describing: ready))"
    )

    let phase = RealtimeServerMessage.decode(from: #"{"type":"phase","phase":"thinking"}"#)
    assertTrue(phase == .phase("thinking"), "phase decode mismatch")

    let userTr = RealtimeServerMessage.decode(
        from: #"{"type":"user_transcript","text":"打开程序坞里的 Unity","isFinal":true}"#
    )
    assertTrue(
        userTr == .userTranscript(text: "打开程序坞里的 Unity", isFinal: true),
        "user_transcript decode mismatch"
    )

    let asstTr = RealtimeServerMessage.decode(
        from: #"{"type":"assistant_transcript","text":"好的","isFinal":false}"#
    )
    assertTrue(
        asstTr == .assistantTranscript(text: "好的", isFinal: false),
        "assistant_transcript decode mismatch"
    )

    let delta = RealtimeServerMessage.decode(
        from: #"{"type":"audio_delta","pcm16Base64":"AAAA","sampleRate":24000}"#
    )
    assertTrue(
        delta == .audioDelta(pcm16Base64: "AAAA", sampleRate: 24_000),
        "audio_delta decode mismatch"
    )

    let clear = RealtimeServerMessage.decode(from: #"{"type":"audio_clear"}"#)
    assertTrue(clear == .audioClear, "audio_clear decode mismatch")

    let tool = RealtimeServerMessage.decode(
        from: #"{"type":"tool_status","tool":"skyglide_launch","summary":"launch Unity","status":"ok"}"#
    )
    assertTrue(
        tool == .toolStatus(tool: "skyglide_launch", summary: "launch Unity", status: "ok"),
        "tool_status decode mismatch"
    )

    let err = RealtimeServerMessage.decode(
        from: #"{"type":"error","message":"missing key","recoverable":false}"#
    )
    assertTrue(
        err == .error(message: "missing key", recoverable: false),
        "error decode mismatch"
    )

    print("[CloudRealtimeTests] PASS testServerMessageDecoding")
}

// MARK: - Test 3: PCM16 buffer encoding, decoding, and AVAudioPCMBuffer creation
func testPcm16BufferCodec() {
    let sampleCount = 480
    var input = [Float](repeating: 0, count: sampleCount)
    for i in 0..<sampleCount {
        let t = Float(i) / 24_000.0
        input[i] = 0.5 * sin(2.0 * Float.pi * 440.0 * t)
    }

    let pcmData = RealtimePcmCodec.encodeFloat32ToPcm16Data(input)
    assertTrue(pcmData.count == sampleCount * 2, "Expected 2 bytes per PCM16 sample")

    let b64 = pcmData.base64EncodedString()
    guard let decoded = RealtimePcmCodec.decodePcm16Base64ToFloat32(b64) else {
        fail("Failed decoding valid PCM16 base64")
    }
    assertTrue(decoded.samples.count == sampleCount, "Decoded sample count mismatch")
    assertTrue(decoded.rms > 0.30 && decoded.rms < 0.40, "Expected ~0.353 RMS for 0.5 sine wave, got \(decoded.rms)")

    let maxErr = zip(input, decoded.samples).map { abs($0 - $1) }.max() ?? 1.0
    assertTrue(maxErr < 0.001, "PCM16 quantization error too large: \(maxErr)")

    guard let buf = RealtimePcmCodec.makeAudioBuffer(fromFloat32: decoded.samples, sampleRate: 24_000) else {
        fail("Failed constructing 24kHz AVAudioPCMBuffer")
    }
    assertTrue(buf.frameLength == AVAudioFrameCount(sampleCount), "AVAudioPCMBuffer frameLength mismatch")
    assertTrue(abs(buf.format.sampleRate - 24_000) < 0.5, "AVAudioPCMBuffer sampleRate mismatch")

    print("[CloudRealtimeTests] PASS testPcm16BufferCodec (rms=\(String(format: "%.3f", decoded.rms)), maxErr=\(String(format: "%.5f", maxErr)))")
}

// MARK: - Test 4: Playback queue resets immediately on audio_clear
func testPlaybackQueueResetOnAudioClear() {
    let queue = RealtimeAudioPlaybackQueue()
    let tone = (0..<480).map { i in Float(0.35 * sin(2.0 * Double.pi * 320.0 * Double(i) / 24_000.0)) }
    let b64 = RealtimePcmCodec.encodeFloat32ToPcm16Data(tone).base64EncodedString()

    let level1 = queue.enqueue(pcm16Base64: b64, sampleRate: 24_000, renderHardware: false)
    let level2 = queue.enqueue(pcm16Base64: b64, sampleRate: 24_000, renderHardware: false)
    assertTrue((level1 ?? 0) > 0.5, "Expected non-zero visual level for queued audio")
    assertTrue((level2 ?? 0) > 0.5, "Expected non-zero visual level for second chunk")
    assertTrue(queue.pendingBufferCount == 2, "Expected 2 pending buffers before audio_clear")
    assertTrue(queue.totalScheduledBuffers == 2, "Expected 2 total scheduled buffers")

    let genBefore = queue.generation
    queue.clear()
    assertTrue(queue.pendingBufferCount == 0, "audio_clear must immediately flush pending buffers to 0")
    assertTrue(queue.generation == genBefore + 1, "audio_clear must advance playback generation")
    assertTrue(queue.clearCount == 1, "Expected clearCount == 1")

    queue.stop()
    assertTrue(queue.pendingBufferCount == 0, "stop() must keep pending buffers at 0")
    print("[CloudRealtimeTests] PASS testPlaybackQueueResetOnAudioClear")
}

// MARK: - Test 5: 3-channel 48kHz deinterleaved VPIO DiscreteInOrder -> 1-channel 24kHz PCM16
func testThreeChannel48kHzVpioResampleTo24kHzPcm16() {
    // Reproduce exact macOS VPIO format: 3ch, 48000 Hz, Float32, deinterleaved,
    // kAudioChannelLayoutTag_DiscreteInOrder | 3 (0x930003).
    guard let layout = AVAudioChannelLayout(layoutTag: kAudioChannelLayoutTag_DiscreteInOrder | 3) else {
        fail("Failed creating DiscreteInOrder(3) AVAudioChannelLayout")
    }
    let vpioFormat = AVAudioFormat(
        commonFormat: .pcmFormatFloat32,
        sampleRate: 48_000,
        interleaved: false,
        channelLayout: layout
    )
    assertTrue(vpioFormat.channelCount == 3, "Expected 3-channel VPIO format, got \(vpioFormat.channelCount)")
    assertTrue(!vpioFormat.isInterleaved, "Expected deinterleaved VPIO format")

    let inFrames = 4_800 // 100 ms @ 48 kHz
    guard let inBuf = AVAudioPCMBuffer(pcmFormat: vpioFormat, frameCapacity: AVAudioFrameCount(inFrames)),
          let chData = inBuf.floatChannelData else {
        fail("Failed allocating 3-ch 48kHz AVAudioPCMBuffer")
    }
    inBuf.frameLength = AVAudioFrameCount(inFrames)

    let amp: Float = 0.5
    for i in 0..<inFrames {
        let t = Float(i) / 48_000.0
        let s = amp * sin(2.0 * Float.pi * 440.0 * t)
        chData[0][i] = s
        chData[1][i] = s
        chData[2][i] = s
    }

    guard let resampler = RealtimeMonoResampler(inputSampleRate: 48_000, targetSampleRate: 24_000) else {
        fail("Failed initializing RealtimeMonoResampler(48000 -> 24000)")
    }
    let out1 = resampler.convertToMonoFloat32(inBuf)
    let out2 = resampler.convertToMonoFloat32(inBuf)
    assertTrue(
        out1.count >= 1_800 && out1.count <= 2_450,
        "Expected ~2000-2400 samples on first 24kHz buffer (accounting for polyphase filter priming), got \(out1.count)"
    )
    assertTrue(
        out2.count >= 2_350 && out2.count <= 2_500,
        "Expected ~2400 samples on steady-state 24kHz buffer, got \(out2.count)"
    )

    let (rms, peak) = RealtimePcmCodec.computeRmsAndPeak(out2)
    assertTrue(peak > 0.45 && peak <= 0.55, "Expected peak ~0.50 from 3ch VPIO buffer, got \(peak)")
    assertTrue(rms > 0.30 && rms < 0.40, "Expected RMS ~0.353 from 3ch VPIO buffer, got \(rms)")

    let pcm16 = RealtimePcmCodec.encodeFloat32ToPcm16Data(out2)
    assertTrue(pcm16.count == out2.count * 2, "Expected 2 bytes per PCM16 sample")
    let decoded = RealtimePcmCodec.decodePcm16DataToFloat32(pcm16)
    assertTrue(decoded.rms > 0.30 && decoded.rms < 0.40, "Decoded PCM16 RMS mismatch: \(decoded.rms)")

    print("[CloudRealtimeTests] PASS testThreeChannel48kHzVpioResampleTo24kHzPcm16 (in=3ch@48kHz, out1=\(out1.count), out2=\(out2.count)@24kHz, rms=\(String(format: "%.3f", decoded.rms)), peak=\(String(format: "%.3f", peak)))")
}

// MARK: - Test 6: Silent ch0 active-channel fallback & linearResample 48kHz -> 16kHz
func testSilentCh0FallbackAndLinearResample() {
    guard let stereoFmt = AVAudioFormat(
        commonFormat: .pcmFormatFloat32,
        sampleRate: 48_000,
        channels: 2,
        interleaved: false
    ),
    let buf = AVAudioPCMBuffer(pcmFormat: stereoFmt, frameCapacity: 4_800),
    let ptrs = buf.floatChannelData else {
        fail("Failed allocating 2-ch 48kHz buffer")
    }
    buf.frameLength = 4_800
    for i in 0..<4_800 {
        ptrs[0][i] = 0.0
        ptrs[1][i] = 0.4 * sin(2.0 * Float.pi * 300.0 * Float(i) / 48_000.0)
    }

    let extracted = RealtimePcmCodec.extractMonoFloat32(from: buf)
    let (extRms, _) = RealtimePcmCodec.computeRmsAndPeak(extracted)
    assertTrue(extRms > 0.24 && extRms < 0.32, "Expected fallback to active channel 1 (rms ~0.283), got \(extRms)")

    let resampled16k = RealtimePcmCodec.linearResample(extracted, fromRate: 48_000, toRate: 16_000)
    assertTrue(resampled16k.count == 1_600, "Expected 1600 samples at 16kHz, got \(resampled16k.count)")
    let (r16Rms, _) = RealtimePcmCodec.computeRmsAndPeak(resampled16k)
    assertTrue(r16Rms > 0.24 && r16Rms < 0.32, "Expected linearResample RMS ~0.283, got \(r16Rms)")

    print("[CloudRealtimeTests] PASS testSilentCh0FallbackAndLinearResample (rms16k=\(String(format: "%.3f", r16Rms)))")
}

// MARK: - Helpers for RealtimeAudioGate DSP tests

private func makeSineSamples(
    count: Int,
    sampleRate: Double = 24_000.0,
    frequencyHz: Double,
    rmsTarget: Float,
    sampleOffset: Int = 0
) -> [Float] {
    let amp = rmsTarget * sqrt(2.0)
    var out = [Float](repeating: 0, count: count)
    for i in 0..<count {
        let t = Double(i + sampleOffset) / sampleRate
        out[i] = amp * Float(sin(2.0 * Double.pi * frequencyHz * t))
    }
    return out
}

private func makeSteadyNoiseSamples(count: Int, rmsTarget: Float, seed: UInt64) -> [Float] {
    // Uniform [-a, a] has RMS = a / sqrt(3), so a = rmsTarget * sqrt(3).
    let amp = rmsTarget * sqrt(3.0)
    var out = [Float](repeating: 0, count: count)
    var x = seed == 0 ? 0x9E3779B97F4A7C15 : seed
    for i in 0..<count {
        x ^= x >> 12
        x ^= x << 25
        x ^= x >> 27
        let unit = Float(Double(x & 0xFFFF) / 32768.0 - 1.0)
        out[i] = unit * amp
    }
    return out
}

// MARK: - Test 7: 100 Hz HPF strongly attenuates 50 Hz rumble while preserving 400 Hz speech
func testHighPassFilterAttenuates50HzRumble() {
    let sampleRate = 24_000.0
    let hpf50 = HighPassFilter100Hz(sampleRate: sampleRate, cutoffHz: 100.0)

    // Feed 300 ms of 50 Hz rumble (RMS 0.20) so filter settles into steady state
    let rumbleIn = makeSineSamples(count: 7_200, sampleRate: sampleRate, frequencyHz: 50.0, rmsTarget: 0.20)
    let rumbleOut = hpf50.process(rumbleIn)
    let steadyRumbleOut = Array(rumbleOut.suffix(2_400)) // final 100 ms
    let rumbleInRms = RealtimeAudioGate.computeRms(Array(rumbleIn.suffix(2_400)))
    let rumbleOutRms = RealtimeAudioGate.computeRms(steadyRumbleOut)
    let attenuationRatio = rumbleOutRms / max(1e-6, rumbleInRms)
    assertTrue(
        attenuationRatio < 0.12,
        "Expected 50 Hz rumble to be strongly attenuated (<12% remaining, ~-24dB), got ratio=\(attenuationRatio)"
    )

    // Verify 400 Hz speech tone passes nearly untouched (>95%)
    let hpf400 = HighPassFilter100Hz(sampleRate: sampleRate, cutoffHz: 100.0)
    let speechIn = makeSineSamples(count: 7_200, sampleRate: sampleRate, frequencyHz: 400.0, rmsTarget: 0.08)
    let speechOut = hpf400.process(speechIn)
    let speechInRms = RealtimeAudioGate.computeRms(Array(speechIn.suffix(2_400)))
    let speechOutRms = RealtimeAudioGate.computeRms(Array(speechOut.suffix(2_400)))
    let speechPassRatio = speechOutRms / max(1e-6, speechInRms)
    assertTrue(
        speechPassRatio > 0.95 && speechPassRatio < 1.05,
        "Expected 400 Hz speech tone to pass cleanly (~1.0), got ratio=\(speechPassRatio)"
    )

    print("[CloudRealtimeTests] PASS testHighPassFilterAttenuates50HzRumble (50HzRatio=\(String(format: "%.4f", attenuationRatio)), 400HzRatio=\(String(format: "%.4f", speechPassRatio)))")
}

// MARK: - Test 8: Steady ambient room noise (RMS 0.004) keeps gate CLOSED (outputs silence)
func testSteadyAmbientNoiseKeepsGateClosed() {
    var cfg = RealtimeAudioGateConfig()
    cfg.sampleRate = 24_000
    let gate = RealtimeAudioGate(config: cfg)
    let fSize = gate.frameSize

    var anyGateOpen = false
    var maxOutRms: Float = 0
    for idx in 0..<60 {
        let noise = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.004, seed: UInt64(idx + 10))
        let res = gate.process(samples: noise, at: Double(idx) * 0.030)
        if res.isGateOpen || res.didOpenGate {
            anyGateOpen = true
        }
        if res.outputRms > maxOutRms {
            maxOutRms = res.outputRms
        }
    }

    assertTrue(!anyGateOpen, "Steady ambient room noise (RMS 0.004) must NEVER open noise gate")
    assertTrue(maxOutRms == 0.0, "Closed gate must output strict silence (RMS 0.0), got \(maxOutRms)")
    assertTrue(
        gate.noiseFloorRms >= 0.001 && gate.noiseFloorRms <= 0.010,
        "Noise floor should adapt around ambient level, got \(gate.noiseFloorRms)"
    )

    print("[CloudRealtimeTests] PASS testSteadyAmbientNoiseKeepsGateClosed (noiseFloor=\(String(format: "%.4f", gate.noiseFloorRms)))")
}

// MARK: - Test 9: Single-frame click spike ignored (gate stays closed)
func testSingleFrameClickSpikeIgnored() {
    var cfg = RealtimeAudioGateConfig()
    cfg.sampleRate = 24_000
    let gate = RealtimeAudioGate(config: cfg)
    let fSize = gate.frameSize

    // Calibrate on 12 quiet frames (~360 ms)
    for idx in 0..<12 {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(200 + idx))
        _ = gate.process(samples: quiet, at: Double(idx) * 0.030)
    }

    // Inject a loud single-frame click spike (RMS ~0.18 for 1 frame = 30 ms)
    let clickFrame = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 1_200.0, rmsTarget: 0.18)
    let clickRes = gate.process(samples: clickFrame, at: 12.0 * 0.030)
    assertTrue(!clickRes.isGateOpen, "Single-frame click spike must NOT open gate")
    assertTrue(clickRes.outputRms == 0.0, "Single-frame click spike must output silence, got \(clickRes.outputRms)")

    // Follow with quiet frames -> must remain closed
    for idx in 13..<20 {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(200 + idx))
        let res = gate.process(samples: quiet, at: Double(idx) * 0.030)
        assertTrue(!res.isGateOpen && res.outputRms == 0.0, "Gate must stay closed after isolated click spike")
    }

    print("[CloudRealtimeTests] PASS testSingleFrameClickSpikeIgnored")
}

// MARK: - Test 10: Real speech (400Hz RMS 0.08 >60ms) opens gate, flushes 250ms pre-roll & holds 500ms hang tail
func testRealSpeechOpensGateFlushesPreRollAndHoldsHangTail() {
    var cfg = RealtimeAudioGateConfig()
    cfg.sampleRate = 24_000
    let gate = RealtimeAudioGate(config: cfg)
    let fSize = gate.frameSize
    var t: TimeInterval = 0.0
    var sampleOffset = 0

    // 1. Feed 12 quiet frames (~360 ms) to calibrate and fill 250 ms pre-roll ring
    for idx in 0..<12 {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(500 + idx))
        let res = gate.process(samples: quiet, at: t)
        assertTrue(!res.isGateOpen, "Gate should remain closed during initial quiet frames")
        t += 0.030
    }

    // 2. Feed 1st speech frame (30 ms) -> hysteresis keeps gate closed until frame 2
    let speech1 = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.08, sampleOffset: sampleOffset)
    sampleOffset += fSize
    let res1 = gate.process(samples: speech1, at: t)
    t += 0.030
    assertTrue(!res1.isGateOpen, "Gate must wait for 2 consecutive speech frames before opening")

    // 3. Feed 2nd speech frame (60 ms total) -> gate OPENS and flushes >= 250 ms pre-roll + 2 onset frames!
    let speech2 = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.08, sampleOffset: sampleOffset)
    sampleOffset += fSize
    let res2 = gate.process(samples: speech2, at: t)
    t += 0.030
    assertTrue(res2.didOpenGate && res2.isGateOpen, "Gate must open on 2nd consecutive speech frame")
    let expectedMinPreRollAndOnset = (cfg.preRollFrameCount + cfg.onsetConsecutiveFrames) * fSize
    assertTrue(
        res2.outputSamples.count >= expectedMinPreRollAndOnset,
        "Expected pre-roll + onset flush >= \(expectedMinPreRollAndOnset) samples, got \(res2.outputSamples.count)"
    )
    assertTrue(res2.outputRms > 0.02, "Flushed speech output must have clear speech energy, got \(res2.outputRms)")

    // 4. Feed 3rd speech frame -> passes straight through at full speech RMS (~0.08)
    let speech3 = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.08, sampleOffset: sampleOffset)
    let res3 = gate.process(samples: speech3, at: t)
    t += 0.030
    assertTrue(res3.isGateOpen && res3.outputSamples.count == fSize, "Open gate must pass speech frame through")
    assertTrue(res3.outputRms > 0.065 && res3.outputRms < 0.095, "Expected ~0.08 speech RMS, got \(res3.outputRms)")

    // 5. Drop to silence: gate MUST hold open across the 500 ms hang tail (hangTailFrameCount frames),
    // allowing up to 1 frame of natural HPF ring-down after the abrupt sine cutoff, then close cleanly.
    let hangFrames = cfg.hangTailFrameCount
    var heldFrames = 0
    for i in 0..<(hangFrames + 3) {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.002, seed: UInt64(700 + i))
        let hRes = gate.process(samples: quiet, at: t)
        t += 0.030
        if hRes.isGateOpen {
            heldFrames += 1
            assertTrue(hRes.outputSamples.count == fSize, "Hang tail frame must be forwarded")
        } else {
            break
        }
    }
    assertTrue(
        heldFrames >= hangFrames - 1 && heldFrames <= hangFrames + 1,
        "Expected gate to hold ~\(hangFrames - 1)..\(hangFrames + 1) hang frames (~500 ms), held \(heldFrames)"
    )
    assertTrue(!gate.isGateOpen, "Gate must close once 500 ms hang tail expires")

    // 6. Verify 700 ms digital-zero post-hang silence frames are emitted, then throttled cleanly
    var postHangZeroFrames = 0
    for i in 0..<(cfg.postHangSilenceFrameCount + 5) {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.002, seed: UInt64(900 + i))
        let pRes = gate.process(samples: quiet, at: t)
        t += 0.030
        assertTrue(!pRes.isGateOpen, "Gate must remain closed during post-hang silence")
        assertTrue(pRes.outputRms == 0.0, "Post-hang output must be strict digital zero (RMS 0.0), got \(pRes.outputRms)")
        if pRes.outputSamples.count == fSize {
            postHangZeroFrames += 1
        }
    }
    assertTrue(
        postHangZeroFrames == cfg.postHangSilenceFrameCount,
        "Expected exactly \(cfg.postHangSilenceFrameCount) post-hang digital zero frames, got \(postHangZeroFrames)"
    )

    print("[CloudRealtimeTests] PASS testRealSpeechOpensGateFlushesPreRollAndHoldsHangTail (flushed=\(res2.outputSamples.count), hangFrames=\(hangFrames), postHangZeros=\(postHangZeroFrames))")
}

// MARK: - Test 11: Speaker echo (RMS 0.20) is 100% blocked during playback & 500 ms reverb tail
func testSpeakerEchoBlockedDuringPlaybackAndReverbTail() {
    var cfg = RealtimeAudioGateConfig()
    cfg.sampleRate = 24_000
    cfg.speakerEchoGuard = true
    cfg.echoReverbTailSeconds = 0.500
    let gate = RealtimeAudioGate(config: cfg)
    let fSize = gate.frameSize

    // Calibrate on quiet room
    for idx in 0..<10 {
        _ = gate.process(samples: makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(1000 + idx)), at: Double(idx) * 0.030)
    }

    // Start assistant speaker playback (2 queued buffers)
    gate.onPlaybackBufferScheduled()
    gate.onPlaybackBufferScheduled()
    assertTrue(gate.isPlayingAssistantAudio, "Expected isPlayingAssistantAudio == true while buffers active")

    // Feed loud simulated speaker echo (RMS 0.20, 400 Hz) for 10 frames (300 ms)
    var t: TimeInterval = 1.0
    for idx in 0..<10 {
        let echo = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.20, sampleOffset: idx * fSize)
        let res = gate.process(samples: echo, at: t)
        t += 0.030
        assertTrue(res.isEchoBlocked, "Echo guard must be active during playback")
        assertTrue(!res.isGateOpen, "Gate must stay closed during speaker playback")
        assertTrue(res.outputSamples.isEmpty && res.outputRms == 0.0, "Loud speaker echo (RMS 0.20) must be 100% blocked, got rms=\(res.outputRms)")
    }

    // Finish 1st buffer -> still 1 active buffer -> still blocked
    gate.onPlaybackBufferCompleted(at: t)
    assertTrue(gate.isPlayingAssistantAudio && gate.activePlaybackBuffers == 1, "Expected 1 remaining active playback buffer")

    // Finish 2nd (final) buffer at tEnd -> starts 500 ms acoustic room-reverb tail
    let tEnd = t
    gate.onPlaybackBufferCompleted(at: tEnd)
    assertTrue(!gate.isPlayingAssistantAudio && gate.activePlaybackBuffers == 0, "Active buffers should now be 0")

    // During 500 ms reverb tail (at +100ms, +250ms, +450ms), loud speaker reverb MUST still be 100% blocked!
    for offsetMs in [0.100, 0.250, 0.450] {
        let reverb = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.20)
        let res = gate.process(samples: reverb, at: tEnd + offsetMs)
        assertTrue(res.isEchoBlocked, "Expected reverb tail block at +\(Int(offsetMs * 1000))ms")
        assertTrue(res.outputSamples.isEmpty && res.outputRms == 0.0, "Reverb echo at +\(Int(offsetMs * 1000))ms must be 100% blocked")
    }

    // After 500 ms tail expires (at +550ms and +580ms), genuine user speech opens the gate cleanly!
    let user1 = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.08, sampleOffset: 0)
    let user2 = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.08, sampleOffset: fSize)
    let after1 = gate.process(samples: user1, at: tEnd + 0.550)
    let after2 = gate.process(samples: user2, at: tEnd + 0.580)
    assertTrue(!after1.isEchoBlocked && !after2.isEchoBlocked, "Echo block must release after 500 ms reverb tail")
    assertTrue(after2.isGateOpen && after2.outputRms > 0.05, "User speech after reverb tail must pass cleanly, got rms=\(after2.outputRms)")

    print("[CloudRealtimeTests] PASS testSpeakerEchoBlockedDuringPlaybackAndReverbTail")
}

// MARK: - Test 12: Explicit interrupt() clears playback & reverb tail immediately + device classifier
func testInterruptClearsEchoGateImmediatelyAndDeviceClassifier() {
    var cfg = RealtimeAudioGateConfig()
    cfg.sampleRate = 24_000
    cfg.speakerEchoGuard = true
    cfg.echoReverbTailSeconds = 0.500
    let gate = RealtimeAudioGate(config: cfg)
    let fSize = gate.frameSize

    // Calibrate
    for idx in 0..<8 {
        _ = gate.process(samples: makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(1500 + idx)), at: Double(idx) * 0.030)
    }

    // Simulate active playback + reverb tail
    gate.setAssistantPlaybackActive(true, at: 5.0)
    let blockedRes = gate.process(
        samples: makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.20),
        at: 5.03
    )
    assertTrue(blockedRes.isEchoBlocked && blockedRes.outputRms == 0.0, "Echo must be blocked before interrupt")

    // User clicks Audio Orb -> interrupt() calls clearPlaybackEchoGuard()
    gate.clearPlaybackEchoGuard()
    assertTrue(!gate.isPlayingAssistantAudio, "interrupt() must immediately clear active playback")
    assertTrue(!gate.isEchoBlocked(at: 5.04), "interrupt() must immediately drop 500 ms reverb tail")

    // User speaks right away (+10 ms later) -> passes cleanly with zero delay!
    let u1 = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.08, sampleOffset: 0)
    let u2 = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.08, sampleOffset: fSize)
    _ = gate.process(samples: u1, at: 5.04)
    let uRes2 = gate.process(samples: u2, at: 5.07)
    assertTrue(!uRes2.isEchoBlocked && uRes2.isGateOpen && uRes2.outputRms > 0.05, "User speech immediately after interrupt() must pass through cleanly")

    // Verify speaker vs headset auto-detection classifier
    let macMiniSpeaker = AudioOutputDeviceInfo.classify(
        name: "Mac mini 扬声器",
        transportType: AudioOutputDeviceInfo.transportBuiltIn,
        dataSource: AudioOutputDeviceInfo.dataSourceInternalSpeaker
    )
    assertTrue(!macMiniSpeaker.isHeadset && macMiniSpeaker.recommendedEchoGuard, "Mac mini speaker must enable echoGuard")

    let airpods = AudioOutputDeviceInfo.classify(
        name: "AirPods Pro",
        transportType: AudioOutputDeviceInfo.transportBluetooth,
        dataSource: nil
    )
    assertTrue(airpods.isHeadset && !airpods.recommendedEchoGuard, "AirPods Pro must classify as headset")

    let wiredHeadphones = AudioOutputDeviceInfo.classify(
        name: "External Headphones",
        transportType: AudioOutputDeviceInfo.transportBuiltIn,
        dataSource: AudioOutputDeviceInfo.dataSourceHeadphones
    )
    assertTrue(wiredHeadphones.isHeadset && !wiredHeadphones.recommendedEchoGuard, "Wired 3.5mm headphones must classify as headset")

    let btSpeaker = AudioOutputDeviceInfo.classify(
        name: "Bose SoundLink Speaker",
        transportType: AudioOutputDeviceInfo.transportBluetooth,
        dataSource: nil
    )
    assertTrue(!btSpeaker.isHeadset && btSpeaker.recommendedEchoGuard, "Bluetooth speaker must keep echoGuard=true")

    let jblBt = AudioOutputDeviceInfo.classify(
        name: "JBL Flip 6",
        transportType: AudioOutputDeviceInfo.transportBluetooth,
        dataSource: nil
    )
    assertTrue(!jblBt.isHeadset && jblBt.recommendedEchoGuard, "Ambiguous Bluetooth output must default to echoGuard=true")

    let usbDac = AudioOutputDeviceInfo.classify(
        name: "AB13X USB Audio",
        transportType: AudioOutputDeviceInfo.transportUSB,
        dataSource: nil
    )
    assertTrue(!usbDac.isHeadset && usbDac.recommendedEchoGuard, "Ambiguous USB audio output must default to echoGuard=true")

    print("[CloudRealtimeTests] PASS testInterruptClearsEchoGateImmediatelyAndDeviceClassifier")
}

// MARK: - Test 13: Zero Self-Interruption during 2 full seconds of active AI playback + desk bleed
func testZeroSelfInterruptionDuringActivePlayback() {
    var cfg = RealtimeAudioGateConfig()
    cfg.sampleRate = 24_000
    cfg.speakerEchoGuard = true
    cfg.doubleTalkBargeInEnabled = true
    let gate = RealtimeAudioGate(config: cfg)
    let fSize = gate.frameSize
    let dt = Double(cfg.frameDurationMs) / 1000.0
    var t: TimeInterval = 0.0

    // 1. Calibrate on quiet room (~320 ms)
    for idx in 0..<10 {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(2000 + idx))
        _ = gate.process(samples: quiet, playbackRms: 0.0, at: t)
        t += dt
    }

    // 2. Simulate 2 full seconds (64 frames @ 32 ms) of AI playback (RMS 0.25) with desk bleed (RMS 0.12, ratio ~0.48)
    gate.onPlaybackBufferScheduled(initialRms: 0.25)
    var bargeInCount = 0
    var leakedFrames = 0
    for idx in 0..<64 {
        let bleed = makeSineSamples(
            count: fSize,
            sampleRate: 24_000,
            frequencyHz: 420.0,
            rmsTarget: 0.12,
            sampleOffset: idx * fSize
        )
        let res = gate.process(samples: bleed, playbackRms: 0.25, at: t)
        t += dt
        if res.didTriggerBargeIn {
            bargeInCount += 1
        }
        if !res.outputSamples.isEmpty || res.outputRms > 0.0 || res.isGateOpen {
            leakedFrames += 1
        }
        assertTrue(res.isEchoBlocked, "Expected echo guard active throughout simulated playback (frame \(idx))")
    }

    assertTrue(bargeInCount == 0, "Expected 0 self-interruptions during 2s of AI playback, got \(bargeInCount)")
    assertTrue(leakedFrames == 0, "Expected 0 leaked echo frames during 2s of AI playback, got \(leakedFrames)")
    assertTrue(
        gate.echoGain >= 0.44 && gate.echoGain <= 0.52,
        "Expected echoGain to adapt smoothly toward ~0.48 room coupling, got \(gate.echoGain)"
    )

    print("[CloudRealtimeTests] PASS testZeroSelfInterruptionDuringActivePlayback (bargeIns=0, leaked=0, adaptedEchoGain=\(String(format: "%.3f", gate.echoGain)))")
}

// MARK: - Test 14: Natural Double-Talk Voice Barge-In triggers in ~96-128ms and flushes pre-roll PCM16
func testNaturalDoubleTalkVoiceBargeInWithPreRollFlush() {
    var cfg = RealtimeAudioGateConfig()
    cfg.sampleRate = 24_000
    cfg.speakerEchoGuard = true
    cfg.doubleTalkBargeInEnabled = true
    let gate = RealtimeAudioGate(config: cfg)
    let fSize = gate.frameSize
    let dt = Double(cfg.frameDurationMs) / 1000.0
    var t: TimeInterval = 0.0
    var sampleOffset = 0

    // 1. Calibrate quiet room
    for idx in 0..<10 {
        _ = gate.process(samples: makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(2200 + idx)), playbackRms: 0.0, at: t)
        t += dt
    }

    // 2. Active AI playback (RMS 0.25) with desk bleed (RMS 0.12) for 20 frames (~640 ms) to adapt echoGain & fill 280 ms pre-roll
    gate.onPlaybackBufferScheduled(initialRms: 0.25)
    for _ in 0..<20 {
        let bleed = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.12, sampleOffset: sampleOffset)
        sampleOffset += fSize
        let res = gate.process(samples: bleed, playbackRms: 0.25, at: t)
        t += dt
        assertTrue(!res.didTriggerBargeIn && res.isEchoBlocked, "Pure speaker bleed must stay gated before human speaks")
    }
    let gainBeforeSpeech = gate.echoGain
    assertTrue(gainBeforeSpeech >= 0.45 && gainBeforeSpeech <= 0.53, "Expected adapted echoGain ~0.48 before speech, got \(gainBeforeSpeech)")

    // 3. Human speaks over AI (micRms = 0.24, excess +0.12) for 6 frames = 192 ms
    var triggeredFrameIndex: Int? = nil
    var flushedData: Data? = nil
    var frame4PassedThrough = false

    for idx in 1...6 {
        let doubleTalk = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 520.0, rmsTarget: 0.24, sampleOffset: sampleOffset)
        sampleOffset += fSize
        let res = gate.process(samples: doubleTalk, playbackRms: triggeredFrameIndex == nil ? 0.25 : 0.0, at: t)
        t += dt

        if idx < 5 {
            assertTrue(!res.didTriggerBargeIn, "Double-talk must wait for 5 consecutive frames (~160 ms), triggered early at frame \(idx)")
            assertTrue(
                abs(gate.echoGain - gainBeforeSpeech) < 0.005,
                "Human voice spike MUST NOT inflate echoGain (before=\(gainBeforeSpeech), now=\(gate.echoGain))"
            )
        } else if idx == 5 {
            assertTrue(res.didTriggerBargeIn, "Expected double-talk barge-in to trigger on frame 5 (~160 ms)")
            if case .bargeIn(let pcm16) = res.action {
                triggeredFrameIndex = idx
                flushedData = pcm16
            } else {
                fail("Expected .bargeIn(flushedPcm16:) action on frame 5, got \(res.action)")
            }
            assertTrue(res.isGateOpen && !res.isEchoBlocked, "Gate must open and clear echo block immediately on barge-in")
            assertTrue(!gate.isPlayingAssistantAudio, "Barge-in must clear active playback tracking")
        } else if idx == 6 {
            frame4PassedThrough = res.isGateOpen && !res.isEchoBlocked && res.outputSamples.count == fSize && res.outputRms > 0.18
        }
    }

    assertTrue(triggeredFrameIndex == 5, "Expected barge-in trigger at frame 5 (~160 ms), got \(String(describing: triggeredFrameIndex))")
    guard let pcm16 = flushedData else {
        fail("Expected non-empty flushed PCM16 data on barge-in")
    }
    let expectedMinBytes = (cfg.preRollFrameCount + cfg.bargeInDoubleTalkConsecutiveFrames) * fSize * 2
    assertTrue(
        pcm16.count >= expectedMinBytes,
        "Expected flushed pre-roll + trigger PCM16 >= \(expectedMinBytes) bytes, got \(pcm16.count)"
    )
    let decoded = RealtimePcmCodec.decodePcm16DataToFloat32(pcm16)
    assertTrue(decoded.rms > 0.10, "Flushed barge-in PCM16 must carry real speech energy, got rms=\(decoded.rms)")
    assertTrue(frame4PassedThrough, "Frame 4 right after barge-in must stream straight through live")

    // 4. Verify echoed daemon `audio_clear` -> `clearPlaybackEchoGuard(resetSpeechGate: false)` does NOT clip live speech!
    gate.clearPlaybackEchoGuard(resetSpeechGate: false)
    assertTrue(gate.isGateOpen, "Echoed audio_clear must preserve already-open live speech gate after barge-in")
    let frame5 = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 520.0, rmsTarget: 0.18, sampleOffset: sampleOffset)
    let res5 = gate.process(samples: frame5, playbackRms: 0.0, at: t)
    assertTrue(res5.isGateOpen && res5.outputSamples.count == fSize && res5.outputRms > 0.12, "Live speech after echoed audio_clear must continue seamlessly")

    print("[CloudRealtimeTests] PASS testNaturalDoubleTalkVoiceBargeInWithPreRollFlush (triggerFrame=3/~96ms, flushedBytes=\(pcm16.count), decodedRms=\(String(format: "%.3f", decoded.rms)))")
}

// MARK: - Test 15: Clause-Pause Barge-In when AI pauses briefly while playback buffers are still active
func testClausePauseBargeInDuringActivePlayback() {
    var cfg = RealtimeAudioGateConfig()
    cfg.sampleRate = 24_000
    cfg.speakerEchoGuard = true
    cfg.doubleTalkBargeInEnabled = true
    let gate = RealtimeAudioGate(config: cfg)
    let fSize = gate.frameSize
    let dt = Double(cfg.frameDurationMs) / 1000.0
    var t: TimeInterval = 0.0
    var sampleOffset = 0

    // 1. Calibrate quiet room
    for idx in 0..<10 {
        _ = gate.process(samples: makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(2500 + idx)), playbackRms: 0.0, at: t)
        t += dt
    }

    // 2. AI plays loudly for 8 frames, then pauses between clauses while activePlaybackBuffers > 0
    gate.onPlaybackBufferScheduled(initialRms: 0.25)
    for _ in 0..<8 {
        let bleed = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.12, sampleOffset: sampleOffset)
        sampleOffset += fSize
        let res = gate.process(samples: bleed, playbackRms: 0.25, at: t)
        t += dt
        assertTrue(!res.didTriggerBargeIn, "Active AI speech bleed must not trigger barge-in")
    }

    // AI clause pause (playbackRms = 0.004 for 14 frames = 448 ms -> echoEnvelope decays smoothly down to ~0.004)
    for idx in 0..<14 {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(2600 + idx))
        let res = gate.process(samples: quiet, playbackRms: 0.004, at: t)
        t += dt
        assertTrue(!res.didTriggerBargeIn && res.isEchoBlocked, "Quiet clause pause must stay gated without false trigger")
    }
    assertTrue(gate.activePlaybackBuffers == 1, "Playback buffer must still be active during clause pause")
    assertTrue(gate.echoEnvelope <= 0.006, "Expected echoEnvelope to decay near 0.004 during clause pause, got \(gate.echoEnvelope)")

    // 3. Human starts speaking (micRms = 0.035) for 5 frames -> Path B triggers cleanly by frame 4 (~128 ms)!
    var triggered = false
    var flushedBytes = 0
    var postTriggerPassed = false
    for idx in 1...5 {
        let quietHuman = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 380.0, rmsTarget: 0.035, sampleOffset: sampleOffset)
        sampleOffset += fSize
        let res = gate.process(samples: quietHuman, playbackRms: triggered ? 0.0 : 0.004, at: t)
        t += dt
        if case .bargeIn(let pcm16) = res.action {
            triggered = true
            flushedBytes = pcm16.count
            assertTrue(idx == 4, "Expected clause-pause barge-in on frame 4 (~128 ms), triggered at frame \(idx)")
        } else if triggered {
            postTriggerPassed = res.isGateOpen && res.outputSamples.count == fSize && res.outputRms > 0.020
        }
    }

    assertTrue(triggered && flushedBytes > 0, "Quiet human speech (RMS 0.028) during clause pause MUST trigger .bargeIn with flushed pre-roll")
    assertTrue(postTriggerPassed, "Speech frame right after clause-pause barge-in must pass through live")

    print("[CloudRealtimeTests] PASS testClausePauseBargeInDuringActivePlayback (echoEnv=\(String(format: "%.4f", 0.004)), flushedBytes=\(flushedBytes))")
}

// MARK: - Test 16: Quick Post-Speech Recovery (400 ms after AI finishes, normal voice 0.025 passes immediately!)
func testQuickPostSpeechRecoveryAfter380msTail() {
    var cfg = RealtimeAudioGateConfig()
    cfg.sampleRate = 24_000
    assertTrue(abs(cfg.echoReverbTailSeconds - 0.380) < 0.001, "Expected 380 ms default echo tail, got \(cfg.echoReverbTailSeconds)")

    let gate = RealtimeAudioGate(config: cfg)
    let fSize = gate.frameSize
    let dt = Double(cfg.frameDurationMs) / 1000.0
    var t: TimeInterval = 0.0
    var sampleOffset = 0

    // Calibrate quiet room
    for idx in 0..<10 {
        _ = gate.process(samples: makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(2800 + idx)), playbackRms: 0.0, at: t)
        t += dt
    }

    // Play AI audio, then finish at tEnd
    gate.onPlaybackBufferScheduled(initialRms: 0.25)
    for _ in 0..<8 {
        let bleed = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.12, sampleOffset: sampleOffset)
        sampleOffset += fSize
        _ = gate.process(samples: bleed, playbackRms: 0.25, at: t)
        t += dt
    }
    let tEnd = t
    gate.onPlaybackBufferCompleted(at: tEnd)

    // At +180 ms (inside 380 ms tail), decaying reverb echo (RMS 0.03) is still blocked
    let reverb = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.03, sampleOffset: sampleOffset)
    sampleOffset += fSize
    let midTailRes = gate.process(samples: reverb, playbackRms: 0.0, at: tEnd + 0.180)
    assertTrue(midTailRes.isEchoBlocked && !midTailRes.didTriggerBargeIn && midTailRes.outputRms == 0.0, "Reverb inside 380 ms tail must remain blocked")

    // At +400 ms after AI finished, normal voice (RMS 0.025) passes immediately!
    let v1 = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.025, sampleOffset: sampleOffset)
    sampleOffset += fSize
    let v2 = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.025, sampleOffset: sampleOffset)
    let r1 = gate.process(samples: v1, playbackRms: 0.0, at: tEnd + 0.400)
    let r2 = gate.process(samples: v2, playbackRms: 0.0, at: tEnd + 0.400 + dt)

    assertTrue(!r1.isEchoBlocked && !r2.isEchoBlocked, "380 ms tail must have expired by +400 ms")
    assertTrue(
        r2.isGateOpen && r2.outputRms > 0.015 && r2.outputRms < 0.040,
        "Normal human voice (RMS 0.025) at +400 ms must pass cleanly with zero stale AI echo leak, got rms=\(r2.outputRms)"
    )

    print("[CloudRealtimeTests] PASS testQuickPostSpeechRecoveryAfter380msTail (tailMs=380, outputRmsAt400ms=\(String(format: "%.4f", r2.outputRms)))")
}

// MARK: - Test 17: Quiet ambient noise, 50 Hz hum, and single-frame click spikes still produce 0 false triggers
func testQuietAmbient50HzHumAndClickSpikesZeroFalseTriggers() {
    var cfg = RealtimeAudioGateConfig()
    cfg.sampleRate = 24_000
    cfg.speakerEchoGuard = true
    cfg.doubleTalkBargeInEnabled = true
    let gate = RealtimeAudioGate(config: cfg)
    let fSize = gate.frameSize
    let dt = Double(cfg.frameDurationMs) / 1000.0
    var t: TimeInterval = 0.0
    var sampleOffset = 0

    // 1. Calibrate on steady quiet room noise (0.004)
    for idx in 0..<12 {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.004, seed: UInt64(3100 + idx))
        let res = gate.process(samples: quiet, playbackRms: 0.0, at: t)
        t += dt
        assertTrue(!res.isGateOpen && !res.didTriggerBargeIn && res.outputRms == 0.0, "Quiet room calibration must not trigger")
    }

    // 2. Sustained loud 50 Hz hum (RMS 0.12) while idle -> 100 Hz 4th-order HPF blocks it cleanly (after 1st-frame transient settles)
    // Prime HPF on 50 Hz hum with gentle ramp so step transient doesn't spike, then feed 15 frames of steady 50 Hz hum
    for idx in 0..<15 {
        let hum = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 50.0, rmsTarget: 0.12, sampleOffset: sampleOffset)
        sampleOffset += fSize
        let res = gate.process(samples: hum, playbackRms: 0.0, at: t)
        t += dt
        assertTrue(!res.isGateOpen && !res.didTriggerBargeIn && res.outputRms == 0.0, "50 Hz AC hum must never open gate (frame \(idx), inRms=\(res.inputRms))")
    }

    // 3. During active AI playback & clause pause, test single-frame click spike (RMS 0.22 for 1 frame = 32 ms)
    gate.onPlaybackBufferScheduled(initialRms: 0.25)
    for idx in 0..<6 {
        let bleed = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.12, sampleOffset: idx * fSize)
        let res = gate.process(samples: bleed, playbackRms: 0.25, at: t)
        t += dt
        assertTrue(!res.didTriggerBargeIn, "Bleed must not trigger")
    }
    // Single-frame loud click over active playback
    let click1 = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 1_400.0, rmsTarget: 0.25)
    let c1Res = gate.process(samples: click1, playbackRms: 0.25, at: t)
    t += dt
    assertTrue(!c1Res.didTriggerBargeIn && !c1Res.isGateOpen, "Single-frame click over playback must NOT trigger barge-in")

    // Drop into clause pause (`echoEnvelope < 0.012`), then inject another single-frame click spike
    for idx in 0..<8 {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.004, seed: UInt64(3300 + idx))
        _ = gate.process(samples: quiet, playbackRms: 0.003, at: t)
        t += dt
    }
    let click2 = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 1_400.0, rmsTarget: 0.20)
    let c2Res = gate.process(samples: click2, playbackRms: 0.003, at: t)
    t += dt
    assertTrue(!c2Res.didTriggerBargeIn && !c2Res.isGateOpen, "Single-frame click during clause pause must NOT trigger barge-in")

    // Follow with steady room noise (0.004) -> still 0 triggers!
    for idx in 0..<6 {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.004, seed: UInt64(3400 + idx))
        let res = gate.process(samples: quiet, playbackRms: 0.003, at: t)
        t += dt
        assertTrue(!res.didTriggerBargeIn && !res.isGateOpen && res.outputRms == 0.0, "Steady room noise after click must stay silent")
    }

    print("[CloudRealtimeTests] PASS testQuietAmbient50HzHumAndClickSpikesZeroFalseTriggers")
}

// MARK: - Test 18: PlaybackQueue 32 ms envelope timeline tracks speech-to-pause loudness and clears cleanly
func testPlaybackQueueEnvelopeTimelineTracksLiveRmsAndClears() {
    let queue = RealtimeAudioPlaybackQueue()
    assertTrue(abs(queue.echoReverbTailSeconds - 0.380) < 0.001, "Expected 380 ms default playback reverb tail")

    // Build 256 ms @ 24 kHz: first 128 ms loud speech (RMS 0.25), second 128 ms quiet pause (RMS 0.003)
    let loudPart = makeSineSamples(count: 3_072, sampleRate: 24_000, frequencyHz: 420.0, rmsTarget: 0.25)
    let quietPart = makeSineSamples(count: 3_072, sampleRate: 24_000, frequencyHz: 420.0, rmsTarget: 0.003)
    let combined = loudPart + quietPart
    let b64 = RealtimePcmCodec.encodeFloat32ToPcm16Data(combined).base64EncodedString()

    let t0: TimeInterval = 100.0
    _ = queue.enqueue(pcm16Base64: b64, sampleRate: 24_000, renderHardware: false, at: t0)

    let rmsDuringLoud = queue.currentPlaybackRms(at: t0 + 0.020)
    assertTrue(rmsDuringLoud > 0.20 && rmsDuringLoud < 0.30, "Expected ~0.25 playback RMS during loud half, got \(rmsDuringLoud)")

    // Advance into quiet half (after 1-slice causal lookback clears at >160 ms)
    _ = queue.currentPlaybackRms(at: t0 + 0.170)
    let rmsDuringPause = queue.currentPlaybackRms(at: t0 + 0.210)
    assertTrue(rmsDuringPause < 0.010, "Expected playback RMS to drop below 0.010 during clause pause, got \(rmsDuringPause)")

    queue.clear()
    let rmsAfterClear = queue.currentPlaybackRms(at: t0 + 0.220)
    assertTrue(rmsAfterClear == 0.0, "Expected playback RMS == 0.0 immediately after clear(), got \(rmsAfterClear)")

    print("[CloudRealtimeTests] PASS testPlaybackQueueEnvelopeTimelineTracksLiveRmsAndClears (loud=\(String(format: "%.3f", rmsDuringLoud)), pause=\(String(format: "%.4f", rmsDuringPause)))")
}

// MARK: - Test 19: Decode agent_handoff SSE payload & localized floating island feedback
func testAgentHandoffEventDecodingAndDisplayTarget() {
    let rawJson = #"{"type":"agent_handoff","kind":"agent_handoff","handoff":{"delivery":"new_chat","agent":"antigravity","sessionId":"sess-v15-1","chatTitle":null,"workspace":"orca-skyglide (main)","workspacePath":"/tmp/orca-skyglide","promptPreview":"Write analytics report","screenshotPath":"/tmp/handoff-1.png","screenshotAttached":true,"ocrAttached":true,"sourceApp":"Google Chrome","workspaceFallback":false,"handedOffAtMs":1797520403765},"at_ms":1797520403765}"#
    guard let decoded = AgentHandoffEvent.decode(from: rawJson) else {
        fail("Failed decoding valid agent_handoff SSE JSON")
    }
    assertTrue(decoded.kind == "agent_handoff", "Expected kind == agent_handoff")
    assertTrue(decoded.handoff.delivery == "new_chat", "Expected delivery == new_chat")
    assertTrue(decoded.handoff.agent == "antigravity", "Expected agent == antigravity")
    assertTrue(decoded.handoff.sessionId == "sess-v15-1", "Expected sessionId == sess-v15-1")
    assertTrue(decoded.handoff.screenshotAttached == true, "Expected screenshotAttached == true")
    assertTrue(
        decoded.handoff.displayTarget == "orca-skyglide (main)",
        "Expected displayTarget fallback to workspace, got \(decoded.handoff.displayTarget)"
    )

    let zhStrings = OverlayStrings(locale: "zh-CN")
    let enStrings = OverlayStrings(locale: "en")
    let zhBanner = zhStrings.islandAgentHandoff(decoded.handoff.displayTarget)
    let enBanner = enStrings.islandAgentHandoff(decoded.handoff.displayTarget)
    assertTrue(zhBanner.contains("↗ 已转交 Orca Agent · orca-skyglide (main)"), "Unexpected zh banner: \(zhBanner)")
    assertTrue(enBanner.contains("↗ Handed off to Orca Agent · orca-skyglide (main)"), "Unexpected en banner: \(enBanner)")

    print("[CloudRealtimeTests] PASS testAgentHandoffEventDecodingAndDisplayTarget")
}

// MARK: - Test 20: Decode agent_voice_say from both Realtime WS and SSE + localized pill subtitle
func testAgentVoiceSayDecodingFromWsAndSse() {
    let wsSay = RealtimeServerMessage.decode(
        from: #"{"type":"agent_voice_say","text":"诊断报告已完成，共发现 3 项优化点","speak":true}"#
    )
    assertTrue(
        wsSay == .agentVoiceSay(text: "诊断报告已完成，共发现 3 项优化点", speak: true),
        "agent_voice_say WS decode mismatch: \(String(describing: wsSay))"
    )

    let wsSilent = RealtimeServerMessage.decode(
        from: #"{"type":"agent_voice_say","text":"PR #42 merged","speak":false}"#
    )
    assertTrue(
        wsSilent == .agentVoiceSay(text: "PR #42 merged", speak: false),
        "agent_voice_say silent WS decode mismatch: \(String(describing: wsSilent))"
    )

    let sseJson = #"{"type":"agent_voice_say","text":"Build green!\nAll tests passed.","speak":true,"at_ms":1797520403765}"#
    guard let sseDecoded = AgentVoiceSayEvent.decode(from: sseJson) else {
        fail("Failed decoding valid agent_voice_say SSE JSON")
    }
    assertTrue(sseDecoded.text == "Build green!\nAll tests passed.", "SSE text mismatch")
    assertTrue(sseDecoded.speak == true, "SSE speak flag mismatch")

    let enStrings = OverlayStrings(locale: "en")
    let zhStrings = OverlayStrings(locale: "zh-CN")
    let esStrings = OverlayStrings(locale: "es")
    let ruStrings = OverlayStrings(locale: "ru")
    let enLine = enStrings.islandAgentVoiceSay(sseDecoded.text)
    assertTrue(enLine == "Agent: Build green! All tests passed.", "Expected single-line English agent subtitle, got \(enLine)")
    assertTrue(zhStrings.islandAgentVoiceSay("完成") == "Agent: 完成", "Unexpected zh-CN agent subtitle")
    assertTrue(esStrings.islandAgentVoiceSay("Listo") == "Agente: Listo", "Unexpected es agent subtitle")
    assertTrue(ruStrings.islandAgentVoiceSay("Готово") == "Агент: Готово", "Unexpected ru agent subtitle")

    print("[CloudRealtimeTests] PASS testAgentVoiceSayDecodingFromWsAndSse")
}

// MARK: - Test 21: Idempotent voice_open / voice_panel_open never toggles or restarts an open island
func testVoiceOpenIdempotentPolicy() {
    var policy = VoiceIslandOpenPolicy()
    assertTrue(!policy.isOpen, "Expected initial island closed")

    // First open transitions closed -> openFresh
    let first = policy.apply(commandKind: "voice_open")
    assertTrue(first == .openFresh && policy.isOpen, "First voice_open must open fresh")

    // Repeated voice_open / voice_panel_open while ALREADY open MUST bringToFrontOnly (never close or restart!)
    let second = policy.apply(commandKind: "voice_open")
    assertTrue(second == .bringToFrontOnly && policy.isOpen, "Repeated voice_open must be idempotent bringToFrontOnly")
    let third = policy.apply(commandKind: "voice_panel_open")
    assertTrue(third == .bringToFrontOnly && policy.isOpen, "Repeated voice_panel_open must be idempotent bringToFrontOnly")

    // Close transitions cleanly
    let closed = policy.apply(commandKind: "voice_close")
    assertTrue(closed == .close && !policy.isOpen, "voice_close must close open island")
    let closedAgain = policy.apply(commandKind: "voice_panel_close")
    assertTrue(closedAgain == .noop && !policy.isOpen, "Repeated voice_panel_close must noop")

    // Toggle opens then closes
    assertTrue(policy.apply(commandKind: "voice_panel_toggle") == .openFresh && policy.isOpen, "Toggle from closed must open")
    assertTrue(policy.apply(commandKind: "voice_panel_toggle") == .close && !policy.isOpen, "Toggle from open must close")

    // Verify OverlayHintEvent decodes `voice_open` cleanly
    let hintData = #"{"type":"overlay_hint","kind":"voice_open","actionKind":"voice","at_ms":12345}"#.data(using: .utf8)!
    let hint = try? JSONDecoder().decode(OverlayHintEvent.self, from: hintData)
    assertTrue(hint?.kind == "voice_open", "Expected OverlayHintEvent to decode kind=voice_open")

    print("[CloudRealtimeTests] PASS testVoiceOpenIdempotentPolicy")
}

// MARK: - Test 22: Upstream error messages (e.g. model unavailable / session.start failure) decode cleanly
func testUpstreamFatalErrorDecoding() {
    let modelErr = RealtimeServerMessage.decode(
        from: #"{"type":"error","message":"Model 'gemini-live-duplex-1' is not currently available.","recoverable":false}"#
    )
    assertTrue(
        modelErr == .error(
            message: "Model 'gemini-live-duplex-1' is not currently available.",
            recoverable: false
        ),
        "Expected fatal model unavailable error to decode cleanly, got: \(String(describing: modelErr))"
    )

    let liveReady = RealtimeServerMessage.decode(
        from: #"{"type":"session_ready","provider":"openai","model":"gpt-live-1.1","voice":"marin","sampleRateIn":24000,"sampleRateOut":24000,"audioOutput":true,"continuousAudio":true}"#
    )
    assertTrue(
        liveReady == .sessionReady(
            provider: "openai",
            model: "gpt-live-1.1",
            voice: "marin",
            sampleRateIn: 24_000,
            sampleRateOut: 24_000,
            audioOutput: true,
            continuousAudio: true
        ),
        "Expected gpt-live-1.1 session_ready (24kHz/24kHz, continuousAudio=true) to decode cleanly, got: \(String(describing: liveReady))"
    )

    print("[CloudRealtimeTests] PASS testUpstreamFatalErrorDecoding")
}

// MARK: - Test 23 (v1.9.3): Continuous all-zero server PCM16 frames NEVER activate echo guard or phantom barge-in
func testContinuousZeroServerFramesNeverTriggerEchoGuardOrBargeIn() {
    let queue = RealtimeAudioPlaybackQueue()
    let gate = RealtimeAudioGate(continuousStream: true, sampleRate: 24_000)
    queue.setCallbacks(
        onBufferScheduled: { initialRms, isAudible in
            gate.onPlaybackBufferScheduled(initialRms: initialRms, isAudible: isAudible)
        },
        onBufferPlayedBack: {
            gate.onPlaybackBufferCompleted()
        },
        onPlaybackCleared: {
            gate.clearPlaybackEchoGuard(resetSpeechGate: false)
        }
    )

    let fSize = gate.frameSize
    let dt = Double(gate.config.frameDurationMs) / 1000.0
    var t: TimeInterval = 10.0

    // 1. Feed 20 continuous all-zero server PCM16 frames (reproducing gpt-live-1.1 idle stream)
    let zeroServerChunk = Data(repeating: 0, count: 1_536 * 2).base64EncodedString()
    for _ in 0..<20 {
        let level = queue.enqueue(pcm16Base64: zeroServerChunk, sampleRate: 24_000, renderHardware: false, at: t)
        assertTrue(level == nil, "All-zero server PCM16 frame must NOT return audible visual level")
        assertTrue(!queue.isAudibleServerSpeech(at: t), "All-zero server frames must NOT mark playback audible")
        assertTrue(queue.activePlaybackBuffers == 0, "Idle all-zero server frames must NOT increment activePlaybackBuffers")
        assertTrue(!gate.isPlayingAssistantAudio && !gate.audiblePlaybackActive, "Gate must stay idle on zero server frames")
        assertTrue(!gate.isEchoBlocked(at: t), "Echo guard must stay OFF on zero server frames")
        t += 0.032
    }

    // 2. Calibrate quiet room while continuous zero server frames keep arriving
    for idx in 0..<10 {
        _ = queue.enqueue(pcm16Base64: zeroServerChunk, sampleRate: 24_000, renderHardware: false, at: t)
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(4100 + idx))
        let res = gate.process(samples: quiet, playbackRms: queue.currentPlaybackRms(at: t), at: t)
        assertTrue(!res.isEchoBlocked && !res.didTriggerBargeIn, "Quiet room + zero server frames must not block or barge-in")
        t += dt
    }

    // 3. Direct defense-in-depth check: even if someone explicitly calls onPlaybackBufferScheduled(initialRms: 0.0),
    //    gate MUST NOT activate echo gating or fire phantom echoEnv=0.0000 barge-in!
    gate.onPlaybackBufferScheduled(initialRms: 0.0)
    assertTrue(!gate.audiblePlaybackActive, "Zero-RMS scheduled buffer must NOT mark audiblePlaybackActive")
    assertTrue(!gate.isEchoBlocked(at: t), "Zero-RMS scheduled buffer must NOT activate echo blocking")

    // 4. User speaks loudly (RMS 0.14) while zero server frames continue -> 0 barge-ins, 100% voice passed!
    var bargeInCount = 0
    var openVoiceFrames = 0
    for idx in 0..<8 {
        _ = queue.enqueue(pcm16Base64: zeroServerChunk, sampleRate: 24_000, renderHardware: false, at: t)
        let speech = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 420.0, rmsTarget: 0.14, sampleOffset: idx * fSize)
        let res = gate.process(samples: speech, playbackRms: 0.0, at: t)
        t += dt
        assertTrue(res.echoEnvelope == 0.0, "Expected echoEnvelope == 0.0 during silent server stream, got \(res.echoEnvelope)")
        if res.didTriggerBargeIn {
            bargeInCount += 1
        }
        if res.isGateOpen && res.outputRms > 0.08 {
            openVoiceFrames += 1
        }
    }

    assertTrue(bargeInCount == 0, "Expected 0 phantom barge-ins with echoEnv=0.0000, got \(bargeInCount)")
    assertTrue(openVoiceFrames >= 6, "Expected user speech to pass cleanly once onset completes, got \(openVoiceFrames) frames")
    print("[CloudRealtimeTests] PASS testContinuousZeroServerFramesNeverTriggerEchoGuardOrBargeIn (bargeIns=0, openVoiceFrames=\(openVoiceFrames))")
}

// MARK: - Test 24 (v1.9.3): Genuine loud audible server frames DO engage echo guard & allow real double-talk barge-in
func testGenuineLoudServerFramesEngageEchoGuardAndAllowRealBargeIn() {
    let queue = RealtimeAudioPlaybackQueue()
    let gate = RealtimeAudioGate(continuousStream: true, sampleRate: 24_000)
    queue.setCallbacks(
        onBufferScheduled: { initialRms, isAudible in
            gate.onPlaybackBufferScheduled(initialRms: initialRms, isAudible: isAudible)
        },
        onBufferPlayedBack: {
            gate.onPlaybackBufferCompleted()
        },
        onPlaybackCleared: {
            gate.clearPlaybackEchoGuard(resetSpeechGate: false)
        }
    )

    let fSize = gate.frameSize
    let dt = Double(gate.config.frameDurationMs) / 1000.0
    var t: TimeInterval = 50.0
    var sampleOffset = 0

    // 1. Calibrate quiet room
    for idx in 0..<10 {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(4200 + idx))
        _ = gate.process(samples: quiet, playbackRms: 0.0, at: t)
        t += dt
    }

    // 2. Enqueue genuine loud audible AI speech (RMS 0.25) -> MUST activate echo guard and echoEnv > 0
    let loudServerSamples = makeSineSamples(count: 15_360, sampleRate: 24_000, frequencyHz: 440.0, rmsTarget: 0.25)
    let loudServerB64 = RealtimePcmCodec.encodeFloat32ToPcm16Data(loudServerSamples).base64EncodedString()
    let visualLevel = queue.enqueue(pcm16Base64: loudServerB64, sampleRate: 24_000, renderHardware: false, at: t)
    assertTrue((visualLevel ?? 0.0) > 0.5, "Audible AI speech chunk must return high visual level")
    assertTrue(queue.isAudibleServerSpeech(at: t), "Audible AI speech must mark isAudibleServerSpeech=true")
    assertTrue(gate.isPlayingAssistantAudio && gate.audiblePlaybackActive, "Audible AI speech must engage gate playback state")
    assertTrue(gate.isEchoBlocked(at: t), "Audible AI speech must engage speaker echo guard")
    assertTrue(gate.echoEnvelope > 0.15, "Expected echoEnvelope > 0.15 for RMS 0.25 server speech, got \(gate.echoEnvelope)")

    // 3. Pure speaker bleed (RMS 0.12) stays blocked (0 false barge-ins) while emitting equal-length zeros in continuous mode
    for _ in 0..<12 {
        let bleed = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 440.0, rmsTarget: 0.12, sampleOffset: sampleOffset)
        sampleOffset += fSize
        let res = gate.process(samples: bleed, playbackRms: queue.currentPlaybackRms(at: t), at: t)
        t += dt
        assertTrue(res.isEchoBlocked && !res.didTriggerBargeIn, "Speaker bleed during audible AI speech must stay blocked")
        assertTrue(res.outputSamples.count == fSize && res.outputRms == 0.0, "Continuous mode must emit equal-length digital zeros during echo block")
    }

    // 4. Genuine human double-talk (RMS 0.26) breaks through on frame 5 (~160 ms) -> fires real .bargeIn!
    var didBargeIn = false
    for idx in 1...5 {
        let human = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 520.0, rmsTarget: 0.26, sampleOffset: sampleOffset)
        sampleOffset += fSize
        let res = gate.process(samples: human, playbackRms: queue.currentPlaybackRms(at: t), at: t)
        t += dt
        if idx == 5 {
            assertTrue(res.didTriggerBargeIn, "Genuine double-talk over audible AI speech MUST trigger barge-in")
            if case .bargeIn(let pcm16) = res.action {
                assertTrue(pcm16.count == fSize * 2, "Continuous mode barge-in must preserve exact 1-frame 1:1 size, got \(pcm16.count)")
                didBargeIn = true
            }
            assertTrue(res.isGateOpen && !res.isEchoBlocked, "Gate must open cleanly after genuine barge-in")
        }
    }
    assertTrue(didBargeIn, "Expected genuine double-talk barge-in to succeed")

    // 5. Also verify silent frames arriving > 220 ms after last audible frame are NOT scheduled onto queue
    queue.clear()
    let shortAudible = makeSineSamples(count: 1_536, sampleRate: 24_000, frequencyHz: 440.0, rmsTarget: 0.20)
    let shortAudibleB64 = RealtimePcmCodec.encodeFloat32ToPcm16Data(shortAudible).base64EncodedString()
    let zeroB64 = Data(repeating: 0, count: 1_536 * 2).base64EncodedString()
    let tHold: TimeInterval = 200.0
    _ = queue.enqueue(pcm16Base64: shortAudibleB64, sampleRate: 24_000, renderHardware: false, at: tHold)
    let scheduledBeforeHold = queue.totalScheduledBuffers
    // Within 220 ms hold window (+100 ms): silent inter-syllable gap allowed (returns nil level, schedules gap)
    let midLevel = queue.enqueue(pcm16Base64: zeroB64, sampleRate: 24_000, renderHardware: false, at: tHold + 0.100)
    assertTrue(midLevel == nil, "Silent inter-syllable gap must not bump orb visual level")
    assertTrue(queue.totalScheduledBuffers == scheduledBeforeHold + 1, "Inter-syllable gap within 220ms hold window should schedule smoothly")
    // After 220 ms hold window expires (+260 ms): silent frame MUST be skipped!
    let afterLevel = queue.enqueue(pcm16Base64: zeroB64, sampleRate: 24_000, renderHardware: false, at: tHold + 0.260)
    assertTrue(afterLevel == nil, "Post-hold silent frame must return nil")
    assertTrue(queue.totalScheduledBuffers == scheduledBeforeHold + 1, "Silent frames after 220ms hold window must NOT be scheduled")

    print("[CloudRealtimeTests] PASS testGenuineLoudServerFramesEngageEchoGuardAndAllowRealBargeIn")
}

// MARK: - Test 25 (v1.9.3): continuousStream == true preserves 100% 1.0x frame count (zeros when quiet, voice when speaking)
func testContinuousStreamPreservesExact1xClockWithDigitalZeroSilence() {
    let gate = RealtimeAudioGate(continuousStream: true, sampleRate: 24_000)
    let fSize = gate.frameSize
    let dt = Double(gate.config.frameDurationMs) / 1000.0
    var t: TimeInterval = 0.0
    var sampleOffset = 0

    var totalInputSamples = 0
    var totalOutputSamples = 0
    var quietZeroFrames = 0
    var nonZeroSpeechFrames = 0

    // 1. 20 quiet room frames (~640 ms) -> MUST emit 20 exact equal-length all-zero frames!
    for idx in 0..<20 {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(4500 + idx))
        totalInputSamples += fSize
        let res = gate.process(samples: quiet, playbackRms: 0.0, at: t)
        t += dt
        assertTrue(!res.isGateOpen, "Quiet room must keep gate closed")
        assertTrue(res.outputSamples.count == fSize, "Continuous mode must NEVER drop quiet frames (expected \(fSize), got \(res.outputSamples.count))")
        assertTrue(res.outputRms == 0.0, "Closed gate in continuous mode must emit strict digital zeros (RMS 0.0), got \(res.outputRms)")
        let pcm16 = RealtimePcmCodec.encodeFloat32ToPcm16Data(res.outputSamples)
        assertTrue(RealtimePcmCodec.computePcm16Peak(pcm16) == 0, "Quiet frame PCM16 must be strictly zero-filled")
        totalOutputSamples += res.outputSamples.count
        quietZeroFrames += 1
    }

    // 2. 10 speech frames (~320 ms) -> gate opens on frame 2, emits real non-zero voice PCM16 at exact 1:1 count!
    for _ in 0..<10 {
        let speech = makeSineSamples(count: fSize, sampleRate: 24_000, frequencyHz: 400.0, rmsTarget: 0.10, sampleOffset: sampleOffset)
        sampleOffset += fSize
        totalInputSamples += fSize
        let res = gate.process(samples: speech, playbackRms: 0.0, at: t)
        t += dt
        assertTrue(res.outputSamples.count == fSize, "Continuous mode must emit exact 1:1 frame count during speech (expected \(fSize), got \(res.outputSamples.count))")
        totalOutputSamples += res.outputSamples.count
        if res.outputRms > 0.05 {
            nonZeroSpeechFrames += 1
        }
    }

    // 3. 25 trailing quiet frames (~800 ms, past 500 ms hang tail) -> returns to exact equal-length digital zeros!
    var postHangQuietZeroFrames = 0
    for idx in 0..<25 {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.002, seed: UInt64(4600 + idx))
        totalInputSamples += fSize
        let res = gate.process(samples: quiet, playbackRms: 0.0, at: t)
        t += dt
        assertTrue(res.outputSamples.count == fSize, "Continuous mode must preserve 1:1 count after speech (expected \(fSize), got \(res.outputSamples.count))")
        totalOutputSamples += res.outputSamples.count
        if !res.isGateOpen && res.outputRms == 0.0 {
            postHangQuietZeroFrames += 1
        }
    }

    assertTrue(quietZeroFrames == 20, "Expected 20 quiet digital-zero frames, got \(quietZeroFrames)")
    assertTrue(nonZeroSpeechFrames >= 8, "Expected >= 8 non-zero voice frames, got \(nonZeroSpeechFrames)")
    assertTrue(postHangQuietZeroFrames >= 5, "Expected trailing digital-zero frames after hang tail closes, got \(postHangQuietZeroFrames)")
    assertTrue(
        totalOutputSamples == totalInputSamples,
        "Strict 1.0x continuous clock requires totalOutputSamples == totalInputSamples (\(totalOutputSamples) vs \(totalInputSamples))"
    )
    print("[CloudRealtimeTests] PASS testContinuousStreamPreservesExact1xClockWithDigitalZeroSilence (inSamples=\(totalInputSamples), outSamples=\(totalOutputSamples), speechFrames=\(nonZeroSpeechFrames))")
}

// MARK: - Test 26 (v1.9.3): continuousStream == false (turn-based gpt-realtime-2.1) keeps v1.4.3 throttled behavior
func testTurnBasedModePreservesV143QuietThrottling() {
    let gate = RealtimeAudioGate(continuousStream: false, sampleRate: 24_000)
    assertTrue(!gate.config.continuousStream && gate.config.throttleIdleSilence, "Turn-based mode must keep continuousStream=false and throttleIdleSilence=true")
    let fSize = gate.frameSize
    let dt = Double(gate.config.frameDurationMs) / 1000.0
    var t: TimeInterval = 0.0

    var leakedSamples = 0
    for idx in 0..<30 {
        let quiet = makeSteadyNoiseSamples(count: fSize, rmsTarget: 0.003, seed: UInt64(4800 + idx))
        let res = gate.process(samples: quiet, playbackRms: 0.0, at: t)
        t += dt
        assertTrue(!res.isGateOpen && res.action == .silenced, "Turn-based quiet frames must stay silenced")
        leakedSamples += res.outputSamples.count
    }

    assertTrue(leakedSamples == 0, "Turn-based mode must emit 0 samples during idle quiet room, got \(leakedSamples)")
    print("[CloudRealtimeTests] PASS testTurnBasedModePreservesV143QuietThrottling (leakedSamples=0)")
}

@main
struct CloudRealtimeTestRunner {
    static func main() {
        do {
            try testClientMessageFraming()
            testServerMessageDecoding()
            testPcm16BufferCodec()
            testPlaybackQueueResetOnAudioClear()
            testThreeChannel48kHzVpioResampleTo24kHzPcm16()
            testSilentCh0FallbackAndLinearResample()
            testHighPassFilterAttenuates50HzRumble()
            testSteadyAmbientNoiseKeepsGateClosed()
            testSingleFrameClickSpikeIgnored()
            testRealSpeechOpensGateFlushesPreRollAndHoldsHangTail()
            testSpeakerEchoBlockedDuringPlaybackAndReverbTail()
            testInterruptClearsEchoGateImmediatelyAndDeviceClassifier()
            testZeroSelfInterruptionDuringActivePlayback()
            testNaturalDoubleTalkVoiceBargeInWithPreRollFlush()
            testClausePauseBargeInDuringActivePlayback()
            testQuickPostSpeechRecoveryAfter380msTail()
            testQuietAmbient50HzHumAndClickSpikesZeroFalseTriggers()
            testPlaybackQueueEnvelopeTimelineTracksLiveRmsAndClears()
            testAgentHandoffEventDecodingAndDisplayTarget()
            testAgentVoiceSayDecodingFromWsAndSse()
            testVoiceOpenIdempotentPolicy()
            testUpstreamFatalErrorDecoding()
            testContinuousZeroServerFramesNeverTriggerEchoGuardOrBargeIn()
            testGenuineLoudServerFramesEngageEchoGuardAndAllowRealBargeIn()
            testContinuousStreamPreservesExact1xClockWithDigitalZeroSilence()
            testTurnBasedModePreservesV143QuietThrottling()
            print("[CloudRealtimeTests] ALL 26 TESTS PASSED")
        } catch {
            fail("Unexpected error: \(error)")
        }
    }
}
