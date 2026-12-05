import SwiftUI

/// Tischmodus (I6, lva#1141; Vorschau Bildschirme 4 und 24): Das iPhone liegt auf dem Tisch und zeigt groß und ruhig
/// das laufende Thema. Zwei Knöpfe: Merker und Pause. Der Bildschirm bleibt wach, solange die Aufnahme läuft
/// (`IdleTimerGuard` im Modell). Lesetext wächst mit der Schrifteinstellung; begrenzt ist nur die Beschriftung der Knöpfe.
struct LiveTableView: View {
    let seconds: Double
    let recording: Bool
    let display: LiveStandDisplay
    let aiAllowed: Bool
    /// Der zuletzt fertig erkannte Satz; steht da, solange es noch kein Thema gibt.
    let lastLine: String?
    let markers: [LiveMarker]
    let onMarker: () -> Void
    let onPause: () -> Void
    let onClose: () -> Void

    /// Schriftgrade für 60 cm Leseabstand (Vorschau): Thema 27 pt, Einträge 19 pt, Etikett 13 pt.
    /// Lesetext wächst ohne Deckel mit der Schrifteinstellung bis zur größten Stufe und bricht um; der Inhalt scrollt.
    static let topicSize: CGFloat = 27
    static let entrySize: CGFloat = 19
    static let labelSize: CGFloat = 13
    /// Die Uhr steht fest bei 54 pt: größer als Fließtext in der größten Schrifteinstellung (53 pt).
    static let clockSize: CGFloat = 54
    /// Nur die Beschriftung der beiden Knöpfe ist begrenzt, damit beide auf den Bildschirm passen;
    /// beim Gedrückthalten erscheint sie groß.
    static let buttonSize: CGFloat = 19, buttonCap: CGFloat = 27

    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .title) private var topicScaled = LiveTableView.topicSize
    @ScaledMetric(relativeTo: .title3) private var entryScaled = LiveTableView.entrySize
    @ScaledMetric(relativeTo: .footnote) private var labelScaled = LiveTableView.labelSize
    @ScaledMetric(relativeTo: .title3) private var buttonScaled = LiveTableView.buttonSize

    private var topicFont: Font { .system(size: topicScaled, weight: .bold) }
    private var entryFont: Font { .system(size: entryScaled) }
    private var labelFont: Font { .system(size: labelScaled, weight: .bold) }
    private var buttonFont: Font { .system(size: min(buttonScaled, Self.buttonCap), weight: .bold) }
    private var large: Bool { typeSize.isAccessibilitySize }
    /// Bei sehr großer Schrift bekommt der Text mehr Breite.
    private var side: CGFloat { large ? 16 : 24 }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                markerNote
                if let topic = display.current { current(topic) } else { waiting }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, side).padding(.top, 6).padding(.bottom, 16)
        }
        .background(VoicePalette.background)
        // Uhr und „Tischmodus beenden“ stehen fest über dem Inhalt, die beiden Knöpfe fest darunter:
        // Bei großer Schrift scrollt nur der Lesetext.
        .safeAreaInset(edge: .top, spacing: 0) { clockBar }
        .safeAreaInset(edge: .bottom, spacing: 0) { controls }
        // Eigener Behälter: Ohne ihn überschreibt die Kennung die der Knöpfe darin (am Mac gesehen).
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("liveTable")
    }

    private var clockSpoken: String {
        let time: String = LiveMeetingScreen.clock(seconds)
        return recording ? "Aufnahme läuft, " + time : "Aufnahme pausiert bei " + time
    }

    private var clockBar: some View {
        clockRow.padding(.horizontal, side).padding(.top, 6).padding(.bottom, 4)
            // Deckende Fläche bis unter die Statusleiste: Der Inhalt scheint sonst durch.
            .background { VoicePalette.background.ignoresSafeArea(edges: .top) }
    }

    private var clockRow: some View {
        HStack(alignment: .center, spacing: 12) {
            Circle().fill(recording ? VoicePalette.danger : VoicePalette.text.opacity(0.4)).frame(width: 14, height: 14).accessibilityHidden(true)
            Text(LiveMeetingScreen.clock(seconds))
                .font(.system(size: Self.clockSize, weight: .bold).monospacedDigit())
                .minimumScaleFactor(0.6).lineLimit(1)
                .accessibilityLabel(clockSpoken)
            Spacer(minLength: 0)
            Button(action: onClose) {
                // Feste Größe: Das Symbol bleibt im Kreis; der Name erscheint bei großer Schrift beim Gedrückthalten.
                Image(systemName: "arrow.down.right.and.arrow.up.left").font(.system(size: 20, weight: .semibold))
                    .frame(width: 48, height: 48).background(VoicePalette.text.opacity(0.08), in: Circle()).contentShape(Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Tischmodus beenden")
            .accessibilityShowsLargeContentViewer { Label("Tischmodus beenden", systemImage: "arrow.down.right.and.arrow.up.left") }
            .accessibilityIdentifier("liveTableClose")
        }
    }

    /// Zahl und Zeit der Merker stehen als Lesetext oben im Inhalt, nicht in der Knopfleiste.
    @ViewBuilder private var markerNote: some View {
        if let last = markers.last {
            Label(Self.markerLine(count: markers.count, last: last.at), systemImage: "flag.fill")
                .font(labelFont).foregroundStyle(VoicePalette.secondaryText).padding(.bottom, 8)
                .accessibilityIdentifier("liveTableMarkers")
        }
    }

    @ViewBuilder private func current(_ topic: LiveStandDisplay.Topic) -> some View {
        label((recording ? "JETZT" : "PAUSIERT") + number(topic)).padding(.top, 4)
        Text(topic.title).font(topicFont).padding(.top, 6).padding(.bottom, 12)
            .accessibilityAddTraits(.isHeader).accessibilityIdentifier("liveTableTopic")
        ForEach(shownEntries(topic)) { entry in
            row(LiveStandStyle.icon(entry), entry.text, mark: entry.owner, spoken: LiveStandStyle.spoken(entry))
        }
        asides(topic)
    }

    @ViewBuilder private func asides(_ topic: LiveStandDisplay.Topic?) -> some View {
        let open: [LiveStandDisplay.Entry] = otherQuestions(topic)
        if !open.isEmpty {
            label("OFFEN").padding(.top, 14)
            ForEach(open) { entry in
                row(LiveStandStyle.icon(entry), entry.text, mark: nil, spoken: LiveStandStyle.spoken(entry))
            }
        }
        if let proposal = display.proposals.first {
            label("VORSCHLAG DER KI").padding(.top, 14)
            row("sparkles", proposal.text, mark: nil, spoken: "Vorschlag der KI: " + proposal.text)
        }
    }

    /// Erledigtes steht im Tischmodus nicht mehr da.
    private func shownEntries(_ topic: LiveStandDisplay.Topic) -> [LiveStandDisplay.Entry] {
        topic.entries.filter { $0.state != .closed }
    }

    /// Höchstens zwei offene Fragen aus früheren Themen.
    private func otherQuestions(_ topic: LiveStandDisplay.Topic?) -> [LiveStandDisplay.Entry] {
        let own = Set((topic?.entries ?? []).map(\.id))
        return Array(display.openQuestions.filter { !own.contains($0.id) }.prefix(2))
    }

    private func number(_ topic: LiveStandDisplay.Topic) -> String {
        guard let number = topic.number else { return "" }
        return " · THEMA \(number)"
    }

    @ViewBuilder private var waiting: some View {
        label(recording ? "ZULETZT GESAGT" : "PAUSIERT").padding(.top, 4)
        if let lastLine, !lastLine.isEmpty {
            Text(lastLine).font(entryFont).padding(.top, 8).accessibilityIdentifier("liveTableLastLine")
        }
        Text(waitingNote).font(entryFont).foregroundStyle(VoicePalette.secondaryText).padding(.top, 12)
            .accessibilityIdentifier("liveTableWaiting")
        // Zwischen zwei Themen bleiben offene Fragen und der Vorschlag der KI stehen.
        asides(nil)
    }

    private var waitingNote: String {
        if !aiAllowed { return "Ohne KI-Auswertung steht hier, was zuletzt gesagt wurde." }
        return display.topics.isEmpty ? "Das laufende Thema erscheint nach den ersten Minuten." : "Gerade läuft kein Thema."
    }

    private func label(_ text: String) -> some View {
        Text(text).font(labelFont).kerning(0.5).foregroundStyle(VoicePalette.secondaryText)
    }

    private func row(_ icon: String, _ text: String, mark: String?, spoken: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: icon).font(entryFont).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(text).font(entryFont)
                if let mark { LiveMark(text: mark) }
            }
        }
        .padding(.vertical, 5)
        .accessibilityElement(children: .ignore).accessibilityLabel(spoken)
        .accessibilityIdentifier("liveTableEntry")
    }

    // MARK: Knöpfe

    private var controls: some View {
        Group {
            // Bei sehr großer Schrift stehen die Knöpfe untereinander.
            if large {
                VStack(spacing: 10) { markerButton; pauseButton }
            } else {
                HStack(spacing: 14) { markerButton; pauseButton }
            }
        }
        .padding(.horizontal, side).padding(.top, 10).padding(.bottom, 8)
        // Deckende Fläche: Der Inhalt scheint sonst unter den Knöpfen durch.
        .background { VoicePalette.background.ignoresSafeArea(edges: .bottom) }
    }

    static func markerLine(count: Int, last: Double) -> String {
        let time: String = LiveMeetingScreen.clock(last)
        return count == 1 ? "1 Merker bei " + time : String(count) + " Merker, zuletzt bei " + time
    }

    private var markerButton: some View {
        Button(action: onMarker) { bigLabel("Merker", "flag", primary: false) }
            .buttonStyle(.plain)
            .accessibilityShowsLargeContentViewer { Label("Merker", systemImage: "flag") }
            .accessibilityHint("Markiert diese Stelle der Aufnahme")
            .accessibilityIdentifier("liveTableMarker")
    }

    private var pauseButton: some View {
        Button(action: onPause) { bigLabel(recording ? "Pause" : "Weiter", recording ? "pause.fill" : "play.fill", primary: true) }
            .buttonStyle(.plain)
            .accessibilityShowsLargeContentViewer { Label(recording ? "Pause" : "Weiter", systemImage: recording ? "pause.fill" : "play.fill") }
            .accessibilityIdentifier("liveTablePause")
    }

    private func bigLabel(_ title: String, _ icon: String, primary: Bool) -> some View {
        Label(title, systemImage: icon)
            .font(buttonFont)
            .frame(maxWidth: .infinity, minHeight: 68)
            .foregroundStyle(primary ? VoicePalette.ink : VoicePalette.text)
            .background(primary ? VoicePalette.brand : VoicePalette.text.opacity(0.08), in: Capsule())
            .contentShape(Capsule())
    }
}
