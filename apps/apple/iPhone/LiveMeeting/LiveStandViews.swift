import SwiftUI

// Reiter „Stand“ der Live-Ansicht (I6, lva#1141): Kurzfassung, Verlauf nach Themen, Agenda und
// Vorschläge der KI als eigener, markierter Bereich. Vorschau: docs/vorschau/erfassung-bis-wissen, Bildschirme 3, 21, 22.
// Die Ansichten bekommen Werte und Aktionen, kein Modell: So zeigt sie auch die DEBUG-Probe mit erfundenen Daten.

/// Was im Blatt „Stelle im Transkript“ gezeigt wird.
enum LiveStandSelection: Identifiable, Equatable {
    case entry(String), topic(String), proposal(String), agenda(String)
    var id: String {
        switch self {
        case .entry(let id): return "entry:" + id
        case .topic(let id): return "topic:" + id
        case .proposal(let id): return "proposal:" + id
        case .agenda(let id): return "agenda:" + id
        }
    }
    var standId: String {
        switch self {
        case .entry(let id), .topic(let id), .proposal(let id), .agenda(let id): return id
        }
    }
}

/// Symbole und Namen der Eintragsarten; Farbe trägt nie allein die Bedeutung.
enum LiveStandStyle {
    static func icon(_ entry: LiveStandDisplay.Entry) -> String {
        switch entry.kind {
        case .task: return entry.state == .closed ? "checkmark.square.fill" : "square"
        case .question: return entry.state == .closed ? "checkmark.bubble" : "questionmark.circle"
        case .decision: return "checkmark.seal"
        case .statement: return "chevron.right"
        }
    }

    static func name(_ kind: LiveStandDisplay.Entry.Kind) -> String {
        switch kind {
        case .task: return "Aufgabe"
        case .question: return "Frage"
        case .decision: return "Entscheidung"
        case .statement: return "Aussage"
        }
    }

    /// Zuständige und Termin stehen nur da, wenn sie wörtlich genannt wurden.
    static func marks(_ entry: LiveStandDisplay.Entry) -> [String] {
        var marks: [String] = []
        if let owner = entry.owner { marks.append(owner) }
        if let due = entry.due { marks.append("bis " + due) }
        return marks
    }

    static func spoken(_ entry: LiveStandDisplay.Entry) -> String {
        var parts: [String] = [name(entry.kind), entry.text]
        parts += marks(entry)
        if entry.state == .closed { parts.append(entry.kind == .question ? "beantwortet" : "erledigt") }
        if entry.state == .answerProposed { parts.append("vielleicht beantwortet") }
        return parts.joined(separator: ", ")
    }
}

/// Marke wie in der Vorschau: kleine Kapsel mit Rand, bricht bei großer Schrift um.
struct LiveMark: View {
    let label: Text
    var icon: String?

    init(text: String, icon: String? = nil) { self.label = Text(text); self.icon = icon }
    init(label: Text, icon: String? = nil) { self.label = label; self.icon = icon }

    var body: some View {
        HStack(spacing: 4) {
            if let icon { Image(systemName: icon).accessibilityHidden(true) }
            label
        }
        .font(.caption.weight(.semibold))
        .padding(.horizontal, 8).padding(.vertical, 3)
        .background(VoicePalette.text.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
        .fixedSize(horizontal: false, vertical: true)
    }
}

struct LiveStandView: View {
    let display: LiveStandDisplay
    let aiAllowed: Bool
    let select: (LiveStandSelection) -> Void
    let confirmDone: (String) -> Void
    let openAgenda: () -> Void
    /// Bei sehr großer Schrift: Titel, Status und Hinweis der Aufnahme als Kopf des scrollenden Inhalts.
    var lead: AnyView?
    /// KI-Auswertung nachträglich freigeben (lva#1197); `nil`, wenn das gerade nicht geht (Diktat, Aufnahme angehalten).
    var grantAI: (() -> Void)?

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                if let lead { lead }
                if !display.planned.isEmpty { agendaBar }
                notices
                if !display.summary.isEmpty { summaryCard }
                ForEach(display.topics) { topic in topicBlock(topic) }
                if !display.proposals.isEmpty { proposalArea }
                if !display.isEmpty {
                    Text("Die Auswertung ist ein Entwurf. Jeder Eintrag führt zu seiner Stelle im Transkript.")
                        .font(.caption).foregroundStyle(VoicePalette.secondaryText)
                }
            }
            .padding(.horizontal, 16).padding(.bottom, 28)
        }
        .accessibilityIdentifier("liveStand")
    }

    @ViewBuilder private var notices: some View {
        if !aiAllowed {
            withoutAI
        } else if display.isEmpty {
            Text("Der Stand erscheint nach den ersten Minuten.")
                .font(.subheadline).foregroundStyle(VoicePalette.secondaryText).voiceCard()
        }
    }

    /// Ohne Freigabe keine Sackgasse: Die Karte sagt, was weiterläuft, und bietet die Freigabe an (Vorschau, Bildschirm 27).
    private var withoutAI: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("**Ohne KI-Auswertung.** Transkript und Notizen laufen weiter.").font(.subheadline)
            if let grantAI {
                Button(action: grantAI) {
                    Label("KI-Auswertung freigeben", systemImage: "sparkles")
                        .font(.subheadline.weight(.semibold)).foregroundStyle(VoicePalette.ink)
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
                .buttonStyle(VoicePrimaryButtonStyle(recording: false))
                .accessibilityHint("Hält die Aufnahme an und fragt die Zustimmung aller ab")
                .accessibilityIdentifier("liveGrantAI")
            }
        }
        .voiceCard()
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("liveWithoutAI")
    }

    /// Leiste wie in der Vorschau: „Agenda 2 von 5“ mit einem Punkt je geplantem Thema.
    private var agendaBar: some View {
        Button(action: openAgenda) {
            HStack(spacing: 8) {
                Text("Agenda \(display.coveredCount) von \(display.planned.count)").font(.subheadline.weight(.semibold))
                HStack(spacing: 4) {
                    ForEach(display.planned) { point in
                        Capsule().fill(point.covered ? VoicePalette.success : VoicePalette.text.opacity(0.25)).frame(width: 14, height: 5)
                    }
                }
                .accessibilityHidden(true)
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(VoicePalette.secondaryText).accessibilityHidden(true)
            }
            .frame(minHeight: 44).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Agenda, \(display.coveredCount) von \(display.planned.count) Punkten behandelt")
        .accessibilityHint("Zeigt die geplanten Punkte")
        .accessibilityIdentifier("liveAgendaBar")
    }

    private var summaryCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("KURZFASSUNG").font(.caption.weight(.bold)).foregroundStyle(VoicePalette.secondaryText)
            Text(display.summary)
        }
        .voiceCard()
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("liveSummary")
    }

    private func topicBlock(_ topic: LiveStandDisplay.Topic) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            topicHead(topic)
            ForEach(topic.entries) { entry in entryRow(entry) }
        }
        .padding(.leading, 10)
        .overlay(alignment: .leading) {
            RoundedRectangle(cornerRadius: 1.5)
                .fill(topic.isCurrent ? VoicePalette.accent : VoicePalette.text.opacity(0.18)).frame(width: 3)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(topic.isCurrent ? "liveTopicCurrent" : "liveTopic")
    }

    private func topicHead(_ topic: LiveStandDisplay.Topic) -> some View {
        let time: String = LiveMeetingScreen.clock(topic.start)
        let spoken: String = "Thema " + topic.title + ", ab " + time + (topic.isCurrent ? ", läuft" : "")
        return Button { select(.topic(topic.id)) } label: {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(time).font(.caption.monospacedDigit()).foregroundStyle(VoicePalette.secondaryText)
                Text(topic.title).font(.headline).multilineTextAlignment(.leading)
                if topic.isCurrent { LiveMark(text: "läuft") }
                Spacer(minLength: 0)
            }
            .frame(minHeight: 44).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(spoken)
        .accessibilityHint("Zeigt die Stelle im Transkript")
    }

    private func entryRow(_ entry: LiveStandDisplay.Entry) -> some View {
        HStack(alignment: .top, spacing: 4) {
            if entry.kind == .task, entry.state != .closed {
                Button { confirmDone(entry.id) } label: {
                    Image(systemName: LiveStandStyle.icon(entry)).font(.title3).frame(width: 44, height: 44).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text("Als erledigt abhaken: " + entry.text))
                .accessibilityIdentifier("liveTaskCheck")
            } else {
                Image(systemName: LiveStandStyle.icon(entry)).font(.body)
                    .foregroundStyle(entry.kind == .decision ? VoicePalette.success : VoicePalette.text)
                    .frame(width: 44, height: 44).accessibilityHidden(true)
            }
            Button { select(.entry(entry.id)) } label: { entryLabel(entry) }
                .buttonStyle(.plain)
                .accessibilityLabel(LiveStandStyle.spoken(entry))
                .accessibilityHint("Zeigt die Stelle im Transkript")
                .accessibilityIdentifier("liveEntry")
        }
        // Erledigtes tritt zurück, bleibt aber lesbar (wie Sekundärtext, mindestens 4,5:1).
        .opacity(entry.state == .closed ? 0.72 : 1)
    }

    private func entryLabel(_ entry: LiveStandDisplay.Entry) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(entry.text).strikethrough(entry.state == .closed && entry.kind == .task).multilineTextAlignment(.leading)
            let marks = LiveStandStyle.marks(entry)
            if !marks.isEmpty || entry.state == .answerProposed {
                // Umbruch statt Abschneiden: Die Marken stehen untereinander, wenn sie nicht nebeneinander passen.
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 6) { entryMarks(entry, marks) }
                    VStack(alignment: .leading, spacing: 4) { entryMarks(entry, marks) }
                }
            }
        }
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
    }

    @ViewBuilder private func entryMarks(_ entry: LiveStandDisplay.Entry, _ marks: [String]) -> some View {
        ForEach(marks, id: \.self) { LiveMark(text: $0) }
        if entry.state == .answerProposed { LiveMark(text: "Beantwortet?", icon: "questionmark.bubble") }
    }

    /// Vorschläge stehen getrennt vom Verlauf: gestrichelter Rand, eigenes Etikett, nie als Tatsache.
    private var proposalArea: some View {
        VStack(alignment: .leading, spacing: 4) {
            Label("Vorschläge der KI", systemImage: "sparkles").font(.caption.weight(.bold))
            ForEach(display.proposals) { proposal in proposalRow(proposal) }
            Text("Vorschläge stehen erst im Stand, wenn du sie übernimmst.").font(.caption).foregroundStyle(VoicePalette.secondaryText)
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(VoicePalette.brand.opacity(0.14), in: RoundedRectangle(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(VoicePalette.text.opacity(0.6), style: StrokeStyle(lineWidth: 1, dash: [5, 4])))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("liveProposals")
    }
}

extension LiveStandView {
    fileprivate func proposalRow(_ proposal: LiveStandDisplay.Proposal) -> some View {
        let kind: String = proposal.isQuestion ? "Noch klären" : "Nächster Schritt"
        let spoken: String = "Vorschlag der KI, " + kind + ": " + proposal.text
        return Button { select(.proposal(proposal.id)) } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(kind).font(.caption).foregroundStyle(VoicePalette.secondaryText)
                Text(proposal.text).multilineTextAlignment(.leading)
            }
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(spoken)
        .accessibilityHint("Zeigt den Anlass im Transkript. Dort übernimmst oder verwirfst du den Vorschlag.")
        .accessibilityIdentifier("liveProposal")
    }
}

/// Inhalt des Blatts zu einem Eintrag, aus Stand und Transkript berechnet.
struct LiveStandDetail: Equatable {
    var kind: String
    var text: String
    var marks: [String] = []
    var quoteTitle = "Stelle im Transkript"
    var quotes: [LiveStandDisplay.Quote] = []
    /// Stellen einer möglichen Antwort stehen in einem eigenen Abschnitt mit eigener Obergrenze:
    /// Die Stellen der Frage verdrängen sie nie.
    var answerTitle: String?
    var answerQuotes: [LiveStandDisplay.Quote] = []
    var entry: LiveStandDisplay.Entry?
    var proposal: LiveStandDisplay.Proposal?

    static func resolve(_ selection: LiveStandSelection, display: LiveStandDisplay, stand: LiveStandV2, segments: [LiveSegment]) -> LiveStandDetail? {
        switch selection {
        case .entry(let id):
            guard let entry = display.entry(id) else { return nil }
            var detail = LiveStandDetail(kind: LiveStandStyle.name(entry.kind), text: entry.text,
                                         marks: LiveStandStyle.marks(entry) + ["Thema " + entry.topic],
                                         quotes: LiveStandDisplay.quotes(for: entry.evidence, in: segments), entry: entry)
            if entry.kind == .question, entry.state != .open, entry.state == .answerProposed || !entry.answerEvidence.isEmpty {
                detail.answerTitle = entry.state == .answerProposed ? "Mögliche Antwort" : "Antwort"
                detail.answerQuotes = LiveStandDisplay.quotes(for: entry.answerEvidence, in: segments)
            }
            return detail
        case .topic(let id):
            guard let topic = display.topics.first(where: { $0.id == id }) else { return nil }
            return LiveStandDetail(kind: "Thema", text: topic.title, marks: topic.isCurrent ? ["läuft"] : [],
                                   quotes: LiveStandDisplay.quotes(for: stand.evidence(for: id), in: segments))
        case .proposal(let id):
            guard let proposal = display.proposals.first(where: { $0.id == id }) else { return nil }
            return LiveStandDetail(kind: "Vorschlag der KI", text: proposal.text,
                                   marks: [proposal.isQuestion ? "Noch klären" : "Nächster Schritt"], quoteTitle: "Anlass",
                                   quotes: LiveStandDisplay.quotes(for: stand.evidence(for: id), in: segments), proposal: proposal)
        case .agenda(let id):
            guard let point = (display.planned + display.unplanned).first(where: { $0.id == id }) else { return nil }
            let planned = display.planned.contains(point)
            return LiveStandDetail(kind: "Agendapunkt", text: point.title,
                                   marks: [planned ? (point.covered ? "behandelt" : "offen") : "nicht geplant"],
                                   quotes: LiveStandDisplay.quotes(for: stand.evidence(for: id), in: segments))
        }
    }
}

/// Blatt zu einem Eintrag (Vorschau Bildschirm 21): woher er kommt, und was die Person damit tun kann.
/// „Erledigt“ setzt nur die Person, nie die KI; ein Vorschlag kommt nur in den Stand, wenn die Person ihn übernimmt.
struct LiveStandItemSheet: View {
    let detail: LiveStandDetail?
    let confirmDone: (String) -> Void
    let discard: (String) -> Void
    let rejectAnswer: (String) -> Void
    /// Übernehmen und Verwerfen melden, ob der Stand die Aktion angenommen hat; nur dann schließt das Blatt.
    let adoptProposal: (String) -> Bool
    let discardProposal: (String) -> Bool
    let jump: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let detail { content(detail) } else {
                        Text("Dieser Eintrag steht nicht mehr im Stand.").foregroundStyle(VoicePalette.secondaryText)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading).padding(16)
            }
            .accessibilityIdentifier("liveItemSheet")
            .background(VoicePalette.background)
            .navigationTitle(detail?.kind ?? "Eintrag").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Fertig") { dismiss() } } }
        }
        // Bei sehr großer Schrift öffnet das Blatt ganz: Die Entscheidung steht sonst erst nach dem Scrollen da.
        .presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.medium, .large])
        // Deckend: In halber Höhe scheint die Ansicht dahinter sonst durch.
        .presentationBackground(VoicePalette.background)
    }

    @ViewBuilder private func content(_ detail: LiveStandDetail) -> some View {
        Text(detail.text).font(.title3.weight(.bold)).accessibilityIdentifier("liveItemText")
        if !detail.marks.isEmpty {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 6) { ForEach(detail.marks, id: \.self) { LiveMark(text: $0) } }
                VStack(alignment: .leading, spacing: 4) { ForEach(detail.marks, id: \.self) { LiveMark(text: $0) } }
            }
        }
        // Erst die mögliche Antwort, dann die Entscheidung darüber: Niemand schließt ab, ohne die Stelle zu sehen.
        if let title = detail.answerTitle { answer(title, detail.answerQuotes) }
        if let entry = detail.entry, entry.canClose { actions(entry, answerShown: !detail.answerQuotes.isEmpty) }
        if let proposal = detail.proposal { proposalActions(proposal) }
        heading(detail.quoteTitle)
        if detail.quotes.isEmpty {
            Text("Zu diesem Eintrag gibt es keine Stelle im Transkript.").foregroundStyle(VoicePalette.secondaryText)
                .accessibilityIdentifier("liveItemNoQuote")
        }
        ForEach(detail.quotes) { quote in quoteRow(quote, id: "liveItemQuote") }
    }

    private func heading(_ title: String) -> some View {
        Text(title.uppercased()).font(.caption.weight(.bold)).foregroundStyle(VoicePalette.secondaryText)
            .accessibilityAddTraits(.isHeader)
    }

    @ViewBuilder private func answer(_ title: String, _ quotes: [LiveStandDisplay.Quote]) -> some View {
        heading(title)
        if quotes.isEmpty {
            Text("Die Stelle der möglichen Antwort steht nicht mehr im Transkript.").foregroundStyle(VoicePalette.secondaryText)
                .accessibilityIdentifier("liveItemNoAnswerQuote")
        }
        ForEach(quotes) { quote in quoteRow(quote, id: "liveItemAnswerQuote") }
    }

    private func quoteRow(_ quote: LiveStandDisplay.Quote, id: String) -> some View {
        Button { jump(quote.id); dismiss() } label: {
            VStack(alignment: .leading, spacing: 4) {
                Text("„" + quote.text + "“").multilineTextAlignment(.leading)
                // Passt die Zeile nicht nebeneinander, stehen Sprecher, Zeit und Hinweis untereinander.
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 6) { quoteMeta(quote) }
                    VStack(alignment: .leading, spacing: 2) { quoteMeta(quote) }
                }
                .font(.caption).foregroundStyle(VoicePalette.secondaryText)
            }
            .padding(.leading, 12).frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
            .overlay(alignment: .leading) { RoundedRectangle(cornerRadius: 1.5).fill(VoicePalette.accent).frame(width: 3) }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Self.spoken(quote))
        .accessibilityHint("Zeigt die Stelle im Transkript")
        .accessibilityIdentifier(id)
    }

    @ViewBuilder private func quoteMeta(_ quote: LiveStandDisplay.Quote) -> some View {
        if let speaker = quote.speaker { Text(speaker) }
        Text(LiveMeetingScreen.clock(quote.start)).monospacedDigit()
        Label("Im Transkript zeigen", systemImage: "text.alignleft")
    }

    /// VoiceOver nennt auch, wer es gesagt hat, wenn das Transkript es weiß.
    static func spoken(_ quote: LiveStandDisplay.Quote) -> String {
        let time: String = LiveMeetingScreen.clock(quote.start)
        let who: String = quote.speaker.map { "Zitat von " + $0 } ?? "Zitat"
        return who + ": " + quote.text + ", bei " + time
    }

    @ViewBuilder private func actions(_ entry: LiveStandDisplay.Entry, answerShown: Bool) -> some View {
        if entry.state == .answerProposed {
            Text("Die KI meint, diese Frage wurde beantwortet. Du entscheidest.").font(.subheadline)
            // „Ja, abschließen“ bezieht sich auf die gezeigte Stelle; ohne sie schließt die Person aus eigenem Wissen ab.
            actionButton(answerShown ? "Ja, abschließen" : "Beantwortet", "checkmark", primary: true, id: "liveItemDone") { confirmDone(entry.id); return true }
            actionButton("Noch offen", "arrow.uturn.backward", primary: false, id: "liveItemReopen") { rejectAnswer(entry.id); return true }
        } else {
            actionButton(entry.kind == .question ? "Beantwortet" : "Erledigt", "checkmark", primary: true, id: "liveItemDone") { confirmDone(entry.id); return true }
        }
        actionButton("Verwerfen", "xmark", primary: false, id: "liveItemDiscard") { discard(entry.id); return true }
    }

    @ViewBuilder private func proposalActions(_ proposal: LiveStandDisplay.Proposal) -> some View {
        Text(Self.adoptNote(proposal)).font(.subheadline).accessibilityIdentifier("liveProposalNote")
        if proposal.canAdopt {
            actionButton("Übernehmen", "plus", primary: true, id: "liveProposalAdopt") { adoptProposal(proposal.id) }
        }
        actionButton("Verwerfen", "xmark", primary: false, id: "liveProposalDiscard") { discardProposal(proposal.id) }
    }

    /// Sagt, wohin der Vorschlag beim Übernehmen kommt, oder warum das gerade nicht geht.
    static func adoptNote(_ proposal: LiveStandDisplay.Proposal) -> String {
        switch proposal.adoptBlock {
        case .none:
            let kind: String = proposal.isQuestion ? "offene Frage" : "offene Aufgabe"
            let topic: String = proposal.target.map { " ins Thema „" + $0 + "“" } ?? " in den Stand"
            return "Übernehmen setzt den Vorschlag als " + kind + topic + "."
        case .keinThema:
            return "Übernehmen geht, sobald wieder ein Thema läuft."
        case .keinBeleg:
            return "Zu diesem Vorschlag gibt es keine Stelle im Transkript. Deshalb lässt er sich nicht übernehmen."
        case .nichtVorgeschlagen:
            return "Dieser Vorschlag lässt sich nicht übernehmen."
        }
    }

    /// Das Blatt schließt nur, wenn die Aktion gewirkt hat; sonst bleibt es offen und zeigt den neuen Stand.
    private func actionButton(_ title: String, _ icon: String, primary: Bool, id: String, action: @escaping () -> Bool) -> some View {
        Button { if action() { dismiss() } } label: {
            // Bei sehr großer Schrift steht nur der Name da und bricht um; das Symbol nähme ihm die Breite.
            Group {
                if typeSize.isAccessibilitySize { Text(title).multilineTextAlignment(.center) } else { Label(title, systemImage: icon) }
            }
            .font(.body.weight(.semibold))
            .padding(.horizontal, 16).padding(.vertical, 8)
            .frame(maxWidth: .infinity, minHeight: 46)
            .foregroundStyle(primary ? VoicePalette.ink : VoicePalette.text)
            .background(primary ? VoicePalette.brand : VoicePalette.text.opacity(0.08), in: RoundedRectangle(cornerRadius: 23))
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(id)
    }
}

/// Abgleich mit der Agenda aus dem Termin (Vorschau Bildschirm 22). Ohne Termin gibt es keine Leiste und kein Blatt.
struct LiveAgendaSheet: View {
    let display: LiveStandDisplay
    let select: (LiveStandSelection) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                Section {
                    ForEach(display.planned) { point in row(point, planned: true) }
                } footer: {
                    Text("\(display.coveredCount) von \(display.planned.count) Punkten behandelt")
                }
                if !display.unplanned.isEmpty {
                    Section("Nicht geplant") { ForEach(display.unplanned) { point in row(point, planned: false) } }
                }
            }
            .accessibilityIdentifier("liveAgendaSheet")
            .contentMargins(.top, 8, for: .scrollContent)
            .scrollContentBackground(.hidden).background(VoicePalette.background)
            .navigationTitle("Agenda").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Fertig") { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
        .presentationBackground(VoicePalette.background)
    }

    private func row(_ point: LiveStandDisplay.AgendaPoint, planned: Bool) -> some View {
        let state = planned ? (point.covered ? "behandelt" : "offen") : "nicht geplant"
        return Button { dismiss(); select(.agenda(point.id)) } label: {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: planned ? (point.covered ? "checkmark.circle.fill" : "circle") : "plus.circle")
                    .foregroundStyle(point.covered && planned ? VoicePalette.success : VoicePalette.text).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(point.title).multilineTextAlignment(.leading)
                    Text(state).font(.caption).foregroundStyle(VoicePalette.secondaryText)
                }
            }
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(point.title + ", " + state)
        .accessibilityIdentifier("liveAgendaPoint")
    }
}
