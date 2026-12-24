import Foundation
import AVFoundation
import Security

enum Failure: LocalizedError {
    case message(String)
    var errorDescription: String? {
        switch self { case .message(let message): return message }
    }
}

enum Secret {
    static let query: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: "com.v4rgas.yappr",
        kSecAttrAccount as String: "Groq"
    ]
    static func get() throws -> String? {
        var request = query
        request[kSecReturnData as String] = true
        var value: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &value)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = value as? Data else {
            throw Failure.message("Unlock your login keychain and try again.")
        }
        return String(data: data, encoding: .utf8)
    }
    static func set(_ key: String) throws {
        let update = [kSecValueData as String: Data(key.utf8)]
        var status = SecItemUpdate(query as CFDictionary, update as CFDictionary)
        if status == errSecItemNotFound {
            var item = query
            item[kSecValueData as String] = Data(key.utf8)
            status = SecItemAdd(item as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw Failure.message("Could not save the key to Keychain.") }
    }
}

final class Microphone {
    private let engine = AVAudioEngine()
    private let lock = NSLock()
    private var samples = Data()
    private var peak: Float = 0
    private var active = false

    func start() throws {
        let input = engine.inputNode
        let source = input.outputFormat(forBus: 0)
        guard source.sampleRate > 0, source.channelCount > 0,
              let target = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16000, channels: 1, interleaved: true),
              let converter = AVAudioConverter(from: source, to: target) else {
            throw Failure.message("No working audio input. Check your microphone.")
        }
        lock.lock()
        samples = Data()
        peak = 0
        active = true
        lock.unlock()
        input.installTap(onBus: 0, bufferSize: 2048, format: source) { [weak self] buffer, _ in
            let capacity = AVAudioFrameCount(ceil(Double(buffer.frameLength) * 16000 / source.sampleRate)) + 64
            guard let self = self, let out = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: capacity) else { return }
            var consumed = false
            let status = converter.convert(to: out, error: nil) { _, flag in
                if consumed { flag.pointee = .noDataNow; return nil }
                consumed = true
                flag.pointee = .haveData
                return buffer
            }
            guard status != .error, let bytes = out.int16ChannelData?[0], out.frameLength > 0 else { return }
            let count = Int(out.frameLength)
            var level: Float = 0
            for i in 0..<count { level = max(level, abs(Float(bytes[i]))) }
            self.lock.lock()
            defer { self.lock.unlock() }
            if self.active {
                self.samples.append(Data(bytes: bytes, count: count * 2))
                self.peak = max(self.peak, min(1, level / 6000))
            }
        }
        do { try engine.start() }
        catch { _ = stop(); throw error }
    }

    func meter() -> Float {
        lock.lock()
        defer { lock.unlock() }
        let value = peak
        peak = 0
        return value
    }

    func stop() -> Data {
        engine.stop()
        engine.inputNode.removeTap(onBus: 0)
        lock.lock()
        defer { lock.unlock() }
        active = false
        let result = samples
        samples = Data()
        return result
    }
}

struct Cost: Codable {
    var seconds = 0.0, billed = 0.0, speech = 0.0, cleanup = 0.0
    var input = 0, cached = 0, output = 0
    var total: Double { speech + cleanup }
    var line: String { String(format: "%.1f min   $%.5f", seconds / 60, total) }
    static func + (a: Cost, b: Cost) -> Cost {
        Cost(seconds: a.seconds + b.seconds, billed: a.billed + b.billed,
             speech: a.speech + b.speech, cleanup: a.cleanup + b.cleanup,
             input: a.input + b.input, cached: a.cached + b.cached, output: a.output + b.output)
    }
    mutating func charge(audio: Double, usage: [String:Any]) {
        if audio > 0 {
            seconds += audio
            billed += max(10,audio)
            speech += max(10,audio) * 0.111 / 3600
        }
        let tokens = usage["prompt_tokens"] as? Int ?? 0
        let details = usage["prompt_tokens_details"] as? [String:Any]
        let hit = min(tokens, details?["cached_tokens"] as? Int ?? 0)
        let generated = usage["completion_tokens"] as? Int ?? 0
        input += tokens
        cached += hit
        output += generated
        cleanup += (0.33 * (Double(tokens) - Double(hit) / 2) + 0.71 * Double(generated)) / 1_000_000
    }
}

// What requested the transcription. Each mode counts under its own defaults key,
// because dictation and --transcribe run in different processes.
enum Mode: String {
    case dictation = "usage"
    case transcribe = "usageTranscribe"
}

struct Usage: Codable {
    var day = Date()
    var today = Cost(), total = Cost()
    static func load(_ mode: Mode) -> Usage {
        guard let data = UserDefaults.standard.data(forKey: mode.rawValue),
              var saved = try? JSONDecoder().decode(Usage.self, from: data) else { return Usage() }
        if !Calendar.current.isDateInToday(saved.day) { saved.day = Date(); saved.today = Cost() }
        return saved
    }
    static func record(_ mode: Mode, audio: Double = 0, usage: [String:Any] = [:]) {
        var current = load(mode)
        current.today.charge(audio: audio, usage: usage)
        current.total.charge(audio: audio, usage: usage)
        UserDefaults.standard.set(try? JSONEncoder().encode(current), forKey: mode.rawValue)
    }
}

func wav(_ pcm: Data) -> Data {
    var out = Data()
    func tag(_ s: String) { out.append(Data(s.utf8)) }
    func number<T: FixedWidthInteger>(_ n: T) {
        var value = n.littleEndian
        withUnsafeBytes(of: &value) { out.append(contentsOf: $0) }
    }
    tag("RIFF"); number(UInt32(pcm.count + 36)); tag("WAVEfmt ")
    number(UInt32(16)); number(UInt16(1)); number(UInt16(1))
    number(UInt32(16000)); number(UInt32(32000)); number(UInt16(2)); number(UInt16(16))
    tag("data"); number(UInt32(pcm.count)); out.append(pcm)
    return out
}

struct Groq {
    let key: String
    let language: String?
    let prompt: String
    let rules: OutputRules
    let mode: Mode

    private func post(_ path: String, _ type: String, _ body: Data) async throws -> [String:Any] {
        var request = URLRequest(url: URL(string: "https://api.groq.com/openai/v1/" + path)!)
        request.httpMethod = "POST"
        request.setValue(type, forHTTPHeaderField: "Content-Type")
        request.setValue("Bearer " + key, forHTTPHeaderField: "Authorization")
        request.timeoutInterval = 45
        request.httpBody = body
        let session = URLSession(configuration: .ephemeral)
        defer { session.finishTasksAndInvalidate() }
        let (data, response) = try await session.data(for: request)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        guard status == 200, let json = try JSONSerialization.jsonObject(with: data) as? [String:Any] else {
            throw Failure.message(status == 401 ? "Replace your Groq API key in the menu." : "Groq request failed (HTTP \(status)).")
        }
        return json
    }

    func transcribe(_ pcm: Data) async throws -> String {
        let boundary = UUID().uuidString
        var form = Data()
        func append(_ text: String) { form.append(Data(text.utf8)) }
        func field(_ name: String, _ content: String) {
            append("--\(boundary)\r\nContent-Disposition: form-data; name=\"\(name)\"\r\n\r\n\(content)\r\n")
        }
        field("model", "whisper-large-v3")
        if let language = language { field("language", language) }
        append("--\(boundary)\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n")
        form.append(wav(pcm))
        append("\r\n--\(boundary)--\r\n")
        let result = try await post("audio/transcriptions","multipart/form-data; boundary=\(boundary)",form)
        Usage.record(mode, audio: Double(pcm.count) / 32000)
        guard let raw = result["text"] as? String, !raw.isEmpty else { return "" }
        let body: [String:Any] = [
            "model":"openai/gpt-oss-120b","reasoning_effort":"low","temperature":0,
            "messages":[["role":"system","content":prompt],["role":"user","content":raw]]
        ]
        var text = raw
        if !prompt.trimmingCharacters(in:.whitespacesAndNewlines).isEmpty,
           let response = try? await post("chat/completions","application/json",JSONSerialization.data(withJSONObject:body)) {
            Usage.record(mode, usage:response["usage"] as? [String:Any] ?? [:])
            if let choices = response["choices"] as? [[String:Any]],
               let message = choices.first?["message"] as? [String:Any],
               let content = message["content"] as? String,
               !content.isEmpty, content.utf8.count <= raw.utf8.count * 2 + 12, !content.contains("<think>") {
                text = content
            }
        }
        let plain = text.components(separatedBy: .controlCharacters).joined(separator:" ")
            .split(whereSeparator: { $0.isWhitespace }).joined(separator:" ")
        return try rules.apply(plain)
    }
}
