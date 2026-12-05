import Foundation
import CryptoKit

public enum CompositionAction: Sendable { case replace, append, cancel }

/// Die Wahl gilt genau für diesen Text und diese Aufnahmefolge, nicht für spätere Änderungen.
public struct CompositionChoice: Identifiable, Equatable, Sendable {
    public let id = UUID()
    public let pageID: String
    public let currentText: String
    public let proposedText: String
    public let appendedText: String
    public let captures: [ReadingCapture]
}

/// Nur ein Adapter für den Einheits-Player. Dieser Wert wird nie als Bibliotheksbuch gespeichert.
public struct ReadingPagePlaybackSource: Sendable {
    public static let progressPrefix = "reading-page:"
    public let book: LibraryBook
    public let text: String
    public init(page: ReadingPage) {
        var book = LibraryBook(id: "page:" + page.id, title: page.title, addedMs: 0)
        book.text = LibraryTextVersion(pageId: page.id, origin: "page")
        self.book = book; text = page.text
    }
}

/// Gerätelokaler Lesestand, absichtlich außerhalb von `fortschritt.json` und dessen Sync-Schlüsseln.
public enum ReadingPageLocalProgress {
    public static func record(_ key: String, defaults: UserDefaults = .standard) -> ProgressRecord? {
        guard key.hasPrefix(ReadingPagePlaybackSource.progressPrefix), let data = defaults.data(forKey: key) else { return nil }
        return try? JSONDecoder().decode(ProgressRecord.self, from: data)
    }
    public static func put(_ key: String, _ record: ProgressRecord, defaults: UserDefaults = .standard) {
        guard key.hasPrefix(ReadingPagePlaybackSource.progressPrefix), let data = try? JSONEncoder().encode(record) else { return }
        defaults.set(data, forKey: key)
    }
}

/// Synchroner Textpuffer. Die Uhr/Planung bleibt beim Aufrufer; alte Entprellungs-
/// Rückrufe dürfen neuere Eingaben nicht vorzeitig speichern.
@MainActor
public final class PendingTextBuffer {
    private var entries: [String: (text: String, revision: Int)] = [:]
    private var revision = 0
    public init() {}
    public var pageIDs: [String] { entries.keys.sorted() }

    @discardableResult
    public func set(_ id: String, text: String) -> Int {
        revision += 1
        entries[id] = (text, revision)
        return revision
    }

    public func flush(_ pageID: String? = nil, save: (String, String) throws -> Void) throws {
        for id in pageID.map({ [$0] }) ?? pageIDs {
            guard let entry = entries[id] else { continue }
            try save(id, entry.text)
            if entries[id]?.revision == entry.revision { entries[id] = nil }
        }
    }

    @discardableResult
    public func flushIfCurrent(_ id: String, revision: Int, save: (String, String) throws -> Void) throws -> Bool {
        guard entries[id]?.revision == revision else { return false }
        try flush(id, save: save)
        return true
    }
}

/// Plattformunabhängige Bearbeitung; OCR liegt beim iPhone-Model.
@MainActor
public final class ReadingPageEditor {
    public let store: ReadingPageStore
    public init(store: ReadingPageStore) { self.store = store }
    public func page(_ id: String) throws -> ReadingPage? { try store.page(id) }

    public func create(text: String, title: String, source: String? = nil) throws -> ReadingPage {
        try Self.validate(text)
        var page = try ReadingPage(title: title)
        page.text = text
        if let source { page.source = Self.intakeSource(source) }
        try store.save(page)
        try store.setCaptures([], for: page.id, composedText: "")
        return page
    }

    public static func intakeSource(_ source: String) -> String {
        switch source {
        case "Fotos (Texterkennung)": return "iPhone-Foto"
        case "Scan (Texterkennung)": return "iPhone-Scan"
        default: return "iPhone-Text"
        }
    }

    /// Nur Foto-/Scan-Bücher aus der Texterkennung am iPhone, ohne Hörbuch und ohne Sprachfassungen.
    public static func isConvertible(_ book: LibraryBook) -> Bool {
        guard let version = book.text, version.origin == "document", version.pageId == "ios_" + book.id,
              book.audio == nil, book.editions == nil, book.editionId == nil else { return false }
        return ["Fotos (Texterkennung)", "Scan (Texterkennung)"].contains(version.sourceName ?? "")
    }

    /// Stabile Zuordnung auch nach einem Abbruch vor dem Entfernen des Buchs.
    /// Text unverändert übernehmen: Bereinigung würde Lesepositionen verschieben.
    public func convert(book: LibraryBook, text: () -> String?, progress: ProgressRecord? = nil,
                        defaults: UserDefaults = .standard, afterSave: (ReadingPage) throws -> Void) throws -> ReadingPage? {
        guard Self.isConvertible(book), let version = book.text else { return nil }
        let digest = SHA256.hash(data: Data(book.id.utf8)).map { String(format: "%02x", $0) }.joined()
        let id = "page_" + String(digest.prefix(59))
        // Eine inzwischen gelöschte Zielseite nicht wiederbeleben.
        guard try !store.isDeleted(id) else { return nil }
        let page: ReadingPage
        if let existing = try store.page(id) { page = existing }
        else {
            guard let text = text(), !text.isEmpty else { return nil }
            try Self.validate(text)
            var created = try ReadingPage(id: id, title: book.title)
            created.text = text
            created.source = Self.intakeSource(version.sourceName ?? "")
            // Ein Schreibvorgang; der neue Datensatz enthält bereits keine Aufnahmen.
            try store.save(created)
            page = created
        }
        let key = ReadingPagePlaybackSource.progressPrefix + id
        var progress = progress
        if book.finished {
            if progress == nil {
                let length = Double(page.text.utf16.count)
                progress = ProgressRecord(offset: length, length: length, updated: book.addedMs, unit: .chars)
            }
            progress?.finished = true
        }
        if let progress, ReadingPageLocalProgress.record(key, defaults: defaults) == nil {
            ReadingPageLocalProgress.put(key, progress, defaults: defaults)
            guard ReadingPageLocalProgress.record(key, defaults: defaults) == progress else {
                throw ReadingPageError.persistence
            }
        }
        try afterSave(page)
        return page
    }

    public func updateText(_ id: String, text: String) throws {
        try Self.validate(text)
        guard var page = try page(id) else { throw ReadingPageError.invalid }
        page.text = text
        try store.save(page)
    }

    /// Kein `await` zwischen Prüfung der Berechnungsbasis und atomarem Schreiben.
    public func applyPreparedText(_ id: String, basis: String, text: String) throws {
        guard let page = try page(id), TextAufbereiten.identisch(page.text, basis) else {
            throw TextAufbereiten.Fehler.veraltet
        }
        guard !TextAufbereiten.identisch(text, basis) else { return }
        try updateText(id, text: text)
    }

    public func insert(_ added: [ReadingCapture], into id: String, after captureID: String?) throws -> CompositionChoice? {
        guard try page(id) != nil, !added.isEmpty else { return nil }
        var captures = try store.captures(for: id)
        let index: Int
        if let captureID {
            guard let found = captures.firstIndex(where: { $0.id == captureID }) else { throw ReadingPageError.invalid }
            index = found + 1
        } else { index = captures.count }
        guard captures.count + added.count <= TextInbox.maxImages else { throw ReadingPageError.tooLarge }
        captures.insert(contentsOf: added, at: index)
        return try change(id, captures: captures, appended: ReadingCapture.compose(added))
    }

    public func move(_ id: String, from: IndexSet, to: Int) throws -> CompositionChoice? {
        var captures = try store.captures(for: id)
        guard to >= 0, to <= captures.count, from.allSatisfy({ captures.indices.contains($0) }) else {
            throw ReadingPageError.invalid
        }
        let moving = from.map { captures[$0] }
        for index in from.reversed() { captures.remove(at: index) }
        captures.insert(contentsOf: moving, at: to - from.filter { $0 < to }.count)
        // Umsortieren bringt keinen neuen Text: kein Anhängen anbieten.
        return try change(id, captures: captures, appended: "")
    }

    public func deleteCapture(_ id: String, captureID: String) throws -> CompositionChoice? {
        let captures = try store.captures(for: id).filter { $0.id != captureID }
        // Entfernen bringt keinen neuen Text: kein Anhängen anbieten (sonst doppelte Absätze).
        return try change(id, captures: captures, appended: "")
    }

    public func recognized(_ text: String, pageID: String, captureID: String) throws -> CompositionChoice? {
        guard try page(pageID) != nil else { return nil }
        var captures = try store.captures(for: pageID)
        guard let index = captures.firstIndex(where: { $0.id == captureID }) else { return nil }
        if try store.requiresCompositionChoice(pageID) {
            captures[index].pendingRecognition = text
        } else {
            captures[index].recognizedText = text
        }
        return try change(pageID, captures: captures, appended: text)
    }

    private func change(_ id: String, captures: [ReadingCapture], appended: String) throws -> CompositionChoice? {
        guard var page = try page(id) else { return nil }
        let proposed = ReadingCapture.compose(Self.acceptingRecognition(captures))
        try Self.validate(proposed)
        if try store.requiresCompositionChoice(id) {
            let choice = CompositionChoice(pageID: id, currentText: page.text, proposedText: proposed,
                                           appendedText: appended, captures: captures)
            try store.save(page, captures: captures, composedText: store.composedText(id))
            return choice
        }
        page.text = proposed
        try store.save(page, captures: captures, composedText: proposed)
        return nil
    }

    @discardableResult
    public func resolve(_ choice: CompositionChoice, with action: CompositionAction) throws -> Bool {
        guard var page = try page(choice.pageID), page.text == choice.currentText,
              try store.captures(for: page.id) == choice.captures else { return false }
        var captures = choice.captures
        let baseline: String?
        switch action {
        case .replace:
            page.text = choice.proposedText; baseline = choice.proposedText
            captures = Self.acceptingRecognition(captures)
            for i in captures.indices { captures[i].textEdited = false; captures[i].pendingRecognition = nil }
        case .append:
            page.text = Self.appending(choice.appendedText, to: page.text)
            captures = Self.acceptingRecognition(captures)
            baseline = try store.composedText(page.id)
        case .cancel:
            for i in captures.indices { captures[i].pendingRecognition = nil }
            baseline = try store.composedText(page.id)
        }
        try Self.validate(page.text)
        try store.save(page, captures: captures, composedText: baseline)
        return true
    }

    public static func appending(_ text: String, to original: String) -> String {
        if text.isEmpty { return original }
        return original.isEmpty ? text : original + "\n\n" + text
    }

    private static func acceptingRecognition(_ captures: [ReadingCapture]) -> [ReadingCapture] {
        captures.map { capture in
            var copy = capture
            if let pending = copy.pendingRecognition { copy.recognizedText = pending; copy.pendingRecognition = nil }
            return copy
        }
    }

    public static func validate(_ text: String) throws {
        guard text.utf16.count <= TextIntake.maxCharacters else { throw ReadingPageError.tooLarge }
    }
}

/// Text der Seitenliste im Reiter Vorlesen: Vorschauzeile ohne Markup und lesbare Vorlesedauer.
/// Rein und ohne Zustand, damit ReadingPageTests sie ohne App prüfen.
public enum ReadingPageListText {
    /// Erste lesbare Zeile ohne Markdown-Zeichen, Sprecher-Tags (`<Name>`) und Regie-Tags (`[break]`).
    /// Wiederholt sie nur den Titel, folgt die nächste Zeile; `nil`, wenn kein Text bleibt.
    /// Erst bereinigen, dann kürzen (Codex-Review #1129): führender Leerraum zählt nicht, lange Links bleiben ganz.
    public static let scanLines = 200, rawLimit = 4000, previewLimit = 300

    public static func preview(text: String, title: String) -> String? {
        let titleCore = plain(title).trimmingCharacters(in: CharacterSet(charactersIn: "…. "))
        var scanned = 0
        // Zeilen einzeln abholen statt `split` über den ganzen Text: bei Seiten mit Hunderttausenden Zeichen
        // zerlegte `split` sonst jedes Mal den ganzen Text, obwohl höchstens `scanLines` Zeilen zählen.
        var rest = text[...]
        while !rest.isEmpty, scanned < scanLines {
            let end = rest.firstIndex(where: \.isNewline) ?? rest.endIndex
            let line = rest[..<end]
            rest = end == rest.endIndex ? rest[end...] : rest[rest.index(after: end)...]
            if line.isEmpty { continue }
            scanned += 1
            var clean = plain(String(line.drop(while: \.isWhitespace).prefix(rawLimit)))
            if titleCore.count >= 2, let rest = afterTitle(clean, titleCore) { clean = rest }
            if !clean.isEmpty { return String(clean.prefix(previewLimit)) }
        }
        return nil
    }

    /// Eine Zeile ohne Markup, Leerraum zusammengefasst.
    public static func plain(_ line: String) -> String {
        var s = line
        let rules: [(String, String)] = [
            (#"!\[[^\]\n]*\]\([^)\n]*\)"#, " "),          // Bild
            (#"\[([^\[\]\n]*)\]\([^)\n]*\)"#, "$1"),      // Link: Linktext bleibt
            (#"\[([^\[\]\n]*)\]\([^)\n]*$"#, "$1"),        // am Zeilenlimit abgeschnittener Link
            (#"<[^<>\n]{0,80}>"#, " "),                   // Sprecher- und HTML-Tags
            (#"\[[^\[\]\n]{0,80}\]"#, " "),               // Regie-Tags wie [break]
            (#"^(?:\s*(?:#{1,6}|>|[-*+•·]|\d{1,3}[.)])(?=\s|$))+"#, " "),  // Überschrift, Zitat, Liste
            (#"^\s*[-*_=]{3,}\s*$"#, " "),                // Trennlinie
            (#"[*`~]+"#, ""),                             // Hervorhebung, Code, Durchstreichen
            (#"(?<![\p{L}\p{N}])_+|_+(?![\p{L}\p{N}])"#, ""),  // _kursiv_, aber nicht snake_case
            (#"\s+"#, " "),
        ]
        for (pattern, template) in rules {
            s = s.replacingOccurrences(of: pattern, with: template, options: .regularExpression)
        }
        return s.trimmingCharacters(in: .whitespaces)
    }

    /// Rest der Zeile hinter dem Titel, wenn sie mit ihm an einer Wortgrenze beginnt; sonst `nil`.
    private static func afterTitle(_ line: String, _ title: String) -> String? {
        guard let range = line.range(of: title, options: [.anchored, .caseInsensitive, .diacriticInsensitive]) else { return nil }
        let rest = line[range.upperBound...]
        if let next = rest.first, next.isLetter || next.isNumber { return nil }
        return rest.trimmingCharacters(in: CharacterSet(charactersIn: " .,;:|–—-…"))
    }

    /// „ca. 12 Min.“ bis 59 Minuten, darüber „ca. 7 Std. 29 Min.“; `nil` bei leerem Text.
    /// 900 Zeichen je Minute wie bisher in der Liste.
    public static func readingTime(characters: Int) -> String? {
        guard characters > 0 else { return nil }
        let minutes = max(1, Int((Double(characters) / 900).rounded()))
        guard minutes >= 60 else { return "ca. \(minutes)\u{00A0}Min." }
        let hours = minutes / 60, rest = minutes % 60
        return rest == 0 ? "ca. \(hours)\u{00A0}Std." : "ca. \(hours)\u{00A0}Std. \(rest)\u{00A0}Min."
    }
}

/// Bücher gehören in die Bibliothek, nicht in „Vorlesen“ (Patrick 05.12.2026).
/// Am Desktop ist der Text jedes Buchs (und jeder Sprachfassung) ebenfalls eine Seite: `buch.json`
/// verweist über `text.page_id` und `editions[].text.page_id` auf sie, und der Sync schickt alle Seiten des
/// Desktop-Index in der Sammlung `page`, ohne Buchkennzeichen. Die Liste blendet diese Seiten nur aus;
/// gespeichert, abgeglichen und für den Player erreichbar bleiben sie unverändert.
public enum ReadingPageBookFilter {
    /// Seiten, die ein Buch der Bibliothek als Textfassung führt (auch Fassungen mit Grabstein).
    public static func bookPageIDs(_ books: [LibraryBook]) -> Set<String> {
        var ids = Set<String>()
        for book in books {
            if let id = book.text?.pageId { ids.insert(id) }
            for edition in book.editions?.arrayValue ?? [] {
                if let id = edition["text"]?["page_id"]?.stringValue { ids.insert(id) }
            }
        }
        return ids
    }

    /// Seiten für die Liste im Reiter „Vorlesen“, Reihenfolge unverändert.
    public static func listed(_ pages: [ReadingPage], hiding bookPages: Set<String>) -> [ReadingPage] {
        bookPages.isEmpty ? pages : pages.filter { !bookPages.contains($0.id) }
    }
}

/// Leseansicht einer Seite: Text in Absätzen, damit nur sichtbare Absätze gesetzt werden (LazyVStack) und
/// kein einzelnes Textelement Hunderttausende Zeichen trägt. Absätze trennt eine Leerzeile; einfache
/// Zeilenumbrüche (z. B. aus der Texterkennung) bleiben im Absatz. Überlange Absätze werden an einem
/// Zeilenumbruch, Satzende oder Leerzeichen in der zweiten Hälfte des Fensters geteilt.
public enum ReadingPageReadingText {
    public static let blockLimit = 1_500

    public static func blocks(_ text: String, maxCharacters: Int = blockLimit) -> [String] {
        var out: [String] = []
        var current: [Substring] = []
        func flush() {
            guard !current.isEmpty else { return }
            chunk(current.joined(separator: "\n"), limit: max(maxCharacters, 2), into: &out)
            current.removeAll(keepingCapacity: true)
        }
        for line in text.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline) {
            // Abgebrochen (Seite verlassen, neuer Stand): Teilergebnis, der Aufrufer verwirft es.
            if Task.isCancelled { return out }
            if line.allSatisfy(\.isWhitespace) { flush() } else { current.append(line) }
        }
        flush()
        return out
    }

    private static func chunk(_ block: String, limit: Int, into out: inout [String]) {
        var rest = Substring(block)
        while let end = rest.index(rest.startIndex, offsetBy: limit, limitedBy: rest.endIndex), end < rest.endIndex {
            let window = rest[rest.index(rest.startIndex, offsetBy: limit / 2)..<end]
            let cut = window.lastIndex(where: \.isNewline).map { rest.index(after: $0) }
                ?? window.lastIndex(where: { ".!?…".contains($0) }).map { rest.index(after: $0) }
                ?? window.lastIndex(where: \.isWhitespace).map { rest.index(after: $0) }
                ?? end
            append(rest[..<cut], to: &out)
            rest = rest[cut...]
        }
        append(rest, to: &out)
    }

    private static func append(_ piece: Substring, to out: inout [String]) {
        let trimmed = piece.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty { out.append(trimmed) }
    }
}

/// Was eine Zeile der Seitenliste zeigt. Entsteht abseits des Hauptthreads (`ReadingPagesModel.relist`).
public struct ReadingPageSummary: Equatable, Sendable {
    public let preview: String?
    public let characters: Int

    public init(page: ReadingPage) {
        let text = page.text
        preview = text.isEmpty ? nil : ReadingPageListText.preview(text: text, title: page.title)
        characters = text.count
    }

    /// Stand einer Seite ohne den Text zu lesen: der Fingerabdruck des vollständigen Inhalts (Codex-Review #1134;
    /// Kopf + Länge übersah gleich lange Änderungen hinter dem Kopf, z. B. ASCII → Emoji).
    public struct Key: Equatable, Sendable {
        public let revision: Int
        public init(_ page: ReadingPage) { revision = page.contentRevision }
    }
}
