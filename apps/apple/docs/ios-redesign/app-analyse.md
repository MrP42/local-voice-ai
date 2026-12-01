# Local Voice (iPhone) – Analyse Informationsarchitektur und UX-Konsistenz

Stand: 01.12.2026, Code `apps/apple` (main). Nur gelesen, nichts geändert. Zeilenangaben beziehen sich auf den gelesenen Stand.
Kürzel: VA = `Shared/VoiceApp.swift`, ML = `iPhone/MeetingLibrary.swift`, LV = `iPhone/Library/LibraryViews.swift`,
RP = `iPhone/Library/ReadingPagesViews.swift`, TI = `iPhone/Library/TextIntakeViews.swift`, AV = `iPhone/Ablage/AblageViews.swift`,
MP = `iPhone/ModelPanel.swift`, LM = `iPhone/LiveMeeting/LiveMeetingViews.swift`.

## 1. Ist-Struktur

| Reiter (Reihenfolge) | Inhalt | Navigationstitel | Symbolleiste |
|---|---|---|---|
| Sprechen (VA:191) | Aufnahmekarte (30-s-Sprachnotiz oder Gesprächsmodus als Vollbild), aufklappbare Gesprächs-Einstellungen, „Zuletzt gespeichert“, Verlauf als Unterseite | „Local Voice“, inline (VA:175) | links Verlauf, rechts Einstellungen |
| Transkripte (VA:192, Tag 2) | Besprechungen aufnehmen/importieren, Liste, Filter, Suche | „Transkripte“, inline (ML:867) | rechts Einstellungen |
| Vorlesen (VA:193, Tag 1) | „Seiten“: eingefügte, gescannte, fotografierte Texte | „Vorlesen“, groß (RP:35) | rechts Plus-Menü, **keine Einstellungen** |
| Bibliothek (VA:194) | Bücher und Hörbücher, Regal, Weiterhören, Player | „Bibliothek“, groß (LV:340) | links Sync-Wolke, rechts Plus-Menü und Einstellungen |
| Ablage (VA:195) | Dateibaum vom PC, Suche, Papierkorb | „Ablage“, groß (AV:165) | links Sync-Wolke, rechts Einstellungen |

Querliegend: Einstellungen als Blatt (`ModelPanel`, MP:25) über jeden Reiter; Player als Vollbild (VA:199); Gespräch als Vollbild (VA:202);
Buch-Gespräch („Fragen“) als Blatt im Player; Konto & Sync als Blatt (`LibrarySyncSheet`).

## 2. Reiterstruktur: Bewertung

Die fünf Reiter folgen eher den **Datenarten** (Notiz, Besprechung, Seite, Buch, Datei) als den **Aufgaben** („Sprechen“, „Zuhören“, „Nachschlagen“).

**Überschneidungen**
1. **Vorlesen und Bibliothek sind dasselbe Handwerk.** Beide erzeugen Text-zu-Sprache, teilen Player, Mini-Player, Stimme, Sprachfluss, Hinzufügen-Menü (Fotos, Scan, Einfügen) und Sync. Ein Text kann zwischen beiden wandern („In Vorlese-Seite umwandeln“, LV:714). Nutzer müssen raten, wo ein Text landet. Beleg: Fußnote der Texteingabe sagt, „Vorlesen“ lege den Text **in der Bibliothek** ab (TI:683), der Dialog dagegen „als Seite im Reiter Vorlesen“ (TI:255, routesToReadingPages = true). Das Teilen-Menü springt zur Bibliothek (VA:225), das Prüfblatt danach zu Vorlesen (VA:201).
2. **Sprechen, Transkripte und Live-Besprechung** sind drei Eingänge für Gesprochenes: Sprachnotiz (Sprechen), Besprechung aufnehmen/importieren (Transkripte), Gespräch mit Assistent (Vollbild aus Sprechen). „Aufnahme“ heißt in allen dreien etwas anderes. Die Liste der Sprachnotizen („Verlauf“) liegt zwei Ebenen tief in „Sprechen“, die der Besprechungen als eigener Reiter. Gleichartige Inhalte (aufgenommene, transkribierte Sprache), verschiedene Orte und Bedienung.
3. **Ablage** ist eine reine Leseansicht des PC-Dateibaums. Sie ist die Wissensquelle des Assistenten, aber im Gespräch und in den Reitern nicht verbunden. Sie ist ohne Konto leer („Nicht verbunden“, AV:286) und belegt trotzdem einen Reiter.
4. **Einstellungen sind überladen und verstreut.** `ModelPanel` mischt Stimme, Konto, Mikrofon, Buch-Gespräch, Protokoll-Modell, lokale Sprachmodelle, Spracherkennung, Modellimport (MP:28-72). Dieselben Dinge stehen zusätzlich in „Sprechen“ (Gespräch-Aufklapper mit Stimme und Mikrofon, VA:363-366) und im Player (Stimme, LV:1362). „Konto & Sync“ ist dreifach erreichbar: Wolke links (LV:352, AV:170) und Einstellungen (MP:32).

**Wo liegen was**
- Einstellungen: Zahnrad-ähnliches Symbol „slider.horizontal.3“ (MP:13), außer in Vorlesen in jedem Reiter oben rechts.
- Modelle: nur in Einstellungen (Download, Import, Auswahl), Auswahl je Zweck zusätzlich in `ModelPickerView` und Gespräch-Kopf.
- Verlauf: nur „Sprechen“ über Uhr-Symbol links (VA:179) und „Alle anzeigen“ (VA:164): doppelt, aber versteckt.

## 3. Vorschlag Reiterstruktur

Vier Reiter, aufgabenorientiert; Einstellungen und Konto bleiben Blatt.

| Neu | Enthält | Begründung |
|---|---|---|
| **Sprechen** | Hauptknopf (Notiz **oder** Gespräch, eine Handlung), „Aufnahmen“-Liste (Sprachnotizen) direkt darunter statt „Verlauf“-Unterseite, Besprechung aufnehmen als zweite Aktion | Alles, wofür man das Mikrofon benutzt, an einem Ort. Heute 3 Orte. Live-Besprechung ist ein Aufnahmemodus, keine eigene Welt. |
| **Zuhören** (heute Vorlesen + Bibliothek) | Segmentfilter oben: Alles, Bücher, Hörbücher, Seiten; ein gemeinsames Regal/Liste; ein „+“-Menü; ein Player; ein „Weiter“-Streifen | Gleiche Aufgabe („Text hörbar machen“), gleiche Bausteine, gleiche Menüs. Beendet die Frage „Seite oder Buch?“. Seiten werden eine Art von Eintrag („Text“) mit Etikett. |
| **Transkripte** (Besprechungen) | wie heute, aber Aufnehmen/Importieren in die Symbolleiste („+“-Menü) statt zwei gelbe Knöpfe in der Liste | Archiv-Charakter wie Bibliothek; Aktionen oben wie überall. Alternative: unter Sprechen als Abschnitt, wenn Reiterzahl 4 bleiben soll. |
| **Ablage** | wie heute; Sync-Zustand als Statuszeile statt Wolke | Eigenständige Wissensquelle, bleibt. |

Variante mit 4 Reitern: Sprechen (inkl. Besprechungen als Segment „Notizen | Besprechungen“), Zuhören, Ablage, plus Suchreiter. Empfehlung: **Variante A (4 Reiter: Sprechen, Zuhören, Transkripte, Ablage)**, weil sie den Eingriff in Sprechen klein hält und Transkripte als gewohntes Archiv erhält.

Weitere Regeln: (a) Einstellungen rechts oben, **immer** gleiches Symbol (Zahnrad), in jedem Reiter. (b) Sync/Konto nur als Statuszeile oder in den Einstellungen, nicht als Wolke links. (c) Mini-Player auf **allen** Reitern, solange Wiedergabe läuft. (d) Plus-Menü immer rechts außen, Einstellungen links davon oder im Reiterkopf; eine Sorte Plus-Symbol.

## 4. Befunde (priorisiert)

### Hoch

H1. **Doppelte Wahrheit „wo landet mein Text“** – VA:201 und VA:225 (Wechsel zu verschiedenen Reitern), TI:683 vs. TI:255 (Fußnote veraltet), TI:634 Titel „Text vorlesen“ aber Knopf „Als Seite speichern“ (TI:651). Vorlesen und Bibliothek zusammenführen oder mindestens Texte vereinheitlichen.

H2. **Mini-Player fehlt in drei Reitern.** `LibraryMiniPlayer` nur in Bibliothek (LV:114) und Vorlesen (RP:53). In Sprechen, Transkripte, Ablage läuft die Wiedergabe unsichtbar weiter; kein Stopp ohne Reiterwechsel. Der Vollbild-Player hängt dagegen global (VA:199). Besser: ein `safeAreaInset` am `TabView`.

H3. **Einstellungen in „Vorlesen“ nicht erreichbar.** `SettingsButton` fehlt in der Symbolleiste (RP:36-47), in allen anderen Reitern vorhanden (VA:186, ML:890, LV:351, AV:175). Ausgerechnet in dem Reiter, in dem Stimme/Sprachfluss relevant sind.

H4. **Einstellungsblatt zu lang und uneinheitlich.** MP:26-72: zwölf Abschnitte ohne Gruppierung, Technik (Whisper-Modelle, Dateiimport) vor Alltag. Stimme und Mikrofon doppelt (VA:363-366). Gruppen vorschlagen: Stimme, Aufnahme und Gespräch, Konto & Sync, Modelle (Unterseite), Info.

H5. **Gleiches Ding, verschiedene Namen** (siehe Glossar): Aufnahme/Sprachnotiz/Besprechung/Transkript/Protokoll/Seite/Gespräch/Assistent. Besonders „AUFNAHMEN“ in einer Seite = Fotos (RP:293), „Aufnahme“-Titel zeigt ein Foto mit erkanntem Text (RP:603) – kollidiert mit Audio-Aufnahme.

H6. **Fehlerrot uneinheitlich.** `VoicePalette.danger` (kontrastgeprüft) existiert, aber `.red`/`Color.red` an Stellen: LV:334, LV:1595, LV:1626, AssistantProfileEditorView:444/536/548, NoteDeletion (VA:~758 `.red`), Aufnahmeknopf `Color.red` (VA:659), Live-Header (LM:126, 156). Warn-Orange ohne Palettenwert in 10+ Dateien (LM:86/133/260, ModelPickerView:110/174, ModelConsentSheet:32, LiveLanguageSheet:17/224, LV:1333, PairingFlow:311). Kontrast von `.orange` auf Weiß unter 3:1.

H7. **Abschnittsüberschriften ohne Header-Trait.** Eigene GROSSBUCHSTABEN-Texte (VA:162, LV:283/303/679, RP:293/362/595, BookDetailSections:346) statt `Section`/`.accessibilityAddTraits(.isHeader)`; im Projekt nur 3 Treffer für `isHeader`. VoiceOver-Rotor „Überschriften“ funktioniert kaum. Zudem zwei Stile: `.medium` + tracking 0.8 (VA, RP) und `.semibold` + tracking 0.6 (LV, BookDetail).

### Mittel

M1. **Navigationstitel-Stil gemischt:** Sprechen und Transkripte `.inline` (VA:176, ML:867), Vorlesen/Bibliothek automatisch groß (RP:35, LV:340), Ablage `.large` (AV:166). Sprechen heißt „Local Voice“ statt „Sprechen“ (VA:175), weicht vom Reiternamen ab.

M2. **Symbolleisten-Positionen:** Plus-Menü: Bibliothek rechts vor Einstellungen (LV:342), Vorlesen rechts allein (RP:37), Transkripte hat gar kein Plus (zwei Knöpfe in Liste, ML:801-813), Ablage keins (Quelle ist der PC), Sprechen keins. Sync-Wolke links nur in Bibliothek und Ablage (LV:352, AV:170); Sprechen belegt links mit Verlauf (VA:179).

M3. **Primäraktionen unterschiedlich gebaut:** Sprechen: großer gelber Knopf in Karte (VA:289, `VoicePrimaryButtonStyle`); Transkripte: zwei gelbe Knöpfe in einer Listenzeile (ML:801-813); Vorlesen/Bibliothek leer: `.borderedProminent` mit `VoicePalette.accent` (RP:106, LV:322), ohne gelben Träger. Die Regel „Gelb nur als Aktion auf Tinte“ (VA:8) wird nicht überall gleich umgesetzt.

M4. **Leerzustände uneinheitlich:** `ContentUnavailableView` in Vorlesen, Bibliothek, Ablage, Verlauf (VA:333); aber Transkripte nutzt nur grauen `Text` in einer Listenzeile (ML:836), Watch-Variante `Text` (VA:138). Handlungsangebote (Knöpfe) im Leerzustand nur in Vorlesen/Bibliothek/Ablage-Verbinden.

M5. **Kartenstil:** `voiceCard()` (VA:~590) mit Radius 8 und Hairline wird nur in Sprechen/Detailseiten genutzt; Listen nutzen `insetGrouped` (ML, RP), Regal Radius 12 (LV:~270, Suchfeld `RoundedRectangle(cornerRadius: 12)` LV:261), Texteingabe Radius 8 (TI:597). Im Code kommen Radien 4, 6, 7, 8, 10, 12, 14, 16, 22 vor. Es gibt keinen Radius-Token.

M6. **Suche:** drei Techniken: `.searchable` (RP:~110, ML:865, AV:171), eigenes Textfeld im Regal (LV:259-262), eigenes Feld im Verlauf (VA:~228-240) mit „Fertig“-Knopf. Platzhalter wechseln („Titel oder Text“, „Titel, Person oder Inhalt“, „Titel oder Autor suchen“, „Aufnahmen und Antworten suchen“, „Dateien und Inhalte suchen“).

M7. **Lade-/Fortschrittstexte:** „Importiere …“ (LV:333), „Original sichern“ ohne Auslassungspunkte (ML:814), „Text wird erkannt …“ (TI:569), „Ablage wird abgeglichen …“; Auslassungspunkte mit Leerzeichen sonst gleich, aber Verb-Form variiert (Gegenwart/Infinitiv/Passiv).

M8. **Fehlermeldungen:** inline als Text mit Farbe (LV:334 `.red`, TI:629 `danger`), als Alert (VA NoteDeletion), als Zeile mit Aktionsknöpfen (ML:816-824), als Banner (`VoiceNoticeBar` nur in Bibliothek/Player: LV:110, 997, 1363). Kein einheitlicher Baustein „Meldung mit Aktion“.

M9. **Abschluss-Knöpfe in Blättern:** „Fertig“ (Bestätigung, MP:80, LV:1246), „Schließen“ (RP:606), „Abbrechen/Verwerfen“, „Sichern“, „Als Seite speichern“; Gespräch hat nur „xmark“ mit Label „Schließen“ und Hinweis „Beendet das Gespräch“ (AssistantConversationView:409). Sinnvoll vereinheitlichen: Blatt nur lesend = „Fertig“; Bearbeiten = „Abbrechen“ + „Sichern“.

M10. **Sync-Symbol als Zustand statt Bezeichnung:** nur Wolkensymbol, Zustand im Label (LV:355, AV:173). Sehende erfahren Fehler nur durch ein anderes Symbol, ohne Text/Farbe.

M11. **Doppelte Farbkonstanten:** `Color(red: 0, green: 0.4, blue: 0.8)` zweimal (BookTalkSheet:9, AssistantConversationView:9), Swipe-Blau `Color(red: 0, green: 0.36, blue: 0.75)` (ML:850), `Color.yellow` für Favoritenstern auf Cover (LV:575). Gehören als Tokens in `VoicePalette` (z. B. `actionBlue`, `onMedia`).

M12. **Gespräch-Aufklapper in Sprechen** (VA:343-362): vier Einstellungen plus Hinweistexte in Fließtext `.caption2` (VA:370-385) – lange, schwer lesbare Datenschutzhinweise im Hauptreiter; gehören in Einstellungen/Hilfe.

### Niedrig

N1. Festes `.font(.system(size:))` an 7 Stellen: VA:676 (Mediaknopf 19 pt), LV:553/575 (Cover-Knöpfe 13 pt), LV:1111 (18 pt), BookTalkSheet:326, AssistantConversationView:1321, PairingFlow:267 (SAS, bewusst). Skalieren nicht mit Dynamic Type; sie liegen in 44-pt-Rahmen, daher unkritisch, sollten aber `@ScaledMetric` nutzen.

N2. Feste Rahmen unter 44 pt: `ShelfPlayControl`/`FavoriteStar` visuell 26 pt, Trefferfläche 44 pt (LV:556, 576) – in Ordnung. `BookDetailSections:110` 32×32 Symbol (nicht interaktiv). `LM:156` 44 pt Kreis. Übrige Treffer ≥ 44 pt; im Projekt vorbildlich (`minHeight: 44` an ~60 Stellen).

N3. Accessibility-Labels: Knöpfe mit Symbol haben fast durchweg Label (Verlauf, Optionen, Schließen, Plus). Auffällig: Verlaufs-Eintrag (`VoiceEntryRow`) kombiniert Kinder, Statussymbol `clock/checkmark` ohne eigenen Text (VA:~475); `ProgressView` in Karte nur teils mit Label; Sync-Wolke ok.

N4. Hinweise `.font(.caption2)` (VA:370-385, VA:~499) unterschreiten das Lesemaß bei Standardgröße (11 pt); bei längeren Texten `.caption`/`.footnote`.

N5. Debug-Argumente beeinflussen Starttab (VA:84-88); Tag-Nummern (0, 2, 1, 3, 4) stimmen nicht mit Reiterreihenfolge überein (VA:191-195) – Verwechslungsgefahr bei Umbau; Reiter als `enum` führen.

N6. Verlauf-Löschen: Wisch-Löschen, Toolbar-Löschen und Dialog je anders benannt: „Löschen“, „Sprachnotiz löschen“, „Endgültig löschen“ (VA NoteDeletion); Besprechungen „Löschen“ + Dialog „… löschen?“ (ML:~870); Seiten „Löschen“ / „Behalten“ (RP:~65); Bücher „Vom iPhone entfernen“/„Auf allen Geräten löschen“. Texte und Geste vereinheitlichen (immer Bestätigung mit Folgen-Satz, Abbruchknopf gleich „Abbrechen“ statt „Behalten“).

## 5. Begriffs-Glossar (Ist → Vorschlag)

| Ist (Fundstelle) | Problem | Vorschlag |
|---|---|---|
| „Sprachnotiz“ / „Aufnahme“ / „Notiz“ (VA 120, 285, 700) | drei Wörter für die 30-s-Aufnahme in Sprechen | **Sprachnotiz** (Plural „Sprachnotizen“); „Aufnahme“ nur für den Vorgang |
| „Verlauf“ (VA:179, 273) | meint gespeicherte Sprachnotizen und Antworten, daneben „Verlauf“ im Gespräch | **Sprachnotizen** (Liste); „Verlauf“ nur für Gespräch |
| „Aufnahmen“ im Seitendetail (RP:293), Titel „Aufnahme“ (RP:603) | meint Fotos/Scans | **Fotos** bzw. **Scans**; Titel „Foto“ |
| „Besprechung“ (ML), „Protokoll“, „Transkript“, Reiter „Transkripte“ | Reiter heißt Transkripte, Inhalt Besprechungen | Reiter **Besprechungen**; innen „Transkript“ und „Protokoll“ als Registerkarten |
| „Seite“ / „Vorlese-Seite“ / „Text“ / „Text zum Vorlesen“ | vier Namen | **Text** (Eintrag in „Zuhören“); „Seite“ nur für Buchseiten |
| „Vorlesen“ (Reiter, Knopf, Wischaktion) | Reiter, Verb und Seitenart in einem | Reiter **Zuhören**; Aktion „Vorlesen“ bleibt ein Verb |
| „Bibliothek“ (Reiter) und „Regal“ | zwei Begriffe für dieselbe Ansicht | **Bibliothek** (Teil von „Zuhören“) |
| „Gespräch“ (Sprechen), „Assistent“ (Karte: „Dein Assistent“), „Buch-Gespräch“/„Fragen“ (Player), „Assistenten“ (Profile, AssistantProfilesView:48) | Gespräch, Assistent, Profil, Fragen | **Gespräch** (die Sitzung), **Assistent** (die Rolle/Profil), „Frage zum Buch“ im Player bleibt als Einstieg; Profile = „Assistentenprofil“ |
| „Konto & Sync“, „Konto und Sync“, Wolke | Schreibweise, zwei Zugänge | **Konto & Sync** (ein Zugang: Einstellungen) |
| „Einstellungen“ (Label), Symbol Regler | Symbol sagt „Filter“ | Zahnrad `gearshape` |
| „Sprachmodell“ (Whisper), „Lokale Sprachmodelle“ (LLMs), „Modell“ | zwei Bedeutungen | **Spracherkennung** (Whisper) und **Sprachmodell (KI)** |
| „Stimme & Hörprobe“ (VA:364, MP:29) vs. „Stimme“ (Titel SpeechVoicePicker:95) | Etikett ≠ Zieltitel | Beides **Stimme**; Hörprobe als Knopf in der Seite |
| „Verwerfen“ / „Löschen“ / „Entfernen“ / „Behalten“ | je Ort anders | **Löschen** (endgültig), **Entfernen** (nur dieses Gerät), Gegenstück „Abbrechen“ |
| „Ablage“ | nur im Reiter, sonst „PC“, „Dateien“ | **Ablage** beibehalten, Untertitel „Dateien vom PC“ |

## 6. Gemeinsame Bausteine (Vorschlag für Redesign Sprechen und Vorlesen/Zuhören)

Heute vorhanden und weiterzuverwenden: `VoicePalette`, `voiceCard()`, `VoicePrimaryButtonStyle`, `VoiceMediaButtonStyle`, `VoiceToggleRow`, `VoiceBrandMark`, `VoiceMarkdown`, `ProcessingDisclosure`, `LibraryMiniPlayer`, `ContentUnavailableView`, `SettingsButton`, `MiniPlayerClearance`.

Neu zu schaffen oder zu vereinheitlichen:

1. **`VoiceScreen`-Rahmen**: Navigationstitel (immer `.large` auf Hauptseiten, `.inline` in Details), Hintergrund `VoicePalette.background`, feste Symbolleiste (Einstellungen rechts, Plus-Menü links davon), Mini-Player-Einschub, Hinweisleiste (`VoiceNoticeBar`). Ersetzt die fünf individuell aufgebauten Wurzeln.
2. **Globaler Mini-Player am `TabView`** statt je Reiter (löst H2). Sprechen und Zuhören teilen so Wiedergabe-Zustand.
3. **`VoiceAddMenu`**: ein Plus-Menü mit den Quellen Datei, Fotos, Scannen, Einfügen, (Aufnehmen); in Zuhören, Transkripte und Sprechen identisch benannt. Basis: `TextIntakeMenuItems`/`ReadingPageAddItems`.
4. **`VoiceSectionHeader`**: eine Überschriftenzeile (Stil festlegen, `.isHeader`, Dynamic Type), ersetzt acht handgebaute GROSSBUCHSTABEN-Texte.
5. **`VoiceEmptyState`**: `ContentUnavailableView` mit festem Muster (Symbol, Titel, Erklärung, 1 Hauptaktion, 1 Nebenaktion); auch für Transkripte und Sprachnotizen.
6. **`VoiceBanner`** (Info, Warnung, Fehler) mit Palettenfarben `danger`/`warning`(neu)/`success`, Text immer sichtbar, optionaler Aktionsknopf. Ersetzt `Text(error)`-Zeilen und `VoiceNoticeBar`-Insellösung.
7. **Palette-Tokens ergänzen**: `warning` (orange mit ≥ 4,5:1), `actionBlue`, `onMedia`, `recording` (statt `Color.red`), `cardRadius`/`controlRadius` (Radiusstufen 8/12/16), Abstände (8/12/16/24).
8. **`VoiceRecordControl`**: der Hauptknopf (heute `recordButton` in `VoiceHome`, VA:~430) als eigener Baustein mit Zuständen bereit/aufnehmend/Gespräch; wiederverwendbar für „Besprechung aufnehmen“ und in Zuhören für „Frage stellen“.
9. **`VoiceListRow`**: Standardzeile (Titel, Zusatzzeile, Status, Fortschritt, optional Cover/Symbol, Kontextmenü, Wischaktionen Löschen/Teilen) für Sprachnotizen, Besprechungen, Texte, Bücher in Listenform. `VoiceEntryRow`, `MeetingRow`, `ReadingPageRow` haben ähnliche Struktur.
10. **`VoiceSearchField`**: genau eine Suchtechnik (`.searchable`), einheitliche Platzhalterregel „… durchsuchen“.
11. **`VoiceDestructiveFlow`**: Bestätigungsdialog (Titel, Folgensatz, „Löschen“/„Abbrechen“) als Modifier; ersetzt `NoteDeletion`, Löschdialoge in ML/RP/LV.
12. **`VoiceVoiceControl`** (Stimme, Tempo/Sprachfluss, Hörprobe) als ein Abschnitt, genutzt in Einstellungen, Sprechen und Player (heute dreifach).
13. **Tab-Router** (`enum AppTab`, `openTab(_:)`) für „Öffnen in“, Teilen, neue Seite (VA:201/210/225) statt Zahlen-Tags.
14. **Statuszeile „Konto & Sync“** als kleiner Baustein (Text + Symbol) in Einstellungen und Ablage statt Wolkenknopf.
15. **Barrierefreiheit als Pflichtmodifier**: `voiceTouchTarget()` (44 pt), `scaledSymbol(size:)` mit `@ScaledMetric`, `accessibilityShowsLargeContentViewer` für feste Symbole.

## 7. Barrierefreiheit: Zusammenfassung

Stand ist insgesamt gut: Ziele ≥ 44 pt fast überall explizit, Dynamic-Type-Weichen (`isAccessibilitySize`, `AnyLayout`, `ViewThatFits`), `accessibilityLabel` an Symbolknöpfen, `VoicePalette` mit geprüften Kontrasten.
Lücken: H6 (Farben ohne Kontrastnachweis), H7 (Überschriften), N1 (feste Schriftgrößen), N3/N4 (kleine Hinweise, Statussymbole ohne Text), M10 (Zustand nur über Symbol), `.dynamicTypeSize(...xxxLarge)` kappt Überschrift in RP:295 (bewusst, aber begrenzt Skalierung).
Nicht geprüft: Laufzeitverhalten (VoiceOver, Kontrastmessung), Watch-Ziel.

## 8. Reihenfolge der Umsetzung (Vorschlag)

1. Schnelle, risikoarme Korrekturen: H3 (Einstellungen in Vorlesen), H1-Texte (Fußnote TI:683, Titel TI:634), M1 (Titel „Sprechen“), M11/H6 (Farben als Tokens).
2. Bausteine 1, 2, 4, 5, 6, 7 anlegen und in den bestehenden Reitern einsetzen (Redesign-fähig, ohne Strukturwechsel).
3. Struktur: „Sprechen“ (Sprachnotizen-Liste statt Verlauf-Unterseite, Besprechung als zweite Aktion) und „Zuhören“ (Vorlesen + Bibliothek zusammenlegen) mit Tab-Router.
4. Einstellungen gliedern (H4), doppelte Zugänge entfernen.
