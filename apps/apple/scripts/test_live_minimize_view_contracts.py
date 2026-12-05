"""Oberfläche zu lva#1197 (Rückmeldung vom Gerät 05.12.2026): Besprechung verkleinern, zurückkehren, Einstellungen während
der Aufnahme und KI-Auswertung nachträglich freigeben oder beenden. Grobe Verdrahtungsprüfung; das Verhalten prüfen die
UI-Tests testLiveMeetingMinimizesAndReturnsFromEveryTab und testLiveAIScopeChangesFromMenuAndStand am Mac.
Die Logik (Halter, Nachweis, Sperren) sichert test_live_session_contracts.py.
"""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
CONTROLS = "iPhone/LiveMeeting/LiveMeetingControls.swift"
VIEWS = "iPhone/LiveMeeting/LiveMeetingViews.swift"
STAND = "iPhone/LiveMeeting/LiveStandViews.swift"
PROBE = "iPhone/LiveMeeting/LiveStandProbe.swift"
LIBRARY = "iPhone/MeetingLibrary.swift"
APP = "Shared/VoiceApp.swift"
PANEL = "iPhone/ModelPanel.swift"
TESTS = "UITests/VoiceUITests.swift"


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def ordered(t, text, first, second):
    """Beide Stellen stehen da, die erste vor der zweiten."""
    t.assertIn(first, text)
    t.assertIn(second, text)
    t.assertLess(text.index(first), text.index(second))


def cover_guard(t, sources):
    """Das Vollbild hängt an der Reiterleiste, nicht mehr am Reiter „Gespräche“; die Leiste steht in jedem Reiter."""
    app, library = sources[APP], sources[LIBRARY]
    t.assertEqual(app.count(".modifier(LiveMeetingCoverHost())"), 1)
    t.assertEqual(app.count(".modifier(LiveMeetingBarHost())"), 3)
    for tab in ("MeetingLibraryView(", "ReadingPagesTab()", "LibraryTab()"):
        t.assertIn(tab, app)
        start = app.index(tab)
        t.assertIn(".modifier(LiveMeetingBarHost())", app[start:app.index(".tabItem {", start)], tab)
    host = library.split("struct LiveMeetingCoverHost: ViewModifier {", 1)[1]
    t.assertIn("content.fullScreenCover(isPresented: $liveMeeting.isPresented) {", host)
    t.assertIn("if let model = liveMeeting.model { LiveMeetingScreen(model: model) }", host)
    view = library.split("struct MeetingLibraryView: View {", 1)[1].split("struct LiveMeetingCoverHost", 1)[0]
    t.assertNotIn("fullScreenCover(isPresented: $liveMeeting", view)
    # Die Liste beobachtet den Halter nicht: Er meldet jede Sekunde und jedes erkannte Wort.
    t.assertNotIn("@ObservedObject private var liveMeeting", view)
    t.assertIn(".safeAreaInset(edge: .bottom, spacing: 0) { LiveMeetingCapsuleSlot(capsule: capsule) }", view)


def board_guard(t, sources):
    """Kopf der Live-Ansicht: Verkleinern als Knopf, Menü mit Tischmodus, KI-Auswertung und Einstellungen."""
    views = sources[VIEWS]
    board = views.split("struct LiveMeetingBoard: View", 1)[1].split("private struct LiveTranscriptView", 1)[0]
    for line in (
        "Button(action: actions.minimize) {",
        '.accessibilityIdentifier("liveMinimize")',
        '.accessibilityIdentifier("liveMore")',
        '.disabled(!content.running).accessibilityIdentifier("liveTableOpen")',
        "if content.aiChangeable { aiItem }",
        'Button("KI-Auswertung beenden", systemImage: "xmark.circle") { actions.changeAI(false) }',
        'Button("KI-Auswertung freigeben", systemImage: "sparkles") { actions.changeAI(true) }',
        'Button("Einstellungen", systemImage: "slider.horizontal.3", action: actions.openSettings)',
        "grantAI: content.aiChangeable && content.running ? { actions.changeAI(true) } : nil)",
    ):
        t.assertEqual(board.count(line), 1, line)
    header = board.split("private var header: some View", 1)[1].split("private var compactHeader", 1)[0]
    ordered(t, header, "minimizeButton", "clock")
    ordered(t, header, "titleText", "moreMenu")
    # „Aufnahme beenden“ steht nur in der Leiste unten, nie im Menü.
    menu = board.split("private var moreMenu: some View", 1)[1].split("@ViewBuilder private var aiItem", 1)[0]
    t.assertNotIn("actions.stop", menu)
    stand = sources[STAND].split("private var withoutAI: some View", 1)[1].split("private var agendaBar", 1)[0]
    t.assertIn("if let grantAI {", stand)
    t.assertIn('.accessibilityIdentifier("liveGrantAI")', stand)
    t.assertNotIn("nicht freigegeben", sources[STAND])


def scope_guard(t, sources):
    """Die Änderung geht nur über das Modell: anhalten, Blatt, Nachweis zum Zeitpunkt der Bestätigung, sonst zurücknehmen."""
    views = sources[VIEWS]
    screen = views.split("struct LiveMeetingScreen: View", 1)[1].split("struct LiveMeetingBoard: View", 1)[0]
    change = screen.split("private func changeAI(_ grant: Bool) {", 1)[1].split("private func showScope", 1)[0]
    ordered(t, change, "let resumes = model.phase == .recording", "guard model.requestScopeChange(aiAnalysis: grant) else { return }")
    ordered(t, change, "guard model.requestScopeChange(aiAnalysis: grant) else { return }", "showScope(resumes: resumes)")
    # Menü und Stand-Karte rufen diese Funktion; ein leerer Rückruf ließe beide Knöpfe ohne Wirkung.
    t.assertEqual(screen.count("changeAI: { grant in changeAI(grant) },"), 1)
    show = screen.split("private func showScope(resumes: Bool?) {", 1)[1].split("private func confirmScope", 1)[0]
    t.assertIn("guard let record = model.scopeChangeRecord() else {", show)
    t.assertIn("model.cancelScopeChange()", show)
    confirm = screen.split("private func confirmScope() {", 1)[1].split("private func consentSheet", 1)[0]
    t.assertIn("guard let record = model.scopeChangeRecord() else { model.cancelScopeChange(); return }", confirm)
    t.assertIn("Task { await model.confirmScopeChange(record) }", confirm)
    t.assertIn("LiveScopeSheet(request: request, onConfirm: confirmScope, onCancel: { scopeFor = nil; model.cancelScopeChange() })", screen)
    t.assertIn(".interactiveDismissDisabled()", screen.split("LiveScopeSheet(request: request", 1)[1].split(".sheet(isPresented: $showSettings)", 1)[0])
    # „Einwilligung“ öffnet das Blatt zur offenen Frage; eine KI-Änderung ist kein „Person kommt hinzu“.
    ask = screen.split("private func askConsent() {", 1)[1].split("private func changeAI", 1)[0]
    t.assertIn("reason == .aiAnalysisGranted || reason == .aiAnalysisRevoked", ask)
    ordered(t, ask, "showScope(resumes: nil)", "consentFor = .personJoined(model.audioPosition)")
    t.assertIn("minimize: { MeetingLibrary.shared.liveMeeting.minimize() },", screen)
    t.assertIn("aiChangeable: model.kind == .meeting", screen)
    sheet = sources[CONTROLS].split("struct LiveScopeSheet: View {", 1)[1]
    for text in ("Ausgewertet wird nur, was ab dieser Stelle gesagt wird.", "Alle haben zugestimmt – freigeben",
                 "Ohne KI-Auswertung weiter", "Der bisherige Stand bleibt stehen.", '"liveScopeConfirm"', '"liveScopeCancel"'):
        t.assertIn(text, sheet)
    # Jeder Knopf ruft seinen eigenen Rückruf: Bestätigen nie den Abbruch, Abbrechen nie die Bestätigung.
    t.assertEqual(sheet.count("onConfirm"), 2)
    t.assertEqual(sheet.count("onCancel"), 2)
    buttons = sheet.split("var body: some View {", 1)[1]
    ordered(t, buttons, "Button(action: onConfirm) {", '.accessibilityIdentifier("liveScopeConfirm")')
    t.assertNotIn("onCancel", buttons.split("Button(action: onConfirm) {", 1)[1].split('.accessibilityIdentifier("liveScopeConfirm")', 1)[0])
    cancel = buttons.split('.accessibilityIdentifier("liveScopeConfirm")', 1)[1].split('.accessibilityIdentifier("liveScopeCancel")', 1)[0]
    t.assertIn('Button(request.grant ? "Ohne KI-Auswertung weiter" : "Weiter auswerten", role: .cancel, action: onCancel)', cancel)
    t.assertNotIn("onConfirm", cancel)


def bar_guard(t, sources):
    """Leiste „Besprechung läuft“: nur verkleinert sichtbar, führt zurück, ersetzt in „Gespräche“ die Aufnahme-Kapsel."""
    controls = sources[CONTROLS]
    bar = controls.split("struct LiveMeetingBar: View {", 1)[1].split("struct LiveMeetingBarHost", 1)[0]
    t.assertIn("guard !liveMeeting.isPresented else { return false }", bar)
    t.assertIn("return liveMeeting.showsAsRunning || liveMeeting.model?.error != nil", bar)
    t.assertIn("Button { liveMeeting.reopen() } label: {", bar)
    t.assertIn('.accessibilityIdentifier("liveMeetingBar")', bar)
    t.assertIn(".lineLimit(1).fixedSize()", bar)
    reopen = controls.split("func reopen() {", 1)[1].split("\n    }\n", 1)[0]
    t.assertIn("if isRunning { returnToMeeting() } else if model?.error != nil { isPresented = true }", reopen)
    slot = controls.split("struct LiveMeetingCapsuleSlot: View {", 1)[1].split("struct LiveMeetingSettingsNotice", 1)[0]
    t.assertIn("if !liveMeeting.showsAsRunning { capsule }", slot)
    # Die Probe steht nur in DEBUG-Zweigen.
    outside = "".join(part.split("#endif", 1)[1] if "#endif" in part else part for part in controls.split("#if DEBUG"))
    t.assertNotIn("LiveStandProbe", outside)
    t.assertIn("if let reason = AudioSessionCoordinator.shared.blockReason { library.error = reason.localizedDescription }", sources[LIBRARY])
    # Uhr und Phase der Leiste kommen aus dem entprellten Status, nicht aus dem Modell.
    t.assertIn("@ObservedObject private var status = MeetingLibrary.shared.liveMeeting.status", bar)
    t.assertIn("return Double(status.snapshot.durationSeconds)", bar)
    t.assertIn("return status.snapshot.phase", bar)
    # Der Anzeigetext heißt anders als der beobachtete Status (doppelte Deklaration bräche den Bau).
    t.assertIn("private var statusText: String {", bar)
    t.assertIn("Text(statusText)", bar)


def members(text):
    """Namen der Eigenschaften je Typ (Einrückung vier Leerzeichen), um doppelte Deklarationen zu finden."""
    found, owner = [], "Datei"
    for line in text.split("\n"):
        head = re.match(r"^(?:private |fileprivate |final |public )*(?:struct|class|extension|enum|actor) (\w+)", line)
        if head:
            owner = head.group(1)
            continue
        member = re.match(r"^    (?:@\w+(?:\([^)]*\))? )*(?:private |fileprivate |static |nonisolated |private\(set\) |lazy |weak )*(?:var|let) (\w+)", line)
        if member:
            found.append(owner + "." + member.group(1))
    return found


def unique_guard(t, sources):
    """Kein Typ der Live-Ansichten deklariert eine Eigenschaft zweimal; das Parsen allein fängt das nicht."""
    for path in (CONTROLS, VIEWS, STAND, PROBE):
        names = members(sources[path])
        t.assertGreater(len(names), 3, path)
        t.assertEqual(sorted(set(n for n in names if names.count(n) > 1)), [], path)


def settings_guard(t, sources):
    """Einstellungen während der Aufnahme: als Blatt über dem Vollbild, mit Hinweis und Sperren nach dem Modell."""
    panel, controls, views = sources[PANEL], sources[CONTROLS], sources[VIEWS]
    t.assertIn(".sheet(isPresented: $showSettings) { ModelPanel(model: VoiceModel.shared) }", views)
    t.assertIn("if liveMeeting.showsAsRunning { LiveMeetingSettingsNotice() }", panel)
    t.assertIn(".disabled(liveMeeting.locks(.microphoneProcessing))", panel)
    t.assertIn(".disabled(liveMeeting.locks(.recognitionModel))", panel)
    locks = controls.split("func locks(_ setting: LiveRecordingSetting) -> Bool {", 1)[1].split("\n    }\n", 1)[0]
    t.assertIn("guard showsAsRunning else { return false }", locks)
    t.assertIn("return model?.access(to: setting) == .locked", locks)
    t.assertIn('.accessibilityIdentifier("settingsRecordingNotice")', controls)


class LiveMinimizeViewContracts(unittest.TestCase):
    def setUp(self):
        self.sources = {p: read(p) for p in (CONTROLS, VIEWS, STAND, PROBE, LIBRARY, APP, PANEL)}

    def test_cover_hangs_on_the_tab_bar_and_the_bar_sits_in_every_tab(self):
        cover_guard(self, self.sources)

    def test_header_offers_minimize_menu_and_ai_release(self):
        board_guard(self, self.sources)

    def test_ai_scope_change_goes_through_the_model_only(self):
        scope_guard(self, self.sources)

    def test_bar_returns_and_replaces_the_capsule(self):
        bar_guard(self, self.sources)

    def test_settings_open_over_the_recording_with_locks(self):
        settings_guard(self, self.sources)

    def test_no_property_is_declared_twice(self):
        unique_guard(self, self.sources)

    def test_counterprobes_are_rejected(self):
        probes = [
            (APP, "            LibraryTab().modifier(LiveMeetingBarHost())", "            LibraryTab()", cover_guard),
            (APP, "        .modifier(LiveMeetingCoverHost())\n", "", cover_guard),
            (LIBRARY, "    private let liveMeeting = MeetingLibrary.shared.liveMeeting", "    @ObservedObject private var liveMeeting = MeetingLibrary.shared.liveMeeting", cover_guard),
            (LIBRARY, "LiveMeetingCapsuleSlot(capsule: capsule)", "capsule", cover_guard),
            (VIEWS, "if content.aiChangeable { aiItem }", "aiItem", board_guard),
            (VIEWS, ".disabled(!content.running).accessibilityIdentifier(\"liveTableOpen\")", ".accessibilityIdentifier(\"liveTableOpen\")", board_guard),
            (VIEWS, "grantAI: content.aiChangeable && content.running ? { actions.changeAI(true) } : nil)", "grantAI: { actions.changeAI(true) })", board_guard),
            (VIEWS, "guard model.requestScopeChange(aiAnalysis: grant) else { return }", "_ = model.requestScopeChange(aiAnalysis: grant)", scope_guard),
            (VIEWS, "onCancel: { scopeFor = nil; model.cancelScopeChange() })", "onCancel: { scopeFor = nil })", scope_guard),
            (VIEWS, "guard let record = model.scopeChangeRecord() else { model.cancelScopeChange(); return }", "guard let record = model.scopeChangeRecord() else { return }", scope_guard),
            (VIEWS, "aiChangeable: model.kind == .meeting", "aiChangeable: true", scope_guard),
            (VIEWS, "changeAI: { grant in changeAI(grant) },", "changeAI: { _ in },", scope_guard),
            (VIEWS, "        showScope(resumes: resumes)\n", "", scope_guard),
            (CONTROLS, "Button(action: onConfirm) {", "Button(action: onCancel) {", scope_guard),
            (CONTROLS, "role: .cancel, action: onCancel)", "role: .cancel, action: onConfirm)", scope_guard),
            (VIEWS, "onConfirm: confirmScope, onCancel: { scopeFor = nil; model.cancelScopeChange() })", "onConfirm: { scopeFor = nil; model.cancelScopeChange() }, onCancel: confirmScope)", scope_guard),
            (VIEWS, "Task { await model.confirmScopeChange(record) }", "model.cancelScopeChange()", scope_guard),
            (CONTROLS, "    private var statusText: String {", "    private var status: String {", unique_guard),
            (CONTROLS, "guard !liveMeeting.isPresented else { return false }", "", bar_guard),
            (CONTROLS, "if !liveMeeting.showsAsRunning { capsule }", "capsule", bar_guard),
            (LIBRARY, "if let reason = AudioSessionCoordinator.shared.blockReason { library.error = reason.localizedDescription }", "if false {}", bar_guard),
            (CONTROLS, "return Double(status.snapshot.durationSeconds)", "return liveMeeting.duration", bar_guard),
            (PANEL, ".disabled(liveMeeting.locks(.recognitionModel))", "", settings_guard),
            (CONTROLS, "return model?.access(to: setting) == .locked", "return true", settings_guard),
        ]
        for path, before, after, guard in probes:
            with self.subTest(path=path, probe=before):
                self.assertEqual(self.sources[path].count(before), 1)
                broken = dict(self.sources, **{path: self.sources[path].replace(before, after)})
                with self.assertRaises(AssertionError):
                    guard(self, broken)

    def test_ui_tests_cover_minimize_return_settings_and_scope(self):
        tests = read(TESTS)
        phone = "".join(self.sources.values())
        back = tests.split("func testLiveMeetingMinimizesAndReturnsFromEveryTab()", 1)[1].split("\n    func ", 1)[0]
        opener = tests.split("private func openLiveProbe(", 1)[1].split("\n    }\n", 1)[0]
        self.assertIn('"--live-stand-probe"', opener)
        self.assertIn("openLiveProbe(app)", back)
        menu = tests.split("private func liveMenu(", 1)[1].split("\n    }\n", 1)[0]
        self.assertIn('app.buttons["liveMore"]', menu)
        self.assertIn('"liveMore"', phone)
        self.assertIn("liveMenu(app, item:", back)
        for identifier in ("liveMinimize", "liveMeetingBar", "liveMinimizeItem", "liveSettings", "settingsRecordingNotice", "liveStop"):
            with self.subTest(identifier=identifier):
                self.assertIn(identifier, back)
                self.assertIn('"' + identifier + '"', phone)
        for tab in ("Gespräche", "Vorlesen", "Bibliothek"):
            self.assertIn(tab, back)
        scope = tests.split("func testLiveAIScopeChangesFromMenuAndStand()", 1)[1].split("\n    func ", 1)[0]
        self.assertIn("openLiveProbe(app)", scope)
        for identifier in ("liveAIRevoke", "liveScopeConfirm", "liveScopeCancel", "liveWithoutAI", "liveGrantAI", "liveScopePaused"):
            with self.subTest(identifier=identifier):
                self.assertIn(identifier, scope)
                self.assertIn('"' + identifier + '"', phone)


if __name__ == "__main__":
    unittest.main()
