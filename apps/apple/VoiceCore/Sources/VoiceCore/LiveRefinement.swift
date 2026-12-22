import Foundation
#if canImport(os)
import os
#endif

public struct LiveRefinementRange: Codable, Equatable, Sendable {
    public let start: Double
    public let end: Double
    public init(start: Double, end: Double) { self.start = start; self.end = end }
}

/// Vorbelegter SPSC-Ring. Ohne Swift-Atomics: Trylock und Verwerfen im Produzenten.
/// Nur der Verbraucher darf warten/allokieren; der Aufnahme-Lock wird nie genommen.
public final class LiveAudioRing: @unchecked Sendable {
    public struct Packet: Sendable { public let startFrame: Int64; public let samples: [Float]; public let boundaryBefore: Bool }
    #if canImport(os)
    private let gate: UnsafeMutablePointer<os_unfair_lock_s>
    #else
    private let gate = NSLock()
    #endif
    private struct Entry { var start: Int64 = 0; var count = 0; var boundaryBefore = false }
    private var storage: [Float]
    private var entries = [Entry](repeating: Entry(), count: 256)
    private var readIndex = 0
    private var writeIndex = 0
    private var used = 0
    private var first = 0
    private var length = 0
    private var missed: LiveRefinementRange?
    // Nur der serielle Produzent; Veröffentlichung unter gate beim nächsten Erfolg/Rückbau.
    private var producerMissed: LiveRefinementRange?
    private var needsBoundary = false
    public init(capacity: Int = 16000 * 30) {
        storage = [Float](repeating: 0, count: max(1, capacity))
        #if canImport(os)
        gate = .allocate(capacity: 1)
        gate.initialize(to: os_unfair_lock_s())
        #endif
    }

    deinit {
        #if canImport(os)
        gate.deinitialize(count: 1); gate.deallocate()
        #endif
    }

    private func tryLock() -> Bool {
        #if canImport(os)
        return os_unfair_lock_trylock(gate)
        #else
        return gate.try()
        #endif
    }

    private func lock() {
        #if canImport(os)
        os_unfair_lock_lock(gate)
        #else
        gate.lock()
        #endif
    }

    private func unlock() {
        #if canImport(os)
        os_unfair_lock_unlock(gate)
        #else
        gate.unlock()
        #endif
    }

    private func discard(startFrame: Int64, count: Int) {
        let start = Double(startFrame) / 16000, end = Double(startFrame + Int64(count)) / 16000
        producerMissed = LiveRefinementRange(start: min(producerMissed?.start ?? start, start),
                                            end: max(producerMissed?.end ?? end, end))
    }

    private func publishMissedLocked() {
        guard let gap = producerMissed else { return }
        missed = LiveRefinementRange(start: min(missed?.start ?? gap.start, gap.start), end: max(missed?.end ?? gap.end, gap.end))
        producerMissed = nil
        needsBoundary = true
    }

    /// Nur nach Stilllegen des Produzenten aufrufen, auch wenn der letzte Tap verworfen wurde.
    public func publishMissed() {
        lock(); defer { unlock() }
        publishMissedLocked()
    }

    public func append(startFrame: Int64, samples: UnsafeBufferPointer<Float>) {
        guard tryLock() else { discard(startFrame: startFrame, count: samples.count); return }
        defer { unlock() }
        publishMissedLocked()
        guard samples.count <= storage.count - used, length < entries.count else {
            discard(startFrame: startFrame, count: samples.count)
            publishMissedLocked()
            return
        }
        for sample in samples { storage[writeIndex] = sample; writeIndex = (writeIndex + 1) % storage.count }
        entries[(first + length) % entries.count] = Entry(start: startFrame, count: samples.count, boundaryBefore: needsBoundary)
        needsBoundary = false
        used += samples.count; length += 1
    }

    public func pop() -> Packet? {
        withConsumerAccess {
            guard length > 0 else { return nil }
            let entry = entries[first]
            var samples = [Float](repeating: 0, count: entry.count)
            for i in samples.indices { samples[i] = storage[readIndex]; readIndex = (readIndex + 1) % storage.count }
            first = (first + 1) % entries.count; length -= 1; used -= entry.count
            return Packet(startFrame: entry.start, samples: samples, boundaryBefore: entry.boundaryBefore)
        }
    }

    public func takeMissed() -> LiveRefinementRange? {
        withConsumerAccess {
            defer { missed = nil }
            return missed
        }
    }

    /// Synchrone Verbraucherarbeit; der Produzent verwirft währenddessen ohne Wartezeit.
    func withConsumerAccess<T>(_ work: () -> T) -> T {
        lock(); defer { unlock() }
        return work()
    }
}

public enum LiveRefinement {
    /// Eine Überlagerung darf keine Lücke oder nur teilweise abgedeckte Rede verbergen.
    public static func fullyCovered(start: Double, end: Double, by lines: [LiveSegment]) -> Bool {
        guard start.isFinite, end.isFinite, end > start else { return false }
        var through = start
        for line in lines.filter({ $0.isFinal && $0.refined }).sorted(by: { $0.start < $1.start }) {
            guard line.start.isFinite, line.end.isFinite, line.end > line.start else { continue }
            if line.start > through { break }
            through = max(through, line.end)
            if through >= end { return true }
        }
        return false
    }

    public static func excluding(_ lines: [LiveSegment], ranges: [LiveRefinementRange]) -> [LiveSegment] {
        lines.filter { line in !ranges.contains { $0.start < line.end && $0.end > line.start } }
    }

    public static func preferredSegments(_ segments: [LiveSegment]) -> [LiveSegment] {
        projection(segments).shown
    }

    /// Anzeige und Belegsprung müssen dieselbe, einmalig bestimmte Paarung verwenden.
    private static func projection(_ segments: [LiveSegment]) -> (shown: [LiveSegment], replacements: [String: String]) {
        let refined = segments.filter { $0.isFinal && $0.refined }
        var paired = Set<String>()
        var replacements: [String: String] = [:]
        // Stabile Reihenfolge: dieselbe Aufnahme wird unabhängig von der Eingabereihenfolge gepaart.
        let shown = segments.sorted { $0.start == $1.start ? $0.id < $1.id : $0.start < $1.start }.filter { s in
            guard s.isFinal else { return false }
            if s.refined { return true }
            if s.id.hasPrefix("final:") {
                let match = refined.filter { !paired.contains($0.id) && sameUtterance(s, $0) }
                    .min { a, b in
                        let da = abs(a.start - s.start) + abs(a.end - s.end)
                        let db = abs(b.start - s.start) + abs(b.end - s.end)
                        return da == db ? a.id < b.id : da < db
                    }
                if let match {
                    paired.insert(match.id)
                    replacements[s.id] = match.id
                    return false
                }
                // Die bestehende vollständige Zeitabdeckung bleibt zusätzlich zur
                // Paarprüfung erhalten, auch wenn Live den Satz auf mehrere Zeilen verteilt
                // oder eine Live-Zeile mehrere Endlaufzeilen vollständig abdeckt.
                // Nur unscharfe Paarungen sind exklusiv; Zeitabdeckung verbraucht keine Zeile.
                let covering = refined.filter {
                    $0.start < s.end && $0.end > s.start
                        && compatibleSpeakers(s, $0)
                }.sorted { $0.start == $1.start ? $0.id < $1.id : $0.start < $1.start }
                // Innerhalb der üblichen Zeitdrift bleibt der Bedeutungsvergleich strikt.
                // Zusätzliche Rede außerhalb darf eigene Zahlen, Verneinungen und Fragen haben.
                let extendsBeyond = covering.contains { $0.start < s.start - 0.75 || $0.end > s.end + 0.75 }
                if preservesMeaning(s.text, covering.map(\.text).joined(separator: " "), allowingAdditional: extendsBeyond),
                   fullyCovered(start: s.start, end: s.end, by: covering) {
                    replacements[s.id] = covering.max {
                        min($0.end, s.end) - max($0.start, s.start) < min($1.end, s.end) - max($1.start, s.start)
                    }?.id
                    return false
                }
                return true
            }
            return !fullyCovered(start: s.start, end: s.end, by: refined)
        }
        return (shown, replacements)
    }

    private static func compatibleSpeakers(_ a: LiveSegment, _ b: LiveSegment) -> Bool {
        (a.speaker == nil || b.speaker == nil || a.speaker == b.speaker)
            && (a.language == nil || b.language == nil || a.language == b.language)
    }

    private static func words(_ text: String) -> [String] {
        text.precomposedStringWithCanonicalMapping.lowercased().split(whereSeparator: { $0.isWhitespace }).map {
            String($0).trimmingCharacters(in: CharacterSet(charactersIn: ".,;:!?"))
        }.filter { !$0.isEmpty }
    }

    private static func preservesMeaning(_ a: String, _ b: String, allowingAdditional: Bool = false) -> Bool {
        let numbers = try! NSRegularExpression(pattern: #"[+-]?\d+(?:[.,:/-]\d+)*%?"#)
        let negations: Set<String> = ["nicht", "nichts", "nie", "niemals", "nein", "kein", "keine", "keinen",
            "keinem", "keiner", "keines", "keinerlei", "keineswegs", "keinesfalls", "niemand", "niemanden", "niemandem",
            "nirgends", "nirgendwo", "weder", "ohne", "no", "not", "never", "nothing", "none", "nobody", "nowhere",
            "neither", "nor", "without", "cannot"]
        let numberWord = try! NSRegularExpression(pattern:
            #"^(?:(?:null|eins?|zwei|drei|vier|fünf|sechs|sieben|acht|neun|zehn|elf|zwölf|dreizehn|vierzehn|fünfzehn|sechzehn|siebzehn|achtzehn|neunzehn|zwanzig|dreißig|vierzig|fünfzig|sechzig|siebzig|achtzig|neunzig|hundert|tausend|millionen?|milliarden?|zero|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|thirteen|fourteen|fifteen|sixteen|seventeen|eighteen|nineteen|twenty|thirty|forty|fifty|sixty|seventy|eighty|ninety|hundred|thousand|millions?|billions?)(?:und|-)?)+$"#)
        // Führende Satzzeichen gehören nicht zur Position eines Wortmerkmals.
        let wordTokens = try! NSRegularExpression(pattern: #"[^\s.,;:!?]\S*"#)
        func markers(_ text: String) -> [String] {
            let text = text.precomposedStringWithCanonicalMapping.lowercased()
            let extent = NSRange(text.startIndex..., in: text)
            var found: [(offset: Int, key: String)] = []
            for match in numbers.matches(in: text, range: extent) {
                if let range = Range(match.range, in: text) {
                    found.append((match.range.location, "number:" + String(text[range])))
                }
            }
            for match in wordTokens.matches(in: text, range: extent) {
                guard let range = Range(match.range, in: text) else { continue }
                let word = String(text[range]).trimmingCharacters(in: CharacterSet(charactersIn: ".,;:!?"))
                if word.contains(where: { $0.isNumber })
                    || numberWord.firstMatch(in: word, range: NSRange(word.startIndex..., in: word)) != nil {
                    found.append((match.range.location, "number-word:" + word))
                }
                let negative = word.replacingOccurrences(of: "’", with: "'")
                if negations.contains(negative) || negative.hasSuffix("n't") {
                    found.append((match.range.location, "negation:" + negative))
                }
            }
            for (offset, unit) in text.utf16.enumerated() where unit == 63 {
                found.append((offset, "question"))
            }
            // Alle Merkmalarten gemeinsam ordnen; auch Anzahl und Reihenfolge erhalten.
            return found.sorted { $0.offset == $1.offset ? $0.key < $1.key : $0.offset < $1.offset }.map { $0.key }
        }
        let required = markers(a), actual = markers(b)
        if !allowingAdditional { return required == actual }
        var index = 0
        for marker in actual where index < required.count {
            if marker == required[index] { index += 1 }
        }
        return index == required.count
    }

    /// Begrenzte Wort-Editierdistanz: ab acht Wörtern höchstens ein Unterschied je acht.
    private static func similarWords(_ left: [String], _ right: [String]) -> Bool {
        guard min(left.count, right.count) >= 4, left.joined(separator: " ").count >= 20 else { return false }
        if left == right { return true }
        let limit = min(left.count, right.count) / 8
        guard limit > 0, abs(left.count - right.count) <= limit else { return false }
        let overflow = limit + 1
        var previous = Dictionary(uniqueKeysWithValues: (0...min(right.count, limit)).map { ($0, $0) })
        for i in 1...left.count {
            var current: [Int: Int] = [:]
            if i <= limit { current[0] = i }
            let lower = max(1, i - limit), upper = min(right.count, i + limit)
            guard lower <= upper else { return false }
            for j in lower...upper {
                current[j] = min((previous[j] ?? overflow) + 1, (current[j - 1] ?? overflow) + 1,
                    (previous[j - 1] ?? overflow) + (left[i - 1] == right[j - 1] ? 0 : 1))
            }
            guard (current.values.min() ?? overflow) <= limit else { return false }
            previous = current
        }
        return (previous[right.count] ?? overflow) <= limit
    }

    private static func sameUtterance(_ a: LiveSegment, _ b: LiveSegment) -> Bool {
        guard a.start.isFinite, a.end.isFinite, b.start.isFinite, b.end.isFinite,
              a.end > a.start, b.end > b.start,
              abs(a.start - b.start) <= 0.75, abs(a.end - b.end) <= 0.75,
              min(a.end, b.end) - max(a.start, b.start) >= 0.8 * max(a.end - a.start, b.end - b.start),
              compatibleSpeakers(a, b), preservesMeaning(a.text, b.text) else { return false }
        let left = words(a.text), right = words(b.text)
        // Kurze Einwürfe sind zu mehrdeutig, selbst wenn sie gleich lauten.
        return similarWords(left, right)
    }

    /// Resolve a historical proof to a visible line without changing the proof.
    public static func displayTarget(for segmentId: String, in segments: [LiveSegment]) -> String? {
        let id = LiveSegment.baseId(segmentId)
        let view = projection(segments)
        let shown = view.shown
        if let exact = shown.first(where: { $0.id == segmentId || $0.id == id }) { return exact.id }
        if let paired = view.replacements[segmentId] ?? view.replacements[id] { return paired }
        guard let base = segments.first(where: { $0.id == segmentId || $0.id == id }) else { return nil }
        let source = LivePromptBuilder.pieces(base).first(where: { $0.id == segmentId }) ?? base
        return shown.first { $0.start < source.end && $0.end > source.start }?.id
    }

    /// Der Tokenizer wird vom geladenen Whisper-Modell gestellt; nie schätzen.
    public static func prompt(names: [String], emails: [String], glossary: String, count: (String) -> Int) -> String {
        let freemail: Set<String> = ["gmail", "googlemail", "outlook", "hotmail", "live", "msn", "yahoo", "ymail", "icloud", "me", "mac", "aol", "gmx", "web", "mail", "proton", "protonmail", "pm", "t-online", "freenet", "posteo", "mailbox", "fastmail", "hey", "zoho", "yandex", "qq", "163"]
        let companies = emails.compactMap { email -> String? in
            let parts = email.split(separator: "@", omittingEmptySubsequences: false)
            guard parts.count == 2 else { return nil }
            let domain = parts[1].lowercased().split(separator: ".").map(String.init)
            guard domain.count >= 2, !domain.dropLast().contains(where: { freemail.contains($0) }) else { return nil }
            // Bei mehrteiligen Länder-TLDs den Firmennamen vor co.uk usw. nehmen.
            let index = domain.count >= 3 && ["co", "com", "org", "net"].contains(domain[domain.count - 2]) ? domain.count - 3 : domain.count - 2
            return domain[index]
        }
        let entries = names + companies + glossary.components(separatedBy: CharacterSet.newlines.union(CharacterSet(charactersIn: ",;")))
        var seen = Set<String>(), result = ""
        for entry in entries {
            let clean = entry.components(separatedBy: .controlCharacters).joined(separator: " ").trimmingCharacters(in: .whitespacesAndNewlines)
            guard !clean.isEmpty, seen.insert(clean.lowercased()).inserted else { continue }
            let candidate = result.isEmpty ? clean : result + ", " + clean
            let size = count(candidate)
            if size >= 0 && size <= 200 { result = candidate }
        }
        return result
    }
}

extension LiveStandV2 {
    /// V2 evidence identifies a transcript *version*. Keep it and its original
    /// segments intact; a refinement is a new version, never a rewrite of proof.
    public mutating func replaceRefined(segments: inout [LiveSegment], from: Double, to: Double, lines: [LiveSegment]) {
        guard let boundary = try? StandMigration.milliseconds(from), to.isFinite, to > from, !lines.isEmpty,
              transcript_version < Int64.max else { return }
        segments += lines
        segments.sort { $0.start == $1.start ? $0.id < $1.id : $0.start < $1.start }
        transcript_version += 1
        processed_through = min(processed_through, boundary)
    }
}

extension LiveState {
    /// Überlagert den abgeschlossenen Audiobereich; Originale bleiben als Beleg erhalten.
    /// Ein Beleg kann sich auf mehrere neue Segmente verteilen; keine erfundene Textzuordnung.
    public mutating func replaceRefined(segments: inout [LiveSegment], from: Double, to: Double, lines: [LiveSegment]) {
        guard from.isFinite, to.isFinite, to > from, !lines.isEmpty else { return }
        segments += lines
        segments.sort { $0.start == $1.start ? $0.id < $1.id : $0.start < $1.start }
        transcriptVersion += 1
        let version = transcriptVersion
        func remap(_ evidence: [LiveEvidence]) -> [LiveEvidence] {
            var out: [LiveEvidence] = []
            for old in evidence {
                let targets = segments.filter { s in
                    s.refined && s.start < old.end && s.end > old.start
                }
                if !LiveRefinement.fullyCovered(start: old.start, end: old.end, by: targets) {
                    // Unaufgelöste Belege behalten ihren alten Versionsnachweis.
                    out.append(old)
                } else {
                    out += targets.map { LiveEvidence(transcriptVersion: version, segmentId: $0.id,
                                                      start: max(old.start, $0.start), end: min(old.end, $0.end)) }
                }
            }
            return Array(Set(out)).sorted { $0.start == $1.start ? $0.segmentId < $1.segmentId : $0.start < $1.start }
        }
        for i in items.indices {
            items[i].evidence = remap(items[i].evidence)
            items[i].answerEvidence = remap(items[i].answerEvidence)
        }
        // Der nächste Takt sieht die korrigierte Stelle erneut.
        processedThrough = min(processedThrough, from)
    }
}
