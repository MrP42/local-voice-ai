# Planner, Wissen und Projektordner in Local Voice

Stand 31.12.2026, Entwurf. Geprüft an `hotfix/0.31` @f2e00222 (0.31.34) und wai-sdk `main`.
Datenmodell: wai-sdk ADR-0047 (Entwurf, wai-sdk#1510). Vorschau: `docs/vorschau/planner-wissen/vorschau.html`. Offene Architekturfragen stehen am Ende und entscheidet Codex.

## Auftrag (Patrick, 31.12.2026)

- Modul Wissen: je Projekt, global und zur Person; gemeinsame Basis für alle Apps, auch Notizbuch und Planner.
- „Planung“ heißt künftig „Planner“ und wird mit den Planner-Funktionen zusammengeführt. Ein eigenes Modul „Aufgaben“ gibt es deshalb nicht.
- Aufgaben in Board, Raster, Zeitplan und Kalender; Aufgaben und Wissen entstehen möglichst automatisch aus jedem Kontext.
- Jedes Projekt zeigt alles an einem Ort und bekommt automatisch einen Ordner in der Ablage.
- Agenten vergessen nicht (`memory.md`) und lernen dazu.

Lesarten, die Patrick nicht bestätigt hat: „Personen (User) Wissen“ umfasst zuerst „Über mich“, dazu Personen aus Gesprächen. Der Ablage-Ordner gilt auch für schon vorhandene Projekte.

## Was da ist, was fehlt

| Bereich | Vorhanden | Fehlt |
|---|---|---|
| Planung | `components/planung/*`, Crate `besprechungsplanung`: Ziel, Agenda, Rollen, Einladung, Kalenderabgleich, Terminfindung, Protokoll (#534) | Projektbezug der Planung, Aufgaben daneben, neuer Name |
| Aufgaben | `ActionItem` je Besprechung (Text, offen/erledigt, Beleg); `agent/extract.rs` liest zusätzlich Frist und Konfidenz | Übergreifende Liste, Projekt, Priorität, Zeitraum, vier Ansichten |
| Planner im SDK | `wai-planner` mit Speicher, Revision und vollem Aufgabenmodell; Ansichten in `apps/planner` | In Local Voice nicht eingebunden; Speicher liegt im Ordner der Planner-App; Oberfläche ist React 19, Local Voice React 18 |
| Projektraum | `ProjektRaum.tsx`, Verweise in `wai-projekte` (Gespräche, Bücher, Seiten, Dokumente, Recherchen) | Wissen, Notizen, Aufgaben; eine Übersicht nach Inhaltsart |
| Dateien im Projekt | **Zwei Orte:** Projektdateien in `projekte/dateien.rs` (eigener Papierkorb) und die Ablage. Ein Ablage-Dokument lässt sich nur einzeln zuordnen | Ordner je Projekt in der Ablage, ein Ort für neue Dateien |
| Wissen | Suche in der Ablage (Volltext, semantisch), Belege in Gesprächen | Modul, Wissenseinträge, Eingang für Vorschläge |
| Gedächtnis | Anweisungen je Raum (X1) | Gedächtnis, Lernen aus Korrekturen, Rückgängig |

## Paket A: Ordner je Projekt in der Ablage (zuerst)

Braucht nach Codelage weder Datenbank-Migration noch neue Abhängigkeit und ist deshalb als Hotfix geeignet.

**Verhalten**
- Die Ablage zeigt oben den Abschnitt „Projekte“. Jedes nicht archivierte Projekt hat dort genau einen Ordner, auch vorhandene Projekte (einmaliger, wiederholbarer Angleich beim Start).
- Der Ordner entsteht mit dem Projekt. Scheitert das Anlegen, bleibt das Projekt gültig und der nächste Angleich holt es nach.
- Die Bindung läuft über die Projekt-Kennung, nie über den Namen. Heißt ein eigener Ordner schon so, bleibt er unberührt.
- Dateien im Projektordner gehören automatisch zum Projekt. Verlässt eine Datei den Ordner, endet nur die automatische Zuordnung.

**Umbenennen:** Der Ordner folgt dem Projektnamen. Am Projektordner benennt „Umbenennen“ das Projekt um, damit beide nie auseinanderlaufen.

**Löschen**
- Projekt mit Dateien: Die App fragt. Vorgabe ist „Ordner behalten“: Er wandert zu „Meine Ordner“, behält seine Schutzklasse und trägt bei Namensgleichheit einen Zusatz. Zweite Wahl: Papierkorb.
- Projekt mit leerem Ordner: Der Ordner geht ohne Frage in den Papierkorb.
- Nie wird endgültig gelöscht. Bricht der Vorgang ab, bleibt der Ordner erhalten.
- Der Projektordner lässt sich nicht einzeln löschen, solange das Projekt besteht.
- Archiviertes Projekt: Ordner bleibt, erscheint unter „Archivierte Projekte“.

**Schutzklasse**

| Projekt (`wai-projekte`) | Ordner (Ablage) |
|---|---|
| Public, Internal | `internal` (untere Grenze der Ablage) |
| Personal, Special, Restricted | `personal` |
| unbekannt | gesperrt |

Der Ordner hat mindestens die Klasse des Projekts. Steigt sie, steigt der Ordner sofort mit; Cloud-Ausnahmen verfallen dabei wie heute. Sinkt sie, bleibt der Ordner, bis der Nutzer ihn ausdrücklich senkt. Dateien im Ordner erhalten nie eine niedrigere Klasse.

**Abhängigkeit #1414:** Ein leerer Ordner darf keine Sperre auslösen. Die automatische Zuordnung von Dateien erhöht aber die Zahl geschützter Projektinhalte und würde den heutigen Fehler verschärfen. Deshalb A1 (Ordner) sofort, A2 (automatische Zuordnung) erst nach #1414.

**Teilpakete**

| Paket | Inhalt | Wer |
|---|---|---|
| A1 | Bindung, Anlegen, Angleich, Umbenennen, Löschen, Klasse; Abschnitt „Projekte“ | Kern Codex, Oberfläche Claude |
| A2 | Automatische Zuordnung der Dateien im Ordner | Kern Codex |
| A3 | Alte Projektdateien in die Ablage übernehmen: kopieren, Prüfsumme vergleichen, erst danach Verweis umstellen, Original in den Papierkorb | Kern Codex |

**Abnahme A1:** zwei Starts erzeugen keinen zweiten Ordner; Abbruch zwischen Projekt und Ordner heilt beim nächsten Start; gleichnamiger eigener Ordner bleibt unberührt; Löschen mit Dateien verliert keine Datei; Klassenanstieg hebt den Ordner; Chat ohne Projekt verhält sich vor und nach dem Anlegen gleich; ältere App-Fassung liest den Bestand weiter.

## Paket N: „Ablage“ heißt „Dateien“

Vorschlag nach Patricks Frage vom 31.12.2026; Umsetzung erst, wenn Patrick der Vorschau nicht widerspricht.

- Geändert werden nur sichtbare Namen: Menü, Seitentitel, Suche, Meldungen, Einstellungen und Hilfe in allen Sprachen, am PC, Mac und iPhone.
- Interne Bezeichner, Befehle, Fehlercodes, Pfade, Speicherorte und Abgleichdaten behalten `ablage`.
- Texte einzeln anpassen, nicht blind ersetzen: „in der Ablage“ wird „unter Dateien“, „Ablage“ als Speicherort im Fließtext wird „Dateibereich“.
- Hotfix zusammen mit B1. Die iPhone-Texte kommen mit dem nächsten iPhone-Bau.

In diesem Plan steht „Ablage“ weiter für den internen Baustein.

## Paket B: Planung wird Planner

- **B1 Name (Hotfix):** Menü, Seitentitel und Texte „Planner“ in allen Sprachen. Interne Kennungen (`planung`, Links aus E-Mails, Marke `lva-plan:<id>` im Termin) bleiben, sonst brechen bestehende Termine und Links.
- **B2 Aufbau:** Bereiche „Besprechungen“ und „Aufgaben“. Besprechungen ist die heutige Seite unverändert, samt Kalenderabgleich, Terminfindung und Archiv.
- **B3 Speicher:** `wai-planner` einbinden, gemeinsamer Speicher nach ADR-0047. Ein Modell, keine zweite Aufgabenablage.
- **B4 Ansichten:** Board, Raster, Zeitplan, Kalender. Die reine Rechenlogik (`ansichten.ts`, `ops.ts`, `kalenderKern.ts`, `model.ts`) wird ein gemeinsames Paket ohne React; nur die Darstellung entsteht in Local Voice neu.
- **B5 Verbindung:** Besprechungen erscheinen in Zeitplan und Kalender. Die Planung bekommt ein optionales Projekt. Eine Besprechungsplanung wird nie in eine Aufgabe umgewandelt; Kalender und Outlook bleiben führend für Zeit, Ort und Teilnehmende.
- **B6 Ableiten:** Aufgaben aus Besprechungen, Chats, Dokumenten, Notizen und Recherchen mit Beleg. `ActionItem` bleibt als Protokollinhalt und verweist auf die Aufgabe. #1043 (Kanban je Besprechung) geht als gefiltertes Board hier auf.

Übrige Planner-Ansichten:

| Ansicht | In Local Voice |
|---|---|
| Liste | entfällt, das Raster deckt sie ab |
| Meilensteine | als Kennzeichen im Zeitplan, nach B4 |
| Personen | als Gruppierung im Board, keine Auslastung |
| Galerie, Ziele, Sprints, Regeln | nur in der Planner-App; Knopf „Im Planner öffnen“ |

## Paket C: Wissen

- **C1** Modul mit Räumen: Eingang, Globales Wissen, Über mich, Personen, je Projekt. Einträge mit Beleg, Suche, Anheften, früherer Stand.
- **C2** Wissen aus jedem Kontext: „Merken“ an Antwort, Textstelle, Seite; automatische Vorschläge nach Gesprächen.
- **C3** Abruf im Chat: Projektwissen vor globalem Wissen, Antwort mit Beleg oder „kein Beleg“ (#827, #1154).
- **C4** Notizbuch und Planner lesen dieselbe Basis über das SDK.

## Paket D: Gedächtnis

- **D1** Gedächtnis je Raum und global, sichtbar und änderbar als `MEMORY.md`, mit festem Umfang und Rückgängig (X4, #1242).
- **D2** Lernen: Korrigiert der Nutzer eine Antwort, entsteht eine Regel „Arbeitsweise“. Sie wirkt ab dem nächsten Gespräch.
- **D3** Aufräumen: Doppeltes zusammenführen, Widersprüche als Vorschlag, Altes ins Archiv.

## Paket E: Projektraum

Reiter Alles, Gespräche, Dokumente, Wissen, Aufgaben, Recherchen; ein Eingabefeld für Fragen zum Projekt. Baut auf A, B und C auf und nutzt die Leiste aus #1337/#1346.

## Regeln für alle Pakete

- Ohne Rückfrage übernommen wird nur, was den Nutzer selbst betrifft und einen klaren Beleg hat. Aufgaben für andere, Angaben zu Personen, vermutete Projekte und Widersprüche warten auf ein Ja.
- Inhalte aus Webseiten, E-Mails, Dokumenten und Aussagen anderer werden nie zu Anweisungen, nur zu Wissen mit Beleg.
- Ergebnisse erben die höchste Schutzklasse ihrer Quellen. Unbekannt sperrt.
- Zu hoch eingestuftes Wissen wird vor der Auswahl weggelassen und als „n Einträge zurückgehalten“ gezeigt; die Nachricht selbst wird deshalb nicht gesperrt (abzustimmen mit #1414).
- Wird eine Quelle gelöscht, verschwinden daraus abgeleitete, nicht bestätigte Einträge; bestätigte melden „Quelle gelöscht“.

## Reihenfolge

| Schritt | Pakete | Lieferweg |
|---|---|---|
| 1 | A1, B1, N | Hotfix |
| 2 | A2, A3 | Hotfix, nach #1414 |
| 3 | B2 bis B5 | Minor-Release (neue Abhängigkeit, neuer Speicher) |
| 4 | C1, B6 | Minor-Release |
| 5 | C2, C3, D1, E | danach |
| 6 | D2, D3, C4 | danach |

Schwere Bauten und Testläufe am PC beginnen nach der Vorführung am 1.1.2027.

## Fragen an Codex

1. **Planner-Speicher:** Darf Local Voice direkt in einen gemeinsamen Speicher schreiben? Das ändert ADR-0011 („der Planner ist einziger Schreiber“). Empfehlung: ja, gleicher Weg wie `projekte.db`. Alternative: eigener Bestand und Übergabe per `wai-eingang`, mit zwei Ständen.
2. **Wissensordner:** Gemeinsamer Ordner neben `projekte.db`, von der Ablage als reservierte Wurzel eingehängt? Empfehlung: ja, dann funktioniert es auch ohne Local Voice.
3. **Automatisches Merken:** Eine frühere Festlegung für den Mehrbenutzerbetrieb verlangt immer eine Vorschau. Empfehlung für Local Voice (ein Nutzer): eigene Aussagen und Korrekturen ohne Vorschau, sichtbar und umkehrbar; alles Übrige als Vorschlag.
4. **Zurückhalten statt sperren:** Trägt die Regel oben zusammen mit der Lösung für #1414?
5. **Kennung des Projektordners:** Projekt-Kennungen sind je Gerät eigen (#1243). Empfehlung: Kennung aus Kontoschlüssel und Projekt-Kennung ableiten und Projektordner bis zu #1243 nicht zwischen Geräten abgleichen, damit keine doppelten Ordner entstehen. Ist „nur dieses Gerät“ dafür richtig?
