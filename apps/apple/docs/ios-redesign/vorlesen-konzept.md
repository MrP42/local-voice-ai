# Reiter „Vorlesen“ (iPhone) – Analyse und Neuentwurf

Stand: 01.12.2026 · Grundlage: `apps/apple` auf `main` (nur gelesen) · Auftrag Patrick 01.12.: „User Experience und Form follows Function“.
Nur Analyse und Entwurf, kein Produktcode. Vorschau: `vorlesen-vorschau.html` im selben Ordner.

Kürzel für Belege (Pfade relativ zu `apps/apple/`):

| Kürzel | Datei |
|---|---|
| V | `iPhone/Library/ReadingPagesViews.swift` |
| M | `iPhone/Library/ReadingPagesModel.swift` |
| TI | `iPhone/Library/TextIntakeViews.swift` |
| BP | `iPhone/Library/BookPlayer.swift` |
| LP | `iPhone/Library/LibraryPlayback.swift` |
| LV | `iPhone/Library/LibraryViews.swift` |
| LS | `iPhone/Library/LanguageSourceSheet.swift` |
| RA | `iPhone/Library/ReaderAppearance.swift` |
| APP | `Shared/VoiceApp.swift` |
| RPE | `VoiceCore/Sources/VoiceCore/ReadingPageEditing.swift` |

---

## (a) Ist-Analyse

### Aufbau heute

```
TabView (APP:152–196), Vorlesen = tag 1 (APP:193)
└─ ReadingPagesTab (V:12)
   ├─ Laden: ProgressView (V:31) · leer: ContentUnavailableView (V:99–118) · sonst Liste (V:72–97)
   ├─ Werkzeugleiste: „+“-Menü Scannen / Fotos / Einfügen (V:36–45, V:122–137)
   ├─ Mini-Player per safeAreaInset am Reiter (V:51–55)
   └─ Seite = ReadingPageDetail (V:178), immer ein Editor:
      ├─ Titel-Textfeld (V:265) + Navigationstitel derselbe Text (V:214)
      ├─ großer Knopf „Vorlesen“ (V:273–280)
      ├─ Abschnitt AUFNAHMEN: Bildstreifen, Kachel „Foto oder Scan“ (V:290–357)
      ├─ Abschnitt TEXT: „Text aufbereiten“ + TextEditor 280 pt (V:359–395)
      └─ Werkzeugleiste: „+“ Anhängen, „⋯“ Aufbereiten / Teilen / Löschen (V:397–431)
Vollbild-Player für Bücher UND Seiten (APP:199 → LV:993 → BP:7)
```

### Wege (Ist, gezählt in Tipps bis zum Ergebnis)

| Weg | Ablauf heute | Tipps |
|---|---|---|
| Neue Seite aus Zwischenablage, hören | „+“ (V:37) → „Text einfügen“ (V:134) → Prüfblatt „Text vorlesen“ → Systemknopf „Einfügen“ (TI:668) → „Als Seite speichern“ (TI:651–657) → Blatt schließt, Seite öffnet (TI:397–401, V:57–62) → „Vorlesen“ (V:273) → Vollbild-Player | 5 |
| Neue Seite aus Fotos, hören | „+“ → „Text aus Fotos“ → Auswahl → „Hinzufügen“ → Warten, bis alle Bilder erkannt sind (M:136–144) → Seite öffnet (V:703) → „Vorlesen“ | 5 + Auswahl |
| Neue Seite per Scan, hören | „+“ → „Text scannen“ → Kamera → „Sichern“ → Warten → Seite → „Vorlesen“ | 5 + Kamera |
| Seite öffnen | Zeile antippen → Editor (V:75) | 1 |
| Vorlesen starten | in der Liste: nach rechts wischen oder Kontextmenü (V:80–87); in der Seite: „Vorlesen“ → Vollbild deckt die Seite zu (M:345–349, LP:355–367 setzt `presented = true`) | 1–2 |
| Mitlesen | nur im Vollbild-Player, Ansicht „Lesen & Hören“ (BP:36–42) | – |
| Bearbeiten | Seite ist immer Editor; Antippen des Textes öffnet die Tastatur | 1 |
| Aufbereiten | Seite → „Text aufbereiten“ (V:365) oder „⋯“ → „Text aufbereiten“ (V:416) → Blatt (V:801–921) | 2 |
| Stimme | Seite → „Vorlesen“ (Vollbild) → „Stimme“ (BP:437) → Liste (LV:1264) → „Fertig“ → Player schließen | 4+ |
| Sprache / Live-Übersetzung | für Seiten **nicht erreichbar** (siehe P1-4) | – |
| Darstellung (Schrift, Farbe) | nur im Vollbild-Player „Aa“ (BP:97); der Editor nutzt sie nicht | 3 |

### UX-Probleme, priorisiert

**Kritisch (die Hauptaufgabe ist betroffen)**

- **P0-1 Lesen/Hören und Text sind zwei getrennte Orte.** Die Seite öffnet als Editor (V:262–288, TextEditor V:376–391). Mitlesen gibt es nur im Vollbild-Player, der die Seite verdeckt (M:345–349 → LP:366 `presented = true`; Vollbild APP:199). Wer eine Seite „lesen und hören“ will, pendelt zwischen Editor und Vollbild. Die Darstellung „Aa“ (RA) gilt nur im Player (BP:97), im Editor nie. Antippen zum Weiterlesen öffnet die Tastatur. Im Player zeigt die Ansicht „Hören“ für Seiten ein generiertes Buchcover (AudiobookPlayer.swift:36) – ohne Funktion.
- **P0-2 Text hineinbekommen dauert zu lange, und die Wege sind uneinheitlich.** Einfügen führt über ein Prüfblatt, das „Text vorlesen“ heißt (TI:634), aber nur speichert („Als Seite speichern“, TI:651–657); danach noch einmal „Vorlesen“. 5 Tipps bis zum Ton. Die Fußnote ist veraltet und falsch: „‚Vorlesen‘ legt den Text in der Bibliothek ab“ (TI:685), obwohl Seiten entstehen (TI:417–427). Fotos und Scan dagegen legen die Seite direkt an (V:698–706) – zwei Denkmodelle für dieselbe Aufgabe.
- **P0-3 Falsche Gewichtung auf der Seite.** Über dem Text steht der Abschnitt AUFNAHMEN (V:282–283), auch bei eingefügtem Text mit leerer Kachel „Foto oder Scan“ (V:312). Der Text, um den es geht, steht darunter in einem 280-pt-Kasten (V:381) innerhalb einer ScrollView (V:263) – bei langen Texten zwei Scrollbereiche ineinander (am Gerät zu bestätigen).

**Wichtig**

- **P1-4 Stimme und Sprache für Seiten schwer erreichbar oder nicht vorhanden.** Die Stimme gibt es nur im Vollbild (BP:437). Sprache und Live-Übersetzung erscheinen nie: `LanguageButton` verlangt `rawBook(book.id)` (LS:253), `SourceMenu.languagesOffered` ebenso (BP:462–466), Seiten laufen aber als synthetisches Buch `page:<id>` (RPE:22), das nicht in der Bibliothek liegt. Begriffe passen nicht: „Nur für dieses Buch“ (LV:1301), „Fragen zum Buch“ (BookTalkSheet.swift:37) auf einer Seite.
- **P1-5 Doppelungen.** „Text aufbereiten“ zweimal (V:365 und V:416). Anhängen auf drei Wegen: „+“ oben (V:399–413), Kachel (V:337–357), Kontextmenü „Danach einfügen“ (V:327–332). Dieselben drei Eingänge stehen im „+“ der Bibliothek (LV:344 → TI:486–503) und springen dann in den Reiter Vorlesen (APP:201). Der Titel steht doppelt (Navigationstitel V:214 und Titelfeld V:265).
- **P1-6 Zustände.**
  - Eine laufende Seite zu löschen hält die Wiedergabe nicht an: `deletePage` berührt `LibraryPlayback` nicht (M:335–343); der Mini-Player zeigt die gelöschte Seite weiter.
  - Texterkennung hat keinen Abbruch und keinen Fortschritt „Bild 2 von 5“; die neue Seite öffnet erst, wenn alle Bilder fertig sind (M:136–144, V:703). Bis dahin nur ein kleiner Zeilen-Spinner (V:154–157).
  - Alle Meldungen, auch reine Hinweise („Nur die ersten 20 Bilder …“), kommen als Alert „Hinweis“ mit OK (V:718–720).
  - Die Liste zeigt keinen Lesestand, obwohl er lokal geführt wird (RPE:29–38), und markiert die laufende Seite nicht (`playback.pageID`, LP:16).
  - „Vorlesen“ ist ohne Text oder während der Erkennung grau, ohne Hinweis warum (V:279).
  - Kein „Rückgängig“ nach „Übernehmen“ im Aufbereiten-Blatt (M:266–285, RPE:152–158).
  - Übersetzung und Zusammenfassung vom Desktop kommen per Sync an (ReadingPage.swift:69–71), das iPhone zeigt sie nicht.
- **P1-7 iOS-26-Lehren nicht durchgezogen.** `confirmationDialog` mit cancel-Rolle an fünf Stellen (V:63–69, V:247–252, V:253–259, V:649–655, TI:642–649). Nur die Textwahl nutzt bereits ein eigenes Blatt (V:721–726). Der Mini-Player hängt je Reiter per `safeAreaInset` (V:51–55, LV:114) statt einmal als `tabViewBottomAccessory` (Deployment-Ziel ist iOS 26.0).

**Klein**

- **P2-8 Barrierefreiheit.** Abschnittsköpfe „AUFNAHMEN“/„TEXT“ in Versalien, ohne `.isHeader`, auf xxxLarge gedeckelt (V:293–294, V:362–363). Die Schrift „Serifenlos“ skaliert nicht mit Dynamic Type: `.system(size:)` ohne `relativeTo` (RA:75). Kacheltext schrumpft bis 0,6 (V:347). Eine leere Suche erscheint als einfache Listenzeile (V:89–91) statt als `ContentUnavailableView.search`. Der Leerzustand mischt drei Knopfstile (V:105–116).
- **P2-9 Kleinigkeiten.** Der Ladezustand hat keinen Text (V:31). Die Dauerschätzung rechnet fest mit 900 Zeichen pro Minute, unabhängig vom Tempo (V:170).

---

## (b) Zielbild

### Leitsatz

**Eine Seite ist ein Ort.** Dort liest und hört man sie. Bearbeiten ist ein Modus dieser Ansicht und kein zweiter Bildschirm, der Vollbild-Player wird für Seiten nicht gebraucht. Text kommt mit einem Tipp hinein; was selten ist (Aufnahmen ordnen, Neu erkennen, Teilen, Löschen), liegt hinter „⋯“ oder im Bearbeiten-Modus.

### Informationsarchitektur

```
Reiter „Vorlesen“
├─ Liste
│  ├─ Schnellstart (eine Zeile, drei gleichrangige Knöpfe): Scannen · Fotos · Einfügen
│  ├─ Seiten: Titel, erste Zeile, Stand („38 % gehört“ / „neu“), Symbol „läuft“
│  ├─ Suche (Titel und Text), Ziehen zum Abgleichen
│  └─ „+“ oben: dieselben drei + „Leere Seite“
├─ Seite – Lesen & Hören (Standard)
│  ├─ Text in Lesedarstellung (ReaderAppearance), Mitlese-Markierung, wenn diese Seite läuft
│  ├─ Untere Leiste (Liquid Glass, Tab-Leiste ausgeblendet):
│  │    Satz zurück · Abspielen/Pause · Satz vor · Tempo · Stimme
│  ├─ Oben: „Bearbeiten“, „⋯“ (Darstellung Aa, Text aufbereiten, Aufnahmen (n), Teilen, Seite löschen)
│  └─ Hinweiszeile bei Bedarf (z. B. „12 Vorschläge zum Aufbereiten · Ansehen“)
├─ Seite – Bearbeiten (Modus derselben Ansicht)
│  ├─ Titelfeld, Editor in voller Höhe (ein Scrollbereich)
│  └─ Untere Leiste: Anhängen (Menü) · Aufnahmen (n) · Aufbereiten
└─ Blätter: Aufnahmen · Text aufbereiten · Stimme & Tempo (mit Sprache) · Darstellung · Löschen bestätigen
```

### Was wohin wandert

| Heute | Ziel |
|---|---|
| „Vorlesen“-Knopf oben in der Seite (V:273) | Abspielen-Knopf in der unteren Leiste, an der Daumenposition |
| Mitlesen nur im Vollbild (BP:39) | Mitlesen direkt in der Seite (wiederverwendet: `ReadAlongText`/`FollowText`, LV:1042) |
| Abschnitt AUFNAHMEN über dem Text (V:290–357) | Blatt „Aufnahmen“ (über „⋯“ und im Bearbeiten-Modus); vereint Ansehen (V:581), Anordnen (V:621), Neu erkennen, Entfernen |
| Kachel „Foto oder Scan“ und Kontextmenü „Danach einfügen“ | ein Menü „Anhängen“ im Bearbeiten-Modus; „Danach einfügen“ im Blatt „Aufnahmen“ je Bild |
| „Text aufbereiten“ zweimal (V:365, V:416) | einmal in „⋯“ und im Bearbeiten-Modus; nach einer Erkennung zusätzlich als Hinweiszeile |
| Titelfeld + Navigationstitel | Lesen: nur Titel oben (inline); Bearbeiten: Titelfeld |
| Prüfblatt „Text vorlesen“ (TI:577–707) | entfällt für Seiten. Einfügen legt die Seite direkt an und öffnet sie; geteilte Inhalte ebenso |
| Stimme nur im Vollbild | Knopf „Stimme“ in der unteren Leiste zeigt den Namen; Blatt „Stimme & Tempo“ mit Sprache/Live-Übersetzung, sobald für Seiten freigeschaltet |
| Mini-Player je Reiter (V:51–55, LV:114) | einmal `tabViewBottomAccessory` an der TabView; in der Seite ausgeblendet (eigene Leiste) |
| Tipp auf den Mini-Player bei einer Seite → Vollbild | → Reiter Vorlesen, diese Seite öffnen. Bücher bleiben beim Vollbild |
| `confirmationDialog` beim Löschen | `.alert` mit „Löschen“ (destruktiv) und „Abbrechen“; drei und mehr Wege weiter als eigenes Blatt |

### Bildschirme

1. **Liste, leer.** Großer Titel „Vorlesen“. Darunter ein ruhiger Leerzustand: Symbol, „Noch keine Seiten“, ein Satz („Fotografiere, scanne oder füge Text ein. Die Seite wird sofort vorgelesen.“) und drei gleich große Knöpfe untereinander, je ≥ 44 pt: **Text scannen**, **Text aus Fotos**, **Text einfügen** (System-`PasteButton`, liest ohne Rückfrage). Keine Kärtchen.
2. **Liste, gefüllt.** Schnellstart-Zeile oben (drei Knöpfe als ein Segment, Symbol + Wort; ab AX-Größen untereinander). Darunter die Seiten als schlichte Liste (`insetGrouped`, keine Karten in Karten): Titel (fett, 2 Zeilen), erste Textzeile (2 Zeilen), Meta „3 Aufnahmen · ca. 4 Min. · 38 % gehört“. Die laufende Seite trägt ein Wellensymbol und „läuft“. Wischen: rechts „Vorlesen“, links „Löschen“. Mini-Player als Liquid-Glass-Zubehör über der Tab-Leiste.
3. **Seite, Lesen & Hören.** Titel inline. Der Text in Lesedarstellung; läuft die Seite, ist der Satz hinterlegt und das Wort kräftig markiert (wie im Player). Antippen eines Satzes setzt die Stelle. Untere Leiste: Fortschritt als dünne Linie mit „Satz 12 von 48“, darunter Satz zurück, großer Abspielen-Knopf, Satz vor, links „1,0×“ (Tempo, Menü wie `RateMenu`), rechts „Anna“ (Stimme). Ist die Seite nicht geladen, startet „Abspielen“ an der gemerkten Stelle. Ein anderes laufendes Stück wird erst durch diesen Tipp ersetzt, nicht schon beim Öffnen.
4. **Seite, Bearbeiten.** „Bearbeiten“ hält eine laufende Wiedergabe dieser Seite an. Titelfeld oben, Editor in voller Höhe, ein Scrollbereich, Tastatur mit „Fertig“. Untere Leiste: Anhängen (Scannen, Fotos, Zwischenablage), Aufnahmen (3), Aufbereiten. „Fertig“ speichert (wie heute entprellt, M:237–254) und lädt die Wiedergabe an derselben Absatzstelle neu (`openReadAloud(…, fromParagraph:)`, LP:767).
5. **Neue Seite, Erkennung läuft.** Nach Scan oder Fotos öffnet die Seite **sofort**: oben ein Bildstreifen der Aufnahmen, darunter die Zeile „Text wird erkannt – Bild 2 von 5“ mit Fortschrittsbalken und „Abbrechen“. Erkannter Text erscheint, sobald er da ist; „Abspielen“ wird aktiv, wenn alle Bilder fertig sind. Am Ende erscheint die Hinweiszeile zum Aufbereiten, wenn es Vorschläge gibt.
6. **Blatt „Stimme & Tempo“.** Mittlere Höhe. Oben die laufende Stimme mit Probehören, darunter Stimmen der Lesesprache (wie `VoiceListContent`, LV:1276), Schalter „Nur für diese Seite“, Tempo und Sprachfluss als Segment, ganz unten „Sprache: Deutsch · Live übersetzen …“ (sobald freigeschaltet).

### Zusammenspiel mit dem gemeinsamen Player

- Es gibt weiter genau einen Player (`LibraryPlayback.shared`) für Bücher und Seiten. Neu ist nur der Ort: Seiten zeigen die Wiedergabe in der Seite, Bücher weiter im Vollbild.
- `open(page:)` bekommt die Wahl, das Vollbild nicht zu öffnen (heute fest `presented = true`, LP:366). Die Seite liest `playback.pageID == page.id`, um zwischen „ruhiger Text“ und „Mitlesen“ zu wechseln.
- **Regel:** Das Öffnen einer Seite ändert nie die laufende Wiedergabe. Den Text zeigt die Seite dann selbst (dieselbe Absatzteilung wie der Player); erst „Abspielen“ übernimmt den Player.
- Der Mini-Player ist ein globales `tabViewBottomAccessory`. Ein Tipp bei einer Seite öffnet sie im Reiter Vorlesen (gleicher Weg wie `openPageID`, APP:201, V:57–62). Sperrbildschirm und Steuerzentrale bleiben unverändert.
- Löschen einer laufenden Seite stoppt vorher die Wiedergabe (behebt P1-6).

### Barrierefreiheit und HIG

- Dynamic Type bis AX5: Der Lesetext skaliert voll (`relativeTo` auch für „Serifenlos“). Untere Leiste wie im Player bis xxLarge, darüber Large Content Viewer (Muster BP:19, BP:145). Die Schnellstart-Zeile stapelt sich bei AX-Größen (`ViewThatFits`, Muster TI:604–607).
- VoiceOver: Abschnittsköpfe mit `.isHeader`. Listenzeile als ein Element mit Wert „38 % gehört, läuft“. Aktionen „Vorlesen“ und „Löschen“ als `accessibilityAction`. Der Lesetext ist absatzweise navigierbar, der aktuelle Satz wird bei Pause angesagt.
- Alle Trefferflächen ≥ 44 pt. Keine Versalien-Überschriften, keine Karten in Karten. Liquid Glass nur auf Leisten (Tab-Leiste, Zubehör, untere Leiste), Inhalte bleiben auf ruhigem Grund.
- Texte deutsch mit echten Umlauten, kein „WAI“ in sichtbaren Namen.

### Offene Entscheidungen für Patrick

1. Soll eine neu angelegte Seite **sofort losvorlesen** (ein Tipp weniger) oder nur bereit stehen? Vorschlag: bereit stehen (kein unerwarteter Ton). Eine Einstellung „Neue Seiten sofort vorlesen“ kommt später.
2. Bibliothek-„+“: Sollen dort die Einträge „Text einfügen / aus Fotos / scannen“ bleiben (Doppelung, P1-5) oder durch einen Eintrag „Neue Vorlese-Seite …“ ersetzt werden?

---

## (c) Umsetzungspakete (je ein PR, Revisor: Codex)

Allgemein: Jedes neue Swift-File in `scripts/generate_project.py` eintragen (die Quellen stehen dort von Hand, Z. 13–14). Die Vertragstests in `scripts/test_reading_page_*.py`, `test_text_aufbereiten_contracts.py` und `test_ios_scroll_contracts.py` prüfen Quelltextstellen; bei Umbauten anpassen, nie löschen. Gemeinsame Prüfung je PR:
`swift test --package-path apps/apple/VoiceCore` → grün; `python3 -m unittest discover -s apps/apple/scripts -p 'test_*contracts*.py'` → grün; `xcodebuild … -scheme VoicePhone … build` → BUILD SUCCEEDED; Gerätedurchgang bei Standard, AX3 und AX5 mit VoiceOver.

| # | Paket | Dateien | Akzeptanz | Risiko | Abhängig |
|---|---|---|---|---|---|
| **R1** | **Texte, Begriffe, Bestätigungen.** Fußnote TI:685 berichtigen; Seiten-Begriffe („Nur für diese Seite“, „Fragen zum Text“); `.isHeader`; `ContentUnavailableView.search`; Löschen und Aufnahme entfernen als `.alert`; „Serifenlos“ mit `relativeTo` | V, TI, LV (VoiceList-Fußtext), BookTalkSheet, RA | Kein `confirmationDialog` mehr in V/TI (`grep -c confirmationDialog` → 0); VoiceOver-Rotor „Überschriften“ findet die Abschnitte; „Serifenlos“ wächst bei AX5 mit | gering; Vertragstests mit Textstellen | – |
| **R2** | **Löschen stoppt Wiedergabe.** `deletePage`: läuft die Seite, zuerst `playback.stop()` | M | Neuer Vertragstest: Seite vorlesen, löschen → Mini-Player verschwindet | gering | – |
| **R3** | **Liste neu.** Schnellstart-Zeile mit `PasteButton` (Seite direkt aus Zwischenablage, `createPage(fromText:)`, M:90), Lesestand und „läuft“ je Zeile, gleichrangiger Leerzustand. `ReadingPagesTab` in eigene Datei `ReadingPagesList.swift` | V → neu `ReadingPagesList.swift`, M (Lesestand-Abfrage), generate_project | Zwischenablage → Seite offen in **2 Tipps** bis Ton (Einfügen, Abspielen); laufende Seite markiert; AX5 ohne abgeschnittene Knöpfe | Lesestand-Schlüssel (`reading-page:`, RPE:18) muss zur Player-Buchung passen | – |
| **R4** | **Neue Seite öffnet sofort.** `createPage(from:)` (M:136–144) teilen: Seite anlegen → öffnen → erkennen; Fortschritt „Bild n von m“, „Abbrechen“ (über `recognitionGuard`) | M, V, TI (TextIntakeSources-Zweig TI:524–534) | Scan mit 5 Seiten: Seite sichtbar < 1 s nach „Sichern“, Zähler läuft, Abbrechen behält erkannte Bilder | Wettlauf Erkennung/Bearbeiten: vorhandene `DraftGuard`-Logik nicht umgehen | – |
| **R5** | **Seite = Lesen & Hören.** Neue Leseansicht `ReadingPageReader` mit `ReadAlongText`/`FollowText`, untere Leiste (Transport, Tempo, Stimme), Tab-Leiste in der Seite aus. `LibraryPlayback.open(page:autoplay:present:)`; Öffnen ändert die Wiedergabe nicht | neu `ReadingPageReader.swift`, V (Detail aufteilen), LP:355–367, BP (Teile wiederverwenden), generate_project | Seite öffnen, während ein Buch läuft → Buch läuft weiter; „Abspielen“ → Markierung in der Seite, kein Vollbild; Darstellung „Aa“ wirkt in der Seite | **hoch**: Kern des gemeinsamen Players; Absatzteilung muss identisch sein (gleiche Funktion nutzen, nicht nachbauen); Lesestand und Sperrbildschirm prüfen | R2 |
| **R6** | **Bearbeiten-Modus und Blatt „Aufnahmen“.** Editor voll hoch (ein Scrollbereich), Titelfeld nur hier, Leiste Anhängen/Aufnahmen/Aufbereiten; Aufnahmen-Streifen, Viewer und Anordnen zu einem Blatt zusammenführen | V → neu `ReadingPageEditor.swift`, `ReadingCapturesSheet.swift` | Langer Text (≥ 50 000 Zeichen) scrollt in einem Bereich; Bearbeiten pausiert, „Fertig“ setzt an derselben Absatzstelle fort; Textwahl-Blatt (V:743) erscheint weiter über dem Aufnahmen-Blatt | mittel: Rettungslogik (V:449–506) und `ReadingPagesPresentation.arranging` (V:736) unverändert mitnehmen | R5 |
| **R7** | **Stimme & Tempo, Sprache für Seiten.** Blatt „Stimme & Tempo“; Sprache/Live-Übersetzung für `page:`-Quellen freischalten (LS:253, BP:462 ohne `rawBook`-Zwang; Sprache aus `NLLanguageRecognizer`) | LS, BP, LiveLanguageSheet, LV (VoiceListContent) | In einer Seite: Stimme in 2 Tipps gewechselt; Live-Übersetzung startet und kennzeichnet „Live übersetzt“ | mittel: Live-Übersetzung hängt an Buch-/Fassungsdaten; Bücher dürfen sich nicht ändern | R5 |
| **R8** | **Aufbereiten: Hinweis und Rückgängig.** Hinweiszeile nach Erkennung, wenn Vorschläge vorliegen (lokal, `TextAufbereiten.vorschlaege`); „Rückgängig“ nach „Übernehmen“ (Muster `LanguageNoticeBar`, LS:318) | M, V/ReadingPageReader | Nach Scan erscheint „n Vorschläge“; Übernehmen → Rückgängig stellt den Text bytegleich her | gering; Rückgängig nur, solange der Text seitdem unverändert ist | R4, R6 |
| **R9** | **Mini-Player als `tabViewBottomAccessory`.** Einmal an der TabView; Tipp bei Seite → Reiter Vorlesen + Seite. Teilen-Eingang direkt als Seite (statt Bibliothek + Prüfblatt, APP:216–231) | APP, LV:114 und LV:953–991, V:51–55, TI | Mini-Player in allen Reitern gleich, Liquid Glass; Teilen → Seite in Vorlesen | mittel: betrifft alle Reiter (vorher ansagen); Vollbild-Übergänge (APP:213–215) | R5 |
| R10 | Desktop-Fassungen anzeigen: Umschalter „Original · Übersetzung · Zusammenfassung“, nur wenn vorhanden (wie `ReadAloudActions.tsx`, `TtsTab`) | ReadingPageReader | Seite mit Desktop-Übersetzung zeigt drei Reiter; ohne Fassungen kein Umschalter | gering; nur lesen | R5 |

Empfohlene Reihenfolge: R1, R2 (sofort, klein) → R3, R4 (schneller Eingang) → R5 (Kern) → R6, R7 → R8, R9 → R10.

Messaussagen (Dauer, Leistung) enthält dieses Konzept nicht. Die Tippzahlen sind aus dem Code abgezählt; „Seite sichtbar < 1 s“ in R4 ist ein Ziel, keine Messung.
