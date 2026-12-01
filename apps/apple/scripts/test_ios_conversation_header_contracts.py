"""Offline-Verträge mit Gegenproben für das Sprechen-Redesign P1 (Kopfzeile des Gesprächs); ohne Bau, ohne Netz.

Geprüft wird der Quelltext von `iPhone/Assistant/AssistantConversationView.swift` und den UI-Tests:
- Kopfzeile mit höchstens drei Zielen (Schließen, Titel-Menü des Assistenten, „Mehr“), kein Anhängen- oder Modellknopf darin;
- Modellwahl und Bereiche je EINE Implementierung (kein Auswahldialog, kein Blatt „Bereiche“), beide im Menü „Mehr“;
- Bezeichner für die UI-Tests bleiben erhalten; KI-Hinweis und die Art (Lokal/Cloud) in der Zustandszeile bleiben;
- Touch-Ziele mindestens 44 pt, VoiceOver-Beschriftungen, deutsche Texte mit echten Umlauten.
"""
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
VIEW = 'iPhone/Assistant/AssistantConversationView.swift'
TESTS = 'UITests/VoiceUITests.swift'


def read(path):
    file = ROOT / path
    return file.read_text(encoding='utf-8') if file.exists() else ''


def section(source, start, end):
    """Text von `start` bis zum nächsten `end`; leer, wenn eine Marke fehlt (dann schlagen die Prüfungen fehl, statt zu werfen)."""
    if start not in source:
        return ''
    rest = source.split(start, 1)[1]
    return rest.split(end, 1)[0] if end in rest else ''


HEADER_START = 'private var header: some View {'
HEADER_END = 'private var closeButton: some View {'
MENU_START = 'private var optionsMenu: some View {'
MENU_END = '// MARK: Verlauf'
# Alles, was als eigenes Ziel in der Kopfzeile stehen könnte (Unteransichten und rohe Knöpfe).
HEADER_CANDIDATES = ('closeButton', 'assistantTitleMenu', 'optionsMenu', 'modelSubmenu', 'areasSubmenu', 'assistantChip',
                     'modelMenu', 'showAttach', 'Button(', 'Menu {', 'paperclip')


class ConversationHeaderContracts(unittest.TestCase):
    maxDiff = 400

    def test_header_has_at_most_three_targets(self):
        view = read(VIEW)
        header = section(view, HEADER_START, '.padding(.horizontal, 8).padding(.top, 4)')
        self.assertTrue(header, 'Kopfzeile nicht gefunden')
        found = [token for token in HEADER_CANDIDATES if token in header]
        self.assertEqual(found, ['closeButton', 'assistantTitleMenu', 'optionsMenu'])
        # Reihenfolge: Schließen links, Titel in der Mitte, „Mehr“ rechts.
        positions = [header.index(token) for token in found]
        self.assertEqual(positions, sorted(positions))
        self.assertIn('if !accessible { assistantTitleMenu', header, 'bei sehr großer Schrift weicht das Titel-Menü in den Inhalt aus')
        content = section(view, 'private var content: some View {', 'private func scrollToLastExchange')
        self.assertIn('if accessible {\n                        assistantTitleMenu', content)

    def test_more_menu_holds_attach_model_areas_options(self):
        menu = section(read(VIEW), MENU_START, MENU_END)
        self.assertTrue(menu, 'Menü „Mehr“ nicht gefunden')
        for token in ('"Neues Gespräch"', '"Inhalt anhängen …"', 'accessibilityIdentifier("assistantContextAttach")', 'modelSubmenu',
                      'areasSubmenu', '"Optionen …"', 'accessibilityIdentifier("assistantOptions")', 'accessibilityLabel("Mehr")',
                      'accessibilityIdentifier("assistantMenu")', 'frame(width: 44, height: 44)'):
            self.assertIn(token, menu)

    def test_model_and_areas_have_one_implementation(self):
        view = read(VIEW)
        for gone in ('confirmationDialog', 'modelChoiceButtons', 'showModelChoice', 'areasSheet', 'showAreas', 'assistantAreasDone',
                     '"Apple-Systemmodell · lokal"'):
            self.assertNotIn(gone, view)
        self.assertEqual(view.count('@ViewBuilder private var modelChoices: some View'), 1)
        self.assertEqual(view.count('choice("Apple-Systemmodell"'), 1, 'Modellliste genau einmal gebaut')
        self.assertEqual(view.count('ForEach(AssistantArea.allCases'), 1, 'Bereichsschalter genau einmal gebaut')
        # Alle Wege zur Modellwahl (Untermenü, Knopf ohne Modell, Hinweis, Vorschlag) nutzen dieselbe Liste.
        self.assertGreaterEqual(view.count('{ modelChoices }'), 3)
        self.assertIn('Menu { areaToggles }', view)
        sub = section(view, 'private var modelSubmenu: some View {', '/// Die Modellwahl, EINE Implementierung')
        self.assertIn('modelChoices', sub)
        self.assertIn('accessibilityIdentifier("assistantModel")', sub)
        self.assertIn('Lokale Modelle …', section(view, '@ViewBuilder private var modelChoices', 'private func choice('))

    def test_identifiers_and_voiceover_kept(self):
        view = read(VIEW)
        for identifier in ('assistantClose', 'assistantProfileChip', 'assistantMenu', 'assistantModel', 'assistantModelCurrent',
                           'assistantContextAttach', 'assistantOptions', 'assistantChooseModel', 'assistantNoticeChooseModel',
                           'assistantNoticeOpenAreas', 'assistantAINotice', 'assistantState'):
            self.assertIn(f'"{identifier}"', view)
        title = section(view, 'private var assistantTitleMenu: some View {', 'private func assistantTitleLabel(')
        self.assertIn('accessibilityLabel("Assistent: \\(name)")', title)
        self.assertIn('accessibilityIdentifier("assistantProfileChip")', title)
        label = section(view, 'private func assistantTitleLabel(', '/// Inhalt des Titel-Menüs')
        self.assertIn('minHeight: 44', label)
        close = section(view, HEADER_END, '/// Titel-Menü')
        for token in ('frame(width: 44, height: 44)', 'accessibilityLabel("Schließen")', 'accessibilityShowsLargeContentViewer'):
            self.assertIn(token, close)

    def test_assistant_switch_asks_before_clearing(self):
        view = read(VIEW)
        pick = section(view, 'private func pickAssistant(', '/// Untermenü „Modell“')
        self.assertIn('talk.hasConversation', pick)
        self.assertIn('switchingProfile = profile', pick)
        header = section(view, HEADER_START, HEADER_END)
        self.assertIn('Der bisherige Verlauf wird gelöscht.', header)
        self.assertIn('talk.selectAssistant(profile.id)', header)
        self.assertIn('"Assistenten verwalten …"', view)

    def test_ai_notice_and_cloud_stay_visible(self):
        view = read(VIEW)
        self.assertIn('aiNoticeView(embedded: false)', view, 'KI-Hinweis bleibt vorerst')
        state = section(view, 'private var sourcesLine: String {', 'private var contextLine')
        self.assertIn('talk.isCloud ? "Cloud" : "Lokal"', state, 'Cloud bleibt in der Zustandszeile sichtbar')

    def test_ui_tests_follow(self):
        tests = read(TESTS)
        for gone in ('assistantAreasDone', '"Apple-Systemmodell · lokal"', 'testAssistantHeaderShowsOnlyKindOnModelChipAndNameInMenu'):
            self.assertNotIn(gone, tests)
        for token in ('func testAssistantHeaderHasThreeTargetsAndModelInMoreMenu()', 'app.buttons["assistantContextAttach"].waitForExistence',
                      '"assistantModelCurrent"', 'XCTAssertFalse(app.buttons["assistantModel"].exists'):
            self.assertIn(token, tests)

    def test_german_texts_use_umlauts(self):
        view = read(VIEW)
        for transcribed in ('Gespraech', 'anhaengen', 'Schliessen', 'geloescht', 'Buecher', 'oeffnet', 'waehlen'):
            self.assertNotIn(transcribed, view)

    def test_files_use_lf(self):
        for path in (VIEW, TESTS, 'scripts/test_ios_conversation_header_contracts.py'):
            self.assertFalse(b'\r' in (ROOT / path).read_bytes(), path)


class Counterprobes(unittest.TestCase):
    """Jede Prüfung muss rot werden, wenn die Änderung fehlt (Quelltext im Speicher verändert, nichts auf der Platte)."""

    def test_missing_change_is_red(self):
        cases = [
            (VIEW, '            closeButton\n            Spacer(minLength: 0)\n',
             '            closeButton\n            Button { showAttach = true } label: { Image(systemName: "paperclip") }\n            Spacer(minLength: 0)\n',
             'test_header_has_at_most_three_targets'),
            (VIEW, 'if !accessible { assistantTitleMenu.layoutPriority(1) }',
             'if !accessible { assistantTitleMenu.layoutPriority(1); modelSubmenu }', 'test_header_has_at_most_three_targets'),
            (VIEW, '                modelSubmenu\n                areasSubmenu\n', '                areasSubmenu\n',
             'test_more_menu_holds_attach_model_areas_options'),
            (VIEW, '.accessibilityIdentifier("assistantContextAttach")', '', 'test_more_menu_holds_attach_model_areas_options'),
            (VIEW, '            bottom\n', '            bottom\n                .confirmationDialog("Modell auswählen", isPresented: .constant(false)) { EmptyView() }\n',
             'test_model_and_areas_have_one_implementation'),
            (VIEW, 'Menu { areaToggles }', 'Button { }', 'test_model_and_areas_have_one_implementation'),
            (VIEW, 'Section("Lokal") {\n            choice("Apple-Systemmodell"',
             'Section("Lokal") {\n            choice("Apple-Systemmodell", .apple, icon: "cpu")\n            choice("Apple-Systemmodell"',
             'test_model_and_areas_have_one_implementation'),
            (VIEW, '.accessibilityIdentifier("assistantModel")', '.accessibilityIdentifier("assistantModelMenu")',
             'test_model_and_areas_have_one_implementation'),
            (VIEW, '.accessibilityLabel("Assistent: \\(name)")', '.accessibilityLabel(name)', 'test_identifiers_and_voiceover_kept'),
            (VIEW, '.accessibilityIdentifier("assistantProfileChip")', '.accessibilityIdentifier("assistantTitle")',
             'test_identifiers_and_voiceover_kept'),
            (VIEW, 'if talk.hasConversation { switchingProfile = profile } else { talk.selectAssistant(profile.id) }',
             'talk.selectAssistant(profile.id)', 'test_assistant_switch_asks_before_clearing'),
            (VIEW, 'if talk.style == .natural { aiNoticeView(embedded: false) }', '', 'test_ai_notice_and_cloud_stay_visible'),
            (VIEW, 'return "\\(talk.isCloud ? "Cloud" : "Lokal") · Quellen: \\(list)"', 'return "Quellen: \\(list)"',
             'test_ai_notice_and_cloud_stay_visible'),
            (VIEW, '"Inhalt anhängen …"', '"Inhalt anhaengen …"', 'test_german_texts_use_umlauts'),
            (TESTS, 'let option = app.buttons["Apple-Systemmodell"]', 'let option = app.buttons["Apple-Systemmodell · lokal"]',
             'test_ui_tests_follow'),
            (TESTS, 'func testAssistantHeaderHasThreeTargetsAndModelInMoreMenu()', 'func testAssistantHeaderShowsOnlyKindOnModelChipAndNameInMenu()',
             'test_ui_tests_follow'),
        ]
        original = read
        module = sys.modules[__name__]
        for path, before, after, method in cases:
            with self.subTest(method=method, before=before[:50]):
                source = original(path)
                self.assertIn(before, source, 'Marke der Gegenprobe fehlt')
                changed = source.replace(before, after, 1)
                with patch.object(module, 'read', side_effect=lambda p, s=changed, t=path: s if p == t else original(p)):
                    result = unittest.TestResult()
                    ConversationHeaderContracts(method).run(result)
                self.assertFalse(result.errors, result.errors)
                self.assertTrue(result.failures, 'Gegenprobe blieb grün')


if __name__ == '__main__':
    unittest.main()
