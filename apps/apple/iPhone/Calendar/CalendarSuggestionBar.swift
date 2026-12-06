import Combine
import SwiftUI

/// Vorschlag über der Aufnahme-Kapsel von „Gespräche“ (I3 Teil B, lva#1138): Läuft gerade ein Termin oder beginnt er
/// gleich, bietet die Zeile die Aufnahme an. Sie fragt nur den flüchtigen Speicher, den das Blatt „Termine“ nach einem
/// Tipp auf den Kalender-Knopf gefüllt hat; sie liest nie den Kalender und fragt nie nach Zugriff. Der Speicher verfällt
/// nach 15 Minuten und beim Zurückkehren in die App. Ein Tipp öffnet nur die Auswahl, übernommen wird dabei nichts.
struct CalendarSuggestionBar: View {
    let cache: CalendarCurrentSuggestions
    /// Es läuft schon eine Aufnahme oder ein Diktat; dann gibt es nichts vorzuschlagen.
    let blocked: () -> Bool
    let onRecord: (CalendarEvent) -> Void
    /// Zählt nur hoch, damit die Zeile nach „Schließen“ sofort verschwindet.
    @State private var dismissed = 0
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        TimelineView(.periodic(from: .now, by: 20)) { context in
            if let event = current(at: context.date) { bar(event, now: context.date) }
        }
        .id(dismissed)
    }

    /// Reine Speicherabfrage.
    private func current(at now: Date) -> CalendarEvent? {
        blocked() ? nil : cache.suggestions(at: now).first
    }

    static func status(_ event: CalendarEvent, now: Date) -> String {
        let time = (now < event.start ? event.start : event.end).formatted(.dateTime.hour().minute())
        if now < event.start { return "Termin beginnt um " + time }
        return now < event.end ? "Termin läuft bis " + time : "Termin endete um " + time
    }

    private func bar(_ event: CalendarEvent, now: Date) -> some View {
        let name = event.title.isEmpty ? "Ohne Titel" : event.title
        let status = Self.status(event, now: now)
        return HStack(spacing: 4) {
            Button { onRecord(event) } label: {
                HStack(spacing: 10) {
                    Image(systemName: "calendar").font(.footnote.weight(.semibold)).foregroundStyle(VoicePalette.accent).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(name).font(.subheadline.weight(.semibold)).foregroundStyle(VoicePalette.text).lineLimit(1)
                        if typeSize.isAccessibilitySize {
                            // Große Schrift: Stand und „Aufnehmen“ je in eigener Zeile, sonst fällt „Aufnehmen“ weg.
                            Text(status).font(.caption).foregroundStyle(VoicePalette.secondaryText).lineLimit(1)
                            Text("Aufnehmen").font(.caption.weight(.semibold)).foregroundStyle(VoicePalette.text).lineLimit(1)
                        } else {
                            Text(status + " · Aufnehmen").font(.caption).foregroundStyle(VoicePalette.secondaryText).lineLimit(1)
                        }
                    }
                    Spacer(minLength: 4)
                }
                .padding(.vertical, typeSize.isAccessibilitySize ? 6 : 0)
                .frame(minHeight: 52).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(name + ", " + status)
            .accessibilityHint("Zeigt, was aus dem Termin übernommen werden kann")
            .accessibilityIdentifier("calendarSuggestion")
            Button {
                cache.invalidate()
                dismissed += 1
            } label: {
                Image(systemName: "xmark").font(.footnote.weight(.semibold)).foregroundStyle(VoicePalette.secondaryText)
                    .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Vorschlag schließen")
            .accessibilityIdentifier("calendarSuggestionDismiss")
        }
        .padding(.leading, 14).padding(.trailing, 2)
        .background(VoicePalette.background, in: RoundedRectangle(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).stroke(VoicePalette.border, lineWidth: 1))
        // Eine Leiste wie „Besprechung läuft“: Sie wächst nur bis zur ersten Bedienungshilfen-Größe mit.
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
        .shadow(color: Color.black.opacity(0.12), radius: 12, y: 4)
        .padding(.horizontal, 16).padding(.bottom, 8)
    }
}

/// Auswahl aus dem Vorschlag: dieselbe Seite wie im Blatt „Termine“, als eigenes Blatt mit „Abbrechen“.
struct CalendarSuggestionSheet: View {
    let request: CalendarTakeoverRequest
    let onContinue: (CalendarSharingPermissions) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            CalendarTakeoverPage(request: request, onContinue: onContinue)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Abbrechen") { dismiss() }.accessibilityIdentifier("calendarSuggestionCancel")
                    }
                }
        }
        // Zurück in der App ist der Vorschlagsstand verworfen; die Kopie eines Gerätetermins gilt dann auch hier nicht mehr.
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in
            if request.source == .device { dismiss() }
        }
    }
}
