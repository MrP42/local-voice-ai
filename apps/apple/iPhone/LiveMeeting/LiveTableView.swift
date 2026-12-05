import SwiftUI

/// Tischmodus (I6, lva#1141; Vorschau Bildschirme 4 und 24): Das iPhone liegt auf dem Tisch und zeigt groß und ruhig
/// das laufende Thema. Zwei Knöpfe: Merker und Pause. Der Bildschirm bleibt wach, solange die Aufnahme läuft
/// (`IdleTimerGuard` im Modell).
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
    /// Sie wachsen mit der Schrifteinstellung bis 38, 27 und 17 pt; darüber passen auf dem liegenden
    /// iPhone weniger als drei Wörter in eine Zeile.
    static let topicSize: CGFloat = 27, topicCap: CGFloat = 38
    static let entrySize: CGFloat = 19, entryCap: CGFloat = 27
    static let labelSize: CGFloat = 13, labelCap: CGFloat = 17
    static let clockSize: CGFloat = 54, clockSizeLargeType: CGFloat = 44

    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .title) private var topicScaled = LiveTableView.topicSize
    @ScaledMetric(relativeTo: .title3) private var entryScaled = LiveTableView.entrySize
    @ScaledMetric(relativeTo: .footnote) private var labelScaled = LiveTableView.labelSize

    private var topicFont: Font { .system(size: min(topicScaled, Self.topicCap), weight: .bold) }
    private var entryFont: Font { .system(size: min(entryScaled, Self.entryCap)) }
    private var labelFont: Font { .system(size: min(labelScaled, Self.labelCap), weight: .bold) }
    private var large: Bool { typeSize.isAccessibilitySize }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                clockRow
                if let topic = display.current { current(topic) } else { waiting }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 24).padding(.top, 6).padding(.bottom, 16)
        }
        .background(VoicePalette.background)
        .safeAreaInset(edge: .bottom, spacing: 0) { controls }
        .accessibilityIdentifier("liveTable")
    }

    private var clockSpoken: String {
        let time: String = LiveMeetingScreen.clock(seconds)
        return recording ? "Aufnahme läuft, " + time : "Aufnahme pausiert bei " + time
    }

    private var clockRow: some View {
        HStack(alignment: .center, spacing: 12) {
            Circle().fill(recording ? VoicePalette.danger : VoicePalette.text.opacity(0.4)).frame(width: 14, height: 14).accessibilityHidden(true)
            Text(LiveMeetingScreen.clock(seconds))
                .font(.system(size: large ? Self.clockSizeLargeType : Self.clockSize, weight: .bold).monospacedDigit())
                .minimumScaleFactor(0.6).lineLimit(1)
                .accessibilityLabel(clockSpoken)
            Spacer(minLength: 0)
            Button(action: onClose) {
                Image(systemName: "arrow.down.right.and.arrow.up.left").font(.title3.weight(.semibold))
                    .frame(width: 48, height: 48).background(VoicePalette.text.opacity(0.08), in: Circle()).contentShape(Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Tischmodus beenden")
            .accessibilityIdentifier("liveTableClose")
        }
    }

    @ViewBuilder private func current(_ topic: LiveStandDisplay.Topic) -> some View {
        label((recording ? "JETZT" : "PAUSIERT") + number(topic))
        Text(topic.title).font(topicFont).padding(.top, 6).padding(.bottom, 12)
            .accessibilityAddTraits(.isHeader).accessibilityIdentifier("liveTableTopic")
        ForEach(shownEntries(topic)) { entry in
            row(LiveStandStyle.icon(entry), entry.text, mark: entry.owner, spoken: LiveStandStyle.spoken(entry))
        }
        // Bei sehr großer Schrift steht nur das laufende Thema da; nichts wird abgeschnitten.
        if !large { asides(topic) }
    }

    @ViewBuilder private func asides(_ topic: LiveStandDisplay.Topic) -> some View {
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
    private func otherQuestions(_ topic: LiveStandDisplay.Topic) -> [LiveStandDisplay.Entry] {
        let own = Set(topic.entries.map(\.id))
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
        Text(aiAllowed ? "Das laufende Thema erscheint nach den ersten Minuten."
                       : "Ohne KI-Auswertung steht hier, was zuletzt gesagt wurde.")
            .font(entryFont).foregroundStyle(VoicePalette.secondaryText).padding(.top, 12)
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
        VStack(alignment: .leading, spacing: 10) {
            if let last = markers.last {
                Text(Self.markerLine(count: markers.count, last: last.at))
                    .font(labelFont).foregroundStyle(VoicePalette.secondaryText)
                    .accessibilityIdentifier("liveTableMarkers")
            }
            // Bei sehr großer Schrift stehen die Knöpfe untereinander.
            if large {
                VStack(spacing: 10) { markerButton; pauseButton }
            } else {
                HStack(spacing: 14) { markerButton; pauseButton }
            }
        }
        .padding(.horizontal, 24).padding(.top, 10).padding(.bottom, 8)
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
            .accessibilityHint("Markiert diese Stelle der Aufnahme")
            .accessibilityIdentifier("liveTableMarker")
    }

    private var pauseButton: some View {
        Button(action: onPause) { bigLabel(recording ? "Pause" : "Weiter", recording ? "pause.fill" : "play.fill", primary: true) }
            .buttonStyle(.plain)
            .accessibilityIdentifier("liveTablePause")
    }

    private func bigLabel(_ title: String, _ icon: String, primary: Bool) -> some View {
        Label(title, systemImage: icon)
            .font(.system(size: min(entryScaled, Self.entryCap), weight: .bold))
            .frame(maxWidth: .infinity, minHeight: 68)
            .foregroundStyle(primary ? VoicePalette.ink : VoicePalette.text)
            .background(primary ? VoicePalette.brand : VoicePalette.text.opacity(0.08), in: Capsule())
            .contentShape(Capsule())
    }
}
