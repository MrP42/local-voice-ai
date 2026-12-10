import Foundation

/// Auswahl im Blatt „Aus dem Termin aufnehmen“ (lva#1138, E7): je Feld getrennt, ob es in die Besprechung übernommen
/// wird und ob es zusätzlich an das Sprachmodell gehen darf. Alles beginnt aus. Ans Modell geht nie mehr als übernommen.
public struct CalendarTakeoverChoice: Equatable, Sendable {
    public enum Field: String, CaseIterable, Sendable, Identifiable {
        case title, time, location, participants, agenda

        public var id: String { rawValue }
        public var label: String {
            switch self {
            case .title: return "Titel"
            case .time: return "Zeit"
            case .location: return "Ort"
            case .participants: return "Teilnehmende"
            case .agenda: return "Agenda"
            }
        }
    }

    /// Felder, die der Termin überhaupt hat; nur sie stehen zur Wahl.
    public let offered: [Field]
    public private(set) var conversation: Set<Field> = []
    public private(set) var model: Set<Field> = []

    /// Ein Entwurf ohne Beginn (`hasSchedule == false`) hat keine Zeit zu übernehmen.
    public init(event: CalendarEvent) {
        func filled(_ text: String?) -> Bool { !(text ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        offered = Field.allCases.filter { field in
            switch field {
            case .title: return filled(event.title)
            case .time: return event.hasSchedule
            case .location: return filled(event.location)
            case .participants: return !event.participantNames.isEmpty
            case .agenda: return filled(event.agenda)
            }
        }
    }

    /// Für die laufende Besprechung: die vorhandenen Angaben und was gerade gilt. Ans Modell auch hier nie mehr als übernommen.
    public init(available: CalendarFieldPermissions, permissions: CalendarSharingPermissions) {
        offered = Field.allCases.filter { Self.has($0, in: available) }
        conversation = Set(offered.filter { Self.has($0, in: permissions.conversation) })
        model = conversation.intersection(offered.filter { Self.has($0, in: permissions.model) })
    }

    private static func has(_ field: Field, in fields: CalendarFieldPermissions) -> Bool {
        switch field {
        case .title: return fields.title
        case .time: return fields.time
        case .location: return fields.location
        case .participants: return fields.participants
        case .agenda: return fields.agenda
        }
    }

    public func takesOver(_ field: Field) -> Bool { conversation.contains(field) }
    public func sharesWithModel(_ field: Field) -> Bool { model.contains(field) }
    /// Der Modell-Schalter ist nur bedienbar, wenn das Feld übernommen wird.
    public func canShareWithModel(_ field: Field) -> Bool { conversation.contains(field) }

    /// Übernahme ausschalten nimmt auch die Weitergabe ans Modell zurück.
    public mutating func setTakeover(_ field: Field, _ on: Bool) {
        guard offered.contains(field) else { return }
        if on { conversation.insert(field) } else { conversation.remove(field); model.remove(field) }
    }

    /// „Alle übernehmen“: ein ausdrücklicher Tipp für alle angebotenen Felder. Das Sprachmodell bleibt davon unberührt.
    public mutating func takeOverAll() { conversation = Set(offered) }
    public var takesOverAll: Bool { conversation.count == offered.count }

    public mutating func setModel(_ field: Field, _ on: Bool) {
        guard offered.contains(field) else { return }
        if on, conversation.contains(field) { model.insert(field) } else { model.remove(field) }
    }

    public var permissions: CalendarSharingPermissions {
        CalendarSharingPermissions(conversation: Self.fields(conversation), model: Self.fields(model.intersection(conversation)))
    }

    private static func fields(_ set: Set<Field>) -> CalendarFieldPermissions {
        CalendarFieldPermissions(title: set.contains(.title), time: set.contains(.time), location: set.contains(.location),
                                 participants: set.contains(.participants), agenda: set.contains(.agenda))
    }
}

extension MeetingPlanDraft {
    /// Termin für die Übernahme in eine Aufnahme. Ein Entwurf ohne Beginn bekommt Platzhalter für Beginn und Ende und
    /// `hasSchedule: false`: Seine Zeit steht dann nirgends zur Wahl und geht weder ins Gespräch noch an das Sprachmodell.
    public func takeoverEvent(now: Date = Date()) -> CalendarEvent? {
        if let event = calendarEvent { return event }
        let value = cleaned
        guard value.canSave else { return nil }
        return CalendarEvent(id: "draft:" + value.id.uuidString, title: value.title, start: now,
                             end: now.addingTimeInterval(TimeInterval(value.durationMinutes * 60)),
                             location: value.place.isEmpty ? nil : value.place,
                             participantNames: value.people.map(\.name), agenda: value.agendaText, hasSchedule: false)
    }
}
