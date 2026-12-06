import SwiftUI

/// Was das Blatt „Angaben aus dem Termin“ zeigt: welche Angaben der Termin hat, was gerade gilt und die Werte, die schon
/// in die Besprechung übernommen sind. Nicht übernommene Werte kennt das Blatt nicht.
struct CalendarGrantsRequest: Identifiable {
    let id = UUID()
    let available: CalendarFieldPermissions
    let permissions: CalendarSharingPermissions
    let shown: CalendarEventFields
}

/// Texte des Blatts. Sie sagen, was eine Änderung während der Aufnahme bewirkt.
enum CalendarGrantsText {
    static let conversation = "Was du ausschaltest, wird aus dieser Besprechung entfernt."
    static let model = "Änderst du, was an das Sprachmodell geht, beginnt der Stand neu: Was mit den bisherigen Angaben entstanden ist, wird entfernt. Was schon an das Sprachmodell gegangen ist, lässt sich nicht zurückholen."
}

/// Angaben aus dem Termin während der Besprechung ändern oder zurücknehmen (I3 Teil B, lva#1138, E7): dieselben getrennten
/// Schalter wie vor dem Start. Geändert wird erst mit „Sichern“; das Blatt wartet, bis die Änderung gesichert ist. Einen
/// Fehler beim Sichern meldet die Besprechung selbst.
struct CalendarGrantsSheet: View {
    typealias Field = CalendarTakeoverChoice.Field

    let request: CalendarGrantsRequest
    let apply: (CalendarSharingPermissions) async -> Void
    @State private var choice: CalendarTakeoverChoice
    @State private var saving = false
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.dismiss) private var dismiss

    init(request: CalendarGrantsRequest, apply: @escaping (CalendarSharingPermissions) async -> Void) {
        self.request = request
        self.apply = apply
        _choice = State(initialValue: CalendarTakeoverChoice(available: request.available, permissions: request.permissions))
    }

    var body: some View {
        NavigationStack {
            List {
                conversationSection
                modelSection
            }
            .listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .background(VoicePalette.background)
            .accessibilityIdentifier("calendarGrants")
            // Kurz, damit der Titel zwischen „Abbrechen“ und „Sichern“ passt; der Menüeintrag nennt den Termin.
            .navigationTitle("Angaben")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Abbrechen") { dismiss() }.disabled(saving).accessibilityIdentifier("calendarGrantsCancel")
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Sichern") { save() }.disabled(saving || !changed).accessibilityIdentifier("calendarGrantsSave")
                }
            }
        }
        .interactiveDismissDisabled(saving)
    }

    private var changed: Bool { choice.permissions != request.permissions }

    private func save() {
        guard !saving, changed else { return }
        saving = true
        let permissions = choice.permissions
        Task {
            await apply(permissions)
            saving = false
            dismiss()
        }
    }

    /// Nur Werte, die schon übernommen sind.
    private func value(_ field: Field) -> String? {
        let fields = request.shown
        switch field {
        case .title: return fields.title
        case .time:
            guard let start = fields.start, let end = fields.end else { return nil }
            return CalendarText.time(start: start, end: end, allDay: fields.isAllDay ?? false)
        case .location: return fields.location
        case .participants: return fields.participantNames?.joined(separator: ", ")
        case .agenda: return fields.agenda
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
                if let text = value(field), !text.isEmpty {
                    Text(text).font(.subheadline).foregroundStyle(VoicePalette.secondaryText).lineLimit(CalendarTakeoverText.valueLines(typeSize))
                }
            }
        }
        .frame(minHeight: 44)
        .accessibilityIdentifier(CalendarTakeoverPage.takeIds[field] ?? "")
    }

    private func modelToggle(_ field: Field) -> some View {
        Toggle(field.label, isOn: shares(field))
            .disabled(!choice.canShareWithModel(field))
            .frame(minHeight: 44)
            .accessibilityIdentifier(CalendarTakeoverPage.modelIds[field] ?? "")
    }

    private var conversationSection: some View {
        Section {
            ForEach(choice.offered) { takeToggle($0) }
        } header: {
            Text("In der Besprechung")
        } footer: {
            Text(CalendarGrantsText.conversation)
        }
    }

    private var modelSection: some View {
        Section {
            ForEach(choice.offered) { modelToggle($0) }
        } header: {
            Text("Zusätzlich an das Sprachmodell")
        } footer: {
            Text(CalendarGrantsText.model)
        }
    }
}
