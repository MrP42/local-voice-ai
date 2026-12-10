import SwiftUI

// Aufnahme aus einem Termin (I3 Teil B, lva#1138, E7). Vorschau: docs/vorschau/erfassung-bis-wissen, Bildschirm 15.
// Die Auswahl steht nur im Speicher des Blatts „Termine“. Erst der Tipp auf „Weiter zur Einwilligung“ gibt Termin und
// Freigaben weiter; aufgenommen wird danach nur mit der Einwilligung aller Anwesenden.

/// Was „Gespräche“ dem Blatt mitgibt, damit aus einem Termin eine Aufnahme werden kann.
struct CalendarRecording {
    /// Es läuft schon eine Aufnahme oder ein Diktat. Dann bleiben die Knöpfe aus.
    let blocked: Bool
    /// Stand des Vorschlags über der Aufnahme-Kapsel. Das Blatt liest ihn nicht und lädt ihn nicht; ändert sich der
    /// Kalender, macht es ihn nur ungültig.
    let suggestions: CalendarCurrentSuggestions
    let start: (CalendarEvent, CalendarSharingPermissions) -> Void
}

/// Der gewählte Termin. Ein Gerätetermin ist hier eine Kopie; ändert sich der Kalender, verwirft das Blatt sie.
struct CalendarTakeoverRequest: Identifiable, Hashable {
    enum Source { case device, draft }

    let id = UUID()
    let event: CalendarEvent
    let source: Source

    static func == (a: Self, b: Self) -> Bool { a.id == b.id }
    func hash(into hasher: inout Hasher) { hasher.combine(id) }
}

/// „Aufnehmen“ an einem anstehenden Termin oder Entwurf. Öffnet nur die Auswahl; hier wird noch nichts übernommen.
struct CalendarRecordButton: View {
    let id: String
    let name: String
    let blocked: Bool
    let action: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Button(action: action) {
            // Bild und Text eng nebeneinander statt als Label: In der Liste rückt ein Label den Text weit ein (142 pt breit,
            // Titel daneben brachen drei- bis vierzeilig um; Simulatorbilder 06.12.2026). Das Wort bleibt in einer Zeile:
            // neben dem Titel in voller Größe, bei sehr großer Schrift unter dem Titel notfalls etwas kleiner.
            HStack(spacing: 6) {
                Image(systemName: "record.circle")
                Text("Aufnehmen").lineLimit(1).minimumScaleFactor(typeSize.isAccessibilitySize ? 0.7 : 1)
            }
            .font(.subheadline.weight(.semibold))
            .padding(.horizontal, typeSize.isAccessibilitySize ? 0 : 10)
            .frame(minHeight: 44)
            .fixedSize(horizontal: !typeSize.isAccessibilitySize, vertical: false)
            .contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .tint(VoicePalette.text)
        .disabled(blocked)
        .accessibilityLabel("Aufnehmen: " + name)
        .accessibilityHint("Zeigt, was aus dem Termin übernommen werden kann")
        .accessibilityIdentifier(id)
    }
}

/// Zeile mit „Aufnehmen“ daneben; bei sehr großer Schrift steht der Knopf darunter.
struct CalendarRecordRow<Content: View>: View {
    let record: CalendarRecordButton?
    let content: Content
    @Environment(\.dynamicTypeSize) private var typeSize

    init(record: CalendarRecordButton?, @ViewBuilder content: () -> Content) {
        self.record = record
        self.content = content()
    }

    var body: some View {
        if let record {
            Group {
                if typeSize.isAccessibilitySize {
                    VStack(alignment: .leading, spacing: 4) { content; record }
                } else {
                    HStack(alignment: .center, spacing: 8) { content; Spacer(minLength: 0); record }
                }
            }
            // Die Trennlinie beginnt am Zeilenanfang, nicht erst unter dem Knopf.
            .alignmentGuide(.listRowSeparatorLeading) { $0[.leading] }
        } else {
            content
        }
    }
}

/// Texte der Seite. Sie sagen, was mit den Angaben geschieht, und versprechen nicht mehr.
enum CalendarTakeoverText {
    /// Ob Übernommenes nach dem Ende bleibt, entscheidet allein die Logik (Entscheidung von Patrick offen, bis dahin
    /// `false`). Die Seite liest diese eine Konstante an genau dieser Stelle und zeigt den dazu passenden Satz.
    static let keepsTakeover = CalendarMeetingTakeover.archiveKeepsConfirmedTakeover
    static let conversation = "Alles ist zunächst aus. " + (keepsTakeover ? kept : removed)
    /// So viele Zeilen zeigt ein Schalter von der Angabe selbst; bei sehr großer Schrift mehr, damit lesbar bleibt, was mitgeht.
    static func valueLines(_ size: DynamicTypeSize) -> Int { size.isAccessibilitySize ? 8 : 3 }
    /// Hinweis für Variante A aus apps/apple/docs/1138-termin-uebernahme.md; gezeigt nur, wenn die Logik aufbewahrt.
    static let kept = "Die ausgewählten Angaben werden in diese Besprechung übernommen und bleiben im lokalen Archiv. Ungeprüfter, durch Kalenderkontext beeinflusster KI-Stand wird beim Archivieren entfernt. Danach gelten die bestätigten Angaben wie selbst eingegebene Inhalte – auch beim Export und bei einer von dir ausgelösten Weitergabe über die dafür freigegebenen Wege. Der ursprüngliche Termin und seine Kalenderkennung werden nicht übernommen. Die Freigabe für die KI während der Aufnahme wählst du getrennt."
    static let removed = "Was du einschaltest, steht während der Aufnahme auf diesem iPhone bereit. Nach dem Ende bleiben Ton, Transkript und deine Notizen; die Angaben aus dem Termin werden wieder entfernt."
    static let model = "Nur Angaben, die du oben übernimmst. Sie gehen an das Sprachmodell erst, wenn du im nächsten Schritt auch der KI-Auswertung zustimmst. " + standRemoved
    /// Gilt bei beiden Grenzen: Ein Stand, den Kalenderangaben beeinflusst haben, kommt nie ins Archiv.
    static let standRemoved = "Ein Stand, der mit diesen Angaben entsteht, wird nach dem Ende nicht aufbewahrt."
    static let consent = "Die Aufnahme startet erst, wenn alle Anwesenden zugestimmt haben."
    static let blocked = "Es läuft schon eine Aufnahme. Aus einem Termin aufnehmen kannst du, sobald sie beendet ist."
}

/// Seite „Aus dem Termin aufnehmen“: je Angabe getrennt, ob sie in die Besprechung kommt und ob sie zusätzlich an das
/// Sprachmodell gehen darf. Zurück verwirft die Auswahl.
struct CalendarTakeoverPage: View {
    typealias Field = CalendarTakeoverChoice.Field

    static let takeIds: [Field: String] = [.title: "calendarTakeTitle", .time: "calendarTakeTime", .location: "calendarTakeLocation",
                                           .participants: "calendarTakeParticipants", .agenda: "calendarTakeAgenda"]
    static let modelIds: [Field: String] = [.title: "calendarModelTitle", .time: "calendarModelTime", .location: "calendarModelLocation",
                                            .participants: "calendarModelParticipants", .agenda: "calendarModelAgenda"]

    let request: CalendarTakeoverRequest
    let onContinue: (CalendarSharingPermissions) -> Void
    @State private var choice: CalendarTakeoverChoice
    @Environment(\.dynamicTypeSize) private var typeSize

    init(request: CalendarTakeoverRequest, onContinue: @escaping (CalendarSharingPermissions) -> Void) {
        self.request = request
        self.onContinue = onContinue
        _choice = State(initialValue: CalendarTakeoverChoice(event: request.event))
    }

    var body: some View {
        List {
            eventSection
            if !choice.offered.isEmpty {
                conversationSection
                modelSection
            }
            continueSection
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(VoicePalette.background)
        .accessibilityIdentifier("calendarTakeover")
        .navigationTitle("Aus dem Termin aufnehmen")
        .navigationBarTitleDisplayMode(.inline)
    }

    private var name: String { request.event.title.isEmpty ? "Ohne Titel" : request.event.title }

    private var when: String {
        let event = request.event
        return event.hasSchedule ? CalendarText.time(start: event.start, end: event.end, allDay: event.isAllDay) : "ohne Zeit"
    }

    private var eventSection: some View {
        Section {
            VStack(alignment: .leading, spacing: 3) {
                Text(name).font(.body.weight(.semibold))
                Text(when).font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
            }
            .padding(.vertical, 2)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("calendarTakeoverEvent")
        }
    }

    private func value(_ field: Field) -> String {
        let event = request.event
        switch field {
        case .title: return event.title
        case .time: return when
        case .location: return event.location ?? ""
        case .participants: return event.participantNames.joined(separator: ", ")
        case .agenda: return event.agenda ?? ""
        }
    }

    private func takes(_ field: Field) -> Binding<Bool> {
        Binding(get: { choice.takesOver(field) }, set: { choice.setTakeover(field, $0) })
    }

    private func shares(_ field: Field) -> Binding<Bool> {
        Binding(get: { choice.sharesWithModel(field) }, set: { choice.setModel(field, $0) })
    }

    private func takeToggle(_ field: Field) -> some View {
        Toggle(isOn: takes(field)) {
            VStack(alignment: .leading, spacing: 2) {
                Text(field.label)
                Text(value(field)).font(.subheadline).foregroundStyle(VoicePalette.secondaryText).lineLimit(CalendarTakeoverText.valueLines(typeSize))
            }
        }
        .frame(minHeight: 44)
        .accessibilityIdentifier(Self.takeIds[field] ?? "")
    }

    private func modelToggle(_ field: Field) -> some View {
        Toggle(field.label, isOn: shares(field))
            .disabled(!choice.canShareWithModel(field))
            .frame(minHeight: 44)
            .accessibilityIdentifier(Self.modelIds[field] ?? "")
    }

    private var conversationSection: some View {
        Section {
            ForEach(choice.offered) { takeToggle($0) }
            if choice.offered.count > 1, !choice.takesOverAll {
                Button("Alle übernehmen") { choice.takeOverAll() }
                    .frame(minHeight: 44).accessibilityIdentifier("calendarTakeAll")
            }
        } header: {
            Text("In die Besprechung übernehmen")
        } footer: {
            Text(CalendarTakeoverText.conversation)
        }
    }

    private var modelSection: some View {
        Section {
            ForEach(choice.offered) { modelToggle($0) }
        } header: {
            Text("Zusätzlich an das Sprachmodell")
        } footer: {
            Text(CalendarTakeoverText.model)
        }
    }

    private var continueSection: some View {
        Section {
            Button { onContinue(choice.permissions) } label: {
                Text("Weiter zur Einwilligung").frame(maxWidth: .infinity, minHeight: 44).foregroundStyle(VoicePalette.ink)
            }
            .buttonStyle(VoicePrimaryButtonStyle(recording: false))
            .accessibilityIdentifier("calendarTakeoverContinue")
            .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
        } footer: {
            Text(CalendarTakeoverText.consent)
        }
    }
}
