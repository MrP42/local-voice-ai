import Foundation

/// Minimal JSON domain of v2: no floating point values, UTF-8 byte-sorted keys.
private indirect enum StandJSON: Decodable {
    case null, boolean(Bool), integer(Int64), string(String), array([StandJSON]), object([Data: StandJSON])
    init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() { self = .null }
        else if let b = try? c.decode(Bool.self) { self = .boolean(b) }
        else if let n = try? c.decode(Int64.self) { self = .integer(n) }
        else if let s = try? c.decode(String.self) { self = .string(s) }
        else if let a = try? c.decode([StandJSON].self) { self = .array(a) }
        else {
            let object = try decoder.container(keyedBy: StandMapKey.self)
            var values: [Data: StandJSON] = [:]
            for key in object.allKeys {
                values[Data(key.stringValue.utf8)] = try object.decode(StandJSON.self, forKey: key)
            }
            self = .object(values)
        }
    }
    var canonical: String {
        switch self {
        case .null: return "null"
        case .boolean(let b): return b ? "true" : "false"
        case .integer(let n): return String(n)
        case .string(let s): return Self.quote(s)
        case .array(let a): return "[" + a.map(\.canonical).joined(separator: ",") + "]"
        case .object(let o):
            return "{" + o.keys.sorted { $0.lexicographicallyPrecedes($1) }.map { Self.quote(String(decoding: $0, as: UTF8.self)) + ":" + (o[$0]?.canonical ?? "null") }.joined(separator: ",") + "}"
        }
    }
    private static func quote(_ string: String) -> String {
        var out = "\""
        for scalar in string.unicodeScalars {
            switch scalar.value {
            case 34: out += "\\\""
            case 92: out += "\\\\"
            case 8: out += "\\b"
            case 9: out += "\\t"
            case 10: out += "\\n"
            case 12: out += "\\f"
            case 13: out += "\\r"
            case 0..<32: out += String(format: "\\u%04x", scalar.value)
            default: out.unicodeScalars.append(scalar)
            }
        }
        return out + "\""
    }
}

func standLess(_ a: String, _ b: String) -> Bool { a.utf8.lexicographicallyPrecedes(b.utf8) }
func standEqual(_ a: String, _ b: String) -> Bool { a.utf8.elementsEqual(b.utf8) }
func standCanonical<T: Encodable>(_ value: T) throws -> String {
    try JSONDecoder().decode(StandJSON.self, from: JSONEncoder().encode(value)).canonical
}

extension LiveStandV2 {
    public func canonicalJSON() throws -> String { try standCanonical(self) }
}
extension StandEvidence {
    public static func == (a: Self, b: Self) -> Bool {
        a.transcript_version == b.transcript_version && standEqual(a.segment_id, b.segment_id)
            && a.start == b.start && a.end == b.end
    }
}
