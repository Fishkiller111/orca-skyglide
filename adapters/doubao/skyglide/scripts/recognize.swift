// Offline OCR of one SkyGlide image. No display, window or network API.
import Foundation
import Vision

let request = VNRecognizeTextRequest()
request.recognitionLevel = .accurate
request.recognitionLanguages = ["zh-Hans", "en-US"]
request.usesLanguageCorrection = false
do {
    let handler = VNImageRequestHandler(url: URL(fileURLWithPath: CommandLine.arguments[1]), options: [:])
    try handler.perform([request])
    var results: [[String: Any]] = []
    for observation in request.results ?? [] {
        guard let candidate = observation.topCandidates(1).first else { continue }
        let b = observation.boundingBox
        results.append(["x": Int((b.midX * 999).rounded()), "y": Int(((1-b.midY) * 999).rounded()),
                        "text": candidate.string, "confidence": Int(candidate.confidence * 100)])
    }
    FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject: results))
} catch { exit(1) }
