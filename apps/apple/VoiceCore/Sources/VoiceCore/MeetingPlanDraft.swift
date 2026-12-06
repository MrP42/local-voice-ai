import Foundation

/// Eigener Planungsentwurf für „Termine“ (lva#1138). Er bleibt auf dem iPhone: keine Einladung, kein Abgleich,
/// kein Kalendereintrag. Gerätetermine werden nie zu Entwürfen; ein Entwurf entsteht nur aus eigener Eingabe.
public struct MeetingPlanDraft: Codable, Equatable, Sendable, Identifiable {
    public struct Person: Codable, Equatable, Sendable, Identifiable {
        public var id: UUID
        public var name: String
        public var role: String

        public init(id: UUID = UUID(), name: String = "", role: String = "") {
            self.id = id
            self.name = name
            self.role = role
        }
    }

    public struct Point: Codable, Equatable, Sendable, Identifiable {
        public var id: UUID
        public var title: String
        public var minutes: Int

        public init(id: UUID = UUID(), title: String = "", minutes: Int = MeetingPlanDraft.defaultPointMinutes) {
            self.id = id
            self.title = title
            self.minutes = minutes
        }
    }

    public static let durationRange = 5...480
    public static let durationStep = 5
    public static let defaultDuration = 45
    public static let pointRange = 5...240
    public static let defaultPointMinutes = 10
    public static let maxTitle = 200
    public static let maxPeople = 50
    public static let maxPoints = 30

    public var id: UUID
    public var title: String
    /// Ohne Beginn ist der Entwurf noch nicht terminiert und steht unter „Anstehend“.
    public var start: Date?
    public var durationMinutes: Int
    public var place: String
    public var people: [Person]
    public var agenda: [Point]
    public var updatedAt: Date

    public init(id: UUID = UUID(), title: String = "", start: Date? = nil, durationMinutes: Int = MeetingPlanDraft.defaultDuration,
                place: String = "", people: [Person] = [], agenda: [Point] = [], updatedAt: Date = Date()) {
        self.id = id
        self.title = title
        self.start = start
        self.durationMinutes = durationMinutes
        self.place = place
        self.people = people
        self.agenda = agenda
        self.updatedAt = updatedAt
    }

    public var end: Date? { start.map { $0.addingTimeInterval(TimeInterval(durationMinutes * 60)) } }

    /// Gesichert wird nur mit Titel; alles andere darf fehlen.
    public var canSave: Bool { !cleaned.title.isEmpty }

    /// Fassung zum Sichern: Ränder weg, leere Zeilen weg, Zahlen in ihren Grenzen.
    public var cleaned: MeetingPlanDraft {
        var value = self
        value.title = String(Self.trim(title).prefix(Self.maxTitle))
        value.place = String(Self.trim(place).prefix(Self.maxTitle))
        value.durationMinutes = Self.clamp(durationMinutes, to: Self.durationRange)
        value.people = people.compactMap { person in
            let name = String(Self.trim(person.name).prefix(Self.maxTitle))
            guard !name.isEmpty else { return nil }
            return Person(id: person.id, name: name, role: String(Self.trim(person.role).prefix(Self.maxTitle)))
        }
        value.agenda = agenda.compactMap { point in
            let text = String(Self.trim(point.title).prefix(Self.maxTitle))
            guard !text.isEmpty else { return nil }
            return Point(id: point.id, title: text, minutes: Self.clamp(point.minutes, to: Self.pointRange))
        }
        value.people = Array(value.people.prefix(Self.maxPeople))
        value.agenda = Array(value.agenda.prefix(Self.maxPoints))
        return value
    }

    /// Summe der Agenda in Minuten; länger als der Termin ist erlaubt, die Oberfläche weist nur darauf hin.
    public var agendaMinutes: Int { cleaned.agenda.reduce(0) { $0 + $1.minutes } }

    /// Agenda als nummerierte Zeilen, wie sie ein eigener Entwurf ausdrücklich mitgibt.
    public var agendaText: String? {
        let lines = cleaned.agenda.enumerated().map { "\($0.offset + 1). \($0.element.title) (\($0.element.minutes) min)" }
        return lines.isEmpty ? nil : lines.joined(separator: "\n")
    }

    /// Anzeige- und Übernahmewert für einen terminierten Entwurf. Auch hier gilt: Felder gehen nur über
    /// `conversationFields`/`modelFields` in ein Gespräch oder an ein Modell.
    public var calendarEvent: CalendarEvent? {
        let value = cleaned
        guard let start = value.start, let end = value.end else { return nil }
        return CalendarEvent(id: "draft:" + value.id.uuidString, title: value.title, start: start, end: end,
                             location: value.place.isEmpty ? nil : value.place,
                             participantNames: value.people.map(\.name), agenda: value.agendaText)
    }

    private static func trim(_ text: String) -> String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
    private static func clamp(_ value: Int, to range: ClosedRange<Int>) -> Int { min(range.upperBound, max(range.lowerBound, value)) }
}

/// Die Entwurfsdatei: eine Liste mit Fassung. Unbekannte neuere Fassungen werden nicht gelesen und nie überschrieben.
public struct MeetingPlanDrafts: Codable, Equatable, Sendable {
    public static let currentVersion = 1
    public static let maxDrafts = 200

    public enum Failure: Error, Equatable { case newerVersion(Int), full }

    public var version: Int
    public var drafts: [MeetingPlanDraft]

    public init(drafts: [MeetingPlanDraft] = []) {
        version = Self.currentVersion
        self.drafts = drafts
    }

    public static func decode(_ data: Data) throws -> MeetingPlanDrafts {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        let value = try decoder.decode(MeetingPlanDrafts.self, from: data)
        guard value.version <= currentVersion else { throw Failure.newerVersion(value.version) }
        return value
    }

    public func encoded() throws -> Data {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        encoder.outputFormatting = [.sortedKeys]
        return try encoder.encode(self)
    }

    /// Legt an oder ersetzt (gleiche Kennung). Gibt die gesicherte Fassung zurück, `nil` ohne Titel.
    @discardableResult
    public mutating func save(_ draft: MeetingPlanDraft, now: Date = Date()) throws -> MeetingPlanDraft? {
        var value = draft.cleaned
        guard value.canSave else { return nil }
        value.updatedAt = now
        if let index = drafts.firstIndex(where: { $0.id == value.id }) { drafts[index] = value }
        else {
            guard drafts.count < Self.maxDrafts else { throw Failure.full }
            drafts.append(value)
        }
        return value
    }

    public mutating func remove(_ id: UUID) { drafts.removeAll { $0.id == id } }

    /// Entwürfe ohne Beginn zuerst (nach Titel), dann nach Zeit wie die Gerätetermine.
    public func list(_ range: CalendarListRange, now: Date = Date()) -> [MeetingPlanDraft] {
        switch range {
        case .upcoming:
            let open = drafts.filter { $0.start == nil }
                .sorted { ($0.title.lowercased(), $0.id.uuidString) < ($1.title.lowercased(), $1.id.uuidString) }
            let timed = drafts.filter { draft in draft.end.map { $0 > now } ?? false }.sorted(by: Self.earlier)
            return open + timed
        case .past:
            return drafts.filter { draft in draft.end.map { $0 <= now } ?? false }.sorted(by: Self.earlier).reversed()
        }
    }

    private static func earlier(_ lhs: MeetingPlanDraft, _ rhs: MeetingPlanDraft) -> Bool {
        let left = lhs.start ?? .distantPast, right = rhs.start ?? .distantPast
        if left != right { return left < right }
        return lhs.id.uuidString < rhs.id.uuidString
    }
}
