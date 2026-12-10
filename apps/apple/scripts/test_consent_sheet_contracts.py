"""Einwilligungsblatt zu lva#1194: Das Blatt sagt, was zum Start fehlt, und hält den Startknopf in Reichweite.
Grobe Verdrahtungsprüfung; das Verhalten prüft der UI-Test testConsentSaysWhatIsMissingAndKeepsStartInReach am Mac.
"""
import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
VIEWS = "iPhone/LiveMeeting/LiveMeetingViews.swift"
TESTS = "UITests/VoiceUITests.swift"


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def sheet_of(views):
    return views.split("struct ConsentSheet: View {", 1)[1].split("struct LiveBoardContent", 1)[0]


def ordered(t, text, first, second):
    """Beide Stellen stehen da, die erste vor der zweiten."""
    a, b = text.find(first), text.find(second)
    t.assertGreaterEqual(a, 0, first)
    t.assertGreaterEqual(b, 0, second)
    t.assertLess(a, b, (first, second))


def hint_guard(t, sheet):
    """Der Hinweis nennt die fehlende Angabe und springt in das Feld; er verschwindet, sobald alles vollständig ist."""
    t.assertIn("guard !record.isComplete else { return nil }", sheet)
    t.assertIn('"der Zweck"', sheet)
    t.assertIn('"wer verantwortlich ist"', sheet)
    t.assertIn('"Zum Starten fehlt noch: "', sheet)
    t.assertIn('"Zum Fortsetzen fehlt noch: "', sheet)
    t.assertIn("Button { focus = missing.first } label: {", sheet)
    t.assertIn('.accessibilityIdentifier("consentMissing")', sheet)
    t.assertIn('.focused($focus, equals: .purpose).accessibilityIdentifier("consentPurpose")', sheet)
    t.assertIn(".focused($focus, equals: .controller)", sheet)
    t.assertIn('.accessibilityIdentifier("consentController")', sheet)
    # Der Startknopf bleibt an die vollständige Einwilligung gebunden.
    t.assertIn(".disabled(!record.isComplete)", sheet)
    ordered(t, sheet, '.accessibilityIdentifier("consentMissing")', '.accessibilityIdentifier("consentConfirm")')
    t.assertEqual(sheet.count('.accessibilityIdentifier("consentConfirm")'), 1)


def layout_guard(t, sheet):
    """Gewöhnliche Schrift: Hinweis, Start und „Abbrechen“ fest unten. Sehr große Schrift: alles im Formular.
    „Abbrechen“ nie in der Kopfleiste, sonst wird der Titel gekürzt (Titel zwischen Knöpfen höchstens 13 Zeichen)."""
    t.assertIn("private var pinsActions: Bool { !typeSize.isAccessibilitySize }", sheet)
    t.assertIn(".safeAreaInset(edge: .bottom, spacing: 0) { if pinsActions { pinnedActions } }", sheet)
    t.assertIn(".background(Color(uiColor: .systemGroupedBackground).ignoresSafeArea(edges: .bottom))", sheet)
    t.assertIn("if !pinsActions {", sheet)
    inline = sheet.split("if !pinsActions {", 1)[1].split(".safeAreaInset", 1)[0]
    t.assertIn("confirmBlock", inline)
    t.assertIn('Button("Abbrechen", role: .cancel, action: onCancel)', inline)
    pinned = sheet.split("private var pinnedActions: some View {", 1)[1].split("var body: some View", 1)[0]
    t.assertIn("confirmBlock", pinned)
    t.assertIn('Button("Abbrechen", role: .cancel, action: onCancel)', pinned)
    t.assertNotIn(".toolbar", sheet)
    # Bei sehr großer Schrift wird der Titel mehrzeilig statt gekürzt.
    t.assertIn("axis: .vertical).lineLimit(1...4)", sheet)


def takeover_guard(t, views, sheet):
    """Variante A (lva#1138, Patrick 10.12.2026): Übernommene Namen und Agenda stehen vor dem Start zur Prüfung da.
    Reine Anzeige aus den Gesprächswerten der Übernahme; keine Freigabe, keine Speicherung, nur beim Start."""
    preview = views.split("struct ConsentTakeoverPreview: Equatable {", 1)[1].split("struct ConsentSheet: View {", 1)[0]
    t.assertIn("init(fields: CalendarEventFields) {", preview)
    t.assertIn("names = (fields.participantNames ?? []).compactMap(clean)", preview)
    t.assertIn("agenda = (fields.agenda ?? \"\").split(whereSeparator: \\.isNewline).compactMap { clean(String($0)) }", preview)
    for gone in ("start", "location", "modelFields", "UserDefaults", "AppStorage", "write(", "save"):
        t.assertNotIn(gone, preview)
    t.assertIn("self.takeover = takeover.flatMap { $0.isEmpty ? nil : $0 }", sheet)
    t.assertIn("if isStart, let takeover { takeoverSection(takeover) }", sheet)
    t.assertIn('.accessibilityIdentifier("consentTakeover")', sheet)
    # Die Agenda steht vollständig da: Geprüft wird, was nach dem Ende bleibt.
    section = sheet.split("private func takeoverSection(", 1)[1].split("static let takeoverNote", 1)[0]
    t.assertIn("ForEach(takeover.agenda.indices, id: \\.self) { index in", section)
    t.assertIn("Text(takeover.agenda[index]).fixedSize(horizontal: false, vertical: true)", section)
    t.assertIn(".accessibilityElement(children: .contain)", section)
    t.assertNotIn("lineLimit", section)
    t.assertIn('Text("Aus dem Termin übernommen")', sheet)
    t.assertIn("Diese Angaben bleiben nach dem Ende in der gespeicherten Besprechung.", sheet)
    t.assertIn("takeover: model.calendarTakeover.map { ConsentTakeoverPreview(fields: $0.conversationFields) }", views)
    t.assertEqual(views.count("ConsentTakeoverPreview(fields:"), 1)


def ui_test_guard(t, tests):
    t.assertIn("func testConsentSaysWhatIsMissingAndKeepsStartInReach()", tests)
    body = tests.split("func testConsentSaysWhatIsMissingAndKeepsStartInReach()", 1)[1].split("\n    func ", 1)[0]
    for line in ('"consentMissing"', '"consentConfirm"', '"consentController"', "wer verantwortlich ist", "cancelConsent("):
        t.assertIn(line, body)
    t.assertEqual(tests.count('["consentTakeover"]'), 3)
    # Lange Agenda bei größter Schrift: letzter Punkt lesbar, Startknopf am Formularende erreichbar (Codex zu #1206).
    long = tests.split("func testCalendarLongAgendaKeepsConsentUsableAtLargestTextSize()", 1)[1].split("\n    func ", 1)[0]
    for line in ('"--calendar-probe-long-agenda"', "UICTContentSizeCategoryAccessibilityXXXL", '"TEST Punkt 14:"', 'app.buttons["consentConfirm"]',
                 "XCTAssertLessThanOrEqual(last.frame.maxY, window.maxY", "XCTAssertGreaterThanOrEqual(last.frame.minY, window.minY"):
        t.assertIn(line, long)


class ConsentSheetContracts(unittest.TestCase):
    def setUp(self):
        self.sheet = sheet_of(read(VIEWS))
        self.tests = read(TESTS)

    def test_hint(self):
        hint_guard(self, self.sheet)

    def test_layout(self):
        layout_guard(self, self.sheet)

    def test_takeover(self):
        views = read(VIEWS)
        takeover_guard(self, views, self.sheet)
        probes = [
            ("takeover: model.calendarTakeover.map { ConsentTakeoverPreview(fields: $0.conversationFields) }",
             "takeover: model.calendarTakeover.map { ConsentTakeoverPreview(fields: $0.modelFields) }"),
            ("if isStart, let takeover { takeoverSection(takeover) }", "if let takeover { takeoverSection(takeover) }"),
            ("split(whereSeparator: \\.isNewline).compactMap { clean(String($0)) }", "split(whereSeparator: \\.isNewline).prefix(3).compactMap { clean(String($0)) }"),
            ("(fields.agenda ?? \"\")", "(fields.location ?? \"\")"),
            ("Text(takeover.agenda[index]).fixedSize(horizontal: false, vertical: true)", "Text(takeover.agenda[index]).lineLimit(1)"),
            ("self.takeover = takeover.flatMap { $0.isEmpty ? nil : $0 }", "self.takeover = takeover"),
        ]
        for old, new in probes:
            changed = views.replace(old, new, 1)
            self.assertNotEqual(changed, views, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                takeover_guard(self, changed, sheet_of(changed))

    def test_ui_test(self):
        ui_test_guard(self, self.tests)

    def test_counterprobes(self):
        """Jede Verschlechterung muss auffallen."""
        mutants = [
            (hint_guard, self.sheet.replace("guard !record.isComplete else { return nil }", "")),
            (hint_guard, self.sheet.replace('.accessibilityIdentifier("consentMissing")', "")),
            (hint_guard, self.sheet.replace("Button { focus = missing.first } label: {", "Button { } label: {")),
            (hint_guard, self.sheet.replace(".disabled(!record.isComplete)", "")),
            (hint_guard, self.sheet.replace('"wer verantwortlich ist"', '"Verantwortlich"')),
            (layout_guard, self.sheet.replace(".safeAreaInset(edge: .bottom, spacing: 0) { if pinsActions { pinnedActions } }", "")),
            (layout_guard, self.sheet.replace(".ignoresSafeArea(edges: .bottom))", ")")),
            (layout_guard, self.sheet.replace('confirmBlock\n            Button("Abbrechen", role: .cancel, action: onCancel)', "confirmBlock")),
            (layout_guard, self.sheet.replace(".navigationBarTitleDisplayMode(.inline)", ".navigationBarTitleDisplayMode(.inline).toolbar { }")),
            (layout_guard, self.sheet.replace("axis: .vertical).lineLimit(1...4)", ")")),
        ]
        for guard, mutant in mutants:
            with self.assertRaises(AssertionError):
                guard(self, mutant)
        with self.assertRaises(AssertionError):
            ui_test_guard(self, self.tests.replace("func testConsentSaysWhatIsMissingAndKeepsStartInReach()", "func x()"))


if __name__ == "__main__":
    unittest.main()
