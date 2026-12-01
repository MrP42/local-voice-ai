"""Offline-Verträge mit Gegenproben für das Sprechen-Redesign P3 (ruhiger Verlauf); ohne Bau, ohne Netz.

Geprüft wird der Quelltext von `iPhone/Assistant/AssistantConversationView.swift`:
- keine `RoundedRectangle`-Fläche um Antworttext, Begrüßung, Hinweise, Vorschläge und Vorbereitung;
- genau EINE Denk-Anzeige (grau, animiert, Bewegung reduzieren beachtet), kein Spinner (`ProgressView()`) im Verlauf;
- Quellen sichtbar (`assistantSources`), KI-Hinweis bleibt (Codex-Vorgabe), Kennzeichnung je Antwort bleibt;
- kein hartes Blau, Akzente aus `VoicePalette`; Nutzerblase neutral mit normalem Textkontrast;
- AX5 (lva#1096): Bedienleiste gedeckelt und einzeilig, Kopfsymbole bleiben in ihrer 44-pt-Fläche; VoiceCore unberührt.
"""
from pathlib import Path
import subprocess
import sys
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
VIEW = 'iPhone/Assistant/AssistantConversationView.swift'


def read(path):
    file = ROOT / path
    return file.read_text(encoding='utf-8') if file.exists() else ''


def section(source, start, end):
    if start not in source:
        return ''
    rest = source.split(start, 1)[1]
    return rest.split(end, 1)[0] if end in rest else ''


class CalmHistoryContracts(unittest.TestCase):

    def test_no_card_around_answer_and_rows(self):
        view = read(VIEW)
        for start, end in (('private func assistantBubble(', '/// Die Unterbrechung'),
                           ('private func greetingBubble(', 'private func userBubble('),
                           ('private func noticeView(', '/// Die Mindesthöhe'),
                           ('private func holdBand(', 'private func holdButton('),
                           ('private func preparing(', '/// Hinweis als Zeile'),
                           ('private func suggestionLabel(', '// MARK: Blasen')):
            body = section(view, start, end)
            self.assertTrue(body, start)
            self.assertNotIn('.background(', body, f'Fläche in {start}')
            self.assertNotIn('RoundedRectangle(cornerRadius: 12).stroke', body, f'Rahmen in {start}')
        notice = section(view, '@ViewBuilder private func noticeButton(', 'private func noticeLabel(')
        self.assertNotIn('.buttonStyle(.bordered)', notice, 'Hinweisknöpfe randlos')
        self.assertIn('.buttonStyle(.borderless)', notice)

    def test_exactly_one_thinking_indicator(self):
        view = read(VIEW)
        self.assertNotIn('ProgressView()', view, 'kein Spinner')
        self.assertEqual(view.count('AssistantThinkingDots(reduceMotion: reduceMotion)'), 1, 'eine Implementierung der Denk-Anzeige')
        current = section(view, '@ViewBuilder private var currentExchange: some View {', '/// Denkanzeige unter')
        self.assertIn('talk.phase == .thinking, talk.thinking == nil', current, 'nur ohne gestreamten Denkprozess')
        self.assertIn('thinkingLabel(active: true)', current)
        label = section(view, 'private func thinkingLabel(active: Bool) -> some View {', 'private func thinkingDetail(')
        self.assertIn('VoicePalette.secondaryText', label, 'grau')
        dots = section(view, 'private struct AssistantThinkingDots', '}\n}\n')
        self.assertIn('if reduceMotion {', dots)

    def test_sources_and_ai_notice_stay(self):
        view = read(VIEW)
        self.assertIn('.accessibilityIdentifier("assistantSources")', view)
        self.assertIn('if talk.style == .natural { aiNoticeView(embedded: false) }', view, 'KI-Hinweis bleibt (Codex)')
        self.assertIn('Label(note, systemImage: "sparkles")', section(view, 'private func freeformBlock(', 'private func sourceList('))

    def test_no_hard_blue(self):
        view = read(VIEW)
        for gone in ('Color(red: 0, green: 0.4, blue: 0.8)', 'AssistantColors.fill', 'Color.blue', '.foregroundStyle(.blue)', 'Color.red'):
            self.assertNotIn(gone, view)
        self.assertIn('static var accent: Color { VoicePalette.accent }', view)
        user = section(view, 'private func userBubble(', '/// Marke je Ausgabeeinheit')
        self.assertIn('.foregroundStyle(VoicePalette.text)', user, 'normaler Textkontrast')
        self.assertNotIn('.white', user)

    def test_ax5_keeps_half_height(self):
        view = read(VIEW)
        bottom = section(view, 'private var bottom: some View {', 'private var stateText')
        self.assertIn('.dynamicTypeSize(...Self.controlsTypeCap)', bottom)
        no_model = section(view, 'private var noModelControls: some View {', 'private var chooseModelLabel')
        self.assertNotIn('VStackLayout', no_model, 'Modell auswählen und Beenden in einer Zeile')
        self.assertIn('accessibilityShowsLargeContentViewer', no_model)
        controls = section(view, 'private var controls: some View {', 'private var keyboardButton')
        self.assertNotIn('VStack', controls, 'kein Stapel ab AX4')
        for icon in ('Image(systemName: "xmark")', 'Image(systemName: "ellipsis.circle")'):
            line = section(view, icon, '.frame(width: 44, height: 44)')
            self.assertIn('.dynamicTypeSize(...DynamicTypeSize.xxxLarge)', line, icon)

    def test_voicecore_untouched(self):
        result = subprocess.run(['git', 'diff', '--name-only', 'origin/main', '--', ':(glob)**/VoiceCore/**'],
                                cwd=ROOT, capture_output=True, text=True)
        self.assertEqual(result.stdout.strip(), '', 'VoiceCore wird in P3 nicht geändert')

    def test_files_use_lf(self):
        for path in (VIEW, 'scripts/test_ios_calm_history_contracts.py'):
            self.assertFalse(b'\r' in (ROOT / path).read_bytes(), path)


class Counterprobes(unittest.TestCase):
    """Jede Prüfung muss rot werden, wenn die Änderung fehlt (Quelltext im Speicher verändert, nichts auf der Platte)."""

    def test_missing_change_is_red(self):
        cases = [
            ('                if interrupted { interruptedMark }\n            }\n',
             '                if interrupted { interruptedMark }\n            }\n            .background(Color.clear, in: RoundedRectangle(cornerRadius: 16))\n',
             'test_no_card_around_answer_and_rows'),
            ('.buttonStyle(.borderless)\n                .accessibilityIdentifier(actionIdentifier(action))',
             '.buttonStyle(.bordered)\n                .accessibilityIdentifier(actionIdentifier(action))', 'test_no_card_around_answer_and_rows'),
            ('thinkingLabel(active: true)', 'ProgressView()', 'test_exactly_one_thinking_indicator'),
            ('.accessibilityIdentifier("assistantSources")', '', 'test_sources_and_ai_notice_stay'),
            ('if talk.style == .natural { aiNoticeView(embedded: false) }', '', 'test_sources_and_ai_notice_stay'),
            ('.background(AssistantColors.userBubble, in: RoundedRectangle(cornerRadius: 16))\n                .foregroundStyle(VoicePalette.text)',
             '.background(Color(red: 0, green: 0.4, blue: 0.8), in: RoundedRectangle(cornerRadius: 16))\n                .foregroundStyle(.white)',
             'test_no_hard_blue'),
            ('            .dynamicTypeSize(...Self.controlsTypeCap)\n', '\n', 'test_ax5_keeps_half_height'),
            ('Image(systemName: "xmark").font(.body.weight(.semibold)).dynamicTypeSize(...DynamicTypeSize.xxxLarge)',
             'Image(systemName: "xmark").font(.body.weight(.semibold))', 'test_ax5_keeps_half_height'),
        ]
        original = read
        module = sys.modules[__name__]
        for before, after, method in cases:
            with self.subTest(method=method, before=before[:50]):
                source = original(VIEW)
                self.assertIn(before, source, 'Marke der Gegenprobe fehlt')
                changed = source.replace(before, after, 1)
                with patch.object(module, 'read', side_effect=lambda p, s=changed: s if p == VIEW else original(p)):
                    result = unittest.TestResult()
                    CalmHistoryContracts(method).run(result)
                self.assertFalse(result.errors, result.errors)
                self.assertTrue(result.failures, 'Gegenprobe blieb grün')


if __name__ == '__main__':
    unittest.main()
