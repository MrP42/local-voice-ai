# Zielbild: Von der Erfassung zum Wissen (iPhone, Watch, Desktop)

Stand 05.12.2026, Fassung 1 (Entwurf zur Codex-Prüfung). Auftrag Patrick 05.12.2026, 04:55 und 05:00 MEZ.
Gilt für `apps/apple` (iPhone, Watch) und `apps/local-voice` (Windows, macOS). Dieses Dokument ist der Plan;
die Umsetzung läuft über das Epic #1135 und seine Pakete (Abschnitt 11).

## 1. Auftrag in einem Satz

Alles, was spontan anfällt (diktierte Gedanken, Aufgaben, Erinnerungen, Gespräche, Mitschnitte, Dokumente,
E-Mails, Bilder), soll ohne Umweg in einem Termin-, Themen- oder Projektkontext landen, dort zu Wissen
werden und sich von Hand oder automatisch in Dokumente (eml, docx, pptx, pdf) verwandeln lassen, die
sortiert in der Ablage liegen. Das gilt sofort am iPhone und abgeglichen mit PC und Mac, auch live während
einer Besprechung.

Lesart zweier Diktatfehler im Auftrag: „porch“ = pptx, „Claus Modelle“ = Cloud-Modelle.

## 2. Ausgangslage (geprüft am Code, main b67add0)

| Bereich | Heute | Lücke gegenüber dem Auftrag |
|---|---|---|
| iPhone „Sprechen“ | Sprachnotiz mit höchstens 30 s, Gespräch mit Assistent, Verlauf als Unterseite | Längeres Diktieren fehlt; eigene Liste neben den Besprechungen |
| iPhone „Transkripte“ | Besprechung aufnehmen oder importieren, Zwei-Pass-Transkription (#801), Live-Stand mit Themen, Entscheidungen, Aufgaben, offenen Fragen, Vorschlägen (#247) | Live-Stand rechnet nur lokal mit dem Apple-Modell (4096 Token); kein Verlauf nach Themen; kein Terminbezug; heißt anders als am PC |
| iPhone „Ablage“ | Leseansicht des PC-Dateibaums mit Suche (D5) | iPhone kann nichts hineinlegen |
| Watch | Sprachnotiz über das iPhone; Besprechungsaufnahme in Stücken ist geplant (#252) | Watch als Tischmikrofon fehlt |
| Desktop „Gespräche“ | Neue ruhige Ansicht (Epic #1022, Y1 bis Y9), Protokoll nach der Aufnahme, Chat während der Aufnahme, Export docx, pptx, pdf, Folge-Mail als .eml | Kein laufender Stand während der Aufnahme; Diktatverlauf ist ein eigenes Modul |
| Projekte | Am Desktop vorhanden: Suite-Projekte (ADR-0026, `wai-projekte`), Räume im Start-Chat (#826), Versandtor, Kontextschalter, Protokoll ohne Inhalte | Projekte gibt es am iPhone nicht; Kontextschalter sind gerätelokal; Wissen je Raum ist nur geplant (#827) |
| Wissen | Bausteine: Ablage-Index (FTS5 und e5-small), Notizbuch-Zugang (#396), Gedächtnis-Plan (#492) | Kein Modul, keine gemeinsame Ansicht |
| Abgleich | Bücher, Seiten, Lesefortschritt, Ablage, Modell-Relay | Gespräche, Stand, Projekte und Planung werden nicht abgeglichen |
| Modellwege am iPhone | Lokal, API-Endpunkt, PC-Relay (`model_chat`) für Protokolle (#801 T4) | Für den Live-Stand gesperrt („immer lokal“) |

## 3. Leitgedanken

1. **Ein Weg statt fünf Eingänge.** Erfassen, verstehen, zuordnen, wissen, erzeugen, ablegen. Jede Erfassung
   durchläuft dieselben Stufen, egal ob sie eine Sprachnotiz, ein Foto oder eine zweistündige Besprechung ist.
2. **Erst aufnehmen, dann einordnen.** Der Aufnahmeknopf fragt nichts. Art, Termin und Projekt schlägt die App
   danach vor; ein Tipp bestätigt. Was unbestätigt bleibt, liegt im Eingang und geht nicht verloren.
3. **Der Projektraum ist die Klammer.** Termin, Thema und Projekt sind Sichten auf denselben Raum. Der Raum
   trägt Wissen, Rechte, Datenklasse und Modellfreigaben für alle Module (Abschnitt 5).
4. **Der Stand ist ein Objekt, kein Bildschirm.** Der Live-Stand einer Besprechung ist ein versioniertes,
   abgeglichenes Objekt. Welches Gerät ihn rechnet, ist eine Einstellung. Jedes Gerät kann ihn zeigen.
5. **Lokal zuerst, extern nur mit Zustimmung.** Transkription bleibt immer auf dem Gerät. Alles darüber
   hinaus darf lokal, am eigenen PC oder in der Cloud laufen, wenn Richtlinie und Zustimmung es erlauben.
6. **Markdown als Wahrheit.** Wissen liegt als lesbare Markdown-Dateien vor. Indizes sind abgeleitet und
   werden nie abgeglichen.
7. **Gleiche Namen, gleiches Bild.** „Gespräche“, „Wissen“, „Ablage“, „Projekt“ heißen und funktionieren
   auf iPhone, PC und Mac gleich. Die Gestaltung folgt dem Desktop-Modul Gespräche (Muster Yogurt und Granola).

## 4. Modulschnitt

### 4.1 iPhone (fünf Reiter)

| Reiter neu | Entsteht aus | Inhalt |
|---|---|---|
| **Gespräche** | Sprechen + Transkripte | Eine kompakte Liste aller gesprochenen Erfassungen (Notiz, Diktat, Besprechung, Gespräch mit Assistent); Aufnahme-Kapsel; oben rechts Kalender, Plus, Einstellungen |
| Vorlesen | unverändert (PR #1134) | Texte und Seiten |
| Bibliothek | unverändert | Bücher und Hörbücher |
| **Wissen** | neu | Notizbuch-Darstellung: Räume, Abschnitte, Seiten; Suchen und Fragen; Eingang; Gedächtnis |
| Ablage | erweitert | Dateien aller Geräte, erzeugte Dokumente sortiert; iPhone darf hineinlegen |

Kopfzeilen, Suche und Listenform folgen den iOS-Regeln vom 05.12. (#1134): Titel groß oben, runde Suche erst
beim Herunterziehen, Plus-Menü statt Kacheln, kompakte Zeilen, eine Scrollleiste.

**Gespräche im Einzelnen**

- Aufnahme-Kapsel unten: ein Tipp startet sofort. Keine Längengrenze (die 30 s gelten nur noch für den
  Sprechbeitrag an den Assistenten und für die Watch-Sprachnotiz).
- Die Art ergibt sich: kurz und eine Stimme = Notiz; lang oder mehrere Stimmen = Besprechung (mit
  Einwilligungsschritt wie heute, sobald andere Personen zu hören sind). Plus-Menü für den bewussten Start:
  Besprechung aufnehmen, Mit Assistent sprechen, Audio importieren, Foto oder Scan, Text einfügen.
- Kalender-Symbol oben rechts: Blatt „Termine“ mit geplanten Terminen (aus der Besprechungsplanung und aus
  dem Gerätekalender, nur lesend) und „Termin planen“. Aus einem Termin heraus startet die Aufnahme mit
  Titel, Teilnehmenden, Agenda und Projekt.
- Detailseite wie am Desktop: ein Blatt mit dem Reiterband Transkript · Meine Notizen · Protokoll,
  Statuszeile, Feld „Fragen“, schwebender Player, Menüs „Kopieren“ und „Mehr“.

### 4.2 Desktop

| Modul | Änderung |
|---|---|
| Start (Chat, Projekträume) | bleibt Einstieg; Raum zeigt künftig alle Module des Projekts (Gespräche, Wissen, Dateien, Termine) |
| **Gespräche** | nimmt den Diktatverlauf und die Mitschriften der Sprachgespräche als Arten auf; laufender Stand während der Aufnahme; Strom (Abschnitt 6) |
| Planung | liefert Termine und Agenda an Gespräche und ans iPhone |
| **Wissen** | neu; führt #827 (Abruf je Raum), #492 (Gedächtnis) und #396 (Notizbuch-Zugang) in einer Notizbuch-Ansicht zusammen |
| Ablage | Zielort der erzeugten Dokumente mit fester Ordnung (Abschnitt 8) |
| Vorlesen, Bibliothek, Modelle, Integrationen, Assistenten, Einstellungen | unverändert |

Das Modul „Verlauf“ (Diktate) entfällt als eigener Menüpunkt, sobald seine Einträge in Gespräche stehen.

## 5. Projekträume als Struktur- und Betriebsschicht

Patrick 05.12., 05:00 MEZ: Wissen und Kontext sollen als Projekte (Räume) modulübergreifend in die Apps.
Am Desktop steht der Kern (ADR-0026, `wai-projekte`, `src-tauri/src/projekte`, Räume im Start-Chat #826).
Das Zielbild macht daraus die gemeinsame Schicht aller Module und Geräte.

### 5.1 Struktur

```
Raum (Projekt, wai://projekte/projekt/<ULID>)
├─ Mitgliedschaften (Verweise, keine Kopien)
│   Gespräche · Termine · Dateien/Ordner der Ablage · Bücher · Recherchen · Wissensseiten
├─ Wissen (Notizbuch des Raums: Abschnitte → Seiten, Markdown)
├─ Aufgaben und offene Fragen (aus Gesprächen übernommen, mit Beleg)
└─ Regeln (Datenklasse, Modellfreigaben, Kontextschalter, Aufbewahrung)
```

- Zwei feste Räume ohne Projekt: **Eingang** (alles noch nicht Zugeordnete) und **Mein Wissen** (global,
  gilt in jedem Gespräch, abschaltbar; entspricht #827).
- **Termin** ist kein eigener Behälter, sondern ein Mitglied des Raums. Eine Terminserie bildet im Wissen
  einen Abschnitt; jede Besprechung daraus eine Seite. **Thema** ist ein Abschnitt oder ein Schlagwort.
- Einträge bleiben Verweise (`wai://lva/...`). Löschen der Quelle entfernt den Verweis und den Indexeintrag
  (Löschkaskade wie ADR-0026).

### 5.2 Betrieb (für alle Module gleich)

| Aufgabe | Regel | Baustein (vorhanden / neu) |
|---|---|---|
| Kontext an ein Modell geben | nur über das Versandtor des Raums; Ziel kommt aus der Konfiguration, nie aus der Oberfläche; Klassen werden vor dem Ranking gefiltert | `ProjektTor::vor_versand` (vorhanden), am iPhone `ModelGate` (vorhanden) → gemeinsamer Vertrag (neu) |
| Kontextschalter „Als Kontext“ | je Mitgliedschaft; künftig abgeglichen statt gerätelokal, Sperre gewinnt | `projekte/kontext.json` (vorhanden, gerätelokal) → Abgleich (neu) |
| Datenklasse | je Raum und Ordner; „personal“ nie Cloud, „confidential“ nur mit Ausnahme; die höchste Klasse der Quellen gilt für das Ergebnis | ADR-0029 (vorhanden) → gilt auch für Gespräche und Wissen (neu) |
| Zustimmung und Einwilligung | Modellweg je Gespräch, Aufnahme-Einwilligung je Sitzung; Nachweis reist mit dem Gespräch | `ModelConsentRecord`, `ki_freigabe` (vorhanden) → im Abgleich (neu) |
| Protokoll ohne Inhalte | jede KI-Nutzung und jede Erzeugung mit Lauf, Raum, Ziel, Dauer | `projekte/audit.rs` (vorhanden) → am iPhone (neu) |
| Abgleich | Ende-zu-Ende über den eigenen Hub; Raum, Mitgliedschaften, Wissen, Gespräche | Sammlungen neu (Abschnitt 9) |
| Aufbewahrung und Löschen | Fristen je Raum; Papierkorb mit Rückgängig; Löschen wirkt auf allen Geräten und im Index | #1109, Y9 (in Arbeit) |
| Sicherung und Umzug | Raum als Paket exportieren und einlesen (Markdown, Dateien, Verweise) | neu |

Am iPhone erscheint der Raum an drei Stellen: als Filter und Marke in Gespräche, als Notizbuch in Wissen und
als Ordner in der Ablage. Es gibt keinen sechsten Reiter „Projekte“.

## 6. Der Erfassungsweg

| Stufe | Was geschieht | Wo |
|---|---|---|
| 1 Erfassen | Ton, Text, Foto oder Scan, Datei, E-Mail (Teilen-Menü) | iPhone, Watch, Desktop |
| 2 Verstehen | Transkription auf dem Gerät; Texterkennung für Bilder; Textfassung für Dateien | Gerät (Dateien: Desktop) |
| 3 Zuordnen | Vorschlag Termin (zeitliche Überschneidung), Projekt, Thema; Bestätigung mit einem Tipp; sonst Eingang | Gerät, lokal |
| 4 Auswerten | Stand: Zusammenfassung, Verlauf nach Themen, Fragen, Entscheidungen, Aufgaben, Empfehlungen | gewählter Modellweg |
| 5 Wissen | Seite im Notizbuch des Raums; Aufgaben und offene Fragen in den Raum; Merksätze als Vorschlag | Gerät, abgeglichen |
| 6 Erzeugen | Vorlage → eml, docx, pptx, pdf, md; von Hand oder nach Regel | Desktop (iPhone: md, pdf, eml) |
| 7 Ablegen | Datei in die Ablage des Raums, auf allen Geräten sichtbar | Ablage, abgeglichen |

**Sitzung und Strom.** Während einer Aufnahme bündelt die Sitzung alles, was in ihrem Zeitraum anfällt:
Transkript, getippte Notizen, Fotos von Tafel und Folien, hineingeteilte Dateien und E-Mails, Merker
(„wichtig“, „Aufgabe“) vom iPhone oder von der Watch. Jedes Stück trägt einen Zeitstempel und geht in den
Stand ein. Der Strom ist auf jedem Gerät derselbe, weil er abgeglichen wird (Abschnitt 9).

**Aufgaben und Erinnerungen.** Eine diktierte Aufgabe oder Erinnerung wird als solche erkannt, bekommt
Zuständige und Termin nur, wenn sie wörtlich genannt sind, und steht in der Aufgabenliste des Raums.
Optional übergibt das iPhone sie an Apple Erinnerungen, der Desktop an das Board der Besprechung (K8).

## 7. Der Live-Stand (Vertrag `lva.stand/2`)

Ziel: Noch während der Veranstaltung liegt eine brauchbare Zusammenfassung vor. Erste Fassung spätestens
zwei Minuten nach Beginn, danach Aktualisierung im Takt von 20 bis 40 Sekunden, je nach Modellweg.

```
Stand
├─ Kurzfassung            höchstens fünf Sätze, laufend
├─ Verlauf                Themenblöcke in der Reihenfolge des Gesprächs (Beginn, Ende, Titel)
│   └─ je Block           Kernaussagen · Fragen (offen/beantwortet) · Entscheidungen · Aufgaben
│                         (Zuständige und Termin nur wörtlich belegt)
├─ Agenda                 geplante Punkte aus dem Termin: behandelt / offen / nicht geplant
└─ Empfehlungen der KI    noch zu klärende Fragen · nächste Schritte (sichtbar als Vorschlag markiert)
```

Regeln (aus #247 übernommen und erweitert):

- Jeder Eintrag trägt Belege (Transkriptfassung, Segment, Zeitbereich). Ohne Beleg kein Eintrag.
- Empfehlungen sind kein Gesprächsinhalt. Sie stehen getrennt, sind als Vorschlag gekennzeichnet und
  wandern nur nach einem Tipp ins Protokoll.
- „Erledigt“ und „beantwortet“ setzt nur die Person oder ein Beleg, nie das Modell allein.
- Der Stand wird als Folge von Änderungen fortgeschrieben (hinzufügen, ändern, beantworten). So lässt er
  sich abgleichen, zusammenführen und Schritt für Schritt nachvollziehen.
- Am Ende entsteht aus dem Stand und der Feinfassung des Transkripts das Protokoll (bestehende Vorlagen).
  Der Stand bleibt als Verlauf erhalten.

Heute kennt `LiveItem` die Arten Thema, Entscheidung, Aufgabe, offene Frage, Vorschlag. Neu sind der
Themenblock als Klammer, der Agenda-Abgleich, die Art „nächster Schritt“ und die Schrittfolge für den Abgleich.

**Tischmodus.** Liegt das iPhone auf dem Tisch, zeigt die Live-Ansicht den Stand groß und ruhig, hält den
Bildschirm wach und bietet zwei Knöpfe: Merker und Pause. Mit der Watch als Mikrofon (#252) nimmt die Watch
in Stücken auf, das iPhone transkribiert und rechnet, die Watch zeigt nur Dauer, Pegel und den Merker-Knopf.

## 8. Modellwege und Erzeugung

### 8.1 Modellwege für alles über das Transkript hinaus

| Weg | Rechnet | Transport | Wann |
|---|---|---|---|
| A Lokal am iPhone | Apple-Modell oder geladenes lokales Modell | keiner | Standard, offline |
| B Eigener PC oder Mac | lokales Modell am PC oder Abo-CLI (Claude, Codex) am PC | Ende-zu-Ende verschlüsselt über den Hub (`model_chat` vorhanden), später direkter Kanal | wenn der PC läuft und gekoppelt ist |
| C Cloud direkt vom iPhone | API-Endpunkt (Anthropic, OpenAI-kompatibel) | TLS zum Anbieter | unterwegs ohne PC, mit eigenem Schlüssel |

- Die Wahl gilt je Zweck (Live-Stand, Protokoll, Fragen) und kann je Gespräch geändert werden. Der Picker,
  die Zustimmung und die Richtlinie stammen aus #801 T4 und #810 und werden für den Live-Stand geöffnet.
  Das hebt die bisherige Festlegung „Live-Stand immer lokal“ auf Patricks Wort vom 05.12. auf.
- Abos (Claude, Codex) lassen sich nach heutigem Stand nur über die CLI am PC oder Mac nutzen (Weg B, wie
  #804). Direkt vom iPhone geht die Cloud über einen API-Schlüssel (Weg C). Sobald ein Anbieter die
  Abo-Anmeldung für Dritt-Apps erlaubt, kommt sie als weiterer Endpunkt hinzu.
- Weg B rechnet nicht je Anfrage, sondern als **Mitrechner**: Der PC abonniert die laufende Sitzung, liest
  die neuen Transkriptstücke aus dem Abgleich, schreibt Schritte in den Stand und das iPhone zeigt sie an.
  Fällt der PC aus, übernimmt Weg A ohne Unterbrechung; beide Wege schreiben dasselbe Format.
- Externe Wege verlangen die Zustimmung je Gespräch und den Hinweis an die Teilnehmenden (Aufnahme,
  Transkription, KI, Anbieter). Ein Kundenprofil kann B und C sperren.

### 8.2 Dokumente erzeugen

- **Von Hand:** „Erzeugen“ an jedem Gespräch und jeder Wissensseite: Vorlage (Protokoll, Ergebnisvermerk,
  Aufgabenliste, Folge-Mail, Folien) → Format → Ziel. Vorhanden am Desktop: docx, pptx, pdf, .eml.
- **Automatisch:** Regeln der Workflow-Engine, zum Beispiel „nach jeder Besprechung in Raum X: Protokoll
  als docx und Folge-Mail als Entwurf“. Jede Regel zeigt vorab, was sie erzeugt und wohin; E-Mails
  entstehen immer als Entwurf, nie als Versand.
- **Am iPhone:** md, pdf und eml entstehen direkt. docx und pptx erzeugt der PC als Auftrag über den
  Abgleich; die Datei erscheint danach in der Ablage. Ohne erreichbaren PC bleibt der Auftrag sichtbar wartend.
- **Ablageordnung:** `Projekte/<Raum>/<JJJJ-MM-TT Titel>/<Art> <Titel>.<Endung>`, ohne Raum
  `Eingang/<JJJJ-MM>/...`. Nie überschreiben, neue Fassung statt Ersatz (ADR-0029). Die Datenklasse des
  Ordners ist mindestens die höchste Klasse der Quellen.

## 9. Abgleich

Neue Ende-zu-Ende-verschlüsselte Sammlungen im bestehenden Konto-Abgleich über den Hub:

| Sammlung | Inhalt | Besonderheit |
|---|---|---|
| `raum` | Raum, Mitgliedschaften, Regeln, Kontextschalter | Sperre gewinnt vor Freigabe |
| `gespraech` | Kopf: Art, Titel, Zeit, Gerät, Raum, Termin, Teilnehmende, Status, Einwilligungs- und Zustimmungsnachweis | klein, sofort |
| `gespraech_teil` | Transkriptstücke, Notizen, Merker, Anhänge des Stroms (Blobs) | nur anhängen, fortlaufende Nummer |
| `gespraech_stand` | Schrittfolge des Stands | nur anhängen; Lamport-Zähler wie Ablage |
| `wissen_seite` | Markdown-Seiten mit Fassungen | Konflikt = zweite Fassung, nie Verlust |
| `auftrag` | Erzeugungsaufträge und Mitrechner-Anmeldung | läuft ab, wird quittiert |
| `planung` (lesend am iPhone) | Termine und Agenda | führend bleibt die Planung am Desktop |

- Ton wird nicht automatisch abgeglichen. Einstellung „Ton auf andere Geräte laden“: aus, bei Bedarf, im WLAN.
- Während einer Sitzung schiebt das aufnehmende Gerät Stücke im Takt von etwa zehn Sekunden. Damit sieht
  der Desktop die iPhone-Sitzung live und kann mitrechnen oder mitschreiben.
- Der gemeinsame Besprechungsraum für andere Personen (Epic #1034) bleibt getrennt (Link, eigener
  Schlüssel, CRDT). Er übernimmt das Stand-Format, nicht den Konto-Abgleich.
- Indizes (FTS5, Vektoren) bleiben gerätelokal und abgeleitet.

## 10. Das Modul „Wissen“

- **Darstellung** wie OneNote und WAI Notizbuch: links Räume als Notizbücher (Eingang, Mein Wissen, je
  Projekt eines), darin Abschnitte, darin Seiten. Am iPhone als drei Ebenen einer Liste.
- **Seitenarten:** Notiz (frei), Gesprächsseite (Zusammenfassung mit Verweis auf das Gespräch), Gedächtnis
  (Merksätze des Assistenten nach #492, nur nach Freigabe), Quelle (Verweis auf Datei, Buch, Webseite),
  Aufgaben und offene Fragen des Raums.
- **Speicher:** Markdown-Dateien, je Seite eine Datei mit Kopf (Art, Raum, Herkunft, Zeit). Empfehlung:
  in einer reservierten Wurzel der Ablage, damit Fassungen, Konflikte, Textfassung und Index
  wiederverwendet werden (Entscheid E1).
- **Abruf:** kombiniert Stichwort und Bedeutung (`wai-retrieval`, `ablage/semantik`); im Raum zuerst das
  Raumwissen, dann Mein Wissen; Antwort mit Quelle oder ehrlich „kein Beleg“. Am iPhone Stichwortsuche
  lokal (FTS5 vorhanden), Bedeutungssuche über den PC, wenn erreichbar.
- **Fragen ans Wissen:** dasselbe Feld „Fragen“ wie in Gespräche, mit Belegen und Sprung zur Stelle.
- **WAI Notizbuch** (eigene App): freigegebene Abschnitte erscheinen am Desktop als Notizbücher „aus WAI
  Notizbuch“, nur lesend (#396). Kein zweiter Editor, keine Kopie.

## 11. Pakete

Umsetzer nach Projektregel: Kernlogik, Verträge und Abgleich baut Codex am PC; sichtbare Oberflächen bauen
Claude-Worker nach HTML-Vorschau; Codex prüft alles. iOS-Merge nach Mac-Tor und Simulatorbildern.

| Etappe | Ergebnis für den Nutzer | Pakete |
|---|---|---|
| 1 Live am iPhone | Ein Reiter Gespräche, Kalender oben rechts, Stand mit Verlauf und Empfehlungen, Modellweg wählbar | I1, I2, I3, I4, I5, I6 |
| 2 Über Geräte | Gespräche und Stand auf allen Geräten, PC rechnet mit, Dokumente landen sortiert in der Ablage | S1, S2, S3, D2, D5, I8 |
| 3 Räume und Wissen | Projekträume am iPhone, Modul Wissen auf allen Geräten, Zuordnung mit Vorschlag | R1, R2, D1, D4, I7, I9 |
| 4 Automatik und Strom | Regeln erzeugen Dokumente, Watch als Tischmikrofon, Fotos, Dateien und Mails im Strom | D3, D6, I10, #252 |

Epic #1135. Jedes Paket nennt Ziel, Umfang, Abnahme und Abhängigkeit.

| Paket | Issue | Inhalt |
|---|---|---|
| I1 | #1136 | iPhone: Reiter Gespräche |
| I2 | #1137 | iPhone: Gespräch-Detail wie am Desktop |
| I3 | #1138 | iPhone: Kalender oben rechts |
| I4 | #1139 | Stand-Vertrag lva.stand/2 |
| I5 | #1140 | iPhone: Modellweg für den Live-Stand |
| I6 | #1141 | iPhone: Live-Ansicht und Tischmodus |
| I7 | #1142 | iPhone: Reiter Wissen |
| I8 | #1143 | iPhone: Erzeugen und Ablage-Schreibweg |
| I9 | #1144 | iPhone: Zuordnen und Eingang |
| I10 | #1145 | iPhone: Strom der Sitzung |
| S1 | #1146 | Abgleich Gespräche |
| S2 | #1147 | Abgleich Stand und Mitrechner |
| S3 | #1148 | Abgleich Planung zum iPhone |
| R1 | #1149 | Räume über Geräte |
| R2 | #1150 | Betriebsschicht der Räume |
| D1 | #1151 | Desktop: Diktate und Sprachgespräche in Gespräche |
| D2 | #1152 | Desktop: laufender Stand und Mitrechner |
| D3 | #1153 | Desktop: Strom der Sitzung |
| D4 | #1154 | Desktop: Modul Wissen |
| D5 | #1155 | Desktop: Erzeugen und Ablageordnung |
| D6 | #1156 | Desktop: Regeln und Zuordnung |

## 12. Entscheide für Codex

| Nr. | Frage | Empfehlung |
|---|---|---|
| E1 | Speicher des Wissens | Markdown in reservierter Ablage-Wurzel (Fassungen, Konflikte, Index vorhanden) statt eigener Datenbank |
| E2 | Abgleich der Gespräche | eigene Sammlungen im Konto-Abgleich (Abschnitt 9), nicht Ablage-Dateien und nicht der Besprechungsraum |
| E3 | Kanal für den Mitrechner | zuerst Abgleich über den Hub (vorhanden, Takt etwa 10 s), direkter Kanal im Heimnetz als Folgepaket |
| E4 | docx und pptx am iPhone | Auftrag an den PC; am iPhone nur md, pdf, eml |
| E5 | Diktatverlauf und Sprachgespräche am Desktop | Diktate ziehen nach Gespräche um; Sprachgespräche bleiben im Start-Chat und erscheinen in Gespräche als Art |
| E6 | Live-Stand über externe Wege | öffnen wie in 8.1; Richtlinie und Zustimmung je Gespräch, Kundenprofil kann sperren |
| E7 | Termine am iPhone | Gerätekalender nur lesend; Planen legt einen Planungsentwurf an, Einladungen versendet der Desktop |
| E8 | Stand-Vertrag | `lva.stand/2` als Schrittfolge mit Themenblöcken; Fassung 1 wird beim Öffnen umgerechnet |
| E9 | Kontextschalter | abgleichen; bei Widerspruch gewinnt „aus“ und „gesperrt“ |

## 13. Abgrenzung zu laufenden Strängen

| Strang | Verhältnis |
|---|---|
| #1022 Gespräche ruhig (Y1 bis Y10) | Vorbild für iPhone (I2); keine Änderung am Plan dort |
| #1034 Gemeinsamer Besprechungsraum | übernimmt `lva.stand/2`; K6 zeigt denselben Stand für Gäste |
| #534 Planung, #845 Terminfindung | liefern Termine und Agenda (S3); Einladungen bleiben dort |
| #826, #835 Projekträume, #827 Wissen je Raum | #827 geht in D4 auf; R1 und R2 erweitern die Räume |
| #396 Notizbuch für den Assistenten, #492 Gedächtnis | werden Seitenarten im Wissen (D4) |
| #395 Ablage | bleibt Speicher und Index; neu sind Schreibweg am iPhone (I8) und Ablageordnung (D5) |
| #247, #252, #253 iOS und Watch live | #252 wird in Etappe 4 fortgeführt; #248 (Stand) wird durch I4 abgelöst |
| #801 Transkription und Modellwahl | Grundlage für I5; keine Änderung an der Transkription |
| #1134 iOS Vorlesen, Kopfzeilen | I1 baut auf den vereinheitlichten Kopfzeilen auf |
| #1011 Bibliothek und Vorlesen-Abgleich | unberührt |
