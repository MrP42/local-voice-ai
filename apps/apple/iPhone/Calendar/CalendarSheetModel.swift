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

    static func forSheet() -> CalendarSheetModel {
        #if DEBUG
        if let probe = CalendarProbe.store() { return CalendarSheetModel(store: probe) }
        #endif
        return CalendarSheetModel(store: EventKitCalendarStore())
    }

    /// Liest nur. Ohne vollen Zugriff bleibt die Liste leer; nach einem Widerruf verschwindet, was vorher dastand.
    func reload() {
        device = agenda.snapshot(range)
    }

    /// Vorschläge für die Aufnahme-Kapsel: höchstens ein Leseversuch je Tipp auf den Kalender-Knopf (die Aktion ist
    /// danach verbraucht). Ohne Aktion, etwa nach „Termin planen“ im Plus-Menü, geschieht nichts.
    func loadSuggestions(_ load: CalendarSuggestionLoad?, drafts: [CalendarEvent]) {
        guard let load else { return }
        agenda.loadSuggestions(into: load.cache, action: load.action, drafts: drafts)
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
