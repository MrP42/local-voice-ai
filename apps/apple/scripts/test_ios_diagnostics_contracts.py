"""Offline guards for the on-device diagnostics log and the launch path (27.11.: black screen at launch,
minutes aborting). Not Swift behavior tests; each guard has a counterprobe. Nothing is built or touched."""
import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def section(source, start, end):
    assert start in source, start
    return source.split(start, 1)[1].split(end, 1)[0]


def diagnostics_guard(runtime):
    diag = section(runtime, "enum PhoneDiagnostics {", "/// Uses only system-granted runtime.")
    assert "queue.async { append(line) }" in diag
    assert "limit: Int64 = 512 * 1024" in diag and "size > limit" in diag
    assert "[.size] as? NSNumber)?.int64Value" in diag
    append = section(diag, "private static func append(", "guard let data")
    assert "values.isExcludedFromBackup = true" in append and "target.setResourceValues(values)" in append
    launch = section(runtime, "didFinishLaunchingWithOptions", "handleEventsForBackgroundURLSession")
    for step in ["MeetingLibrary", "ModelDownloads", "AudioDownloads", "Assistent"]:
        assert f'PhoneDiagnostics.measure("{step}")' in launch, step


def meeting_guard(meetings):
    worker = section(meetings, "worker = Task {", "/// Zwischendatei der Audiospur")
    assert "PhoneDiagnostics.note(\"verarbeitung fehler" in worker
    assert "Self.failureKind(error)" in worker
    # Keine Meldungstexte ins Protokoll: sie können Inhalte enthalten.
    kind = section(meetings, "static func failureKind(", "static func failureMessage(")
    assert "localizedDescription" not in kind
    assert 'if case ModelFailure.provider(let kind) = error { return "provider.\\(kind.rawValue)" }' in kind
    assert "error.localizedDescription" not in worker


def library_guard(library):
    init = section(library, "init(root: URL? = nil) {", "static func excludeFromBackup(")
    assert "for book in books where !excluded.contains(book.id) {" in init
    assert "if FileManager.default.fileExists(atPath: audio.path), Self.excludeFromBackup(audio) { excluded.insert(book.id) }" in init
    assert "UserDefaults.standard.set(Array(excluded), forKey: retrofit)" in init
    exclude = section(library, "static func excludeFromBackup(_ url: URL) -> Bool {", "// MARK: Lesen")
    assert "catch { return false }" in exclude and "try? target" not in exclude
    marker = section(library, "static func excludeAudioFromBackup(bookId: String, _ url: URL) -> Bool {",
                     "static func excludeFromBackup(")
    assert "FileManager.default.fileExists(atPath: url.path) && excludeFromBackup(url)" in marker
    assert "marked.remove(bookId)" in marker
    # Jede Neuanlage eines Hörbuchordners pflegt den Merker, kein nackter Ausschluss ohne Rückmeldung.
    assert "Self.excludeFromBackup(audioDir)" not in library
    assert "Self.excludeAudioFromBackup(bookId: book.id, audioDir)" in library


def downloads_guard(downloads):
    assert "PhoneLibrary.excludeAudioFromBackup(bookId: book.id, library.audioDir(book))" in downloads
    assert "PhoneLibrary.excludeFromBackup(" not in downloads


def reading_pages_guard(model, store):
    init = section(model, "    init() {", "    private func editor()")
    assert "reload()" not in init, "synchrones Parsen aller Seiten vor dem ersten Bild"
    assert "Task { [weak self] in await self?.loadInitial() }" in init
    load = section(model, "private func loadInitial() async {", "func reload() {")
    assert "Task.detached(priority: .userInitiated) { ReadingPageStore.preload(root: root) }" in load
    assert load.index("store.adopt(preloaded)") < load.index("reload()")
    flush = section(model, "func flushPending(", "func prepareForRemote()")
    assert "guard loaded else { return }" in flush
    assert flush.index("guard loaded else { return }") < flush.index("store.pages()")
    preload = section(store, "public nonisolated static func preload(root: URL) -> Preloaded {", "public func adopt(")
    assert "try? parse(id, url, stamp)" in preload
    adopt = section(store, "public func adopt(", "public func pages()")
    assert "where cache[id] == nil" in adopt
    checked = section(store, "private func readChecked(", "private nonisolated static func parse(")
    assert "if let hit = cache[id], hit.stamp == stamp" in checked


def histories_guard(library):
    body = section(library, "func historiesForSync() -> [SyncedReadingHistory] {", "/// Schlüssel in `fortschritt.json`")
    assert "BookEditions(book:" not in body
    loop = section(body, "for book in books {", "for history in readingHistories {")
    assert "progressKeys" not in loop and "shelfEntry(book).editions" in loop
    assert "allProgressKeys(book, editions: editions)" in loop
    keys = section(library, "func allProgressKeys(", "// MARK: Schreiben")
    assert "BookEditions(book:" not in keys


class DiagnosticsTests(unittest.TestCase):
    def test_first_library_open_builds_histories_cheaply(self):
        library = read("iPhone/Library/PhoneLibrary.swift")
        histories_guard(library)
        for old, new in [("let editions = shelfEntry(book).editions", "let editions = BookEditions(book: book)"),
                         ("for unit in units { for key in keysByUnit[unit] ?? [] { owners[key] = owner } }",
                          "for key in progressKeys where units.contains(key) { owners[key] = owner }"),
                         ("for e in (known ?? editions(book)).editions {", "for e in BookEditions(book: book).editions {")]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                histories_guard(library.replace(old, new))

    def test_reading_pages_parse_off_main_at_launch(self):
        model = read("iPhone/Library/ReadingPagesModel.swift")
        store = read("VoiceCore/Sources/VoiceCore/ReadingPageStore.swift")
        reading_pages_guard(model, store)
        for old, new in [("initialLoad = Task { [weak self] in await self?.loadInitial() }", "reload()"),
                         ("            guard loaded else { return }\n", ""),
                         ("await Task.detached(priority: .userInitiated) { ReadingPageStore.preload(root: root) }.value",
                          "ReadingPageStore.preload(root: root)")]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                reading_pages_guard(model.replace(old, new), store)
        for old, new in [("where cache[id] == nil", ""), ("if let hit = cache[id], hit.stamp == stamp", "if let hit = cache[id]")]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                reading_pages_guard(model, store.replace(old, new))

    def test_diagnostics_off_main_and_bounded(self):
        runtime = read("iPhone/PhoneProcessingRuntime.swift")
        diagnostics_guard(runtime)
        for old, new in [("queue.async { append(line) }", "append(line)"),
                         ("size > limit", "false"),
                         ("        try? target.setResourceValues(values)\n        if let size", "        if let size"),
                         ('PhoneDiagnostics.measure("AudioDownloads") { _ = AudioDownloads.shared }', "_ = AudioDownloads.shared")]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                diagnostics_guard(runtime.replace(old, new))

    def test_minutes_log_kind_without_content(self):
        meetings = read("iPhone/MeetingLibrary.swift")
        meeting_guard(meetings)
        with self.assertRaises(AssertionError):
            meeting_guard(meetings.replace("Self.failureKind(error))\"", "error.localizedDescription)\""))

    def test_backup_retrofit_per_book_after_success(self):
        library = read("iPhone/Library/PhoneLibrary.swift")
        library_guard(library)
        for old, new in [("for book in books where !excluded.contains(book.id) {", "for book in books {"),
                         ("if FileManager.default.fileExists(atPath: audio.path), Self.excludeFromBackup(audio) { excluded.insert(book.id) }",
                          "if Self.excludeFromBackup(audio) { excluded.insert(book.id) }"),
                         ("FileManager.default.fileExists(atPath: url.path) && excludeFromBackup(url)", "excludeFromBackup(url)"),
                         ("marked.remove(bookId)", "marked.remove(\"\")"),
                         ("Self.excludeAudioFromBackup(bookId: book.id, audioDir)", "Self.excludeFromBackup(audioDir)"),
                         ("do { try target.setResourceValues(values); return true } catch { return false }",
                          "try? target.setResourceValues(values); return true")]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                library_guard(library.replace(old, new))
        downloads = read("iPhone/Library/AudioDownloads.swift")
        downloads_guard(downloads)
        with self.assertRaises(AssertionError):
            downloads_guard(downloads.replace("PhoneLibrary.excludeAudioFromBackup(bookId: book.id, library.audioDir(book))",
                                              "PhoneLibrary.excludeFromBackup(library.audioDir(book))"))


if __name__ == "__main__":
    unittest.main()


def minutes_result_guard(source):
    body = section(source, "private func createLocalMinutes(", "private func minutesProgress(")
    assert body.count('PhoneDiagnostics.note("auswertung ergebnis ') == 3
    for token in ["weg=", "abschnitte=", "übersprungen=", "auswertung weg gewechselt "]:
        assert token in body
    for line in body.splitlines():
        if 'PhoneDiagnostics.note("auswertung ergebnis ' in line or 'PhoneDiagnostics.note("auswertung weg gewechselt ' in line:
            for private in [".text", ".summary", ".binding", "localizedDescription"]:
                assert private not in line


def test_minutes_result_diagnostics_exclude_content():
    source = read("iPhone/MeetingLibrary.swift")
    minutes_result_guard(source)
    for old, new in [("übersprungen=", "removed="), ("auswertung weg gewechselt ", "removed "),
                     ("weg=regelbasiert", "weg=\\(doc.segments.first?.text ?? \"\")")]:
        try:
            minutes_result_guard(source.replace(old, new))
        except AssertionError:
            pass
        else:
            raise AssertionError(f"counterprobe did not fail: {old}")
