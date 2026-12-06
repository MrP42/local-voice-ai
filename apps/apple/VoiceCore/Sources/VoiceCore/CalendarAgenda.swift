import Foundation

/// Abschnitt im Blatt „Termine“. Ein laufender Termin steht unter „Anstehend“, bis er zu Ende ist.
public enum CalendarListRange: String, CaseIterable, Sendable, Identifiable {
    case upcoming, past

    public var id: String { rawValue }
    public var title: String { self == .upcoming ? "Anstehend" : "Vergangen" }

    /// Lesefenster: von jetzt bis 30 Tage nach heute bzw. die 30 Tage vor heute bis jetzt.
    public func interval(relativeTo now: Date = Date(), calendar: Calendar = .current) -> DateInterval? {
        switch self {
        case .upcoming:
            guard let window = CalendarTimeWindow.upcoming.interval(relativeTo: now, calendar: calendar), window.end > now else { return nil }
            return DateInterval(start: now, end: window.end)
        case .past:
            guard let window = CalendarTimeWindow.past.interval(relativeTo: now, calendar: calendar), window.start < now else { return nil }
            return DateInterval(start: window.start, end: now)
        }
    }

    public func contains(_ event: CalendarEvent, now: Date) -> Bool {
        self == .upcoming ? event.end > now : event.end <= now
    }

    /// Anstehend aufsteigend (das Nächste oben), Vergangen absteigend (das Jüngste oben).
    public func ordered(_ events: [CalendarEvent], now: Date) -> [CalendarEvent] {
        let own = events.filter { contains($0, now: now) }.sorted {
            if $0.start != $1.start { return $0.start < $1.start }
            return $0.id < $1.id
        }
        return self == .upcoming ? own : own.reversed()
    }
}

/// Was das Blatt „Termine“ vom Gerätekalender zeigt. Nur Anzeige: nicht sichern, nicht protokollieren, nicht abgleichen.
public struct CalendarAgendaSnapshot: Equatable, Sendable {
    public var access: CalendarAccessState
    public var events: [CalendarEvent]
    /// Der Kalender ließ sich trotz Freigabe nicht lesen.
    public var readFailed: Bool

    public init(access: CalendarAccessState, events: [CalendarEvent] = [], readFailed: Bool = false) {
        self.access = access
        self.events = events
        self.readFailed = readFailed
    }
}

/// Lesender Blick auf den Gerätekalender für das Blatt „Termine“ (lva#1138). Laden fragt nie nach Zugriff; die
/// Anfrage hat einen einzigen Eingang, den der Knopf „Kalender erlauben“ ruft. Es gibt keinen Zwischenspeicher:
/// Nach einem Widerruf liefert der nächste Blick eine leere Liste.
@MainActor
public final class CalendarAgenda {
    private let reader: CalendarReader

    /// Anlegen ist folgenlos: keine Abfrage, kein Lesen.
    public init(store: any CalendarEventStore) { reader = CalendarReader(store: store) }

    public var access: CalendarAccessState { reader.access }
    public var isRequestingAccess: Bool { reader.isRequestingAccess }

    public func snapshot(_ range: CalendarListRange, now: Date = Date(), calendar: Calendar = .current) -> CalendarAgendaSnapshot {
        guard reader.access.canReadEvents, let window = range.interval(relativeTo: now, calendar: calendar) else {
            return CalendarAgendaSnapshot(access: reader.access)
        }
        do {
            let events = try reader.events(in: window)
            // Wurde der Zugriff während des Lesens entzogen, bleibt nichts stehen.
            let access = reader.access
            return CalendarAgendaSnapshot(access: access, events: access.canReadEvents ? range.ordered(events, now: now) : [])
        } catch {
            return CalendarAgendaSnapshot(access: reader.access, readFailed: true)
        }
    }

    /// Nur aus dem Handler eines ausdrücklichen Tipps rufen, nie beim Öffnen, Erscheinen oder Zurückkehren.
    /// Liefert `false`, wenn das System die Anfrage mit einem Fehler beantwortet; eine Ablehnung ist kein Fehler.
    /// Füllt den flüchtigen Vorschlagsstand der Aufnahme-Kapsel. Die Aktion stammt aus dem Tipp auf den Kalender-Knopf
    /// und gilt für genau einen Leseversuch; ohne Lesezugriff bleiben nur die eigenen Entwürfe. Gefragt wird hier nie.
    public func loadSuggestions(into cache: CalendarCurrentSuggestions, action: CalendarSuggestionLoadAction,
                                drafts: [CalendarEvent], now: Date = Date()) {
        let window = DateInterval(start: now.addingTimeInterval(-15 * 60), end: now.addingTimeInterval(30 * 60))
        try? cache.loadFromUserAction(action: action, reader: reader, in: window, drafts: drafts, now: now)
    }

    public func requestAccessFromUserAction() async -> Bool {
        do {
            try await reader.requestAccessFromUserAction()
            return true
        } catch {
            return false
        }
    }
}
