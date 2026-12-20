import Foundation

struct OutputRules {
    private enum Rule {
        case lowercase, replace(NSRegularExpression, String)
    }
    private var rules: [Rule] = []

    private struct Failure: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    init(_ source: String) throws {
        if source.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return }
        guard let items = try JSONSerialization.jsonObject(with: Data(source.utf8)) as? [Any] else {
            throw Failure(message:"Expected a JSON array.")
        }
        for (index, item) in items.enumerated() {
            if item as? String == "lowercase" {
                rules.append(.lowercase)
                continue
            }
            guard let obj = item as? [String:String], obj.count == 2,
                  let pattern = obj["pattern"], let regex = try? NSRegularExpression(pattern: pattern),
                  let replacement = obj["replace"],
                  !replacement.unicodeScalars.contains(where: { $0.properties.generalCategory == .control }) else {
                throw Failure(message:"Invalid rule \(index + 1). Check pattern and replace.")
            }
            rules.append(.replace(regex, replacement))
        }
    }

    func apply(_ input: String) throws -> String {
        if rules.isEmpty { return input }
        let limit = input.utf8.count * 4 + 1024
        var text = input
        for rule in rules {
            switch rule {
            case .lowercase: text = text.lowercased()
            case .replace(let regex, let replacement):
                let source = text as NSString
                var result = ""
                var end = 0
                let deadline = ProcessInfo.processInfo.systemUptime + 1
                var stopped = false
                regex.enumerateMatches(in: text, options: .reportProgress, range: NSRange(location:0,length:source.length)) { match, _, stop in
                    if result.utf8.count > limit || ProcessInfo.processInfo.systemUptime > deadline {
                        stopped = true
                        stop.pointee = true
                        return
                    }
                    guard let match = match else { return }
                    result += source.substring(with:NSRange(location:end,length:match.range.location - end))
                    result += regex.replacementString(for:match,in:source as String,offset:0,template:replacement)
                    end = NSMaxRange(match.range)
                }
                guard !stopped else { throw Failure(message:"Regex exceeded the time or output limit.") }
                text = result + source.substring(from:end)
            }
            guard text.utf8.count <= limit else { throw Failure(message:"Output too long.") }
        }
        return text.split(whereSeparator: { $0.isWhitespace }).joined(separator:" ")
    }
}
