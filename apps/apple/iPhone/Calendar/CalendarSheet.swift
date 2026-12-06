import Combine
import SwiftUI

/// Kalender oben rechts in „Gespräche“ (I3, lva#1138; Patrick 05.12.2026). Öffnet das Blatt „Termine“.
struct CalendarButton: View {
    /// Flüchtiger Stand für den Vorschlag über der Aufnahme-Kapsel.
    let suggestions: CalendarCurrentSuggestions
    let open: () -> Void

    var body: some View {
        // Der Tipp ist der einzige Leseversuch für den Vorschlag: Aktion und Lesen stehen unmittelbar hier, nicht in
        // einem Helfer und nicht im Blatt. Gefragt wird dabei nie; ohne vollen Zugriff zählen nur die eigenen Entwürfe.
        Button("Kalender", systemImage: "calendar") {
            let action = CalendarSuggestionLoadAction()
            let now = Date()
            do {
                try suggestions.loadFromUserAction(action: action, reader: CalendarSheetModel.suggestionReader(),
                                                   in: CalendarAgenda.suggestionWindow(around: now),
                                                   drafts: CalendarDraftStore.shared.upcoming().compactMap(\.calendarEvent), now: now)
            } catch {
                // Ohne Leseergebnis gibt es keinen Vorschlag; das Blatt meldet den Lesefehler beim eigenen Lesen.
            }
            open()
        }
        .labelStyle(CalendarButtonIcon())
        .accessibilityLabel("Termine").accessibilityHint("Zeigt Termine und eigene Entwürfe")
        .accessibilityIdentifier("conversationsCalendar")
    }
}

/// Nur das Symbol, mit der Trefferfläche von 44 pt.
private struct CalendarButtonIcon: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.icon.frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
    }
}

/// Womit das Blatt aufgeht: mit der Liste (Kalender-Knopf) oder gleich mit dem Formular („Termin planen“ im Plus-Menü).
enum CalendarRoute: String, Identifiable {
    case list, plan
    var id: String { rawValue }
}

/// Inhalt des Blatts. Aus dem Plus-Menü steht zuerst das Formular da; nach dem Sichern zeigt dasselbe Blatt die Liste
/// mit dem neuen Entwurf, „Abbrechen“ schließt es.
struct CalendarSheetHost: View {
    let recording: CalendarRecording?
    @State private var planning: Bool
    @Environment(\.dismiss) private var dismiss

    init(route: CalendarRoute, recording: CalendarRecording? = nil) {
        self.recording = recording
        _planning = State(initialValue: route == .plan)
    }

    var body: some View {
        if planning {
            CalendarDraftForm(original: nil) { saved in
                if saved { planning = false } else { dismiss() }
            }
        } else {
            CalendarSheet(recording: recording)
        }
    }
}

/// Texte für Zeiten und Mengen im Blatt „Termine“.
enum CalendarText {
    static func time(start: Date, end: Date, allDay: Bool = false, calendar: Calendar = .current) -> String {
        let day = start.formatted(.dateTime.weekday(.abbreviated).day(.twoDigits).month(.twoDigits))
        if allDay { return day + " · ganztägig" }
        let from = start.formatted(.dateTime.hour().minute())
        let to = end.formatted(.dateTime.hour().minute())
        if start == end { return day + " · " + from }
        if calendar.isDate(start, inSameDayAs: end) { return day + " · " + from + "–" + to }
        let last = end.formatted(.dateTime.weekday(.abbreviated).day(.twoDigits).month(.twoDigits))
        return day + " · " + from + " bis " + last + " · " + to
    }

    static func minutes(_ value: Int) -> String {
        if value < 60 { return "\(value) min" }
        let rest = value % 60
        return rest == 0 ? "\(value / 60) h" : "\(value / 60) h \(rest) min"
    }

    static func facts(_ draft: MeetingPlanDraft) -> String {
        var parts: [String] = []
        if let start = draft.start, let end = draft.end { parts.append(time(start: start, end: end)) } else { parts.append("ohne Zeit") }
        if !draft.place.isEmpty { parts.append(draft.place) }
        if !draft.people.isEmpty { parts.append(draft.people.count == 1 ? "1 Person" : "\(draft.people.count) Personen") }
        if !draft.agenda.isEmpty { parts.append(draft.agenda.count == 1 ? "1 Agendapunkt" : "\(draft.agenda.count) Agendapunkte") }
        return parts.joined(separator: " · ")
    }
}

/// Zeile eines Gerätetermins: nur Anzeige. Sie lässt sich nicht antippen; übernommen wird hier nichts. Bei anstehenden
/// Terminen steht „Aufnehmen“ daneben (`CalendarRecordRow`); erst die Seite dahinter fragt, was übernommen wird.
struct CalendarEventRow: View {
    let event: CalendarEvent

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(event.title.isEmpty ? "Ohne Titel" : event.title).font(.body.weight(.semibold))
            Text(CalendarText.time(start: event.start, end: event.end, allDay: event.isAllDay))
                .font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
            if let place = event.location, !place.isEmpty {
                Text(place).font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("calendarEventRow")
    }
}

/// Zeile eines eigenen Entwurfs; ein Tipp öffnet ihn zum Bearbeiten.
struct CalendarDraftRow: View {
    let draft: MeetingPlanDraft
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            VStack(alignment: .leading, spacing: 3) {
                Text(draft.title).font(.body.weight(.semibold)).foregroundStyle(VoicePalette.text)
                Text(CalendarText.facts(draft)).font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
                if typeSize.isAccessibilitySize { mark }
            }
            Spacer(minLength: 0)
            if !typeSize.isAccessibilitySize { mark }
        }
        .padding(.vertical, 2)
        .contentShape(Rectangle())
    }

    private var mark: some View {
        Text("Entwurf").font(.caption.weight(.medium)).foregroundStyle(VoicePalette.secondaryText)
            .padding(.horizontal, 8).padding(.vertical, 3)
            .background(VoicePalette.border, in: RoundedRectangle(cornerRadius: 6))
    }
}

/// Blatt „Termine“: Gerätekalender (nur lesend, erst nach ausdrücklichem Tipp) und eigene Entwürfe. Ohne Freigabe
/// und ohne Konto bleibt es benutzbar. Was hier steht, verlässt das iPhone nicht. „Aufnehmen“ führt auf die Seite
/// „Aus dem Termin aufnehmen“; nur was dort eingeschaltet wird, geht mit in die Besprechung.
struct CalendarSheet: View {
    /// Fehlt der Auftraggeber, zeigt das Blatt keine Aufnehmen-Knöpfe.
    let recording: CalendarRecording?
    @StateObject private var model = CalendarSheetModel.forSheet()
    @ObservedObject private var drafts = CalendarDraftStore.shared
    /// „Nicht jetzt“ klappt die Karte ein; sie fragt dann nicht bei jedem Öffnen wieder.
    @AppStorage("calendar.cardCollapsed") private var collapsed = false
    @State private var editing: CalendarDraftEdit?
    /// Der Termin, der gerade zur Aufnahme gewählt ist; steht nur hier im Speicher.
    @State private var taking: CalendarTakeoverRequest?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.openURL) private var openURL

    init(recording: CalendarRecording? = nil) { self.recording = recording }

    var body: some View {
        NavigationStack {
            List {
                blockedSection
                rangeSection
                deviceSection
                draftSection
                planSection
            }
            .listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .background(VoicePalette.background)
            .accessibilityIdentifier("calendarSheet")
            .navigationTitle("Termine")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Fertig") { dismiss() }.accessibilityIdentifier("calendarDone")
                }
            }
            .navigationDestination(item: $taking) { request in
                CalendarTakeoverPage(request: request) { permissions in recording?.start(request.event, permissions) }
            }
        }
        .sheet(item: $editing) { edit in
            CalendarDraftForm(original: edit.draft) { _ in editing = nil }
        }
        .task {
            drafts.loadIfNeeded()
            model.reload()
        }
        // Zurück aus den Systemeinstellungen oder Kalender geändert: neu lesen. Hier wird nie nach Zugriff gefragt.
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in refresh(calendarChanged: false) }
        .onReceive(NotificationCenter.default.publisher(for: CalendarChange.notification)) { _ in refresh(calendarChanged: true) }
    }

    /// Liest neu und verwirft eine Auswahl, deren Kopie nicht mehr gilt: Der Kalender hat sich geändert oder der Zugriff
    /// ist entzogen. Eigene Entwürfe sind davon nicht betroffen.
    private func refresh(calendarChanged: Bool) {
        model.reload()
        if calendarChanged { recording?.suggestions.invalidate() }
        guard let selected = taking, selected.source == .device else { return }
        if calendarChanged || model.device.access != .fullAccess { taking = nil }
    }

    // MARK: Aufnehmen

    @ViewBuilder private var blockedSection: some View {
        if recording?.blocked == true {
            Section {
                Text(CalendarTakeoverText.blocked).font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
                    .accessibilityIdentifier("calendarRecordingBlocked")
            }
        }
    }

    /// „Aufnehmen“ gibt es nur bei anstehenden Terminen und nur, wenn „Gespräche“ eine Aufnahme anstoßen kann.
    private func recordButton(id: String, name: String, request: @escaping () -> CalendarTakeoverRequest?) -> CalendarRecordButton? {
        guard let recording, model.range == .upcoming else { return nil }
        return CalendarRecordButton(id: id, name: name, blocked: recording.blocked) {
            if let next = request() { taking = next }
        }
    }

    private func record(_ event: CalendarEvent) -> CalendarRecordButton? {
        recordButton(id: "calendarRecordEvent", name: event.title.isEmpty ? "Ohne Titel" : event.title) {
            CalendarTakeoverRequest(event: event, source: .device, timed: true)
        }
    }

    private func record(_ draft: MeetingPlanDraft) -> CalendarRecordButton? {
        recordButton(id: "calendarRecordDraft", name: draft.title) {
            draft.takeoverEvent().map { CalendarTakeoverRequest(event: $0, source: .draft, timed: draft.start != nil) }
        }
    }

    // MARK: Zeitraum

    private var rangeOptions: some View {
        ForEach(CalendarListRange.allCases) { Text($0.title).tag($0) }
    }

    @ViewBuilder private var rangeSection: some View {
        if typeSize.isAccessibilitySize {
            // Das Segmentband wächst nicht mit der Schrift; bei den größten Stufen steht dafür eine Auswahlzeile.
            Section {
                Picker("Zeitraum", selection: $model.range) { rangeOptions }
                    .pickerStyle(.menu).accessibilityIdentifier("calendarRange")
            }
        } else {
            Section {
                Picker("Zeitraum", selection: $model.range) { rangeOptions }
                    .pickerStyle(.segmented).labelsHidden().accessibilityIdentifier("calendarRange")
                    .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
            }
        }
    }

    // MARK: Gerätekalender

    private var deviceSection: some View {
        Section {
            deviceContent
        } header: {
            Text("Gerätekalender")
        } footer: {
            if model.device.access == .fullAccess {
                Text("Nur gelesen. Ohne deine gesonderte Freigabe geht nichts davon an ein Sprachmodell oder ein anderes Gerät.")
            }
        }
    }

    @ViewBuilder private var deviceContent: some View {
        switch model.device.access {
        case .fullAccess: deviceEvents
        case .notDetermined: askCard
        case .writeOnly: writeOnlyCard
        case .denied: deniedCard
        case .restricted:
            note("Der Kalender ist auf diesem iPhone gesperrt, zum Beispiel durch eine Geräteverwaltung. Eigene Entwürfe funktionieren weiter.", id: "calendarRestricted")
        case .unknown:
            note("Der Zugriff auf den Kalender lässt sich nicht feststellen. Eigene Entwürfe funktionieren weiter.", id: "calendarUnknown")
        }
    }

    private func note(_ text: String, id: String) -> some View {
        Text(text).font(.subheadline).foregroundStyle(VoicePalette.secondaryText).accessibilityIdentifier(id)
    }

    @ViewBuilder private var deviceEvents: some View {
        if model.device.readFailed {
            note("Der Kalender ließ sich nicht lesen.", id: "calendarReadFailed")
            Button("Erneut versuchen", systemImage: "arrow.clockwise") { model.reload() }
                .frame(minHeight: 44).accessibilityIdentifier("calendarRetry")
        } else if model.device.events.isEmpty {
            note(model.range == .upcoming ? "Keine Termine in den nächsten 30 Tagen." : "Keine Termine in den letzten 30 Tagen.", id: "calendarNoEvents")
        } else {
            ForEach(model.device.events) { event in CalendarRecordRow(record: record(event)) { CalendarEventRow(event: event) } }
        }
    }

    private func allowButton(_ title: String) -> some View {
        Button {
            Task { await model.allowFromUserAction() }
        } label: {
            Text(title).frame(maxWidth: .infinity, minHeight: 44).foregroundStyle(VoicePalette.ink)
        }
        .buttonStyle(VoicePrimaryButtonStyle(recording: false))
        .disabled(model.asking)
        .accessibilityIdentifier("calendarAllow")
    }

    @ViewBuilder private var requestFailure: some View {
        if model.requestFailed {
            Text("Die Anfrage ist fehlgeschlagen. Versuche es noch einmal.")
                .font(.subheadline).foregroundStyle(VoicePalette.danger).accessibilityIdentifier("calendarRequestFailed")
        }
    }

    @ViewBuilder private var askCard: some View {
        if collapsed {
            Button("Gerätekalender anzeigen …", systemImage: "calendar.badge.plus") { collapsed = false }
                .frame(minHeight: 44).accessibilityIdentifier("calendarShowCard")
        } else {
            Text("Zeige deine Termine aus dem iPhone-Kalender hier an. Local Voice liest sie nur. Ohne deine gesonderte Freigabe geht nichts davon an ein Sprachmodell oder ein anderes Gerät.")
                .font(.subheadline).accessibilityIdentifier("calendarAskText")
            requestFailure
            allowButton("Kalender erlauben")
            Button("Nicht jetzt") { collapsed = true }
                .frame(maxWidth: .infinity, minHeight: 44).accessibilityIdentifier("calendarNotNow")
        }
    }

    @ViewBuilder private var writeOnlyCard: some View {
        Text("Für Local Voice ist bisher nur das Hinzufügen von Terminen erlaubt. Zum Anzeigen braucht es den vollen Zugriff. Local Voice liest die Termine nur und trägt nichts ein.")
            .font(.subheadline).accessibilityIdentifier("calendarWriteOnly")
        requestFailure
        allowButton("Vollen Zugriff erlauben")
    }

    @ViewBuilder private var deniedCard: some View {
        Text("Der Kalender ist für Local Voice ausgeschaltet. In den Einstellungen kannst du ihn unter „Kalender“ wieder erlauben. Eigene Entwürfe funktionieren auch ohne.")
            .font(.subheadline).accessibilityIdentifier("calendarDenied")
        Button("Einstellungen öffnen", systemImage: "gear") {
            if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
        }
        .frame(minHeight: 44).accessibilityIdentifier("calendarOpenSettings")
    }

    // MARK: Entwürfe

    private var draftSection: some View {
        Section {
            if let problem = drafts.problem {
                Text(problem).font(.subheadline).foregroundStyle(VoicePalette.danger).accessibilityIdentifier("calendarDraftProblem")
            }
            draftRows
        } header: {
            Text("Eigene Entwürfe")
        } footer: {
            Text("Entwürfe bleiben auf diesem iPhone. Es wird keine Einladung verschickt und nichts in den Kalender eingetragen.")
        }
    }

    @ViewBuilder private var draftRows: some View {
        let list = drafts.file.list(model.range)
        if list.isEmpty {
            note(model.range == .upcoming ? "Noch kein Entwurf. Mit „Termin planen“ legst du einen an." : "Keine vergangenen Entwürfe.", id: "calendarNoDrafts")
        } else {
            ForEach(list) { draft in
                CalendarRecordRow(record: record(draft)) {
                    Button { editing = CalendarDraftEdit(draft: draft) } label: { CalendarDraftRow(draft: draft) }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("calendarDraftRow")
                }
            }
        }
    }

    private var planSection: some View {
        Section {
            Button { editing = CalendarDraftEdit(draft: nil) } label: {
                Text("Termin planen").frame(maxWidth: .infinity, minHeight: 44).foregroundStyle(VoicePalette.ink)
            }
            .buttonStyle(VoicePrimaryButtonStyle(recording: false))
            .accessibilityIdentifier("calendarPlan")
            .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
        }
    }
}

/// Entwurf, der gerade im Formular offen ist; `nil` legt einen neuen an.
struct CalendarDraftEdit: Identifiable {
    let id = UUID()
    let draft: MeetingPlanDraft?
}
