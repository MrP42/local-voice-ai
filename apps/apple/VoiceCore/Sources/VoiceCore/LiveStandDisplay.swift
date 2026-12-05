import Foundation

/// Anzeige-Projektion des Live-Stands (`lva.stand/2`) für Live-Ansicht und Tischmodus (I6, lva#1141).
/// Liest nur; Änderungen laufen weiter über `confirmDone`, `discard` und `rejectAnswer` am Stand.
public struct LiveStandDisplay: Equatable, Sendable {
    public struct Entry: Equatable, Sendable, Identifiable {
        public enum Kind: Equatable, Sendable { case statement, decision, question, task }
        public enum State: Equatable, Sendable { case open, answerProposed, closed }
        public let id: String
        public let kind: Kind
        public let text: String
        /// Nur gesetzt, wenn die Person wörtlich genannt wurde; der Stand setzt sonst `nil`.
        public let owner: String?
        public let due: String?
        public let state: State
        public let topic: String
        /// Stellen, aus denen der Eintrag stammt.
        public let evidence: [StandEvidence]
        /// Stellen, an denen eine Frage nach Ansicht der KI beantwortet wurde; getrennt geführt,
        /// damit sie neben den Stellen der Frage nie unter eine gemeinsame Obergrenze fallen.
        public let answerEvidence: [StandEvidence]
        /// Abhaken und Verwerfen gibt es nur für offene Aufgaben und Fragen.
        public var canClose: Bool { (kind == .task || kind == .question) && state != .closed }
    }

    public struct Topic: Equatable, Sendable, Identifiable {
        public let id: String
        public let title: String
        /// Beginn in Sekunden der Aufnahme.
        public let start: Double
        public let isCurrent: Bool
        /// Sammelblock für Einträge vor dem ersten Thema.
        public let isUntitled: Bool
        /// Laufende Nummer unter den benannten Themen, ab 1; `nil` für den Sammelblock.
        public let number: Int?
        public let entries: [Entry]
    }

    public struct AgendaPoint: Equatable, Sendable, Identifiable {
        public let id: String
        public let title: String
        public let covered: Bool
    }

    public struct Proposal: Equatable, Sendable, Identifiable {
        public let id: String
        public let text: String
        /// „Noch klären“ (offene Frage) oder „Nächster Schritt“.
        public let isQuestion: Bool
        /// Übernehmen setzt den Vorschlag ins laufende Thema; ohne laufendes Thema nimmt der Stand ihn nicht an.
        public let canAdopt: Bool
    }

    /// Wörtliche Stelle im Transkript zu einem Eintrag.
    public struct Quote: Equatable, Sendable, Identifiable {
        /// Kennung des angezeigten Absatzes; dorthin springt die Ansicht.
        public let id: String
        public let start: Double
        public let text: String
        public let speaker: String?
    }

    public let summary: String
    public let topics: [Topic]
    /// Punkte aus dem Termin, in der Reihenfolge des Stands.
    public let planned: [AgendaPoint]
    /// Besprochenes, das nicht auf der Agenda stand.
    public let unplanned: [AgendaPoint]
    /// Vorschläge der KI, die weder übernommen noch verworfen sind.
    public let proposals: [Proposal]

    public init(_ stand: LiveStandV2) {
        summary = stand.summary.trimmingCharacters(in: .whitespacesAndNewlines)
        let currentId = Self.currentBlock(stand.blocks)?.id
        var number = 0
        topics = stand.blocks.compactMap { block -> Topic? in
            let untitled = Self.isUntitled(block)
            let entries = block.items.compactMap { Self.entry($0, topic: block.title) }
            // Ein leerer Sammelblock ist nur ein Rest der Migration und kein Thema.
            if untitled, entries.isEmpty { return nil }
            if !untitled { number += 1 }
            return Topic(id: block.id, title: block.title, start: Double(max(0, block.start)) / 1000,
                         isCurrent: block.id == currentId, isUntitled: untitled, number: untitled ? nil : number, entries: entries)
        }
        var planned: [AgendaPoint] = [], unplanned: [AgendaPoint] = []
        for point in stand.agenda {
            let shown = AgendaPoint(id: point.id, title: point.title, covered: point.status == "covered")
            if point.appointment_id == nil || point.status == "unplanned" { unplanned.append(shown) } else { planned.append(shown) }
        }
        self.planned = planned; self.unplanned = unplanned
        proposals = stand.recommendations.filter { $0.status == "proposed" }
            .map { recommendation in
                // Probe an einer Kopie: Die Regel steht nur im Stand selbst.
                var probe = stand
                return Proposal(id: recommendation.id, text: recommendation.text, isQuestion: recommendation.kind == "open_question",
                                canAdopt: probe.adoptRecommendation(recommendation.id))
            }
    }

    /// Noch nichts ausgewertet: weder Kurzfassung noch Themen, Agenda oder Vorschläge.
    public var isEmpty: Bool { summary.isEmpty && topics.isEmpty && planned.isEmpty && unplanned.isEmpty && proposals.isEmpty }

    /// Das laufende Thema: das zuletzt begonnene offene, sonst das zuletzt begonnene überhaupt.
    public var current: Topic? { topics.first(where: \.isCurrent) }

    public var coveredCount: Int { planned.filter(\.covered).count }

    /// Offene Fragen aller Themen, in der Reihenfolge des Verlaufs.
    public var openQuestions: [Entry] {
        topics.flatMap(\.entries).filter { $0.kind == .question && $0.state != .closed }
    }

    public func entry(_ id: String) -> Entry? { topics.flatMap(\.entries).first { $0.id == id } }

    /// Zitate zu Belegen eines Eintrags: höchstens `limit`, je angezeigtem Absatz eines, in Reihenfolge der Zeit.
    /// Belege, deren Absatz es im Transkript nicht mehr gibt, entfallen; die Ansicht sagt das dann.
    public static func quotes(for evidence: [StandEvidence], in segments: [LiveSegment], limit: Int = 3) -> [Quote] {
        let shown = LiveRefinement.preferredSegments(segments)
        var seen = Set<String>(), quotes: [Quote] = []
        for item in evidence.sorted(by: { $0.start == $1.start ? $0.segment_id < $1.segment_id : $0.start < $1.start }) {
            guard let target = LiveRefinement.displayTarget(for: item.segment_id, in: segments),
                  let line = shown.first(where: { $0.id == target }), seen.insert(target).inserted else { continue }
            let text = line.text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty else { continue }
            quotes.append(Quote(id: target, start: line.start, text: text, speaker: line.speaker))
            if quotes.count == max(1, limit) { break }
        }
        return quotes
    }

    private static func isUntitled(_ block: StandBlock) -> Bool {
        block.id.hasPrefix("migration/without-topic") && block.title == "Ohne Thema"
    }

    private static func currentBlock(_ blocks: [StandBlock]) -> StandBlock? {
        let named = blocks.filter { !isUntitled($0) }
        let latest: ([StandBlock]) -> StandBlock? = { list in
            list.max { $0.start == $1.start ? $0.id < $1.id : $0.start < $1.start }
        }
        return latest(named.filter { $0.status == "open" }) ?? latest(named)
            ?? blocks.first { isUntitled($0) && !$0.items.isEmpty }
    }

    private static func entry(_ item: StandItem, topic: String) -> Entry? {
        let state: Entry.State
        switch item.status {
        case "discarded": return nil
        case "done", "answered": state = .closed
        case "answer_proposed": state = .answerProposed
        default: state = .open
        }
        let kind: Entry.Kind
        switch item.kind {
        case "task": kind = .task
        case "question": kind = .question
        case "decision": kind = .decision
        default: kind = .statement
        }
        let text = item.text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return nil }
        return Entry(id: item.id, kind: kind, text: text, owner: clean(item.owner), due: clean(item.due), state: state, topic: topic,
                     evidence: item.evidence, answerEvidence: kind == .question ? item.answer_evidence : [])
    }

    private static func clean(_ value: String?) -> String? {
        guard let trimmed = value?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else { return nil }
        return trimmed
    }
}
