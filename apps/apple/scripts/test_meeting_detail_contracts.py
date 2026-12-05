"""Offline wiring guards; Swift behavior is covered by MeetingDetailTests on Mac."""
import hashlib
import pathlib
import re
import runpy
import unittest
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[1]


def uid(name):
    return hashlib.sha1(name.encode()).hexdigest()[:24].upper()


def membership(test, objects, project, target, path):
    phase = objects[uid(target + "sources")]
    paths = [objects[objects[item]["fileRef"]]["path"] for item in phase["files"]]
    test.assertEqual(paths.count(path), 1)
    checked_in = re.search(r'"' + uid(target + "sources") + r'" = \{ ([^{}]*)\}', project)
    test.assertIsNotNone(checked_in)
    test.assertEqual(checked_in.group(1).count('"' + uid(target + path) + '"'), 1)
    test.assertIn(
        f'"{uid(target + path)}" = {{ "isa" = "PBXBuildFile"; "fileRef" = "{uid(path)}"; }}',
        project,
    )


def rgb(value):
    return ((value >> 16) & 255, (value >> 8) & 255, value & 255)


def blend(foreground, background, alpha):
    return tuple(b * (1 - alpha) + f * alpha for f, b in zip(rgb(foreground), rgb(background)))


def contrast(first, second):
    def luminance(color):
        channels = [c / 255 for c in color]
        linear = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in channels]
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
    high, low = sorted((luminance(first), luminance(second)), reverse=True)
    return (high + 0.05) / (low + 0.05)


def status_words_guard(sheet):
    """Das Blatt „Fragen“ nennt Aussagen höchstens „zitiert“. Erlaubt bleibt nur der Hinweis „nicht geprüft“."""
    text = sheet.lower().replace("nicht geprüft", "")
    for forbidden in ("verifiziert", "geprüft", "belegt"):
        assert forbidden not in text, forbidden


def swift_without_comments(source):
    # Strings bleiben erhalten, damit etwa // in einer Beschriftung kein Kommentar wird.
    return re.sub(r'"(?:\\.|[^"\\])*"|//[^\n]*|/\*[\s\S]*?\*/',
                  lambda match: "" if match[0].startswith(("//", "/*")) else match[0], source)


def quote_scroll_guard(test, source):
    view = swift_without_comments(source)
    page = view.split("private var page: some View", 1)[1].split("private func scroll(", 1)[0]
    scroll = view.split("private func scroll(", 1)[1].split("@ViewBuilder private var top", 1)[0]
    test.assertIn(".id(Self.pageTop)", page)
    test.assertIn(".onChange(of: scrollTarget) { _, target in scroll(to: target, with: proxy) }", page)
    test.assertIn("withAnimation { proxy.scrollTo(target, anchor: .center) }", scroll)
    test.assertIn("scrollTarget = first", view)


def quote_scroll_lifecycle_guard(test, source):
    view = swift_without_comments(source)
    test.assertIn("@State private var scrollTask: Task<Void, Never>?", view)
    scroll = view.split("private func scroll(", 1)[1].split("@ViewBuilder private var top", 1)[0]
    test.assertRegex(view, r"@MainActor\s+private func scroll\(")
    test.assertRegex(scroll, r"scrollTask\?\.cancel\(\)\s+scrollTask = nil\s+guard let target")
    test.assertIn("scrollTask = Task { @MainActor in", scroll)
    test.assertNotIn("try?", scroll)
    test.assertRegex(scroll, r"do\s*\{\s*try await Task.sleep\(for: .milliseconds\(200\)\)")
    test.assertRegex(scroll, r"catch\s*\{\s*return\s*\}")
    current = r"guard !Task.isCancelled, scrollTarget == target, pane == \.transcript else \{ return \}"
    test.assertRegex(scroll, r"for _ in 0..<3\s*\{\s*" + current
                    + r"\s*proxy.scrollTo\(target, anchor: .center\)"
                    + r"\s*try await Task.sleep\(for: .milliseconds\(120\)\)")
    test.assertRegex(scroll, current + r"\s*withAnimation \{ proxy.scrollTo\(target, anchor: .center\) \}")
    test.assertRegex(scroll, r"if scrollTarget == target \{\s*scrollTarget = nil\s*scrollTask = nil\s*\}")
    test.assertEqual(scroll.count("scrollTarget = nil"), 1)
    page = view.split(".onChange(of: pane)", 1)[1].split("private func scroll(", 1)[0]
    test.assertRegex(page, r"if pane != \.transcript \{\s*scrollTask\?\.cancel\(\)"
                    + r"\s*scrollTask = nil\s*scrollTarget = nil\s*\}"
                    + r"\s*if scrollTarget == nil \{ proxy.scrollTo\(Self.pageTop, anchor: .top\) \}")
    disappear = view.split(".onDisappear", 1)[1].split("private static let pageTop", 1)[0]
    test.assertRegex(disappear, r"scrollTask\?\.cancel\(\)\s*scrollTask = nil\s*scrollTarget = nil")


class MeetingDetailContracts(unittest.TestCase):
    def test_core_is_linked_in_every_target_that_builds_meetings(self):
        project = (ROOT / "LocalVoice.xcodeproj/project.pbxproj").read_text("utf-8")
        with patch.object(pathlib.Path, "write_bytes"), patch.object(pathlib.Path, "mkdir"):
            objects = runpy.run_path(str(ROOT / "scripts/generate_project.py"))["objects"]
        path = "VoiceCore/Sources/VoiceCore/MeetingDetail.swift"
        self.assertIn('"path" = "' + path + '"', project)
        targets = []
        for obj in objects.values():
            if obj.get("isa") != "PBXNativeTarget":
                continue
            target = obj["name"]
            phase = objects.get(uid(target + "sources"), {})
            paths = [objects[objects[item]["fileRef"]]["path"] for item in phase.get("files", [])]
            if "VoiceCore/Sources/VoiceCore/Meetings.swift" in paths:
                targets.append(target)
                membership(self, objects, project, target, path)
                with self.assertRaises(AssertionError):
                    membership(self, objects, project.replace('"' + uid(target + path) + '"', '"MISSING"'), target, path)
        self.assertEqual(targets, ["VoicePhone"])

    def test_questions_use_existing_gate_and_recheck_document(self):
        source = (ROOT / "iPhone/MeetingLibrary.swift").read_text("utf-8")
        self.assertIn("func askQuestion(", source)
        question = source.split("func askQuestion(", 1)[1].split("\n    func ", 1)[0]
        for required in ("ModelGate.open", "loadModelConsents", "MeetingQuestions.answer",
                         "archive.load", "transcriptVersion", "consent"):
            self.assertIn(required, question)

    def test_delete_cancels_questions_and_revokes_before_archive_delete(self):
        source = (ROOT / "iPhone/MeetingLibrary.swift").read_text("utf-8")
        delete = source.split("func delete(_ id:", 1)[1].split("\n    func ", 1)[0]
        for required in ("questionTasks[id]", "task.cancel()", "await task.result",
                         "revokeAll(subjectId: id.uuidString)"):
            self.assertIn(required, delete)
            self.assertLess(delete.index(required), delete.index("archive.delete(id)"))
        question = source.split("func askQuestion(", 1)[1].split("\n    func ", 1)[0]
        for required in ("questionTasks[id]", "withTaskCancellationHandler", "deleting.contains(id)",
                         "beforeSend:", "current.consent", "Task.checkCancellation()"):
            self.assertIn(required, question)

    def test_answers_require_claims_and_version_bound_citations(self):
        source = (ROOT / "VoiceCore/Sources/VoiceCore/MeetingDetail.swift").read_text("utf-8")
        validation = source.split("public static func validate(", 1)[1].split("private static func containsQuote", 1)[0]
        for required in ("reply.claims", "e.transcriptVersion == version", "cited", "containsQuote"):
            self.assertIn(required, validation)
        self.assertNotIn("keywords(", validation)
        self.assertNotIn("isSubset", validation)

    def test_quote_normalization_never_discards_all_punctuation(self):
        source = (ROOT / "VoiceCore/Sources/VoiceCore/MeetingDetail.swift").read_text("utf-8")
        matching = source.split("private static func containsQuote", 1)[1].split("private static func keywords", 1)[0]
        self.assertNotIn("CharacterSet.punctuationCharacters", matching)

    def test_only_user_assigned_names_reach_verified_name_and_export(self):
        source = (ROOT / "VoiceCore/Sources/VoiceCore/MeetingDetail.swift").read_text("utf-8")
        verified = source.split("func verifiedSpeakerName(", 1)[1].split("private func", 1)[0]
        self.assertIn("speakerNameAssignments", verified)
        self.assertNotIn("hasSelfIntroduction", verified)
        document = (ROOT / "VoiceCore/Sources/VoiceCore/Meetings.swift").read_text("utf-8")
        self.assertIn("suggestedSpeakerNames", document)
        self.assertIn("doc.verifiedSpeakerName(for:", document)

    def test_player_reuses_original_player(self):
        source = (ROOT / "Shared/VoiceModel.swift").read_text("utf-8")
        for required in ("func playMeetingOriginal(", "func seekOriginalPlayback(",
                         "func setOriginalPlaybackRate(", "player.enableRate = true"):
            self.assertIn(required, source)

    def test_detail_sheet_is_wired_to_logic_and_project(self):
        """I2 (lva#1137): ein Blatt mit Reiterband, Notizen, Fragen mit Belegen und Player."""
        project = (ROOT / "LocalVoice.xcodeproj/project.pbxproj").read_text("utf-8")
        with patch.object(pathlib.Path, "write_bytes"), patch.object(pathlib.Path, "mkdir"):
            objects = runpy.run_path(str(ROOT / "scripts/generate_project.py"))["objects"]
        membership(self, objects, project, "VoicePhone", "iPhone/MeetingDetailView.swift")
        view = (ROOT / "iPhone/MeetingDetailView.swift").read_text("utf-8")
        library = (ROOT / "iPhone/MeetingLibrary.swift").read_text("utf-8")
        self.assertNotIn("struct MeetingDetailView", library)
        self.assertIn("MeetingDetailView(library: library, voice: voice, original: doc)", library)
        band = view.split('Picker("Ansicht"', 1)[1].split(".pickerStyle(.segmented)", 1)[0]
        order = [band.index('Text("' + name + '")') for name in ("Transkript", "Meine Notizen", "Protokoll")]
        self.assertEqual(order, sorted(order))
        for required in ("library.addNote(", "library.updateNote(", "library.deleteNote(",
                         "library.askQuestion(", "resolveEvidence(", "library.setSpeakerName(",
                         "voice.playMeetingOriginal(", "voice.seekOriginalPlayback(",
                         "voice.setOriginalPlaybackRate(", "FallbackMinutesAction(library: library, doc: doc)"):
            self.assertIn(required, view)
        # Alles, was die frühere Detailseite konnte, bleibt erreichbar.
        manage = view.split("private var manageMenu", 1)[1].split("private var transcriptText", 1)[0]
        for required in ('"Umbenennen"', 'Menu("Teilen"', 'ShareLink("Originaldatei"', '"Löschen"',
                         'accessibilityIdentifier("meetingManage")'):
            self.assertIn(required, manage)
        copy = view.split("private var copyMenu", 1)[1].split("private var manageMenu", 1)[0]
        for required in ("MeetingExport.text(doc)", 'accessibilityIdentifier("meetingCopy")'):
            self.assertIn(required, copy)
        # Eine unbelegte oder fehlgeschlagene Antwort wird als solche gezeigt, nie als Beleg.
        self.assertIn("answer.unsupported", view)
        self.assertIn("ModelFailure", view)
        # Die Wiedergabe endet mit dem Verlassen des Blatts; es gibt dort keine Bedienung mehr dafür.
        disappear = view.split(".onDisappear", 1)[1].split("private static let pageTop", 1)[0]
        self.assertIn("if voice.playingRecordingId == doc.id { voice.stopPlayback() }", disappear)

    def test_detail_sheet_review_findings_stay_fixed(self):
        """Codex-Befunde zu PR #1192 (I2)."""
        view = (ROOT / "iPhone/MeetingDetailView.swift").read_text("utf-8")
        with patch.object(pathlib.Path, "write_bytes"), patch.object(pathlib.Path, "mkdir"):
            objects = runpy.run_path(str(ROOT / "scripts/generate_project.py"))["objects"]
        # Ein Target darf keinen Dateinamen doppelt enthalten, auch nicht aus verschiedenen Ordnern.
        for target in ("VoicePhone", "VoiceWatch"):
            phase = objects[uid(target + "sources")]
            names = [pathlib.PurePosixPath(objects[objects[item]["fileRef"]]["path"]).name for item in phase["files"]]
            self.assertEqual(sorted(set(names)), sorted(names), target)
        # Anzeige, Kopie und Belegsprung teilen sich dieselbe Segmentbasis.
        self.assertIn("ForEach(lines, id: \\.id)", view)
        self.assertNotIn("ForEach(doc.segments", view)
        jump = view.split("private func jump(", 1)[1].split("\n    static func ", 1)[0]
        for required in ("resolveEvidence(index, in: doc)", "doc.questionSegments()", "target.segmentIds", "focusIds = Set(ids)"):
            self.assertIn(required, jump)
        copy = view.split("private var transcriptText", 1)[1].split("private var tasksText", 1)[0]
        self.assertIn("lines.map", copy)
        # Namen überall wie im Export: nur geltende Zuordnungen.
        self.assertNotIn("doc.speakerNames?[", view)
        # Der Notizentwurf wird vor dem Sichern geleert und ein zweiter Tipp gesperrt.
        add = view.split("private func addNote()", 1)[1].split("private func saveEdit()", 1)[0]
        self.assertLess(add.index('noteDraft = ""'), add.index("try await library.addNote("))
        self.assertIn("!savingNote", add)
        # Der Player bricht bei großer Schrift um, statt die Schrift zu kappen.
        self.assertNotIn(".dynamicTypeSize(...", view)
        self.assertIn("typeSize.isAccessibilitySize", view)

    def test_floating_bars_do_not_cover_readable_content(self):
        """Befunde aus den Simulatorbildern zu PR #1192 (Mac, 05.12.2026)."""
        view = (ROOT / "iPhone/MeetingDetailView.swift").read_text("utf-8")
        floating = view.split("private var floating: some View", 1)[1].split("private var askField", 1)[0]
        # Deckende Fläche bis unter die Reiterleiste; bei großer Schrift nur eine Leiste.
        self.assertIn(".background { floatingBackdrop }", floating)
        self.assertIn(".ignoresSafeArea(edges: .bottom)", floating)
        # Der Verlauf liegt nur über den Leisten; dahinter ist die Fläche deckend (Bilder zu 10fba436).
        self.assertIn(".frame(height: Self.floatingFade)", floating)
        self.assertIn(".padding(.top, Self.floatingFade)", floating)
        self.assertNotIn("Gradient.Stop", floating)
        # Zitate stehen bei großer Schrift ungekürzt.
        self.assertIn(".lineLimit(typeSize.isAccessibilitySize ? nil : 3)", view)
        self.assertIn("if originalURL == nil || !typeSize.isAccessibilitySize { askField }", floating)
        player = view.split("private var playerBar: some View", 1)[1].split("private var playButton", 1)[0]
        large = player.split("if typeSize.isAccessibilitySize", 1)[1].split("} else {", 1)[0]
        self.assertIn("askButton", large)
        # Das Reiterband wächst bei großer Schrift mit (Menü statt Segmentband).
        band = view.split("private var paneBand: some View", 1)[1].split("@ViewBuilder private var paneContent", 1)[0]
        self.assertIn("paneOptions.pickerStyle(.menu)", band)
        self.assertIn("paneOptions.pickerStyle(.segmented)", band)
        # Eingabefelder haben eine Kante mit genug Kontrast, auch im dunklen Modus.
        self.assertEqual(view.count(".meetingField()"), 2)
        opacity = float(re.search(r"static var border: Color \{ VoicePalette\.text\.opacity\(([0-9.]+)\) \}", view).group(1))
        for text, background in ((0x1F2937, 0xF8F9FB), (0xEDEDE7, 0x0B0B0C)):
            edge = blend(text, background, opacity)
            self.assertGreaterEqual(contrast(edge, rgb(background)), 3.0)
            self.assertGreaterEqual(contrast(edge, blend(text, background, 0.06)), 3.0)
        with self.assertRaises(AssertionError):
            self.assertGreaterEqual(contrast(blend(0x1F2937, 0xF8F9FB, 0.45), rgb(0xF8F9FB)), 3.0)

    def test_answer_probe_stays_on_the_synthetic_fixture_and_the_validation_path(self):
        """Die DEBUG-Probe darf nie echten Text als „zitiert“ zeigen und nie an validate vorbei."""
        view = (ROOT / "iPhone/MeetingDetailView.swift").read_text("utf-8")
        probe = view.split("private func probe()", 1)[1].split("private var input: some View", 1)[0]
        for required in ("#if DEBUG", 'args.contains("--meeting-answer-probe")', 'firstIndex(of: "--meeting-import-probe")',
                         'doc.originalName.hasPrefix("TEST-")', "doc.originalName == args[index + 1]",
                         "MeetingQuestions.validate(data, document: doc)"):
            self.assertIn(required, probe)
        self.assertNotIn("MeetingAnswer(claims:", view)
        # Die Probe und ihre Hilfstypen stehen vollständig hinter DEBUG; Fehlergründe nennen keine Namen oder Inhalte.
        self.assertEqual(probe.count("#if DEBUG"), 2)
        self.assertEqual(probe.count("#endif"), 2)
        for reason in re.findall(r'ProbeFailure\(reason: "([^"]*)"', probe):
            self.assertNotIn("originalName", reason)
            self.assertNotIn(".text", reason)
        tests = (ROOT / "UITests/VoiceUITests.swift").read_text("utf-8")
        case = tests.split("func testMeetingResultsCopyAndExport()", 1)[1].split("\n    func ", 1)[0]
        # Der Test legt die Schriftgröße fest, weil das Reiterband bei großer Schrift ein Menü ist.
        self.assertIn('"-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"', case)
        # Eindeutige DEBUG-Kennung statt mehrdeutiger Dateinamensuche auf benutzten Simulatoren.
        self.assertIn('"--meeting-detail-probe"', case)
        self.assertIn('app.buttons["meetingEntry-detail-probe"]', case)
        self.assertNotIn("TEST-grounded", case)
        self.assertNotIn("let ready = app.buttons.matching", case)
        self.assertIn("label BEGINSWITH 'Probe-Fehler'", case)

    def test_detail_probe_has_a_long_transcript_and_a_unique_debug_identity(self):
        library = (ROOT / "iPhone/MeetingLibrary.swift").read_text("utf-8")
        self.assertIn("private func seedDetailProbe()", library)
        fixture = library.split("private func seedDetailProbe()", 1)[1].split("#endif", 1)[0]
        self.assertIn("(0..<48).map", fixture)
        self.assertIn('"Spätes Zitat 1194: Der Abschlusstermin bleibt Freitag."', fixture)
        self.assertIn("id: Self.detailProbeID", fixture)
        self.assertIn("archive = fixtureArchive", fixture)
        self.assertIn("FileManager.default.temporaryDirectory", fixture)
        # Die gesonderte Probe öffnet keinen echten Bestand und liegt ganz hinter DEBUG.
        init = library.split("    init() {", 1)[1].split("    func scene(", 1)[0]
        debug_init = init.split("#if DEBUG", 1)[1].split("#endif", 1)[0]
        self.assertIn('if ProcessInfo.processInfo.arguments.contains("--meeting-detail-probe") { return }', debug_init)
        debug = library.split("    #if DEBUG\n    func importProbe()", 1)[1].split("    #endif", 1)[0]
        self.assertIn("private func seedDetailProbe()", debug)
        row = library.split("private func meetingRow(", 1)[1].split(".swipeActions", 1)[0]
        self.assertIn('"meetingEntry-detail-probe"', row.split("#if DEBUG", 1)[1].split("#else", 1)[0])
        self.assertIn('accessibilityIdentifier("meetingEntry")', row.split("#else", 1)[1])
        view = (ROOT / "iPhone/MeetingDetailView.swift").read_text("utf-8")
        probe = view.split("private func probeAnswer(", 1)[1].split("#endif", 1)[0]
        self.assertIn('args.contains("--meeting-detail-probe") ? segments.last : segments.first', probe)
        tests = (ROOT / "UITests/VoiceUITests.swift").read_text("utf-8")
        case = tests.split("func testMeetingResultsCopyAndExport()", 1)[1].split("\n    func ", 1)[0]
        self.assertLess(case.index("XCTAssertFalse(lateQuote.isHittable"), case.index("evidence.tap()"))
        self.assertLess(case.index("waitForCitationInViewport(cited, quote: lateQuote, in: app)"), case.index("notesTab.tap()"))
        helper = tests.split("private func waitForCitationInViewport(", 1)[1].split("\n    private func ", 1)[0]
        for required in ("quote.isHittable", "viewport.contains(cited.frame)", "viewport.contains(quote.frame)",
                         "scroll.frame.intersection(app.frame)"):
            self.assertIn(required, helper)
        self.assertNotIn("swipe", helper)
        self.assertNotIn(".tap()", helper)

    def test_pane_band_stays_reachable_after_a_jump(self):
        """Nach dem Sprung zu einem Zitat bleibt der Reiterwechsel erreichbar (Mac-Lauf bfe4db98)."""
        view = (ROOT / "iPhone/MeetingDetailView.swift").read_text("utf-8")
        page = view.split("private var page: some View", 1)[1].split("private func scroll(", 1)[0]
        self.assertIn("pinnedViews: [.sectionHeaders]", page)
        self.assertIn("} header: { pinnedBand }", page)
        # Das Band steht genau einmal im Blatt und liegt auf einer deckenden Fläche.
        self.assertEqual(len(re.findall(r"^\s+paneBand$", view, re.M)), 1)
        band = page.split("private var pinnedBand: some View", 1)[1]
        self.assertIn(".background { VoicePalette.background.padding(.horizontal, -16) }", band)
        # Ein neuer Reiter beginnt oben; der Sprung zum Zitat behält seine eigene Stelle.
        self.assertIn(".onChange(of: pane)", page)
        self.assertIn("if scrollTarget == nil { proxy.scrollTo(Self.pageTop, anchor: .top) }", page)
        tests = (ROOT / "UITests/VoiceUITests.swift").read_text("utf-8")
        case = tests.split("func testMeetingResultsCopyAndExport()", 1)[1].split("\n    func ", 1)[0]
        # Der Test tippt den Reiter erst, wenn das Blatt zu ist und das Band still steht.
        jump = case.split("evidence.tap()", 1)[1]
        self.assertLess(jump.index("evidence.waitForNonExistence"), jump.index("settle(notesTab)"))
        self.assertLess(jump.index("settle(notesTab)"), jump.index("notesTab.tap()"))
        self.assertIn("private func settle(_ element: XCUIElement", tests)
        # Der Test prüft die markierte Stelle selbst; die Marke gilt nur dem Zitat, nicht zusätzlich der Wiedergabe.
        self.assertLess(jump.index('["meetingSegmentCited"]'), jump.index("settle(notesTab)"))
        self.assertIn('focusIds.contains(item.id) ? "meetingSegmentCited" : "meetingSegment"', view)
        self.assertIn("if !focusIds.isEmpty { return focusIds.contains(item.id) }", view)
        # Derselbe Guard muss auch bei auskommentiertem scrollTo fehlschlagen.
        quote_scroll_guard(self, view)
        call = "withAnimation { proxy.scrollTo(target, anchor: .center) }"
        for replacement in ("", "// " + call, "/* " + call + " */"):
            with self.subTest(scroll=replacement), self.assertRaises(AssertionError):
                quote_scroll_guard(self, view.replace(call, replacement))
        listener = ".onChange(of: scrollTarget) { _, target in scroll(to: target, with: proxy) }"
        with self.assertRaises(AssertionError):
            quote_scroll_guard(self, view.replace(listener, "// " + listener))

    def test_quote_scroll_cancels_stale_jumps_and_releases_pane_changes(self):
        view = (ROOT / "iPhone/MeetingDetailView.swift").read_text("utf-8")
        quote_scroll_lifecycle_guard(self, view)
        # Gegenproben ohne Dateiänderung: fehlender Abbruch an jedem Einstieg,
        # verschluckter Abbruch, veraltetes Scrollen und bedingungslose Rücksetzung.
        cancel = "scrollTask?.cancel()"
        self.assertEqual(view.count(cancel), 3)
        for occurrence, match in enumerate(re.finditer(re.escape(cancel), view)):
            mutant = view[:match.start()] + "// " + view[match.start():]
            with self.subTest(cancel=occurrence), self.assertRaises(AssertionError):
                quote_scroll_lifecycle_guard(self, mutant)
        current = "guard !Task.isCancelled, scrollTarget == target, pane == .transcript else { return }"
        mutations = [
            ("try await Task.sleep", "try? await Task.sleep"),
            ("if scrollTarget == target {", "if true {"),
            ("if pane != .transcript {", "if false {"),
        ]
        self.assertEqual(view.count(current), 2)
        for match in re.finditer(re.escape(current), view):
            mutant = view[:match.start()] + view[match.end():]
            with self.subTest(guard=match.start()), self.assertRaises(AssertionError):
                quote_scroll_lifecycle_guard(self, mutant)
        for old, new in mutations:
            self.assertIn(old, view)
            with self.subTest(mutation=(old, new)), self.assertRaises(AssertionError):
                quote_scroll_lifecycle_guard(self, view.replace(old, new))

    def test_content_never_shows_behind_the_status_bar_and_header_buttons(self):
        """Bilder 9ca46247: Text schien über dem angehefteten Band hinter Uhrzeit und Kopfknöpfen durch."""
        view = (ROOT / "iPhone/MeetingDetailView.swift").read_text("utf-8")
        framed = view.split("private var framed: some View", 1)[1].split("private var sheets: some View", 1)[0]
        self.assertIn(".safeAreaInset(edge: .top, spacing: 0) { topCover }", framed)
        cover = framed.split("private var topCover: some View", 1)[1]
        self.assertIn("VoicePalette.background.ignoresSafeArea(edges: .top)", cover)
        self.assertIn(".allowsHitTesting(false).accessibilityHidden(true)", cover)

    def test_answers_show_claims_as_cited_never_as_verified(self):
        """Fassung i2c: je Aussage der Status „zitiert“ mit Sprung ins Original; Namen nur aus eigener Zuordnung."""
        view = (ROOT / "iPhone/MeetingDetailView.swift").read_text("utf-8")
        sheet = view.split("private struct MeetingQuestionSheet", 1)[1].split("private struct SpeakerNamesSheet", 1)[0]
        for required in ("answer.claims", "entry.claim.cited", '"Zitiert · 1 Stelle"', '"Ohne Zitat aus dem Transkript"',
                         "jump(answer, entry.offset + index)", "offset += claim.evidence.count"):
            self.assertIn(required, sheet)
        status_words_guard(sheet)
        # Gegenproben: jede Schreibweise eines Prüf- oder Belegstatus fällt auf, auch kleingeschrieben.
        for probe in ('"geprüft · \\(count) Stellen"', '"Geprüft · 1 Stelle"', '"VERIFIZIERT"', '"Belegt · 2 Stellen"',
                      '"im Transkript belegt"'):
            with self.subTest(counterprobe=probe), self.assertRaises(AssertionError):
                status_words_guard(sheet.replace('"Zitiert · 1 Stelle"', probe))
        # Vorschläge für Sprechernamen verlassen das Gerät in keinem Exportformat, auch nicht im JSON.
        export = view.split("private func prepareExports()", 1)[1].split("\n    }\n", 1)[0]
        self.assertIn("exported.suggestedSpeakerNames = nil", export)
        self.assertIn("JSONEncoder().encode(exported)", export)
        self.assertNotIn("JSONEncoder().encode(doc)", view)
        speakers = view.split("private struct SpeakerNamesSheet", 1)[1].split("private struct FallbackMinutesAction", 1)[0]
        self.assertIn("doc.suggestedSpeakerNames?[speaker]", speakers)
        self.assertIn("doc.verifiedSpeakerName(for: speaker)", speakers)
        self.assertNotIn("doc.speakerNames", speakers)


if __name__ == "__main__":
    unittest.main()
