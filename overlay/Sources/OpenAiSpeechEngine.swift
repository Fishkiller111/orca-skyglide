import AVFoundation
import Foundation

/// Captures 16 kHz mono Int16 PCM in memory and encodes to WAV for daemon `POST /voice/transcribe`.
private final class WavRecorderBridge: @unchecked Sendable {
    private let audioEngine = AVAudioEngine()
    private let lock = NSLock()
    private var samples: [Int16] = []
    private var converter: AVAudioConverter?
    private var targetFormat: AVAudioFormat?
    private var recording = false
    private let maxSamples = 16_000 * 26 // 26s hard ceiling at 16 kHz

    func start() throws {
        let inputNode = audioEngine.inputNode
        let inputFormat = inputNode.outputFormat(forBus: 0)
        guard inputFormat.sampleRate > 0, inputFormat.channelCount > 0 else {
            throw NSError(
                domain: "SkyGlideOpenAiSpeech",
                code: -1,
                userInfo: [NSLocalizedDescriptionKey: "No active audio input device detected"]
            )
        }
        guard let outFormat = AVAudioFormat(
            commonFormat: .pcmFormatInt16,
            sampleRate: 16_000,
            channels: 1,
            interleaved: true
        ) else {
            throw NSError(
                domain: "SkyGlideOpenAiSpeech",
                code: -2,
                userInfo: [NSLocalizedDescriptionKey: "Unable to create 16kHz mono PCM format"]
            )
        }
        guard let conv = AVAudioConverter(from: inputFormat, to: outFormat) else {
            throw NSError(
                domain: "SkyGlideOpenAiSpeech",
                code: -3,
                userInfo: [NSLocalizedDescriptionKey: "Unable to create AVAudioConverter to 16kHz PCM"]
            )
        }

        lock.lock()
        samples.removeAll(keepingCapacity: true)
        converter = conv
        targetFormat = outFormat
        recording = true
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
        let active = recording
        let conv = converter
        let outFmt = targetFormat
        lock.unlock()

        guard active, let conv, let outFmt else { return }

        let ratio = outFmt.sampleRate / buffer.format.sampleRate
        let capacity = max(1024, AVAudioFrameCount(Double(buffer.frameLength) * ratio) + 64)
        guard let outBuf = AVAudioPCMBuffer(pcmFormat: outFmt, frameCapacity: capacity) else { return }

        var error: NSError?
        var provided = false
        conv.convert(to: outBuf, error: &error) { _, outStatus in
            if provided {
                outStatus.pointee = .noDataNow
                return nil
            }
            provided = true
            outStatus.pointee = .haveData
            return buffer
        }

        guard error == nil, outBuf.frameLength > 0, let int16Ptr = outBuf.int16ChannelData else { return }
        let frameCount = Int(outBuf.frameLength)
        let chunk = UnsafeBufferPointer(start: int16Ptr[0], count: frameCount)

        lock.lock()
        if samples.count < maxSamples {
            let remaining = maxSamples - samples.count
            samples.append(contentsOf: chunk.prefix(remaining))
        }
        lock.unlock()
    }

    func stopAndEncodeWav() -> Data {
        lock.lock()
        recording = false
        let captured = samples
        samples.removeAll(keepingCapacity: false)
        converter = nil
        targetFormat = nil
        lock.unlock()

        audioEngine.inputNode.removeTap(onBus: 0)
        if audioEngine.isRunning {
            audioEngine.stop()
        }

        return Self.encodePcm16MonoWav(samples: captured, sampleRate: 16_000)
    }

    static func encodePcm16MonoWav(samples: [Int16], sampleRate: UInt32) -> Data {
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

@MainActor
final class OpenAiSpeechEngine {
    private let bridge = WavRecorderBridge()
    private var isRecording = false

    var active: Bool { isRecording }

    func startRecording(
        presetLabel: String? = nil,
        onStatus: @escaping @MainActor (String) -> Void,
        onError: @escaping @MainActor (String) -> Void
    ) {
        guard !isRecording else { return }
        isRecording = true

        let targetLabel = (presetLabel?.isEmpty == false ? presetLabel! : "Daemon ASR")
        Task { @MainActor [weak self] in
            guard let self else { return }
            // Request microphone permission ONLY when user clicks Start Recording.
            let granted = await AVCaptureDevice.requestAccess(for: .audio)
            guard granted else {
                self.isRecording = false
                onError("Microphone permission denied. Grant access in System Settings -> Privacy & Security -> Microphone.")
                return
            }
            do {
                try self.bridge.start()
                onStatus("Recording 16kHz WAV for \(targetLabel)...")
            } catch {
                self.isRecording = false
                onError("Failed to start microphone capture: \(error.localizedDescription)")
            }
        }
    }

    func stopAndTranscribe(
        client: OverlayClient,
        language: String?
    ) async throws -> VoiceTranscribeResponse {
        isRecording = false
        let wav = bridge.stopAndEncodeWav()
        // Daemon /voice/transcribe routes both `local-whisper` (Metal) and `openai-compatible`
        // with a 60s cold-load timeout.
        return try await client.transcribeWav(wav, language: language)
    }

    func cancelRecording() {
        guard isRecording else { return }
        isRecording = false
        _ = bridge.stopAndEncodeWav()
    }
}
