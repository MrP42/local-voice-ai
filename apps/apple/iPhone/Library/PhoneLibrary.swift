import Foundation
import AVFoundation
import PDFKit
import UniformTypeIdentifiers

/// Bibliothek auf dem iPhone (Epic #210). Ablage wie am Desktop:
/// `Documents/Library/<id>/buch.json`, `<id>/text.txt`, `<id>/audio/…`,
/// `fortschritt.json` (Schlüssel → JSON-Text des Fortschrittsdatensatzes).
@MainActor
final class PhoneLibrary: ObservableObject {
    static let shared = PhoneLibrary()

    @Published private(set) var books: [LibraryBook] = [] {
        // Regalwerte gelten je Stand der Bücherliste (Scrollen ruckelte, Time Profiler 27.11.).
        didSet { shelfEntries.removeAll(); shelfAudio.removeAll() }
    }
    /// Für die Legende im Regal; wird beim Neuladen bestimmt, nicht bei jedem Zeichnen.
    @Published private(set) var anyAudioDownloaded = false
    @Published private(set) var progress: [String: String] = [:]
    @Published private(set) var importing = false
    @Published var error: String?
    var coverSearchRunning = false

    let root: URL
    private var saveTask: Task<Void, Never>?

    init(root: URL? = nil) {
        self.root = root ?? FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("Library")
        try? FileManager.default.createDirectory(at: self.root, withIntermediateDirectories: true,
                                                 attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
        PhoneDiagnostics.measure("Bibliothek laden") { reload() }
        // Nachrüstung: ältere Stände legten Hörbücher ins iCloud-Backup. Gemerkt wird ein Buch erst, wenn sein
        // Hörbuchordner existiert und ausgeschlossen ist; sonst prüft der nächste Start erneut. Vorher bei jedem Start
        // je Buch ein Ausschluss vor dem ersten Bild. Spätere Neuanlagen pflegen den Merker selbst (`excludeAudioFromBackup`).
        let retrofit = Self.backupExcludedKey
        var excluded = Set(UserDefaults.standard.stringArray(forKey: retrofit) ?? [])
        let known = excluded.count
        for book in books where !excluded.contains(book.id) {
            let audio = audioDir(book)
            if FileManager.default.fileExists(atPath: audio.path), Self.excludeFromBackup(audio) { excluded.insert(book.id) }
        }
        if excluded.count != known { UserDefaults.standard.set(Array(excluded), forKey: retrofit) }
    }

    /// Hörbücher gehören nicht ins iCloud-Backup: sie liegen im Konto oder
    /// stammen vom Nutzer und machen das Backup sonst mehrere GB groß.
    /// Gilt für den Ordner und alles darin.
    /// Merker der Nachrüstung: Buch-IDs, deren Hörbuchordner existiert und ausgeschlossen ist.
    static let backupExcludedKey = "lva.library.backupExcluded.v2"

    /// Hörbuchordner eines Buchs ausschließen und den Merker pflegen: gesetzt nur bei vorhandenem, ausgeschlossenem
    /// Ordner, sonst entfernt, damit der nächste Start es erneut versucht (Ordner fehlt noch oder Ausschluss scheitert).
    @discardableResult
    static func excludeAudioFromBackup(bookId: String, _ url: URL) -> Bool {
        let ok = FileManager.default.fileExists(atPath: url.path) && excludeFromBackup(url)
        var marked = Set(UserDefaults.standard.stringArray(forKey: backupExcludedKey) ?? [])
        let changed = ok ? marked.insert(bookId).inserted : marked.remove(bookId) != nil
        if changed { UserDefaults.standard.set(Array(marked), forKey: backupExcludedKey) }
        return ok
    }

    /// `true`, wenn der Ordner ausgeschlossen ist oder (noch) nicht existiert; `false` bei einem Fehler.
    @discardableResult
    static func excludeFromBackup(_ url: URL) -> Bool {
        guard FileManager.default.fileExists(atPath: url.path) else { return true }
        var values = URLResourceValues(); values.isExcludedFromBackup = true
        var target = url
        do { try target.setResourceValues(values); return true } catch { return false }
    }

    // MARK: Lesen

    func reload() {
        // Ausstehenden Fortschritt erst sichern, sonst überschreibt das Neuladen ihn.
        if saveTask != nil { flush() }
        invalidateDerived()
        let fm = FileManager.default
        let dirs = (try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? []
        var list: [LibraryBook] = []
        for dir in dirs where dir.hasDirectoryPath || (try? dir.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true {
            guard let data = try? Data(contentsOf: dir.appendingPathComponent("buch.json")),
                  let book = try? JSONDecoder().decode(LibraryBook.self, from: data) else { continue }
            list.append(book)
        }
        books = list.sorted { $0.addedMs > $1.addedMs }
        anyAudioDownloaded = books.contains(where: hasAudio)
        if let data = try? Data(contentsOf: progressURL), let map = try? JSONDecoder().decode([String: String].self, from: data) {
            progress = map
        } else if FileManager.default.fileExists(atPath: progressURL.path) {
            // Unlesbar: beiseitelegen statt beim nächsten Sichern überschreiben (wie am Desktop).
            let aside = root.appendingPathComponent("fortschritt.json.defekt-\(Int64(Date().timeIntervalSince1970 * 1000))")
            try? FileManager.default.moveItem(at: progressURL, to: aside)
            progress = [:]
        }
    }

    var progressURL: URL { root.appendingPathComponent("fortschritt.json") }
    func dir(_ book: LibraryBook) -> URL { root.appendingPathComponent(book.id, isDirectory: true) }
    /// Text des Buchs bzw. der Sicht: `text.txt` gehört der Hauptfassung, jede weitere Fassung hat ihren Text unter
    /// `editions/<fassung>/text.txt` (Sprachfassungen lva#344). Nur Sichten (`editionId`) lesen die Fassungen.
    func textURL(_ book: LibraryBook) -> URL {
        if let id = book.editionId {
            // Unsichere Kennung: kein Text, nie der flache Text einer anderen Fassung (Pfad, den es nicht gibt).
            guard Self.isSafeEditionId(id) else { return dir(book).appendingPathComponent("editions/.ungueltig/text.txt") }
            if id != flatEditionId(book) { return editionTextURL(book, id) }
        }
        return dir(book).appendingPathComponent("text.txt")
    }
    /// Fassung, der die flachen Dateien (`text.txt`, `files.text/cover/audio`) gehören: die Hauptfassung des Senders
    /// (`sync.json`), ohne Vermerk die des Buchs.
    func flatEditionId(_ book: LibraryBook, meta known: SyncMeta? = nil) -> String? {
        (known ?? meta(book)).flatEdition ?? editions(book).primaryId
    }
    func editionTextURL(_ book: LibraryBook, _ editionId: String) -> URL {
        dir(book).appendingPathComponent("editions", isDirectory: true).appendingPathComponent(editionId, isDirectory: true)
            .appendingPathComponent("text.txt")
    }
    /// Kennung kommt vom Netz und landet in Pfaden: wie `valid_edition_id` im Kern.
    static func isSafeEditionId(_ id: String) -> Bool {
        id.hasPrefix("ed_") && id.utf8.count <= 80 && id.utf8.allSatisfy {
            ($0 >= 0x30 && $0 <= 0x39) || ($0 >= 0x41 && $0 <= 0x5a) || ($0 >= 0x61 && $0 <= 0x7a) || $0 == 0x5f || $0 == 0x2d
        }
    }
    func hasText(_ book: LibraryBook) -> Bool { FileManager.default.fileExists(atPath: textURL(book).path) }
    func text(_ book: LibraryBook) -> String? { try? String(contentsOf: textURL(book), encoding: .utf8) }

    /// Hörbuchteile in Hörreihenfolge, nur die vorhandenen.
    func audioURLs(_ book: LibraryBook) -> [URL] {
        guard let audio = book.audio else { return [] }
        return audio.allTracks.map { dir(book).appendingPathComponent("audio").appendingPathComponent($0.file) }
            .filter { FileManager.default.fileExists(atPath: $0.path) }
    }
    func audioDir(_ book: LibraryBook) -> URL { dir(book).appendingPathComponent(AudioOffload.audioFolder, isDirectory: true) }

    /// Je Teil in Hörreihenfolge die Größe der Datei auf dem iPhone, `nil` wenn sie fehlt.
    func localAudioSizes(_ book: LibraryBook) -> [Int64?] {
        (book.audio?.allTracks ?? []).enumerated().map { i, track in
            LibrarySync.fileSize(audioDir(book).appendingPathComponent(LibrarySync.audioFileName(track.file, index: i)))
        }
    }

    /// Liegt überhaupt etwas vom Hörbuch auf dem iPhone? Nur ein Verzeichnisblick, billig genug für Menüs.
    func hasLocalAudio(_ book: LibraryBook) -> Bool { !AudioOffload.audioItems(in: dir(book)).isEmpty }

    /// Belegter Platz durch das Hörbuch auf dem iPhone (mit unfertigen Downloads).
    func localAudioBytes(_ book: LibraryBook) -> Int64 {
        AudioOffload.audioItems(in: dir(book)).reduce(0) { $0 + AudioOffload.bytes(at: $1) }
    }

    /// Freier Speicher für wichtige Daten (wie ihn iOS beim Laden berücksichtigt).
    func freeBytes() -> Int64? {
        try? root.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey]).volumeAvailableCapacityForImportantUsage
    }

    /// Hörbuch vollständig auf dem iPhone, und zwar in der Fassung, die das Konto nennt.
    func hasAudio(_ book: LibraryBook) -> Bool {
        guard let tracks = book.audio?.allTracks, !tracks.isEmpty else { return false }
        let m = meta(book)
        let refs = accountAudio(book, meta: m)
        guard !refs.isEmpty else {  // nur lokal, noch nicht im Konto
            let folder = dir(book).appendingPathComponent("audio")
            return tracks.allSatisfy { FileManager.default.fileExists(atPath: folder.appendingPathComponent($0.file).path) }
        }
        let parts = audioParts(refs)
        return AudioDownload.isCurrent(parts, sizes: parts.map { LibrarySync.fileSize(audioDir(book).appendingPathComponent($0.file)) }, blobs: m.localAudio ?? [:])
    }

    /// Hörbuchteile dieses Buchs bzw. dieser Sicht laut Konto: Die flachen `files.audio` gehören der Hauptfassung
    /// des Senders, weitere Fassungen stehen in `files.editions[<fassung>].audio`.
    func accountAudio(_ book: LibraryBook, meta known: SyncMeta? = nil) -> [BlobRef] {
        let m = known ?? meta(book)
        guard let id = book.editionId else { return m.files.audio }
        return m.files.files(forEdition: id, flat: flatEditionId(book, meta: m)).audio
    }

    // MARK: Kurzbücher vom PC

    func kurzbuecher(_ book: LibraryBook) -> [KurzbuchRef] { meta(book).files.kurzbuecher.filter(\.isUsable) }

    func kurzbuchFile(_ book: LibraryBook, _ ref: KurzbuchRef) -> URL? {
        guard ref.isUsable else { return nil }
        return dir(book).appendingPathComponent("kurzbuch", isDirectory: true).appendingPathComponent(ref.blob + ".md")
    }

    /// Geladen und nicht leer.
    func kurzbuchReady(_ book: LibraryBook, _ ref: KurzbuchRef) -> Bool {
        kurzbuchFile(book, ref).flatMap(LibrarySync.fileSize) == ref.size
    }

    /// Mit Fassung im Namen: Ein neu erzeugtes Kurzbuch beginnt mit eigenem Lesestand.
    private func kurzbuchEntryId(_ bookId: String, _ ref: KurzbuchRef, _ language: String) -> String {
        "\(bookId)_kurzbuch_\(language)_\(ref.blob.prefix(12))"
    }

    /// Kurzbuch als eigener Eintrag für den Player. Er steht nicht im Regal und hat seinen eigenen Lesestand.
    func kurzbuchBook(_ book: LibraryBook, _ ref: KurzbuchRef) -> LibraryBook? {
        guard let language = ref.language, kurzbuchReady(book, ref), let file = kurzbuchFile(book, ref),
              let markdown = try? String(contentsOf: file, encoding: .utf8),
              !markdown.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        var entry = LibraryBook(id: kurzbuchEntryId(book.id, ref, language), title: "\(book.title) · Kurzbuch", addedMs: book.addedMs)
        // Sprache des Kurzbuchs: wählt die Vorlesestimme (lva#352).
        entry.language = language
        kurzbuchParents[entry.id] = book.id
        // Eine echte Buch-Kennung könnte zufällig gleich aussehen: nie in deren Ordner schreiben.
        guard !isRealBookFolder(dir(entry)) else { return nil }
        try? FileManager.default.createDirectory(at: dir(entry), withIntermediateDirectories: true)
        FileManager.default.createFile(atPath: dir(entry).appendingPathComponent(Self.kurzbuchMarker).path, contents: Data())
        try? LibraryText.kurzbuchText(markdown).write(to: textURL(entry), atomically: true, encoding: .utf8)
        copyCover(from: book, to: entry)
        return entry
    }

    /// Alte Fassungen, entfernte Sprachen und deren Klartextkopien samt Lesestand aufräumen.
    func pruneKurzbuecher(_ book: LibraryBook) {
        let refs = kurzbuecher(book)
        let manager = FileManager.default
        let folder = dir(book).appendingPathComponent("kurzbuch", isDirectory: true)
        let keep = Set(refs.map { $0.blob + ".md" })
        for name in (try? manager.contentsOfDirectory(atPath: folder.path)) ?? [] where !keep.contains(name) {
            try? manager.removeItem(at: folder.appendingPathComponent(name))
        }
        removeKurzbuchEntries(bookId: book.id, keeping: Set(refs.compactMap { ref in ref.language.map { kurzbuchEntryId(book.id, ref, $0) } }))
    }

    /// Kennzeichnet einen Ordner als Kurzbuch-Eintrag.
    private static let kurzbuchMarker = "kurzbuch-eintrag"

    private func isRealBookFolder(_ folder: URL) -> Bool {
        FileManager.default.fileExists(atPath: folder.appendingPathComponent("buch.json").path)
    }

    private func removeKurzbuchEntries(bookId: String, keeping: Set<String> = []) {
        let prefix = "\(bookId)_kurzbuch_"
        var changed = false
        for name in (try? FileManager.default.contentsOfDirectory(atPath: root.path)) ?? [] where name.hasPrefix(prefix) && !keeping.contains(name) {
            let folder = root.appendingPathComponent(name)
            // Nur eigene Einträge: Der Name allein beweist nichts, ein Buch könnte so heißen.
            guard FileManager.default.fileExists(atPath: folder.appendingPathComponent(Self.kurzbuchMarker).path), !isRealBookFolder(folder) else { continue }
            if LibraryPlayback.shared.book?.id == name { LibraryPlayback.shared.stop() }
            try? FileManager.default.removeItem(at: root.appendingPathComponent(name))
            progress[Self.storageKey(LibraryProgress.textKey(pageId: name))] = nil
            BookTalkHistoryStore(directory: BookTalkHistoryStore.standardDirectory()).clear(bookId: name)
            changed = true
        }
        if changed { writeProgress() }
    }

    func audioParts(_ refs: [BlobRef]) -> [AudioDownload.Part] {
        refs.enumerated().map { i, ref in
            AudioDownload.Part(blob: ref.blob, size: ref.size, chunks: ref.chunks, file: LibrarySync.audioFileName(ref.file, index: i))
        }
    }

    /// Geladene Fassung einer Hörbuchdatei merken.
    func noteLocalAudio(bookId: String, file: String, blob: String) {
        guard let book = books.first(where: { $0.id == bookId }) else { return }
        var m = meta(book)
        m.localAudio = (m.localAudio ?? [:]).merging([file: blob]) { $1 }
        setMeta(book, m)
    }

    /// Vermerke geladener Teile löschen (Teile wurden entfernt).
    func forgetLocalAudio(bookId: String, files: [String]) {
        guard let book = books.first(where: { $0.id == bookId }) else { return }
        var m = meta(book)
        guard var known = m.localAudio, files.contains(where: { known[$0] != nil }) else { return }
        for f in files { known[f] = nil }
        m.localAudio = known
        setMeta(book, m)
    }

    /// Kapitelliste des Hörbuchs einer Sicht; fehlende Teildauern kommen aus dem Cache der Hörbuchangaben.
    func audioChapterList(_ view: LibraryBook) -> ChapterList {
        let info = cachedAudiobookInfo(view)
        let fallback = info?.chaptersFromFile == false ? (info?.chapters.map(\.durationMs) ?? []) : []
        return EditionSwitch.audioChapters(view.audio, fallbackDurations: fallback)
    }

    /// Sicht auf die Fassung, zu der die flachen Dateien (`files.audio`) gehören; das Buch selbst ohne Fassungen.
    func flatView(_ book: LibraryBook) -> LibraryBook {
        guard book.editionId == nil, (book.editions?.arrayValue?.count ?? 0) > 1, let flat = flatEditionId(book),
              flat != editions(book).primaryId else { return book }
        return view(book, editionId: flat)
    }

    /// Nur die flachen Hörbuchteile (Hauptfassung des Senders) samt `.part` und Staging entfernen; das Hörbuch weiterer
    /// Fassungen und lokale Importe bleiben. Liefert den frei gewordenen Platz.
    func removeFlatAudio(_ book: LibraryBook) -> Int64 {
        let flat = flatView(book)
        let fm = FileManager.default
        let m = meta(book)
        var names = Set(audioParts(m.files.audio).map(\.file))
        for (i, t) in (flat.audio?.allTracks ?? []).enumerated() { names.insert(LibrarySync.audioFileName(t.file, index: i)) }
        var freed: Int64 = 0
        for name in names {
            for url in [audioDir(book).appendingPathComponent(name), audioDir(book).appendingPathComponent(name).appendingPathExtension("part")] {
                freed += LibrarySync.fileSize(url) ?? 0
                try? fm.removeItem(at: url)
            }
        }
        try? fm.removeItem(at: audioDir(book).appendingPathComponent(AudioDownload.stagingFolder))
        forgetLocalAudio(bookId: book.id, files: Array(names))
        invalidateAudioState()
        // Leere Hülle entfernen, damit „nichts lokal“ gilt.
        if ((try? fm.contentsOfDirectory(atPath: audioDir(book).path)) ?? ["x"]).isEmpty { try? fm.removeItem(at: audioDir(book)) }
        return freed
    }

    /// Fortschritt beim Empfang heben (§5.2): die Stelle der gewonnenen Auswahl, wenn der Datensatz älter ist.
    func liftProgress(_ lift: (position: ReadingPositionRef, updated: Double)) {
        guard let rec = LibraryProgress.lifting(record(lift.position.key), to: lift.position, updated: lift.updated) else { return }
        put(lift.position.key, rec)
    }

    /// Dateien entfernen, die das Konto inzwischen ersetzt hat, damit sie neu geladen werden.
    func removeStaleAudio(_ book: LibraryBook) {
        let m = meta(book)
        for part in audioParts(accountAudio(book, meta: m)) {
            let file = audioDir(book).appendingPathComponent(part.file)
            guard let size = LibrarySync.fileSize(file) else { continue }
            if !AudioDownload.isCurrent([part], sizes: [size], blobs: m.localAudio ?? [:]) { try? FileManager.default.removeItem(at: file) }
        }
        invalidateAudioState()
    }

    // MARK: Sync-Metadaten je Buch (`<id>/sync.json`): Dateiverweise im Konto, Stand.

    typealias SyncMeta = LibrarySyncMeta

    /// `sync.json` wird nur über `setMeta` geschrieben; gelesen wird darum aus dem Speicher. Das Regal fragt das je
    /// Kachel und Zeichnen mehrfach ab (Hörbuch geladen? im Konto? Text?), vorher jedes Mal Datei lesen und dekodieren.
    func meta(_ book: LibraryBook) -> SyncMeta {
        if let hit = metaCache[book.id] { return hit ?? SyncMeta(updated: book.addedMs) }
        guard let data = try? Data(contentsOf: dir(book).appendingPathComponent("sync.json")),
              let m = try? JSONDecoder().decode(SyncMeta.self, from: data) else {
            metaCache[book.id] = .some(nil)
            return SyncMeta(updated: book.addedMs)
        }
        metaCache[book.id] = .some(m)
        return m
    }

    /// Dateiverweis nach einem Upload eintragen. Liest frisch, denn während des Uploads kann ein Stern dazugekommen sein.
    func updateFiles(_ book: LibraryBook, _ change: (inout BookFiles) -> Void) {
        setMeta(book, meta(book).updatingFiles(change))
    }

    func setMeta(_ book: LibraryBook, _ meta: SyncMeta) {
        try? FileManager.default.createDirectory(at: dir(book), withIntermediateDirectories: true)
        // Erst vergessen, dann schreiben: Schlägt das Schreiben fehl, liest der nächste Aufruf die Datei.
        metaCache[book.id] = nil
        invalidateAudioState()
        guard (try? JSONEncoder().encode(meta).write(to: dir(book).appendingPathComponent("sync.json"), options: .atomic)) != nil else { return }
        metaCache[book.id] = .some(meta)
    }

    /// Eigene Änderung am Buch: Stand für den Abgleich erhöhen.
    func touch(_ book: LibraryBook) {
        var m = meta(book); m.updated = Self.nowMs(); setMeta(book, m)
    }

    // MARK: Sprachfassungen (lva#344)

    /// Stabile Kennung dieses iPhones für die Register (`device`), nur lokal gespeichert.
    static var deviceTag: String {
        let key = "lva.library.device"
        if let stored = UserDefaults.standard.string(forKey: key), !stored.isEmpty { return stored }
        let fresh = "ios_" + UUID().uuidString.replacingOccurrences(of: "-", with: "").prefix(8).lowercased()
        UserDefaults.standard.set(fresh, forKey: key)
        return fresh
    }

    /// Das Buch, wie es im Regal steht (nie eine Sicht).
    func rawBook(_ id: String) -> LibraryBook? { books.first { $0.id == id } }

    /// Das Buch aus Sicht einer Fassung: Titel, Untertitel, Sprache, Text und Hörbuch der Fassung statt der
    /// Hauptfassung. Kennung, Ordner und Konto bleiben die des Buchs. Alle Zugriffe auf Text, Hörbuch und
    /// Fortschritt (`textURL`, `hasAudio`, `audioKey` …) richten sich nach `editionId`.
    func editionView(_ book: LibraryBook, edition e: BookEdition) -> LibraryBook {
        var view = book
        view.editionId = e.id
        view.title = e.title.trimmingCharacters(in: .whitespaces).isEmpty ? book.title : e.title
        view.subtitle = e.subtitle
        if !e.lang.isEmpty { view.language = e.lang }
        view.text = e.text
        view.audio = e.audio
        return view
    }

    /// Sicht auf die Fassung `editionId`; ohne Sprachfassungen oder bei unbekannter Kennung das Buch selbst.
    func view(_ book: LibraryBook, editionId: String?) -> LibraryBook {
        guard let editionId, book.editions != nil else { return book }
        let editions = self.editions(book)
        guard !editions.synthesized, editions.hasLanguages, let e = editions.edition(editionId) else { return book }
        return editionView(book, edition: e)
    }

    /// Sicht auf die zuletzt aktive Fassung (`reading`, sonst Hauptfassung): für Regal und Buchseite. Ohne
    /// Sprachfassungen ist es das Buch selbst. Billig, solange das Buch nur eine Fassung hat.
    func activeView(_ book: LibraryBook) -> LibraryBook {
        guard (book.editions?.arrayValue?.count ?? 0) > 1 else { return book }
        let key = Self.derivedKey(book)
        if let hit = activeViews[key], hit.book == book { return hit.view }
        let editions = self.editions(book)
        let view = editions.hasLanguages ? editions.readingEdition.map { editionView(book, edition: $0) } ?? book : book
        activeViews[key] = (book, view)
        return view
    }

    // MARK: Abgeleitete Werte je Buch (Regal zeichnet beim Hören laufend neu; Time Profiler 26.11.)

    /// Fassungen eines Buchs. `BookEditions(book:)` dekodiert jede Fassung neu; das kostete im Regal je Zeichnen
    /// und Buch ein Encode/Decode auf dem Hauptthread. Gültig, solange das Buch (bzw. die Sicht) gleich ist.
    func editions(_ book: LibraryBook) -> BookEditions {
        let key = Self.derivedKey(book)
        if let hit = editionsByBook[key], hit.book == book { return hit.editions }
        let editions = BookEditions(book: book)
        if editionsByBook.count > 4096 { editionsByBook.removeAll() }
        editionsByBook[key] = (book, editions)
        return editions
    }

    private var editionsByBook: [String: (book: LibraryBook, editions: BookEditions)] = [:]
    /// `sync.json` je Buch-ID; `.some(nil)` = keine Datei.
    private var metaCache: [String: SyncMeta?] = [:]
    /// Regalwerte je Buch-ID, gültig für den aktuellen Stand von `books` (wird bei jeder Änderung geleert).
    private var shelfEntries: [String: ShelfEntry] = [:]
    /// „Hörbuch geladen/im Konto“ und „Text da“ je Sicht fürs Regal, mit Zeitpunkt (siehe `shelfAudioLifetime`).
    private var shelfAudio: [String: (at: Date, state: ShelfFiles)] = [:]
    private var activeViews: [String: (book: LibraryBook, view: LibraryBook)] = [:]
    /// Dekodierte Fortschrittsdatensätze je Rohtext; der Rohtext ändert sich mit jedem Schreiben.
    private var decodedRecords: [String: ProgressRecord] = [:]

    private static func derivedKey(_ book: LibraryBook) -> String { book.id + "\u{1F}" + (book.editionId ?? "") }

    private func invalidateDerived() {
        editionsByBook.removeAll()
        activeViews.removeAll()
        decodedRecords.removeAll()
        metaCache.removeAll()
        shelfEntries.removeAll()
        shelfAudio.removeAll()
    }

    // MARK: Regal (Scrollen ruckelte beim Hören, Time Profiler 27.11.: `visible` → `audioKey` → `editions` mit
    // vollem `LibraryBook`-Vergleich über PassthroughJSON, je Buch und Sortiervergleich)

    /// Was das Regal je Buch braucht, einmal je Stand von `books` berechnet.
    struct ShelfEntry {
        let view: LibraryBook
        let editions: BookEditions
        let textKey: String
        let audioKey: String
    }

    /// Nur für Bücher aus `books`: Der Eintrag gilt ohne Vergleich, weil jede Änderung an `books` alle Einträge leert.
    func shelfEntry(_ book: LibraryBook) -> ShelfEntry {
        if let hit = shelfEntries[book.id] { return hit }
        let view = activeView(book)
        let entry = ShelfEntry(view: view, editions: editions(book), textKey: textKey(view), audioKey: audioKey(view))
        shelfEntries[book.id] = entry
        return entry
    }

    /// Höchstens so lange gilt „Hörbuch geladen“ im Regal ohne Neuprüfung (Dateien ändern sich auch an Stellen,
    /// die `invalidateAudioState` nicht kennen); Downloads, Löschen und `sync.json` leeren sofort.
    static let shelfAudioLifetime: TimeInterval = 10

    struct ShelfFiles: Equatable {
        /// `hasAudio`
        let audio: Bool
        /// `audioInAccount`
        let audioInAccount: Bool
        /// `hasText`
        let text: Bool
    }

    /// `hasAudio`/`audioInAccount`/`hasText` fürs Regal: dort je Kachel und Zeichnen gefragt, sonst Dateisystem je
    /// Hörbuchteil. Für Bücher und Sichten; der Schlüssel ist ID plus Fassung.
    func shelfFiles(_ view: LibraryBook) -> ShelfFiles {
        let key = Self.derivedKey(view), now = Date()
        if let hit = shelfAudio[key], now.timeIntervalSince(hit.at) < Self.shelfAudioLifetime, now >= hit.at { return hit.state }
        let audio = hasAudio(view)
        let state = ShelfFiles(audio: audio, audioInAccount: !audio && !accountAudio(view).isEmpty, text: hasText(view))
        shelfAudio[key] = (now, state)
        return state
    }

    /// Hörbuchdateien haben sich geändert (Download, Löschen, Abgleich).
    func invalidateAudioState() { shelfAudio.removeAll() }

    /// Liegt etwas zum Hören oder Lesen auf dem iPhone?
    func isPlayable(_ view: LibraryBook) -> Bool { hasText(view) || hasAudio(view) }

    /// Wie `activeView`, aber nur eine Fassung, die sich auf diesem iPhone abspielen lässt: Hat der PC die
    /// Auswahl auf eine noch nicht geladene Fassung gesetzt, öffnet der Player die erste, die da ist.
    func playableView(_ book: LibraryBook) -> LibraryBook {
        let preferred = activeView(book)
        guard preferred.editionId != nil, !isPlayable(preferred) else { return preferred }
        let editions = self.editions(book)
        var order = editions.editions
        if let primary = editions.primary { order.insert(primary, at: 0) }
        for e in order {
            let candidate = editionView(book, edition: e)
            if isPlayable(candidate) { return candidate }
        }
        return preferred
    }

    /// Stelle der Zielfassung in den Fortschritt, dann die Auswahl (`reading`) ins Buch schreiben und das Buch
    /// für den nächsten Abgleich vormerken. Der Fortschritt läuft je Fassung unter `edition.audio_key` bzw.
    /// `text:<seite>:original`, nie unter der Buchkennung. Liefert das Buch (Regal-Stand) oder `nil`, wenn die
    /// Fassung nicht lebt. Gehörte und gelesene Bereiche bleiben; die Stelle zählt nicht als gehört.
    @discardableResult
    /// `stamp`: Quellhash und -fassung des Zieltexts. Die Stelle steht im normalisierten Text; jeder Schreibweg mit
    /// solchen Koordinaten stempelt (`ProgressRecord.stamped`), sonst würde sie beim Öffnen als Rohtext gelesen.
    func writeSwitch(bookId: String, plan: SwitchPlan, length: Double, stamp: (hash: String, edition: String?)? = nil) -> LibraryBook? {
        guard let raw = rawBook(bookId) else { return nil }
        let now = Self.nowMs()
        // Die Stelle zählt im normalisierten Text der Zielfassung: im Register ausweisen (`source_hash`), damit
        // andere Geräte sie beim Heben nicht als Rohzeichen lesen.
        var plan = plan
        if plan.toMedium == .text, let stamp { plan.position.sourceHash = stamp.hash }
        guard let changed = raw.settingReading(edition: plan.to, position: plan.position, device: Self.deviceTag, now: now),
              (try? write(changed)) != nil else { return nil }
        var rec = record(plan.position.key) ?? ProgressRecord(offset: 0, length: 0, updated: 0)
        rec.offset = plan.position.offset
        if length > 0 { rec.length = length }
        rec.unit = plan.toMedium == .audio ? .ms : .chars
        rec.anchor = nil
        rec.finished = nil  // eine als fertig markierte Zielfassung beginnt an der Zielstelle
        rec.updated = now
        if plan.toMedium == .text, let stamp {
            // Ein Datensatz in fremden Koordinaten (zwischenzeitlich eingespielt) darf seine Bereiche nicht unter
            // den eigenen Stempel mitnehmen.
            if rec.sourceHash != stamp.hash { rec.heard = []; rec.read = []; rec.frontier = nil }
            rec = rec.stamped(hash: stamp.hash, edition: stamp.edition)
        }
        put(plan.position.key, rec)
        touch(changed)
        return changed
    }

    /// Stand, den ein Wechsel überschrieben hat, für „Rückgängig“.
    struct SwitchUndo {
        let bookId: String
        let fromEdition: String
        /// Stelle der Quellfassung zum Zeitpunkt des Wechsels.
        let fromPosition: ReadingPositionRef?
        /// Fortschrittsdatensatz der Zielfassung vor dem Wechsel.
        let targetKey: String
        let targetRecord: ProgressRecord?
        /// Spielte es beim Wechsel? Rückgängig startet genauso.
        let wasPlaying: Bool
    }

    /// Rückgängig: Auswahl zurück auf die Quellfassung samt Stelle. Was in der Zielfassung seit dem Wechsel
    /// gehört wurde, bleibt (Vereinigung der Bereiche); Stelle und „fertig“ gelten wie vor dem Wechsel. Datensätze
    /// sind „jetzt“ geschrieben, sonst überstimmte der Wechselstand sie beim nächsten Abgleich.
    @discardableResult
    func undoSwitch(_ undo: SwitchUndo) -> LibraryBook? {
        guard let raw = rawBook(undo.bookId) else { return nil }
        let now = Self.nowMs()
        guard let changed = raw.settingReading(edition: undo.fromEdition, position: undo.fromPosition, device: Self.deviceTag, now: now),
              (try? write(changed)) != nil else { return nil }
        if let restored = LibraryProgress.undoingSwitch(current: record(undo.targetKey), before: undo.targetRecord, now: now) {
            put(undo.targetKey, restored)
        } else {
            removeProgress(undo.targetKey)
        }
        if let from = undo.fromPosition, var source = record(from.key) {
            source.offset = from.offset
            source.updated = now
            put(from.key, source)
        }
        touch(changed)
        return changed
    }

    func removeProgress(_ key: String) {
        guard progress[Self.storageKey(key)] != nil else { return }
        progress[Self.storageKey(key)] = nil
        scheduleSave()
    }

    // MARK: Text weiterer Fassungen

    private func editionTextBlobURL(_ book: LibraryBook, _ editionId: String) -> URL {
        editionTextURL(book, editionId).deletingLastPathComponent().appendingPathComponent("text.blob")
    }

    /// Welcher Blob liegt als Text dieser (weiteren) Fassung auf dem iPhone?
    func editionTextBlob(_ book: LibraryBook, _ editionId: String) -> String? {
        guard Self.isSafeEditionId(editionId), FileManager.default.fileExists(atPath: editionTextURL(book, editionId).path) else { return nil }
        return (try? String(contentsOf: editionTextBlobURL(book, editionId), encoding: .utf8))?.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    func noteEditionText(_ book: LibraryBook, _ editionId: String, blob: String) {
        guard Self.isSafeEditionId(editionId) else { return }
        try? blob.write(to: editionTextBlobURL(book, editionId), atomically: true, encoding: .utf8)
    }

    /// Wechselt die Hauptfassung (am PC), wandern die Texte mit: `text.txt` gehört immer der Hauptfassung, die
    /// bisherige kommt unter `editions/<fassung>/`, die neue wird zu `text.txt`. Nicht mehr lebende Fassungen
    /// verlieren ihren Ordner.
    private func adoptEditionFiles(from old: LibraryBook, to new: LibraryBook, oldFlat: String?, newFlat: String?) {
        guard old.editions != nil || new.editions != nil else { return }
        let after = BookEditions(book: new)
        let fm = FileManager.default
        let folder = dir(new)
        if let a = oldFlat, let b = newFlat, a != b, Self.isSafeEditionId(a), Self.isSafeEditionId(b) {
            let flat = folder.appendingPathComponent("text.txt")
            let hold = folder.appendingPathComponent("text.wechsel")
            let oldHome = editionTextURL(new, a), newHome = editionTextURL(new, b)
            try? fm.removeItem(at: hold)
            if fm.fileExists(atPath: flat.path) { try? fm.moveItem(at: flat, to: hold) }
            if fm.fileExists(atPath: newHome.path) {
                try? fm.moveItem(at: newHome, to: flat)
                try? fm.removeItem(at: editionTextBlobURL(new, b))
            }
            if fm.fileExists(atPath: hold.path) {
                try? fm.createDirectory(at: oldHome.deletingLastPathComponent(), withIntermediateDirectories: true)
                try? fm.removeItem(at: oldHome)
                try? fm.moveItem(at: hold, to: oldHome)
            }
        }
        let live = Set(after.editions.map(\.id))
        let editionsDir = folder.appendingPathComponent("editions", isDirectory: true)
        for name in (try? fm.contentsOfDirectory(atPath: editionsDir.path)) ?? [] where !live.contains(name) {
            try? fm.removeItem(at: editionsDir.appendingPathComponent(name))
        }
    }

    /// Hörbuch liegt im Konto, aber (noch) nicht auf dem iPhone.
    func audioInAccount(_ book: LibraryBook) -> Bool { !accountAudio(book).isEmpty && !hasAudio(book) }

    /// Buch aus dem Abgleich übernehmen (ohne eigenen Stand zu erhöhen).
    func storeRemote(_ book: LibraryBook, meta: SyncMeta) throws {
        // Assistent (Klasse B): Die Textdateien der Fassungen wechseln (`adoptEditionFiles`), bevor `books` das veröffentlicht, und
        // `sync.json` (`flatEdition`) bestimmt, aus welcher Fassung der Text kommt.
        try AssistantContentWatch.shared.around {
            let local = rawBook(book.id)
            let flat = BookEditions.senderPrimary(local: local, incoming: book)
            if let local { adoptEditionFiles(from: local, to: book, oldFlat: flatEditionId(local), newFlat: flat) }
            try write(book)
            var merged = meta
            merged.flatEdition = flat
            merged.sentEditions = self.meta(book).sentEditions
            merged.localAudio = self.meta(book).localAudio  // Lokale Angabe, kommt nicht aus dem Konto.
            setMeta(book, merged)
        }
    }

    func removeRemote(id: String) {
        guard let book = books.first(where: { $0.id == id }) else { return }
        // Assistent (Klasse B): wie `delete`, die Dateien gehen vor der Veröffentlichung in `books`.
        AssistantContentWatch.shared.around {
            removeKurzbuchEntries(bookId: id)
            try? FileManager.default.removeItem(at: dir(book))
            metaCache[book.id] = nil
            BookTalkHistoryStore(directory: BookTalkHistoryStore.standardDirectory()).clear(bookId: book.id)
            for key in allProgressKeys(book) { progress[Self.storageKey(key)] = nil }
            writeProgress()
            reload()
        }
    }

    /// Fortschritt aus dem Abgleich: mit dem eigenen Stand zusammenführen.
    func mergeRemote(_ key: String, _ remote: ProgressRecord) {
        let merged = record(key).map { LibraryProgress.merge($0, remote) } ?? remote
        put(key, merged)
    }

    /// Alle Fortschrittsschlüssel ohne `progress.`-Präfix.
    var progressKeys: [String] { progress.keys.filter { $0.hasPrefix("progress.") }.map { String($0.dropFirst("progress.".count)) } }

    /// Separater lokaler Spiegel erhält auch Historien, deren Buch noch nicht angekommen ist.
    var readingHistories: [SyncedReadingHistory] {
        progress.filter { $0.key.hasPrefix("reading_history.") }.values.compactMap {
            try? JSONDecoder().decode(SyncedReadingHistory.self, from: Data($0.utf8))
        }
    }

    func mergeReadingHistory(_ history: SyncedReadingHistory) throws {
        let old = readingHistories.first { $0.book == history.book }
        let merged = old?.merging(history) ?? history
        progress["reading_history." + history.book] = String(decoding: try JSONEncoder().encode(merged), as: UTF8.self)
        for (key, record) in merged.records { mergeRemote(key, record) }
        // Erst nach dauerhaftem Schreiben darf der Abgleich Revision und
        // Migrationsmarke übernehmen; Schreibfehler gehen an den Pull zurück.
        try writeProgressDurably()
        saveTask?.cancel(); saveTask = nil
    }

    func historiesForSync() -> [SyncedReadingHistory] {
        var histories: [String: SyncedReadingHistory] = [:]
        var owners: [String: String] = [:]
        // Erstes Öffnen der Bibliothek hing 890 ms (Release-Profil 27.11.): Hier entstanden je Buch UND je
        // Fortschrittsschlüssel die Fassungen neu (Encode/Decode) und `progressKeys` wurde je Buch neu gefiltert.
        // Jetzt: Schlüssel einmal nach Einheit ordnen, Fassungen je Buch aus `shelfEntry`. Gleiche Zuordnung:
        // Das letzte passende Buch gewinnt, wie vorher.
        let keys = progressKeys
        var keysByUnit: [String: [String]] = [:]
        for key in keys {
            guard let unit = key.split(separator: ":").dropFirst().first.map(String.init) else { continue }
            keysByUnit[unit, default: []].append(key)
        }
        for book in books {
            let owner = readingBookId(book) ?? book.id
            let editions = shelfEntry(book).editions
            for key in allProgressKeys(book, editions: editions) { owners[key] = owner }
            var units: Set<String> = [book.id]
            if let page = book.text?.pageId { units.insert(page) }
            for edition in editions.editions { if let page = edition.text?.pageId { units.insert(page) } }
            for ref in kurzbuecher(book) { if let language = ref.language { units.insert(kurzbuchEntryId(book.id, ref, language)) } }
            for unit in units { for key in keysByUnit[unit] ?? [] { owners[key] = owner } }
        }
        for history in readingHistories {
            for (key, record) in history.records {
                let owner = owners[key] ?? history.book
                owners[key] = owner
                let next = SyncedReadingHistory(book: owner, records: [key: record])
                histories[owner] = histories[owner]?.merging(next) ?? next
            }
        }
        for key in keys {
            guard let record = record(key) else { continue }
            let hasHistory = !record.readingLog.isEmpty || record.extra["coordinate_history"] != nil
            guard hasHistory || owners[key].flatMap({ histories[$0]?.records[key] }) != nil else { continue }
            // Lose Seiten behalten ihre eigene Einheit, bis die Buchzuordnung bekannt ist.
            guard let book = owners[key] ?? key.split(separator: ":").dropFirst().first.map(String.init) else { continue }
            let next = SyncedReadingHistory(book: book, records: [key: record])
            histories[book] = histories[book]?.merging(next) ?? next
        }
        return histories.values.sorted { $0.book < $1.book }
    }

    /// Schlüssel in `fortschritt.json` wie am Desktop (`progress.<schlüssel>`, progress.ts).
    static func storageKey(_ key: String) -> String { "progress." + key }

    func record(_ key: String) -> ProgressRecord? {
        if key.hasPrefix(ReadingPagePlaybackSource.progressPrefix) { return ReadingPageLocalProgress.record(key) }
        guard let raw = progress[Self.storageKey(key)] else { return nil }
        if let hit = decodedRecords[raw] { return hit }
        guard let rec = try? JSONDecoder().decode(ProgressRecord.self, from: Data(raw.utf8)) else { return nil }
        if decodedRecords.count > 8192 { decodedRecords.removeAll() }
        decodedRecords[raw] = rec
        return rec
    }

    // MARK: Stimme je Buchsprache (lva#352)

    /// Roh-JSON eines `tts.voice.*`-Eintrags (liegt wie am Desktop in `fortschritt.json`).
    func voicePrefRaw(_ key: String) -> String? { progress[key] }
    var voicePrefKeys: [String] { progress.keys.filter { $0.hasPrefix(VoicePrefs.prefix) }.sorted() }
    func setVoicePrefRaw(_ key: String, _ raw: String) {
        guard key.hasPrefix(VoicePrefs.prefix), progress[key] != raw else { return }
        progress[key] = raw
        scheduleSave()
    }

    func textKey(_ book: LibraryBook) -> String {
        if book.id.hasPrefix("page:"), ReadingPage.validID(String(book.id.dropFirst(5))) {
            return ReadingPagePlaybackSource.progressPrefix + String(book.id.dropFirst(5))
        }
        return LibraryProgress.textKey(pageId: book.text?.pageId ?? book.id)
    }
    /// Fortschrittsschlüssel des Hörbuchs: der der Fassung, die dieses Buch (bzw. diese Sicht) darstellt, und nie
    /// aus der Buchkennung abgeleitet, wenn Fassungen da sind (`edition.audio_key`, Spezifikation §4).
    func audioKey(_ book: LibraryBook) -> String {
        guard book.editions != nil else { return LibraryProgress.audioKey(bookId: book.id) }
        let editions = self.editions(book)
        return (editions.edition(book.editionId) ?? editions.primary)?.audioKey ?? LibraryProgress.audioKey(bookId: book.id)
    }

    /// Alle Fortschrittsschlüssel des Buchs, über alle Fassungen (zum Löschen).
    func allProgressKeys(_ book: LibraryBook, editions known: BookEditions? = nil) -> [String] {
        var keys = [textKey(book), LibraryProgress.audioKey(bookId: book.id), audioKey(book), "reading:\(book.id)"]
        for e in (known ?? editions(book)).editions {
            keys.append(e.audioKey)
            if let t = e.textKey { keys.append(t) }
        }
        return Array(Set(keys))
    }

    // MARK: Schreiben

    private var kurzbuchParents: [String: String] = [:]

    func readingBookId(_ book: LibraryBook) -> String? {
        if book.id.hasPrefix("page:") { return nil }
        return kurzbuchParents[book.id] ?? book.id
    }

    func isKurzbuch(_ book: LibraryBook) -> Bool { kurzbuchParents[book.id] != nil }

    /// Gerätekennung bleibt auch ohne Konto stabil; keine Hardwarekennung und kein Anzeigename.
    var readingDevice: String {
        let defaults = UserDefaults.standard
        let key = "lva.reading.device"
        if let known = defaults.string(forKey: key) { return known }
        let id = UUID().uuidString.lowercased(); defaults.set(id, forKey: key); return id
    }

    func noteReading(_ entry: ReadingLogEntry, bookId: String) {
        let key = "reading:\(bookId)"
        var rec = record(key) ?? ProgressRecord(offset: 0, length: 0, updated: 0)
        rec.readingLog = ReadingLogEntry.union(rec.readingLog + [entry])
        rec.updated = max(rec.updated, entry.endMs)
        put(key, rec)
    }

    /// Eigener Stand dieses Geräts: überschreibt wie `saveProgress` am Desktop.
    /// Zusammengeführt wird nur beim Abgleich mit anderen Geräten (Sync).
    func put(_ key: String, _ rec: ProgressRecord) {
        if key.hasPrefix(ReadingPagePlaybackSource.progressPrefix) {
            ReadingPageLocalProgress.put(key, rec)
            return
        }
        var saved = record(key).map { LibraryProgress.merge(rec, $0) } ?? rec
        if rec.finished == false { saved.finished = false }
        guard let data = try? JSONEncoder().encode(saved), let text = String(data: data, encoding: .utf8) else { return }
        progress[Self.storageKey(key)] = text
        scheduleSave()
    }

    func setFinished(_ book: LibraryBook, _ finished: Bool) {
        var copy = book; copy.finished = finished
        try? write(copy)
        touch(copy)
        if !finished {
            for key in allProgressKeys(book) {
                guard var rec = record(key), rec.finished == true else { continue }
                rec.finished = false; rec.updated = Self.nowMs()
                put(key, rec)
            }
        }
        reload()
    }

    func setFavorite(_ book: LibraryBook, _ favorite: Bool, pendingFields: String?) {
        var copy = book; copy.favorite = favorite
        try? write(copy)
        var m = meta(copy)
        if m.pendingFavorite == nil { m.pendingFields = pendingFields }  // Zweiter Tipp: Der erste Stand gilt.
        m.updated = Self.nowMs(); m.pendingFavorite = favorite
        setMeta(copy, m)
    }

    func clearPendingFavorite(bookId: String) {
        guard let book = books.first(where: { $0.id == bookId }) else { return }
        var m = meta(book); m.pendingFavorite = nil; m.pendingFields = nil; setMeta(book, m)
    }

    func flush() {
        saveTask?.cancel(); saveTask = nil
        writeProgress()
    }

    private func scheduleSave() {
        saveTask?.cancel()
        saveTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 800_000_000)
            guard !Task.isCancelled else { return }
            self?.writeProgress()
        }
    }

    private func writeProgress() {
        try? writeProgressDurably()
    }

    private func writeProgressDurably() throws {
        let data = try JSONEncoder().encode(progress)
        try data.write(to: progressURL, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    func write(_ book: LibraryBook) throws {
        var book = book
        if book.editionId != nil {
            // Eine Sicht auf eine Sprachfassung gehört nie in `buch.json` (Titel, Text und Hörbuch der Hauptfassung
            // würden überschrieben): Es zählen nur die Angaben, die sich am Buch selbst ändern.
            guard var raw = rawBook(book.id) else { return }
            raw.finished = book.finished; raw.favorite = book.favorite
            book = raw
        }
        let enc = JSONEncoder(); enc.outputFormatting = [.prettyPrinted, .sortedKeys]
        try FileManager.default.createDirectory(at: dir(book), withIntermediateDirectories: true)
        try enc.encode(book).write(to: dir(book).appendingPathComponent("buch.json"), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        // Sofort sichtbar, damit ein zweites Format im selben Import das Buch findet.
        if let i = books.firstIndex(where: { $0.id == book.id }) { books[i] = book } else { books.insert(book, at: 0) }
    }

    func delete(_ book: LibraryBook) {
        // Assistent (Klasse B): Die Dateien verschwinden vor der Veröffentlichung in `books`; die Meldung kommt deshalb vorher.
        AssistantContentWatch.shared.around {
            removeKurzbuchEntries(bookId: book.id)
            try? FileManager.default.removeItem(at: dir(book))
            metaCache[book.id] = nil
            BookTalkHistoryStore(directory: BookTalkHistoryStore.standardDirectory()).clear(bookId: book.id)
            for key in allProgressKeys(book) { progress[Self.storageKey(key)] = nil }
            writeProgress()
            reload()
        }
    }

    // MARK: Import

    static let textTypes: [UTType] = [.epub, .pdf, .plainText, UTType(filenameExtension: "md") ?? .plainText]
    static let audioTypes: [UTType] = [.mp3, .mpeg4Audio, .audio, UTType(filenameExtension: "m4b") ?? .audio]
    static var importTypes: [UTType] { textTypes + audioTypes }

    enum Kind { case text, audio, drm, unknown }
    static func kind(of url: URL) -> Kind {
        switch url.pathExtension.lowercased() {
        case "epub", "pdf", "txt", "md", "markdown": return .text
        case "mp3", "m4a", "m4b", "aac", "wav", "flac", "ogg", "opus": return .audio
        case "aax", "aa", "aaxc": return .drm
        default: return .unknown
        }
    }

    /// Dateien aus dem Dateiwähler. Mehrere Audiodateien zusammen werden ein
    /// mehrteiliges Hörbuch (nach Dateinamen sortiert); jede Textdatei ein Buch.
    /// Passt ein neues Buch zu einem vorhandenen (gleicher Titel), wird die
    /// Fassung angehängt statt einen zweiten Eintrag anzulegen.
    func importFiles(_ urls: [URL]) async {
        importing = true; defer { importing = false; reload() }
        error = nil
        var audio: [URL] = []
        var problems: [String] = []
        for url in urls {
            switch Self.kind(of: url) {
            case .text:
                do { try await importText(url) }
                catch is CancellationError { return }
                catch ScanImportError.tooManyPages(let n) { problems.append("\(url.lastPathComponent) (\(n) Seiten ohne Text, höchstens \(ImageTextReader.maxScannedPages) per Texterkennung)") }
                catch ScanImportError.reviewBusy { problems.append("\(url.lastPathComponent) (Scan: erst den offenen Text vorlesen oder verwerfen)") }
                catch { problems.append(url.lastPathComponent) }
            case .audio: audio.append(url)
            case .drm: problems.append("\(url.lastPathComponent) (DRM-geschützt, z. B. Audible AAX)")
            case .unknown: problems.append("\(url.lastPathComponent) (Format unbekannt)")
            }
        }
        if !audio.isEmpty {
            do { try await importAudio(audio.sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedAscending }) }
            catch { problems.append("Hörbuch: \(error.localizedDescription)") }
        }
        if !problems.isEmpty { error = "Nicht importiert: " + problems.joined(separator: ", ") }
    }

    private func access<T>(_ url: URL, _ body: () throws -> T) rethrows -> T {
        let ok = url.startAccessingSecurityScopedResource()
        defer { if ok { url.stopAccessingSecurityScopedResource() } }
        return try body()
    }

    private func importText(_ url: URL) async throws {
        let ext = url.pathExtension.lowercased()
        let data: Data = try access(url) { try Data(contentsOf: url) }
        // Entpacken und Text gewinnen abseits des Haupt-Threads.
        let extraction = Task.detached(priority: .userInitiated) {
            () throws -> (ExtractedBook, Bool) in
            try Task.checkCancellation()
            switch ext {
            case "epub": return (try BookText.epub(data), false)
            case "pdf":
                guard let pdf = PDFDocument(data: data) else { throw BookTextError.corrupt("PDF") }
                // Seiten ohne Textschicht (Scan, auch einzelne Seiten in gemischten PDFs) lokal per
                // Texterkennung lesen (Apple Vision, kein Netz). Obergrenze vorab, nicht still gekürzt.
                let layers = try (0..<pdf.pageCount).map { i -> String in
                    try Task.checkCancellation()
                    return pdf.page(at: i)?.string?
                        .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                }
                let missing = layers.filter(\.isEmpty).count
                guard missing <= ImageTextReader.maxScannedPages else { throw ScanImportError.tooManyPages(missing) }
                let pages = try layers.enumerated().compactMap { i, layer -> String? in
                    try Task.checkCancellation()
                    guard layer.isEmpty else { return layer }
                    guard let page = pdf.page(at: i) else { return nil }
                    let text = try ImageTextReader.text(ofScannedPage: page)
                    return text.isEmpty ? nil : text
                }
                guard !pages.isEmpty else { throw BookTextError.empty }
                let attrs = pdf.documentAttributes
                // Erste Seite als Titelbild; PDFs tragen kein eigenes Cover.
                let first = pdf.page(at: 0)?.thumbnail(of: CGSize(width: 900, height: 1300), for: .mediaBox).jpegData(compressionQuality: 0.85)
                return (ExtractedBook(title: attrs?[PDFDocumentAttribute.titleAttribute] as? String,
                                      authors: (attrs?[PDFDocumentAttribute.authorAttribute] as? String).map { [$0] } ?? [], language: nil,
                                      text: pages.joined(separator: "\n\n"), cover: first), missing > 0)
            default: return (ExtractedBook(title: nil, authors: [], language: nil, text: try BookText.plain(data)), false)
            }
        }
        // Ein abgebrochener Import muss auch den abseits laufenden PDF-Durchgang abbrechen.
        let (extracted, scanned) = try await withTaskCancellationHandler {
            try Task.checkCancellation()
            let result = try await extraction.value
            try Task.checkCancellation()
            return result
        } onCancel: {
            extraction.cancel()
        }
        // Erkannter Text (Scan) geht wie Fotos erst ins Prüfblatt; „Vorlesen“ legt ihn dort an.
        if scanned {
            let title = extracted.title?.isEmpty == false ? extracted.title! : url.deletingPathExtension().lastPathComponent
            guard TextIntakeModel.shared.openReview(title: title, text: extracted.text, source: "\(url.lastPathComponent) (Texterkennung)") else {
                throw ScanImportError.reviewBusy
            }
            return
        }
        let title = (extracted.title?.isEmpty == false ? extracted.title! : url.deletingPathExtension().lastPathComponent)
        var book = match(title: title) ?? LibraryBook(id: Self.newId(), title: title, authors: extracted.authors,
                                                       coverSource: "generated", addedMs: Self.nowMs())
        if book.authors.isEmpty { book.authors = extracted.authors }
        if book.language == nil { book.language = extracted.language }
        if book.description?.isEmpty != false { book.description = extracted.description }
        book.text = LibraryTextVersion(pageId: "ios_\(book.id)", origin: "document", sourceName: url.lastPathComponent)
        // Assistent (Klasse B): Ein gleichnamiges Buch bekommt hier einen neuen Text (`match`): Die Meldung kommt VOR dem ersten
        // Schreiben (`buch.json`, Text, Angaben) und endet danach; `books` sieht der Durchgang der Indexierung erst nach dem Text.
        try AssistantContentWatch.shared.around {
            // Cover aus dem EPUB wie am Desktop; ein vorhandenes echtes Cover bleibt.
            var newCover = false
            if let cover = extracted.cover, coverURL(book) == nil || book.coverSource == "generated" {
                try write(book)
                storeCover(cover, for: book)
                if coverURL(book) != nil { book.coverSource = "file"; newCover = true }
            }
            try write(book)
            try extracted.text.write(to: textURL(book), atomically: true, encoding: .utf8)
            var m = meta(book); m.files.text = nil; if newCover { m.files.cover = nil }; m.updated = Self.nowMs(); setMeta(book, m)
        }
    }

    private func importAudio(_ urls: [URL]) async throws {
        let title = Self.commonTitle(urls)
        var book = match(title: title) ?? LibraryBook(id: Self.newId(), title: title, addedMs: Self.nowMs())
        try FileManager.default.createDirectory(at: dir(book), withIntermediateDirectories: true)
        let audioDir = dir(book).appendingPathComponent("audio", isDirectory: true)
        // Erst vollständig in einen neuen Ordner kopieren, dann tauschen: ein
        // Abbruch lässt das bisherige Hörbuch unverändert.
        let staging = dir(book).appendingPathComponent("audio.neu-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: staging, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: staging) }
        var tracks: [LibraryAudioTrack] = []
        for (i, url) in urls.enumerated() {
            let name = String(format: "teil_%03d.%@", i + 1, url.pathExtension.lowercased())
            let target = staging.appendingPathComponent(name)
            try await Task.detached(priority: .userInitiated) {
                let ok = url.startAccessingSecurityScopedResource()
                defer { if ok { url.stopAccessingSecurityScopedResource() } }
                try FileManager.default.copyItem(at: url, to: target)
            }.value
            let seconds = try? await AVURLAsset(url: target).load(.duration).seconds
            tracks.append(LibraryAudioTrack(file: name, title: url.deletingPathExtension().lastPathComponent,
                                            durationMs: seconds.flatMap { $0.isFinite ? $0 * 1000 : nil }))
        }
        // Durations wurden aus der Kopie gelesen; die Namen bleiben beim Tausch gleich.
        if FileManager.default.fileExists(atPath: audioDir.path) {
            _ = try FileManager.default.replaceItemAt(audioDir, withItemAt: staging)
        } else {
            try FileManager.default.moveItem(at: staging, to: audioDir)
        }
        Self.excludeAudioFromBackup(bookId: book.id, audioDir)
        // Angaben aus den Dateien (M4B/M4A-Atome, ID3): Titel, Personen, Cover, Kapitel.
        var fileInfos: [AudiobookFileInfo] = []
        var artwork: Data?
        for t in tracks {
            let r = await AudiobookMetadataReader.read(audioDir.appendingPathComponent(t.file))
            fileInfos.append(r.file)
            if artwork == nil { artwork = r.artwork }
        }
        let found = AudiobookInfo.combine(fileInfos.map(\.info))
        let isNew = !books.contains { $0.id == book.id }
        // Ein Teil: Titel-Atom ist der Buchtitel; mehrere Teile: Album ist der Buchtitel.
        // Ohne Album bleibt bei mehreren Teilen der gemeinsame Dateiname (Teiltitel wäre „Kapitel 1“).
        let fileTitle = tracks.count > 1 ? found.album : (found.title ?? found.album)
        // Nur bei neuen Einträgen; das Audio liegt schon im Ordner dieses Eintrags.
        if isNew, let fileTitle, fileTitle.count >= 2 { book.title = fileTitle }
        if book.authors.isEmpty { book.authors = found.authors }
        if book.subtitle == nil { book.subtitle = found.subtitle }
        if book.publisher == nil { book.publisher = found.publisher }
        if book.publishDate == nil { book.publishDate = found.releaseDate }
        if book.description == nil { book.description = found.summary }
        if book.language == nil { book.language = found.language }
        let total = tracks.allSatisfy { $0.durationMs != nil } ? tracks.reduce(0) { $0 + ($1.durationMs ?? 0) } : nil
        // Neue Audiodateien: alte Zeitachse und alter Hörstand passen nicht mehr.
        let replaced = book.audio != nil
        book.audio = LibraryAudioVersion(file: tracks.first?.file ?? "", durationMs: total, tracks: tracks.count > 1 ? tracks : [], sync: [])
        if replaced { progress[Self.storageKey(audioKey(book))] = nil; scheduleSave() }
        if tracks.count == 1 { book.audio?.durationMs = tracks[0].durationMs }
        if !found.narrators.isEmpty { book.audio?.narrator = found.narrators.joined(separator: ", ") }
        try write(book)
        if let artwork, coverURL(book) == nil || book.coverSource == "generated" {
            storeCover(artwork, for: book)
            if coverURL(book) != nil {
                book.coverSource = "file"; try write(book)
                var m = meta(book); m.files.cover = nil; setMeta(book, m)  // neues Cover hochladen
            }
        }
        var info = found
        info.chapters = AudiobookChapters.merge(files: fileInfos, tracks: book.audio?.allTracks ?? tracks)
        info.chaptersFromFile = fileInfos.contains { !$0.chapters.isEmpty }
        saveAudiobookInfo(info, for: book)
        var m = meta(book); m.files.audio = []; m.updated = Self.nowMs(); setMeta(book, m)
    }

    private func match(title: String) -> LibraryBook? {
        let key = Self.normalized(title)
        return books.first { Self.normalized($0.title) == key }
    }

    static func normalized(_ s: String) -> String {
        s.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: Locale(identifier: "de"))
            .components(separatedBy: CharacterSet.alphanumerics.inverted).filter { !$0.isEmpty }.joined(separator: " ")
    }

    /// Gemeinsamer Titel mehrerer Teile: längster gemeinsamer Anfang ohne Teilnummer.
    static func commonTitle(_ urls: [URL]) -> String {
        let names = urls.map { $0.deletingPathExtension().lastPathComponent }
        guard var prefix = names.first else { return "Hörbuch" }
        for n in names.dropFirst() { while !n.hasPrefix(prefix) { prefix.removeLast() } }
        let cleaned = prefix.replacingOccurrences(of: #"[\s\-_.(]*(teil|part|cd|track|kapitel)?[\s\-_.]*\d*$"#, with: "",
                                                  options: [.regularExpression, .caseInsensitive]).trimmingCharacters(in: .whitespaces)
        return cleaned.count >= 3 ? cleaned : (names.count == 1 ? names[0] : "Hörbuch")
    }

    static func nowMs() -> Double { (Date().timeIntervalSince1970 * 1000).rounded() }
    /// `book_<ms>` wie am Desktop, mit Zufallsanhang gegen Kollisionen im selben Import.
    static func newId() -> String { "book_\(Int64(nowMs()))_\(UUID().uuidString.prefix(6).lowercased())" }
}
