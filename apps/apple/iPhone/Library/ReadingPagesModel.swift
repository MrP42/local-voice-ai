import Foundation
import Combine

/// Seiten und Originalaufnahmen. Die Oberfläche in S2b nutzt ausschließlich diesen Einstieg.
/// Hintergrundarbeit, die den Abbruch der aufrufenden Aufgabe übernimmt (Codex-Review #1134): sonst liefen
/// abgebrochene Volltextberechnungen weiter und sammelten sich samt Textkopien an.
func cancellableDetached<T: Sendable>(priority: TaskPriority, _ work: @escaping @Sendable () -> T) async -> T {
    let task = Task.detached(priority: priority, operation: work)
    return await withTaskCancellationHandler { await task.value } onCancel: { task.cancel() }
}

@MainActor
final class ReadingPagesModel: ObservableObject {
    static let shared = ReadingPagesModel()

    @Published private(set) var pages: [ReadingPage] = [] { didSet { relist() } }
    /// Liste im Reiter „Vorlesen“: ohne Textfassungen von Bibliotheksbüchern (Patrick 05.12.: Bücher nur in der
    /// Bibliothek). Nur Anzeige: `pages` behält alle Seiten für Sync, Player und Konvertierung.
    @Published private(set) var listed: [ReadingPage] = []
    /// Vorschau und Zeichenzahl je Seite, abseits des Hauptthreads berechnet. Vorher rechnete jede Zeile bei jedem
    /// Zeichnen `ReadingPageListText.preview` und `text.count` über den ganzen Text (Bücher: über 500 000 Zeichen).
    @Published private(set) var summaries: [String: ReadingPageSummary] = [:]
    /// Steigt, wenn sich eine gelistete Seite (Titel, Text) oder die Auswahl ändert; die Textsuche hängt daran
    /// (Codex-Review #1134: sonst blieben Treffer nach Sync, Erkennung oder Bearbeitung veraltet).
    @Published private(set) var listRevision = 0
    private var currentKeys: [String: ReadingPageSummary.Key] = [:]
    private var summaryKeys: [String: ReadingPageSummary.Key] = [:]
    private var summaryTask: Task<Void, Never>?
    private var bookPageIDs: Set<String> = []
    private var libraryBooks: AnyCancellable?
    /// Erst nach dem ersten Laden (abseits des Hauptthreads) gilt eine leere Liste als „keine Seiten“.
    @Published private(set) var loaded = false
    private var initialLoad: Task<Void, Never>?
    @Published private(set) var recognizing: String?
    /// „Bild n von m“ der laufenden Erkennung; `cancelRecognition()` beendet sie nach dem aktuellen Bild.
    @Published private(set) var recognitionProgress: RecognitionProgress?
    @Published var error: String?
    @Published var compositionChoice: CompositionChoice?

    private var recognitionGuard = DraftGuard()
    private let pendingText = PendingTextBuffer()
    private var textTasks: [String: Task<Void, Never>] = [:]
    /// Titeleingaben wie Text entprellt; `prepareForRemote` und `flushPending` sichern sie sofort.
    private var pendingTitles: [String: String] = [:]
    private var titleTasks: [String: Task<Void, Never>] = [:]
    private var syncTask: Task<Void, Never>?
    private var deletionErrors: AnyCancellable?
    private var lastDeletionError: String?

    init() {
        // Kaltstart 27.11.: Das synchrone Parsen aller Seiten hielt den Start ~5 s schwarz (die Reiter entstehen mit
        // dem ersten Bild). Jetzt parst eine Hintergrundaufgabe; danach liest `reload` nur Dateistempel.
        initialLoad = Task { [weak self] in await self?.loadInitial() }
        deletionErrors = LibrarySync.shared.$deletionError.sink { [weak self] message in
            guard let self else { return }
            if let message { self.error = message }
            else if self.error == self.lastDeletionError { self.error = nil }
            self.lastDeletionError = message
        }
        libraryBooks = PhoneLibrary.shared.$books.sink { [weak self] books in
            guard let self else { return }
            let ids = ReadingPageBookFilter.bookPageIDs(books)
            guard ids != self.bookPageIDs else { return }
            self.bookPageIDs = ids
            self.relist()
        }
    }

    /// Liste neu bilden und fehlende oder veraltete Zusammenfassungen im Hintergrund nachrechnen.
    private func relist() {
        let shown = ReadingPageBookFilter.listed(pages, hiding: bookPageIDs)
        // Vollständiger Seitenstand für die Suche (Codex-Review #1134): `ReadingPage ==` vergleicht über den
        // Fingerabdruck und fällt nur bei Abweichung auf den ganzen Inhalt zurück – erkennt also auch gleich lange
        // Änderungen tief im Text, die der Kopf-Hash der Zusammenfassung nicht sieht.
        if shown != listed { listRevision &+= 1 }
        listed = shown
        var keys: [String: ReadingPageSummary.Key] = [:]
        var todo: [(page: ReadingPage, key: ReadingPageSummary.Key)] = []
        for page in shown {
            let key = ReadingPageSummary.Key(page)
            keys[page.id] = key
            if summaryKeys[page.id] != key { todo.append((page, key)) }
        }
        currentKeys = keys
        if summaries.keys.contains(where: { keys[$0] == nil }) {
            summaries = summaries.filter { keys[$0.key] != nil }
            summaryKeys = summaryKeys.filter { keys[$0.key] != nil }
        }
        // Ältere Berechnung immer abbrechen, auch wenn nichts mehr fehlt (Stand A → B → A).
        summaryTask?.cancel()
        summaryTask = nil
        guard !todo.isEmpty else { return }
        let first = summaries.isEmpty
        summaryTask = Task { [weak self] in
            // Beim Tippen im Editor nicht je Zeichen rechnen; die erste Liste ohne Wartezeit.
            if !first { do { try await Task.sleep(nanoseconds: 300_000_000) } catch { return } }
            let done = await cancellableDetached(priority: .userInitiated) {
                var out: [(String, ReadingPageSummary.Key, ReadingPageSummary)] = []
                for item in todo {
                    if Task.isCancelled { break }
                    out.append((item.page.id, item.key, ReadingPageSummary(page: item.page)))
                }
                return out
            }
            guard let self, !Task.isCancelled else { return }
            var summaries = self.summaries
            // Nur übernehmen, was zum aktuellen Seitenstand passt.
            for (id, key, summary) in done where self.currentKeys[id] == key {
                summaries[id] = summary
                self.summaryKeys[id] = key
            }
            self.summaries = summaries
        }
    }

    private func editor() throws -> ReadingPageEditor {
        ReadingPageEditor(store: try LibrarySync.shared.readingPageStore())
    }

    private func loadInitial() async {
        let began = ContinuousClock.now
        if let store = try? LibrarySync.shared.readingPageStore() {
            let root = store.root
            let preloaded = await Task.detached(priority: .userInitiated) { ReadingPageStore.preload(root: root) }.value
            store.adopt(preloaded)
        }
        reload()
        PhoneDiagnostics.note("vorlese-seiten geladen \(pages.count) \(PhoneDiagnostics.ms(since: began))ms")
    }

    func reload() {
        defer { loaded = true }
        do {
            try prepareForRemote()
            adopt(try editor().store.pages())
        } catch { report(error) }
    }

    /// Nur bei echter Änderung veröffentlichen: Zurückgehen löste sonst zwei volle Neuzeichnungen aus
    /// (`onDisappear` der Seite und `onAppear` der Liste). Unveränderte Seiten vergleichen über den Fingerabdruck.
    private func adopt(_ fresh: [ReadingPage]) {
        if fresh != pages { pages = fresh }
    }

    /// Editor-Ende und Szenenwechsel sichern ohne Warten auf die Entprellung.
    func flushPending(_ pageID: String? = nil) {
        do {
            if let pageID { try flushTitle(pageID); try flushText(pageID) }
            else { try prepareForRemote() }
            // Beim Start meldet die Szene zuerst „inaktiv“: Die Liste setzt dann `loadInitial` aus dem Vorladen. Sonst
            // parste dieser Aufruf alle Seiten auf dem Hauptthread (Release-Profil 27.11.: ~340 ms).
            guard loaded else { return }
            adopt(try editor().store.pages())
        } catch { report(error) }
    }

    /// Der Store ruft dies im selben MainActor-Schritt wie seine Konfliktprüfung auf.
    func prepareForRemote() throws {
        for id in Array(pendingTitles.keys) { try flushTitle(id) }
        for id in pendingText.pageIDs { try flushText(id) }
    }

    func captures(of pageID: String) -> [ReadingCapture] {
        do { return try editor().store.captures(for: pageID) }
        catch { report(error); return [] }
    }

    func imageURL(_ capture: ReadingCapture, page pageID: String) -> URL? {
        do { return try editor().store.imageURL(named: capture.image, for: pageID) }
        catch { report(error); return nil }
    }

    func createPage(fromText text: String, title: String?, source: String) -> ReadingPage? {
        let cleaned = TextIntake.clean(text)
        guard !cleaned.isEmpty else { error = "Es gibt noch keinen Text zum Vorlesen."; return nil }
        do {
            let page = try editor().create(text: cleaned, title: pageTitle(title, text: cleaned), source: source)
            changed()
            return page
        } catch { report(error); return nil }
    }

    /// Schnellstart „Einfügen“ in der Liste (Vorlesen-Redesign R3): Text aus der Zwischenablage wird ohne Prüfblatt eine Seite.
    func createPage(pasted text: String) -> ReadingPage? {
        createPage(fromText: text, title: nil, source: "Eingefügter Text")
    }

    /// Lesestand 0…1 der Seite aus demselben gerätelokalen Datensatz, den der Player bucht
    /// (`PhoneLibrary.textKey` → `reading-page:<id>`); nie aus `fortschritt.json`.
    func heardFraction(_ pageID: String) -> Double {
        LibraryProgress.fraction(ReadingPageLocalProgress.record(ReadingPagePlaybackSource.progressPrefix + pageID))
    }

    func canConvert(_ book: LibraryBook) -> Bool { ReadingPageEditor.isConvertible(book) }

    /// Erst dauerhaft sichern; danach entfernt der bestehende Sync-Weg das Buch nach bestätigtem Grabstein.
    /// Nicht im Konto (oder abgemeldet): kein Grabstein möglich, das Buch wird wie bei „Vom iPhone entfernen“ lokal entfernt.
    func convert(book: LibraryBook) -> ReadingPage? {
        let library = PhoneLibrary.shared
        let sync = LibrarySync.shared
        guard canConvert(book) else { error = "Dieses Buch lässt sich nicht in eine Vorlese-Seite umwandeln."; return nil }
        var saved = false
        do {
            let e = try editor()
            let page = try e.convert(book: book, text: { library.text(book) },
                                     progress: library.record(library.textKey(book))) { _ in
                saved = true
                if sync.isSynced(book) { try sync.queueBookDeletion(book) }
                else {
                    library.delete(book)
                    guard !library.books.contains(where: { $0.id == book.id }) else { throw ReadingPageError.persistence }
                }
            }
            guard let page else {
                error = "Die Vorlese-Seite zu diesem Buch wurde bereits gelöscht oder das Buch hat keinen Text."
                return nil
            }
            changed()
            return page
        } catch {
            // Die Seite ist schon gesichert: ehrlich melden, dass nur das Entfernen des Buchs fehlt (erneuter Aufruf ist idempotent).
            if saved {
                changed()
                self.error = "Die Vorlese-Seite ist angelegt, aber das Buch konnte noch nicht aus der Bibliothek entfernt werden. Bitte erneut umwandeln."
            } else { report(error) }
            return nil
        }
    }

    /// Vorlesen-Redesign R4: Seite sofort anlegen und zurückgeben (die Oberfläche öffnet sie), erkannt wird danach
    /// im Hintergrund mit „Bild n von m“ und Abbrechen. Jedes Bild landet einzeln in der Seite.
    func startPage(from sources: [ImageSource], source: String) -> ReadingPage? {
        guard !sources.isEmpty, canRecognize else { return nil }
        do {
            let page = try editor().create(text: "", title: TextIntakeModel.fallbackTitle(), source: source)
            changed()
            Task { await append(sources, to: page.id, after: nil, source: source) }
            return page
        } catch { report(error); return nil }
    }

    /// Abbrechen der Texterkennung: Das gerade gelesene Bild wird noch übernommen, danach endet die Schleife.
    func cancelRecognition() {
        recognitionProgress?.cancel()
    }

    func append(_ sources: [ImageSource], to pageID: String, after captureID: String?, source: String) async {
        guard !sources.isEmpty, canRecognize else { return }
        do {
            try flushText(pageID)
            let e = try editor()
            guard let startTitle = try e.page(pageID)?.title else { return }
            let existing = try e.store.captures(for: pageID)
            if let captureID, !existing.contains(where: { $0.id == captureID }) { return }
            let available = max(0, TextInbox.maxImages - existing.count)
            var notes: [String] = []
            if sources.count > available { notes.append("Nur die ersten \(available) Bilder wurden gelesen.") }
            var total = try existing.reduce(0) { sum, capture in
                sum + (TextInbox.fileSize(try e.store.imageURL(named: capture.image, for: pageID)) ?? 0)
            }
            let batch = Array(sources.prefix(available))
            beginRecognition(pageID)
            recognitionProgress = RecognitionProgress(pageID: pageID, total: batch.count)
            let ticket = recognitionGuard.ticket()
            defer { recognizing = nil; recognitionProgress = nil }
            var added: [ReadingCapture] = []
            var anchor = captureID
            var unreadable = 0, tooBig = 0
            var stopped = false
            for (index, item) in batch.enumerated() {
                // Abbruchvertrag: vor jedem Bild prüfen; Erkanntes ist bereits gespeichert.
                guard recognitionProgress?.mayContinue ?? false else { stopped = true; break }
                if index > 0 { recognitionProgress?.advance() }
                let name = UUID().uuidString + ".image"
                do {
                    let result = try await item.read(total: &total, saving: { data in
                        try e.store.storeImage(data, named: name, for: pageID)
                    })
                    guard recognitionGuard.isValid(ticket), try e.page(pageID) != nil else { return }
                    let capture = ReadingCapture(image: name, recognizedText: result.text, source: source,
                                                 createdMs: PhoneLibrary.nowMs())
                    // Je Bild sofort übernehmen (Zwischenstand gesichert); Text vorher sichern, falls bearbeitet wurde.
                    try flushText(pageID)
                    if let anchor, try !e.store.captures(for: pageID).contains(where: { $0.id == anchor }) {
                        return
                    }
                    let choice = try e.insert([capture], into: pageID, after: anchor)
                    if let choice { compositionChoice = choice }
                    anchor = capture.id
                    added.append(capture)
                    changed()
                } catch TextInbox.Failure.tooLarge { tooBig += 1 }
                catch ReadingPageError.persistence { throw ReadingPageError.persistence }
                catch { unreadable += 1 }
                guard recognitionGuard.isValid(ticket), try e.page(pageID) != nil else { return }
            }
            if stopped { notes.append("Texterkennung abgebrochen: \(added.count) von \(batch.count) Bildern übernommen.") }
            if unreadable > 0 { notes.append("\(unreadable) Bild(er) konnten nicht gelesen werden.") }
            if tooBig > 0 { notes.append("\(tooBig) Bild(er) ausgelassen (je bis 40 MB, zusammen bis 200 MB).") }
            if !added.isEmpty, ReadingCapture.compose(added).isEmpty { notes.append("Auf den Bildern wurde kein Text erkannt.") }
            // Keine leere Waise: Neue Seite ohne ein übernommenes Bild (Abbruch oder kein Bild lesbar) wieder entfernen.
            // Vorher noch nicht gespeicherte Eingaben sichern; wer Text oder Titel getippt hat, behält die Seite –
            // auch wenn die Entprellung den Titel schon gespeichert hat (Codex-Review #1098, zweite Runde).
            if added.isEmpty, captureID == nil {
                let typedTitle = pendingTitles[pageID]?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                try flushText(pageID)
                try flushTitle(pageID)
                if typedTitle.isEmpty, let page = try e.page(pageID), page.title == startTitle,
                   page.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                   try e.store.captures(for: pageID).isEmpty {
                    try e.store.delete(pageID)
                }
            }
            changed()
            error = notes.isEmpty ? nil : notes.joined(separator: " ")
        } catch { report(error) }
    }

    func append(text: String, to pageID: String) {
        perform(pageID) { e in
            guard let page = try e.page(pageID) else { return }
            try e.updateText(pageID, text: ReadingPageEditor.appending(TextIntake.clean(text), to: page.text))
        }
    }

    /// Eine Editor-Fassung, die nicht mehr auf dem aktuellen Stand der Seite aufsetzt, als eigene Seite
    /// sichern (wie eine Sync-Konfliktkopie), statt sie zu verwerfen. Text unverändert, ohne Bereinigung.
    @discardableResult
    func saveConflictCopy(of pageID: String, text: String, title: String? = nil) -> ReadingPage? {
        let typedTitle = title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !typedTitle.isEmpty else { return nil }
        do {
            let e = try editor()
            let base = typedTitle.isEmpty
                ? (try e.page(pageID)?.title ?? pages.first(where: { $0.id == pageID })?.title ?? "Seite")
                : typedTitle
            let copy = try e.create(text: text, title: base + " (nicht übernommene Eingabe)")
            changed()
            return copy
        } catch { report(error); return nil }
    }

    /// Titel aus dem Editor: sofort in `pages` sichtbar, gespeichert nach ~0,8 s Pause.
    func updateTitle(_ pageID: String, title: String) {
        guard let index = pages.firstIndex(where: { $0.id == pageID }) else { return }
        pendingTitles[pageID] = title
        pages[index].title = pageTitle(title, text: pages[index].text)
        titleTasks[pageID]?.cancel()
        titleTasks[pageID] = Task { [weak self] in
            do { try await Task.sleep(nanoseconds: 800_000_000) } catch { return }
            guard let self else { return }
            do {
                if try self.flushTitle(pageID) { self.changed() }
            } catch { self.report(error) }
        }
    }

    func rename(_ pageID: String, to title: String) {
        perform(pageID) { e in
            guard var page = try e.page(pageID) else { return }
            page.title = pageTitle(title, text: page.text)
            try e.store.save(page)
        }
    }

    func updateText(_ pageID: String, text: String) {
        guard text.utf16.count <= TextIntake.maxCharacters else {
            error = "Der Text ist zu lang (höchstens 2 Millionen Zeichen)."; return
        }
        guard let index = pages.firstIndex(where: { $0.id == pageID }) else { return }
        pages[index].text = text
        let revision = pendingText.set(pageID, text: text)
        textTasks[pageID]?.cancel()
        textTasks[pageID] = Task { [weak self] in
            do { try await Task.sleep(nanoseconds: 800_000_000) } catch { return }
            guard let self else { return }
            do {
                if try self.pendingText.flushIfCurrent(pageID, revision: revision, save: { id, text in
                    try self.editor().updateText(id, text: text)
                }) { self.changed() }
            } catch { self.report(error) }
        }
    }

    /// Bereinigung und Typografie bleiben wie am Desktop getrennte Regelstufen.
    func aufbereitenVorschlaege(pageID: String, stufe: TextAufbereiten.Stufe = .bereinigung) async throws -> TextAufbereiten.Vorschlaege {
        try flushText(pageID)
        guard let page = try editor().page(pageID) else { throw ReadingPageError.invalid }
        let text = page.text
        return await Task.detached(priority: .userInitiated) {
            TextAufbereiten.vorschlaege(text, stufe: stufe)
        }.value
    }

    func uebernehmen(pageID: String, angenommen: TextAufbereiten.Auswahl) async throws {
        try flushText(pageID)
        let e = try editor()
        guard let page = try e.page(pageID) else { throw ReadingPageError.invalid }
        let basis = page.text
        let text = try await Task.detached(priority: .userInitiated) {
            try angenommen.anwenden(auf: basis)
        }.value
        // Während der Berechnung können Eingaben, OCR oder Sync die Seite ändern.
        try flushText(pageID)
        guard let current = try e.page(pageID), TextAufbereiten.identisch(current.text, basis) else {
            error = "Die Seite wurde inzwischen geändert. Bitte die Vorschläge erneut erstellen."
            throw TextAufbereiten.Fehler.veraltet
        }
        guard !TextAufbereiten.identisch(text, basis) else { return }
        // ReadingPage hat keine aufbereitete Fassung im Sync-Schema. Die Desktop-
        // Fassungen liegen separat in aufbereitung/, nicht in state.json.
        try e.applyPreparedText(pageID, basis: basis, text: text)
        changed()
    }

    func moveCaptures(_ pageID: String, from: IndexSet, to: Int) {
        perform(pageID) { compositionChoice = try $0.move(pageID, from: from, to: to) }
    }

    func deleteCapture(_ pageID: String, captureID: String) {
        perform(pageID) { compositionChoice = try $0.deleteCapture(pageID, captureID: captureID) }
    }

    func rerecognize(_ pageID: String, captureID: String) async {
        guard canRecognize else { return }
        do {
            try flushText(pageID)
            let e = try editor()
            guard try e.page(pageID) != nil,
                  let capture = try e.store.captures(for: pageID).first(where: { $0.id == captureID }) else { return }
            let url = try e.store.imageURL(named: capture.image, for: pageID)
            beginRecognition(pageID)
            let ticket = recognitionGuard.ticket()
            defer { recognizing = nil }
            var total = 0
            let result: (text: String, bytes: Int)
            do { result = try await ImageSource.file(url, scoped: false).read(total: &total) }
            catch {
                guard recognitionGuard.isValid(ticket), try e.page(pageID) != nil else { return }
                if case TextInbox.Failure.tooLarge = error {
                    self.error = "1 Bild(er) ausgelassen (je bis 40 MB, zusammen bis 200 MB)."
                } else { self.error = "1 Bild(er) konnten nicht gelesen werden." }
                return
            }
            guard recognitionGuard.isValid(ticket), try e.page(pageID) != nil,
                  try e.store.captures(for: pageID).contains(capture) else { return }
            try flushText(pageID)
            compositionChoice = try e.recognized(result.text, pageID: pageID, captureID: captureID)
            changed()
        } catch { report(error) }
    }

    func resolve(_ choice: CompositionChoice, with action: CompositionAction) {
        perform(choice.pageID) { e in
            guard try e.resolve(choice, with: action) else {
                error = "Die Seite wurde inzwischen geändert. Bitte das Bild erneut auswählen."
                compositionChoice = nil
                return
            }
            compositionChoice = nil
        }
    }

    func deletePage(_ pageID: String) {
        do {
            try flushText(pageID)
            // Läuft genau diese Seite, zuerst die Wiedergabe beenden: sonst liest der Player die gelöschte
            // Seite weiter, und der Mini-Player zeigt sie noch (Vorlesen-Redesign R2).
            let playback = LibraryPlayback.shared
            if playback.pageID == pageID { playback.stop() }
            try editor().store.delete(pageID)
            if recognizing == pageID { recognitionGuard.switchTo(nil) }
            if compositionChoice?.pageID == pageID { compositionChoice = nil }
            changed()
        } catch { report(error) }
    }

    func readAloud(_ pageID: String) {
        do {
            try flushText(pageID)
            if let page = try editor().page(pageID) { LibraryPlayback.shared.open(page: page, autoplay: true) }
        } catch { report(error) }
    }

    private var canRecognize: Bool {
        guard recognizing == nil else { error = "Es läuft noch eine Texterkennung. Bitte kurz warten."; return false }
        return true
    }

    private func beginRecognition(_ id: String) {
        recognizing = id
        recognitionGuard.switchTo(UUID())
        error = nil
    }

    @discardableResult
    private func flushTitle(_ id: String) throws -> Bool {
        titleTasks[id]?.cancel(); titleTasks[id] = nil
        guard let title = pendingTitles.removeValue(forKey: id) else { return false }
        let e = try editor()
        // Gelöschte Seite: Die Oberfläche sichert die Eingabe selbst (`saveConflictCopy`).
        guard var page = try e.page(id) else { return false }
        let wanted = pageTitle(title, text: page.text)
        guard wanted != page.title else { return false }
        page.title = wanted
        try e.store.save(page)
        scheduleSync()
        return true
    }

    private func flushText(_ id: String) throws {
        guard pendingText.pageIDs.contains(id) else { return }
        try pendingText.flush(id) { id, text in try editor().updateText(id, text: text) }
        textTasks[id]?.cancel(); textTasks[id] = nil
        scheduleSync()
    }

    private func perform(_ id: String, _ operation: (ReadingPageEditor) throws -> Void) {
        do { try flushText(id); try operation(editor()); changed() }
        catch { report(error) }
    }

    private func changed() { reload(); scheduleSync() }

    private func scheduleSync() {
        syncTask?.cancel()
        syncTask = Task {
            do { try await Task.sleep(nanoseconds: 800_000_000) } catch { return }
            await LibrarySync.shared.run()
        }
    }

    private func pageTitle(_ title: String?, text: String) -> String {
        let typed = (title ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        return typed.isEmpty ? TextIntake.title(for: String(text.prefix(2_000)), fallback: TextIntakeModel.fallbackTitle()) : typed
    }

    private func report(_ failure: Error) {
        if case ReadingPageError.tooLarge = failure {
            error = "Der Text ist zu lang (höchstens 2 Millionen Zeichen)."
        } else {
            error = "Der Text konnte nicht gespeichert werden. Bitte freien Speicher prüfen."
        }
    }
}

/// Was eine Zeile der Seitenliste zeigt. Entsteht abseits des Hauptthreads (`ReadingPagesModel.relist`).
struct ReadingPageSummary: Equatable, Sendable {
    let preview: String?
    let characters: Int

    init(page: ReadingPage) {
        let text = page.text
        preview = text.isEmpty ? nil : ReadingPageListText.preview(text: text, title: page.title)
        characters = text.count
    }

    /// Billiger Stand einer Seite (ohne den ganzen Text zu lesen): Titel, Länge in UTF-8 und Anfang des Texts.
    struct Key: Equatable, Sendable {
        let title: String
        let length: Int
        let head: Int

        init(_ page: ReadingPage) {
            let text = page.text
            title = page.title
            length = text.utf8.count
            var hasher = Hasher()
            for byte in text.utf8.prefix(8_192) { hasher.combine(byte) }
            head = hasher.finalize()
        }
    }
}
