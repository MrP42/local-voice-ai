import Foundation

// Live-Stand einer laufenden Besprechung (Epic #247, P1). Reine Logik ohne
// Apple-Frameworks: Datenmodell, Delta-Anwendung mit Belegprüfung, Takt,
// Prompt-Bau im festen Tokenbudget und Einwilligungsnachweis.
// Ein gültiger Beleg beweist nicht die richtige Zuordnung: der Live-Stand ist
// ein prüfbarer Entwurf, jede Zeile springt zu ihrer Belegstelle.

// MARK: - Segmente und Belege

/// Ein Stück Transkript mit stabiler ID. Nur finalisierte Segmente werden ausgewertet.
public struct LiveSegment: Codable, Equatable, Sendable {
    public let id: String
    public let start: Double
    public let end: Double
    public var text: String
    public var speaker: String?
    public var isFinal: Bool
    public var language: String?
    public var refined: Bool
    public init(id: String, start: Double, end: Double, text: String,
                speaker: String? = nil, isFinal: Bool = true, language: String? = nil, refined: Bool = false) {
        self.id = id; self.start = start; self.end = end; self.text = text; self.speaker = speaker; self.isFinal = isFinal
        self.language = language
        self.refined = refined
    }

    private enum CodingKeys: String, CodingKey { case id, start, end, text, speaker, isFinal, language, refined }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        start = try c.decode(Double.self, forKey: .start)
        end = try c.decode(Double.self, forKey: .end)
        text = try c.decode(String.self, forKey: .text)
        speaker = try c.decodeIfPresent(String.self, forKey: .speaker)
        isFinal = try c.decode(Bool.self, forKey: .isFinal)
        language = try c.decodeIfPresent(String.self, forKey: .language)
        refined = try c.decodeIfPresent(Bool.self, forKey: .refined) ?? false
    }

    /// Kennung des Ursprungssegments; Teilstücke heißen `a12.3`.
    public static func baseId(_ id: String) -> String { id.split(separator: ".", maxSplits: 1).first.map(String.init) ?? id }
}

/// Beleg mit Transkriptversion, Segment-ID und Audiozeitbereich. Der Zeitbereich
/// erlaubt, den Beleg nach einem Endlauf mit anderen Segmentgrenzen neu zuzuordnen.
public struct LiveEvidence: Codable, Hashable, Sendable {
    public let transcriptVersion: Int
    public let segmentId: String
    public let start: Double
    public let end: Double
    public init(transcriptVersion: Int, segmentId: String, start: Double, end: Double) {
        self.transcriptVersion = transcriptVersion; self.segmentId = segmentId; self.start = start; self.end = end
    }
}

// MARK: - Zustand

public struct LiveItem: Codable, Equatable, Identifiable, Sendable {
    public enum Kind: String, Codable, CaseIterable, Sendable { case topic, decision, todo, open, suggestion }
    /// `answerProposed`: das Modell meint, die Frage sei beantwortet. Erst ein Tipp setzt `done`.
    public enum Status: String, Codable, Sendable { case active, answerProposed, done }
    public let id: String
    public let kind: Kind
    public var text: String
    public var owner: String?
    public var due: String?
    public var status: Status
    public var evidence: [LiveEvidence]
    /// Vorschläge der KI sind als solche gekennzeichnet (nie Tatsache).
    public var isAISuggestion: Bool { kind == .suggestion }
    public var answerEvidence: [LiveEvidence]
}

public struct LiveState: Codable, Equatable, Sendable {
    public var summary: String = ""
    public var items: [LiveItem] = []
    public var transcriptVersion: Int = 1
    /// Audioposition, bis zu der finalisierte Segmente ausgewertet sind.
    public var processedThrough: Double = 0
    public var tick: Int = 0
    /// Verworfene Einträge (fehlender Beleg, unbekannte ID …), zur Anzeige und Auswertung.
    public var rejected: Int = 0
    public init() {}

    enum CodingKeys: String, CodingKey { case summary, items, transcriptVersion, processedThrough, tick, rejected }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        summary = try c.decodeIfPresent(String.self, forKey: .summary) ?? ""
        items = try c.decodeIfPresent([LiveItem].self, forKey: .items) ?? []
        transcriptVersion = try c.decodeIfPresent(Int.self, forKey: .transcriptVersion) ?? 1
        processedThrough = try c.decodeIfPresent(Double.self, forKey: .processedThrough) ?? 0
        tick = try c.decodeIfPresent(Int.self, forKey: .tick) ?? 0
        rejected = try c.decodeIfPresent(Int.self, forKey: .rejected) ?? 0
    }

    public func items(_ kind: LiveItem.Kind) -> [LiveItem] { items.filter { $0.kind == kind } }

    /// Verlustfreies Öffnen als Stand v2; v1 bleibt im Migrationsarchiv erhalten.
    public func standV2() throws -> LiveStandV2 {
        StandMigration.migrate(try StandMigration.archive(self))
    }

    /// Derselbe Import als wiederholbare Schrittfolge für den Geräteabgleich.
    public func standV2Steps() throws -> [StandStep] {
        StandMigration.steps(try StandMigration.archive(self))
    }
}

extension LiveItem {
    private enum CodingKeys: String, CodingKey { case id, kind, text, owner, due, status, evidence, answerEvidence }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        kind = try c.decode(Kind.self, forKey: .kind)
        text = try c.decode(String.self, forKey: .text)
        owner = try c.decodeIfPresent(String.self, forKey: .owner)
        due = try c.decodeIfPresent(String.self, forKey: .due)
        status = try c.decodeIfPresent(Status.self, forKey: .status) ?? .active
        evidence = try c.decodeIfPresent([LiveEvidence].self, forKey: .evidence) ?? []
        answerEvidence = try c.decodeIfPresent([LiveEvidence].self, forKey: .answerEvidence) ?? []
    }
}

// MARK: - Delta (Ausgabe des Modells)

/// Das Modell schreibt nie den ganzen Stand neu, sondern liefert Änderungen.
/// Belege sind Segment-IDs aus der Eingabe.
public struct LiveDelta: Codable, Equatable, Sendable {
    public struct Add: Codable, Equatable, Sendable {
        public var kind: LiveItem.Kind; public var text: String
        public var owner: String?; public var due: String?; public var evidence: [String]
        public init(kind: LiveItem.Kind, text: String, owner: String? = nil, due: String? = nil, evidence: [String]) {
            self.kind = kind; self.text = text; self.owner = owner; self.due = due; self.evidence = evidence
        }
    }
    public struct Update: Codable, Equatable, Sendable {
        public var id: String; public var text: String?; public var owner: String?; public var due: String?; public var evidence: [String]
        public init(id: String, text: String? = nil, owner: String? = nil, due: String? = nil, evidence: [String]) {
            self.id = id; self.text = text; self.owner = owner; self.due = due; self.evidence = evidence
        }
    }
    public struct Answered: Codable, Equatable, Sendable {
        public var id: String; public var evidence: [String]
        public init(id: String, evidence: [String]) { self.id = id; self.evidence = evidence }
    }
    public var summary: String?
    public var add: [Add]
    public var update: [Update]
    public var answered: [Answered]
    public init(summary: String? = nil, add: [Add] = [], update: [Update] = [], answered: [Answered] = []) {
        self.summary = summary; self.add = add; self.update = update; self.answered = answered
    }
}

public enum LiveRejection: Equatable, Sendable {
    case missingEvidence(String), unknownEvidence(String), unattributed(String), unknownItem(String), closedItem(String), tooLong(String), full
}

public struct LiveApplyReport: Equatable, Sendable {
    public var added: [String] = []
    public var updated: [String] = []
    public var proposedAnswers: [String] = []
    public var rejections: [LiveRejection] = []
}

public enum LiveStandLimits {
    public static let maxItems = 200
    public static let maxText = 300
    public static let maxSummary = 800
}

extension LiveState {
    /// Delta anwenden. `segments`: alle Segmente, die dem Modell in diesem Takt
    /// gezeigt wurden (neue und gezielt nachgeladene ältere). Unbelegte Einträge
    /// werden verworfen und gezählt, der Rest wird übernommen.
    public mutating func apply(_ delta: LiveDelta, segments: [LiveSegment]) -> LiveApplyReport {
        apply(delta, segments: segments, duplicate: nil)
    }

    /// The V2 bridge supplies occurrence-aware deduplication while retaining all
    /// V1 validation. Standalone V1 callers retain their original policy.
    mutating func apply(_ delta: LiveDelta, segments: [LiveSegment],
                        duplicate: ((LiveItem, LiveDelta.Add, [LiveEvidence]) -> Bool)?) -> LiveApplyReport {
        var report = LiveApplyReport()
        let byId = Dictionary(segments.filter(\.isFinal).map { (Data($0.id.utf8), $0) }, uniquingKeysWith: { a, _ in a })
        tick += 1

        func refs(_ ids: [String], _ label: String, required: Bool) -> [LiveEvidence]? {
            var seen = Set<Data>(), out: [LiveEvidence] = []
            for id in ids where seen.insert(Data(id.utf8)).inserted {
                guard let s = byId[Data(id.utf8)] else { report.rejections.append(.unknownEvidence(label)); return nil }
                out.append(LiveEvidence(transcriptVersion: transcriptVersion, segmentId: s.id, start: s.start, end: s.end))
            }
            if required && out.isEmpty { report.rejections.append(.missingEvidence(label)); return nil }
            return out
        }
        func source(_ ev: [LiveEvidence]) -> String { ev.compactMap { byId[Data($0.segmentId.utf8)].map { ($0.speaker ?? "") + " " + $0.text } }.joined(separator: " ") }
        /// Namen und Termine nur, wenn sie im Beleg wörtlich vorkommen.
        func attributed(_ value: String?, _ ev: [LiveEvidence]) -> Bool {
            guard let value, !Self.norm(value).isEmpty else { return true }
            return Self.norm(source(ev)).contains(Self.norm(value))
        }
        func clean(_ s: String?) -> String? {
            guard let t = s?.trimmingCharacters(in: .whitespacesAndNewlines), !t.isEmpty else { return nil }
            return t
        }

        for add in delta.add {
            let text = add.text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty, text.count <= LiveStandLimits.maxText else { report.rejections.append(.tooLong(add.text)); continue }
            // Vorschläge dürfen ohne Beleg kommen; alles andere braucht einen.
            guard let ev = refs(add.evidence, text, required: add.kind != .suggestion) else { continue }
            let owner = clean(add.owner), due = clean(add.due)
            guard attributed(owner, ev), attributed(due, ev) else { report.rejections.append(.unattributed(text)); continue }
            if let i = items.firstIndex(where: {
                duplicate?($0, add, ev) ?? ($0.kind == add.kind && $0.status != .done && Self.norm($0.text) == Self.norm(text))
            }) {
                // A matched terminal occurrence only consumes the replay. Freeze
                // the projection too, so later adds cannot match expanded audio.
                guard items[i].status != .done else { continue }
                // Doppelt genannt: Belege zusammenführen statt neuer Zeile.
                items[i].evidence = Self.merge(items[i].evidence, ev)
                if items[i].owner == nil { items[i].owner = owner }
                if items[i].due == nil { items[i].due = due }
                report.updated.append(items[i].id); continue
            }
            guard items.count < LiveStandLimits.maxItems else { report.rejections.append(.full); continue }
            let id = "l\(tick)-\(report.added.count + 1)"
            items.append(LiveItem(id: id, kind: add.kind, text: text, owner: owner, due: due, status: .active, evidence: ev, answerEvidence: []))
            report.added.append(id)
        }

        for up in delta.update {
            guard let i = items.firstIndex(where: { standEqual($0.id, up.id) }) else { report.rejections.append(.unknownItem(up.id)); continue }
            guard items[i].status != .done else { report.rejections.append(.closedItem(up.id)); continue }
            guard let ev = refs(up.evidence, up.id, required: true) else { continue }
            let owner = clean(up.owner), due = clean(up.due)
            guard attributed(owner, ev), attributed(due, ev) else { report.rejections.append(.unattributed(up.id)); continue }
            if let t = clean(up.text) {
                guard t.count <= LiveStandLimits.maxText else { report.rejections.append(.tooLong(up.id)); continue }
                items[i].text = t
            }
            if let owner { items[i].owner = owner }
            if let due { items[i].due = due }
            items[i].evidence = Self.merge(items[i].evidence, ev)
            report.updated.append(up.id)
        }

        for ans in delta.answered {
            guard let i = items.firstIndex(where: { standEqual($0.id, ans.id) }), items[i].kind == .open else { report.rejections.append(.unknownItem(ans.id)); continue }
            guard items[i].status == .active else { continue }
            guard let ev = refs(ans.evidence, ans.id, required: true) else { continue }
            items[i].status = .answerProposed
            items[i].answerEvidence = ev
            report.proposedAnswers.append(ans.id)
        }

        if let s = clean(delta.summary) { summary = String(s.prefix(LiveStandLimits.maxSummary)) }
        if let last = segments.filter(\.isFinal).map(\.end).max(), last > processedThrough { processedThrough = last }
        rejected += report.rejections.count
        return report
    }

    /// Nutzer bestätigt „beantwortet“ (oder hakt ein To-do ab).
    public mutating func confirmDone(_ id: String) {
        guard let i = items.firstIndex(where: { standEqual($0.id, id) }) else { return }
        items[i].status = .done
    }

    /// Nutzer verwirft den Vorschlag „beantwortet“: Frage bleibt offen.
    public mutating func rejectAnswer(_ id: String) {
        guard let i = items.firstIndex(where: { standEqual($0.id, id) }), items[i].status == .answerProposed else { return }
        items[i].status = .active; items[i].answerEvidence = []
    }

    static func merge(_ a: [LiveEvidence], _ b: [LiveEvidence]) -> [LiveEvidence] {
        var seen = Set(a.map { Data($0.segmentId.utf8) }); return a + b.filter { seen.insert(Data($0.segmentId.utf8)).inserted }
    }

    static func norm(_ s: String) -> String {
        s.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: Locale(identifier: "de"))
            .components(separatedBy: CharacterSet.alphanumerics.inverted).filter { !$0.isEmpty }.joined(separator: " ")
    }
}

// MARK: - Takt

public enum LiveThermal: Int, Codable, Sendable, Comparable {
    case nominal, fair, serious, critical
    public static func < (a: Self, b: Self) -> Bool { a.rawValue < b.rawValue }
}

/// Wann der nächste Takt läuft. Nie parallel zu sich selbst.
public struct LiveTickPolicy: Equatable, Sendable {
    public var interval: Double = 90
    public var words = 250
    public var throttledInterval: Double = 300
    public init() {}

    public enum Decision: Equatable, Sendable { case run, wait, paused(String) }

    public func decide(now: Double, lastRun: Double?, newWords: Int, running: Bool,
                       thermal: LiveThermal, lowPower: Bool, foreground: Bool, aiAllowed: Bool) -> Decision {
        guard aiAllowed else { return .paused("KI-Auswertung nicht freigegeben") }
        guard thermal < .critical else { return .paused("KI pausiert (Wärme)") }
        guard foreground else { return .paused("KI pausiert, holt nach dem Entsperren auf") }
        if running || newWords == 0 { return .wait }
        let gap = (thermal >= .serious || lowPower) ? throttledInterval : interval
        guard let lastRun else { return newWords >= words / 2 ? .run : .wait }
        if now - lastRun >= gap { return .run }
        if gap == interval && newWords >= words { return .run }
        return .wait
    }
}

// MARK: - Prompt im festen Tokenbudget

/// Budget je Takt (Foundation Model: 4096 Token), vollständig gerechnet.
public struct LiveTokenBudget: Equatable, Sendable {
    public var context = 4096
    public var instructions = 450
    public var schema = 350
    public var state = 900
    public var newSegments = 1100
    public var olderEvidence = 300
    public var output = 700
    public init() {}
    public var reserve: Int { context - instructions - schema - state - newSegments - olderEvidence - output }
}

public struct LivePrompt: Equatable, Sendable {
    public let instructions: String
    public let input: String
    /// Segmente, die tatsächlich im Prompt stehen (für `apply`).
    public let segments: [LiveSegment]
    /// Bis hierhin gilt der Takt als ausgewertet; spätere Segmente kommen im nächsten Takt.
    public let through: Double
    public let estimatedTokens: Int
    /// Harte Obergrenze: Kontext minus Reserve. Ein Prompt darüber wird nicht gesendet.
    public let limit: Int
    public var fits: Bool { estimatedTokens <= limit }
}

public enum LivePromptBuilder {
    public static let instructions = """
    Du führst das laufende Protokoll einer Besprechung. Antworte nur mit Änderungen am Stand.
    Neue Einträge: Themen, Entscheidungen, Aufgaben (wer, bis wann), offene Punkte oder Fragen,
    Vorschläge für Fragen, die man jetzt noch ansprechen könnte. Jeder Eintrag außer Vorschlägen
    nennt die Segment-IDs als Beleg. Namen und Termine nur, wenn sie im Beleg wörtlich stehen.
    Ist eine offene Frage beantwortet, melde sie unter „answered“ mit Beleg; abschließen tut der Mensch.
    Fasse den aktuellen Stand in höchstens fünf Sätzen zusammen. Erfinde nichts.
    """

    /// Konservative Schätzung für Deutsch (ca. 3 Zeichen je Token). Am Gerät wird
    /// stattdessen die echte Zählung des Modells übergeben.
    public static func estimate(_ s: String) -> Int { (s.count + 2) / 3 }

    public static func build(state: LiveState, pending: [LiveSegment], older: [LiveSegment] = [],
                             budget: LiveTokenBudget = LiveTokenBudget(), count: (String) -> Int = estimate) -> LivePrompt {
        // Segmente werden nie gekürzt, sondern bei Bedarf in Teilstücke geteilt (`a12.1`, `a12.2` …).
        // Gesendet und als Beleg zugelassen wird nur, was wirklich im Prompt steht; der
        // Fortschritt (`through`) endet am letzten gesendeten Teilstück.
        let fresh = pending.filter { $0.isFinal }.sorted { $0.start < $1.start }
            .flatMap(pieces)
            .filter { $0.end > state.processedThrough }
        var included: [(LiveSegment, String)] = [], used = 0
        for s in fresh {
            let l = line(s), t = count(l) + 1
            guard used + t <= budget.newSegments else { break }
            included.append((s, l)); used += t
        }
        var olderLines: [(LiveSegment, String)] = [], olderUsed = 0
        let ids = Set(included.map { LiveSegment.baseId($0.0.id) })
        for s in older.filter({ $0.isFinal && !ids.contains($0.id) }).flatMap(pieces) {
            let l = line(s), t = count(l) + 1
            if olderUsed + t > budget.olderEvidence { break }
            olderLines.append((s, l)); olderUsed += t
        }
        let stateText = compact(state, budget: budget.state, count: count)
        let limit = budget.context - budget.reserve
        func assemble() -> (String, Int) {
            let input = "STAND:\n" + stateText + "\n\nFRÜHERE BELEGE:\n" + olderLines.map(\.1).joined(separator: "\n")
                + "\n\nNEUE SEGMENTE:\n" + included.map(\.1).joined(separator: "\n")
            return (input, count(instructions) + count(input) + budget.schema + budget.output)
        }
        // Gesamtbudget vor dem Modellaufruf: erst frühere Belege, dann die jüngsten neuen Segmente kürzen.
        var (input, total) = assemble()
        while total > limit, !olderLines.isEmpty { olderLines.removeLast(); (input, total) = assemble() }
        while total > limit, !included.isEmpty { included.removeLast(); (input, total) = assemble() }
        let through = included.last?.0.end ?? state.processedThrough
        return LivePrompt(instructions: instructions, input: input, segments: olderLines.map(\.0) + included.map(\.0), through: through,
                          estimatedTokens: total, limit: limit)
    }

    static func line(_ s: LiveSegment) -> String { "[\(s.id)] " + (s.speaker.map { $0 + ": " } ?? "") + s.text }

    /// Höchstlänge eines Teilstücks in Zeichen. Fest und unabhängig von Budget und
    /// Tokenzählung: dieselbe Segment-ID meint immer denselben Text und Zeitbereich.
    /// 400 Zeichen passen auch bei verkleinertem Budget und UTF-8-Obergrenze in einen Takt.
    public static let pieceChars = 400

    /// Teilt ein Segment über `pieceChars` an Wortgrenzen in Teilstücke (`a12.1`, `a12.2` …).
    /// Hängt nur vom (finalisierten, unveränderlichen) Text ab und ist damit dauerhaft stabil.
    /// Zeiten werden anteilig nach Zeichen verteilt; das letzte Stück endet am Segmentende.
    public static func pieces(_ s: LiveSegment) -> [LiveSegment] {
        guard s.text.count > pieceChars else { return [s] }
        // Überlange „Wörter“ (ohne Leerzeichen) hart teilen.
        let words = s.text.split(separator: " ").flatMap { w -> [String] in
            var out: [String] = [], rest = Substring(w)
            while rest.count > pieceChars { out.append(String(rest.prefix(pieceChars))); rest = rest.dropFirst(pieceChars) }
            if !rest.isEmpty { out.append(String(rest)) }
            return out
        }
        var chunks: [String] = [], current = ""
        for w in words {
            if !current.isEmpty, current.count + 1 + w.count > pieceChars { chunks.append(current); current = w }
            else { current = current.isEmpty ? w : current + " " + w }
        }
        if !current.isEmpty { chunks.append(current) }
        let total = Double(Swift.max(1, s.text.count)), span = s.end - s.start
        var position = 0
        return chunks.enumerated().map { k, text in
            let a = s.start + span * Double(position) / total
            position += text.count + 1
            let b = k == chunks.count - 1 ? s.end : s.start + span * Swift.min(1, Double(position) / total)
            return LiveSegment(
                id: "\(s.id).\(k + 1)", start: a, end: b, text: text,
                speaker: s.speaker, isFinal: s.isFinal, language: s.language, refined: s.refined
            )
        }
    }

    /// Schneidet einen Text auf höchstens `tokens` (nach `count`) und markiert den Schnitt.
    static func clip(_ text: String, to tokens: Int, count: (String) -> Int) -> String {
        guard tokens > 0 else { return "" }
        guard count(text) > tokens else { return text }
        var lo = 0, hi = text.count
        while lo < hi {
            let mid = (lo + hi + 1) / 2
            if count(String(text.prefix(mid)) + " …") <= tokens { lo = mid } else { hi = mid - 1 }
        }
        return lo == 0 ? "" : String(text.prefix(lo)) + " …"
    }

    /// Stand kompakt; passt er nicht, fallen erledigte Einträge, dann die ältesten Themen weg.
    static func compact(_ state: LiveState, budget: Int, count: (String) -> Int) -> String {
        var items = state.items.filter { $0.status != .done }
        // Zusammenfassung höchstens ein Drittel des Stands.
        let summary = clip(state.summary, to: budget / 3, count: count)
        func render() -> String {
            (["Zusammenfassung: " + summary] + items.map { i in
                "\(i.id) \(i.kind.rawValue)\(i.status == .answerProposed ? " (beantwortet?)" : ""): \(i.text)"
                    + (i.owner.map { " · wer: " + $0 } ?? "") + (i.due.map { " · bis: " + $0 } ?? "")
            }).joined(separator: "\n")
        }
        var text = render()
        while count(text) > budget, !items.isEmpty {
            if let t = items.firstIndex(where: { $0.kind == .topic }) { items.remove(at: t) } else { items.removeFirst() }
            text = render()
        }
        return clip(text, to: budget, count: count)
    }
}

// MARK: - Einwilligung

/// Nachweis in den Metadaten der Aufnahme. Die Bestätigung ist eine Schranke:
/// sie dokumentiert, dass die aufnehmende Person die Zustimmung aller eingeholt hat,
/// ersetzt aber weder diese Zustimmung noch einen vollständigen Nachweis nach Art. 7 DSGVO.
public struct ConsentRecord: Codable, Equatable, Sendable {
    public enum Channel: String, Codable, Sendable { case app, watch, `import`, shortcut }
    public enum Scope: String, Codable, Sendable, CaseIterable { case recording, transcription, aiAnalysis }
    // Additive Raw-Werte: alte Nachweise bleiben ohne Migration dekodierbar.
    public enum Reason: String, Codable, Sendable { case start, personJoined, `import`, ownVoice, aiAnalysisGranted, aiAnalysisRevoked }
    public let confirmedAt: Date
    public let channel: Channel
    public let reason: Reason
    public let noticeVersion: String
    public let scopes: [Scope]
    public let purpose: String
    public let controller: String
    public let retentionDays: Int
    /// Audioposition der Bestätigung (0 beim Start; bei Person/Umfangsänderung die Pausenstelle).
    public let audioOffset: Double
    public init(confirmedAt: Date, channel: Channel, reason: Reason, noticeVersion: String = ConsentNotice.version,
                scopes: [Scope], purpose: String, controller: String, retentionDays: Int, audioOffset: Double = 0) {
        self.confirmedAt = confirmedAt; self.channel = channel; self.reason = reason; self.noticeVersion = noticeVersion
        self.scopes = scopes; self.purpose = purpose; self.controller = controller; self.retentionDays = retentionDays; self.audioOffset = audioOffset
    }
    /// Gleiche Bedingungen (ohne Zeitpunkt): Kanal, Anlass, Umfang, Zweck, Verantwortlicher, Frist, Hinweisfassung.
    public func sameTerms(as other: ConsentRecord) -> Bool {
        channel == other.channel && reason == other.reason && Set(scopes) == Set(other.scopes) && purpose == other.purpose
            && controller == other.controller && retentionDays == other.retentionDays && noticeVersion == other.noticeVersion
    }
    public var isComplete: Bool {
        // Kein reiner Aufnahmemodus: die Live-Erkennung läuft immer mit.
        (reason != .ownVoice || (audioOffset == 0 && Set(scopes) == Set([Scope.recording, .transcription])))
            && scopes.contains(.recording) && scopes.contains(.transcription) && !purpose.trimmingCharacters(in: .whitespaces).isEmpty
            && !controller.trimmingCharacters(in: .whitespaces).isEmpty && retentionDays > 0 && audioOffset.isFinite && audioOffset >= 0
    }
}

public enum ConsentNotice {
    public static let version = "2026-11-04"

    public static func text(purpose: String, controller: String, retentionDays: Int, ai: Bool) -> String {
        """
        Diese Besprechung wird aufgenommen und auf diesem Gerät transkribiert\(ai ? " und mit KI ausgewertet (Zusammenfassung, Aufgaben, offene Fragen)" : "").
        Zweck: \(purpose). Verantwortlich: \(controller).
        Die Aufnahme wird nach \(retentionDays) Tagen gelöscht, früher auf Wunsch.
        Widerruf jederzeit: Aufnahme stoppen und Dokument löschen.
        Alle Anwesenden müssen vorher zugestimmt haben. Kommt jemand hinzu, Aufnahme pausieren und erneut zustimmen lassen.
        """
    }
}

/// Alle Bestätigungen einer Aufnahme, in zeitlicher Reihenfolge.
public struct ConsentLog: Codable, Equatable, Sendable {
    public private(set) var records: [ConsentRecord] = []
    public init(records: [ConsentRecord] = []) { self.records = records }

    public enum ConsentError: Error, Equatable { case incomplete, notStart, outOfOrder, missingStart }

    public mutating func append(_ r: ConsentRecord) throws {
        guard r.isComplete else { throw ConsentError.incomplete }
        if records.isEmpty {
            guard [.start, .import, .ownVoice].contains(r.reason) else { throw ConsentError.notStart }
        } else {
            guard [.personJoined, .aiAnalysisGranted, .aiAnalysisRevoked].contains(r.reason),
                  let last = records.last, r.audioOffset >= last.audioOffset,
                  r.confirmedAt >= last.confirmedAt else { throw ConsentError.outOfOrder }
            if r.reason == .aiAnalysisGranted || r.reason == .aiAnalysisRevoked {
                // Nur der KI-Umfang darf wechseln; keine beiläufige Änderung von Zweck,
                // Verantwortlichen oder Löschfrist unter dem Anlass einer KI-Freigabe.
                guard recordingKind == .meeting,
                      r.scopes.contains(.aiAnalysis) == (r.reason == .aiAnalysisGranted),
                      last.scopes.contains(.aiAnalysis) != r.scopes.contains(.aiAnalysis),
                      r.channel == last.channel, r.noticeVersion == last.noticeVersion,
                      r.purpose == last.purpose, r.controller == last.controller,
                      r.retentionDays == last.retentionDays else { throw ConsentError.incomplete }
            }
        }
        records.append(r)
    }

    /// Darf die Aufnahme starten bzw. fortgesetzt werden?
    public var canRecord: Bool { records.first.map(\.isComplete) ?? false }

    /// Zählt jede Änderung; ein KI-Takt mit älterer Version wird verworfen.
    public var version: Int { records.count }

    /// Gilt ein Umfang ab einer Audioposition? Jede neue Bestätigung (Person oder
    /// Umfangsänderung) legt den Umfang ab ihrer Stelle neu fest.
    public func allows(_ scope: ConsentRecord.Scope, at offset: Double = .infinity) -> Bool {
        guard let current = records.last(where: { $0.audioOffset <= offset }) else { return false }
        return current.scopes.contains(scope)
    }

    /// Gilt ein Umfang für das ganze Intervall `[from, to]`? Jede Bestätigung, die
    /// das Intervall berührt, muss ihn enthalten. Eine Bestätigung genau bei `to`
    /// gilt erst danach.
    public func allows(_ scope: ConsentRecord.Scope, from: Double, to: Double) -> Bool {
        guard from.isFinite, to.isFinite, to >= from,
              let first = records.lastIndex(where: { $0.audioOffset <= from }) else { return false }
        return records[first...].enumerated().allSatisfy { i, r in
            (i > 0 && r.audioOffset >= to) || r.scopes.contains(scope)
        }
    }
}
