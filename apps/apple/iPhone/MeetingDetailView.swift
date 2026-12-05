import SwiftUI
import UniformTypeIdentifiers

/// Ein Gespräch als ein Blatt (I2, lva#1137): Titel und Eckdaten, Reiterband Transkript · Meine Notizen · Protokoll,
/// darunter schwebend der Player und das Feld „Fragen“. „Kopieren“ und „Mehr“ sind Menüs in der Kopfzeile.
struct MeetingDetailView: View {
    enum Pane: Hashable { case transcript, notes, minutes }

    @ObservedObject var library: MeetingLibrary
    @ObservedObject var voice: VoiceModel
    let original: MeetingDocument

    @State private var pane: Pane
    @State private var files: [URL] = []
    @State private var originalURL: URL?
    @State private var copied = false
    @State private var exportError = false
    @State private var renaming = false
    @State private var renameText = ""
    @State private var confirmDelete = false
    @State private var showAblage = false
    @State private var showQuestions = false
    @State private var showSpeakers = false
    @State private var asked: [AskedQuestion] = []
    /// Absätze des Transkripts in derselben Auswahl und Reihenfolge, auf die sich Fragen und Belege beziehen.
    @State private var lines: [LiveSegment]
    /// Absätze eines Belegs; sie sind im Transkript markiert.
    @State private var focusIds: Set<String> = []
    @State private var transcriptChanged = false
    @State private var scrollTarget: String?
    @State private var scrollTask: Task<Void, Never>?
    @State private var scrub: Double?
    @State private var noteDraft = ""
    @State private var savingNote = false
    @State private var editingNote: MeetingNote?
    @State private var editText = ""
    @State private var notice: String?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize

    init(library: MeetingLibrary, voice: VoiceModel, original: MeetingDocument) {
        self.library = library; self.voice = voice; self.original = original
        _pane = State(initialValue: original.minutes != nil ? .minutes : .transcript)
        _lines = State(initialValue: original.questionSegments())
    }

    private var doc: MeetingDocument { library.documents.first(where: { $0.id == original.id }) ?? original }
    private var isCurrent: Bool { voice.playingRecordingId == doc.id }
    private var playing: Bool { isCurrent && !voice.recordingPlaybackPaused }
    private var position: Double { isCurrent ? voice.recordingPlaybackTime : 0 }
    private var speakers: [String] { Array(Set(lines.compactMap(\.speaker))).sorted() }
    /// Ändert sich, sobald Exportdateien neu geschrieben werden müssen.
    private var exportKey: String {
        let doc = self.doc
        var notes = 0
        for note in doc.notes { notes = notes &+ note.text.hashValue }
        let names: Int = (doc.speakerNames ?? [:]).hashValue
        let assignments: Int = (doc.speakerNameAssignments ?? [:]).hashValue
        let parts: [String] = [
            String(doc.nextOffset), String(doc.summarizedSegments ?? 0), String(doc.minutes != nil),
            String(doc.minutes?.generatedWithoutAI ?? false), String(doc.processingEvents?.count ?? 0),
            String(doc.notes.count), String(notes), String(names), String(assignments),
        ]
        return parts.joined(separator: ":")
    }

    // Der Rumpf ist in kleine Stufen geteilt; als ein Ausdruck prüft ihn der Compiler nicht in vertretbarer Zeit.
    var body: some View {
        dialogs
            .task(id: exportKey) { await prepareExports() }
            .onChange(of: doc.segments) { _, _ in lines = doc.questionSegments() }
            .onChange(of: doc.liveSegments) { _, _ in lines = doc.questionSegments() }
            .onDisappear {
                scrollTask?.cancel()
                scrollTask = nil
                scrollTarget = nil
                if voice.playingRecordingId == doc.id { voice.stopPlayback() }
            }
    }

    private static let pageTop = "meetingPageTop"

    private var page: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 12, pinnedViews: [.sectionHeaders]) {
                    top
                    Section {
                        paneContent
                        timings
                    } header: { pinnedBand }
                }
                .padding(16)
                .id(Self.pageTop)
            }
            .onChange(of: scrollTarget) { _, target in scroll(to: target, with: proxy) }
            .onChange(of: pane) { _, _ in
                // Ein neuer Reiter beginnt oben; der Sprung zu einem Zitat setzt seine Stelle selbst.
                if pane != .transcript {
                    scrollTask?.cancel()
                    scrollTask = nil
                    scrollTarget = nil
                }
                if scrollTarget == nil { proxy.scrollTo(Self.pageTop, anchor: .top) }
            }
        }
    }

    /// Das Reiterband bleibt beim Scrollen oben stehen, damit der Wechsel auch mitten im Transkript erreichbar ist.
    /// Die Fläche dahinter deckt, sonst scheint der Inhalt durch.
    private var pinnedBand: some View {
        paneBand
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity)
            .background { VoicePalette.background.padding(.horizontal, -16) }
    }

    @MainActor private func scroll(to target: String?, with proxy: ScrollViewProxy) {
        scrollTask?.cancel()
        scrollTask = nil
        guard let target, pane == .transcript else { return }
        scrollTask = Task { @MainActor in
            do {
                // Erst nach dem Wechsel des Reiters stehen die Absätze im Baum.
                try await Task.sleep(for: .milliseconds(200))
                // Die Liste legt Absätze erst beim Scrollen an, ein einzelner Sprung landet bei fernen Stellen zu kurz.
                for _ in 0..<3 {
                    guard !Task.isCancelled, scrollTarget == target, pane == .transcript else { return }
                    proxy.scrollTo(target, anchor: .center)
                    try await Task.sleep(for: .milliseconds(120))
                }
                guard !Task.isCancelled, scrollTarget == target, pane == .transcript else { return }
                withAnimation { proxy.scrollTo(target, anchor: .center) }
                if scrollTarget == target {
                    scrollTarget = nil
                    scrollTask = nil
                }
            } catch { return }
        }
    }

    @ViewBuilder private var top: some View {
        MeetingHeader(doc: doc)
        if exportError {
            Text("Export konnte nicht vorbereitet werden.").font(.caption).foregroundStyle(VoicePalette.secondaryText)
        }
        statusLine
        ProcessingDisclosure(events: doc.processingEvents ?? [])
    }

    private var paneOptions: some View {
        Picker("Ansicht", selection: $pane) {
            Text("Transkript").tag(Pane.transcript)
            Text("Meine Notizen").tag(Pane.notes)
            Text("Protokoll").tag(Pane.minutes)
        }
    }

    /// Das Segmentband des Systems wächst nicht mit der Schrift. Bei den Bedienungshilfen-Größen
    /// steht deshalb ein Menü mit dem gewählten Reiter in voller Schriftgröße.
    @ViewBuilder private var paneBand: some View {
        if typeSize.isAccessibilitySize {
            paneOptions.pickerStyle(.menu).tint(VoicePalette.text)
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                .padding(.horizontal, 8)
                .background(MeetingField.fill, in: RoundedRectangle(cornerRadius: 12))
                .overlay(RoundedRectangle(cornerRadius: 12).stroke(MeetingField.border, lineWidth: 1))
                .accessibilityIdentifier("meetingPane")
        } else {
            paneOptions.pickerStyle(.segmented).accessibilityIdentifier("meetingPane")
        }
    }

    @ViewBuilder private var paneContent: some View {
        switch pane {
        case .transcript: transcript
        case .notes: notes
        case .minutes: analysis
        }
    }

    private static let timingRows: [(key: String, label: String)] = [
        (key: "import", label: "Import"), (key: "audio", label: "Audiospur"),
        (key: "stt", label: "Transkription"), (key: "minutes", label: "Auswertung"),
    ]

    private func timingText(_ key: String) -> String {
        let milliseconds: Double = doc.timings?[key] ?? 0
        return String(format: "%.1f s", milliseconds / 1000)
    }

    private var timings: some View {
        DisclosureGroup("Verarbeitungszeiten") {
            ForEach(Self.timingRows, id: \.key) { row in
                LabeledContent(row.label, value: timingText(row.key))
            }
            .font(.caption)
        }
        .font(.subheadline).voiceCard()
    }

    private var framed: some View {
        page
            .background(VoicePalette.background)
            .safeAreaInset(edge: .top, spacing: 0) { topCover }
            .safeAreaInset(edge: .bottom, spacing: 0) { floating }
            .navigationTitle("").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    AblageButton(shown: $showAblage)
                    copyMenu
                    manageMenu
                }
            }
            .navigationDestination(isPresented: $showAblage) { AblageStart() }
    }

    /// Deckt den Bereich hinter Statusleiste und Kopfknöpfen. Sonst scheint der Text über dem
    /// angehefteten Reiterband durch und stört bei großer Schrift Uhrzeit und Zurück-Knopf.
    private var topCover: some View {
        Color.clear.frame(height: 1)
            .background { VoicePalette.background.ignoresSafeArea(edges: .top) }
            .allowsHitTesting(false).accessibilityHidden(true)
    }

    private var sheets: some View {
        framed
            .sheet(isPresented: $showQuestions) {
                MeetingQuestionSheet(library: library, doc: doc, asked: $asked) { answer, index in jump(answer, index) }
            }
            .sheet(isPresented: $showSpeakers) { SpeakerNamesSheet(library: library, doc: doc, speakers: speakers) }
    }

    private var editingNoteShown: Binding<Bool> {
        Binding(get: { editingNote != nil }, set: { shown in if !shown { editingNote = nil } })
    }

    private var noticeShown: Binding<Bool> {
        Binding(get: { notice != nil }, set: { shown in if !shown { notice = nil } })
    }

    private var alerts: some View {
        sheets
            .alert("Besprechung umbenennen", isPresented: $renaming) {
                TextField("Titel", text: $renameText)
                Button("Abbrechen", role: .cancel) {}
                Button("Sichern") { rename() }
            } message: { Text("Leer lassen für den automatischen Titel.") }
            .alert("Notiz bearbeiten", isPresented: editingNoteShown) {
                TextField("Notiz", text: $editText)
                Button("Abbrechen", role: .cancel) {}
                Button("Sichern") { saveEdit() }
            }
            .alert("Hinweis", isPresented: noticeShown) {
                Button("OK", role: .cancel) {}
            } message: { Text(notice ?? "") }
    }

    private var deleteTitle: String { "„\(MeetingListing.title(doc))“ löschen?" }

    private var dialogs: some View {
        alerts
            .confirmationDialog(deleteTitle, isPresented: $confirmDelete, titleVisibility: .visible) {
                Button("Löschen", role: .destructive) { remove() }
            } message: {
                Text("Original, Transkript und Protokoll werden vom iPhone entfernt. Das lässt sich nicht rückgängig machen.")
            }
    }

    private func rename() {
        let id = doc.id, text = renameText
        Task { await library.rename(id, to: text) }
    }

    private func remove() {
        let id = doc.id
        dismiss()
        Task { await library.delete(id) }
    }

    // MARK: Kopfzeile

    private var copyMenu: some View {
        Menu {
            Button("Alles", systemImage: "doc.on.doc") { copy(MeetingExport.text(doc), html: true) }
            Button("Transkript", systemImage: "text.alignleft") { copy(transcriptText, html: false) }
            if let tasks = tasksText { Button("Aufgaben", systemImage: "checklist") { copy(tasks, html: false) } }
        } label: {
            Label(copied ? "Kopiert" : "Kopieren", systemImage: copied ? "checkmark" : "doc.on.doc")
        }
        .accessibilityIdentifier("meetingCopy")
    }

    private var manageMenu: some View {
        Menu {
            Button("Umbenennen", systemImage: "pencil") {
                renameText = doc.titleIsUser == true ? (doc.title ?? "") : MeetingListing.title(doc); renaming = true
            }
            if !speakers.isEmpty { Button("Sprecher benennen", systemImage: "person.2") { showSpeakers = true } }
            Menu("Teilen", systemImage: "square.and.arrow.up") {
                ForEach(files, id: \.self) { file in ShareLink(file.pathExtension.uppercased(), item: file) }
                if let originalURL { ShareLink("Originaldatei", item: originalURL) }
            }.disabled(files.isEmpty)
            Button("Löschen", systemImage: "trash", role: .destructive) { confirmDelete = true }
        } label: {
            Label("Mehr", systemImage: "ellipsis.circle")
        }
        .accessibilityIdentifier("meetingManage")
    }

    private var transcriptText: String {
        lines.map { item in
            let speaker: String = item.speaker.map { "[\(speakerName($0))] " } ?? ""
            let text: String = item.text.trimmingCharacters(in: .whitespacesAndNewlines)
            return "\(Self.clock(item.start)) \(speaker)\(text)"
        }.joined(separator: "\n")
    }

    /// Name eines Sprechers, wie er auch im Export steht: die eigene Zuordnung, sonst das Kürzel.
    private func speakerName(_ speaker: String) -> String { doc.verifiedSpeakerName(for: speaker) ?? speaker }

    private func segmentLabel(_ item: LiveSegment) -> String {
        guard let speaker = item.speaker else { return Self.clock(item.start) }
        return "\(speakerName(speaker)), \(Self.clock(item.start))"
    }

    private var tasksText: String? {
        guard let tasks = doc.minutes?.tasks, !tasks.isEmpty else { return nil }
        let rows: [String] = tasks.map { task in
            let assignee: String = task.assignee ?? "Zuständig: offen"
            let due: String = task.due ?? "Termin: offen"
            return "– \(task.text) · \(assignee) · \(due)"
        }
        return rows.joined(separator: "\n")
    }

    private func copy(_ text: String, html: Bool) {
        var item: [String: Any] = [UTType.utf8PlainText.identifier: text]
        if html { item[UTType.html.identifier] = Data(MeetingExport.html(text).utf8) }
        UIPasteboard.general.items = [item]
        copied = true
    }

    // MARK: Statuszeile

    @ViewBuilder private var statusLine: some View {
        if library.running == doc.id {
            HStack(spacing: 10) {
                ProgressView()
                Text(library.status).font(.footnote).frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, 12).padding(.vertical, 10)
            .background(VoicePalette.brand.opacity(0.18), in: RoundedRectangle(cornerRadius: 10))
            .accessibilityElement(children: .combine).accessibilityIdentifier("meetingStatus")
        }
    }

    // MARK: Transkript

    @ViewBuilder private var transcript: some View {
        if lines.isEmpty { Text("gespeichert – Verarbeitung folgt").foregroundStyle(VoicePalette.secondaryText) }
        if transcriptChanged, !focusIds.isEmpty {
            Text("Das Transkript wurde seit dieser Antwort überarbeitet. Die Stelle ist über die Zeit zugeordnet.")
                .font(.caption).foregroundStyle(VoicePalette.secondaryText)
        }
        ForEach(lines, id: \.id) { item in segmentRow(item).id(item.id) }
        Text("Keine belegte Sprecherzuordnung: Für gemischte Aufnahmen werden keine Redeanteile geschätzt.").font(.caption).foregroundStyle(VoicePalette.secondaryText)
    }

    /// Solange ein Zitat markiert ist, zeigt die Marke nur diese Stelle; sonst folgt sie der Wiedergabe.
    private func active(_ item: LiveSegment) -> Bool {
        if !focusIds.isEmpty { return focusIds.contains(item.id) }
        return isCurrent && position >= item.start && position < item.end
    }

    private func segmentRow(_ item: LiveSegment) -> some View {
        let marked = active(item)
        return VStack(alignment: .leading, spacing: 2) {
            Button { focusIds = []; play(at: item.start) } label: {
                HStack(spacing: 8) {
                    if let speaker = item.speaker {
                        Text(speakerName(speaker)).font(.caption.weight(.semibold))
                    }
                    Text(Self.clock(item.start)).font(.caption.monospacedDigit()).foregroundStyle(VoicePalette.secondaryText)
                    if originalURL != nil { Image(systemName: "play.fill").font(.caption2).foregroundStyle(VoicePalette.secondaryText).accessibilityHidden(true) }
                }
                .frame(minHeight: 44, alignment: .leading).contentShape(Rectangle())
            }
            .buttonStyle(.plain).disabled(originalURL == nil)
            .accessibilityLabel(segmentLabel(item))
            .accessibilityHint("Spielt das Original ab dieser Stelle")
            Text(item.text).textSelection(.enabled)
        }
        .padding(.horizontal, 10).padding(.bottom, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(marked ? VoicePalette.brand.opacity(0.18) : Color.clear, in: RoundedRectangle(cornerRadius: 10))
        .overlay(alignment: .leading) {
            if marked { RoundedRectangle(cornerRadius: 1.5).fill(VoicePalette.accent).frame(width: 3).padding(.vertical, 6) }
        }
        .accessibilityIdentifier(focusIds.contains(item.id) ? "meetingSegmentCited" : "meetingSegment")
    }

    // MARK: Meine Notizen

    private var sortedNotes: [MeetingNote] {
        doc.notes.sorted { a, b in
            switch (a.second, b.second) {
            case let (x?, y?): return x == y ? a.createdAt < b.createdAt : x < y
            case (.some, .none): return true
            case (.none, .some): return false
            case (.none, .none): return a.createdAt < b.createdAt
            }
        }
    }

    @ViewBuilder private var notes: some View {
        HStack(alignment: .bottom, spacing: 8) {
            TextField(typeSize.isAccessibilitySize ? "Notiz …" : "Notiz schreiben …", text: $noteDraft, axis: .vertical)
                .lineLimit(1...4).meetingField()
                .accessibilityLabel("Notiz schreiben").accessibilityIdentifier("meetingNoteField")
            Button { addNote() } label: {
                Image(systemName: "arrow.up.circle.fill").font(.title2).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
            }
            .tint(VoicePalette.accent)
            .disabled(savingNote || noteDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            .accessibilityLabel("Notiz sichern").accessibilityIdentifier("meetingNoteAdd")
        }
        if isCurrent {
            Text("Die Notiz wird bei \(Self.clock(position)) eingeordnet.").font(.caption).foregroundStyle(VoicePalette.secondaryText)
        }
        if doc.notes.isEmpty {
            Text("Noch keine Notizen. Was du hier schreibst, bleibt bei diesem Gespräch.").foregroundStyle(VoicePalette.secondaryText)
        }
        ForEach(sortedNotes) { note in noteRow(note) }
    }

    private func noteRow(_ note: MeetingNote) -> some View {
        HStack(alignment: .top, spacing: 10) {
            if let second = note.second {
                Button { focusIds = []; play(at: second) } label: {
                    Text(Self.clock(second)).font(.caption.weight(.semibold).monospacedDigit())
                        .padding(.horizontal, 8).frame(minWidth: 44, minHeight: 44)
                        .background(VoicePalette.border, in: RoundedRectangle(cornerRadius: 8))
                }
                .buttonStyle(.plain).disabled(originalURL == nil)
                .accessibilityLabel("Stelle \(Self.clock(second))").accessibilityHint("Spielt das Original ab dieser Stelle")
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(note.text).textSelection(.enabled)
                if note.second == nil {
                    Text(note.createdAt, format: .dateTime.day().month().hour().minute())
                        .font(.caption).foregroundStyle(VoicePalette.secondaryText)
                }
            }
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            Menu {
                Button("Bearbeiten", systemImage: "pencil") { editText = note.text; editingNote = note }
                Button("Löschen", systemImage: "trash", role: .destructive) { deleteNote(note) }
            } label: {
                Image(systemName: "ellipsis").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
            }
            .accessibilityLabel("Notiz verwalten")
        }
        .accessibilityIdentifier("meetingNote")
    }

    private func addNote() {
        let text = noteDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !savingNote else { return }
        let second: Double? = isCurrent ? min(max(0, position), doc.duration) : nil
        let id = doc.id
        // Das Feld wird sofort frei: Was während des Sicherns getippt wird, bleibt stehen. Ein zweiter Tipp sichert nicht doppelt.
        savingNote = true; noteDraft = ""
        Task { @MainActor in
            defer { savingNote = false }
            do { try await library.addNote(id, text: text, at: second) }
            catch {
                let typed = noteDraft.trimmingCharacters(in: .whitespacesAndNewlines)
                noteDraft = typed.isEmpty ? text : text + "\n" + noteDraft
                notice = "Die Notiz konnte nicht gesichert werden. Der Text steht wieder im Feld."
            }
        }
    }

    private func saveEdit() {
        guard let note = editingNote else { return }
        let text = editText.trimmingCharacters(in: .whitespacesAndNewlines), id = doc.id
        editingNote = nil
        guard !text.isEmpty else { return }
        Task { @MainActor in
            do { try await library.updateNote(id, noteId: note.id, text: text) }
            catch { notice = "Die Notiz konnte nicht geändert werden." }
        }
    }

    private func deleteNote(_ note: MeetingNote) {
        let id = doc.id
        Task { @MainActor in
            do { try await library.deleteNote(id, noteId: note.id) }
            catch { notice = "Die Notiz konnte nicht gelöscht werden." }
        }
    }

    // MARK: Protokoll

    @ViewBuilder private var analysis: some View {
        if let report = doc.minutes {
            if report.generatedWithoutAI {
                MeetingSection("Ohne KI erstellt") {
                    Text(report.fallbackReason ?? "Regelbasiertes Protokoll aus dem Transkript.")
                    FallbackMinutesAction(library: library, doc: doc)
                    ForEach(Array((report.sectionOutline ?? []).enumerated()), id: \.offset) { _, entry in
                        if let segment = doc.minutesSegments().first(where: { $0.id == entry.segmentId }) {
                            Text("\(MinutesSection.timestamp(entry.start))–\(MinutesSection.timestamp(entry.end))").font(.caption)
                            Text(segment.text).textSelection(.enabled)
                        }
                    }
                }
            }
            ForEach(Array((report.skippedSections ?? []).enumerated()), id: \.offset) { _, section in
                Text(section.message).foregroundStyle(VoicePalette.secondaryText).voiceCard()
            }
            if !report.generatedWithoutAI || !report.summary.isEmpty {
                MeetingSection("Zusammenfassung") { Text(report.summary.isEmpty ? "Keine belegte Kurzfassung verfügbar." : report.summary).textSelection(.enabled) }
            }
            if !report.scope.isEmpty && !report.summary.contains(report.scope) {
                MeetingSection("Kontext") { Text(report.scope).textSelection(.enabled) }
            }
            if !report.decisions.isEmpty {
                MeetingSection("Entscheidungen") { ForEach(Array(report.decisions.enumerated()), id: \.offset) { _, item in Text(item.text + (item.context.isEmpty ? "" : "\n" + item.context)).textSelection(.enabled) } }
            }
            if !report.tasks.isEmpty {
                MeetingSection("Aufgaben") { ForEach(Array(report.tasks.enumerated()), id: \.offset) { _, item in
                    VStack(alignment: .leading, spacing: 4) {
                        Text(item.text).textSelection(.enabled)
                        Text("\(item.assignee ?? "Zuständig: offen") · \(item.due ?? "Termin: offen")").font(.caption).foregroundStyle(VoicePalette.secondaryText)
                    }
                } }
            }
            if !report.next_steps.isEmpty {
                MeetingSection("Nächste Schritte") { ForEach(Array(report.next_steps.enumerated()), id: \.offset) { _, item in Text(item.text + (item.owner.map { " · " + $0 } ?? "")).textSelection(.enabled) } }
            }
            if !report.follow_ups.isEmpty {
                MeetingSection("Handlungsempfehlungen") { ForEach(Array(report.follow_ups.enumerated()), id: \.offset) { _, item in
                    VStack(alignment: .leading, spacing: 4) {
                        Text(item.text).textSelection(.enabled)
                        Text("Bezug: " + item.reason).font(.caption).foregroundStyle(VoicePalette.secondaryText).textSelection(.enabled)
                    }
                } }
            }
            if !report.open_questions.isEmpty {
                MeetingSection("Offene Fragen") { ForEach(Array(report.open_questions.enumerated()), id: \.offset) { _, item in Text(item.text).textSelection(.enabled) } }
            }
            Text("Aus belegten Originalstellen erstellt. Handlungsempfehlungen sind Vorschläge. Das Transkript bleibt zur Prüfung erhalten.").font(.caption).foregroundStyle(VoicePalette.secondaryText)
        } else if doc.requiresMinutesConsent {
            Text("Einwilligungsnachweis fehlt. Vorhandene Teilauswertungen bleiben erhalten; keine neue KI-Auswertung.")
                .foregroundStyle(VoicePalette.secondaryText).voiceCard()
            ForEach(Array((doc.summaryParts ?? []).enumerated()), id: \.offset) { _, part in
                MeetingSection("Gespeicherte Teilauswertung") { Text(part.summary).textSelection(.enabled) }
            }
        } else { Text("gespeichert – Verarbeitung folgt").foregroundStyle(VoicePalette.secondaryText).voiceCard() }
    }

    // MARK: Player und Fragen

    /// Player und Fragen stehen auf einer eigenen Fläche über dem Inhalt. Sie reicht bis unter die Reiterleiste,
    /// damit kein Text zwischen den Leisten durchscheint. Bei großer Schrift sitzt „Fragen“ als Knopf im Player,
    /// damit die Leisten zusammen nur zwei Zeilen brauchen.
    private var floating: some View {
        VStack(spacing: 8) {
            if originalURL != nil { playerBar }
            if originalURL == nil || !typeSize.isAccessibilitySize { askField }
        }
        .padding(.horizontal, 16).padding(.top, Self.floatingFade).padding(.bottom, 8)
        .background { floatingBackdrop }
    }

    /// Deckend ab der Oberkante der ersten Leiste; nur der Streifen darüber (so hoch wie der obere Abstand) blendet aus.
    /// Ein Verlauf über die ganze Fläche würde bis in die Leisten reichen, weil die Fläche unter die Reiterleiste wächst.
    private var floatingBackdrop: some View {
        VStack(spacing: 0) {
            LinearGradient(colors: [VoicePalette.background.opacity(0), VoicePalette.background],
                           startPoint: .top, endPoint: .bottom)
                .frame(height: Self.floatingFade)
            VoicePalette.background
        }
        .ignoresSafeArea(edges: .bottom)
        .accessibilityHidden(true)
    }

    private static let floatingFade: CGFloat = 18

    private var askField: some View {
        Button { showQuestions = true } label: {
            HStack(spacing: 8) {
                Image(systemName: "sparkles").accessibilityHidden(true)
                Text(typeSize.isAccessibilitySize ? "Fragen …" : "Frage zu diesem Gespräch …").lineLimit(1)
                Spacer(minLength: 0)
            }
            .foregroundStyle(VoicePalette.secondaryText)
            .padding(.horizontal, 16).frame(minHeight: 46)
            .background(MeetingField.bar, in: Capsule())
            .overlay(Capsule().stroke(VoicePalette.border, lineWidth: 1))
        }
        .buttonStyle(.plain).disabled(lines.isEmpty)
        .accessibilityLabel("Frage zu diesem Gespräch stellen").accessibilityIdentifier("meetingAsk")
    }

    /// „Fragen“ als Knopf in der Player-Zeile; nur bei den Bedienungshilfen-Größen.
    private var askButton: some View {
        Button { showQuestions = true } label: {
            Image(systemName: "sparkles").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
        }
        .disabled(lines.isEmpty)
        .accessibilityLabel("Frage zu diesem Gespräch stellen").accessibilityIdentifier("meetingAsk")
    }

    /// Bei großer Schrift bricht die Leiste um: oben Bedienung, Zeiten und „Fragen“, darunter der Regler in voller Breite.
    @ViewBuilder private var playerBar: some View {
        Group {
            if typeSize.isAccessibilitySize {
                VStack(spacing: 0) {
                    HStack(spacing: 4) {
                        playButton
                        Text("\(Self.clock(scrub ?? position)) / \(Self.clock(doc.duration))")
                            .font(.caption.monospacedDigit()).lineLimit(1).minimumScaleFactor(0.5)
                            .accessibilityHidden(true)
                        Spacer(minLength: 0)
                        rateMenu
                        askButton
                    }
                    positionSlider.padding(.horizontal, 8).padding(.bottom, 6)
                }
            } else {
                HStack(spacing: 8) {
                    playButton
                    Text(Self.clock(scrub ?? position)).font(.caption.monospacedDigit()).accessibilityHidden(true)
                    positionSlider
                    Text(Self.clock(doc.duration)).font(.caption.monospacedDigit()).accessibilityHidden(true)
                    rateMenu
                }
            }
        }
        .padding(.horizontal, 8)
        .background(MeetingField.bar, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 24, style: .continuous).stroke(VoicePalette.border, lineWidth: 1))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("meetingPlayer")
    }

    private var playButton: some View {
        Button { togglePlay() } label: {
            Image(systemName: playing ? "pause.fill" : "play.fill").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
        }
        .accessibilityLabel(playing ? "Pause" : "Abspielen").accessibilityIdentifier("meetingPlay")
    }

    private var positionSlider: some View {
        Slider(value: Binding(get: { scrub ?? position }, set: { value in
            scrub = value
            if isCurrent { voice.seekOriginalPlayback(to: value) }
        }), in: 0...max(doc.duration, 1), onEditingChanged: { editing in
            guard !editing, let value = scrub else { return }
            if !isCurrent { play(at: value) }
            scrub = nil
        })
        .tint(VoicePalette.accent)
        .accessibilityLabel("Position")
        .accessibilityValue("\(Self.clock(scrub ?? position)) von \(Self.clock(doc.duration))")
    }

    private var rateMenu: some View {
        Menu {
            ForEach([0.75, 1.0, 1.25, 1.5, 2.0], id: \.self) { rate in
                Button(Self.rateLabel(rate)) { voice.setOriginalPlaybackRate(rate) }
            }
        } label: {
            Text(Self.rateLabel(voice.recordingPlaybackRate)).font(.caption.weight(.semibold).monospacedDigit())
                .lineLimit(1).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
        }
        .accessibilityLabel("Tempo").accessibilityValue(Self.rateLabel(voice.recordingPlaybackRate))
    }

    private func togglePlay() {
        if isCurrent { voice.toggleOriginalPlayback(doc.id) } else { play(at: 0) }
    }

    private func play(at second: Double) {
        guard let originalURL else { return }
        voice.playMeetingOriginal(doc.id, url: originalURL, at: second)
        if voice.playingRecordingId == doc.id, voice.recordingPlaybackPaused { voice.toggleOriginalPlayback(doc.id) }
    }

    /// Springt zum Beleg einer Antwort: Reiter Transkript, Stelle markieren und abspielen.
    private func jump(_ answer: MeetingAnswer, _ index: Int) {
        do {
            let target = try answer.resolveEvidence(index, in: doc)
            // Der Sprung liefert die Absätze selbst; Anzeige und Beleg teilen sich dieselbe Segmentbasis.
            lines = doc.questionSegments()
            let shown = Set(lines.map(\.id))
            let ids = target.segmentIds.filter { shown.contains($0) }
            guard let first = ids.first else { throw VoiceError.invalid }
            focusIds = Set(ids)
            transcriptChanged = target.transcriptChanged
            pane = .transcript
            scrollTarget = first
            play(at: target.second)
        } catch { notice = "Diese Stelle ist im Transkript nicht mehr auffindbar." }
    }

    static func clock(_ seconds: Double) -> String {
        let total = Int(max(0, seconds.isFinite ? seconds : 0))
        let hours = total / 3600, minutes = (total % 3600) / 60, rest = total % 60
        return hours > 0 ? String(format: "%d:%02d:%02d", hours, minutes, rest) : String(format: "%d:%02d", minutes, rest)
    }

    static func rateLabel(_ rate: Double) -> String {
        rate.formatted(.number.precision(.fractionLength(0...2))) + "×"
    }

    private func prepareExports() async {
        copied = false; files = []; exportError = false
        do {
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent("export-" + doc.id.uuidString)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let text = MeetingExport.text(doc)
            // Erkannte Sprechernamen sind nur Vorschläge und verlassen das Gerät in keinem Exportformat.
            var exported = doc
            exported.suggestedSpeakerNames = nil
            let values: [(String, Data)] = [("txt", Data(text.utf8)), ("html", Data(MeetingExport.html(text).utf8)), ("srt", Data(MeetingExport.srt(doc.segments).utf8)), ("json", try JSONEncoder().encode(exported))]
            var result: [URL] = []
            for (ext, data) in values {
                let url = folder.appendingPathComponent("Ergebnisse." + ext)
                try data.write(to: url, options: .atomic); result.append(url)
            }
            let original = try await library.original(doc.id)
            try Task.checkCancellation()
            originalURL = original; files = result; exportError = false
        } catch { if !Task.isCancelled { exportError = true } }
    }
}

/// Eingabefelder und Leisten des Gesprächsblatts: leichte Fläche und eine Kante, die sich hell wie dunkel mit
/// mindestens 3:1 abhebt. Gerechnet mit 60 % Textfarbe: hell 3,99:1 gegen den Hintergrund und 3,57:1 gegen die
/// Feldfläche, dunkel 6,35:1 und 5,70:1.
enum MeetingField {
    static var border: Color { VoicePalette.text.opacity(0.6) }
    static var fill: Color { VoicePalette.text.opacity(0.06) }
    /// Fläche der schwebenden Leisten (Player, Fragen) auf dem deckenden Hintergrund.
    static var bar: Color { VoicePalette.text.opacity(0.08) }
}

private extension View {
    func meetingField() -> some View {
        self.padding(.horizontal, 12).padding(.vertical, 11)
            .background(MeetingField.fill, in: RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).stroke(MeetingField.border, lineWidth: 1))
    }
}

/// Eine gestellte Frage mit Antwort oder Fehlertext; bleibt nur, solange das Gespräch geöffnet ist.
struct AskedQuestion: Identifiable {
    let id = UUID()
    let question: String
    var answer: MeetingAnswer?
    var error: String?
}

/// Blatt „Fragen“: Antworten zitieren ihre Stellen; ein Tipp springt im Transkript dorthin.
private struct MeetingQuestionSheet: View {
    @ObservedObject var library: MeetingLibrary
    let doc: MeetingDocument
    @Binding var asked: [AskedQuestion]
    let jump: (MeetingAnswer, Int) -> Void
    @State private var draft = ""
    @State private var busy = false
    @State private var running: Task<Void, Never>?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        NavigationStack {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 16) {
                    if asked.isEmpty && !busy {
                        Text("Stelle eine Frage zu diesem Gespräch. Die Antwort zitiert die Stellen im Transkript, auf die sie sich stützt. Von dort springst du ins Original.")
                            .foregroundStyle(VoicePalette.secondaryText)
                    }
                    if busy {
                        HStack(spacing: 10) { ProgressView(); Text("Antwort wird erstellt …") }
                            .accessibilityElement(children: .combine)
                    }
                    ForEach(asked) { item in card(item) }
                }.padding(16)
            }
            .background(VoicePalette.background)
            .safeAreaInset(edge: .bottom, spacing: 0) { input }
            .navigationTitle("Fragen").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Fertig") { dismiss() } } }
            .task { probe() }
        }
        .onDisappear { running?.cancel() }
    }

    /// Nur für Simulatorbilder und UI-Tests (`--meeting-answer-probe`): eine Antwort mit einer zitierten und einer
    /// unzitierten Aussage, ohne Modellaufruf. Gilt ausschließlich für die synthetische TEST-Datei, die derselbe
    /// Start über `--meeting-import-probe` übernimmt, und läuft wie jede Modellantwort durch
    /// `MeetingQuestions.validate`: Ohne Einwilligung oder mit falschem Zitat bleibt die Aussage unzitiert.
    /// Scheitert die Probe, steht der Grund als „Probe-Fehler“ im Blatt, damit ein roter UI-Test ihn nennt.
    private func probe() {
        #if DEBUG
        let args = ProcessInfo.processInfo.arguments
        guard asked.isEmpty, args.contains("--meeting-answer-probe") else { return }
        let question = "Probe: Was wurde besprochen?"
        do {
            asked = [AskedQuestion(question: question, answer: try probeAnswer(args), error: nil)]
        } catch let failure as ProbeFailure {
            asked = [AskedQuestion(question: question, answer: nil, error: "Probe-Fehler: " + failure.reason)]
        } catch {
            asked = [AskedQuestion(question: question, answer: nil, error: "Probe-Fehler: Prüfung abgelehnt (\(type(of: error)))")]
        }
        #endif
    }

    #if DEBUG
    private struct ProbeFailure: Error { let reason: String }
    private struct ProbeClaim: Encodable { let text: String; let evidence: [MeetingAnswer.Evidence] }
    private struct ProbeReply: Encodable { let claims: [ProbeClaim]; let calculation: String }

    /// Gründe nennen nie Inhalte oder Namen eines Gesprächs, nur Zustände.
    private func probeAnswer(_ args: [String]) throws -> MeetingAnswer {
        guard let index = args.firstIndex(of: "--meeting-import-probe"), args.indices.contains(index + 1) else {
            throw ProbeFailure(reason: "Startargument --meeting-import-probe fehlt")
        }
        guard doc.originalName.hasPrefix("TEST-"), doc.originalName == args[index + 1] else {
            throw ProbeFailure(reason: "geöffnet ist nicht die TEST-Datei dieses Starts")
        }
        let segments = doc.questionSegments()
        guard let first = (args.contains("--meeting-detail-probe") ? segments.last : segments.first) else {
            throw ProbeFailure(reason: "keine Absätze (\(doc.segments.count) im Dokument)")
        }
        guard let version = try? doc.transcriptVersion() else {
            throw ProbeFailure(reason: "Transkriptfassung nicht bestimmbar")
        }
        let quote: String = first.text.split(separator: " ").prefix(6).joined(separator: " ")
        let evidence = MeetingAnswer.Evidence(segmentId: first.id, start: first.start, end: first.end,
                                              speaker: first.speaker, quote: quote, transcriptVersion: version)
        let reply = ProbeReply(claims: [
            ProbeClaim(text: "Probe: Diese Aussage hat ein Zitat.", evidence: [evidence]),
            ProbeClaim(text: "Probe: Diese Aussage hat kein Zitat.", evidence: []),
        ], calculation: "")
        let data = try JSONEncoder().encode(reply)
        let answer = try MeetingQuestions.validate(data, document: doc)
        guard answer.claims.first?.cited == true else {
            let consent: String = doc.consent == nil ? "ohne" : "mit"
            throw ProbeFailure(reason: "Zitat nicht anerkannt (Dokument \(consent) Einwilligungsnachweis, Dauer \(doc.duration), Absatz \(first.start)–\(first.end))")
        }
        return answer
    }
    #endif

    private var input: some View {
        HStack(alignment: .bottom, spacing: 8) {
            TextField(typeSize.isAccessibilitySize ? "Frage …" : "Frage zu diesem Gespräch …", text: $draft, axis: .vertical)
                .lineLimit(1...4).meetingField()
                .submitLabel(.send).onSubmit { ask() }
                .accessibilityLabel("Frage zu diesem Gespräch").accessibilityIdentifier("meetingQuestionField")
            Button { ask() } label: {
                Image(systemName: "arrow.up.circle.fill").font(.title2).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
            }
            .tint(VoicePalette.accent)
            .disabled(busy || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            .accessibilityLabel("Frage stellen").accessibilityIdentifier("meetingQuestionSend")
        }
        .padding(.horizontal, 16).padding(.vertical, 8)
        // Deckend, damit die Antworten nicht durch das Feld scheinen.
        .background { VoicePalette.background.ignoresSafeArea(edges: .bottom) }
    }

    private func card(_ item: AskedQuestion) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(item.question).font(.headline)
            if let error = item.error { Text(error).foregroundStyle(VoicePalette.danger) }
            if let answer = item.answer {
                if answer.unsupported {
                    Label("Keine Aussage dieser Antwort ist durch ein Zitat aus dem Transkript gestützt.", systemImage: "exclamationmark.triangle")
                        .font(.caption).foregroundStyle(VoicePalette.secondaryText)
                        .accessibilityIdentifier("meetingAnswerUncited")
                }
                ForEach(claims(answer), id: \.number) { entry in claim(entry, in: answer) }
                if !answer.claims.isEmpty {
                    Text("„Zitiert“ heißt: Die Stelle steht wörtlich im Transkript. Ob die Aussage stimmt, hörst du im Original.")
                        .font(.caption).foregroundStyle(VoicePalette.secondaryText)
                }
                if !answer.calculation.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    Text("Erläuterung des Modells, nicht geprüft: " + answer.calculation)
                        .font(.caption).foregroundStyle(VoicePalette.secondaryText)
                }
            }
        }
        .voiceCard()
    }

    /// Eine Aussage mit ihrer Nummer und der Position ihres ersten Belegs in `answer.evidence`;
    /// der Sprung arbeitet auf dieser flachen Liste.
    private struct CitedClaim {
        let number: Int
        let claim: MeetingAnswer.Claim
        let offset: Int
    }

    private func claims(_ answer: MeetingAnswer) -> [CitedClaim] {
        var offset = 0
        var result: [CitedClaim] = []
        for (number, claim) in answer.claims.enumerated() {
            result.append(CitedClaim(number: number, claim: claim, offset: offset))
            offset += claim.evidence.count
        }
        return result
    }

    @ViewBuilder
    private func claim(_ entry: CitedClaim, in answer: MeetingAnswer) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(entry.claim.text).textSelection(.enabled)
            if entry.claim.cited {
                Label(entry.claim.evidence.count == 1 ? "Zitiert · 1 Stelle" : "Zitiert · \(entry.claim.evidence.count) Stellen",
                      systemImage: "quote.opening")
                    .font(.caption.weight(.semibold)).foregroundStyle(VoicePalette.secondaryText)
                    .accessibilityIdentifier("meetingClaimCited")
            } else {
                Label("Ohne Zitat aus dem Transkript", systemImage: "questionmark.circle")
                    .font(.caption).foregroundStyle(VoicePalette.secondaryText)
                    .accessibilityIdentifier("meetingClaimUncited")
            }
            ForEach(Array(entry.claim.evidence.enumerated()), id: \.offset) { index, evidence in
                Button { jump(answer, entry.offset + index); dismiss() } label: {
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: "play.circle").font(.title3).accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 2) {
                            // Bei großer Schrift ungekürzt: Drei Zeilen fassen dort nur wenige Wörter.
                            Text("„" + evidence.quote + "“").lineLimit(typeSize.isAccessibilitySize ? nil : 3)
                                .multilineTextAlignment(.leading)
                            Text(caption(evidence)).font(.caption).foregroundStyle(VoicePalette.secondaryText)
                        }
                        Spacer(minLength: 0)
                    }
                    .frame(minHeight: 44).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityHint("Springt im Transkript zu dieser Stelle und spielt das Original")
                .accessibilityIdentifier("meetingEvidence")
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func caption(_ evidence: MeetingAnswer.Evidence) -> String {
        let speaker = evidence.speaker.map { (doc.verifiedSpeakerName(for: $0) ?? $0) + " · " } ?? ""
        return speaker + MeetingDetailView.clock(evidence.start)
    }

    private func ask() {
        let question = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !question.isEmpty, !busy else { return }
        draft = ""; busy = true
        let id = doc.id
        running = Task { @MainActor in
            var item = AskedQuestion(question: question)
            do { item.answer = try await library.askQuestion(id, question: question) }
            catch { item.error = Self.message(error) }
            busy = false
            guard !Task.isCancelled else { return }
            asked.insert(item, at: 0)
        }
    }

    static func message(_ error: Error) -> String {
        if let failure = error as? ModelFailure {
            switch failure {
            case .consentMissing:
                return "Für dieses Gespräch fehlt die Einwilligung zur Auswertung mit einem Sprachmodell. Fragen sind deshalb nicht möglich."
            case .stateChanged:
                return "Das Gespräch hat sich während der Antwort geändert. Bitte stelle die Frage noch einmal."
            default:
                return failure.errorDescription ?? "Die Frage konnte nicht beantwortet werden."
            }
        }
        return "Die Antwort ließ sich nicht am Transkript belegen und wurde verworfen. Bitte stelle die Frage anders."
    }
}

/// Blatt „Sprecher benennen“: Was hier eingetragen wird, gilt als Zuordnung des Nutzers und geht in Kopie und Export ein.
private struct SpeakerNamesSheet: View {
    @ObservedObject var library: MeetingLibrary
    let doc: MeetingDocument
    let speakers: [String]
    @State private var names: [String: String]
    private let saved: [String: String]
    @State private var failed: Set<String> = []
    @Environment(\.dismiss) private var dismiss

    init(library: MeetingLibrary, doc: MeetingDocument, speakers: [String]) {
        self.library = library; self.doc = doc; self.speakers = speakers
        // Nur selbst zugeordnete Namen gelten; erkannte Namen und Altwerte sind Vorschläge.
        var known: [String: String] = [:]
        for speaker in speakers { known[speaker] = doc.verifiedSpeakerName(for: speaker) }
        saved = known
        _names = State(initialValue: known)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    ForEach(speakers, id: \.self) { speaker in
                        VStack(alignment: .leading, spacing: 4) {
                            LabeledContent(speaker) {
                                TextField("Name", text: Binding(get: { names[speaker] ?? "" }, set: { names[speaker] = $0 }))
                                    .multilineTextAlignment(.trailing).textInputAutocapitalization(.words)
                            }
                            // Ein erkannter Name ist nur ein Vorschlag; er gilt erst, wenn er hier übernommen und gesichert wird.
                            if let suggestion = doc.suggestedSpeakerNames?[speaker],
                               (names[speaker] ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                Button("Vorschlag „\(suggestion)“ übernehmen") { names[speaker] = suggestion }
                                    .font(.footnote).frame(minHeight: 44, alignment: .leading)
                                    .accessibilityIdentifier("meetingSpeakerSuggestion")
                            }
                            if failed.contains(speaker) {
                                Text("Der Name ließ sich nicht sichern. Bitte noch einmal versuchen.")
                                    .font(.caption).foregroundStyle(VoicePalette.danger)
                            }
                        }
                    }
                } footer: {
                    Text("Nur Namen, die du hier sicherst, erscheinen im Transkript, beim Kopieren und im Export. Erkannte Namen sind Vorschläge. Ein leeres Feld entfernt den Namen.")
                }
            }
            .navigationTitle("Sprecher benennen").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Abbrechen") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button("Sichern") { save() } }
            }
        }
    }

    private func save() {
        let id = doc.id, old = saved
        Task { @MainActor in
            var bad: Set<String> = []
            for speaker in speakers {
                let name = (names[speaker] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                guard name != (old[speaker] ?? "") else { continue }
                do { try await library.setSpeakerName(id, speaker: speaker, name: name.isEmpty ? nil : name) }
                catch { bad.insert(speaker) }
            }
            failed = bad
            if bad.isEmpty { dismiss() }
        }
    }
}

private struct FallbackMinutesAction: View {
    @ObservedObject var library: MeetingLibrary
    let doc: MeetingDocument
    @State private var available = false
    @State private var creating = false
    @Environment(\.scenePhase) private var scenePhase
    var body: some View {
        Button("Mit KI neu erstellen") {
            creating = true
            Task { await library.recreateWithAI(doc.id); creating = false }
        }
        .disabled(!available || creating || library.running != nil)
        .task(id: scenePhase) {
            guard scenePhase == .active else { return }
            while !Task.isCancelled {
                available = await library.canRecreateWithAI(doc)
                do { try await Task.sleep(for: .seconds(5)) } catch { return }
            }
        }
    }
}
