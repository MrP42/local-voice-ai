"""Offline: gleiche Kopfzeile und Suche in allen Reitern des iPhones.

Patrick 05.12.2026: Überschriften ganz oben, in der Schriftgröße von „Vorlesen“/„Bibliothek“
(`.toolbarTitleDisplayMode(.inlineLarge)`: großer Titel und Knöpfe in einer Zeile, kein leerer
Streifen) und überall dieselbe Suche wie ursprünglich in „Vorlesen“: `.searchable` in
Standardplatzierung (runde Form, erscheint beim Herunterziehen), nie `.navigationBarDrawer(… .always)`
und kein eigenes Suchfeld im Inhalt. Jede Prüfung hat eine Gegenprobe, die sie im Speicher bricht.
"""
import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]

TABS = {
    "Sprechen": ("Shared/VoiceApp.swift",
                 '.navigationTitle("Sprechen")\n                .toolbarTitleDisplayMode(.inlineLarge)', None),
    "Transkripte": ("iPhone/MeetingLibrary.swift",
                    '.navigationTitle("Transkripte").toolbarTitleDisplayMode(.inlineLarge)',
                    '.searchable(text: $query, prompt: "Titel, Person oder Inhalt")'),
    "Vorlesen": ("iPhone/Library/ReadingPagesViews.swift",
                 '.navigationTitle("Vorlesen")\n            .toolbarTitleDisplayMode(.inlineLarge)',
                 '.searchable(text: $query, prompt: "Titel oder Text")'),
    "Bibliothek": ("iPhone/Library/LibraryViews.swift",
                   '.navigationTitle("Bibliothek")\n'
                   '        // Kopfzeile und Suche wie in allen Reitern (Patrick 05.12.2026): großer Titel oben in der Leiste,\n'
                   '        // Suche in Standardplatzierung (rund, erscheint beim Herunterziehen) statt eines eigenen Suchfelds im Inhalt.\n'
                   '        .toolbarTitleDisplayMode(.inlineLarge)',
                   '.searchable(text: $query, prompt: "Titel oder Autor suchen")'),
    "Ablage": ("iPhone/Ablage/AblageViews.swift",
               '.navigationTitle("Ablage")\n'
               '        // Kopfzeile und Suche wie in allen Reitern: großer Titel oben in der Leiste, Suche beim Herunterziehen.\n'
               '        .toolbarTitleDisplayMode(.inlineLarge)',
               '.searchable(text: $frage, prompt: "Dateien und Inhalte suchen")'),
}


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def header_guard(sources):
    for name, (path, title, search) in TABS.items():
        source = sources[path]
        assert title in source, name
        if search is None:
            continue
        assert search in source, name
        assert "navigationBarDrawer" not in source, name
    library = sources["iPhone/Library/LibraryViews.swift"]
    assert 'TextField("Titel oder Autor suchen"' not in library
    ablage = sources["iPhone/Ablage/AblageViews.swift"]
    assert '.navigationTitle("Ablage")\n        .navigationBarTitleDisplayMode(.large)' not in ablage
    speaking = sources["Shared/VoiceApp.swift"]
    assert '.navigationTitle("Local Voice")\n                .navigationBarTitleDisplayMode(.inline)' not in speaking


class TabHeaderTests(unittest.TestCase):
    def test_all_tabs_share_title_style_and_pull_down_search(self):
        sources = {path: read(path) for path, _, _ in TABS.values()}
        header_guard(sources)
        probes = [
            ("Shared/VoiceApp.swift", ".toolbarTitleDisplayMode(.inlineLarge)", ".navigationBarTitleDisplayMode(.inline)"),
            ("iPhone/MeetingLibrary.swift", '.searchable(text: $query, prompt: "Titel, Person oder Inhalt")',
             '.searchable(text: $query, placement: .navigationBarDrawer(displayMode: .automatic), prompt: "Titel, Person oder Inhalt")'),
            ("iPhone/MeetingLibrary.swift", ".toolbarTitleDisplayMode(.inlineLarge)", ".navigationBarTitleDisplayMode(.inline)"),
            ("iPhone/Library/ReadingPagesViews.swift", '.searchable(text: $query, prompt: "Titel oder Text")',
             '.searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Titel oder Text")'),
            ("iPhone/Library/LibraryViews.swift", '        .searchable(text: $query, prompt: "Titel oder Autor suchen")\n', ""),
            ("iPhone/Library/LibraryViews.swift", "            VStack(alignment: .leading, spacing: 16) {\n                ScrollView(.horizontal",
             '            VStack(alignment: .leading, spacing: 16) {\n                TextField("Titel oder Autor suchen", text: $query)\n                ScrollView(.horizontal'),
            ("iPhone/Library/LibraryViews.swift", "        .toolbarTitleDisplayMode(.inlineLarge)\n        .searchable", "        .searchable"),
            ("iPhone/Ablage/AblageViews.swift", '.searchable(text: $frage, prompt: "Dateien und Inhalte suchen")',
             '.searchable(text: $frage, placement: .navigationBarDrawer(displayMode: .always), prompt: "Dateien und Inhalte suchen")'),
            ("iPhone/Ablage/AblageViews.swift", ".toolbarTitleDisplayMode(.inlineLarge)", ".navigationBarTitleDisplayMode(.large)"),
        ]
        for path, old, new in probes:
            changed = dict(sources)
            changed[path] = sources[path].replace(old, new, 1)
            self.assertNotEqual(changed[path], sources[path], old)
            with self.subTest(counterprobe=(path, old)), self.assertRaises(AssertionError):
                header_guard(changed)


if __name__ == "__main__":
    unittest.main()
