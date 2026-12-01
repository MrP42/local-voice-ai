"""Offline-Verträge mit Gegenproben für das Sprechen-Redesign P2 (Sprechfläche mit großem Ring); ohne Bau, ohne Netz.

Geprüft wird der Quelltext von `iPhone/Assistant/AssistantConversationView.swift`:
- Ring 96 pt (`@ScaledMetric`, gedeckelt bei 120 pt) als Hauptaktion je Zustand, Seitenknöpfe Tastatur und Beenden, eine Zustandszeile;
- Halo-Skala 0,7–1,35 mit dem Pegel (Pegel 0 → 0,7, Pegel 1 → 1,35); bei „Bewegung reduzieren“ kein Skalieren, sondern Strichstärke;
- Magic Tap = Ring; Zustandswechsel des Rings werden angesagt; Bezeichner `assistantMute`/`assistantStop` bleiben;
- `contextLine`/`sourcesLine` entfallen, Cloud bleibt sichtbar, der KI-Hinweis bleibt; VoiceCore unberührt; keine Umschrift.
"""
from pathlib import Path
import re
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


def halo_scale(view, level):
    """Wertet die Skalenformel des Rings aus dem Quelltext aus (Ersatz für den Snapshot mit Pegel 0 und 1)."""
    match = re.search(r'static func haloScale\(level: Double\) -> Double \{ ([0-9.]+) \+ ([0-9.]+) \* min\(max\(level, 0\), 1\) \}', view)
    if not match:
        return None
    return float(match.group(1)) + float(match.group(2)) * min(max(level, 0), 1)


class SpeakingSurfaceContracts(unittest.TestCase):

    def test_ring_size_and_side_buttons(self):
        view = read(VIEW)
        self.assertIn('@ScaledMetric(relativeTo: .title) private var ringMetric: CGFloat = 96', view)
        self.assertIn('private var ringSize: CGFloat { min(ringMetric, 120) }', view)
        self.assertIn('@ScaledMetric(relativeTo: .title) private var sideMetric: CGFloat = 52', view)
        controls = section(view, 'private var controls: some View {', 'private var ringButton: some View {')
        self.assertTrue(controls, 'Sprechfläche nicht gefunden')
        # Normale Größen: eine Zeile Tastatur | Ring | Beenden; ab AX4 Ring über den Seitenknöpfen.
        # Immer eine Zeile Tastatur | Ring | Beenden; die Bedienleiste wächst höchstens bis AX1 (P3, lva#1096).
        self.assertIn('.dynamicTypeSize(...Self.controlsTypeCap)', view)
        self.assertIn('private static let controlsTypeCap = DynamicTypeSize.accessibility1', view)
        wide = controls
        order = [wide.find(token) for token in ('keyboardButton', 'ringButton', 'endButton')]
        self.assertNotIn(-1, order)
        self.assertEqual(order, sorted(order), 'links Tastatur, Mitte Ring, rechts Beenden')
        self.assertIn('.accessibilityIdentifier("assistantKeyboard")', view)
        self.assertIn('.accessibilityIdentifier("assistantEnd")', view)
        self.assertIn('HStack(alignment: .top', controls, 'auch bei sehr großer Schrift eine Zeile')
        self.assertNotIn('accessible', controls, 'kein Umschalten auf Raster bei großer Schrift')
        self.assertNotIn('AssistantGridLayout', view)

    def test_targets_at_least_44(self):
        view = read(VIEW)
        ring = section(view, 'private var ringButton: some View {', '// MARK: Ring')
        self.assertIn('.frame(minWidth: 44, minHeight: 44)', ring)
        side = section(view, 'private struct AssistantSideButton', '/// Drei graue Punkte')
        self.assertIn('minHeight: 44', side)
        self.assertIn('min(sideMetric, 64)', view)

    def test_ring_action_per_state(self):
        view = read(VIEW)
        action = section(view, 'private var ringAction: RingAction {', 'private var ringTitle')
        for token in ('if talk.loading { return .wait }', 'guard talk.running else { return .start }',
                      'if talk.phase == .thinking || talk.phase == .speaking { return .stop }', 'return talk.muted ? .listen : .mute'):
            self.assertIn(token, action)
        titles = section(view, 'private var ringTitle: String {', 'private var ringSymbol')
        for token in ('"Sprechen"', '"Stumm"', '"Zuhören"', '"Anhalten"'):
            self.assertIn(token, titles)
        perform = section(view, 'private func performRing() {', 'private func announceRing')
        for token in ('await talk.start()', 'talk.toggleMute()', 'talk.stopAnswer()'):
            self.assertIn(token, perform)
        ring = section(view, 'private var ringButton: some View {', '// MARK: Ring')
        self.assertIn('Text(ringTitle)', ring, 'Beschriftung sichtbar unter dem Ring')
        self.assertIn('.accessibilityLabel(ringTitle)', ring, 'Beschriftung = VoiceOver-Label')

    def test_identifiers_kept(self):
        view = read(VIEW)
        ids = section(view, 'private var ringIdentifier: String {', 'private func performRing')
        self.assertIn('case .stop: return "assistantStop"', ids)
        self.assertIn('case .mute, .listen, .wait: return "assistantMute"', ids)
        for token in ('"assistantState"', '"assistantKeyboard"', '"assistantEnd"', '"assistantChooseModel"', '"assistantField"', '"assistantSend"'):
            self.assertIn(token, view)

    def test_magic_tap_and_announcement(self):
        view = read(VIEW)
        magic = section(view, 'private func magicTap() {', 'private func sendDraft')
        self.assertIn('performRing()', magic)
        self.assertIn('.onChange(of: ringTitle) { _, title in announceRing(title) }', view)
        self.assertIn('AccessibilityNotification.Announcement(', section(view, 'private func announceRing', '\n    }\n'))

    def test_halo_follows_level(self):
        view = read(VIEW)
        self.assertAlmostEqual(halo_scale(view, 0), 0.7)
        self.assertAlmostEqual(halo_scale(view, 1), 1.35)
        self.assertNotAlmostEqual(halo_scale(view, 0), halo_scale(view, 1))
        halo = section(view, '@ViewBuilder private var halo: some View {', 'private func breath')
        self.assertIn('.scaleEffect(Self.haloScale(level: level))', halo)
        self.assertIn('meter.level', section(view, 'private struct AssistantRing', '@ViewBuilder private var halo'))

    def test_reduce_motion_has_no_scaling(self):
        view = read(VIEW)
        halo = section(view, '@ViewBuilder private var halo: some View {', 'private func breath')
        reduced = section(halo, 'if listening, reduceMotion {', '} else if listening {')
        self.assertTrue(reduced, 'Zweig für „Bewegung reduzieren“ fehlt')
        self.assertNotIn('scaleEffect', reduced)
        self.assertIn('lineWidth: Self.strokeWidth(level: level)', reduced)
        self.assertIn('phase == .speaking, !reduceMotion', halo, 'Atmen nur ohne „Bewegung reduzieren“')

    def test_one_status_line_cloud_and_ai_notice_stay(self):
        view = read(VIEW)
        for gone in ('private var sourcesLine', 'private var contextLine', 'Antwortet aus deinen Inhalten'):
            self.assertNotIn(gone, view)
        self.assertIn('return talk.isCloud ? "Cloud" : "Lokal"', section(view, 'private var kindText: String? {', 'private var statusLine'))
        self.assertIn('Text(statusLine)', section(view, 'private var stateBlock: some View {', 'private var composer'))
        self.assertIn('aiNoticeView(embedded: false)', view)

    def test_voicecore_untouched(self):
        result = subprocess.run(['git', 'diff', '--name-only', 'origin/main', '--', ':(glob)**/VoiceCore/**'],
                                cwd=ROOT, capture_output=True, text=True)
        self.assertEqual(result.stdout.strip(), '', 'VoiceCore wird in P2 nicht geändert')

    def test_german_texts_use_umlauts(self):
        view = read(VIEW)
        for transcribed in ('Zuhoeren', 'Sprechflaeche', 'hoere', 'Gespraech', 'Oeffnet'):
            self.assertNotIn(transcribed, view)

    def test_files_use_lf(self):
        for path in (VIEW, 'scripts/test_ios_speaking_surface_contracts.py'):
            self.assertFalse(b'\r' in (ROOT / path).read_bytes(), path)


class Counterprobes(unittest.TestCase):
    """Jede Prüfung muss rot werden, wenn die Änderung fehlt (Quelltext im Speicher verändert, nichts auf der Platte)."""

    def test_missing_change_is_red(self):
        cases = [
            ('private var ringMetric: CGFloat = 96', 'private var ringMetric: CGFloat = 56', 'test_ring_size_and_side_buttons'),
            ('.dynamicTypeSize(...Self.controlsTypeCap)', '', 'test_ring_size_and_side_buttons'),
            ('.frame(minWidth: 44, minHeight: 44)', '.frame(minWidth: 30, minHeight: 30)', 'test_targets_at_least_44'),
            ('return talk.muted ? .listen : .mute', 'return .mute', 'test_ring_action_per_state'),
            ('case .listen: return "Zuhören"', 'case .listen: return "Stumm"', 'test_ring_action_per_state'),
            ('case .stop: return "assistantStop"', 'case .stop: return "assistantRing"', 'test_identifiers_kept'),
            ('        guard !noModel else { return }\n        performRing()', '        talk.toggleMute()', 'test_magic_tap_and_announcement'),
            ('.onChange(of: ringTitle) { _, title in announceRing(title) }', '', 'test_magic_tap_and_announcement'),
            ('0.7 + 0.65 * min(max(level, 0), 1)', '0.72 + 0.28 * min(max(level, 0), 1)', 'test_halo_follows_level'),
            ('lineWidth: Self.strokeWidth(level: level))\n                .frame(width: size * 0.9, height: size * 0.9)',
             'lineWidth: 2)\n                .frame(width: size * 0.9, height: size * 0.9).scaleEffect(Self.haloScale(level: level))',
             'test_reduce_motion_has_no_scaling'),
            ('return talk.isCloud ? "Cloud" : "Lokal"', 'return "Lokal"', 'test_one_status_line_cloud_and_ai_notice_stay'),
            ('if talk.style == .natural { aiNoticeView(embedded: false) }', '', 'test_one_status_line_cloud_and_ai_notice_stay'),
            ('case .listen: return "Zuhören"', 'case .listen: return "Zuhoeren"', 'test_german_texts_use_umlauts'),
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
                    SpeakingSurfaceContracts(method).run(result)
                self.assertFalse(result.errors, result.errors)
                self.assertTrue(result.failures, 'Gegenprobe blieb grün')


if __name__ == '__main__':
    unittest.main()
