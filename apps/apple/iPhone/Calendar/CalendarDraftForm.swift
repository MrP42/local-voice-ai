import SwiftUI

/// Formular „Termin planen“ (I3, lva#1138): ein eigener Entwurf mit Titel, optionaler Zeit, Ort, Teilnehmenden und
/// Agenda. Der Entwurf bleibt auf dem iPhone; es wird nichts verschickt und nichts in den Kalender eingetragen.
struct CalendarDraftForm: View {
    private let isNew: Bool
    private let original: MeetingPlanDraft
    /// `true` nach Sichern oder Löschen, `false` nach „Abbrechen“.
    private let onDone: (Bool) -> Void
    @State private var draft: MeetingPlanDraft
    @State private var timed: Bool
    @State private var start: Date
    @State private var deleting = false
    @ObservedObject private var store = CalendarDraftStore.shared
    @Environment(\.dynamicTypeSize) private var typeSize

    init(original: MeetingPlanDraft?, onDone: @escaping (Bool) -> Void) {
        let value = original ?? MeetingPlanDraft()
        isNew = original == nil
        self.original = value
        self.onDone = onDone
        _draft = State(initialValue: value)
        _timed = State(initialValue: value.start != nil)
        _start = State(initialValue: value.start ?? Self.nextHour(after: Date()))
    }

    /// Vorschlag für den Beginn: die nächste volle Stunde.
    static func nextHour(after now: Date, calendar: Calendar = .current) -> Date {
        let hour = calendar.dateInterval(of: .hour, for: now)?.end
        return hour ?? now.addingTimeInterval(3_600)
    }

    /// Was „Sichern“ ablegt: der Entwurf mit oder ohne Zeit.
    private var candidate: MeetingPlanDraft {
        var value = draft
        value.start = timed ? start : nil
        return value
    }

    private var changed: Bool { candidate.cleaned != original.cleaned }

    /// Bei den größten Schriftstufen stehen Name und Rolle sowie Punkt und Dauer untereinander.
    private var pair: AnyLayout {
        typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6)) : AnyLayout(HStackLayout(spacing: 10))
    }

    var body: some View {
        NavigationStack {
            Form {
                problemSection
                basicsSection
                peopleSection
                agendaSection
                deleteSection
            }
            .scrollContentBackground(.hidden)
            .background(VoicePalette.background)
            .accessibilityIdentifier("calendarDraftForm")
            // Kurz genug für den Platz zwischen „Abbrechen“ und „Sichern“ (Simulatorbild 06.12.: „Entwurf bearb…“).
            .navigationTitle(isNew ? "Termin planen" : "Entwurf")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Abbrechen") { onDone(false) }.accessibilityIdentifier("calendarDraftCancel")
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Sichern") { save() }.disabled(!candidate.canSave).accessibilityIdentifier("calendarDraftSave")
                }
            }
            .confirmationDialog("Entwurf löschen?", isPresented: $deleting, titleVisibility: .visible) {
                Button("Löschen", role: .destructive) { remove() }.accessibilityIdentifier("calendarDraftDeleteConfirm")
            } message: {
                Text("Der Entwurf wird vom iPhone entfernt. Das lässt sich nicht rückgängig machen.")
            }
        }
        // Mit ungesicherten Eingaben schließt das Blatt nur über „Abbrechen“ oder „Sichern“.
        .interactiveDismissDisabled(changed)
    }

    private func save() {
        if store.save(candidate) { onDone(true) }
    }

    private func remove() {
        if store.remove(original.id) { onDone(true) }
    }

    @ViewBuilder private var problemSection: some View {
        if let problem = store.problem {
            Section {
                Text(problem).font(.subheadline).foregroundStyle(VoicePalette.danger).accessibilityIdentifier("calendarDraftProblem")
            }
        }
    }

    private var basicsSection: some View {
        Section {
            TextField("Titel", text: $draft.title)
                .font(.body.weight(.semibold)).accessibilityIdentifier("calendarDraftTitle")
            Toggle("Mit Datum und Uhrzeit", isOn: $timed).accessibilityIdentifier("calendarDraftTimed")
            if timed { timeRows }
            TextField("Ort oder Raum", text: $draft.place).accessibilityIdentifier("calendarDraftPlace")
        }
    }

    @ViewBuilder private var timeRows: some View {
        DatePicker("Beginn", selection: $start, displayedComponents: [.date, .hourAndMinute])
            .accessibilityIdentifier("calendarDraftStart")
        Stepper(value: $draft.durationMinutes, in: MeetingPlanDraft.durationRange, step: MeetingPlanDraft.durationStep) {
            LabeledContent("Dauer", value: CalendarText.minutes(draft.durationMinutes))
        }
        .accessibilityIdentifier("calendarDraftDuration")
    }

    private var peopleSection: some View {
        Section("Teilnehmende") {
            ForEach($draft.people) { $person in
                pair {
                    TextField("Name", text: $person.name).accessibilityIdentifier("calendarDraftPersonName")
                    TextField("Rolle", text: $person.role)
                        .multilineTextAlignment(typeSize.isAccessibilitySize ? .leading : .trailing)
                        .foregroundStyle(VoicePalette.secondaryText).accessibilityIdentifier("calendarDraftPersonRole")
                }
            }
            .onDelete { draft.people.remove(atOffsets: $0) }
            Button("Person hinzufügen", systemImage: "plus") { draft.people.append(MeetingPlanDraft.Person()) }
                .frame(minHeight: 44)
                .disabled(draft.people.count >= MeetingPlanDraft.maxPeople)
                .accessibilityIdentifier("calendarDraftAddPerson")
        }
    }

    private var agendaSection: some View {
        Section {
            ForEach($draft.agenda) { $point in
                pair {
                    TextField("Punkt", text: $point.title).accessibilityIdentifier("calendarDraftPointTitle")
                    Stepper(CalendarText.minutes(point.minutes), value: $point.minutes, in: MeetingPlanDraft.pointRange, step: MeetingPlanDraft.durationStep)
                        .fixedSize().accessibilityIdentifier("calendarDraftPointMinutes")
                }
            }
            .onDelete { draft.agenda.remove(atOffsets: $0) }
            Button("Punkt hinzufügen", systemImage: "plus") { draft.agenda.append(MeetingPlanDraft.Point()) }
                .frame(minHeight: 44)
                .disabled(draft.agenda.count >= MeetingPlanDraft.maxPoints)
                .accessibilityIdentifier("calendarDraftAddPoint")
        } header: {
            Text("Agenda")
        } footer: {
            Text(agendaNote + "Der Entwurf bleibt auf diesem iPhone. Es wird keine Einladung verschickt und nichts in den Kalender eingetragen.")
                .accessibilityIdentifier("calendarDraftNote")
        }
    }

    /// Hinweis, wenn die Agenda länger ist als der Termin; gesichert werden darf trotzdem.
    private var agendaNote: String {
        let total = candidate.agendaMinutes
        guard timed, total > draft.durationMinutes else { return "" }
        return "Die Agenda ist mit " + CalendarText.minutes(total) + " länger als der Termin. "
    }

    @ViewBuilder private var deleteSection: some View {
        if !isNew {
            Section {
                Button("Entwurf löschen", systemImage: "trash", role: .destructive) { deleting = true }
                    .frame(minHeight: 44).accessibilityIdentifier("calendarDraftDelete")
            }
        }
    }
}
