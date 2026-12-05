"""Offline connection guards, not Swift behavior tests.

Behavior and persistence: ReadingPageEditingTests (Mac gate). Each connection
guard has a counterprobe that removes its relevant implementation in memory.
No project generation, installs, network, or application state is touched.
"""
import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def section(source, start, end):
    return source.split(start, 1)[1].split(end, 1)[0]


def route_guard(source):
    assert "static let routesToReadingPages = true" in source
    branch = section(source, "if Self.routesToReadingPages {", "\n        do {")
    assert "createPage(fromText: text, title: title, source: d.source)" in branch
    assert "pendingPageID = page.id" in branch
    assert "draft = nil" in branch
    assert "return" in branch
    assert "LibraryPlayback" not in branch
    dismiss = section(source, "func sheetDismissed()", "} else if let book")
    assert "openPageID = id" in dismiss
    assert "LibraryPlayback" not in dismiss


def player_guard(source):
    entry = section(source, "func open(page:", "/// Ein Einstieg für alles")
    assert "ReadingPagePlaybackSource(page: page)" in entry
    assert "openReadAloud(source.book, page: page)" in entry
    assert "presented = true" in entry
    assert all(call not in entry for call in ("importPlainText", "library.write", "library.put"))
    load = section(source, "func openReadAloud(", "private var phononVoice")
    assert "page?.text ?? library.text(book)" in load
    assert all(call not in load for call in ("importPlainText", "library.write(", "library.storeRemote(", "library.touch("))
    alignment = section(load, "private func alignTextRecord(", "return result.record")
    assert "let key = library.textKey(book)" in alignment
    assert "library.put(key, result.record)" in alignment
    save = section(source, "private func saveText(", "static func defaultVoice")
    assert "library.put(library.textKey(book), rec)" in save
    assert "guard pageID == nil else { return }" in section(source, "func switchSource(", "// MARK: Sprachfassungen")


def progress_guard(source):
    record = section(source, "func record(", "// MARK: Stimme")
    assert "return ReadingPageLocalProgress.record(key)" in record
    put = section(source, "func put(", "func setFinished(")
    local = section(put, "if key.hasPrefix(ReadingPagePlaybackSource.progressPrefix)", "guard let data")
    assert "ReadingPageLocalProgress.put(key, rec)" in local
    assert "return" in local
    key = section(source, "func textKey(", "func audioKey(")
    assert "ReadingPagePlaybackSource.progressPrefix +" in key


def pull_guard(store, sync):
    apply = section(store, "public func apply(id:", "private static func hash")
    assert "try willApplyRemote?()" in apply
    assert apply.index("try willApplyRemote?()") < apply.index("var record =")
    assert "await" not in apply
    factory = section(sync, "func readingPageStore()", "private func readingPageStore(")
    assert "store.willApplyRemote = { try ReadingPagesModel.shared.prepareForRemote() }" in factory
    apply = section(sync, "private func apply(", "let collections =")
    # Hänger 26.11.: kein Laden/Vergleichen aller Seiten je Objekt, sondern vormerken und einmal je Lauf neu laden.
    assert "store.pages()" not in apply
    assert "readingPagesTouched = true" in apply
    assert "await" not in apply
    run = section(sync, "func run() async {", "private func pull(")
    assert "reloadTouchedReadingPages()" in run
    # Codex 26.11.: Modell je Pull-Seite vor dem nächsten await auffrischen, sonst prüft der offene Editor
    # gegen eine veraltete Basis und überschreibt Remote-Text ohne Konfliktkopie.
    batch = section(sync, "for remote in page.objects {", "nextCursor = page.cursor")
    assert "reloadTouchedReadingPages()" in batch
    assert "await" not in batch
    reload = section(sync, "private func reloadTouchedReadingPages()", "private func apply(")
    assert "guard readingPagesTouched else { return }" in reload
    assert "ReadingPagesModel.shared.reload()" in reload


def lifecycle_guard(app, model):
    scene = section(app, ".onChange(of: phase, initial: true)", "private struct VoiceHome")
    assert "if value != .active { ReadingPagesModel.shared.flushPending() }" in scene
    assert "func flushPending(_ pageID: String? = nil)" in model
    assert "private let pendingText = PendingTextBuffer()" in model
    assert "flushIfCurrent(pageID, revision: revision" in model
    flush = section(model, "private func flushText(", "private func perform(")
    assert "try pendingText.flush(id)" in flush
    assert "try editor().updateText" in flush
    assert "await" not in flush


def buffer_guard(source):
    buffer = section(source, "public final class PendingTextBuffer", "/// Plattformunabhängige Bearbeitung")
    flush = section(buffer, "public func flush(", "@discardableResult")
    assert "try save(id, entry.text)" in flush
    assert flush.index("try save(id, entry.text)") < flush.index("entries[id] = nil")
    assert "if entries[id]?.revision == entry.revision" in flush
    assert "guard entries[id]?.revision == revision else { return false }" in buffer
    assert "await" not in buffer
    update = section(source, "public func updateText(", "public func insert(")
    assert "guard var page = try page(id) else { throw ReadingPageError.invalid }" in update


def delete_stops_playback_guard(model, playback):
    # Vorlesen-Redesign R2: Löschen einer gerade vorgelesenen Seite beendet zuerst die Wiedergabe.
    assert "func deletePage(" in model and "func readAloud(" in model
    delete = section(model, "func deletePage(", "func readAloud(")
    stop = "if playback.pageID == pageID { playback.stop() }"
    remove = "try editor().store.delete(pageID)"
    assert "let playback = LibraryPlayback.shared" in delete
    assert stop in delete and remove in delete
    assert delete.index(stop) < delete.index(remove)
    # `stop()` muss die Seite aus dem Player nehmen, sonst zeigt der Mini-Player sie weiter.
    assert "func stop() {" in playback and "func scene(active:" in playback
    body = section(playback, "func stop() {", "func scene(active:")
    assert "book = nil" in body and "pageID = nil" in body


def no_action_sheets_guard(views, intake):
    # Vorlesen-Redesign R1: iOS 26 verliert im `confirmationDialog` den cancel-Knopf; hier nur Alerts.
    for source in (views, intake):
        assert "confirmationDialog" not in source
    assert '.alert("Seite löschen?"' in views
    assert '.alert("Bild entfernen?"' in views
    assert '.alert("Text verwerfen?"' in intake
    assert "private var footnote: String {" in intake
    footnote = section(intake, "private var footnote: String {", "/// Text aus der Zwischenablage")
    assert "guard TextIntakeModel.routesToReadingPages else {" in footnote
    routed = footnote.split("guard TextIntakeModel.routesToReadingPages else {", 1)[1].split("\n        }\n", 1)[1]
    assert "als Seite im Reiter „Vorlesen“" in routed
    assert "Bibliothek" not in routed


def list_add_guard(views, model, library):
    # Vorlesen-Redesign R3: „Einfügen“ legt sofort eine Seite an und öffnet sie; jede Zeile zeigt Lesestand
    # und „läuft“. Patrick 05.12.2026: Die großen Schnellstart-Kacheln (R3, #1129) sind bewusst entfernt – das
    # Plus oben rechts ist der einzige Einstieg wie im Rest der App; der Leerzustand zeigt dieselben drei Wege
    # nur als kleine Links. „Einfügen“ im Plus nutzt weiter UIPasteboard (kein englischer PasteButton).
    tab = section(views, "struct ReadingPagesTab: View {", "final class ReadingNowPlaying")
    assert "confirmationDialog" not in tab
    assert "ReadingPageQuickStart" not in views and "ReadingQuickStartButtonStyle" not in views
    assert "PasteButton(" not in views
    assert "ReadingPageAddItems(pickingPhotos: $pickingPhotos, scanning: $scanning, onPaste: paste)" in tab
    paste = section(tab, "private func paste(", "\n    }\n}")
    assert "guard UIPasteboard.general.hasStrings else { intake.startEmpty(); return }" in paste
    assert "(UIPasteboard.general.strings ?? [])" in paste and 'parts.joined(separator: "\\n\\n")' in paste
    assert "pages.createPage(pasted: text)" in paste
    assert paste.index("UIPasteboard.general.strings") < paste.index("pages.createPage(pasted:")
    assert "path = [page.id]" in paste
    assert paste.index("pages.createPage(pasted:") < paste.index("path = [page.id]")
    assert "ContentUnavailableView.search(text: query)" in tab
    empty = section(tab, "private var empty: some View {", "private func searchText(")
    assert "ContentUnavailableView {" in empty and "asLinks: true" in empty and ".buttonStyle(.borderless)" in empty
    row = section(tab, "private func row(", "private var empty")
    assert "nowPlaying.pageID == page.id" in row
    assert "heard: pages.heardFraction(page.id)" in row
    assert 'accessibilityAction(named: "Vorlesen")' in row and 'accessibilityAction(named: "Löschen")' in row
    items = section(views, "struct ReadingPageAddItems: View {", "struct ReadingPageRow: View {")
    assert 'Button("Text einfügen", systemImage: "doc.on.clipboard") { onPaste() }' in items
    assert "if asLinks { button.frame(minHeight: 44) } else { button }" in items
    # Der Player meldet beim Vorlesen jedes Wort; die Liste hört nur auf Seite, Zustand und Mini-Player.
    assert "@ObservedObject var playback" not in tab
    assert "@ObservedObject var nowPlaying = ReadingNowPlaying.shared" in tab
    now = section(views, "final class ReadingNowPlaying", "/// Vorlesen-Redesign R4")
    assert ".removeDuplicates()" in now
    assert all(noisy not in now for noisy in ("$positionMs", "$wordRange", "$sentenceRange", "$paragraphIndex"))
    rowView = section(views, "struct ReadingPageRow: View {", "// MARK: - Seite")
    assert 'case .playing: return "läuft"' in rowView
    assert ".accessibilityValue(accessibilityValueText)" in rowView
    pasted = section(model, "func createPage(pasted text: String)", "func heardFraction(")
    assert "createPage(fromText: text, title: nil" in pasted
    heard = section(model, "func heardFraction(", "func canConvert(")
    # Gleicher Schlüssel wie die Player-Buchung über PhoneLibrary.textKey (RPE:18), nicht fortschritt.json.
    assert "ReadingPageLocalProgress.record(ReadingPagePlaybackSource.progressPrefix + pageID)" in heard
    assert "LibraryProgress.fraction(" in heard
    key = section(library, "func textKey(_ book: LibraryBook) -> String {", "func audioKey(")
    assert "return ReadingPagePlaybackSource.progressPrefix + String(book.id.dropFirst(5))" in key


def list_text_guard(views, core, model):
    # Patrick 04.12.2026: Vorschau ohne Markup, kein leerer Kopfstreifen, lange Dauer in Stunden.
    # Patrick 05.12.2026: Suche wie ursprünglich (Standardplatzierung, erscheint beim Herunterziehen); Zeilen
    # kompakt wie „Transkripte“. Vorschau und Zeichenzahl rechnet das Modell im Hintergrund (Einfrieren:
    # vorher je Zeile und Zeichnen über den ganzen Text, bei Büchern über 500 000 Zeichen).
    # Verhalten: ReadingPageListTextTests (VoiceCore, Mac-Gate).
    tab = section(views, "struct ReadingPagesTab: View {", "private var list: some View {")
    # Titel und Titelmodus hängen an jeder Unteransicht (lva#1198), gemeinsam über `ReadingTabTitle`.
    assert ".modifier(ReadingTabTitle())" in tab
    title = section(views, "private struct ReadingTabTitle: ViewModifier {", "\n}")
    assert ".navigationTitle(\"Vorlesen\")\n            .toolbarTitleDisplayMode(.inlineLarge)" in title
    assert '.searchable(text: $query, prompt: "Titel oder Text")' in views
    assert "navigationBarDrawer" not in views
    row = section(views, "struct ReadingPageRow: View {", "// MARK: - Seite")
    preview = section(row, "private var preview: String? {", "\n    }\n")
    assert "summary?.preview" in preview
    assert "ReadingPageListText.preview(" not in row and "text.count" not in row
    assert "if let preview {" in row
    assert "lineLimit(large ? 3 : 1)" in row and ".font(.body.weight(.semibold))" in row
    summary = section(core, "struct ReadingPageSummary", "struct Key")
    assert "ReadingPageListText.preview(text: text, title: page.title)" in summary
    assert "characters = text.count" in summary
    relist = section(model, "private func relist() {", "private func editor()")
    assert "cancellableDetached" in relist and "ReadingPageSummary(page:" in relist
    assert relist.index("cancellableDetached") < relist.index("ReadingPageSummary(page:")
    # Codex-Review #1134: alte Berechnung immer abbrechen, nur passende Stände übernehmen, Suche invalidieren
    assert "summaryTask?.cancel()" in relist and "guard !todo.isEmpty" in relist
    assert relist.index("summaryTask?.cancel()") < relist.index("guard !todo.isEmpty")
    assert "where self.currentKeys[id] == key" in relist
    # Suchinvalidierung über den vollständigen Seitenstand, nicht über den Kopf-Hash (Katze → Hunde hinter 8 KB)
    assert "if shown != listed { listRevision &+= 1 }" in relist
    assert relist.index("if shown != listed") < relist.index("listed = shown")
    # Summary-Schlüssel aus dem Fingerabdruck des ganzen Inhalts (Codex-Review #1134); XCTest deckt den Emoji-Fall ab
    assert "revision = page.contentRevision" in section(core, "public struct Key", "\n    }\n}")
    assert "if Task.isCancelled { break }" in relist
    assert "withTaskCancellationHandler" in model and "task.cancel()" in model
    assert "SearchKey(query: trimmedQuery, revision: pages.listRevision)" in views
    meta = section(row, "static func meta(", "\n    }\n")
    assert "ReadingPageListText.readingTime(characters: characters)" in meta
    assert "Min. Vorlesen\")" not in meta
    lt = section(core, "public enum ReadingPageListText {", "\n}\n")
    plain = section(lt, "public static func plain(", "return s.trimmingCharacters")
    for rule in ['#"<[^<>\\n]{0,80}>"#', '#"\\[[^\\[\\]\\n]{0,80}\\]"#', '#{1,6}', '(#"\\s+"#, " ")']:
        assert rule in plain, rule
    pv = section(lt, "public static func preview(", "/// Eine Zeile ohne Markup")
    assert "afterTitle(clean, titleCore)" in pv and "return nil" in pv
    rt = section(lt, "public static func readingTime(", "\n    }\n")
    assert "guard minutes >= 60" in rt and "Std." in rt


def page_guard(views, model, core):
    # Patrick 05.12.2026: Öffnen und Zurückgehen froren ein, und es gab zwei senkrechte Scrollleisten. Ursache:
    # TextEditor mit dem ganzen Text in einer äußeren ScrollView (volle Höhe = ganzer Text gesetzt, im Hauptthread)
    # plus Rechnungen über den ganzen Text je Durchlauf. Lesen jetzt als faule Absätze, Bearbeiten nur auf Wunsch.
    detail = section(views, "struct ReadingPageDetail: View {", "struct ReadingPageEditView: View {")
    assert "TextEditor" not in detail
    content = section(detail, "private func content(", "/// Ohne Bilder nichts")
    assert "ScrollView {\n            LazyVStack(" in content and "textBlocks" in content
    # Ohne Bilder keine große gestrichelte Kachel; Anhängen über das Plus.
    assert "if !shots.isEmpty || busy { capturesRow(shots) }" in content
    assert "addTile" not in views and "Foto oder Scan" not in views
    split = section(detail, "private func split(", "@ToolbarContentBuilder")
    assert "await cancellableDetached(priority: .userInitiated) { ReadingPageReadingText.blocks(text) }" in split
    assert ".navigationDestination(isPresented: $editing) { ReadingPageEditView(pageID: pageID) }" in detail
    reading = detail.split("private func pasteAppend(", 1)[0]
    assert "trimmingCharacters" not in reading and "text.count" not in reading
    editor = section(views, "struct ReadingPageEditView: View {", "// MARK: - Aufnahmen")
    body = section(editor, "var body: some View {", "private func load()")
    # Der Editor füllt den Platz und scrollt selbst: keine äußere ScrollView, also eine Scrollleiste.
    assert body.lstrip().startswith("VStack(spacing: 0) {")
    assert "TextEditor(text: textBinding)" in body and "ScrollView" not in body
    assert "text.count" not in editor
    assert "rescue(text: new, title: nil, deleted: false)" in editor
    adopt = section(model, "private func adopt(", "\n    }\n")
    assert "if fresh != pages { pages = fresh }" in adopt
    reload = section(model, "func reload() {", "private func adopt(")
    flush = section(model, "func flushPending(", "func prepareForRemote")
    assert "adopt(try editor().store.pages())" in reload and "adopt(try editor().store.pages())" in flush
    blocks = section(core, "public static func blocks(", "private static func chunk(")
    assert "if line.allSatisfy(\\.isWhitespace) { flush() }" in blocks
    chunk = section(core, "private static func chunk(", "private static func append(")
    assert "limitedBy" in chunk and "lastIndex(where: \\.isNewline)" in chunk


def book_filter_guard(views, model, core):
    # Patrick 05.12.2026: Bücher nur in der Bibliothek. Ihre Textfassungen sind am Desktop Seiten und kommen über
    # die Sync-Sammlung `page`; die Liste blendet sie aus, gespeichert und abgeglichen bleiben sie.
    tab = section(views, "struct ReadingPagesTab: View {", "final class ReadingNowPlaying")
    assert "pages.pages" not in tab
    assert "guard !q.isEmpty else { return pages.listed }" in tab
    assert "ForEach(visible) { page in row(page) }" in tab
    assert "else if pages.listed.isEmpty { empty.modifier(ReadingTabTitle()) }" in tab
    assert "@Published private(set) var pages: [ReadingPage] = [] { didSet { relist() } }" in model
    relist = section(model, "private func relist() {", "private func editor()")
    assert "let shown = ReadingPageBookFilter.listed(pages, hiding: bookPageIDs)" in relist
    assert "listed = shown" in relist and "delete" not in relist
    assert "libraryBooks = PhoneLibrary.shared.$books.sink" in model
    sink = section(model, "libraryBooks = PhoneLibrary.shared.$books.sink", "/// Liste neu bilden")
    assert "ReadingPageBookFilter.bookPageIDs(books)" in sink and "self.relist()" in sink
    f = section(core, "public enum ReadingPageBookFilter {", "\n}\n")
    assert "if let id = book.text?.pageId { ids.insert(id) }" in f
    assert 'if let id = edition["text"]?["page_id"]?.stringValue { ids.insert(id) }' in f
    assert "pages.filter { !bookPages.contains($0.id) }" in f


class ReadingPageConnectionTests(unittest.TestCase):
    def test_list_text_header_preview_and_duration(self):
        views = read("iPhone/Library/ReadingPagesViews.swift")
        core = read("VoiceCore/Sources/VoiceCore/ReadingPageEditing.swift")
        model = read("iPhone/Library/ReadingPagesModel.swift")
        list_text_guard(views, core, model)
        for old, new in [
            ("            .toolbarTitleDisplayMode(.inlineLarge)\n", ""),
            ('.searchable(text: $query, prompt: "Titel oder Text")',
             '.searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Titel oder Text")'),
            ("return summary?.preview", "return ReadingPageListText.preview(text: page.text, title: page.title)"),
            ("            if let preview {\n", "            do {\n"),
            ("lineLimit(large ? 3 : 1)", "lineLimit(2)"),
            ("ReadingPageListText.readingTime(characters: characters).map { $0 + \" Vorlesen\" } ?? \"leer\"",
             "\"ca. \\(characters / 900) Min. Vorlesen\""),
        ]:
            changed = views.replace(old, new)
            self.assertNotEqual(changed, views, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                list_text_guard(changed, core, model)
        for old, new in [
            ('            (#"<[^<>\\n]{0,80}>"#, " "),', ""),
            ('            (#"\\[[^\\[\\]\\n]{0,80}\\]"#, " "),', ""),
            ("if titleCore.count >= 2, let rest = afterTitle(clean, titleCore) { clean = rest }", ""),
            ("guard minutes >= 60 else", "guard true else"),
            ("preview = text.isEmpty ? nil : ReadingPageListText.preview(text: text, title: page.title)",
             "preview = text.isEmpty ? nil : String(text.prefix(80))"),
            ("revision = page.contentRevision", "revision = page.text.utf8.count"),
        ]:
            changed = core.replace(old, new)
            self.assertNotEqual(changed, core, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                list_text_guard(views, changed, model)
        for old, new in [
            ("let done = await cancellableDetached(priority: .userInitiated) {", "let done = await Task { @MainActor in"),
            ("        summaryTask?.cancel()\n        summaryTask = nil\n        guard !todo.isEmpty else { return }",
             "        guard !todo.isEmpty else { return }\n        summaryTask?.cancel()"),
            (" where self.currentKeys[id] == key", ""),
            ("if shown != listed { listRevision &+= 1 }", "if keys != currentKeys { listRevision &+= 1 }"),
            ("        if shown != listed { listRevision &+= 1 }\n        listed = shown\n",
             "        listed = shown\n        if shown != listed { listRevision &+= 1 }\n"),
        ]:
            changed = model.replace(old, new)
            self.assertNotEqual(changed, model, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                list_text_guard(views, core, changed)

    def test_deleting_the_playing_page_stops_playback_first(self):
        model = read("iPhone/Library/ReadingPagesModel.swift")
        playback = read("iPhone/Library/LibraryPlayback.swift")
        delete_stops_playback_guard(model, playback)
        stop = "            if playback.pageID == pageID { playback.stop() }\n"
        remove = "            try editor().store.delete(pageID)\n"
        for old, new in [
            (stop, ""),
            ("if playback.pageID == pageID { playback.stop() }", "if true { playback.stop() }"),
            (stop + remove, remove + stop),
        ]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                delete_stops_playback_guard(model.replace(old, new), playback)
        for old in ["book = nil; ", "pageID = nil; "]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                delete_stops_playback_guard(model, playback.replace(old, ""))

    def test_list_add_menu_progress_and_running_page(self):
        views = read("iPhone/Library/ReadingPagesViews.swift")
        model = read("iPhone/Library/ReadingPagesModel.swift")
        library = read("iPhone/Library/PhoneLibrary.swift")
        list_add_guard(views, model, library)
        for old, new in [
            ("        path = [page.id]\n", ""),
            ("pages.createPage(pasted:", "pages.createPage(other:"),
            ("guard UIPasteboard.general.hasStrings else { intake.startEmpty(); return }", ""),
            ("nowPlaying.pageID == page.id", "false"),
            ("heard: pages.heardFraction(page.id)", "heard: 0"),
            ("(UIPasteboard.general.strings ?? [])", "[UIPasteboard.general.string ?? \"\"]"),
            ('Button("Text einfügen", systemImage: "doc.on.clipboard") { onPaste() }',
             'PasteButton(supportedContentTypes: [.plainText]) { _ in onPaste() }'),
            ("ReadingPageAddItems(pickingPhotos: $pickingPhotos, scanning: $scanning, onPaste: paste)\n",
             "ReadingPageQuickStart(pickingPhotos: $pickingPhotos, scanning: $scanning, onPaste: paste)\n"),
            ("if asLinks { button.frame(minHeight: 44) } else { button }", "button"),
            ("asLinks: true", "asLinks: false"),
            ("@ObservedObject var nowPlaying = ReadingNowPlaying.shared",
             "@ObservedObject var playback = LibraryPlayback.shared\n    @ObservedObject var nowPlaying = ReadingNowPlaying.shared"),
            ("            .removeDuplicates()\n", ""),
            ("Publishers.CombineLatest4(playback.$pageID,", "Publishers.CombineLatest4(playback.$wordRange.map { _ in playback.pageID },"),
            ('case .playing: return "läuft"', 'case .playing: return nil'),
            ('.accessibilityAction(named: "Vorlesen") { pages.readAloud(page.id) }', ""),
            ("ContentUnavailableView.search(text: query)", "Text(query)"),
        ]:
            changed = views.replace(old, new)
            self.assertNotEqual(changed, views, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                list_add_guard(changed, model, library)
        for old, new in [
            ("ReadingPageLocalProgress.record(ReadingPagePlaybackSource.progressPrefix + pageID)",
             "ReadingPageLocalProgress.record(\"page:\" + pageID)"),
            ("createPage(fromText: text, title: nil", "createPage(fromText: \"\", title: nil"),
        ]:
            changed = model.replace(old, new)
            self.assertNotEqual(changed, model, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                list_add_guard(views, changed, library)
        with self.assertRaises(AssertionError):
            list_add_guard(views, model, library.replace(
                "return ReadingPagePlaybackSource.progressPrefix + String(book.id.dropFirst(5))",
                "return \"reading:\" + String(book.id.dropFirst(5))"))

    def test_page_reads_lazily_and_edits_only_on_request(self):
        views = read("iPhone/Library/ReadingPagesViews.swift")
        model = read("iPhone/Library/ReadingPagesModel.swift")
        core = read("VoiceCore/Sources/VoiceCore/ReadingPageEditing.swift")
        page_guard(views, model, core)
        for old, new in [
            ("            LazyVStack(alignment: .leading, spacing: 12) {\n                Text(page.title)",
             "            VStack(alignment: .leading, spacing: 12) {\n                Text(page.title)"),
            ("await cancellableDetached(priority: .userInitiated) { ReadingPageReadingText.blocks(text) }",
             "ReadingPageReadingText.blocks(text)"),
            (".navigationDestination(isPresented: $editing) { ReadingPageEditView(pageID: pageID) }", ""),
            ("                textBlocks\n", "                TextEditor(text: .constant(page.text))\n"),
            ("private var hasText: Bool { page.map { Self.readable($0.text) } ?? false }",
             "private var hasText: Bool { !(page?.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ?? true) }"),
            ("        VStack(spacing: 0) {\n            TextField(\"Titel\"", "        ScrollView {\n            TextField(\"Titel\""),
            ("if !shots.isEmpty || busy { capturesRow(shots) }", "capturesRow(shots)"),
        ]:
            changed = views.replace(old, new)
            self.assertNotEqual(changed, views, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                page_guard(changed, model, core)
        for old, new in [("        if fresh != pages { pages = fresh }\n", "        pages = fresh\n"),
                         ("adopt(try editor().store.pages())\n        } catch { report(error) }\n    }\n\n    /// Nur",
                          "pages = try editor().store.pages()\n        } catch { report(error) }\n    }\n\n    /// Nur")]:
            changed = model.replace(old, new)
            self.assertNotEqual(changed, model, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                page_guard(views, changed, core)
        changed = core.replace("            if line.allSatisfy(\\.isWhitespace) { flush() } else { current.append(line) }\n",
                               "            current.append(line)\n")
        self.assertNotEqual(changed, core)
        with self.assertRaises(AssertionError):
            page_guard(views, model, changed)

    def test_library_books_are_hidden_from_the_reading_list(self):
        views = read("iPhone/Library/ReadingPagesViews.swift")
        model = read("iPhone/Library/ReadingPagesModel.swift")
        core = read("VoiceCore/Sources/VoiceCore/ReadingPageEditing.swift")
        book_filter_guard(views, model, core)
        for old, new in [("ForEach(visible) { page in row(page) }", "ForEach(pages.pages) { page in row(page) }"),
                         ("guard !q.isEmpty else { return pages.listed }", "guard !q.isEmpty else { return pages.pages }"),
                         ("else if pages.listed.isEmpty { empty.modifier(", "else if pages.pages.isEmpty { empty.modifier(")]:
            changed = views.replace(old, new)
            self.assertNotEqual(changed, views, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                book_filter_guard(changed, model, core)
        for old, new in [("let shown = ReadingPageBookFilter.listed(pages, hiding: bookPageIDs)", "let shown = pages"),
                         ("libraryBooks = PhoneLibrary.shared.$books.sink", "libraryBooks = PhoneLibrary.shared.$progress.sink"),
                         ("            self.relist()\n        }\n    }", "        }\n    }"),
                         ("    @Published private(set) var pages: [ReadingPage] = [] { didSet { relist() } }",
                          "    @Published private(set) var pages: [ReadingPage] = []")]:
            changed = model.replace(old, new)
            self.assertNotEqual(changed, model, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                book_filter_guard(views, changed, core)
        for old, new in [("if let id = book.text?.pageId { ids.insert(id) }", ""),
                         ('if let id = edition["text"]?["page_id"]?.stringValue { ids.insert(id) }', ""),
                         ("pages.filter { !bookPages.contains($0.id) }", "pages")]:
            changed = core.replace(old, new)
            self.assertNotEqual(changed, core, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                book_filter_guard(views, model, changed)

    def test_reading_pages_use_alerts_and_the_page_footnote(self):
        views = read("iPhone/Library/ReadingPagesViews.swift")
        intake = read("iPhone/Library/TextIntakeViews.swift")
        no_action_sheets_guard(views, intake)
        for old, new in [('.alert("Seite löschen?"', '.confirmationDialog("Seite löschen?"'),
                         ('.alert("Bild entfernen?"', '.confirmationDialog("Bild entfernen?"')]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                no_action_sheets_guard(views.replace(old, new, 1), intake)
        for old, new in [('.alert("Text verwerfen?"', '.confirmationDialog("Text verwerfen?"'),
                         ("als Seite im Reiter „Vorlesen“ ab", "in der Bibliothek ab")]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                no_action_sheets_guard(views, intake.replace(old, new))


    def test_buffer_only_removes_saved_text_and_rejects_stale_callbacks(self):
        source = read("VoiceCore/Sources/VoiceCore/ReadingPageEditing.swift")
        buffer_guard(source)
        for old, new in [
            ("try save(id, entry.text)", ""),
            ("if entries[id]?.revision == entry.revision", "if true"),
            ("guard entries[id]?.revision == revision else { return false }", ""),
            ("guard var page = try page(id) else { throw ReadingPageError.invalid }",
             "guard var page = try page(id) else { return }"),
        ]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                buffer_guard(source.replace(old, new))

    def test_pull_flushes_before_conflict_check_and_reloads_changed_pages(self):
        store = read("VoiceCore/Sources/VoiceCore/ReadingPageStore.swift")
        sync = read("iPhone/Library/LibrarySync.swift")
        pull_guard(store, sync)
        for old in ["try willApplyRemote?()"]:
            with self.assertRaises(AssertionError):
                pull_guard(store.replace(old, ""), sync)
        for old in ["store.willApplyRemote = { try ReadingPagesModel.shared.prepareForRemote() }",
                    "readingPagesTouched = true", "ReadingPagesModel.shared.reload()",
                    "            reloadTouchedReadingPages()\n            if page.cursor"]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                pull_guard(store, sync.replace(old, ""))
        with self.assertRaises(AssertionError):
            pull_guard(store.replace("try willApplyRemote?()", "try willApplyRemote?(); await Task.yield()"), sync)

    def test_scene_and_editor_flush_use_the_testable_buffer(self):
        app = read("Shared/VoiceApp.swift")
        model = read("iPhone/Library/ReadingPagesModel.swift")
        lifecycle_guard(app, model)
        with self.assertRaises(AssertionError):
            lifecycle_guard(app.replace("if value != .active { ReadingPagesModel.shared.flushPending() }", ""), model)
        for old in ["func flushPending(_ pageID: String? = nil)", "try pendingText.flush(id)",
                    "flushIfCurrent(pageID, revision: revision"]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                lifecycle_guard(app, model.replace(old, ""))

    def test_intake_route_is_on_and_opens_only_after_dismissal(self):
        source = read("iPhone/Library/TextIntakeViews.swift")
        route_guard(source)
        for old, new in [("routesToReadingPages = true", "routesToReadingPages = false"),
                         ("pendingPageID = page.id", ""), ("openPageID = id", "")]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                route_guard(source.replace(old, new))

    def test_player_uses_page_text_without_importing_a_book(self):
        source = read("iPhone/Library/LibraryPlayback.swift")
        player_guard(source)
        for old, new in [("page?.text ?? library.text(book)", "library.text(book)"),
                         ("openReadAloud(source.book, page: page)", "library.write(source.book)"),
                         ("let key = library.textKey(book)", 'let key = "book-progress"'),
                         ("library.put(library.textKey(book), rec)", 'library.put("book-progress", rec)'),
                         ("pageID = page?.id; pageText = page?.text", "library.write(book)"),
                         ("guard pageID == nil else { return }", "")]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                player_guard(source.replace(old, new))

    def test_page_progress_bypasses_synced_book_progress(self):
        source = read("iPhone/Library/PhoneLibrary.swift")
        progress_guard(source)
        for old in ["return ReadingPageLocalProgress.record(key)",
                    "ReadingPageLocalProgress.put(key, rec)",
                    "ReadingPagePlaybackSource.progressPrefix +"]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                progress_guard(source.replace(old, ""))

    def test_ocr_has_ticket_and_live_page_guards_after_await(self):
        source = read("iPhone/Library/ReadingPagesModel.swift")
        for operation, end in [("func append(_ sources:", "func append(text:"),
                               ("func rerecognize(", "func resolve(")]:
            block = section(source, operation, end)
            after_await = block.split("try await", 1)[1]
            guard = "recognitionGuard.isValid(ticket), try e.page(pageID) != nil"
            self.assertIn(guard, after_await)
            with self.assertRaises(AssertionError):
                self.assertIn(guard, after_await.replace(guard, ""))
        delete = section(source, "func deletePage(", "func readAloud(")
        self.assertIn("recognitionGuard.switchTo(nil)", delete)
        with self.assertRaises(AssertionError):
            self.assertIn("recognitionGuard.switchTo(nil)", delete.replace("recognitionGuard.switchTo(nil)", ""))


def cancel_contract(model: str) -> None:
    """R4: Je Bild sofort übernehmen, Abbrechen vor dem nächsten Bild, keine Waise."""
    loop = model.split("for (index, item) in batch.enumerated()", 1)[1].split("if stopped {", 1)[0]
    needle = "guard recognitionProgress?.mayContinue ?? false else { stopped = true; break }"
    assert needle in loop
    insert = "e.insert([capture], into: pageID, after: anchor)"
    assert insert in loop
    # Gegenprobe-fest: Mitgliedschaft vor .index() prüfen
    assert loop.index(needle) < loop.index(insert)
    body = model.split("func append(_ sources:", 1)[1].split("func append(text:", 1)[0]
    assert "try e.store.delete(pageID)" in body
    # Bereinigung erst nach Sichern getippter Eingaben, auch ohne Abbruch (Codex-Review #1098)
    assert "if added.isEmpty, captureID == nil {" in body
    cleanup = body.split("if added.isEmpty, captureID == nil {", 1)[1].split("try e.store.delete(pageID)", 1)[0]
    assert "try flushText(pageID)" in cleanup and "typedTitle.isEmpty" in cleanup
    # Gespeicherter Titel zählt auch: Entprellung kann ihn vor Ende des Bildladens geschrieben haben
    assert "guard let startTitle = try e.page(pageID)?.title else { return }" in body
    assert "page.title == startTitle" in cleanup
    start = model.split("func startPage(from sources:", 1)[1].split("func cancelRecognition", 1)[0]
    assert "Task { await append(sources" in start and "return page" in start


class RecognitionCancelContract(unittest.TestCase):
    def test_cancel_keeps_recognized_images(self):
        model = read("iPhone/Library/ReadingPagesModel.swift")
        cancel_contract(model)
        for old, new in [("guard recognitionProgress?.mayContinue ?? false else { stopped = true; break }", ""),
                         ("e.insert([capture], into: pageID, after: anchor)", "e.insert(added, into: pageID, after: captureID)"),
                         ("try e.store.delete(pageID)\n                }", "}"),
                         ("                try flushText(pageID)\n                try flushTitle(pageID)\n", ""),
                         ("if added.isEmpty, captureID == nil {", "if stopped, added.isEmpty, captureID == nil {"),
                         ("let page = try e.page(pageID), page.title == startTitle,", "let page = try e.page(pageID),")]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                cancel_contract(model.replace(old, new))
        views = read("iPhone/Library/ReadingPagesViews.swift")
        self.assertIn("pages.cancelRecognition()", views)
        self.assertIn("AccessibilityNotification.Announcement(label).post()", views)
        self.assertNotIn("await ReadingPagesModel.shared.createPage(from:", read("iPhone/Library/TextIntakeViews.swift"))


if __name__ == "__main__":
    unittest.main()
