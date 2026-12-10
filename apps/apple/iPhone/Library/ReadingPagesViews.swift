import SwiftUI
import PhotosUI
import UIKit
import Combine
import UniformTypeIdentifiers

// Reiter „Vorlesen“ (lva#786, S2b): Seiten aus Fotos, Scans und eingefügtem Text.
// Eine Seite ist dasselbe Objekt wie am Desktop (Sync-Sammlung `page`); die Aufnahmen,
// aus denen ihr Text stammt, bleiben auf dem iPhone. Alle Änderungen laufen über
// `ReadingPagesModel`, diese Datei zeigt nur an und leitet Eingaben weiter.

// MARK: - Reiter

// Patrick 05.12.2026: Liste wie „Transkripte“ – eingefügte Gruppenliste, kompakte Zeilen, Suche erscheint erst beim
// Herunterziehen (Standardplatzierung, runde Form). Neue Seiten nur über das Plus oben rechts (Scannen, Fotos,
// Einfügen) wie im Rest der App; die großen Schnellstart-Kacheln sind entfallen. Bücher der Bibliothek stehen
// nicht hier (`ReadingPagesModel.listed`). Titel als `.inlineLarge` wie in allen Reitern: großer Titel und Knöpfe
// in einer Zeile, kein leerer Streifen.
// Die Liste beobachtet den Player nicht als Ganzes: Er meldet beim Vorlesen laufend Wort und Position, und jede
// Meldung zeichnete sonst die ganze Liste neu. `ReadingNowPlaying` gibt nur weiter, was die Zeilen zeigen.

struct ReadingPagesTab: View {
    @ObservedObject var pages = ReadingPagesModel.shared
    @ObservedObject var intake = TextIntakeModel.shared
    @ObservedObject var nowPlaying = ReadingNowPlaying.shared
    @State private var path: [String] = []
    /// Ablage als Seite über diesem Reiter (I11, lva#1171).
    @State private var showAblage = false
    @State private var query = ""
    @State private var textSearch: TextSearch?
    @State private var pickingPhotos = false
    @State private var scanning = false
    @State private var confirmDelete: ReadingPage?

    /// Treffer im Text, im Hintergrund gesucht (Seiten können sehr lang sein); gilt nur für genau diese Suche.
    private struct SearchKey: Equatable {
        let query: String
        let revision: Int
    }

    private struct TextSearch: Equatable {
        let query: String
        let hits: Set<String>
    }

    private var trimmedQuery: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var searching: Bool { !trimmedQuery.isEmpty }

    private var visible: [ReadingPage] {
        let q = trimmedQuery
        guard !q.isEmpty else { return pages.listed }
        let hits = textSearch?.query == q ? textSearch?.hits ?? [] : []
        return pages.listed.filter { $0.title.localizedCaseInsensitiveContains(q) || hits.contains($0.id) }
    }

    var body: some View {
        NavigationStack(path: $path) {
            // Titel und Titelmodus hängen an jeder der drei Ansichten selbst (ReadingTabTitle), nicht an der Gruppe.
            Group {
                if !pages.loaded { ProgressView().frame(maxWidth: .infinity, minHeight: 120).modifier(ReadingTabTitle()) }
                else if pages.listed.isEmpty { empty.modifier(ReadingTabTitle()) } else { list }
            }
            .background(VoicePalette.background)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) { AblageButton(shown: $showAblage) }
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        ReadingPageAddItems(pickingPhotos: $pickingPhotos, scanning: $scanning, onPaste: paste)
                    } label: {
                        // Bild mit eigenem Rahmen (30 pt + 7 pt Rand der Leiste je Seite = 44 pt Trefferfläche), in allen drei Reitern gleich. Am Mac gemessen (lva#1198, 05.12.2026): Mit einem
                        // Label als Etikett setzt iOS 26 den kleinen Titel nach dem Scrollen mittig und der Knopf misst nur 37×36 pt;
                        // mit diesem Etikett bleibt der Titel links. Die Kopfleiste legt dafür eine namenlose Hülle um das Menü.
                        Image(systemName: "plus").frame(minWidth: 30, minHeight: 44).contentShape(Rectangle())
                    }
                    .accessibilityLabel("Seite hinzufügen")
                    .accessibilityIdentifier("pagesAdd")
                }
                // Einstellungen im Menü „Mehr“ ganz rechts, wie in allen Reitern (Patrick 10.12.2026); das Plus fügt nur hinzu.
                ToolbarItem(placement: .topBarTrailing) { MoreMenu(identifier: "pagesMore") }
            }
            .navigationDestination(for: String.self) { id in ReadingPageDetail(pageID: id) }
            .navigationDestination(isPresented: $showAblage) { AblageStart() }
        }
        .modifier(ReadingPageSources(pickingPhotos: $pickingPhotos, scanning: $scanning, target: nil))
        .modifier(ReadingPagesFeedback())
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if nowPlaying.showsMiniPlayer {
                LibraryMiniPlayer().padding(.horizontal, 8).padding(.bottom, 6)
            }
        }
        .onAppear { pages.reload(); LibraryPlayback.shared.warmUp() }
        .onChange(of: intake.openPageID, initial: true) { _, id in
            guard let id else { return }
            intake.openPageID = nil
            pages.reload()
            path = [id]
        }
        // Alert statt Aktionsblatt: iOS 26 zeigt dort den Knopf mit cancel-Rolle nicht mehr.
        .alert("Seite löschen?", isPresented: Binding(get: { confirmDelete != nil }, set: { if !$0 { confirmDelete = nil } }),
               presenting: confirmDelete) { page in
            Button("Löschen", role: .destructive) { pages.deletePage(page.id) }
            Button("Abbrechen", role: .cancel) {}
        } message: { page in
            Text("„\(page.title)“ wird auf dem iPhone und auf verbundenen Geräten gelöscht. Die Fotos der Seite werden entfernt.")
        }
    }

    private var list: some View {
        List {
            Section {
                ForEach(visible) { page in row(page) }
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        // Wie „Transkripte“ und die übrigen Reiter: Standardplatzierung, erscheint beim Herunterziehen.
        .searchable(text: $query, prompt: "Titel oder Text")
        .modifier(ReadingTabTitle())
        .overlay {
            if searching && textSearch?.query == trimmedQuery && visible.isEmpty { ContentUnavailableView.search(text: query) }
        }
        .refreshable { await LibrarySync.shared.run(); pages.reload() }
        .task(id: SearchKey(query: trimmedQuery, revision: pages.listRevision)) { await searchText(trimmedQuery) }
    }

    private func row(_ page: ReadingPage) -> some View {
        let state = ReadingPageRow.state(active: nowPlaying.pageID == page.id, playing: nowPlaying.playing,
                                         preparing: nowPlaying.preparing)
        return NavigationLink(value: page.id) {
            ReadingPageRow(page: page, summary: pages.summaries[page.id], captures: pages.captures(of: page.id).count,
                           recognizing: pages.recognizing == page.id, heard: pages.heardFraction(page.id), state: state)
        }
        .accessibilityIdentifier("pageRow")
        .swipeActions(edge: .trailing) {
            Button("Löschen", systemImage: "trash", role: .destructive) { confirmDelete = page }
        }
        .swipeActions(edge: .leading) {
            Button("Vorlesen", systemImage: "play.fill") { pages.readAloud(page.id) }
                .tint(VoicePalette.accent)
        }
        .contextMenu {
            Button("Vorlesen", systemImage: "play.fill") { pages.readAloud(page.id) }
            Button("Löschen", systemImage: "trash", role: .destructive) { confirmDelete = page }
        }
        .accessibilityAction(named: "Vorlesen") { pages.readAloud(page.id) }
        .accessibilityAction(named: "Löschen") { confirmDelete = page }
    }

    /// Schlichter Hinweis auf das Plus; dieselben drei Wege als kleine Links, keine Kacheln.
    private var empty: some View {
        ContentUnavailableView {
            Label("Noch keine Seiten", systemImage: "doc.plaintext")
        } description: {
            Text("Über das Plus oben rechts scannst du einen Text, liest ihn aus Fotos oder fügst ihn ein. Daraus entsteht eine Seite zum Vorlesen.")
        } actions: {
            VStack(alignment: .leading, spacing: 0) {
                ReadingPageAddItems(pickingPhotos: $pickingPhotos, scanning: $scanning, onPaste: paste, asLinks: true)
            }
            .buttonStyle(.borderless)
            .font(.subheadline)
        }
    }

    private func searchText(_ q: String) async {
        guard !q.isEmpty else { textSearch = nil; return }
        do { try await Task.sleep(nanoseconds: 200_000_000) } catch { return }
        let candidates = pages.listed.map { ($0.id, $0.text) }
        let hits = await cancellableDetached(priority: .userInitiated) {
            var found = Set<String>()
            for (id, text) in candidates {
                if Task.isCancelled { break }
                if text.localizedCaseInsensitiveContains(q) { found.insert(id) }
            }
            return found
        }
        guard !Task.isCancelled else { return }
        textSearch = TextSearch(query: q, hits: hits)
    }

    /// „Text einfügen“ im Plus: Text wird sofort eine Seite, die Seite öffnet (Zwischenablage → Seite → „Vorlesen“
    /// in zwei Tipps). Fehler zeigt `ReadingPagesFeedback`. Ohne Text in der Zwischenablage öffnet das leere
    /// Eingabeblatt; `hasStrings` fragt dabei nicht nach (nur das Lesen von `strings` löst die Systemabfrage aus).
    private func paste() {
        guard UIPasteboard.general.hasStrings else { intake.startEmpty(); return }
        // Alle Textelemente der Zwischenablage, nicht nur das erste (Codex-Review #1129). Abgelehnt: nichts tun.
        let parts = (UIPasteboard.general.strings ?? []).filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        guard !parts.isEmpty else { return }
        let text = parts.joined(separator: "\n\n")
        guard let page = pages.createPage(pasted: text) else { return }
        query = ""
        path = [page.id]
    }
}

/// Was die Liste vom Player braucht: welche Seite läuft und ob der Mini-Player sichtbar ist. Ändert sich nur, wenn
/// sich diese Werte ändern, nicht bei jedem gesprochenen Wort (`LibraryPlayback.wordRange`, `positionMs`).
@MainActor
final class ReadingNowPlaying: ObservableObject {
    static let shared = ReadingNowPlaying()

    struct Snapshot: Equatable {
        var pageID: String?
        var playing = false
        var preparing = false
        var showsMiniPlayer = false
    }

    @Published private(set) var state = Snapshot()
    var pageID: String? { state.pageID }
    var playing: Bool { state.playing }
    var preparing: Bool { state.preparing }
    var showsMiniPlayer: Bool { state.showsMiniPlayer }
    private var subscription: AnyCancellable?

    init(playback: LibraryPlayback = .shared) {
        let mini = playback.$book.map { $0 != nil }.combineLatest(playback.$presented).map { $0 && !$1 }
        subscription = Publishers.CombineLatest4(playback.$pageID, playback.$playing, playback.$preparing, mini)
            .map { Snapshot(pageID: $0, playing: $1, preparing: $2, showsMiniPlayer: $3) }
            .removeDuplicates()
            // `@Published` meldet vor dem Setzen; erst im nächsten Durchlauf übernehmen.
            .receive(on: DispatchQueue.main)
            .sink { [weak self] in self?.state = $0 }
    }
}

/// Vorlesen-Redesign R4: „Bild n von m“ mit Abbrechen, solange die neue Seite erkannt wird.
/// VoiceOver sagt jeden Fortschritt an; Abbrechen behält die schon erkannten Bilder.
struct ReadingRecognitionBar: View {
    let pageID: String
    @ObservedObject var pages = ReadingPagesModel.shared

    private var progress: RecognitionProgress? {
        pages.recognitionProgress.flatMap { $0.pageID == pageID ? $0 : nil }
    }

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) { status; Spacer(minLength: 8); cancel }
            VStack(alignment: .leading, spacing: 8) { status; cancel }
        }
        .onChange(of: progress?.label) { _, label in
            if let label { AccessibilityNotification.Announcement(label).post() }
        }
    }

    private var status: some View {
        HStack(spacing: 8) {
            ProgressView().accessibilityHidden(true)
            Text(progress.map { $0.cancelled ? "Wird abgebrochen …" : "Text wird erkannt – \($0.label)" } ?? "Text wird erkannt …")
                .fixedSize(horizontal: false, vertical: true)
        }
        .font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.updatesFrequently)
    }

    @ViewBuilder private var cancel: some View {
        if let progress, !progress.cancelled {
            Button("Abbrechen", role: .cancel) { pages.cancelRecognition() }
                .buttonStyle(.bordered)
                .frame(minHeight: 44)
                .accessibilityHint("Beendet die Texterkennung. Bereits erkannte Bilder bleiben in der Seite.")
                .accessibilityIdentifier("pageRecognitionCancel")
        }
    }
}

/// Die drei Wege zu einer neuen Seite: im Plus-Menü (einziger Einstieg) und im Leerzustand als kleine Links.
struct ReadingPageAddItems: View {
    @Binding var pickingPhotos: Bool
    @Binding var scanning: Bool
    let onPaste: () -> Void
    /// Außerhalb eines Menüs: Zeilen mit mindestens 44 pt Höhe.
    var asLinks = false

    var body: some View {
        if DocumentScanner.isSupported {
            item(Button("Text scannen", systemImage: "doc.viewfinder") { scanning = true }
                .accessibilityIdentifier(asLinks ? "pagesEmptyScan" : "pagesScan"))
        }
        item(Button("Text aus Fotos", systemImage: "photo.on.rectangle") { pickingPhotos = true }
            .accessibilityIdentifier(asLinks ? "pagesEmptyPhotos" : "pagesPhotos"))
        item(Button("Text einfügen", systemImage: "doc.on.clipboard") { onPaste() }
            .accessibilityHint("Legt aus dem Text in der Zwischenablage sofort eine Seite an.")
            .accessibilityIdentifier(asLinks ? "pagesEmptyPaste" : "pagesPaste"))
    }

    @ViewBuilder private func item(_ button: some View) -> some View {
        if asLinks { button.frame(minHeight: 44) } else { button }
    }
}

struct ReadingPageRow: View {
    enum PlaybackState { case idle, preparing, playing, paused }

    let page: ReadingPage
    /// Vorschau und Zeichenzahl aus `ReadingPagesModel.summaries`; `nil`, solange sie im Hintergrund entstehen.
    let summary: ReadingPageSummary?
    let captures: Int
    let recognizing: Bool
    var heard: Double = 0
    var state: PlaybackState = .idle
    @Environment(\.dynamicTypeSize) private var typeSize

    /// Wie der Player: solange er die Seite vorbereitet, weder „läuft“ noch „pausiert“ (Codex-Review #1067).
    static func state(active: Bool, playing: Bool, preparing: Bool) -> PlaybackState {
        guard active else { return .idle }
        if preparing { return .preparing }
        return playing ? .playing : .paused
    }

    /// Ohne Markdown, Sprecher- und Regie-Tags; ohne Wiederholung des Titels (`ReadingPageSummary`, VoiceCore).
    private var preview: String? {
        if page.text.isEmpty { return "Noch kein Text" }
        return summary?.preview
    }

    private var metaLine: String {
        let size = summary.map { Self.meta(captures: captures, characters: $0.characters) }
            ?? (page.text.isEmpty ? Self.meta(captures: captures, characters: 0) : nil)
        return [size, Self.heardText(heard)].compactMap { $0 }.joined(separator: " · ")
    }

    private var accessibilityValueText: String {
        [Self.heardText(heard), Self.stateText(state)].compactMap { $0 }.joined(separator: ", ")
    }

    var body: some View {
        // Wie die Zeilen in „Transkripte“: Titel halbfett in Textgröße, eine Zeile Vorschau, Angaben klein.
        // Ab den Bedienungshilfen-Größen ohne Zeilengrenze, damit nichts abgeschnitten wird.
        let large = typeSize.isAccessibilitySize
        VStack(alignment: .leading, spacing: 4) {
            Text(page.title).font(.body.weight(.semibold)).foregroundStyle(VoicePalette.text).lineLimit(large ? nil : 2)
            if let preview {
                Text(preview).font(.subheadline).foregroundStyle(VoicePalette.secondaryText).lineLimit(large ? 3 : 1)
            }
            HStack(spacing: 6) {
                if recognizing {
                    ProgressView().controlSize(.mini)
                    Text("Text wird erkannt …")
                } else if !metaLine.isEmpty {
                    Text(metaLine)
                }
            }
            .font(.caption).foregroundStyle(VoicePalette.secondaryText)
            if let label = Self.stateText(state) {
                Label(label, systemImage: "waveform")
                    .symbolEffect(.variableColor.iterative, isActive: state == .playing)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(VoicePalette.accent)
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([page.title, preview, recognizing ? "Text wird erkannt" : metaLine]
            .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: ". "))
        .accessibilityValue(accessibilityValueText)
    }

    static func meta(captures: Int, characters: Int) -> String {
        var parts: [String] = []
        if captures > 0 { parts.append(captures == 1 ? "1 Bild" : "\(captures) Bilder") }
        // Lange Seiten als „ca. 7 Std. 29 Min.“ statt „ca. 449 Min.“.
        parts.append(ReadingPageListText.readingTime(characters: characters).map { $0 + " Vorlesen" } ?? "leer")
        return parts.joined(separator: " · ")
    }

    /// Lesestand wie am Desktop (gehört oder gelesen); nichts anzeigen, solange nichts gehört ist.
    static func heardText(_ fraction: Double) -> String? {
        let percent = Int((min(max(fraction, 0), 1) * 100).rounded())
        if percent <= 0 { return nil }
        return percent >= 100 ? "gehört" : "\(percent)\u{00A0}% gehört"
    }

    static func stateText(_ state: PlaybackState) -> String? {
        switch state {
        case .idle: return nil
        case .preparing: return "wird vorbereitet"
        case .playing: return "läuft"
        case .paused: return "pausiert"
        }
    }
}

// MARK: - Seite

// Patrick 05.12.2026: Öffnen und Zurückgehen froren ein. Ursache war die frühere Seitenansicht: Der ganze Text stand
// in einem `TextEditor` mit `minHeight: 280` in einer äußeren `ScrollView`. Ohne feste Höhe meldet der Editor seine
// volle Inhaltshöhe; TextKit setzte also beim Öffnen den kompletten Text (Bücher: über 500 000 Zeichen) synchron auf
// dem Hauptthread, und Editor und äußere ScrollView zeigten zwei senkrechte Scrollleisten. Jeder Durchlauf rechnete
// dazu `text.count` und dreimal `trimmingCharacters` über den ganzen Text. Beim Zurückgehen veröffentlichten
// `onDisappear` (flushPending) und das `onAppear` der Liste je eine neue Seitenliste, und jede Zeile rechnete Vorschau
// und Zeichenzahl wieder über den ganzen Text.
// Jetzt: Lesen als Absätze in einer `LazyVStack` (im Hintergrund zerlegt, nur sichtbare Absätze werden gesetzt),
// Bearbeiten nur auf Wunsch in `ReadingPageEditView`, wo der Editor allein den Platz füllt und selbst scrollt.

struct ReadingPageDetail: View {
    let pageID: String
    @ObservedObject var pages = ReadingPagesModel.shared
    @Environment(\.dismiss) private var dismiss
    /// Absätze der Leseansicht; `nil`, bis sie zum ersten Mal zerlegt sind.
    @State private var blocks: [String]?
    @State private var pickingPhotos = false
    @State private var scanning = false
    @State private var insertAfter: String?
    @State private var arranging = false
    @State private var editing = false
    @State private var confirmDelete = false
    @State private var confirmDeleteCapture: ReadingCapture?
    @State private var showing: ReadingCapture?
    @State private var preparing = false

    private var page: ReadingPage? { pages.pages.first { $0.id == pageID } }
    private var busy: Bool { pages.recognizing == pageID }
    /// Bricht beim ersten sichtbaren Zeichen ab, statt den ganzen Text bereinigt zu kopieren.
    private var hasText: Bool { page.map { Self.readable($0.text) } ?? false }

    static func readable(_ text: String) -> Bool {
        text.unicodeScalars.contains { !CharacterSet.whitespacesAndNewlines.contains($0) }
    }

    var body: some View {
        Group {
            if let page { content(page) } else { gone }
        }
        .background(VoicePalette.background)
        .navigationTitle(page?.title ?? "Seite")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .modifier(ReadingPageSources(pickingPhotos: $pickingPhotos, scanning: $scanning, target: (pageID, insertAfter)))
        .navigationDestination(isPresented: $editing) { ReadingPageEditView(pageID: pageID) }
        .task(id: page?.text) { await split(page?.text) }
        .sheet(isPresented: $arranging) { ReadingCapturesArrange(pageID: pageID) }
        .sheet(item: $showing) { capture in ReadingCaptureViewer(pageID: pageID, capture: capture) }
        .sheet(isPresented: $preparing) { ReadingTextPrepareSheet(pageID: pageID) }
        // Alert statt Aktionsblatt: iOS 26 zeigt dort den Knopf mit cancel-Rolle nicht mehr.
        .alert("Seite löschen?", isPresented: $confirmDelete) {
            Button("Löschen", role: .destructive) { pages.deletePage(pageID); dismiss() }
            Button("Abbrechen", role: .cancel) {}
        } message: {
            Text("Die Seite wird auf dem iPhone und auf verbundenen Geräten gelöscht. Die Fotos der Seite werden entfernt.")
        }
        .alert("Bild entfernen?", isPresented: Binding(get: { confirmDeleteCapture != nil }, set: { if !$0 { confirmDeleteCapture = nil } }),
               presenting: confirmDeleteCapture) { capture in
            Button("Entfernen", role: .destructive) { pages.deleteCapture(pageID, captureID: capture.id) }
            Button("Abbrechen", role: .cancel) {}
        } message: { _ in
            Text("Das Foto wird von der Seite entfernt und lässt sich in der App nicht wiederherstellen. Bearbeiteten Text ändert die App nicht ohne Nachfrage.")
        }
    }

    /// Eine einzige senkrechte Scrollfläche: Kopf, Bilderzeile (waagerecht) und Absätze in derselben `LazyVStack`.
    private func content(_ page: ReadingPage) -> some View {
        let shots = pages.captures(of: pageID)
        return ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                Text(page.title).font(.title3.weight(.semibold)).foregroundStyle(VoicePalette.text)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier("pageTitle")
                Button { pages.readAloud(pageID) } label: {
                    Label("Vorlesen", systemImage: "play.fill").frame(maxWidth: .infinity, minHeight: 44)
                }
                .buttonStyle(.borderedProminent)
                .tint(VoicePalette.brand)
                .foregroundStyle(VoicePalette.ink)
                .disabled(!hasText || busy)
                .accessibilityIdentifier("pageRead")
                if let summary = pages.summaries[pageID] {
                    Text(ReadingPageRow.meta(captures: shots.count, characters: summary.characters))
                        .font(.caption).foregroundStyle(VoicePalette.secondaryText)
                }
                if !shots.isEmpty || busy { capturesRow(shots) }
                textBlocks
            }
            .padding(16)
        }
    }

    /// Ohne Bilder nichts (Anhängen über das Plus); mit Bildern eine kompakte Miniaturzeile.
    private func capturesRow(_ shots: [ReadingCapture]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            if !shots.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(Array(shots.enumerated()), id: \.element.id) { index, capture in
                            ReadingCaptureThumb(pageID: pageID, capture: capture, number: index + 1)
                                .onTapGesture { showing = capture }
                                .contextMenu { captureMenu(capture) }
                                .accessibilityAddTraits(.isButton)
                                .accessibilityAction(named: "Neu erkennen") { Task { await pages.rerecognize(pageID, captureID: capture.id) } }
                                .accessibilityAction(named: "Entfernen") { confirmDeleteCapture = capture }
                        }
                        if shots.count > 1 {
                            Button("Anordnen") { arranging = true }
                                .font(.subheadline).lineLimit(1).fixedSize()
                                .frame(minHeight: 44).padding(.horizontal, 4)
                                .disabled(busy)
                                .accessibilityLabel("Bilder anordnen")
                                .accessibilityIdentifier("pageArrange")
                        }
                    }
                    .padding(.vertical, 2)
                }
            }
            if busy { ReadingRecognitionBar(pageID: pageID) }
        }
    }

    @ViewBuilder private func captureMenu(_ capture: ReadingCapture) -> some View {
        Button("Ansehen", systemImage: "eye") { showing = capture }
        Button("Neu erkennen", systemImage: "text.viewfinder") { Task { await pages.rerecognize(pageID, captureID: capture.id) } }
        Menu("Danach einfügen", systemImage: "text.insert") {
            if DocumentScanner.isSupported {
                Button("Scannen", systemImage: "doc.viewfinder") { insertAfter = capture.id; scanning = true }
            }
            Button("Fotos", systemImage: "photo.on.rectangle") { insertAfter = capture.id; pickingPhotos = true }
        }
        Divider()
        Button("Entfernen", systemImage: "trash", role: .destructive) { confirmDeleteCapture = capture }
    }

    /// Lesetext: nicht editierbar, als Absätze, die die `LazyVStack` erst beim Hinscrollen setzt.
    @ViewBuilder private var textBlocks: some View {
        if let blocks {
            if blocks.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    Text(busy ? "Der Text erscheint, sobald die Bilder erkannt sind."
                              : "Noch kein Text. Über das Plus oben Fotos oder einen Scan anhängen oder den Text selbst eingeben.")
                        .font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
                        .fixedSize(horizontal: false, vertical: true)
                    if !busy {
                        Button("Text eingeben", systemImage: "pencil") { editing = true }
                            .frame(minHeight: 44)
                            .accessibilityIdentifier("pageEditEmpty")
                    }
                }
            } else {
                ForEach(blocks.indices, id: \.self) { index in
                    Text(blocks[index])
                        .font(.body)
                        .foregroundStyle(VoicePalette.text)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                }
            }
        } else {
            ProgressView().frame(maxWidth: .infinity, minHeight: 80)
        }
    }

    /// Absätze abseits des Hauptthreads bilden; beim ersten Öffnen sofort, danach (Erkennung, Sync, Editor) entprellt.
    private func split(_ text: String?) async {
        guard let text else { blocks = []; return }
        if blocks != nil { do { try await Task.sleep(nanoseconds: 250_000_000) } catch { return } }
        let result = await cancellableDetached(priority: .userInitiated) { ReadingPageReadingText.blocks(text) }
        guard !Task.isCancelled else { return }
        blocks = result
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Button { editing = true } label: {
                Image(systemName: "pencil").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
            }
            .disabled(busy || page == nil)
            .accessibilityLabel("Bearbeiten")
            .accessibilityHint("Öffnet Titel und Text zum Bearbeiten.")
            .accessibilityIdentifier("pageEdit")
        }
        // Hinzufügen steht oben wie in der Bibliothek (Patrick 26.11.2026): Scans, Fotos und Text anhängen.
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                if DocumentScanner.isSupported {
                    Button("Weiter scannen", systemImage: "doc.viewfinder") { insertAfter = nil; scanning = true }
                }
                Button("Fotos anhängen", systemImage: "photo.on.rectangle") { insertAfter = nil; pickingPhotos = true }
                Button("Text aus Zwischenablage anhängen", systemImage: "doc.on.clipboard") { pasteAppend() }
                    .disabled(!UIPasteboard.general.hasStrings)
            } label: {
                Image(systemName: "plus").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
            }
            .disabled(busy)
            .accessibilityLabel("Scan, Fotos oder Text anhängen")
            .accessibilityIdentifier("pageAdd")
        }
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                Button("Text aufbereiten", systemImage: "wand.and.stars") { preparing = true }
                    .disabled(!hasText)
                    .accessibilityIdentifier("pagePrepare")
                ShareLink(item: page?.text ?? "", subject: Text(page?.title ?? "")) { Label("Text teilen", systemImage: "square.and.arrow.up") }
                Divider()
                Button("Seite löschen", systemImage: "trash", role: .destructive) { confirmDelete = true }
            } label: {
                Image(systemName: "ellipsis.circle").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
            }
            .disabled(busy)
            .accessibilityLabel("Weitere Aktionen")
            .accessibilityIdentifier("pageMore")
        }
    }

    private var gone: some View {
        ContentUnavailableView("Seite nicht mehr vorhanden", systemImage: "doc.badge.ellipsis",
                               description: Text("Sie wurde gelöscht, eventuell auf einem anderen Gerät."))
    }

    private func pasteAppend() {
        let parts = (UIPasteboard.general.strings ?? []).filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        guard !parts.isEmpty else { return }
        pages.flushPending(pageID)
        pages.append(text: parts.joined(separator: "\n\n"), to: pageID)
    }
}

/// Bearbeiten nur auf Wunsch: Titel oben, darunter füllt der Editor den ganzen Platz und scrollt selbst (eine einzige
/// senkrechte Scrollleiste, keine äußere ScrollView). Die Sicherungslogik ist unverändert aus der früheren Seitenansicht.
struct ReadingPageEditView: View {
    let pageID: String
    @ObservedObject var pages = ReadingPagesModel.shared
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    @State private var title = ""
    @State private var text = ""
    /// Stand der Seite, auf dem der Editor gerade aufsetzt. Weicht der Speicher davon ab, kam die
    /// Änderung von außen (Sync, Erkennung, Wahl); dann gilt der Speicher, nie die alte Eingabe.
    @State private var base = ""
    /// Dasselbe für den Titel.
    @State private var titleBase = ""
    /// Rettung nach dem Löschen höchstens einmal je Seite, auch wenn mehrere Eingaben vor dem Neuzeichnen kommen.
    @State private var rescuedAfterDelete = false
    @State private var loaded = false
    @FocusState private var focus: Field?

    private enum Field { case title, text }

    private var page: ReadingPage? { pages.pages.first { $0.id == pageID } }

    var body: some View {
        VStack(spacing: 0) {
            TextField("Titel", text: titleBinding, axis: .vertical)
                .lineLimit(1...3)
                .font(.headline)
                .foregroundStyle(VoicePalette.text)
                .focused($focus, equals: .title)
                .submitLabel(.next)
                .onSubmit { focus = .text }
                .padding(.horizontal, 16).padding(.vertical, 8)
                .frame(minHeight: 44)
                .accessibilityLabel("Titel der Seite")
                .accessibilityIdentifier("pageTitleField")
            Divider()
            TextEditor(text: textBinding)
                .focused($focus, equals: .text)
                .font(.body)
                .foregroundStyle(VoicePalette.text)
                .scrollContentBackground(.hidden)
                .padding(.horizontal, 11)
                .overlay(alignment: .topLeading) {
                    if text.isEmpty {
                        Text("Text eingeben oder einfügen").foregroundStyle(VoicePalette.secondaryText)
                            .padding(.horizontal, 16).padding(.vertical, 8).allowsHitTesting(false)
                    }
                }
                .accessibilityLabel("Text der Seite")
                .accessibilityIdentifier("pageText")
        }
        .background(VoicePalette.background)
        .navigationTitle("Bearbeiten")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                Button("Fertig") { focus = nil; pages.flushPending(pageID); dismiss() }
                    .accessibilityIdentifier("pageEditDone")
            }
        }
        .onAppear(perform: load)
        .onChange(of: page?.text) { _, new in
            // Fremde Änderung: immer übernehmen, auch während getippt wird. Jede Eingabe geht synchron über
            // `updateText` in den Puffer des Modells (auch markierter IME-/Diktattext, den TextEditor laufend
            // meldet); vor einem Sync-Abgleich sichert `prepareForRemote` ihn, und der Store legt abweichende
            // Stände (auch vor einem Grabstein) als Konfliktkopie ab. Lokale Erkennung setzt erst nach
            // `flushText` und nie still über bearbeiteten Text. Hier geht also nichts verloren.
            guard let new else { return }
            if new != text { text = new }
            base = new
        }
        .onChange(of: page?.title) { _, new in
            // Eigene Eingaben sind über den Setter schon gespeichert (dann gilt new == titleBase).
            guard let new, new != titleBase else { return }
            title = new
            titleBase = new
        }
        .onChange(of: focus) { old, _ in
            if old == .title { saveTitle() }
            if old == .text { pages.flushPending(pageID) }
        }
        .onChange(of: scenePhase) { _, phase in
            guard phase != .active else { return }
            pages.flushPending(pageID)
        }
        .onDisappear { pages.flushPending(pageID) }
    }

    private func load() {
        guard !loaded, let page else { return }
        title = page.title
        text = page.text
        base = page.text
        titleBase = page.title
        loaded = true
        if page.text.isEmpty { focus = .text }
    }

    /// Jede Eingabe geht im Setter, also im selben Schritt wie der Tastendruck, an das Modell. Zwischen
    /// Eingabe und Modell liegt kein Update-Zyklus, in dem ein Pull oder Grabstein sie überholen könnte.
    private var textBinding: Binding<String> {
        Binding(get: { text }, set: { new in
            guard loaded, new != text else { return }
            guard let current = page?.text else {
                // Seite inzwischen gelöscht: Eingabe nicht verlieren.
                text = new
                rescue(text: new, title: title, deleted: true)
                return
            }
            guard current == base else {
                // Der Speicher hat sich unter dem Editor geändert: nicht überschreiben, sondern sichern.
                rescue(text: new, title: nil, deleted: false)
                text = current
                base = current
                return
            }
            text = new
            pages.updateText(pageID, text: new)
            base = page?.text ?? new
        })
    }

    private func rescue(text input: String, title typed: String?, deleted: Bool) {
        if deleted {
            guard !rescuedAfterDelete else { return }
            rescuedAfterDelete = true
        }
        let copy = pages.saveConflictCopy(of: pageID, text: input, title: typed)
        let reason = deleted ? "Die Seite wurde inzwischen gelöscht (z. B. am PC)." : "Der Text wurde inzwischen an anderer Stelle geändert (z. B. am PC)."
        if let copy {
            pages.error = reason + " Deine Eingabe ist als eigene Seite „\(copy.title)“ gesichert."
        } else if pages.error == nil {
            pages.error = reason + " Deine Eingabe konnte nicht gesichert werden."
        }
    }

    /// Titel ebenso im Setter speichern. Gespeichert wird der bereinigte Titel; das Feld behält die Eingabe
    /// (z. B. Leerzeichen am Ende), bis der Fokus wechselt.
    private var titleBinding: Binding<String> {
        Binding(get: { title }, set: { new in
            guard loaded, new != title else { return }
            guard let page else {
                // Seite inzwischen gelöscht: Titel und Text als eigene Seite sichern.
                title = new
                rescue(text: text, title: new, deleted: true)
                return
            }
            guard page.title == titleBase else {
                pages.error = "Der Titel wurde inzwischen an anderer Stelle geändert. Es gilt „\(page.title)“; deine Eingabe „\(new)“ wurde nicht übernommen."
                title = page.title
                titleBase = page.title
                return
            }
            title = new
            pages.updateTitle(pageID, title: new)
            titleBase = self.page?.title ?? titleBase
        })
    }

    /// Nach dem Bearbeiten den gespeicherten (bereinigten) Titel anzeigen.
    private func saveTitle() {
        if let page { title = page.title; titleBase = page.title }
    }
}

// MARK: - Aufnahmen

/// Kompakte Miniatur (Patrick 05.12.: platzsparend); Tippen öffnet das Bild, lange drücken zeigt die Aktionen.
struct ReadingCaptureThumb: View {
    static let width: CGFloat = 48
    static let height: CGFloat = 64
    let pageID: String
    let capture: ReadingCapture
    let number: Int

    var body: some View {
        ReadingCaptureImage(pageID: pageID, capture: capture, size: CGSize(width: Self.width * 3, height: Self.height * 3))
            .frame(width: Self.width, height: Self.height)
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(VoicePalette.border))
            .overlay(alignment: .bottomLeading) {
                Text("\(number)").font(.caption2.weight(.semibold).monospacedDigit())
                    .dynamicTypeSize(...DynamicTypeSize.xLarge)
                    .padding(.horizontal, 4).padding(.vertical, 1)
                    .background(.ultraThinMaterial, in: Capsule())
                    .padding(3)
            }
            .overlay(alignment: .topTrailing) {
                if capture.recognizedText.isEmpty {
                    Image(systemName: "exclamationmark.triangle.fill").font(.caption2)
                        .foregroundStyle(VoicePalette.danger).padding(3)
                        .accessibilityHidden(true)
                }
            }
            .contentShape(Rectangle())
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Bild \(number)" + (capture.recognizedText.isEmpty ? ", kein Text erkannt" : ""))
            .accessibilityHint("Öffnet das Bild mit dem erkannten Text.")
            .accessibilityIdentifier("pageCapture")
    }
}

/// Seitenbild verkleinert laden; die Originale können groß sein (bis 40 MB).
struct ReadingCaptureImage: View {
    let pageID: String
    let capture: ReadingCapture
    let size: CGSize
    @State private var image: UIImage?

    var body: some View {
        ZStack {
            Color(.tertiarySystemFill)
            if let image {
                Image(uiImage: image).resizable().scaledToFill()
            } else {
                Image(systemName: "photo").foregroundStyle(VoicePalette.secondaryText)
            }
        }
        .task(id: capture.image) {
            guard let url = ReadingPagesModel.shared.imageURL(capture, page: pageID) else { return }
            let target = size
            image = await Task.detached(priority: .userInitiated) {
                UIImage(contentsOfFile: url.path)?.preparingThumbnail(of: target)
            }.value
        }
    }
}

/// Bild und erkannter Text einer Aufnahme; „Neu erkennen“ von hier aus.
struct ReadingCaptureViewer: View {
    let pageID: String
    let capture: ReadingCapture
    @ObservedObject var pages = ReadingPagesModel.shared
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    ReadingCaptureImage(pageID: pageID, capture: capture, size: CGSize(width: 1600, height: 2200))
                        .aspectRatio(3 / 4, contentMode: .fit)
                        .frame(maxWidth: .infinity)
                        .clipShape(RoundedRectangle(cornerRadius: 12))
                    Text("Erkannter Text").textCase(.uppercase).font(.caption.weight(.medium)).tracking(0.8).foregroundStyle(VoicePalette.secondaryText)
                        .accessibilityAddTraits(.isHeader)
                    Text(capture.recognizedText.isEmpty ? "Auf diesem Bild wurde kein Text erkannt." : capture.recognizedText)
                        .foregroundStyle(capture.recognizedText.isEmpty ? VoicePalette.secondaryText : VoicePalette.text)
                        .textSelection(.enabled)
                }
                .padding(16)
            }
            .background(VoicePalette.background)
            .navigationTitle("Bild")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Schließen") { dismiss() } }
                ToolbarItem(placement: .primaryAction) {
                    Button("Neu erkennen", systemImage: "text.viewfinder") {
                        dismiss()
                        Task { await pages.rerecognize(pageID, captureID: capture.id) }
                    }
                    .disabled(pages.recognizing != nil)
                    .accessibilityIdentifier("captureRerecognize")
                }
            }
        }
    }
}

/// Aufnahmen per Ziehen umsortieren oder entfernen.
struct ReadingCapturesArrange: View {
    let pageID: String
    @ObservedObject var pages = ReadingPagesModel.shared
    @Environment(\.dismiss) private var dismiss
    @State private var removing: ReadingCapture?

    var body: some View {
        let captures = pages.captures(of: pageID)
        NavigationStack {
            List {
                ForEach(Array(captures.enumerated()), id: \.element.id) { index, capture in
                    HStack(spacing: 12) {
                        ReadingCaptureImage(pageID: pageID, capture: capture, size: CGSize(width: 96, height: 128))
                            .frame(width: 48, height: 64).clipShape(RoundedRectangle(cornerRadius: 6))
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Bild \(index + 1)").font(.subheadline.weight(.semibold))
                            Text(capture.recognizedText.isEmpty ? "Kein Text erkannt" : capture.recognizedText)
                                .font(.caption).foregroundStyle(VoicePalette.secondaryText).lineLimit(2)
                        }
                    }
                }
                .onMove { from, to in pages.moveCaptures(pageID, from: from, to: to) }
                .onDelete { offsets in
                    // Einzeln und nur nach Rückfrage: Das Foto lässt sich in der App nicht wiederherstellen.
                    if let i = offsets.first, captures.indices.contains(i) { removing = captures[i] }
                }
            }
            .environment(\.editMode, .constant(.active))
            // Alert statt Aktionsblatt: iOS 26 zeigt dort den Knopf mit cancel-Rolle nicht mehr.
            .alert("Bild entfernen?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                   presenting: removing) { capture in
                Button("Entfernen", role: .destructive) { pages.deleteCapture(pageID, captureID: capture.id) }
                Button("Abbrechen", role: .cancel) {}
            } message: { _ in
                Text("Das Foto wird von der Seite entfernt und lässt sich in der App nicht wiederherstellen. Bearbeiteten Text ändert die App nicht ohne Nachfrage.")
            }
            .navigationTitle("Bilder anordnen")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Fertig") { dismiss() } } }
            .modifier(ReadingPagesFeedback(nested: true))
        }
        .onAppear { ReadingPagesPresentation.shared.arranging = true }
        .onDisappear { ReadingPagesPresentation.shared.arranging = false }
    }
}

// MARK: - Quellen und Rückmeldungen

/// Fotoauswahl und Dokumentkamera für Seiten: ohne `target` entsteht eine neue Seite,
/// sonst werden die Aufnahmen an diese Seite angehängt (am Ende oder nach einer Aufnahme).
struct ReadingPageSources: ViewModifier {
    @Binding var pickingPhotos: Bool
    @Binding var scanning: Bool
    let target: (page: String, after: String?)?
    @ObservedObject var pages = ReadingPagesModel.shared
    @ObservedObject var intake = TextIntakeModel.shared
    @State private var photoItems: [PhotosPickerItem] = []

    func body(content: Content) -> some View {
        content
            .photosPicker(isPresented: $pickingPhotos, selection: $photoItems, maxSelectionCount: TextInbox.maxImages, matching: .images)
            .onChange(of: photoItems) { _, items in
                guard !items.isEmpty else { return }
                photoItems = []
                take(items.map { .photo($0) }, source: "Fotos (Texterkennung)")
            }
            .fullScreenCover(isPresented: $scanning) {
                DocumentScanner { outcome in
                    scanning = false
                    switch outcome {
                    case .cancelled: return
                    case .failed: pages.error = "Der Scan ist fehlgeschlagen. Bitte erneut versuchen."
                    case .scanned(let scan): take((0..<scan.pageCount).map { .scanPage(scan, $0) }, source: "Scan (Texterkennung)")
                    }
                }.ignoresSafeArea()
            }
    }

    private func take(_ sources: [ImageSource], source: String) {
        if let target {
            Task { await pages.append(sources, to: target.page, after: target.after, source: source) }
        } else {
            // R4: Seite öffnet sofort; erkannt wird auf der Seite mit „Bild n von m“.
            if let page = pages.startPage(from: sources, source: source) { intake.openPageID = page.id }
        }
    }
}

/// Fehler und die Wahl bei bearbeitetem Text; hängt am Reiter, damit sie auch nach dem Zurückgehen erscheinen.
struct ReadingPagesFeedback: ViewModifier {
    @ObservedObject var pages = ReadingPagesModel.shared
    @ObservedObject var presentation = ReadingPagesPresentation.shared
    /// Im Blatt „Aufnahmen anordnen“ zeigt dieses Blatt die Wahl selbst (über einem Blatt kann der Reiter nichts zeigen).
    var nested = false

    func body(content: Content) -> some View {
        content
            .alert("Hinweis", isPresented: Binding(get: { presentation.arranging == nested && pages.error != nil }, set: { if !$0 { pages.error = nil } })) {
                Button("OK", role: .cancel) { pages.error = nil }
            } message: { Text(pages.error ?? "") }
            // Eigenes Blatt statt Bestätigungsdialog: iOS blendet dort die Abbrechen-Rolle teils aus, und bei
            // großer Schrift passen drei lange Knöpfe nicht. Wischen schließt = Text behalten.
            .sheet(item: Binding(get: { presentation.arranging == nested ? pages.compositionChoice : nil },
                                 set: { if $0 == nil { cancelChoice() } })) { choice in
                ReadingCompositionChoiceSheet(choice: choice)
            }
    }

    private func cancelChoice() {
        if let choice = pages.compositionChoice { pages.resolve(choice, with: .cancel) }
    }
}

/// Welche Ebene Meldungen zeigt: der Reiter oder das gerade offene Blatt „Aufnahmen anordnen“.
@MainActor
final class ReadingPagesPresentation: ObservableObject {
    static let shared = ReadingPagesPresentation()
    @Published var arranging = false
}

/// Wahl, wenn Aufnahmen geändert wurden, der Seitentext aber schon bearbeitet war. Alle drei Wege sind
/// gleich sichtbar; bei großer Schrift scrollt das Blatt.
struct ReadingCompositionChoiceSheet: View {
    let choice: CompositionChoice
    @ObservedObject var pages = ReadingPagesModel.shared
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    Text("Du hast den Text dieser Seite selbst geändert. Die Änderung an den Bildern ist schon gespeichert. Wie soll der Text weitergehen?")
                        .foregroundStyle(VoicePalette.text)
                        .fixedSize(horizontal: false, vertical: true)
                    option("Meinen Text behalten", detail: "Der Text bleibt, wie er ist.", systemImage: "checkmark.circle",
                           prominent: true, id: "choiceKeep") { pages.resolve(choice, with: .cancel) }
                    if !choice.appendedText.isEmpty {
                        option("Neuen Text unten anhängen", detail: "Der erkannte Text kommt unter deinen Text.", systemImage: "text.append",
                               prominent: false, id: "choiceAppend") { pages.resolve(choice, with: .append) }
                    }
                    option("Text neu aus Bildern bilden", detail: "Deine Änderungen am Text gehen verloren.", systemImage: "arrow.triangle.2.circlepath",
                           prominent: false, destructive: true, id: "choiceReplace") { pages.resolve(choice, with: .replace) }
                }
                .padding(16)
            }
            .background(VoicePalette.background)
            .navigationTitle("Text wurde bearbeitet")
            .navigationBarTitleDisplayMode(.inline)
        }
        // Bei großer Schrift gleich ganz hoch, damit alle Wege ohne Ziehen erreichbar sind.
        .presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.medium, .large])
    }

    private func option(_ title: String, detail: String, systemImage: String, prominent: Bool, destructive: Bool = false,
                        id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Image(systemName: systemImage).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.body.weight(.semibold))
                    Text(detail).font(.subheadline).opacity(0.8)
                }
                .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .padding(12)
            .foregroundStyle(destructive ? VoicePalette.danger : (prominent ? VoicePalette.ink : VoicePalette.text))
            .background(RoundedRectangle(cornerRadius: 12).fill(prominent ? VoicePalette.brand : Color(.secondarySystemGroupedBackground)))
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier(id)
    }
}

// MARK: - Text aufbereiten (lva#786 S3)

/// Regelvorschläge wie am Desktop: jeder einzeln an- oder abwählbar, übernommen wird nur auf dem
/// Stand, aus dem die Vorschläge entstanden sind. Alles läuft auf dem iPhone, ohne KI.
struct ReadingTextPrepareSheet: View {
    let pageID: String
    @ObservedObject var pages = ReadingPagesModel.shared
    @Environment(\.dismiss) private var dismiss
    @State private var stufe: TextAufbereiten.Stufe = .bereinigung
    @State private var vorschlaege: TextAufbereiten.Vorschlaege?
    @State private var angenommen: Set<String> = []
    @State private var laedt = false
    @State private var uebernimmt = false
    @State private var hinweis: String?
    /// Nur das Ergebnis des jüngsten Ladeauftrags zählt (Stufenwechsel, erneutes Laden, Verlassen).
    @State private var auftrag = 0

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Picker("Stufe", selection: $stufe) {
                        Text("Bereinigen").tag(TextAufbereiten.Stufe.bereinigung)
                        Text("Schreibweise").tag(TextAufbereiten.Stufe.format)
                    }
                    .pickerStyle(.segmented)
                    .accessibilityIdentifier("prepareStage")
                } footer: {
                    Text(stufe == .bereinigung
                         ? "Entfernt Seitenzahlen, wiederholte Kopf- und Fußzeilen, Trennungen am Zeilenende, überflüssige Leerzeichen und Zeichenreste."
                         : "Vereinheitlicht Anführungszeichen, Gedankenstriche, Auslassungspunkte, Ligaturen und Listen.")
                }
                if let hinweis {
                    Section { Label(hinweis, systemImage: "exclamationmark.triangle").foregroundStyle(VoicePalette.danger) }
                }
                if laedt {
                    Section { HStack(spacing: 8) { ProgressView(); Text("Vorschläge werden erstellt …") } }
                } else if let v = vorschlaege {
                    if v.aenderungen.isEmpty {
                        Section {
                            Label("Keine Vorschläge. Der Text ist in dieser Stufe schon sauber.", systemImage: "checkmark.circle")
                                .foregroundStyle(VoicePalette.secondaryText)
                        }
                    } else {
                        Section {
                            ForEach(v.aenderungen) { a in
                                // Zusammengehörige Änderungen (z. B. öffnendes und schließendes Anführungszeichen)
                                // nur gemeinsam an- oder abwählen; sonst wäre die Auswahl nicht anwendbar.
                                ReadingPrepareRow(aenderung: a, gruppiert: a.gruppe != nil, an: Binding(
                                    get: { angenommen.contains(a.id) },
                                    set: { an in
                                        let ids = a.gruppe.map { g in v.aenderungen.filter { $0.gruppe == g }.map(\.id) } ?? [a.id]
                                        if an { angenommen.formUnion(ids) } else { angenommen.subtract(ids) }
                                    }))
                            }
                        } header: {
                            HStack {
                                Text("\(angenommen.count) von \(v.aenderungen.count) ausgewählt")
                                Spacer()
                                Button(angenommen.count == v.aenderungen.count ? "Keine" : "Alle") {
                                    angenommen = angenommen.count == v.aenderungen.count ? [] : Set(v.aenderungen.map(\.id))
                                }
                                .textCase(nil)
                                .accessibilityIdentifier("prepareToggleAll")
                            }
                        }
                    }
                }
            }
            .navigationTitle("Text aufbereiten")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    // Während der Übernahme nicht schließbar: Sie schreibt sonst nach dem Schließen weiter.
                    Button("Abbrechen") { auftrag += 1; dismiss() }.disabled(uebernimmt)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(angenommen.isEmpty ? "Übernehmen" : "Übernehmen (\(angenommen.count))") { Task { await uebernehmen() } }
                        .disabled(angenommen.isEmpty || laedt || uebernimmt)
                        .accessibilityIdentifier("prepareApply")
                }
            }
            .task(id: stufe) { await laden() }
            .onDisappear { auftrag += 1 }
        }
        .interactiveDismissDisabled(uebernimmt)
    }

    private func laden() async {
        auftrag += 1
        let meiner = auftrag
        laedt = true
        hinweis = nil
        vorschlaege = nil
        angenommen = []
        do {
            let v = try await pages.aufbereitenVorschlaege(pageID: pageID, stufe: stufe)
            guard meiner == auftrag, !Task.isCancelled else { return }
            vorschlaege = v
            angenommen = Set(v.aenderungen.map(\.id))
        } catch {
            guard meiner == auftrag, !Task.isCancelled else { return }
            hinweis = pages.error ?? "Die Vorschläge konnten nicht erstellt werden."
            pages.error = nil
        }
        laedt = false
    }

    private func uebernehmen() async {
        guard let v = vorschlaege, !laedt else { return }
        uebernimmt = true
        defer { uebernimmt = false }
        do {
            try await pages.uebernehmen(pageID: pageID, angenommen: v.auswahl(angenommen: angenommen))
            dismiss()
        } catch {
            // Meldung hier im Blatt zeigen (über dem Blatt kann der Reiter nichts anzeigen) und neu vorschlagen.
            hinweis = pages.error ?? "Die Änderungen konnten nicht übernommen werden."
            pages.error = nil
            let keep = hinweis
            await laden()
            hinweis = keep
        }
    }
}

struct ReadingPrepareRow: View {
    let aenderung: TextAufbereiten.Aenderung
    let gruppiert: Bool
    @Binding var an: Bool
    @State private var ganz = false

    /// Lang genug, dass drei Zeilen nicht alles zeigen: dann aufklappbar, damit nichts Unsichtbares übernommen wird.
    private var lang: Bool {
        let n = max(aenderung.alt.count, aenderung.neu.count)
        return n > 90 || aenderung.alt.filter(\.isNewline).count > 2 || aenderung.neu.filter(\.isNewline).count > 2
    }

    var body: some View {
        Toggle(isOn: $an) {
            VStack(alignment: .leading, spacing: 4) {
                Text(Self.regelName(aenderung.regel) + (gruppiert ? " · gehört zusammen" : ""))
                    .font(.caption.weight(.semibold)).foregroundStyle(VoicePalette.secondaryText)
                Text(Self.sichtbar(aenderung.alt)).strikethrough().foregroundStyle(VoicePalette.danger).lineLimit(ganz ? nil : 3)
                Text(aenderung.neu.isEmpty ? "(entfernt)" : Self.sichtbar(aenderung.neu))
                    .foregroundStyle(aenderung.neu.isEmpty ? VoicePalette.secondaryText : VoicePalette.success).lineLimit(ganz ? nil : 3)
                if lang {
                    Button(ganz ? "Weniger anzeigen" : "Ganz anzeigen") { ganz.toggle() }
                        .font(.caption).buttonStyle(.borderless)
                        .accessibilityIdentifier("prepareExpand")
                }
            }
            .font(.callout.monospaced())
        }
        .tint(VoicePalette.accent)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(Self.regelName(aenderung.regel)): aus „\(aenderung.alt)“ wird „\(aenderung.neu)“")
        .accessibilityIdentifier("prepareChange")
    }

    /// Leerraum sichtbar machen, sonst sieht „Leerzeile entfernen“ wie nichts aus.
    static func sichtbar(_ s: String) -> String {
        s.replacingOccurrences(of: "\n", with: "⏎")
         .replacingOccurrences(of: "\t", with: "⇥")
         .replacingOccurrences(of: "\u{00AD}", with: "‐")
         .replacingOccurrences(of: " ", with: "·")
    }

    static func regelName(_ regel: String) -> String {
        let namen = [
            "repeated": "Kopf-/Fußzeile", "control": "Steuerzeichen", "pageNumbers": "Seitenzahl", "webNoise": "Webreste",
            "fragments": "Bruchstück", "spaces": "Leerzeichen", "blankLines": "Leerzeilen", "nfc": "Zeichenform",
            "ligaturen": "Ligatur", "weiche_trennstriche": "Trennung", "anfuehrungszeichen": "Anführungszeichen",
            "gedankenstrich": "Gedankenstrich", "auslassung": "Auslassungspunkte", "leerzeichen": "Leerzeichen",
            "listen": "Liste", "format": "Schreibweise",
        ]
        let teile = regel.split(separator: "+").map { namen[String($0)] ?? String($0) }
        return teile.isEmpty ? "Änderung" : teile.joined(separator: ", ")
    }
}

/// Überschrift des Reiters, direkt an der scrollenden Ansicht wie in „Gespräche“ und „Bibliothek“ (lva#1198):
/// An der Gruppe um Lade-, Leer- und Listenzustand stand sie auf dem Gerät klein und mittig (Patrick 05.12.2026),
/// im Simulator mit iOS 26.3 dagegen links.
private struct ReadingTabTitle: ViewModifier {
    func body(content: Content) -> some View {
        content
            .navigationTitle("Vorlesen")
            .toolbarTitleDisplayMode(.inlineLarge)
    }
}
