import SwiftUI

// Oberfläche der Live-Besprechung nach der von Codex abgenommenen Vorschau
// (docs/vorschau/ios-live-besprechung, Runde 3, 05e93140). Stand und Tischmodus (I6, lva#1141):
// LiveStandViews.swift, LiveTableView.swift; Vorschau docs/vorschau/erfassung-bis-wissen.

/// Einwilligung vor dem Start und bei „Person kommt hinzu“. Ohne vollständige
/// Angaben bleibt der Startknopf aus; darunter steht dann, was fehlt (lva#1194). Bei gewöhnlicher Schriftgröße
/// stehen Hinweis und Startknopf fest am unteren Rand, bei sehr großer Schrift am Ende des Formulars.
/// Aus dem Termin übernommene Namen und Agenda, nur zur Prüfung vor dem Start (lva#1138, Variante A: Patrick 10.12.2026).
/// Reine Anzeige: Daraus folgt keine Freigabe und keine Speicherung; was gilt, bestimmt allein die Übernahme.
struct ConsentTakeoverPreview: Equatable {
    var names: [String]
    /// Die Punkte der Agenda, je Zeile einer.
    var agenda: [String]

    init(fields: CalendarEventFields) {
        func clean(_ value: String?) -> String? {
            let text = value?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return text.isEmpty ? nil : text
        }
        names = (fields.participantNames ?? []).compactMap(clean)
        agenda = (fields.agenda ?? "").split(whereSeparator: \.isNewline).compactMap { clean(String($0)) }
    }

    var isEmpty: Bool { names.isEmpty && agenda.isEmpty }
}

struct ConsentSheet: View {
    enum Mode { case start, personJoined(Double) }
    private enum Entry { case purpose, controller }
    let mode: Mode
    /// Nur beim Start aus einem Termin: was an Namen und Agenda mitgeht.
    let takeover: ConsentTakeoverPreview?
    let onConfirm: (ConsentRecord, String) -> Void
    let onCancel: () -> Void
    @AppStorage("consent.purpose") private var purpose = "Protokoll der Besprechung"
    @AppStorage("consent.controller") private var controller = ""
    @AppStorage("consent.retentionDays") private var retentionDays = 90
    // KI-Auswertung ist Opt-in je Aufnahme: nie vorbelegt, nicht gespeichert.
    @State private var ai = false
    @State private var title = ""
    @FocusState private var focus: Entry?
    @Environment(\.dynamicTypeSize) private var typeSize

    init(mode: Mode, initialTitle: String = "", takeover: ConsentTakeoverPreview? = nil,
         onConfirm: @escaping (ConsentRecord, String) -> Void, onCancel: @escaping () -> Void) {
        self.mode = mode; self.onConfirm = onConfirm; self.onCancel = onCancel
        self.takeover = takeover.flatMap { $0.isEmpty ? nil : $0 }
        _title = State(initialValue: initialTitle)
    }

    private var isStart: Bool { if case .start = mode { return true }; return false }
    private var record: ConsentRecord {
        let offset: Double = { if case .personJoined(let s) = mode { return s }; return 0 }()
        return ConsentRecord(confirmedAt: Date(), channel: .app, reason: isStart ? .start : .personJoined,
                             scopes: ai ? [.recording, .transcription, .aiAnalysis] : [.recording, .transcription],
                             purpose: purpose, controller: controller, retentionDays: retentionDays, audioOffset: offset)
    }

    /// Die Angaben, die der Einwilligung noch fehlen, in der Reihenfolge des Formulars.
    private var missing: [Entry] {
        var entries: [Entry] = []
        if purpose.trimmingCharacters(in: .whitespaces).isEmpty { entries.append(.purpose) }
        if controller.trimmingCharacters(in: .whitespaces).isEmpty { entries.append(.controller) }
        return entries
    }
    /// Sagt, warum der Startknopf aus ist. Leer, sobald die Einwilligung vollständig ist.
    private var missingHint: String? {
        guard !record.isComplete else { return nil }
        let names = missing.map { $0 == .purpose ? "der Zweck" : "wer verantwortlich ist" }
        guard !names.isEmpty else { return "Die Angaben sind noch nicht vollständig." }
        return (isStart ? "Zum Starten fehlt noch: " : "Zum Fortsetzen fehlt noch: ") + names.joined(separator: " und ") + "."
    }
    private var pinsActions: Bool { !typeSize.isAccessibilitySize }

    /// Hinweis und Startknopf. Ein Tipp auf den Hinweis springt in das erste fehlende Feld.
    @ViewBuilder private var confirmBlock: some View {
        if let missingHint {
            Button { focus = missing.first } label: {
                Label(missingHint, systemImage: "exclamationmark.circle")
                    .font(.footnote).foregroundStyle(VoicePalette.text)
                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint("Springt in das fehlende Feld")
            .accessibilityIdentifier("consentMissing")
        }
        Button { onConfirm(record, title) } label: {
            Text(isStart ? "Alle haben zugestimmt – Aufnahme starten" : "Alle haben zugestimmt – fortsetzen")
                .frame(maxWidth: .infinity, minHeight: 44).foregroundStyle(VoicePalette.ink)
        }
        .buttonStyle(VoicePrimaryButtonStyle(recording: false))
        .disabled(!record.isComplete).opacity(record.isComplete ? 1 : 0.4)
        .accessibilityIdentifier("consentConfirm")
    }
    /// Fester unterer Rand bei gewöhnlicher Schriftgröße: deckend, damit das Formular nicht durchscheint.
    /// „Abbrechen“ steht hier und nicht in der Kopfleiste: Dort kürzte es „Besprechung aufnehmen“.
    private var pinnedActions: some View {
        VStack(spacing: 4) {
            confirmBlock
            Button("Abbrechen", role: .cancel, action: onCancel).frame(maxWidth: .infinity, minHeight: 44)
        }
            .padding(.horizontal, 20).padding(.top, 10).padding(.bottom, 4)
            .background(Color(uiColor: .systemGroupedBackground).ignoresSafeArea(edges: .bottom))
            .overlay(alignment: .top) { Divider() }
    }

    /// Namen und Agenda aus dem Termin vor dem Start zur Prüfung. Ändern lässt es sich während der Aufnahme im Menü.
    private func takeoverSection(_ takeover: ConsentTakeoverPreview) -> some View {
        Section {
            if !takeover.names.isEmpty {
                LabeledContent("Teilnehmende") { Text(takeover.names.joined(separator: ", ")).multilineTextAlignment(.trailing) }
            }
            if !takeover.agenda.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Agenda").foregroundStyle(VoicePalette.secondaryText)
                    // Jeder Punkt vollständig und als eigenes Element (VoiceOver, UI-Test): Geprüft wird, was bleibt (Codex zu #1206).
                    ForEach(takeover.agenda.indices, id: \.self) { index in
                        Text(takeover.agenda[index]).fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityElement(children: .contain)
            }
        } header: {
            Text("Aus dem Termin übernommen")
        } footer: {
            Text(Self.takeoverNote)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("consentTakeover")
    }
    static let takeoverNote = "Diese Angaben bleiben nach dem Ende in der gespeicherten Besprechung. Was nicht passt, schaltest du während der Aufnahme im Menü unter „Angaben aus dem Termin“ aus."

    var body: some View {
        NavigationStack {
            Form {
                if isStart {
                    Section {
                        // Bei sehr großer Schrift mehrzeilig, sonst wird ein vorbelegter Titel gekürzt.
                        if typeSize.isAccessibilitySize {
                            TextField("Titel, z. B. Teamrunde Haushalt", text: $title, axis: .vertical).lineLimit(1...4)
                        } else {
                            TextField("Titel, z. B. Teamrunde Haushalt", text: $title)
                        }
                    }
                }
                if isStart, let takeover { takeoverSection(takeover) }
                Section {
                    Label { Text("Zustimmung umfasst: **Aufnahme** und **Transkription** auf diesem iPhone.") } icon: { Image(systemName: "record.circle") }
                    Toggle(isOn: $ai) {
                        Label { Text("Optional zusätzlich: **KI-Auswertung** auf dem iPhone (Stand, Aufgaben, offene Fragen)") } icon: { Image(systemName: "sparkles") }
                    }.frame(minHeight: 44)
                }
                Section {
                    TextField("Zweck", text: $purpose).focused($focus, equals: .purpose).accessibilityIdentifier("consentPurpose")
                    TextField("Verantwortlich (z. B. Amt 12)", text: $controller).focused($focus, equals: .controller)
                        .accessibilityIdentifier("consentController")
                    Stepper("Löschfrist: \(retentionDays) Tage", value: $retentionDays, in: 1...3650)
                    LabeledContent("Widerruf", value: "Aufnahme stoppen, Dokument löschen")
                } footer: {
                    Text(isStart
                         ? "Alle Anwesenden müssen vor dem Start zugestimmt haben. Kommt jemand hinzu, pausiere die Aufnahme und hole die Zustimmung erneut ein. Deine Bestätigung wird mit Zeitpunkt an der Aufnahme gespeichert."
                         : "Die Aufnahme ist pausiert. Erst wenn auch die neu hinzugekommene Person zugestimmt hat, geht es weiter.")
                }
                if !pinsActions {
                    Section {
                        confirmBlock
                        Button("Abbrechen", role: .cancel, action: onCancel).frame(maxWidth: .infinity, minHeight: 44)
                    }
                }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) { if pinsActions { pinnedActions } }
            .navigationTitle(isStart ? "Besprechung aufnehmen" : "Person kommt hinzu")
            .navigationBarTitleDisplayMode(.inline)
        }
    }
}

/// Was die Live-Ansicht zeigt. Die Aufnahme liefert es aus dem Modell, die DEBUG-Probe aus erfundenen Daten.
struct LiveBoardContent {
    var title: String
    var seconds: Double
    var phase: LiveMeetingModel.Phase
    var hint: String?
    var aiStatus: String
    var lastTick: Date?
    var aiAllowed: Bool
    var stand: LiveStandV2
    var segments: [LiveSegment]
    var volatile: String
    var markers: [LiveMarker]
    var breaks: [Double]
    var deferredRefinementCount: Int
    /// Die KI-Auswertung lässt sich nur bei einer Besprechung nachträglich freigeben oder beenden, nicht beim Diktat.
    var aiChangeable: Bool
    /// Die Besprechung ist aus einem Termin entstanden; dessen Angaben lassen sich im Menü ändern oder zurücknehmen (lva#1138).
    var calendarChangeable = false

    var recording: Bool { phase == .recording }
    /// Merker und Tischmodus gibt es nur, solange aufgenommen oder pausiert wird.
    var running: Bool { phase == .recording || phase == .paused }
}

/// Was die Person in der Live-Ansicht tun kann.
struct LiveBoardActions {
    var pause: () -> Void
    var resume: () -> Void
    /// Person kommt hinzu: Aufnahme anhalten und die Einwilligung neu einholen.
    var personJoined: () -> Void
    var askConsent: () -> Void
    var stop: () -> Void
    var setMarker: () -> Void
    var confirmDone: (String) -> Void
    var discard: (String) -> Void
    var rejectAnswer: (String) -> Void
    /// Beide melden, ob der Stand die Aktion angenommen hat.
    var adoptProposal: (String) -> Bool
    var discardProposal: (String) -> Bool
    var notesChanged: () -> Void
    /// Vollbild schließen; die Aufnahme läuft weiter (lva#1197).
    var minimize: () -> Void
    /// KI-Auswertung nachträglich freigeben (true) oder beenden (false): hält an und fragt die Zustimmung ab.
    var changeAI: (Bool) -> Void
    var openSettings: () -> Void
    /// Blatt „Angaben aus dem Termin“ öffnen.
    var openCalendarGrants: () -> Void = {}
}

/// Vollbild während der Aufnahme: Einwilligung, Aufnahme und die Live-Ansicht darüber.
struct LiveMeetingScreen: View {
    @ObservedObject var model: LiveMeetingModel
    @Environment(\.dismiss) private var dismiss
    @State private var consentFor: ConsentSheet.Mode?
    @State private var scopeFor: LiveScopeRequest?
    @State private var showSettings = false
    @State private var confirmStop = false
    @State private var calendarGrants: CalendarGrantsRequest?

    init(model: LiveMeetingModel) {
        self.model = model
        _consentFor = State(initialValue: model.phase == .idle ? .start : nil)
    }

    var body: some View {
        #if DEBUG
        if LiveStandProbe.active { LiveStandProbeScreen() } else { recordingScreen }
        #else
        recordingScreen
        #endif
    }

    private var content: LiveBoardContent {
        LiveBoardContent(title: model.title, seconds: model.seconds, phase: model.phase, hint: model.hint,
                         aiStatus: model.aiStatus, lastTick: model.lastTick, aiAllowed: model.aiAllowed,
                         stand: model.live, segments: model.segments, volatile: model.volatile, markers: model.markers,
                         breaks: model.breaks, deferredRefinementCount: model.deferredRefinementCount,
                         aiChangeable: model.kind == .meeting, calendarChangeable: model.calendarTakeover != nil)
    }

    /// Was gerade gilt, liest das Blatt aus der Übernahme; geändert wird nur über das Modell.
    private func showCalendarGrants() {
        guard let takeover = model.calendarTakeover else { return }
        calendarGrants = CalendarGrantsRequest(available: takeover.available, permissions: takeover.permissions, shown: takeover.conversationFields)
    }

    private var actions: LiveBoardActions {
        LiveBoardActions(
            pause: { model.pause() },
            resume: { model.resume() },
            personJoined: { model.requestJoin(); consentFor = .personJoined(model.audioPosition) },
            askConsent: { askConsent() },
            stop: { confirmStop = true },
            setMarker: { model.setMarker() },
            confirmDone: { id in model.confirmDone(id) },
            discard: { id in model.discard(id) },
            rejectAnswer: { id in model.rejectAnswer(id) },
            adoptProposal: { id in model.adoptRecommendation(id); return !LiveStandDisplay.isOpenProposal(id, in: model.live) },
            discardProposal: { id in model.discardRecommendation(id); return !LiveStandDisplay.isOpenProposal(id, in: model.live) },
            notesChanged: { model.saveNotes() },
            // Die Aufnahme gehört dem Halter außerhalb des Vollbilds und läuft verkleinert weiter.
            minimize: { MeetingLibrary.shared.liveMeeting.minimize() },
            changeAI: { grant in changeAI(grant) },
            openSettings: { showSettings = true },
            openCalendarGrants: { showCalendarGrants() })
    }

    /// „Einwilligung“ in der Leiste: das Blatt, das zur offenen Frage gehört.
    private func askConsent() {
        if let reason = model.pendingConsentReason, reason == .aiAnalysisGranted || reason == .aiAnalysisRevoked {
            showScope(resumes: nil)
        } else {
            consentFor = .personJoined(model.audioPosition)
        }
    }

    /// Das Modell hält die Aufnahme an und merkt die Stelle; bestätigt wird erst im Blatt.
    private func changeAI(_ grant: Bool) {
        let resumes = model.phase == .recording
        guard model.requestScopeChange(aiAnalysis: grant) else { return }
        showScope(resumes: resumes)
    }

    private func showScope(resumes: Bool?) {
        guard let record = model.scopeChangeRecord() else {
            model.cancelScopeChange()
            model.error = "Die Änderung der KI-Auswertung konnte nicht vorbereitet werden."
            return
        }
        scopeFor = LiveScopeRequest(grant: record.reason == .aiAnalysisGranted, position: model.audioPosition, resumes: resumes,
                                    purpose: record.purpose, retentionDays: record.retentionDays)
    }

    private func confirmScope() {
        scopeFor = nil
        // Der Nachweis trägt den Zeitpunkt der Bestätigung, nicht den der Frage.
        guard let record = model.scopeChangeRecord() else { model.cancelScopeChange(); return }
        Task { await model.confirmScopeChange(record) }
    }

    private func consentSheet(_ mode: ConsentSheet.Mode) -> some View {
        ConsentSheet(mode: mode, initialTitle: model.title,
                     takeover: model.calendarTakeover.map { ConsentTakeoverPreview(fields: $0.conversationFields) },
                     onConfirm: { record, title in
            consentFor = nil
            if case .start = mode { Task { await model.start(title: title, consent: record, participantNames: model.calendarParticipantNames) } } else { Task { await model.confirmJoin(record) } }
        }, onCancel: {
            consentFor = nil
            if case .start = mode { model.cancelPreparation(); dismiss() }
        }).interactiveDismissDisabled()
    }

    private var recordingScreen: some View {
        LiveMeetingBoard(content: content, actions: actions, notes: $model.notes)
        .onChange(of: model.phase) { _, phase in if phase == .finished { dismiss() } }
        .sheet(isPresented: Binding(get: { consentFor != nil }, set: { if !$0 { consentFor = nil } })) {
            if let mode = consentFor { consentSheet(mode) }
        }
        .sheet(item: $scopeFor) { request in
            LiveScopeSheet(request: request, onConfirm: confirmScope, onCancel: { scopeFor = nil; model.cancelScopeChange() })
                .interactiveDismissDisabled()
        }
        .sheet(item: $calendarGrants) { request in
            // Einen Fehler beim Sichern meldet das Modell selbst über seinen Hinweis.
            CalendarGrantsSheet(request: request) { permissions in try? await model.updateCalendarPermissions(permissions) }
        }
        // Die Einstellungen der App hängen an der Reiterleiste und lägen unter dem Vollbild; hier öffnen sie als Blatt darüber.
        .sheet(isPresented: $showSettings) { ModelPanel(model: VoiceModel.shared) }
        .confirmationDialog("Aufnahme beenden?", isPresented: $confirmStop) {
            Button("Aufnahme beenden und sichern", role: .destructive) { Task { await model.stop(); dismiss() } }
        }
        .alert("Hinweis", isPresented: Binding(get: { model.error != nil }, set: { if !$0 { model.error = nil } })) {
            // Auch ein Hinweis, der erst nach dem Ende der Aufnahme gelesen wird, schließt das Vollbild.
            Button("OK") { if model.phase == .idle || model.phase == .finished { dismiss() } }
        } message: { Text(model.error ?? "") }
    }

    static func clock(_ s: Double) -> String {
        let t = Int(s.rounded(.down)); return t >= 3600 ? String(format: "%d:%02d:%02d", t / 3600, t / 60 % 60, t % 60) : String(format: "%02d:%02d", t / 60, t % 60)
    }
}

/// Die Live-Ansicht selbst (I6, lva#1141): Kopf, Reiter Stand · Transkript · Notizen, Aktionsleiste und Tischmodus.
/// Sie bekommt Werte und Aktionen, kein Modell.
struct LiveMeetingBoard: View {
    enum Tab: Hashable { case stand, transcript, notes }

    let content: LiveBoardContent
    let actions: LiveBoardActions
    @Binding var notes: String
    @State private var tab = Tab.stand
    @State private var tableMode = false
    @State private var selection: LiveStandSelection?
    @State private var pendingSelection: LiveStandSelection?
    @State private var showAgenda = false
    @State private var jumpTo: String?
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View { board(LiveStandDisplay(content.stand)) }

    private func board(_ display: LiveStandDisplay) -> some View {
        Group {
            if tableMode, content.running { table(display) } else { overview(display) }
        }
        .background(VoicePalette.background)
        .sensoryFeedback(.impact, trigger: content.markers.count)
        .onChange(of: content.markers.count) { old, new in
            if new > old { AccessibilityNotification.Announcement("Merker gesetzt").post() }
        }
        // Person kommt hinzu, Ende der Aufnahme: zurück in die Übersicht mit allen Knöpfen.
        .onChange(of: content.running) { _, running in if !running { tableMode = false } }
        .onChange(of: tab) { _, tab in if tab != .transcript { jumpTo = nil } }
        .sheet(item: $selection) { selection in
            LiveStandItemSheet(detail: LiveStandDetail.resolve(selection, display: display, stand: content.stand, segments: content.segments),
                               confirmDone: actions.confirmDone, discard: actions.discard, rejectAnswer: actions.rejectAnswer,
                               adoptProposal: actions.adoptProposal, discardProposal: actions.discardProposal, jump: jump)
        }
        .sheet(isPresented: $showAgenda, onDismiss: showPending) {
            LiveAgendaSheet(display: display) { pendingSelection = $0 }
        }
    }

    /// Ein Blatt nach dem anderen: Der Agendapunkt öffnet sich erst, wenn das Blatt „Agenda“ zu ist.
    private func showPending() {
        guard let next = pendingSelection else { return }
        pendingSelection = nil; selection = next
    }

    private func jump(_ id: String) {
        guard let target = LiveRefinement.displayTarget(for: id, in: content.segments) else { return }
        jumpTo = target; tab = .transcript
    }

    private func table(_ display: LiveStandDisplay) -> some View {
        LiveTableView(seconds: content.seconds, recording: content.recording, display: display, aiAllowed: content.aiAllowed,
                      lastLine: LiveRefinement.preferredSegments(content.segments).last?.text, markers: content.markers,
                      onMarker: actions.setMarker,
                      onPause: { content.recording ? actions.pause() : actions.resume() },
                      onClose: { tableMode = false })
    }

    private func overview(_ display: LiveStandDisplay) -> some View {
        VStack(spacing: 0) {
            // Bei sehr großer Schrift stehen oben nur Uhr und Tischmodus fest; Titel, Status und Hinweis
            // scrollen mit dem Inhalt, damit sie ganz lesbar sind und dem Stand keinen Platz nehmen.
            if large { compactHeader } else { header; hintBanner }
            Picker("Ansicht", selection: $tab) {
                Text("Stand").tag(Tab.stand); Text("Transkript").tag(Tab.transcript); Text("Notizen").tag(Tab.notes)
            }
            .pickerStyle(.segmented).padding(.horizontal, 16).padding(.vertical, 10)
            .accessibilityIdentifier("liveTabs")
            pane(display).frame(maxHeight: .infinity)
            actionBar
        }
    }

    @ViewBuilder private func pane(_ display: LiveStandDisplay) -> some View {
        switch tab {
        case .stand:
            LiveStandView(display: display, aiAllowed: content.aiAllowed, select: { selection = $0 },
                          confirmDone: actions.confirmDone, openAgenda: { showAgenda = true }, lead: lead,
                          grantAI: content.aiChangeable && content.running ? { actions.changeAI(true) } : nil)
        case .transcript:
            LiveTranscriptView(content: content, jumpTo: jumpTo, lead: lead, clearJump: { jumpTo = nil })
        case .notes:
            notesPane
        }
    }

    private var notesEditor: some View {
        TextEditor(text: $notes).onChange(of: notes) { _, _ in actions.notesChanged() }
            .accessibilityLabel("Eigene Notizen").accessibilityIdentifier("liveNotes")
    }

    @ViewBuilder private var notesPane: some View {
        if let lead {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) { lead; notesEditor.frame(minHeight: 320) }.padding(.horizontal, 16)
            }
        } else {
            notesEditor.padding(12)
        }
    }

    // MARK: Kopf

    private var clockSpoken: String {
        content.recording ? "Aufnahme läuft, " + LiveMeetingScreen.clock(content.seconds) : "Aufnahme pausiert"
    }

    private var large: Bool { typeSize.isAccessibilitySize }

    private var clock: some View {
        HStack(spacing: 6) {
            Circle().fill(content.recording ? VoicePalette.danger : Color.gray).frame(width: 10, height: 10)
            // Die Uhr bricht nie um und wird nie gekürzt.
            Text(LiveMeetingScreen.clock(content.seconds)).font(.headline.monospacedDigit()).lineLimit(1).fixedSize()
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(clockSpoken)
    }

    private var titleText: String { content.title.isEmpty ? "Besprechung" : content.title }

    /// Verkleinern (lva#1197): Die Aufnahme läuft weiter, die App ist wieder frei. Das Symbol hat eine feste Größe;
    /// der Name erscheint bei großer Schrift beim Gedrückthalten.
    private var minimizeButton: some View {
        Button(action: actions.minimize) {
            Image(systemName: "chevron.down").font(.system(size: 18, weight: .semibold))
                .frame(width: 44, height: 44).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Verkleinern").accessibilityHint("Die Aufnahme läuft weiter")
        .accessibilityShowsLargeContentViewer { Label("Verkleinern", systemImage: "chevron.down") }
        .accessibilityIdentifier("liveMinimize")
    }

    /// Menü im Kopf wie in der Vorschau (Bildschirm 25). „Aufnahme beenden“ steht nur in der Leiste unten.
    private var moreMenu: some View {
        Menu {
            Button("Verkleinern", systemImage: "chevron.down", action: actions.minimize)
                .accessibilityIdentifier("liveMinimizeItem")
            Button("Tischmodus", systemImage: "arrow.up.left.and.arrow.down.right") { tableMode = true }
                .disabled(!content.running).accessibilityIdentifier("liveTableOpen")
            Divider()
            if content.aiChangeable { aiItem }
            if content.calendarChangeable {
                Button("Angaben aus dem Termin", systemImage: "calendar", action: actions.openCalendarGrants)
                    .disabled(!content.running).accessibilityIdentifier("liveCalendarGrants")
            }
            Button("Einstellungen", systemImage: "slider.horizontal.3", action: actions.openSettings)
                .accessibilityIdentifier("liveSettings")
        } label: {
            Image(systemName: "ellipsis").font(.system(size: 18, weight: .semibold))
                .frame(width: 44, height: 44).contentShape(Rectangle())
        }
        .accessibilityLabel("Mehr").accessibilityHint("Tischmodus, KI-Auswertung und Einstellungen")
        .accessibilityShowsLargeContentViewer { Label("Mehr", systemImage: "ellipsis") }
        .accessibilityIdentifier("liveMore")
    }

    /// Freigeben oder beenden, je nach Stand der Einwilligung; nur solange aufgenommen oder pausiert wird.
    @ViewBuilder private var aiItem: some View {
        if content.aiAllowed {
            Button("KI-Auswertung beenden", systemImage: "xmark.circle") { actions.changeAI(false) }
                .disabled(!content.running).accessibilityIdentifier("liveAIRevoke")
        } else {
            Button("KI-Auswertung freigeben", systemImage: "sparkles") { actions.changeAI(true) }
                .disabled(!content.running).accessibilityIdentifier("liveAIGrant")
        }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                minimizeButton
                clock
                Text(titleText).font(.headline).lineLimit(2).frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.leading, 4)
                moreMenu
            }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 6) { marks }
                VStack(alignment: .leading, spacing: 4) { marks }
            }
            .padding(.horizontal, 10)
        }
        .padding(.horizontal, 6).padding(.vertical, 8)
    }

    private var compactHeader: some View {
        HStack(spacing: 6) {
            minimizeButton
            clock
            Spacer(minLength: 0)
            moreMenu
        }
        .padding(.horizontal, 6).padding(.vertical, 4)
    }

    @ViewBuilder private var hintBanner: some View {
        if let hint = content.hint {
            Label(hint, systemImage: "exclamationmark.triangle")
                .font(.footnote).frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16).padding(.vertical, 8)
                .background(Color.orange.opacity(0.15))
                .accessibilityAddTraits(.isStaticText)
        }
    }

    /// Kopf des scrollenden Inhalts bei sehr großer Schrift: Titel ungekürzt, Status, Hinweis.
    private var lead: AnyView? {
        guard large else { return nil }
        return AnyView(VStack(alignment: .leading, spacing: 8) {
            Text(titleText).font(.headline).accessibilityAddTraits(.isHeader)
            marks
            if let hint = content.hint {
                Text(hint).font(.footnote).frame(maxWidth: .infinity, alignment: .leading)
                    .padding(10).background(Color.orange.opacity(0.15), in: RoundedRectangle(cornerRadius: 10))
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("liveLead"))
    }

    /// Statuszeile: wer rechnet, und wie viele Merker gesetzt sind.
    @ViewBuilder private var marks: some View {
        if !content.aiAllowed {
            LiveMark(text: "Ohne KI-Auswertung")
        } else if !content.aiStatus.isEmpty {
            LiveMark(text: content.aiStatus.hasPrefix("KI pausiert") ? "KI pausiert" : content.aiStatus, icon: "exclamationmark.circle")
        } else if let last = content.lastTick {
            LiveMark(label: Text("KI · \(last, style: .relative)"), icon: "sparkles")
        }
        if !content.markers.isEmpty {
            LiveMark(text: content.markers.count == 1 ? "1 Merker" : "\(content.markers.count) Merker", icon: "flag")
                .accessibilityIdentifier("liveMarkerCount")
        }
    }

    // MARK: Aktionsleiste

    private var waitingForConsent: Bool { content.phase == .awaitingConsent || content.phase == .savingConsent }

    private var actionBar: some View {
        HStack(spacing: 0) {
            barButton("Merker", "flag", id: "liveMarker", action: actions.setMarker).disabled(!content.running)
            barButton("Person kommt", "person.badge.plus", id: "livePersonJoined", action: actions.personJoined)
                .disabled(content.phase == .awaitingConsent)
            stopButton
            if waitingForConsent {
                // Kein „Weiter“ ohne neue Bestätigung.
                barButton("Einwilligung", "checkmark.shield", id: "liveConsent", action: actions.askConsent)
            } else if content.phase == .paused {
                barButton("Weiter", "play.fill", id: "livePause", action: actions.resume)
            } else {
                barButton("Pause", "pause.fill", id: "livePause", action: actions.pause)
            }
            barButton("Notiz", "square.and.pencil", id: "liveNote") { tab = .notes }
        }
        .disabled([.stopping, .idle, .starting, .savingConsent].contains(content.phase))
        .padding(.horizontal, 8).padding(.top, 6).padding(.bottom, 4)
        .background(VoicePalette.background).overlay(alignment: .top) { Divider() }
    }

    private var stopButton: some View {
        Button(action: actions.stop) {
            VStack(spacing: 3) {
                ZStack {
                    Circle().fill(Color.red).frame(width: 44, height: 44)
                    RoundedRectangle(cornerRadius: 4).fill(.white).frame(width: 16, height: 16)
                }
                if !typeSize.isAccessibilitySize { Text("Beenden").font(.caption2) }
            }
            .frame(maxWidth: .infinity, minHeight: 52)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Aufnahme beenden")
        .accessibilityShowsLargeContentViewer { Label("Aufnahme beenden", systemImage: "stop.fill") }
        .accessibilityIdentifier("liveStop")
    }

    /// Fünf Knöpfe passen bei sehr großer Schrift nur als Symbole; der Name erscheint dann beim Gedrückthalten groß.
    private func barButton(_ title: String, _ icon: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            VStack(spacing: 3) {
                Image(systemName: icon).font(.title3)
                if !typeSize.isAccessibilitySize { Text(title).font(.caption).lineLimit(1).minimumScaleFactor(0.8) }
            }
            .frame(maxWidth: .infinity, minHeight: 52).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
        .accessibilityShowsLargeContentViewer { Label(title, systemImage: icon) }
        .accessibilityIdentifier(id)
    }
}

private struct LiveTranscriptView: View {
    let content: LiveBoardContent
    let jumpTo: String?
    var lead: AnyView?
    /// Verlässt die zitierte Stelle (die Marke gehört der Ansicht darüber).
    var clearJump: () -> Void = {}
    /// Das Transkript folgt dem Gespräch, bis die Person selbst wegscrollt oder ein Zitat eine Stelle zeigt.
    @State private var following = true
    @State private var nearEnd = true
    /// Die Person scrollt gerade selbst (vom ersten Ziehen bis die Liste wieder steht).
    @State private var byHand = false
    /// Der laufende Sprung. Ein neuer Sprung, eigenes Scrollen und das Verlassen der Ansicht brechen ihn ab.
    @State private var jumpTask: Task<Void, Never>?

    var body: some View {
        let shown = LiveRefinement.preferredSegments(content.segments)
        return ScrollViewReader { proxy in
            scroller(shown)
                .accessibilityIdentifier("liveTranscript")
                // Beim Öffnen steht das Neueste da, nicht der Anfang der Besprechung.
                .defaultScrollAnchor(.bottom, for: .initialOffset)
                .onScrollGeometryChange(for: Bool.self) { geometry in
                    geometry.contentSize.height - geometry.visibleRect.maxY < Self.endSlack
                } action: { _, near in nearEnd = near }
                .onScrollPhaseChange { _, phase in settle(phase) }
                .overlay(alignment: .bottom) { if !following, !nearEnd { endButton(proxy) } }
                .onChange(of: jumpTo, initial: true) { _, id in if let id { following = false; jump(to: id, with: proxy) } }
                // Sicherheitsnetz zur Anfangslage: In langen Listen setzt der Sprung nach, bis das Ende wirklich dasteht.
                .onAppear { if jumpTo == nil { jump(to: Self.endID, anchor: .bottom, with: proxy) } }
                .onDisappear { jumpTask?.cancel(); jumpTask = nil }
                .onChange(of: shown.count) { _, _ in follow(proxy) }
                .onChange(of: content.volatile) { _, _ in follow(proxy) }
        }
    }

    private func scroller(_ shown: [LiveSegment]) -> some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 10) {
                if let lead { lead }
                if content.aiStatus.hasPrefix("KI pausiert") {
                    Text("**\(content.aiStatus).** Aufnahme und Transkript laufen weiter.").font(.subheadline).voiceCard()
                }
                lines(shown)
                if hasBreak(before: shown.count, in: shown) { breakLabel }
                if !content.volatile.isEmpty {
                    Text(content.volatile).italic().foregroundStyle(VoicePalette.secondaryText).id("volatile")
                        .accessibilityLabel("Wird noch erkannt: " + content.volatile)
                }
                legend(shown)
                Color.clear.frame(height: 1).id(Self.endID).accessibilityHidden(true)
            }.padding(.horizontal, 16).padding(.bottom, 28)
        }
    }

    private static let endID = "liveTranscriptEndAnchor"
    /// So nah am Ende gilt die Liste als „beim Neuesten“.
    private static let endSlack: CGFloat = 120

    /// Wer selbst scrollt, liest nach: Das Folgen ruht. Am Ende angekommen, folgt die Liste wieder; wer von einer
    /// zitierten Stelle selbst ans Ende scrollt, hat sie verlassen. Ein Sprung des Programms nimmt die Marke nie weg.
    private func settle(_ phase: ScrollPhase) {
        if phase == .interacting { byHand = true; following = false; jumpTask?.cancel() }
        guard phase == .idle else { return }
        if byHand, nearEnd, jumpTo != nil { clearJump() }
        if nearEnd, byHand || jumpTo == nil { following = true }
        byHand = false
    }

    /// Neuer Satz oder neue Wörter: ans Ende, solange die Liste folgt (auch die Zeile, die noch erkannt wird).
    private func follow(_ proxy: ScrollViewProxy) {
        guard following, jumpTo == nil else { return }
        proxy.scrollTo(Self.endID, anchor: .bottom)
    }

    private func endButton(_ proxy: ScrollViewProxy) -> some View {
        Button {
            clearJump(); following = true
            jump(to: Self.endID, anchor: .bottom, with: proxy)
        } label: {
            Label("Zum Ende", systemImage: "arrow.down").font(.subheadline.weight(.semibold))
                .foregroundStyle(VoicePalette.ink)
                .padding(.horizontal, 16).frame(minHeight: 44)
                .background(VoicePalette.brand, in: Capsule())
                .shadow(color: .black.opacity(0.25), radius: 6, y: 2)
        }
        .buttonStyle(.plain).padding(.bottom, 10)
        .accessibilityHint("Zeigt das Neueste und folgt wieder dem Gespräch")
        .accessibilityIdentifier("liveTranscriptEnd")
    }

    /// Die Liste legt Absätze erst beim Scrollen an und kennt die Lage weit entfernter Stellen vorher nur geschätzt:
    /// Ein einzelner Sprung landet in langen Transkripten zu kurz. Deshalb erst ohne Animation in die Nähe,
    /// nachsetzen, sobald die Absätze dort angelegt sind, und zum Schluss sichtbar ausrichten.
    /// Es läuft immer höchstens ein Sprung: Der neue ersetzt den alten, und vor jedem Schritt wird geprüft, ob er noch gilt.
    private func jump(to id: String, anchor: UnitPoint = .center, with proxy: ScrollViewProxy) {
        jumpTask?.cancel()
        jumpTask = Task { @MainActor in
            for _ in 0..<Self.jumpPasses {
                guard !Task.isCancelled else { return }
                proxy.scrollTo(id, anchor: anchor)
                do { try await Task.sleep(for: .milliseconds(120)) } catch { return }
            }
            guard !Task.isCancelled else { return }
            withAnimation { proxy.scrollTo(id, anchor: anchor) }
        }
    }

    private static let jumpPasses = 3

    @ViewBuilder private func lines(_ shown: [LiveSegment]) -> some View {
        let main = LiveTranscriptDisplay.mainLanguage(shown)
        ForEach(Array(shown.enumerated()), id: \.element.id) { i, s in
            if hasBreak(before: i, in: shown) { breakLabel }
            LiveSegmentRow(segment: s, badge: LiveTranscriptDisplay.badge(for: s, main: main))
                .padding(6)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 6).fill(jumpTo == s.id ? Color.yellow.opacity(0.4) : .clear))
                .id(s.id)
                .accessibilityIdentifier(jumpTo == s.id ? "liveSegmentShown" : "liveSegment")
            ForEach(markers(in: i, of: shown)) { marker in markerLabel(marker) }
        }
    }

    private var breakLabel: some View {
        Label("Unterbrechung – hier fehlt Gesprächszeit", systemImage: "pause.circle")
            .font(.caption).foregroundStyle(VoicePalette.secondaryText)
            .frame(maxWidth: .infinity, alignment: .center)
    }

    private func markerLabel(_ marker: LiveMarker) -> some View {
        let time: String = LiveMeetingScreen.clock(marker.at)
        let line: String = "Merker bei " + time + (marker.text.isEmpty ? "" : ": " + marker.text)
        return Label(line, systemImage: "flag.fill")
            .font(.caption.weight(.semibold)).foregroundStyle(VoicePalette.text)
            .accessibilityIdentifier("liveMarkerLine")
    }

    /// Ein Hinweis statt zwei übereinander: Feinfassung (falls aktiv) plus Erklärung der kursiven Zeile.
    @ViewBuilder private func legend(_ shown: [LiveSegment]) -> some View {
        let legend = "Kursiv = wird noch erkannt. Ausgewertet werden nur fertige Sätze."
        if let status = LiveTranscriptDisplay.statusText(LiveTranscriptDisplay.refinement(displayed: shown, deferredRanges: content.deferredRefinementCount)) {
            Label(status + " " + legend, systemImage: content.deferredRefinementCount > 0 ? "hourglass" : "text.magnifyingglass")
                .font(.caption).foregroundStyle(VoicePalette.secondaryText)
        } else {
            Text(legend).font(.caption).foregroundStyle(VoicePalette.secondaryText)
        }
    }

    /// Liegt zwischen dem vorigen und diesem Segment eine Pause oder Unterbrechung?
    /// `shown` ist die einmal je Darstellung berechnete Projektion, damit sie nicht je Zeile neu entsteht.
    private func hasBreak(before i: Int, in shown: [LiveSegment]) -> Bool {
        let lower = i > 0 ? shown[i - 1].start : -1
        let upper = i < shown.count ? shown[i].start : .infinity
        return content.breaks.contains { $0 > lower && $0 <= upper }
    }

    /// Merker stehen unter dem Absatz, in dessen Zeit sie fallen; vor dem ersten Absatz gesetzte unter dem ersten.
    private func markers(in i: Int, of shown: [LiveSegment]) -> [LiveMarker] {
        let lower = i == 0 ? -Double.infinity : shown[i].start
        let upper = i + 1 < shown.count ? shown[i + 1].start : Double.infinity
        return content.markers.filter { $0.at >= lower && $0.at < upper }
    }
}

/// Eine Zeile des Live-Transkripts: Zeit, Sprachkennzeichen bei abweichender Sprache, Text.
/// Vorläufige Zeilen (noch nicht von Whisper verfeinert) erscheinen gedämpft.
private struct LiveSegmentRow: View {
    let segment: LiveSegment
    let badge: String?
    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 6) {
                Text(LiveMeetingScreen.clock(segment.start)).font(.caption.monospacedDigit()).foregroundStyle(VoicePalette.secondaryText)
                if let badge {
                    Text(badge)
                        .font(.caption2.weight(.semibold))
                        .padding(.horizontal, 5).padding(.vertical, 1)
                        .overlay(Capsule().strokeBorder(VoicePalette.secondaryText.opacity(0.5)))
                        .foregroundStyle(VoicePalette.secondaryText)
                        .accessibilityLabel("Sprache " + LiveTranscriptDisplay.languageName(badge))
                }
                if !segment.refined {
                    Text("vorläufig").font(.caption2).foregroundStyle(VoicePalette.secondaryText)
                }
            }
            Text(segment.text).opacity(segment.refined ? 1 : 0.7)
        }
        .accessibilityElement(children: .combine)
    }
}
