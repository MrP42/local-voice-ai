import Foundation
import CryptoKit
import Darwin

public struct MeetingSegment: Codable, Equatable, Sendable {
    public let index: Int
    public let start: Double
    public let end: Double
    public var text: String
    public var speaker: String?
    public var language: String?
    public init(index: Int, start: Double, end: Double, text: String,
                speaker: String? = nil, language: String? = nil) {
        self.index = index; self.start = start; self.end = end; self.text = text; self.speaker = speaker
        self.language = language
    }
}

/// Same content schema as Desktop minutes. Names, owners and deadlines may be unknown.
public struct MeetingMinutes: Codable, Equatable, Sendable {
    public struct Decision: Codable, Equatable, Sendable { public var text: String; public var context: String }
    public struct Task: Codable, Equatable, Sendable {
        public var text: String; public var assignee: String?; public var due: String?
        enum CodingKeys: String, CodingKey { case text, assignee, due }
        public func encode(to encoder: Encoder) throws {
            var box = encoder.container(keyedBy: CodingKeys.self)
            try box.encode(text, forKey: .text); try box.encode(assignee, forKey: .assignee); try box.encode(due, forKey: .due)
        }
    }
    public struct Step: Codable, Equatable, Sendable {
        public var text: String; public var owner: String?
        enum CodingKeys: String, CodingKey { case text, owner }
        public func encode(to encoder: Encoder) throws {
            var box = encoder.container(keyedBy: CodingKeys.self)
            try box.encode(text, forKey: .text); try box.encode(owner, forKey: .owner)
        }
    }
    public struct Recommendation: Codable, Equatable, Sendable { public var text: String; public var reason: String }
    public struct Question: Codable, Equatable, Sendable { public var text: String }
    public var summary: String
    public var scope: String
    public var decisions: [Decision]
    public var tasks: [Task]
    public var next_steps: [Step]
    public var follow_ups: [Recommendation]
    public var open_questions: [Question]
    /// Feldpfad (z. B. `decisions.0`) auf Segment-IDs und Audiozeiten; fehlt in Altarchiven.
    public var evidence: [String: [LiveEvidence]]?
    public var quotes: [String: String]?
    public var skippedSections: [MinutesSection]?
    public var sectionOutline: [LiveEvidence]?
    public var fallbackReason: String?
    public var generatedWithoutAI: Bool = false
    enum CodingKeys: String, CodingKey {
        case summary, scope, decisions, tasks, next_steps, follow_ups, open_questions
        case evidence, quotes, skippedSections, sectionOutline, fallbackReason, generatedWithoutAI
    }
    public init(from decoder: Decoder) throws {
        let box = try decoder.container(keyedBy: CodingKeys.self)
        summary = try box.decode(String.self, forKey: .summary)
        scope = try box.decode(String.self, forKey: .scope)
        decisions = try box.decode([Decision].self, forKey: .decisions)
        tasks = try box.decode([Task].self, forKey: .tasks)
        next_steps = try box.decode([Step].self, forKey: .next_steps)
        follow_ups = try box.decode([Recommendation].self, forKey: .follow_ups)
        open_questions = try box.decode([Question].self, forKey: .open_questions)
        evidence = try box.decodeIfPresent([String: [LiveEvidence]].self, forKey: .evidence)
        quotes = try box.decodeIfPresent([String: String].self, forKey: .quotes)
        skippedSections = try box.decodeIfPresent([MinutesSection].self, forKey: .skippedSections)
        sectionOutline = try box.decodeIfPresent([LiveEvidence].self, forKey: .sectionOutline)
        fallbackReason = try box.decodeIfPresent(String.self, forKey: .fallbackReason)
        generatedWithoutAI = try box.decodeIfPresent(Bool.self, forKey: .generatedWithoutAI) ?? false
    }
    public init(summary: String, scope: String, decisions: [Decision], tasks: [Task], next_steps: [Step], follow_ups: [Recommendation], open_questions: [Question]) {
        self.summary = summary; self.scope = scope; self.decisions = decisions; self.tasks = tasks
        self.next_steps = next_steps; self.follow_ups = follow_ups; self.open_questions = open_questions
    }
    /// Factual fields are extractive: unsupported names/dates cannot silently become minutes.
    /// Recommendations remain proposals, with an exact source quote as their reason.
    public func validateEvidence(in source: String) throws {
        func normalized(_ value: String) -> String {
            value.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ").lowercased()
        }
        let evidence = normalized(source)
        func quoted(_ value: String) -> Bool { normalized(value).isEmpty || Self.containsQuote(value, in: source) }
        func attributed(_ name: String?, text: String) -> Bool { name.map { !normalized($0).isEmpty && Self.containsAttribution($0, in: text) } ?? true }
        guard (evidence.isEmpty || !normalized(summary).isEmpty), summary.split(whereSeparator: { $0.isNewline }).allSatisfy({ quoted(String($0)) }), quoted(scope),
              decisions.allSatisfy({ quoted($0.text) && quoted($0.context) }),
              tasks.allSatisfy({ quoted($0.text) && attributed($0.assignee, text: $0.text) && attributed($0.due, text: $0.text) }),
              next_steps.allSatisfy({ quoted($0.text) && attributed($0.owner, text: $0.text) }),
              open_questions.allSatisfy({ quoted($0.text) }),
              follow_ups.allSatisfy({ !$0.reason.isEmpty && quoted($0.reason) }) else { throw VoiceError.invalid }
    }
    /// Wortgrenzen erhalten: „10“ darf weder „2010“ noch „10.5“ belegen.
    static func containsQuote(_ value: String, in text: String) -> Bool {
        func normalized(_ value: String) -> String {
            value.lowercased().components(separatedBy: CharacterSet.alphanumerics.inverted)
                .filter { !$0.isEmpty }.joined(separator: " ")
        }
        let quote = normalized(value), source = normalized(text)
        func numbers(_ value: String) -> Set<String> {
            let regex = try! NSRegularExpression(pattern: #"\p{N}+(?:[.,:/-]\p{N}+)*"#)
            return Set(regex.matches(in: value, range: NSRange(value.startIndex..., in: value)).compactMap {
                Range($0.range, in: value).map { String(value[$0]) }
            })
        }
        return !quote.isEmpty && (" " + source + " ").contains(" " + quote + " ")
            && numbers(value).isSubset(of: numbers(text))
    }
    static func containsAttribution(_ value: String, in text: String) -> Bool {
        let pattern = "(?<![\\p{L}\\p{N}_])" + NSRegularExpression.escapedPattern(for: value) + "(?![\\p{L}\\p{N}_])"
        return text.range(of: pattern, options: [.regularExpression, .caseInsensitive]) != nil
    }
    public static func fromSelection(_ data: Data, source: [String]) throws -> Self {
        struct SelectedTask: Decodable { let index: Int; let assignee: String?; let due: String? }
        struct SelectedStep: Decodable { let index: Int; let owner: String? }
        struct SelectedRecommendation: Decodable { let index: Int; let text: String }
        struct Selection: Decodable {
            let summary: [Int]; let decisions: [Int]; let tasks: [SelectedTask]; let next_steps: [SelectedStep]; let follow_ups: [SelectedRecommendation]; let open_questions: [Int]
        }
        guard data.count <= 32768, source.count <= 1000 else { throw VoiceError.invalid }
        let selected = try JSONDecoder().decode(Selection.self, from: data)
        guard !selected.summary.isEmpty, selected.summary.count <= 2 else { throw VoiceError.invalid }
        func quote(_ index: Int) throws -> String {
            guard source.indices.contains(index) else { throw VoiceError.invalid }
            return source[index].trimmingCharacters(in: .whitespacesAndNewlines)
        }
        func attribution(_ value: String?, in text: String) -> String? {
            guard let value, !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  Self.containsAttribution(value, in: text) else { return nil }
            return value
        }
        let summary = try Array(Set(selected.summary)).sorted().map(quote).joined(separator: "\n")
        var report = Self(summary: summary, scope: try quote(selected.summary[0]),
            decisions: try Array(Set(selected.decisions)).sorted().map { Decision(text: try quote($0), context: "") },
            tasks: try selected.tasks.map { task in
                let text = try quote(task.index)
                return Task(text: text, assignee: attribution(task.assignee, in: text), due: attribution(task.due, in: text))
            },
            next_steps: try selected.next_steps.map { step in
                let text = try quote(step.index)
                return Step(text: text, owner: attribution(step.owner, in: text))
            },
            follow_ups: try selected.follow_ups.map {
                guard !$0.text.isEmpty, $0.text.count <= 800 else { throw VoiceError.invalid }
                return Recommendation(text: $0.text, reason: try quote($0.index))
            },
            open_questions: try Array(Set(selected.open_questions)).sorted().map { Question(text: try quote($0)) })
        // Conservative repair of category mistakes seen in the German device fixture.
        func unresolved(_ text: String) -> Bool {
            text.contains("?") || text.range(of: "\\b(offen|unklar|ungeklärt|unbekannt)\\b", options: [.regularExpression, .caseInsensitive]) != nil
        }
        func collectiveFuture(_ text: String) -> Bool {
            let value = text.lowercased()
            return value.range(of: "\\b(wir|gemeinsam)\\b", options: .regularExpression) != nil &&
                (value.contains("nächste") || value.contains("morgen") || value.contains("werden") || value.range(of: "\\b(montag|dienstag|mittwoch|donnerstag|freitag|samstag|sonntag)\\b", options: .regularExpression) != nil)
        }
        report.open_questions = report.open_questions.filter { unresolved($0.text) }
        var tasks: [Task] = []
        for task in report.tasks {
            if report.decisions.contains(where: { $0.text == task.text }) { continue }
            if unresolved(task.text) {
                if !report.open_questions.contains(where: { $0.text == task.text }) { report.open_questions.append(Question(text: task.text)) }
            } else if task.assignee == nil && collectiveFuture(task.text) {
                if !report.next_steps.contains(where: { $0.text == task.text }) { report.next_steps.append(Step(text: task.text, owner: nil)) }
            } else { tasks.append(task) }
        }
        report.tasks = tasks
        let priorities = report.decisions.map(\.text) + report.tasks.map(\.text)
        if !priorities.isEmpty && !selected.summary.contains(where: { index in priorities.contains((try? quote(index)) ?? "") }) {
            report.summary = Array(priorities.prefix(2)).joined(separator: "\n")
        }
        if let topic = source.first(where: { $0.localizedCaseInsensitiveContains("besprechen") || $0.localizedCaseInsensitiveContains("geht es um") }) { report.scope = topic }
        try report.validateEvidence(in: source.joined(separator: "\n"))
        return report
    }
    public static func decode(_ data: Data) throws -> Self {
        guard data.count <= 128 * 1024,
              let object = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              Set(object.keys).subtracting(["evidence", "quotes", "generatedWithoutAI", "skippedSections", "sectionOutline", "fallbackReason"]) == Set(["summary", "scope", "decisions", "tasks", "next_steps", "follow_ups", "open_questions"]) else { throw VoiceError.invalid }
        func bounded(_ value: Any) -> Bool {
            if let text = value as? String { return text.count <= 8192 }
            if let array = value as? [Any] { return array.count <= 100 && array.allSatisfy(bounded) }
            if let dict = value as? [String: Any] { return dict.values.allSatisfy(bounded) }
            return value is NSNull
        }
        guard bounded(object.filter { !["evidence", "generatedWithoutAI", "skippedSections", "sectionOutline"].contains($0.key) }) else { throw VoiceError.invalid }
        let fields: [String: Set<String>] = ["decisions": ["text", "context"], "tasks": ["text", "assignee", "due"], "next_steps": ["text", "owner"], "follow_ups": ["text", "reason"], "open_questions": ["text"]]
        for (key, keys) in fields {
            guard let items = object[key] as? [[String: Any]], items.allSatisfy({ Set($0.keys) == keys }) else { throw VoiceError.invalid }
        }
        return try JSONDecoder().decode(Self.self, from: data)
    }
}

public struct MeetingDocument: Codable, Identifiable, Sendable {
    /// Ausdrückliche Wahl bleibt bindend; die Automatik darf lokale Checkpoint-Wege wechseln.
    public func minutesCandidates(choices: [ModelChoice], forceLocal: Bool = false) throws -> [ModelChoice] {
        if !forceLocal {
            if let key = minutesRouteKey {
                guard let choice = choices.first(where: { $0.id == key }) else { throw ModelFailure.unavailable }
                return [choice]
            }
            guard minutesCheckpoint?.requiresRouteDecision != true else { throw ModelFailure.unavailable }
        }
        let candidates = choices.filter { $0.route.isLocal }
        // Reine Reihenfolgeentscheidung: der letzte lokale Teilstand hat Vorrang,
        // weitere gespeicherte Wege bleiben auch ohne installiertes Modell erhalten.
        let preferred = minutesCheckpoint.flatMap { checkpoint in
            checkpoint.parts.isEmpty ? nil : checkpoint.recoveredLocalRouteKey
        }
        let first = candidates.first { $0.id == preferred }
            ?? candidates.first { !(minutesCheckpoint(for: $0.route)?.parts.isEmpty ?? true) }
        guard let first else { return candidates }
        return [first] + candidates.filter { $0.id != first.id }
    }

    /// Keine Teile zwischen Modellwegen mischen. Das alte Einzelfeld bleibt lesbar.
    public func minutesCheckpoint(for route: ModelRoute) -> MinutesCheckpoint? {
        if minutesCheckpoint?.recoveredRoute == route { return minutesCheckpoint }
        guard route.isLocal else { return nil }
        return localMinutesCheckpoints?[route.key]
    }

    /// Abschluss-Transkript mit verfeinerten Live-Abschnitten; Einwilligung prüft die Pipeline erneut.
    public func minutesSegments() -> [LiveSegment] {
        segments.map { LiveSegment(id: "final:\($0.index)", start: $0.start, end: $0.end,
            text: $0.text, speaker: $0.speaker, language: $0.language) }
            + (liveSegments ?? []).filter { $0.isFinal && $0.refined }
    }
    /// Darf dieser Abschnitt mit KI ausgewertet werden? Mit Nachweis (Live-Aufnahme)
    /// nur, wenn die KI-Einwilligung den ganzen Zeitbereich deckt. Ohne Nachweis
    /// (Dateiimport durch die Person selbst) wie bisher.
    public func aiPermitted(_ s: MeetingSegment) -> Bool {
        consent.map { $0.allows(.aiAnalysis, from: s.start, to: s.end) } ?? true
    }

    public let id: UUID
    public let createdAt: Date
    public let originalName: String
    public let originalExtension: String
    public let digest: String
    public let bytes: Int64
    public let duration: Double
    /// `nil` in Altarchiven: Aufnahmebeginn/Live-Zeilen bestimmen die bisherige Art.
    public var kind: MeetingKind?
    public var nextOffset: Double = 0
    public var segments: [MeetingSegment] = []
    public var minutes: MeetingMinutes?
    public var summaryParts: [MeetingMinutes]?
    public var summarizedSegments: Int?
    public var processingEvents: [ProcessingEvent]?
    public var timings: [String: Double]?
    /// Einwilligungsnachweis (Zeitpunkt, Weg, Umfang, Zweck, Verantwortlicher, Löschfrist).
    /// Fehlt bei Altbeständen vor 0.23.0.
    public var consent: ConsentLog?
    /// Externe Modellfreigaben neben der bestehenden KI-Einwilligung; Altarchive bleiben lesbar.
    public var modelConsents: [ModelConsentRecord]?
    /// Laufendes Protokoll während der Aufnahme (Entwurf mit Belegen).
    public var live: LiveState?
    /// Authoritative live stand; `live` remains the compatibility projection.
    public var liveStand: LiveStandV2?
    public var liveMarkers: [LiveMarker]?
    /// Live-Transkript (Apple und Whisper), bleibt neben dem Endlauf erhalten.
    public var liveSegments: [LiveSegment]?
    public var liveNotes: String?
    /// Getippte Notizen bleiben von automatisch erzeugten Live-Notizen getrennt.
    public var personalNotes: [MeetingNote]?
    /// Explizit nutzerzugeordnete Namen; unbestätigte Altwerte werden beim Dekodieren Vorschläge.
    public var speakerNames: [String: String]?
    /// Explizite Nutzerzuordnungen mit dem bestätigten Namen; Altwerte sind kein Identitätsbeleg.
    public var speakerNameAssignments: [String: String]?
    /// Automatische oder unbestätigte Altnamen; niemals als bestätigte Namen exportieren.
    public var suggestedSpeakerNames: [String: String]?
    /// Im Live-Lauf ausgelassene Bereiche; der Abschluss-Pass liest weiterhin das ganze Original.
    public var deferredRefinement: [LiveRefinementRange]?
    public var minutesCheckpoint: MinutesCheckpoint?
    /// Additiv: höchstens ein Teilstand je lokalem Weg, neben dem alten Einzelfeld.
    public var localMinutesCheckpoints: [String: MinutesCheckpoint]?
    /// Übergangsweise ein alter Teilstand je Weg, bis das fertige Protokoll gesichert ist.
    public var previousMinutesCheckpoints: [MinutesCheckpoint]?
    public var minutesRouteKey: String?
    /// Titel (lva#837): bei Live-Aufnahmen der Sitzungstitel, nach Umbenennen der eigene; `nil` = automatisch.
    public var title: String?
    /// `true`, wenn der Titel vom Nutzer stammt; automatische Titel überschreiben ihn nie.
    public var titleIsUser: Bool?
    /// Bei der Aufnahme eingetragene Teilnehmende (nur Live-Aufnahmen).
    public var participantNames: [String]?
    /// Legacy marker: calendar-derived fields were removed by the old import policy.
    /// New confirmed takeovers are ordinary user content and leave this nil.
    public var calendarDerivedFieldsRemoved: Bool?
    /// Beginn der Aufnahme (Live); Importe haben nur `createdAt`.
    public var recordedAt: Date?
    /// Altbestände bleiben erhalten, bis ein Einwilligungsnachweis vorliegt.
    public var requiresMinutesConsent: Bool { consent == nil && minutes == nil }
}

extension MeetingDocument {
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(UUID.self, forKey: .id)
        createdAt = try values.decode(Date.self, forKey: .createdAt)
        originalName = try values.decode(String.self, forKey: .originalName)
        originalExtension = try values.decode(String.self, forKey: .originalExtension)
        digest = try values.decode(String.self, forKey: .digest)
        bytes = try values.decode(Int64.self, forKey: .bytes)
        duration = try values.decode(Double.self, forKey: .duration)
        kind = try values.decodeIfPresent(MeetingKind.self, forKey: .kind)
        nextOffset = try values.decode(Double.self, forKey: .nextOffset)
        segments = try values.decode([MeetingSegment].self, forKey: .segments)
        minutes = try values.decodeIfPresent(MeetingMinutes.self, forKey: .minutes)
        summaryParts = try values.decodeIfPresent([MeetingMinutes].self, forKey: .summaryParts)
        summarizedSegments = try values.decodeIfPresent(Int.self, forKey: .summarizedSegments)
        processingEvents = try values.decodeIfPresent([ProcessingEvent].self, forKey: .processingEvents)
        timings = try values.decodeIfPresent([String: Double].self, forKey: .timings)
        consent = try values.decodeIfPresent(ConsentLog.self, forKey: .consent)
        modelConsents = try values.decodeIfPresent([ModelConsentRecord].self, forKey: .modelConsents)
        live = try values.decodeIfPresent(LiveState.self, forKey: .live)
        if values.contains(.liveStand), try !values.decodeNil(forKey: .liveStand) {
            // Match session recovery: unknown/malformed schemas fail closed.
            // A legacy projection must never hide an unsupported stand.
            liveStand = try StandMigration.decode(from: values.superDecoder(forKey: .liveStand))
        } else { liveStand = try live?.standV2() }
        liveMarkers = try values.decodeIfPresent([LiveMarker].self, forKey: .liveMarkers)
        liveSegments = try values.decodeIfPresent([LiveSegment].self, forKey: .liveSegments)
        liveNotes = try values.decodeIfPresent(String.self, forKey: .liveNotes)
        personalNotes = try values.decodeIfPresent([MeetingNote].self, forKey: .personalNotes)
        speakerNames = try values.decodeIfPresent([String: String].self, forKey: .speakerNames)
        speakerNameAssignments = try values.decodeIfPresent([String: String].self, forKey: .speakerNameAssignments)
        suggestedSpeakerNames = try values.decodeIfPresent([String: String].self, forKey: .suggestedSpeakerNames)
        deferredRefinement = try values.decodeIfPresent([LiveRefinementRange].self, forKey: .deferredRefinement)
        minutesCheckpoint = try values.decodeIfPresent(MinutesCheckpoint.self, forKey: .minutesCheckpoint)
        localMinutesCheckpoints = try values.decodeIfPresent([String: MinutesCheckpoint].self, forKey: .localMinutesCheckpoints)
        previousMinutesCheckpoints = try values.decodeIfPresent([MinutesCheckpoint].self, forKey: .previousMinutesCheckpoints)
        minutesRouteKey = try values.decodeIfPresent(String.self, forKey: .minutesRouteKey)
        title = try values.decodeIfPresent(String.self, forKey: .title)
        titleIsUser = try values.decodeIfPresent(Bool.self, forKey: .titleIsUser)
        participantNames = try values.decodeIfPresent([String].self, forKey: .participantNames)
        calendarDerivedFieldsRemoved = try values.decodeIfPresent(Bool.self, forKey: .calendarDerivedFieldsRemoved)
        recordedAt = try values.decodeIfPresent(Date.self, forKey: .recordedAt)
        if let checkpoint = minutesCheckpoint, let key = checkpoint.recoveredLocalRouteKey {
            // Altarchive werden beim nächsten regulären Schreiben verlustfrei übernommen.
            if let previous = localMinutesCheckpoints?[key], previous.binding != checkpoint.binding {
                try retainMinutesCheckpoint(previous)
            }
            localMinutesCheckpoints = localMinutesCheckpoints ?? [:]
            localMinutesCheckpoints?[key] = checkpoint
        }
        // Unbestätigte Namen aus Altarchiven werden ausschließlich als Vorschläge behandelt.
        var suggestions = suggestedSpeakerNames ?? [:]
        for (speaker, name) in speakerNames ?? [:] where speakerNameAssignments?[speaker] != name {
            if suggestions[speaker] == nil { suggestions[speaker] = name }
            speakerNames?[speaker] = nil
        }
        suggestedSpeakerNames = suggestions.isEmpty ? nil : suggestions
    }

    mutating func retainMinutesCheckpoint(_ checkpoint: MinutesCheckpoint) throws {
        guard !(previousMinutesCheckpoints ?? []).contains(checkpoint) else { return }
        // Nie einen weiteren vollständigen Transkript-Snapshot anhängen oder einen
        // fremden Zwischenstand überschreiben. Bei erneutem Bindungswechsel bleibt
        // die Datei unverändert; erst ein fertiges Protokoll erlaubt die Bereinigung.
        let route = checkpoint.recoveredRoute?.key
        guard !(previousMinutesCheckpoints ?? []).contains(where: { $0.recoveredRoute?.key == route }) else {
            throw VoiceError.conflict
        }
        previousMinutesCheckpoints = (previousMinutesCheckpoints ?? []) + [checkpoint]
    }
}

/// Separate from short Watch captures. Commit the original before acknowledging import.
/// One archive actor owns a root; chunks advance using compare-and-swap offsets.
public actor MeetingArchive {
    private let root: URL
    private let quota: Int64
    private let fm = FileManager.default
    public init(root: URL, quota: Int64 = Int64(4) << 30) throws {
        guard quota > 0 else { throw VoiceError.invalid }
        self.root = root; self.quota = quota
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        // Reste abgebrochener Löschvorgänge (lva#837) entfernen; sie sind schon unsichtbar.
        for leftover in (try? FileManager.default.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? []
        where leftover.lastPathComponent.hasPrefix(".delete-") { try? FileManager.default.removeItem(at: leftover) }
    }
    public func list() throws -> [MeetingDocument] {
        try fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)
            .compactMap { UUID(uuidString: $0.lastPathComponent) }
            .map { try load($0) }.sorted { $0.createdAt > $1.createdAt }
    }
    public func load(_ id: UUID) throws -> MeetingDocument {
        let data = try Data(contentsOf: folder(id).appendingPathComponent("meeting.json"))
        let document = try JSONDecoder().decode(MeetingDocument.self, from: data)
        // Ein mit eigener Stimme begonnenes Diktat bleibt auch nach „Person kommt“ unbegrenzt.
        guard data.count <= 32 * 1024 * 1024 ||
              (document.consent?.canRecord == true && document.consent?.captureDurationLimit == nil) else { throw VoiceError.invalid }
        guard document.id == id else { throw VoiceError.conflict }
        return document
    }
    public func originalURL(_ id: UUID) throws -> URL {
        let doc = try load(id)
        guard doc.originalExtension.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber) }), doc.originalExtension.count <= 10 else { throw VoiceError.invalid }
        let url = folder(id).appendingPathComponent("original." + doc.originalExtension)
        guard try url.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey]).isRegularFile == true,
              try url.resourceValues(forKeys: [.isSymbolicLinkKey]).isSymbolicLink != true else { throw VoiceError.persistence }
        return url
    }
    /// Nachweis und Live-Ergebnis einer in der App aufgenommenen Besprechung.
    public struct LiveImport: Sendable {
        public var consent: ConsentLog
        public var live: LiveState?
        public var liveStand: LiveStandV2?
        public var markers: [LiveMarker]
        public var segments: [LiveSegment]
        public var notes: String?
        public var deferredRefinement: [LiveRefinementRange]?
        public var title: String?
        public var participantNames: [String]?
        public var startedAt: Date?
        public var kind: MeetingKind?
        public var calendarDerivedFieldsRemoved: Bool?
        public init(consent: ConsentLog, live: LiveState?, segments: [LiveSegment], notes: String?, deferredRefinement: [LiveRefinementRange]? = nil,
                    title: String? = nil, participantNames: [String]? = nil, startedAt: Date? = nil, kind: MeetingKind? = nil,
                    liveStand: LiveStandV2? = nil, markers: [LiveMarker] = [], calendarDerivedFieldsRemoved: Bool? = nil) {
            self.consent = consent; self.live = live; self.segments = segments; self.notes = notes
            self.deferredRefinement = deferredRefinement
            self.title = title; self.participantNames = participantNames; self.startedAt = startedAt
            self.kind = kind
            self.liveStand = liveStand; self.markers = markers
            self.calendarDerivedFieldsRemoved = calendarDerivedFieldsRemoved
        }
    }

    /// `live` wird im selben Schritt wie das Original geschrieben: ein Dokument
    /// aus einer Live-Aufnahme existiert nie ohne seinen Einwilligungsnachweis.
    ///
    /// Mit `id` ist der Import wiederholbar: liegt das Dokument schon vollständig vor
    /// (Absturz nach dem Übernehmen, vor dem Aufräumen der Quelle), wird es
    /// unverändert zurückgegeben. Das Dokument entsteht in einem Staging-Ordner,
    /// wird synchronisiert und erst dann mit einem einzigen Rename sichtbar.
    public func importMedia(_ source: URL, duration: Double, live: LiveImport? = nil, id fixedId: UUID? = nil, name: String? = nil,
                            minutesRouteKey: String? = nil) throws -> MeetingDocument {
        let displayName = String((name ?? source.lastPathComponent).prefix(255))
        let incomingStand = try live?.liveStand ?? live?.live?.standV2()
        if let fixedId, fm.fileExists(atPath: folder(fixedId).path) {
            // Wiederholung: nur dasselbe Original mit denselben Sitzungsdaten gilt als schon übernommen.
            let existing = try load(fixedId)
            let archived = try originalURL(fixedId)
            let size = try DurableFiles.byteCount(of: archived)
            guard existing.originalName == displayName,
                  size == existing.bytes, try Self.sha256(of: archived) == existing.digest,
                  try Self.sha256(of: source) == existing.digest,
                  existing.consent == live?.consent,
                  (live?.liveStand != nil || existing.live == live?.live), existing.liveStand == incomingStand,
                  (existing.liveMarkers ?? []) == (live?.markers ?? []),
                  existing.kind == live?.kind,
                  (existing.liveSegments ?? []) == (live?.segments ?? []),
                  (existing.deferredRefinement ?? []) == (live?.deferredRefinement ?? []),
                  existing.liveNotes == live?.notes.flatMap({ $0.isEmpty ? nil : String($0.prefix(100_000)) }) else { throw VoiceError.conflict }
            // Der erste Versuch kann nach dem Rename vor dem Sync abgebrochen sein: erneut sichern.
            try commitSync(archived)
            try commitSync(folder(fixedId).appendingPathComponent("meeting.json"))
            try commitSync(folder(fixedId))
            try commitSync(root)
            try releaseCapture(fixedId)
            return existing
        }
        let unlimited = live?.consent.records.first?.reason == .ownVoice
        guard duration.isFinite, duration > 0, unlimited || duration <= 7200 else { throw VoiceError.invalid }
        if let live { guard live.consent.canRecord, unlimited || live.segments.count <= 20_000 else { throw VoiceError.invalid } }
        if let live, let kind = live.kind, kind != .imported {
            guard kind == live.consent.recordingKind else { throw VoiceError.invalid }
        }
        let info = try source.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
        guard info.isRegularFile == true, info.isSymbolicLink != true,
              let bytes = try DurableFiles.byteCount(of: source) else { throw VoiceError.invalid }
        guard live?.consent.allowsOriginalSize(bytes) ?? (bytes > 0 && bytes <= Int64(2) << 30) else { throw VoiceError.invalid }
        let ext = source.pathExtension.lowercased()
        guard !ext.isEmpty, ext.count <= 10, ext.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber) }) else { throw VoiceError.invalid }
        let id = fixedId ?? UUID(), staging = root.appendingPathComponent(".import-" + id.uuidString)
        // Derselbe Wiederanlauf ersetzt nur seine eigene unbestätigte Kopie. Sonst
        // würde ein Absturz während des Kopierens das Kontingent dauerhaft doppelt belegen.
        if fixedId != nil, fm.fileExists(atPath: staging.path) { try fm.removeItem(at: staging) }
        // Count actual files, including interrupted imports and damaged metadata.
        let used = try originalBytes()
        let reserved = try reservedBytes(excluding: fixedId)
        guard used <= quota, reserved <= quota - used, bytes <= quota - used - reserved else { throw VoiceError.full }
        if let fixedId, let reservation = try captureReservation(fixedId) {
            guard bytes <= reservation.originalBytes else { throw VoiceError.full }
        }
        try fm.createDirectory(at: staging, withIntermediateDirectories: false)
        defer { try? fm.removeItem(at: staging) }
        let target = staging.appendingPathComponent("original." + ext)
        try fm.copyItem(at: source, to: target)
        let reader = try FileHandle(forReadingFrom: target)
        defer { try? reader.close() }
        var hash = SHA256()
        var copied: Int64 = 0
        while let part = try reader.read(upToCount: 1024 * 1024), !part.isEmpty {
            copied += Int64(part.count); guard copied <= bytes else { throw VoiceError.conflict }
            hash.update(data: part)
        }
        guard copied == bytes else { throw VoiceError.conflict }
        try commitSync(target)
        var doc = MeetingDocument(id: id, createdAt: Date(), originalName: displayName, originalExtension: ext,
            digest: hash.finalize().map { String(format: "%02x", $0) }.joined(), bytes: bytes, duration: duration)
        doc.minutesRouteKey = minutesRouteKey
        if let live {
            doc.kind = live.kind
            doc.consent = live.consent; doc.live = live.live; doc.liveSegments = live.segments
            doc.liveStand = live.liveStand ?? incomingStand
            doc.liveMarkers = live.markers.isEmpty ? nil : live.markers
            doc.deferredRefinement = live.deferredRefinement
            doc.liveNotes = live.notes.flatMap { $0.isEmpty ? nil : String($0.prefix(100_000)) }
            doc.title = MeetingListing.cleanTitle(live.title)
            doc.participantNames = live.participantNames.map { Array($0.prefix(200).map { String($0.prefix(120)) }) }.flatMap { $0.isEmpty ? nil : $0 }
            doc.recordedAt = live.startedAt
            doc.calendarDerivedFieldsRemoved = live.calendarDerivedFieldsRemoved
        }
        try write(try JSONEncoder().encode(doc), at: staging.appendingPathComponent("meeting.json"),
                  unlimited: doc.consent?.captureDurationLimit == nil && doc.consent?.canRecord == true)
        try commitSync(staging.appendingPathComponent("meeting.json"))
        try commitSync(staging)
        // Assistent (Klasse B): Mit dem Verschieben wird die Besprechung für den Bestand sichtbar (neue Quelle, auch aus dem Import).
        try AssistantContentWatch.shared.around { try fm.moveItem(at: staging, to: folder(id)) }
        try commitSync(root)
        if let fixedId { try releaseCapture(fixedId) }
        return doc
    }

    /// Vor dem Start dauerhaft reservieren. Andere Importe berücksichtigen diese Datei
    /// auch nach einem Prozessabbruch; Freigabe erst nach erfolgreichem Archiv-Commit.
    public func reserveCapture(_ id: UUID, freeBytes: Int64) throws -> RecordingStorageBudget {
        guard freeBytes >= 0 else { throw VoiceError.full }
        if let existing = try captureReservation(id) { return existing }
        let used = try originalBytes(), reserved = try reservedBytes(excluding: nil)
        guard used <= quota, reserved <= quota - used else { throw VoiceError.full }
        let available = quota - used - reserved
        let disk = max(0, freeBytes - RecordingStorageBudget.safetyBytes) / 3
        let bytes = min(available, disk)
        guard bytes > RecordingStorageBudget.headerBytes else { throw VoiceError.full }
        let budget = RecordingStorageBudget(originalBytes: bytes)
        try write(try JSONEncoder().encode(budget), at: reservationURL(id))
        return budget
    }

    public func releaseCapture(_ id: UUID) throws {
        let url = reservationURL(id)
        if fm.fileExists(atPath: url.path) { try fm.removeItem(at: url); try syncDirectory(root) }
    }

    /// Absturz zwischen Reservierung und Recorder-Start: ohne CAF gibt es kein
    /// Original zu schützen. Laufende Starts bleiben von der Bereinigung ausgenommen.
    public func releaseUnstartedCaptures(runningRoot: URL, activeId: UUID?) throws {
        for url in try fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)
        where url.lastPathComponent.hasPrefix(".capture-") && url.pathExtension == "json" {
            let name = url.deletingPathExtension().lastPathComponent.dropFirst(".capture-".count)
            guard let id = UUID(uuidString: String(name)), id != activeId else { continue }
            let dir = runningRoot.appendingPathComponent(id.uuidString)
            if fm.fileExists(atPath: dir.path) {
                let files = try fm.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)
                if files.contains(where: { $0.pathExtension == "caf" }) { continue }
            }
            try releaseCapture(id)
        }
    }

    private func reservationURL(_ id: UUID) -> URL { root.appendingPathComponent(".capture-\(id.uuidString).json") }
    private func captureReservation(_ id: UUID) throws -> RecordingStorageBudget? {
        let url = reservationURL(id)
        guard fm.fileExists(atPath: url.path) else { return nil }
        return try JSONDecoder().decode(RecordingStorageBudget.self, from: Data(contentsOf: url))
    }
    private func reservedBytes(excluding id: UUID?) throws -> Int64 {
        // Verzeichniseinträge und angehängte URLs können dieselbe Datei mit
        // unterschiedlichen Basis-URLs/Pfaden darstellen (z. B. /var und /private/var).
        // Innerhalb dieses einen Archivordners identifiziert der Dateiname die Reservierung.
        let excluded = id.map { reservationURL($0).lastPathComponent }
        return try fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)
            .filter { $0.lastPathComponent.hasPrefix(".capture-") && $0.lastPathComponent != excluded }
            .reduce(Int64(0)) { total, url in
                let bytes = try JSONDecoder().decode(RecordingStorageBudget.self, from: Data(contentsOf: url)).originalBytes
                guard bytes > 0, bytes <= quota, total <= quota - bytes else { throw VoiceError.full }
                return total + bytes
            }
    }
    private func originalBytes() throws -> Int64 {
        var used: Int64 = 0
        if let walk = fm.enumerator(at: root, includingPropertiesForKeys: nil) {
            for case let file as URL in walk where file.lastPathComponent.hasPrefix("original.") {
                let bytes = try DurableFiles.byteCount(of: file) ?? 0
                guard bytes >= 0, bytes <= quota, used <= quota - bytes else { throw VoiceError.full }
                used += bytes
            }
        }
        return used
    }

    /// Ist das Dokument vollständig im Archiv (Original vorhanden, Größe und Prüfsumme wie
    /// im Dokument)? Sichert den Commit erneut. Erst danach darf eine Quelle gelöscht werden.
    public func verifyCommitted(_ id: UUID, digest expected: String) throws -> Bool {
        guard let doc = try? load(id), doc.digest == expected, let original = try? originalURL(id),
              (try DurableFiles.byteCount(of: original)) == doc.bytes,
              try Self.sha256(of: original) == expected else { return false }
        try commitSync(original)
        try commitSync(folder(id).appendingPathComponent("meeting.json"))
        try commitSync(folder(id))
        try commitSync(root)
        return true
    }

    public func appendChunk(_ id: UUID, offset: Double, nextOffset: Double, segments: [MeetingSegment], event: ProcessingEvent? = nil) throws {
        try Task.checkCancellation()
        var doc = try load(id)
        guard offset == doc.nextOffset else { throw VoiceError.conflict }
        guard offset.isFinite, nextOffset.isFinite, nextOffset > offset, nextOffset <= doc.duration,
              segments.count <= 1000, segments.allSatisfy({ $0.start.isFinite && $0.end.isFinite && $0.start >= offset && $0.end >= $0.start && $0.end <= nextOffset && $0.text.count <= 16384 }) else { throw VoiceError.invalid }
        for segment in segments {
            doc.segments.append(MeetingSegment(
                index: doc.segments.count, start: segment.start, end: segment.end,
                text: segment.text, speaker: segment.speaker, language: segment.language
            ))
        }
        doc.nextOffset = nextOffset
        if let event { doc.processingEvents = (doc.processingEvents ?? []) + [event] }
        try save(doc)
    }
    public func appendMinutes(_ id: UUID, from: Int, through: Int, minutes: MeetingMinutes, event: ProcessingEvent? = nil) throws {
        var doc = try load(id)
        guard doc.nextOffset == doc.duration, from == (doc.summarizedSegments ?? 0), through > from, through <= doc.segments.count else { throw VoiceError.conflict }
        guard doc.segments[from..<through].allSatisfy(doc.aiPermitted) else { throw VoiceError.invalid }
        let validated = try MeetingMinutes.decode(JSONEncoder().encode(minutes))
        try validated.validateEvidence(in: doc.segments[from..<through].map(\.text).joined(separator: "\n"))
        doc.summaryParts = (doc.summaryParts ?? []) + [validated]
        doc.summarizedSegments = through
        if let event { doc.processingEvents = (doc.processingEvents ?? []) + [event] }
        try save(doc)
    }
    /// Umbenennen (lva#837). Leerer Titel stellt den automatischen wieder her.
    public func rename(_ id: UUID, title: String) throws -> MeetingDocument {
        var doc = try load(id)
        let cleaned = MeetingListing.cleanTitle(title)
        doc.title = cleaned; doc.titleIsUser = cleaned == nil ? nil : true
        try save(doc)
        return doc
    }

    @discardableResult
    public func addNote(_ id: UUID, text: String, at second: Double? = nil) throws -> MeetingNote {
        var doc = try load(id)
        let note = try doc.addNote(text: text, at: second)
        try save(doc)
        return note
    }
    public func updateNote(_ id: UUID, noteId: UUID, text: String) throws {
        var doc = try load(id); try doc.updateNote(noteId, text: text); try save(doc)
    }
    public func deleteNote(_ id: UUID, noteId: UUID) throws {
        var doc = try load(id); try doc.deleteNote(noteId); try save(doc)
    }
    public func setSpeakerName(_ id: UUID, speaker: String, name: String?, userAssigned: Bool = false) throws {
        var doc = try load(id); try doc.setSpeakerName(name, for: speaker, userAssigned: userAssigned); try save(doc)
    }

    /// Besprechung samt Original endgültig löschen: erst unsichtbar machen (ein Rename), dann entfernen.
    public func delete(_ id: UUID) throws {
        let source = folder(id)
        guard fm.fileExists(atPath: source.path) else { throw VoiceError.missing }
        let trash = root.appendingPathComponent(".delete-" + UUID().uuidString)
        try AssistantContentWatch.shared.around { try fm.moveItem(at: source, to: trash) }
        // Ab dem Rename ist die Besprechung gelöscht; ein Fehler beim Verzeichnis-Sync ist kein Löschfehler.
        try? syncDirectory(root)
        // Scheitert das Entfernen, räumt der nächste Start den unsichtbaren Rest auf.
        try? fm.removeItem(at: trash)
    }

    /// Einzelne Freigabe atomar ändern, damit parallele Änderungen anderer Geltungsbereiche erhalten bleiben.
    public func updateModelConsent(_ id: UUID, scope: ModelConsentScope, record: ModelConsentRecord?) throws {
        guard scope.subjectId == id.uuidString, record.map({ $0.scope == scope }) ?? true else { throw VoiceError.invalid }
        var doc = try load(id)
        var records = (doc.modelConsents ?? []).filter { $0.scope != scope }
        if let record { records.append(record) }
        doc.modelConsents = records
        try save(doc)
    }

    public func saveMinutesCheckpoint(_ id: UUID, checkpoint: MinutesCheckpoint) throws {
        try Task.checkCancellation()
        var doc = try load(id)
        guard doc.nextOffset == doc.duration else { throw VoiceError.conflict }
        if let key = checkpoint.recoveredLocalRouteKey {
            if let previous = doc.localMinutesCheckpoints?[key], previous.binding != checkpoint.binding {
                try doc.retainMinutesCheckpoint(previous)
            }
            doc.localMinutesCheckpoints = doc.localMinutesCheckpoints ?? [:]
            doc.localMinutesCheckpoints?[key] = checkpoint
        }
        if let previous = doc.minutesCheckpoint, previous.binding != checkpoint.binding,
           previous.recoveredLocalRouteKey == nil { try doc.retainMinutesCheckpoint(previous) }
        doc.minutesCheckpoint = checkpoint
        try save(doc)
    }

    /// Ausdrückliche lokale Aktion: auch ohne geladenes Modell den bisherigen externen Weg verlassen.
    /// Liefert nur bei einem verworfenen externen oder nicht lesbaren Teilstand `true`.
    @discardableResult
    public func selectAutomaticLocalMinutes(_ id: UUID) throws -> Bool {
        var doc = try load(id)
        doc.minutesRouteKey = nil
        let discarded = doc.minutesCheckpoint != nil && doc.minutesCheckpoint?.recoveredLocalRouteKey == nil
        if discarded, let checkpoint = doc.minutesCheckpoint {
            try doc.retainMinutesCheckpoint(checkpoint)
            doc.minutesCheckpoint = nil
        }
        try save(doc)
        return discarded
    }

    /// Vor dem ersten Modellaufruf sichern. Bloße automatische Wahl löscht keine Teile.
    public func selectMinutesRoute(_ id: UUID, route: ModelRoute, explicitLocal: Bool = false, automatic: Bool = false) throws {
        var doc = try load(id)
        if automatic {
            guard route.isLocal, doc.minutesRouteKey == nil || explicitLocal,
                  doc.minutesCheckpoint?.requiresRouteDecision != true || explicitLocal else { throw ModelFailure.unavailable }
        } else if explicitLocal {
            guard route.isLocal else { throw ModelFailure.unavailable }
            if let checkpoint = doc.minutesCheckpoint, checkpoint.recoveredLocalRouteKey == nil {
                try doc.retainMinutesCheckpoint(checkpoint)
            }
            // Das Kompatibilitätsfeld muss zur ausdrücklichen Wahl passen. Die
            // anderen lokalen Wege sind bereits beim Laden verlustfrei übernommen.
            doc.minutesCheckpoint = doc.minutesCheckpoint(for: route)
        } else {
            if let checkpoint = doc.minutesCheckpoint, !checkpoint.parts.isEmpty,
               checkpoint.recoveredRoute != route { throw ModelFailure.unavailable }
            guard try !doc.minutesCandidates(choices: [.init(route: route, label: "", contextTokens: 0)]).isEmpty else {
                throw ModelFailure.unavailable
            }
        }
        doc.minutesRouteKey = automatic ? nil : route.key
        try save(doc)
    }

    /// Neuer Endlauf; Altbestände und das bisherige Protokollschema bleiben lesbar.
    public func savePipelineMinutes(_ id: UUID, result: MinutesResult, event: ProcessingEvent, fallbackReason: String? = nil) throws {
        var doc = try load(id)
        guard doc.nextOffset == doc.duration else { throw VoiceError.conflict }
        guard doc.consent != nil else { throw VoiceError.invalid }
        let source = LiveRefinement.preferredSegments(doc.minutesSegments().filter { s in
            s.isFinal && (doc.consent?.allows(.aiAnalysis, from: s.start, to: s.end) ?? false)
        })
        let byID = Dictionary(source.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        guard result.items.allSatisfy({ item in
            item.isSupported(by: byID) && item.evidence.allSatisfy { e in
                guard let segment = byID[e.segmentId] else { return false }
                return e.start == segment.start && e.end == segment.end
            }
        }) else { throw VoiceError.invalid }
        var minutes = MeetingMinutes(summary: "", scope: "", decisions: [], tasks: [], next_steps: [], follow_ups: [], open_questions: [])
        var evidence: [String: [LiveEvidence]] = [:]
        var quotes: [String: String] = [:]
        var summaries: [String] = []
        for item in result.items {
            let key: String
            switch item.kind {
            case .summary:
                key = "summary.\(summaries.count)"; summaries.append(item.text)
            case .decision:
                key = "decisions.\(minutes.decisions.count)"
                minutes.decisions.append(.init(text: item.text, context: ""))
            case .task:
                key = "tasks.\(minutes.tasks.count)"
                minutes.tasks.append(.init(text: item.text, assignee: item.assignee, due: item.due))
            case .next_steps:
                key = "next_steps.\(minutes.next_steps.count)"
                minutes.next_steps.append(.init(text: item.text, owner: item.assignee))
            case .follow_ups:
                key = "follow_ups.\(minutes.follow_ups.count)"
                minutes.follow_ups.append(.init(text: item.text, reason: item.quote ?? ""))
            case .open:
                key = "open_questions.\(minutes.open_questions.count)"
                minutes.open_questions.append(.init(text: item.text))
            }
            evidence[key] = item.evidence
            quotes[key] = item.quote
        }
        minutes.generatedWithoutAI = result.generatedWithoutAI ?? false
        minutes.skippedSections = result.skippedSections
        minutes.fallbackReason = minutes.generatedWithoutAI ? fallbackReason : nil
        if minutes.generatedWithoutAI {
            minutes.sectionOutline = source.sorted { $0.start == $1.start ? $0.id < $1.id : $0.start < $1.start }.map { LiveEvidence(transcriptVersion: 1, segmentId: $0.id, start: $0.start, end: $0.end) }
        }
        minutes.summary = summaries.joined(separator: "\n")
        minutes.evidence = evidence
        minutes.quotes = quotes
        doc.minutes = minutes; doc.summaryParts = [minutes]; doc.summarizedSegments = doc.segments.count
        doc.minutesCheckpoint = nil
        doc.localMinutesCheckpoints = nil
        doc.previousMinutesCheckpoints = nil
        doc.processingEvents = (doc.processingEvents ?? []) + [event]
        try save(doc)
    }
    static func sha256(of url: URL) throws -> String {
        let reader = try FileHandle(forReadingFrom: url)
        defer { try? reader.close() }
        var hash = SHA256()
        while let part = try reader.read(upToCount: 1024 * 1024), !part.isEmpty { hash.update(data: part) }
        return hash.finalize().map { String(format: "%02x", $0) }.joined()
    }

    /// Abschnitte ohne KI-Einwilligung überspringen: sie bleiben im Transkript, gehen
    /// aber in keine Auswertung ein. Nur für Abschnitte, die wirklich nicht freigegeben sind.
    public func skipMinutes(_ id: UUID, from: Int, through: Int, event: ProcessingEvent? = nil) throws {
        var doc = try load(id)
        guard doc.nextOffset == doc.duration, from == (doc.summarizedSegments ?? 0), through > from, through <= doc.segments.count else { throw VoiceError.conflict }
        guard doc.segments[from..<through].allSatisfy({ !doc.aiPermitted($0) }) else { throw VoiceError.invalid }
        doc.summarizedSegments = through
        if let event { doc.processingEvents = (doc.processingEvents ?? []) + [event] }
        try save(doc)
    }
    public func recordTiming(_ id: UUID, phase: String, milliseconds: Double) throws {
        guard ["import", "audio", "stt", "minutes"].contains(phase), milliseconds.isFinite, milliseconds >= 0 else { throw VoiceError.invalid }
        var doc = try load(id)
        var timings = doc.timings ?? [:]; timings[phase, default: 0] += milliseconds; doc.timings = timings
        try save(doc)
    }
    public func finishMinutes(_ id: UUID) throws {
        var doc = try load(id)
        guard doc.nextOffset == doc.duration, (doc.summarizedSegments ?? 0) == doc.segments.count else { throw VoiceError.conflict }
        let parts = doc.summaryParts ?? []
        func unique<T: Encodable>(_ values: [T]) throws -> [T] {
            var seen = Set<Data>()
            let encoder = JSONEncoder(); encoder.outputFormatting = .sortedKeys
            return try values.filter { seen.insert(try encoder.encode($0)).inserted }
        }
        doc.minutes = MeetingMinutes(summary: parts.map(\.summary).joined(separator: "\n\n"), scope: parts.map(\.scope).joined(separator: "\n"),
            decisions: try unique(parts.flatMap(\.decisions)), tasks: try unique(parts.flatMap(\.tasks)), next_steps: try unique(parts.flatMap(\.next_steps)),
            follow_ups: try unique(parts.flatMap(\.follow_ups)), open_questions: try unique(parts.flatMap(\.open_questions)))
        try save(doc)
    }
    public func saveMinutes(_ id: UUID, minutes: MeetingMinutes) throws {
        var doc = try load(id)
        guard doc.nextOffset == doc.duration else { throw VoiceError.conflict }
        // Gesamtprotokoll nur, wenn jeder Abschnitt für die KI-Auswertung freigegeben ist.
        guard doc.segments.allSatisfy(doc.aiPermitted) else { throw VoiceError.invalid }
        doc.minutes = try MeetingMinutes.decode(JSONEncoder().encode(minutes))
        try save(doc)
    }
    private func folder(_ id: UUID) -> URL { root.appendingPathComponent(id.uuidString) }
    /// Jede Änderung einer Besprechung (Segmente, Protokoll, Stand der KI-Auswertung) läuft hier durch. Assistent (Klasse B): Die
    /// Meldung kommt VOR dem Schreiben; was der Assistent aus einer Besprechung ausgeben darf (`aiPermitted`, Protokoll), ändert sich hier.
    private func save(_ doc: MeetingDocument) throws {
        try AssistantContentWatch.shared.around {
            try write(try JSONEncoder().encode(doc), at: folder(doc.id).appendingPathComponent("meeting.json"),
                      unlimited: doc.consent?.captureDurationLimit == nil && doc.consent?.canRecord == true)
        }
    }
    private func write(_ data: Data, at url: URL, unlimited: Bool = false) throws {
        guard unlimited || data.count <= 32 * 1024 * 1024 else { throw VoiceError.full }
        try data.write(to: url, options: .atomic)
        try syncFile(url); try syncDirectory(url.deletingLastPathComponent())
    }
    /// Nur für den Archiv-Commit vor dem Löschen einer Quelle: F_FULLFSYNC (bis auf den
    /// Datenträger). Rückfall auf fsync nur, wenn das Dateisystem es nicht unterstützt
    /// (ENOTSUP, EINVAL, ENOTTY) – dann gilt die schwächere Garantie. Andere Fehler werden
    /// weitergegeben. Die übrigen Archiv-Schreibvorgänge bleiben bei fsync.
    private func commitSync(_ url: URL) throws {
        let fd = Darwin.open(url.path, O_RDONLY)
        guard fd >= 0 else { throw VoiceError.persistence }
        defer { Darwin.close(fd) }
        if fcntl(fd, F_FULLFSYNC) == 0 { return }
        guard [ENOTSUP, EINVAL, ENOTTY].contains(errno), fsync(fd) == 0 else { throw VoiceError.persistence }
    }
    private func syncFile(_ url: URL) throws {
        let handle = try FileHandle(forWritingTo: url); defer { try? handle.close() }; try handle.synchronize()
    }
    private func syncDirectory(_ url: URL) throws {
        let fd = Darwin.open(url.path, O_RDONLY)
        guard fd >= 0 else { throw VoiceError.persistence }
        defer { Darwin.close(fd) }
        guard fsync(fd) == 0 else { throw VoiceError.persistence }
    }
}

public enum MeetingExport {
    public struct Share: Sendable { public let name: String; public let seconds: Double; public let percent: Double }
    public static func speakerShares(_ segments: [MeetingSegment]) -> [Share] {
        guard segments.contains(where: { !($0.speaker?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ?? true) }) else { return [] }
        let groups = Dictionary(grouping: segments.filter { $0.start.isFinite && $0.end.isFinite && $0.start >= 0 && $0.end > $0.start }) { segment in
            let name = segment.speaker?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return name.isEmpty ? "Nicht zugeordnet" : name
        }
        let times = groups.mapValues { items -> Double in
            var end = 0.0, seconds = 0.0
            for item in items.sorted(by: { $0.start < $1.start }) {
                seconds += max(0, item.end - max(item.start, end)); end = max(end, item.end)
            }
            return seconds
        }
        let total = times.values.reduce(0, +)
        guard total > 0 else { return [] }
        return times.keys.sorted().map { Share(name: $0, seconds: times[$0]!, percent: times[$0]! / total * 100) }
    }
    public static func srt(_ segments: [MeetingSegment]) -> String {
        func stamp(_ seconds: Double) -> String {
            let ms = Int((max(0, min(seconds.isFinite ? seconds : 0, 86400)) * 1000).rounded())
            return String(format: "%02d:%02d:%02d,%03d", ms / 3600000, ms / 60000 % 60, ms / 1000 % 60, ms % 1000)
        }
        return segments.enumerated().map { index, item in "\(index + 1)\n\(stamp(item.start)) --> \(stamp(item.end))\n\(item.text)\n" }.joined(separator: "\n")
    }
    public static func text(_ doc: MeetingDocument) -> String {
        var lines = [doc.originalName, "", "Transkript", ""]
        lines += doc.segments.map { item in
            let speaker = item.speaker.map { "[" + (doc.verifiedSpeakerName(for: $0) ?? $0) + "] " } ?? ""
            return speaker + item.text.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if !doc.notes.isEmpty {
            lines += ["", "Meine Notizen"]
            let formatter = ISO8601DateFormatter()
            lines += doc.notes.map { note in
                let position = note.second.map { String(format: " · %.1f s", $0) } ?? ""
                return formatter.string(from: note.createdAt) + position + " · " + note.text
            }
        }
        if let report = doc.minutes {
            if report.generatedWithoutAI { lines += ["", "Ohne KI erstellt", report.fallbackReason ?? ""] }
            lines += (report.skippedSections ?? []).map(\.message)
            if report.generatedWithoutAI {
                for entry in report.sectionOutline ?? [] {
                    if let segment = doc.minutesSegments().first(where: { $0.id == entry.segmentId }) {
                        lines += ["\(MinutesSection.timestamp(entry.start))–\(MinutesSection.timestamp(entry.end))", segment.text]
                    }
                }
            }
            lines += ["", "Zusammenfassung", report.summary, "", "Kontext", report.scope, "", "Entscheidungen"]
            lines += report.decisions.map { "• " + $0.text + " — " + $0.context }
            lines += ["", "Aufgaben"]
            lines += report.tasks.map { "• " + $0.text + " | Zuständig: " + ($0.assignee ?? "offen") + " | Termin: " + ($0.due ?? "offen") }
            lines += ["", "Nächste Schritte"]
            lines += report.next_steps.map { "• " + $0.text + " | " + ($0.owner ?? "offen") }
            lines += ["", "Handlungsempfehlungen"]
            lines += report.follow_ups.map { "• " + $0.text + " — " + $0.reason }
            lines += ["", "Offene Fragen"]
            lines += report.open_questions.map { "• " + $0.text }
        }
        let shares = speakerShares(doc.segments)
        lines += ["", "Redeanteile"]
        lines += shares.isEmpty ? ["Keine belegte Sprecherzuordnung vorhanden."] : shares.map { String(format: "%@: %.1f s (%.1f %%)", $0.name, $0.seconds, $0.percent) }
        return lines.joined(separator: "\n")
    }
    public static func html(_ text: String) -> String {
        "<pre>" + text.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;").replacingOccurrences(of: ">", with: "&gt;").replacingOccurrences(of: "\"", with: "&quot;") + "</pre>"
    }
}
