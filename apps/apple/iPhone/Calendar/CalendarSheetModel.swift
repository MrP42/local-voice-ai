import Foundation
import SwiftUI

/// Zustand des Blatts „Termine“ (lva#1138). Das Blatt besitzt dieses Modell; es entsteht erst mit dem Blatt, nie beim
/// App-Start. Gerätetermine stehen nur hier im Speicher: Sie werden nicht gesichert, nicht protokolliert und nicht abgeglichen.
@MainActor
final class CalendarSheetModel: ObservableObject {
    @Published var range = CalendarListRange.upcoming { didSet { if range != oldValue { reload() } } }
    @Published private(set) var device: CalendarAgendaSnapshot
    @Published private(set) var asking = false
    /// Das System hat die Anfrage mit einem Fehler beantwortet (keine Ablehnung).
    @Published private(set) var requestFailed = false
    private let agenda: CalendarAgenda

    init(store: any CalendarEventStore) {
        agenda = CalendarAgenda(store: store)
        device = CalendarAgendaSnapshot(access: agenda.access)
    }

    static func forSheet() -> CalendarSheetModel { CalendarSheetModel(store: store()) }

    /// Leser für den einen Leseversuch im Tipp auf den Kalender-Knopf (Vorschlag über der Aufnahme-Kapsel). Anlegen liest
    /// nicht und fragt nicht; ohne vollen Zugriff liefert er nur die eigenen Entwürfe.
    static func suggestionReader() -> CalendarReader { CalendarReader(store: store()) }

    private static func store() -> any CalendarEventStore {
        #if DEBUG
        if let probe = CalendarProbe.store() { return probe }
        #endif
        return EventKitCalendarStore()
    }

    /// Liest nur. Ohne vollen Zugriff bleibt die Liste leer; nach einem Widerruf verschwindet, was vorher dastand.
    func reload() {
        device = agenda.snapshot(range)
    }

    /// Der einzige Weg zur Systemabfrage: der Tipp auf „Kalender erlauben“.
    func allowFromUserAction() async {
        guard !asking else { return }
        asking = true
        requestFailed = false
        let answered = await agenda.requestAccessFromUserAction()
        asking = false
        requestFailed = !answered
        reload()
    }
}
