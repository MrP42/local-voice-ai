"""Hervorgehobene Knöpfe in den drei Reitern tragen eigene Farben (Folgepunkt aus lva#1201, Kommentar an lva#1194).

Die App setzt an der Wurzel `.tint(VoicePalette.accent)` und `.foregroundStyle(VoicePalette.text)`. Ein Knopf mit
`.borderedProminent` ohne eigene Farben zeigt darunter dunkle Schrift auf dunkler Fläche (hell) bzw. helle Schrift auf
Gelb (dunkel); so war „Buch hinzufügen“ im Leerzustand der Bibliothek unlesbar. Blätter erben diese Umgebung nicht und
sind hier nicht gemeint.
"""
import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
TABS = ("iPhone/MeetingLibrary.swift", "iPhone/Library/ReadingPagesViews.swift", "iPhone/Library/LibraryViews.swift")
STYLE = ".buttonStyle(.borderedProminent)"


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def bare(text):
    """Stellen, an denen dem Stil nicht in derselben Anweisung Fläche und Schriftfarbe folgen."""
    found = []
    lines = text.split("\n")
    for number, line in enumerate(lines):
        if STYLE not in line:
            continue
        statement = line.split(STYLE, 1)[1]
        for following in lines[number + 1:number + 4]:
            if not following.strip().startswith("."):
                break
            statement += following
        if ".tint(VoicePalette." not in statement or ".foregroundStyle(VoicePalette." not in statement:
            found.append(number + 1)
    return found


class ProminentButtonContracts(unittest.TestCase):
    def test_app_sets_tint_and_text_colour_at_the_root(self):
        app = read("Shared/VoiceApp.swift")
        self.assertIn(".tint(VoicePalette.accent)\n                .foregroundStyle(VoicePalette.text)", app)

    def test_prominent_buttons_in_the_tabs_carry_their_own_colours(self):
        seen = 0
        for path in TABS:
            text = read(path)
            seen += text.count(STYLE)
            with self.subTest(path=path):
                self.assertEqual(bare(text), [], path)
        self.assertGreaterEqual(seen, 3, "Die Prüfung muss die bekannten Knöpfe erreichen")

    def test_empty_library_button_is_readable(self):
        library = read("iPhone/Library/LibraryViews.swift")
        button = library.split('Button("Buch hinzufügen") { importing = true }', 1)[1].split('Button("Text einfügen")', 1)[0]
        self.assertIn(".buttonStyle(.borderedProminent).tint(VoicePalette.brand).foregroundStyle(VoicePalette.ink)", button)

    def test_counterprobes_are_rejected(self):
        library = read("iPhone/Library/LibraryViews.swift")
        colours = ".buttonStyle(.borderedProminent).tint(VoicePalette.brand).foregroundStyle(VoicePalette.ink)"
        self.assertEqual(library.count(colours), 1)
        self.assertNotEqual(bare(library.replace(colours, STYLE)), [])
        self.assertNotEqual(bare(library.replace(colours, STYLE + ".tint(VoicePalette.brand)")), [])
        pages = read("iPhone/Library/ReadingPagesViews.swift")
        self.assertEqual(pages.count(STYLE + "\n                .tint(VoicePalette.brand)"), 1)
        self.assertNotEqual(bare(pages.replace(STYLE + "\n                .tint(VoicePalette.brand)", STYLE, 1)), [])


if __name__ == "__main__":
    unittest.main()
