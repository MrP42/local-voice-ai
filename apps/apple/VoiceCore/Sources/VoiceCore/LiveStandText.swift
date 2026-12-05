import Foundation

/// Frozen Unicode White_Space set, identical to Rust; U+200B is content.
enum StandText {
    static func whitespace(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.value {
        case 0x0009...0x000D, 0x0020, 0x0085, 0x00A0, 0x1680,
             0x2000...0x200A, 0x2028, 0x2029, 0x202F, 0x205F, 0x3000: return true
        default: return false
        }
    }
    static func trim(_ text: String) -> String {
        let scalars = text.unicodeScalars
        let start = scalars.firstIndex { !whitespace($0) } ?? scalars.endIndex
        let end = scalars.lastIndex { !whitespace($0) }.map { scalars.index(after: $0) } ?? start
        return String(scalars[start..<end])
    }
    static func sentenceCount(_ text: String) -> Int {
        var count = 0, content = false
        for scalar in text.unicodeScalars {
            if [46, 33, 63].contains(scalar.value) {
                if content { count += 1; content = false }
            } else if !whitespace(scalar) { content = true }
        }
        return count + (content ? 1 : 0)
    }
    /// First five sentences, at most 1000 Unicode scalars, without normalization.
    static func shortSummary(_ text: String) -> String {
        var sentences = 0, content = false, summary = ""
        for scalar in trim(text).unicodeScalars.prefix(1000) {
            if sentences == 5 && !whitespace(scalar) { break }
            summary.unicodeScalars.append(scalar)
            if [46, 33, 63].contains(scalar.value) {
                if content { sentences += 1; content = false }
            } else if !whitespace(scalar) { content = true }
        }
        return trim(summary)
    }
}
