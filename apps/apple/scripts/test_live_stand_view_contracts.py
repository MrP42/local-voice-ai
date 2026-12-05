"""Offline-Wächter für Live-Ansicht und Tischmodus (I6, lva#1141).

Das Verhalten der Anzeige-Projektion prüfen die LiveStandDisplayTests am Mac; hier stehen die
Verdrahtung, die Schriftgrade des Tischmodus, Kontraste und die Grenzen der DEBUG-Probe.
"""
import hashlib
import pathlib
import re
import runpy
import unittest
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[1]
VIEWS = ("iPhone/LiveMeeting/LiveStandViews.swift", "iPhone/LiveMeeting/LiveTableView.swift")
PHONE = VIEWS + ("iPhone/LiveMeeting/LiveStandProbe.swift", "iPhone/LiveMeeting/LiveMeetingViews.swift",
                 "VoiceCore/Sources/VoiceCore/LiveStandDisplay.swift")


def read(path):
    return (ROOT / path).read_text("utf-8")


def uid(name):
    return hashlib.sha1(name.encode()).hexdigest()[:24].upper()


def rgb(value):
    return ((value >> 16) & 255, (value >> 8) & 255, value & 255)


def blend(foreground, background, alpha):
    return tuple(b * (1 - alpha) + f * alpha for f, b in zip(foreground, background))


def contrast(first, second):
    def luminance(color):
        channels = [c / 255 for c in color]
        linear = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in channels]
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
    high, low = sorted((luminance(first), luminance(second)), reverse=True)
    return (high + 0.05) / (low + 0.05)


def literals(source):
    """Sichtbare Texte: Zeichenketten ohne Kommentare."""
    code = "\n".join(line.split("//", 1)[0] for line in source.splitlines())
    return re.findall(r'"((?:[^"\\]|\\.)*)"', code)


class LiveStandViewContracts(unittest.TestCase):
    def test_new_sources_are_in_the_phone_target_once(self):
        with patch.object(pathlib.Path, "write_bytes"), patch.object(pathlib.Path, "mkdir"):
            objects = runpy.run_path(str(ROOT / "scripts/generate_project.py"))["objects"]
        project = read("LocalVoice.xcodeproj/project.pbxproj")
        phase = objects[uid("VoicePhone" + "sources")]
        paths = [objects[objects[item]["fileRef"]]["path"] for item in phase["files"]]
        checked_in = re.search(r'"' + uid("VoicePhone" + "sources") + r'" = \{ ([^{}]*)\}', project)
        self.assertIsNotNone(checked_in)
        for path in PHONE:
            with self.subTest(path=path):
                self.assertTrue((ROOT / path).is_file())
                self.assertEqual(paths.count(path), 1)
                self.assertEqual(checked_in.group(1).count('"' + uid("VoicePhone" + path) + '"'), 1)
        # Dateinamen sind im Target eindeutig, auch über Ordner hinweg.
        names = [pathlib.PurePosixPath(path).name for path in paths]
        self.assertEqual(len(names), len(set(names)))
        # Die Uhr hat keine Live-Ansicht; die neuen Dateien gehören nur ins iPhone-Target.
        watch = objects[uid("VoiceWatch" + "sources")]
        watch_paths = [objects[objects[item]["fileRef"]]["path"] for item in watch["files"]]
        for path in PHONE:
            self.assertNotIn(path, watch_paths)

    def test_views_take_values_and_actions_not_the_model(self):
        """Dieselbe Ansicht zeigt Aufnahme und Probe; nur der Rahmen kennt das Modell."""
        for path in VIEWS:
            with self.subTest(path=path):
                source = read(path)
                self.assertNotIn("LiveMeetingModel", source)
                self.assertNotIn("ObservedObject", source)
        screen = read("iPhone/LiveMeeting/LiveMeetingViews.swift")
        board = screen.split("struct LiveMeetingBoard: View", 1)[1]
        self.assertNotIn("model.", board)
        self.assertNotIn("legacyLive", screen)
        frame = screen.split("struct LiveMeetingScreen: View", 1)[1].split("struct LiveMeetingBoard: View", 1)[0]
        self.assertIn("LiveMeetingBoard(content: content, actions: actions, notes: $model.notes)", frame)
        for action in ("confirmDone: { id in model.confirmDone(id) }", "discard: { id in model.discard(id) }",
                       "rejectAnswer: { id in model.rejectAnswer(id) }", "setMarker: { model.setMarker() }",
                       "pause: { model.pause() }", "resume: { model.resume() }"):
            self.assertIn(action, frame)
        self.assertIn("stand: model.live", frame)

    def test_consent_stays_one_tap_away(self):
        """„Person kommt“ hält die Aufnahme an; ohne neue Bestätigung gibt es kein „Weiter“."""
        screen = read("iPhone/LiveMeeting/LiveMeetingViews.swift")
        self.assertIn("personJoined: { model.requestJoin(); consentFor = .personJoined(model.audioPosition) }", screen)
        bar = screen.split("private var actionBar: some View", 1)[1].split("private var stopButton: some View", 1)[0]
        self.assertIn('barButton("Person kommt", "person.badge.plus", id: "livePersonJoined", action: actions.personJoined)', bar)
        waiting = bar.split("if waitingForConsent {", 1)[1].split("} else if", 1)[0]
        self.assertIn('barButton("Einwilligung"', waiting)
        self.assertNotIn("actions.resume", waiting)
        self.assertIn("content.phase == .awaitingConsent || content.phase == .savingConsent", screen)
        # Verlangt die Aufnahme eine Einwilligung, endet der Tischmodus: Dort gäbe es den Knopf nicht.
        self.assertIn(".onChange(of: content.running) { _, running in if !running { tableMode = false } }", screen)
        self.assertIn("if tableMode, content.running { table(display) } else { overview(display) }", screen)

    def test_stand_shows_topics_agenda_and_marked_proposals(self):
        views = read(VIEWS[0])
        body = views.split("struct LiveStandView: View", 1)[1].split("extension LiveStandView", 1)[0]
        for required in ("if !display.planned.isEmpty { agendaBar }", "if !display.summary.isEmpty { summaryCard }",
                         "ForEach(display.topics) { topic in topicBlock(topic) }",
                         "if !display.proposals.isEmpty { proposalArea }", 'select(.entry(entry.id))',
                         'Label("Vorschläge der KI", systemImage: "sparkles")', "dash: [5, 4]",
                         '"Vorschläge stehen nicht im Protokoll."'):
            self.assertIn(required, body)
        # Ohne Termin gibt es keine Agenda-Leiste; Vorschläge werden hier nicht übernommen.
        self.assertNotIn("adopt", views)
        # Abhaken und Verwerfen nur für offene Aufgaben und Fragen; „Noch offen“ nur bei vorgeschlagener Antwort.
        sheet = views.split("struct LiveStandItemSheet: View", 1)[1].split("struct LiveAgendaSheet: View", 1)[0]
        self.assertIn("if let entry = detail.entry, entry.canClose { actions(entry) }", sheet)
        proposed = sheet.split("if entry.state == .answerProposed {", 1)[1].split("} else {", 1)[0]
        self.assertIn("rejectAnswer(entry.id)", proposed)
        self.assertEqual(sheet.count("rejectAnswer(entry.id)"), 1)
        core = read("VoiceCore/Sources/VoiceCore/LiveStandDisplay.swift")
        self.assertIn("public var canClose: Bool { (kind == .task || kind == .question) && state != .closed }", core)
        self.assertIn('case "discarded": return nil', core)

    def test_wording_never_claims_verification(self):
        """Ein Zitat zeigt eine Stelle; es prüft nichts."""
        for path in VIEWS + ("iPhone/LiveMeeting/LiveStandProbe.swift",):
            with self.subTest(path=path):
                for text in literals(read(path)):
                    self.assertIsNone(re.search(r"verifizier|geprüft|belegt|bewiesen", text, re.I), text)
        sheet = read(VIEWS[0])
        self.assertIn('var quoteTitle = "Stelle im Transkript"', sheet)
        self.assertIn('quoteTitle: "Anlass"', sheet)
        self.assertIn('"Die KI meint, diese Frage wurde beantwortet. Du entscheidest."', sheet)
        # Gegenprobe: Der Wächter schlägt auf die verbotenen Wörter an, auch klein geschrieben.
        for bad in ('Text("Belegt")', 'Text("von der KI geprüft")', 'Label("Verifiziert", systemImage: "x")'):
            self.assertTrue(any(re.search(r"verifizier|geprüft|belegt|bewiesen", t, re.I) for t in literals(bad)))

    def test_table_mode_sizes_are_readable_from_sixty_centimetres(self):
        """Abnahme lva#1141: Schriftgrad belegt. Vorschau Bildschirme 4 und 24."""
        table = read(VIEWS[1])
        self.assertIn("static let topicSize: CGFloat = 27, topicCap: CGFloat = 38", table)
        self.assertIn("static let entrySize: CGFloat = 19, entryCap: CGFloat = 27", table)
        self.assertIn("static let clockSize: CGFloat = 54, clockSizeLargeType: CGFloat = 44", table)
        # Die Schrift wächst mit der Einstellung und ist erst oberhalb der Vorschau-Werte gedeckelt.
        self.assertIn("@ScaledMetric(relativeTo: .title) private var topicScaled = LiveTableView.topicSize", table)
        self.assertIn("@ScaledMetric(relativeTo: .title3) private var entryScaled = LiveTableView.entrySize", table)
        self.assertIn(".system(size: min(topicScaled, Self.topicCap), weight: .bold)", table)
        self.assertIn(".system(size: min(entryScaled, Self.entryCap))", table)
        # Einträge stehen nie kleiner da als der Fließtext der größten Standardstufe (xxxL: 23 pt bei 17 pt Basis).
        self.assertGreaterEqual(19 * 26 / 20, 23)
        # Nichts wird abgeschnitten: Inhalt scrollt, Texte haben keine Zeilengrenze außer der Uhr.
        self.assertIn("ScrollView {", table)
        self.assertEqual(table.count(".lineLimit("), 1)
        self.assertIn(".minimumScaleFactor(0.6).lineLimit(1)", table)
        self.assertNotIn(".dynamicTypeSize(", table)

    def test_table_mode_has_two_buttons_on_an_opaque_bar(self):
        table = read(VIEWS[1])
        controls = table.split("private var controls: some View", 1)[1].split("static func markerLine", 1)[0]
        self.assertIn("VStack(spacing: 10) { markerButton; pauseButton }", controls)
        self.assertIn("HStack(spacing: 14) { markerButton; pauseButton }", controls)
        self.assertIn(".background { VoicePalette.background.ignoresSafeArea(edges: .bottom) }", controls)
        self.assertIn(".safeAreaInset(edge: .bottom, spacing: 0) { controls }", table)
        self.assertEqual(table.count("Button("), 3)  # Merker, Pause, Tischmodus beenden
        self.assertIn(".frame(maxWidth: .infinity, minHeight: 68)", table)
        self.assertIn("if !large { asides(topic) }", table)
        # Wach bleibt der Bildschirm über den Wächter des Modells, solange die Aufnahme läuft.
        model = read("iPhone/LiveMeeting/LiveMeetingModel.swift")
        self.assertIn('awakeToken = IdleTimerGuard.app.acquire("Live-Aufnahme")', model)

    def test_colours_reach_their_contrast(self):
        app = read("Shared/VoiceApp.swift")

        def colour(name):
            return rgb(int(re.search(r"static let " + name + r" = 0x([0-9A-Fa-f]{6})", app).group(1), 16))

        brand = colour("signalYellow")
        views = read(VIEWS[0])
        self.assertIn(".background(VoicePalette.brand.opacity(0.14), in: RoundedRectangle(cornerRadius: 14))", views)
        self.assertIn("strokeBorder(VoicePalette.text.opacity(0.6)", views)
        self.assertIn(".opacity(entry.state == .closed ? 0.72 : 1)", views)
        self.assertIn("static var secondaryText: Color { text.opacity(0.72) }", app)
        for text, background in (("lightText", "lightBackground"), ("darkText", "darkBackground")):
            with self.subTest(scheme=background):
                area = blend(brand, colour(background), 0.14)
                self.assertGreaterEqual(contrast(colour(text), area), 4.5)
                self.assertGreaterEqual(contrast(blend(colour(text), area, 0.72), area), 4.5)
                self.assertGreaterEqual(contrast(blend(colour(text), colour(background), 0.6), colour(background)), 3)
                # Erledigte Einträge stehen mit 72 % Deckkraft auf dem Seitenhintergrund.
                self.assertGreaterEqual(contrast(blend(colour(text), colour(background), 0.72), colour(background)), 4.5)
                # Marken: Text auf 8 % Textfarbe.
                mark = blend(colour(text), colour(background), 0.08)
                self.assertGreaterEqual(contrast(colour(text), mark), 4.5)
        # Die Art eines Eintrags trägt das Symbol, nicht die Farbe: kein Orange, kein Violett.
        for path in VIEWS:
            source = read(path)
            self.assertNotIn(".orange", source)
            self.assertNotIn(".purple", source)

    def test_probe_is_debug_only_and_records_nothing(self):
        probe = read("iPhone/LiveMeeting/LiveStandProbe.swift")
        self.assertTrue(probe.startswith("#if DEBUG\n"))
        self.assertTrue(probe.rstrip().endswith("#endif"))
        self.assertEqual(probe.count("#if "), 1)
        for forbidden in ("LiveMeetingModel(", "LiveCapture", "MeetingLibrary", "LiveSummarizer", "FileManager", "UserDefaults", "AVAudio"):
            self.assertNotIn(forbidden, probe)
        self.assertIn('static let title = "TEST Jour fixe Digitalisierung"', probe)
        self.assertIn('hint: "Probe mit erfundenen Daten. Es wird nichts aufgenommen."', probe)
        # Die Probe ändert den Stand nur über dessen eigene Funktionen.
        for action in ("stand.confirmDone(id)", "stand.discard(id)", "stand.rejectAnswer(id)"):
            self.assertIn(action, probe)
        screen = read("iPhone/LiveMeeting/LiveMeetingViews.swift")
        self.assertEqual(screen.count("LiveStandProbe"), 2)
        body = screen.split("var body: some View {\n        #if DEBUG", 1)[1].split("#endif", 1)[0]
        self.assertIn("if LiveStandProbe.active { LiveStandProbeScreen() } else { recordingScreen }", body.split("#else", 1)[0])
        self.assertEqual(body.split("#else", 1)[1].strip(), "recordingScreen")
        tests = read("UITests/VoiceUITests.swift")
        case = tests.split("func testLiveStandShowsTopicsQuoteAndTableMode()", 1)[1].split("\n    func ", 1)[0]
        self.assertIn('"--live-stand-probe", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"', case)
        self.assertIn('XCTAssertFalse(app.buttons["consentConfirm"].exists', case)
        for identifier in ("liveSummary", "liveAgendaBar", "liveEntry", "liveItemQuote", "liveItemDone", "liveSegmentShown",
                           "liveAgendaPoint", "liveMarker", "liveMarkerCount", "liveTableOpen", "liveTableTopic",
                           "liveTablePause", "liveTableClose", "liveStop"):
            with self.subTest(identifier=identifier):
                self.assertIn(identifier, case)
                self.assertTrue(any('"' + identifier + '"' in read(path) for path in PHONE), identifier)


if __name__ == "__main__":
    unittest.main()
