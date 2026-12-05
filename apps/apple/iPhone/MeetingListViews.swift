import SwiftUI

/// Zeile der Besprechungsliste (lva#837): Uhrzeit, Titel, Eckdaten, Status.
struct MeetingRow: View {
    let doc: MeetingDocument
    let status: MeetingListing.Status
    /// iOS hat die Hintergrundverarbeitung beendet; wartende Einträge zeigen, wann es weitergeht.
    var paused = false
    /// Statuszeile der laufenden Verarbeitung (nur für den Eintrag, der gerade verarbeitet wird).
    let detail: String?
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        // Ab den Bedienungshilfen-Größen steht die Zeit über dem Titel, damit Titel und Status die volle Breite haben.
        if typeSize.isAccessibilitySize {
            VStack(alignment: .leading, spacing: 6) {
                Text(MeetingListing.date(doc), format: .dateTime.day().month(.abbreviated).hour().minute())
                    .font(.subheadline.weight(.semibold).monospacedDigit()).foregroundStyle(VoicePalette.secondaryText)
                Text(MeetingListing.title(doc)).font(.body.weight(.semibold))
                if !facts.isEmpty { Text(facts).font(.subheadline).foregroundStyle(VoicePalette.secondaryText) }
                MeetingStatusLine(status: status, detail: detail, paused: paused)
            }
            .padding(.vertical, 2)
        } else {
            compact
        }
    }

    private var compact: some View {
        HStack(alignment: .top, spacing: 12) {
            VStack(spacing: 2) {
                Text(MeetingListing.date(doc), format: .dateTime.hour().minute())
                    .font(.subheadline.weight(.semibold).monospacedDigit()).lineLimit(1).fixedSize()
                Text(MeetingListing.date(doc), format: .dateTime.day().month(.abbreviated))
                    .font(.caption2).foregroundStyle(VoicePalette.secondaryText).lineLimit(1).fixedSize()
            }
            .frame(minWidth: 48)
            .padding(.vertical, 6).padding(.horizontal, 4)
            .background(VoicePalette.border, in: RoundedRectangle(cornerRadius: 8))
            VStack(alignment: .leading, spacing: 4) {
                Text(MeetingListing.title(doc)).font(.body.weight(.semibold)).lineLimit(2)
                if !facts.isEmpty {
                    Text(facts).font(.subheadline).foregroundStyle(VoicePalette.secondaryText).lineLimit(1)
                }
                MeetingStatusLine(status: status, detail: detail, paused: paused)
            }
        }
        .padding(.vertical, 2)
    }

    private var facts: String {
        var parts = [MeetingListing.duration(doc.duration)]
        if let count = MeetingListing.participantCount(doc) { parts.append(count == 1 ? "1 Person" : "\(count) Personen") }
        let languages = MeetingListing.languages(doc)
        if !languages.isEmpty { parts.append(languages.prefix(3).joined(separator: " ")) }
        return parts.filter { $0 != "–" }.joined(separator: " · ")
    }
}

/// Status als kurze Marke; laufende Verarbeitung mit Fortschritt.
struct MeetingStatusLine: View {
    let status: MeetingListing.Status
    let detail: String?
    var paused = false

    var body: some View {
        switch status {
        case .consentMissing:
            tag("Einwilligung fehlt", "exclamationmark.shield", VoicePalette.danger)
        case .failed:
            tag("Angehalten · erneut versuchen", "exclamationmark.triangle", VoicePalette.danger)
        case .waiting:
            if paused {
                tag("Pausiert · geht am Ladekabel oder beim Öffnen weiter", "pause.circle", VoicePalette.secondaryText)
            } else {
                tag("Wartet auf Verarbeitung", "clock", VoicePalette.secondaryText)
            }
        case .running:
            VStack(alignment: .leading, spacing: 4) {
                if let value = detail.flatMap(MeetingListing.progress(fromStatus:)) {
                    ProgressView(value: value).tint(VoicePalette.accent)
                } else {
                    ProgressView().progressViewStyle(.linear).tint(VoicePalette.accent)
                }
                Text(detail ?? "Wird verarbeitet").font(.caption).foregroundStyle(VoicePalette.secondaryText).lineLimit(1)
            }
        case let .ready(tasks, openQuestions):
            // Nebeneinander nur, wenn alles einzeilig passt; sonst untereinander, die Marke bricht nie mitten im Wort.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) { readyParts(tasks, openQuestions, single: true) }
                VStack(alignment: .leading, spacing: 2) { readyParts(tasks, openQuestions, single: false) }
            }
        }
    }

    @ViewBuilder private func readyParts(_ tasks: Int, _ openQuestions: Int, single: Bool) -> some View {
        tag("Protokoll fertig", "checkmark.circle.fill", VoicePalette.success).fixedSize(horizontal: single, vertical: false)
        if tasks > 0 { counter(tasks == 1 ? "1 Aufgabe" : "\(tasks) Aufgaben").fixedSize(horizontal: single, vertical: false) }
        if openQuestions > 0 { counter(openQuestions == 1 ? "1 offene Frage" : "\(openQuestions) offene Fragen").fixedSize(horizontal: single, vertical: false) }
    }

    private func tag(_ text: String, _ symbol: String, _ color: Color) -> some View {
        Label(text, systemImage: symbol).font(.caption.weight(.medium)).foregroundStyle(color).labelStyle(.titleAndIcon)
    }
    private func counter(_ text: String) -> some View {
        Text(text).font(.caption).foregroundStyle(VoicePalette.secondaryText)
    }
}

/// Arten in „Gespräche“ (I1, lva#1136): die Auswahl über der Liste.
enum ConversationKind: String, CaseIterable {
    case all = "Alle", notes = "Notizen", meetings = "Besprechungen", imported = "Importiert"

    /// Besprechungen sind in der App aufgenommen; alles andere aus Dateien ist „Importiert“. Notizen sind keine Besprechungsdokumente.
    func shows(_ doc: MeetingDocument) -> Bool {
        switch self {
        case .all: return true
        case .notes: return false
        case .meetings: return MeetingListing.isRecording(doc)
        case .imported: return !MeetingListing.isRecording(doc)
        }
    }
}

/// Ein Eintrag der Liste „Gespräche“: Besprechung (aufgenommen oder importiert) oder Sprachnotiz.
enum ConversationItem: Identifiable {
    case meeting(MeetingDocument)
    case note(Entry)

    var id: String {
        switch self {
        case .meeting(let doc): return "besprechung-\(doc.id)"
        case .note(let entry): return "notiz-\(entry.id.uuidString)"
        }
    }
    var date: Date {
        switch self {
        case .meeting(let doc): return MeetingListing.date(doc)
        case .note(let entry): return entry.createdAt
        }
    }
}

/// Abschnitt der Liste „Gespräche“ (Heute, Gestern, …); Besprechungen und Notizen stehen gemischt nach Zeit.
struct ConversationGroup: Identifiable {
    let title: String
    let items: [ConversationItem]
    var id: String { title }

    /// Gruppen in Reihenfolge der Liste (neueste zuerst), innerhalb neueste zuerst; Abschnittsnamen wie in `MeetingListing.grouped`.
    static func grouped(_ items: [ConversationItem], now: Date, calendar: Calendar) -> [ConversationGroup] {
        var order: [String] = []
        var groups: [String: [ConversationItem]] = [:]
        for item in items.sorted(by: { $0.date > $1.date }) {
            let key = MeetingListing.section(for: item.date, now: now, calendar: calendar)
            if groups[key] == nil { order.append(key) }
            groups[key, default: []].append(item)
        }
        return order.map { ConversationGroup(title: $0, items: groups[$0] ?? []) }
    }
}

/// Zeile einer Sprachnotiz in „Gespräche“: gleiche Form wie `MeetingRow` (Zeitblock, Titel, eine Zeile Stand).
struct VoiceNoteRow: View {
    let entry: Entry
    @Environment(\.dynamicTypeSize) private var typeSize

    private var title: String {
        let text = (entry.transcript ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        return text.isEmpty ? "Sprachnotiz" : text
    }
    /// Zweite Zeile: der Anfang der Antwort, sonst der Stand der Verarbeitung (wie bisher in „Zuletzt gespeichert“).
    private var stand: AttributedString {
        guard let reply = entry.reply else { return AttributedString("Notiz · Verarbeitung folgt") }
        return (try? AttributedString(markdown: reply)) ?? AttributedString(reply)
    }

    var body: some View {
        // Ab den Bedienungshilfen-Größen steht die Zeit über dem Titel, wie bei den Besprechungen.
        if typeSize.isAccessibilitySize {
            VStack(alignment: .leading, spacing: 6) {
                Text(entry.createdAt, format: .dateTime.day().month(.abbreviated).hour().minute())
                    .font(.subheadline.weight(.semibold).monospacedDigit()).foregroundStyle(VoicePalette.secondaryText)
                Text(title).font(.body.weight(.semibold)).lineLimit(3)
                standLine
            }
            .padding(.vertical, 2)
            .accessibilityElement(children: .combine)
        } else {
            HStack(alignment: .top, spacing: 12) {
                VStack(spacing: 2) {
                    Text(entry.createdAt, format: .dateTime.hour().minute())
                        .font(.subheadline.weight(.semibold).monospacedDigit()).lineLimit(1).fixedSize()
                    Text(entry.createdAt, format: .dateTime.day().month(.abbreviated))
                        .font(.caption2).foregroundStyle(VoicePalette.secondaryText).lineLimit(1).fixedSize()
                }
                .frame(minWidth: 48)
                .padding(.vertical, 6).padding(.horizontal, 4)
                .background(VoicePalette.border, in: RoundedRectangle(cornerRadius: 8))
                VStack(alignment: .leading, spacing: 4) {
                    Text(title).font(.body.weight(.semibold)).lineLimit(2)
                    standLine
                }
            }
            .padding(.vertical, 2)
            .accessibilityElement(children: .combine)
        }
    }

    private var standLine: some View {
        // Die Antwort bleibt ein eigener Text (wie in der früheren Notizzeile), damit Bedienungshilfen und UI-Tests sie finden.
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Image(systemName: "waveform").accessibilityHidden(true)
            Text(stand).lineLimit(1)
        }
        .font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
    }
}

/// Auswahl über der Liste: Alle, Notizen, Besprechungen, Importiert.
struct MeetingFilterBar: View {
    @Binding var selection: ConversationKind

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(ConversationKind.allCases, id: \.self) { filter in
                    let active = filter == selection
                    Button { selection = filter } label: {
                        Text(filter.rawValue).font(.subheadline.weight(active ? .semibold : .regular))
                            .padding(.horizontal, 14).frame(minHeight: 36)
                            .foregroundStyle(active ? VoicePalette.ink : VoicePalette.text)
                            .background(active ? VoicePalette.brand : VoicePalette.border, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(active ? .isSelected : [])
                    .accessibilityIdentifier("meetingFilter-\(filter.rawValue)")
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 4)
        }
    }
}

/// Kopf der Detailansicht: Titel, Datum und Eckdaten.
struct MeetingHeader: View {
    let doc: MeetingDocument

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(MeetingListing.title(doc)).font(.title3.weight(.semibold)).lineLimit(3)
                .accessibilityAddTraits(.isHeader).accessibilityIdentifier("meetingTitle")
            Text(MeetingListing.date(doc), format: .dateTime.weekday(.wide).day().month(.wide).year().hour().minute())
                .font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
            HStack(alignment: .top, spacing: 16) {
                fact("Dauer", MeetingListing.duration(doc.duration))
                if let count = MeetingListing.participantCount(doc) { fact("Teilnehmende", "\(count)") }
                let languages = MeetingListing.languages(doc)
                if !languages.isEmpty { fact("Sprachen", languages.joined(separator: " ")) }
                fact("Quelle", MeetingListing.isRecording(doc) ? "Aufnahme" : "Import")
            }
            if let names = doc.participantNames?.filter({ !$0.trimmingCharacters(in: .whitespaces).isEmpty }), !names.isEmpty {
                Text(names.joined(separator: ", ")).font(.caption).foregroundStyle(VoicePalette.secondaryText).lineLimit(3)
            }
        }
    }

    private func fact(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).font(.caption).foregroundStyle(VoicePalette.secondaryText)
            Text(value).font(.subheadline.weight(.semibold).monospacedDigit())
        }
        .accessibilityElement(children: .combine)
    }
}
