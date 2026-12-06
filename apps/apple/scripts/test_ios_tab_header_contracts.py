"""Offline: gleiche Kopfzeile und Suche in allen Reitern des iPhones; Ablage über den Knopf oben statt als Reiter.

Patrick 05.12.2026: Überschriften ganz oben, in der Schriftgröße von „Vorlesen“/„Bibliothek“
(`.toolbarTitleDisplayMode(.inlineLarge)`: großer Titel und Knöpfe in einer Zeile, kein leerer
Streifen) und überall dieselbe Suche wie ursprünglich in „Vorlesen“: `.searchable` in
Standardplatzierung (runde Form, erscheint beim Herunterziehen), nie `.navigationBarDrawer(… .always)`
und kein eigenes Suchfeld im Inhalt. Jede Prüfung hat eine Gegenprobe, die sie im Speicher bricht.

I1 (lva#1136) und I11 (lva#1171, Patrick 05.12.2026, 05:32 MEZ: „Die Ablage soll kein eigener Menüpunkt unten sein
sondern oben über einen Button erreichbar sein“): „Sprechen“ und „Transkripte“ sind der Reiter „Gespräche“; die
Reiterleiste hat keine Ablage mehr. Jede Kopfzeile trägt `AblageButton` links vom Plus, und der Reiter schiebt
`AblageStart` in seinen eigenen Stapel (Zurück führt an die Ausgangsstelle). Die Ablage behält Titel und Suche.

I3 (lva#1138, Patrick 05.12.2026: „Kalender-Symbol oben rechts“; Zielbild §4.1, von Codex entschieden): In „Gespräche“
stehen Kalender und Plus in der Kopfzeile. Für ein drittes Symbol reicht der Platz nicht, deshalb führt dieser Reiter
die Ablage als eigenen Abschnitt „Ablage öffnen“ im Plus-Menü, direkt über den Einstellungen. „Vorlesen“ und
„Bibliothek“ behalten den Ordner-Knopf.
"""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]

APP = "Shared/VoiceApp.swift"
BUTTON = "iPhone/ModelPanel.swift"
CALENDAR = "iPhone/Calendar/CalendarSheet.swift"
ABLAGE_ITEM = "ToolbarItem(placement: .topBarTrailing) { AblageButton(shown: $showAblage) }"
CALENDAR_ITEM = "ToolbarItem(placement: .topBarTrailing) { CalendarButton(suggestions: liveMeeting.calendarSuggestions) { calendarRoute = .list } }"
# Erstes Symbol der Kopfzeile je Reiter, links vom Plus.
FIRST_ITEM = {"Gespräche": CALENDAR_ITEM, "Vorlesen": ABLAGE_ITEM, "Bibliothek": ABLAGE_ITEM}
ABLAGE_MENU = "AblageMenuItem(shown: $showAblage)"
# Reiter mit Zugang zur Ablage: Datei und der Anfang des Plus-Menüs, vor dem das erste Symbol stehen muss.
ABLAGE_ACCESS = {
    "Gespräche": ("iPhone/MeetingLibrary.swift", 'Button("Besprechung aufnehmen"'),
    "Vorlesen": ("iPhone/Library/ReadingPagesViews.swift", "ReadingPageAddItems(pickingPhotos: $pickingPhotos"),
    "Bibliothek": ("iPhone/Library/LibraryViews.swift", "TextIntakeMenuItems(importingFiles: $importing"),
}

# Die Ansicht, die die Kopfzeile des Reiters trägt (bis zur schließenden Klammer in Spalte 0).
TAB_ROOTS = {
    "Gespräche": "struct MeetingLibraryView: View {",
    "Vorlesen": "struct ReadingPagesTab: View {",
    "Bibliothek": "struct LibraryShelf: View {",
}

# Seiten mit der gemeinsamen Kopfzeile: die drei Reiter und die Ablage (Unterseite, über den Knopf oben).
TABS = {
    "Gespräche": ("iPhone/MeetingLibrary.swift",
                  '.navigationTitle("Gespräche").toolbarTitleDisplayMode(.inlineLarge)',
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


def tab_bar_guard(sources):
    """Reiterleiste: Gespräche, Vorlesen, Bibliothek in dieser Reihenfolge; keine Ablage, kein Sprechen, keine Transkripte."""
    app = sources[APP]
    order = [app.find('Label("%s", systemImage:' % name) for name in ("Gespräche", "Vorlesen", "Bibliothek")]
    assert -1 not in order and order == sorted(order), order
    assert app.count(".tabItem {") == 3
    for gone in ('Label("Ablage"', 'Label("Sprechen", systemImage: "waveform") }.tag', 'Label("Transkripte"', "AblageTab()", ".tag(4)"):
        assert gone not in app, gone
    assert "enum PhoneTab: Hashable { case conversations, reading, library }" in app
    assert "struct AblageTab" not in sources["iPhone/Ablage/AblageViews.swift"]


def ablage_access_guard(sources):
    """Ablage aus jedem Reiter: als Knopf links vom Plus, in „Gespräche“ als Abschnitt im Plus-Menü (dort steht der
    Kalender links vom Plus). Die Seite liegt im Stapel des Reiters, ohne eigenen Stapel."""
    button = sources[BUTTON]
    assert "struct AblageButton: View {" in button
    assert '.accessibilityLabel("Ablage")' in button
    assert 'Image(systemName: "folder").frame(minWidth: 44, minHeight: 44)' in button
    entry = button.split("struct AblageMenuItem: View {", 1)[1].split("\n}\n", 1)[0]
    # Eigener Abschnitt: Trennlinie davor, dann der Eintrag; er öffnet dieselbe Seite wie der Knopf.
    assert ('        Divider()\n        Button("Ablage öffnen", systemImage: "folder") { shown = true }\n'
            '            .accessibilityIdentifier("ablageMenuItem")\n') in entry
    calendar = sources[CALENDAR].split("struct CalendarButton: View {", 1)[1].split("\n}\n", 1)[0]
    # Nur das Symbol, mit 44 pt Trefferfläche; der Name „Termine“ gilt für VoiceOver.
    # Wie Ordner und Plus: Bild mit eigenem 44-pt-Rahmen als Etikett. Am Mac gemessen (06.12.2026): Mit Titel und
    # Symbol als Etikett misst der Knopf in der Kopfleiste nur 41 × 36 pt, auch mit eigenem Etikettstil.
    assert re.search(r'\} label: \{\n(?:\s*//[^\n]*\n)*\s*Image\(systemName: "calendar"\)\.frame\(minWidth: 44, minHeight: 44\)'
                     r'\.contentShape\(Rectangle\(\)\)\n\s*\}\n\s*\.accessibilityLabel\("Termine"\)', calendar), calendar
    assert not re.search(r"\bLabel\(", calendar) and "labelStyle" not in calendar and "systemImage" not in calendar
    assert "LabelStyle" not in sources[CALENDAR]
    assert '.accessibilityLabel("Termine")' in calendar
    assert '.accessibilityIdentifier("conversationsCalendar")' in calendar
    for name, (path, plus) in ABLAGE_ACCESS.items():
        source = sources[path]
        item = FIRST_ITEM[name]
        assert source.count(item) == 1, name
        assert plus in source and source.index(item) < source.index(plus), name
        assert source.count(".navigationDestination(isPresented: $showAblage) { AblageStart() }") == 1, name
        if item == CALENDAR_ITEM:
            # Kein Ordner-Knopf neben dem Kalender; die Ablage ist der Abschnitt direkt über den Einstellungen.
            assert "AblageButton(shown:" not in source, name
            assert source.count(ABLAGE_MENU) == 1, name
            assert source.index(plus) < source.index(ABLAGE_MENU), name
            tail = source[source.index(ABLAGE_MENU) + len(ABLAGE_MENU):]
            assert tail.lstrip().startswith("SettingsMenuItem()"), name
            assert source.count(".sheet(item: $calendarRoute, onDismiss: startFromCalendar) { route in CalendarSheetHost(route: route, recording: calendarRecording) }") == 1, name
        else:
            assert "AblageMenuItem" not in source and "CalendarButton" not in source, name
        # Zwei Symbole je Kopfzeile (Mac-Bilder zu lva#1175: mit drei kürzt die Leiste den Titel zu „Gesprä…“):
        # Die Einstellungen stehen immer im Plus-Menü, als letzter Eintrag; kein eigener Knopf in der Leiste.
        assert source.count("SettingsMenuItem()") == 1, name
        assert source.index(plus) < source.index("SettingsMenuItem()"), name
        after = source[source.index("SettingsMenuItem()") + len("SettingsMenuItem()"):]
        assert after.lstrip().startswith("} label: {"), name
        assert "isAccessibilitySize { SettingsMenuItem() }" not in source, name
        assert "SettingsButton()" not in source, name
    assert "struct SettingsMenuItem: View {" in button
    ablage = sources["iPhone/Ablage/AblageViews.swift"]
    start = ablage.split("struct AblageStart: View {", 1)[1].split("// MARK: Baum und Liste", 1)[0]
    # Unterseite: kein eigener Stapel und nichts links in der Leiste (dort steht „Zurück“).
    assert "NavigationStack" not in start
    assert ".topBarLeading" not in start


def two_symbols_guard(sources):
    """Genau zwei Symbole je Reiter-Kopfzeile: erst die Ablage (in „Gespräche“ der Kalender), dann das Plus als Menü;
    links nichts, kein drittes."""
    destination = ".navigationDestination(isPresented: $showAblage) { AblageStart() }"
    for name, (path, plus) in ABLAGE_ACCESS.items():
        item = FIRST_ITEM[name]
        source = sources[path]
        assert ".topBarLeading" not in source, name
        before, after = source.split(item, 1)
        # Das erste Symbol ist der erste Eintrag der Leiste; bis zur Ablage-Seite folgt genau ein weiterer: das Plus-Menü.
        assert before.rstrip().endswith(".toolbar {"), name
        bar = after.split(destination, 1)[0]
        assert bar.count("ToolbarItem(") == 1, name
        assert ".toolbar" not in bar, name
        assert re.match(r"\s*ToolbarItem\(placement: \.topBarTrailing\) \{\s*Menu \{", bar), name
        assert plus in bar, name
        # Die ganze Ansicht des Reiters hat genau diese eine Leiste mit genau diesen zwei Einträgen, auch hinter der
        # Ablage-Seite und an keiner Unteransicht.
        root = source.split(TAB_ROOTS[name], 1)[1]
        root = root[:re.search(r"\n}\n", root).start()]
        assert item in root, name
        assert len(re.findall(r"\.toolbar\s*[({]", root)) == 1, name
        assert root.count("ToolbarItem(") == 2 and "ToolbarItemGroup(" not in root, name


def reading_title_guard(source):
    """„Vorlesen“: Jede der drei Ansichten (Ladeanzeige, Leerzustand, Liste) trägt Titel und Titelmodus selbst; die
    Gruppe darum trägt nur Hintergrund und Leiste."""
    assert source.count('.navigationTitle("Vorlesen")') == 1
    title = source.split("private struct ReadingTabTitle: ViewModifier {", 1)[1]
    assert '            .navigationTitle("Vorlesen")\n            .toolbarTitleDisplayMode(.inlineLarge)\n' in title
    tab = source.split(TAB_ROOTS["Vorlesen"], 1)[1]
    tab = tab[:re.search(r"\n}\n", tab).start()]
    assert tab.count(".modifier(ReadingTabTitle())") == 3
    group = tab.split("            Group {\n", 1)[1].split("            .toolbar {", 1)[0]
    states, tail = group.split("            }\n", 1)
    assert states == (
        "                if !pages.loaded { ProgressView().frame(maxWidth: .infinity, minHeight: 120).modifier(ReadingTabTitle()) }\n"
        "                else if pages.listed.isEmpty { empty.modifier(ReadingTabTitle()) } else { list }\n"), states
    # An der Gruppe selbst hängt bis zur Leiste nur der Hintergrund.
    assert tail == "            .background(VoicePalette.background)\n", tail
    assert '.searchable(text: $query, prompt: "Titel oder Text")\n        .modifier(ReadingTabTitle())' in tab


def all_sources():
    paths = {path for path, _, _ in TABS.values()} | {path for path, _ in ABLAGE_ACCESS.values()} | {APP, BUTTON, CALENDAR}
    return {path: read(path) for path in paths}


class TabHeaderTests(unittest.TestCase):
    def test_tab_bar_has_no_ablage_and_one_conversations_tab(self):
        sources = all_sources()
        tab_bar_guard(sources)
        probes = [
            (APP, 'Label("Gespräche", systemImage: "bubble.left.and.bubble.right")', 'Label("Transkripte", systemImage: "doc.text")'),
            (APP, "            LibraryTab().modifier(LiveMeetingBarHost())", '            AblageStart().tabItem { Label("Ablage", systemImage: "folder") }.tag(PhoneTab.library)\n            LibraryTab().modifier(LiveMeetingBarHost())'),
            (APP, "enum PhoneTab: Hashable { case conversations, reading, library }", "enum PhoneTab: Hashable { case conversations, reading, library, ablage }"),
            ("iPhone/Ablage/AblageViews.swift", "struct AblageStart: View {", "struct AblageTab: View {\n    var body: some View { NavigationStack { AblageStart() } }\n}\n\nstruct AblageStart: View {"),
        ]
        for path, old, new in probes:
            changed = dict(sources)
            changed[path] = sources[path].replace(old, new, 1)
            self.assertNotEqual(changed[path], sources[path], old)
            with self.subTest(counterprobe=(path, old)), self.assertRaises(AssertionError):
                tab_bar_guard(changed)

    def test_plus_menus_share_one_label_with_its_own_frame(self):
        """Mac 05.12.2026 (lva#1198, Bilder tor/1195-bilder 8caa7de4): Mit `Label` als Etikett des Plus-Menüs stand der
        kleine Titel nach dem Scrollen in allen Reitern mittig und der Knopf maß 37×36 pt; mit dem Bild im eigenen
        44-pt-Rahmen (Stand 9d8b0396, 218bf3a9) stand er links. Alle drei Reiter nutzen deshalb dasselbe Etikett."""
        for name, (path, plus) in ABLAGE_ACCESS.items():
            # Das Etikett folgt auf den letzten Eintrag des Menüs (Einstellungen) und endet an der Kennung des Menüs.
            menu = read(path).split(plus, 1)[1].split("SettingsMenuItem()", 1)[1].split(".accessibilityIdentifier(", 1)[0]
            with self.subTest(tab=name):
                self.assertIn('} label: {', menu)
                label = menu.split("} label: {", 1)[1]
                self.assertIn('Image(systemName: "plus").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())', label)
                # Kein Label als Etikett, an keiner Stelle der Zeile; `.accessibilityLabel(` ist kein Label.
                self.assertNotRegex(label, r"(?<![A-Za-z.])Label\(")

    def test_tab_headers_carry_exactly_two_symbols(self):
        """Patrick 05.12.2026 (Gerät): „Die drei Punkte oben rechts in Bibliothek öffnet nichts“. Ein drittes Symbol in der
        Leiste verdrängt iOS neben dem großen Titel in ein „…“. Deshalb: links nichts, rechts Ablage (in „Gespräche“
        der Kalender) und Plus; „Konto und Sync“ steht im Plus-Menü, ein Sync-Fehler im Inhalt."""
        sources = all_sources()
        two_symbols_guard(sources)
        for name, (path, _) in ABLAGE_ACCESS.items():
            item = FIRST_ITEM[name]
            source = sources[path]
            before, after = source.split(item, 1)
            broken = {
                "drittes Symbol rechts": before + item + "\n            ToolbarItem(placement: .topBarTrailing) { Button(\"Mehr\") {} }" + after,
                "Symbol links": before + item + "\n            ToolbarItem(placement: .topBarLeading) { Button(\"Mehr\") {} }" + after,
                "Knopf statt Menü": before + item + after.replace("Menu {", "Button {", 1),
                "erstes Symbol nicht vorn": before + "ToolbarItem(placement: .topBarTrailing) { Button(\"Mehr\") {} }\n            " + item + after,
                "zweite Leiste": before + item + after.replace("} label: {", "} label: {\n }.toolbar { ToolbarItem(placement: .topBarTrailing) { EmptyView() } }\n {", 1),
                "Leiste hinter der Ablage-Seite": source.replace(
                    ".navigationDestination(isPresented: $showAblage) { AblageStart() }",
                    ".navigationDestination(isPresented: $showAblage) { AblageStart() }\n"
                    "            .toolbar { ToolbarItem(placement: .topBarTrailing) { Button(\"Mehr\") {} } }", 1),
                "Leiste mit Klammern": source.replace(
                    ".navigationDestination(isPresented: $showAblage) { AblageStart() }",
                    ".navigationDestination(isPresented: $showAblage) { AblageStart() }\n"
                    "            .toolbar(content: { ToolbarItemGroup(placement: .topBarTrailing) { Button(\"Mehr\") {} } })", 1),
            }
            for what, text in broken.items():
                changed = dict(sources)
                changed[path] = text
                self.assertNotEqual(text, source, what)
                with self.subTest(tab=name, counterprobe=what), self.assertRaises(AssertionError):
                    two_symbols_guard(changed)
        library = sources["iPhone/Library/LibraryViews.swift"]
        menu = library.split("TextIntakeMenuItems(importingFiles: $importing", 1)[1].split("SettingsMenuItem()", 1)[0]
        self.assertIn('Button { showSync = true } label: { Label("Konto und Sync", systemImage: syncIcon) }', menu)
        self.assertIn("if sync.account != nil, sync.error != nil {", library)
        self.assertIn('.accessibilityIdentifier("librarySyncError")', library)

    def test_reading_title_sits_on_each_view_not_on_the_group(self):
        """lva#1198 (Patrick 05.12.2026, Gerät): „die Überschrift von vorlesen ist zentriert und nicht links“. Titel und
        Titelmodus hängen wie in den anderen Reitern an der scrollenden Ansicht, nicht an der Gruppe um die Zustände."""
        source = read("iPhone/Library/ReadingPagesViews.swift")
        reading_title_guard(source)
        loading = "ProgressView().frame(maxWidth: .infinity, minHeight: 120).modifier(ReadingTabTitle())"
        probes = {
            "Leerzustand an die Gruppe": source.replace("empty.modifier(ReadingTabTitle())", "empty", 1)
                .replace("            .background(VoicePalette.background)\n            .toolbar {",
                         "            .modifier(ReadingTabTitle())\n            .background(VoicePalette.background)\n            .toolbar {", 1),
            "Ladeanzeige ohne Titel": source.replace(loading, "ProgressView().frame(maxWidth: .infinity, minHeight: 120)", 1),
            "Leerzustand ohne Titel": source.replace("empty.modifier(ReadingTabTitle())", "empty", 1),
            "Liste ohne Titel": source.replace('prompt: "Titel oder Text")\n        .modifier(ReadingTabTitle())', 'prompt: "Titel oder Text")', 1),
            "Titel zusätzlich an der Gruppe": source.replace("            .background(VoicePalette.background)\n            .toolbar {",
                                                             "            .background(VoicePalette.background)\n            .navigationTitle(\"Vorlesen\")\n            .toolbar {", 1),
            "Titelmodus fehlt": source.replace('            .navigationTitle("Vorlesen")\n            .toolbarTitleDisplayMode(.inlineLarge)\n',
                                               '            .navigationTitle("Vorlesen")\n', 1),
        }
        for what, changed in probes.items():
            self.assertNotEqual(changed, source, what)
            with self.subTest(counterprobe=what), self.assertRaises(AssertionError):
                reading_title_guard(changed)

    def test_every_header_opens_ablage_left_of_plus(self):
        sources = all_sources()
        ablage_access_guard(sources)
        destination = ".navigationDestination(isPresented: $showAblage) { AblageStart() }"
        probes = [(BUTTON, '.accessibilityLabel("Ablage")', ""),
                  (BUTTON, ".frame(minWidth: 44, minHeight: 44)", ".frame(minWidth: 30, minHeight: 30)"),
                  ("iPhone/Ablage/AblageViews.swift", ".toolbar { ToolbarItem(placement: .topBarTrailing) { SettingsButton() } }",
                   ".toolbar { ToolbarItem(placement: .topBarLeading) { SettingsButton() } }"),
                  ("iPhone/Ablage/AblageViews.swift", "        List {\n            if konto.account == nil {", "        NavigationStack { List {\n            if konto.account == nil {")]
        for name, (path, _) in ABLAGE_ACCESS.items():
            item = FIRST_ITEM[name]
            probes += [(path, item, ""), (path, destination, ""),
                       (path, "SettingsMenuItem()", ""),
                       (path, "SettingsMenuItem()", "if typeSize.isAccessibilitySize { SettingsMenuItem() }"),
                       (path, item, item + "\n                ToolbarItem(placement: .topBarTrailing) { SettingsButton() }")]
        # „Gespräche“ (I3): Kalender statt Ordner in der Leiste, die Ablage als Abschnitt direkt über den Einstellungen.
        path, plus = ABLAGE_ACCESS["Gespräche"]
        item = CALENDAR_ITEM
        probes += [(path, CALENDAR_ITEM, ABLAGE_ITEM),
                   (path, "                        " + ABLAGE_MENU + "\n", ""),
                   (path, ABLAGE_MENU + "\n                        SettingsMenuItem()", "SettingsMenuItem()\n                        " + ABLAGE_MENU),
                   (path, "                        " + ABLAGE_MENU + "\n", "                        AblageButton(shown: $showAblage)\n"),
                   (path, ".sheet(item: $calendarRoute, onDismiss: startFromCalendar) { route in CalendarSheetHost(route: route, recording: calendarRecording) }", ""),
                   (BUTTON, '        Divider()\n        Button("Ablage öffnen"', '        Button("Ablage öffnen"'),
                   (BUTTON, '{ shown = true }\n            .accessibilityIdentifier("ablageMenuItem")', '{ }\n            .accessibilityIdentifier("ablageMenuItem")'),
                   (CALENDAR, '.accessibilityLabel("Termine")', ""),
                   (CALENDAR, 'Image(systemName: "calendar").frame(minWidth: 44, minHeight: 44)', 'Image(systemName: "calendar").frame(minWidth: 30, minHeight: 30)'),
                   (CALENDAR, 'Image(systemName: "calendar").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())',
                    'Label("Kalender", systemImage: "calendar")'),
                   (CALENDAR, 'Image(systemName: "calendar").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())',
                    'Image(systemName: "calendar").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle()).labelStyle(.iconOnly)'),
                   ("iPhone/Library/LibraryViews.swift", "SettingsMenuItem()", ABLAGE_MENU + "\n SettingsMenuItem()")]
        # Kalender hinter dem Plus statt davor: den Eintrag hinter das Plus-Menü setzen.
        end = '                    .accessibilityIdentifier("conversationsAdd")\n                }\n'
        moved = sources[path].replace("                " + item + "\n", "", 1).replace(end, end + "                " + item + "\n", 1)
        self.assertNotEqual(moved, sources[path])
        with self.subTest(counterprobe="Knopf hinter dem Plus"), self.assertRaises(AssertionError):
            ablage_access_guard({**sources, path: moved})
        for path, old, new in probes:
            changed = dict(sources)
            changed[path] = sources[path].replace(old, new, 1)
            self.assertNotEqual(changed[path], sources[path], old)
            with self.subTest(counterprobe=(path, old)), self.assertRaises(AssertionError):
                ablage_access_guard(changed)

    def test_capsule_options_stay_reachable_at_large_type(self):
        """Aufgeklappte Sprech-Optionen sind in der Höhe begrenzt und scrollen, statt aus dem Bildschirm zu wachsen."""
        def guard(app):
            capsule = app.split("private var captureCapsule: some View {", 1)[1].split("private var capsuleTitle", 1)[0]
            assert "ViewThatFits(in: .vertical) {\n                    conversationOptions\n                    ScrollView { conversationOptions }" in capsule
            assert ".frame(maxHeight: Self.capsuleOptionsHeight)" in capsule
            assert capsule.count("conversationOptions") == 2
            assert "private static let capsuleOptionsHeight: CGFloat = 260" in app
            # Hauptknopf und Stand stehen außerhalb des begrenzten Bereichs.
            assert capsule.index(".frame(maxHeight: Self.capsuleOptionsHeight)") < capsule.index("capsuleRecordButton")
            # Die Kapselzeile wächst nur bis zur ersten Bedienungshilfen-Größe (Mac-Bilder: „Spra-ch-notiz“ in drei Zeilen).
            cap = ".dynamicTypeSize(...DynamicTypeSize.accessibility1)"
            assert capsule.count(cap) == 1
            # Geltungsbereich: Die Begrenzung hängt an der Kapselzeile (HStack mit Stand und Hauptknopf), nicht am äußeren
            # VStack; sonst wären auch die aufgeklappten Optionen begrenzt. Zwischen Zeilenende und Begrenzung stehen nur Kommentare.
            row_end = "                capsuleRecordButton\n            }\n"
            assert capsule.count(row_end) == 1
            start = capsule.index(row_end) + len(row_end)
            assert start <= capsule.index(cap) < capsule.index("        .padding(.leading, 16)")
            between = capsule[start:capsule.index(cap)]
            assert all(not line.strip() or line.strip().startswith("//") for line in between.splitlines()), between
            assert capsule.index(".frame(maxHeight: Self.capsuleOptionsHeight)") < capsule.index(row_end)
        app = read(APP)
        guard(app)
        for old, new in [(".frame(maxHeight: Self.capsuleOptionsHeight)", ""),
                         ("                    ScrollView { conversationOptions }\n", ""),
                         ("ViewThatFits(in: .vertical) {", "VStack {"),
                         ("            .dynamicTypeSize(...DynamicTypeSize.accessibility1)\n", ""),
                         # Begrenzung am äußeren VStack statt an der Kapselzeile: träfe auch die Optionen.
                         ("            .dynamicTypeSize(...DynamicTypeSize.accessibility1)\n        }\n",
                          "        }\n        .dynamicTypeSize(...DynamicTypeSize.accessibility1)\n")]:
            changed = app.replace(old, new, 1)
            self.assertNotEqual(changed, app, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                guard(changed)

    def test_all_tabs_share_title_style_and_pull_down_search(self):
        sources = {path: read(path) for path, _, _ in TABS.values()}
        header_guard(sources)
        probes = [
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
