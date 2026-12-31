# Planner, Wissen und Projektordner in Local Voice

Stand 31.12.2026. Codex: JA MIT AUFLAGEN (Kommentar 8253374256 an #1416, maßgeblich im Wortlaut); Auflagen unten eingearbeitet. Nachprüfung (Kommentar 8253615251): Plan JA MIT AUFLAGEN, Paket N JA; die Punkte KRITISCH und HOCH stehen unten. Geprüft an `hotfix/0.31` @f2e00222 (0.31.34) und wai-sdk `main`.
Datenmodell: wai-sdk ADR-0047 (Entwurf, wai-sdk#1510). Vorschau: `docs/vorschau/planner-wissen/vorschau.html`. Die fünf Architekturentscheidungen stehen am Ende.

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

Hotfix ohne Datenbank-Migration und ohne neue Abhängigkeit (Codex bestätigt). Der Kern beginnt nach der Vorführung und nach #1414 und #1415.

**Verhalten**
- Die Ablage zeigt oben den Abschnitt „Projekte“. Jedes Projekt hat dort genau einen Ordner, auch vorhandene Projekte (auch archivierte, wiederholbarer Angleich beim Start).
- Der Ordner entsteht mit dem Projekt. Scheitert das Anlegen, bleibt das Projekt gültig und der nächste Angleich holt es nach.
- Die Bindung läuft über die Projekt-Kennung, nie über den Namen und nie über das Konto. Der Ordner bekommt eine zufällige Kennung (`ord_<ULID>`); ein fehlendes oder gewechseltes Konto erzeugt keine neue Bindung. Heißt ein eigener Ordner schon so, bleibt er unberührt.
- A1 legt im alten Projektbestand (`projekte/`) nichts an: keinen Ordner, keine Merkdatei, keinen Verweis und keine Mitgliedschaft. Sonst sperrt die Schutzprüfung den gewöhnlichen Chat.
- „Nur dieses Gerät“ gilt ab dem ersten Speichern und für den ganzen Unterbaum, bis #1243 gelöst ist. Ein zweites Gerät bekommt weder Ordner noch Bindung. Schon abgeglichene Dateien wandern nur über den bestätigten Weg „nur dieses Gerät“ hinein.
- Der Angleich läuft außerhalb der Versandsperre. Eine defekte Ablage sperrt keinen Chat zusätzlich.
- Mit A2 gehören Dateien im Projektordner automatisch zum Projekt. Verlässt eine Datei den Ordner, endet nur die automatische Zuordnung.

**Umbenennen:** Der Ordner folgt dem Projektnamen. Am Projektordner benennt „Umbenennen“ das Projekt um, damit beide nie auseinanderlaufen.

**Löschen**
- Projekt mit Dateien: Die App fragt. Vorgabe ist „Ordner behalten“: Er wandert zu „Meine Ordner“, behält seine Schutzklasse und trägt bei Namensgleichheit einen Zusatz. Zweite Wahl: Papierkorb; der Dialog nennt die Frist von 30 Tagen.
- Projekt mit leerem Ordner: Der Ordner geht ohne Frage in den Papierkorb.
- Der Vorgang selbst löscht nichts endgültig. Der Papierkorb löscht seinen Inhalt aber nach 30 Tagen endgültig; ohne ausdrückliche Wahl kommt deshalb nie eine Datei hinein.
- Vorher werden Unterordner und offene Aufträge geprüft. Die Bindung löst sich erst nach erfolgreicher Projektlöschung; bricht der Vorgang ab, bleiben Ordner und Bindung.
- Der Projektordner lässt sich nicht einzeln löschen oder verschieben, solange das Projekt besteht.
- Archiviertes Projekt: Ordner bleibt, erscheint unter „Archivierte Projekte“.

**Schutzklasse**

| Projekt (`wai-projekte`) | Ordner (Ablage) |
|---|---|
| Public, Internal | `internal` (untere Grenze der Ablage) |
| Personal, Special, Restricted, Art. 9 | `personal` |
| unbekannt | gesperrt |

Der Ordner hat mindestens die Klasse des Projekts. Steigt sie, steigt der Ordner sofort mit; zuerst verfallen Cloud-Ausnahmen im Unterbaum und laufende Zugriffe, dann wird der Ordner gesichert. Sinkt sie, bleibt der Ordner, bis der Nutzer ihn ausdrücklich senkt. Dateien im Ordner erhalten nie eine niedrigere Klasse und behalten diesen Mindestschutz beim Herausverschieben. Eine unklare Bindung sperrt.

**Abhängigkeit #1414:** Ein leerer Ordner darf keine Sperre auslösen. Die automatische Zuordnung von Dateien erhöht aber die Zahl geschützter Projektinhalte und würde den heutigen Fehler verschärfen. Der Kern zu A1 beginnt deshalb erst nach #1414 und #1415, A2 (automatische Zuordnung) danach.

**Teilpakete**

| Paket | Inhalt | Wer |
|---|---|---|
| A1 | Bindung, Anlegen, Angleich, Umbenennen, Löschen, Klasse; Abschnitt „Projekte“ | Kern Codex, Oberfläche Claude |
| A2 | Automatische Zuordnung der Dateien im Ordner | Kern Codex |
| A3 | Alte Projektdateien in die Ablage übernehmen: kopieren, Prüfsumme vergleichen, erst danach Verweis umstellen, Original in den Papierkorb | Kern Codex |

**Bindung und Wiederanlauf** (Codex, KRITISCH)
- **Ort:** `app_data_dir/ablage/projektbindungen.json`, neben dem Journal der Ablage, ausdrücklich außerhalb der Abgleichobjekte. `Ordner.extra` scheidet aus, weil es zusammengeführt und übertragen wird. Unter `projekte/` entsteht nichts, dort kann schon ein unlesbares Verzeichnis den Versand sperren.
- **Schreibfolge:** Unter der gemeinsamen Ablagesperre beide Bestände frisch laden. Zuerst die versionierte Zuordnung mit Projekt-ID, Geräte-ID und reservierter zufälliger Ordner-ID atomar sichern. Danach den Ordner mit genau dieser ID, der Klasse und `nur_geraet=true` im Journal speichern (der heutige Konstruktor setzt `false`). Nach einem Abbruch setzt der Angleich dieselbe Reservierung fort.
- **Verlust:** Die Ersteinrichtung ist unabhängig von der Datei erkennbar. Eine fehlende, beschädigte, veraltete oder widersprüchliche Zuordnung führt weder zu Neuanlage noch zu Löschung noch zu einer Zuordnung über den Namen. Betroffene Dateizugriffe und der Abgleich ruhen, der gewöhnliche Chat bleibt unverändert. Ohne unabhängigen Nachweis wird nichts automatisch rekonstruiert.
- **Zwei Fenster:** Die vorhandene Sperre umfasst beide Schreibvorgänge. Weitere schreibende Prozesse sind ausgeschlossen.

**Abgleich und Klasse absichern** (Codex, KRITISCH)
- Drei Wege dürfen die Lokalregel nicht aufheben: `ordner_einstellungen` am Projektordner, befreite Nachkommen im Unterbaum und entfernte Änderungen, die lokale Register überschreiben.
- Grenze: Eine ältere App-Fassung liest den Ordner als gewöhnlichen Ordner und kann seine Inhalte wieder freigeben. Die getrennte Datei schützt nur die Bindungsdaten.
- Steigt die Klasse, gilt diese Folge: Ausnahmen entziehen, laufende Zugriffe widerrufen, Ordner sichern, erst danach die Projektänderung freigeben.
- Herausverschobene Dateien und Unterordner behalten den Mindestschutz. Eine unbekannte Projektklasse zählt als `Restricted`.

**Lebenszyklus und Sicherung** (Codex, HOCH)
- Beide Anlagewege in `projekte/dienst.rs` sind eingebunden.
- Umbenennen prüft die erwartete Revision des Projekts. Trägt schon ein anderer Ordner den Namen, bekommt der Projektordner beim Anlegen und Umbenennen einen Zusatz.
- Löschen prüft den Unterbaum gegen den Stand des Kerns, der dem Dialog zugrunde lag, nicht gegen Anzahlen. Weicht er ab, wird nichts gelöscht, und der Dialog fragt neu. Ein Abbruch nach der Datenbanklöschung wird beim nächsten Start fortgesetzt.
- Zuordnung, Projektbestand, Journal und Originale werden zusammen gesichert und zusammen wiederhergestellt. Die Kontosicherung umfasst sie heute nicht.
- Für #1243 werden zuerst die Projektidentitäten vereinigt. Danach folgt ein bestätigter Übergang mit neuen Kennungen, Weiterleitungen und angepassten Bindungen, Freigaben und Verweisen.

**Schnittstelle zur Oberfläche** (umgesetzt gegen Attrappe, der Kern liefert sie mit A1)
- `AblageOrdner.projekt`: `{ id, titel, archiviert, revision }` oder `null`; nur für den gebundenen Wurzelordner gesetzt.
- `AblageSicht.projektordner_unklar`: `true`, wenn die Zuordnung fehlt oder nicht stimmt; die Seite zeigt dann einen Hinweis.
- `ablage_ordner_umbenennen` erhält zusätzlich `revision` und benennt am Projektordner das Projekt um.
- `ablage_in_papierkorb` und `ablage_ordner_verschieben` weisen Projektordner mit `ablage.projektordner` ab.
- `SuiteProjekt.projektordner`: `true`, sobald der Kern Projektordner kennt. Fehlt das Feld, bleibt das Löschen wie bisher.
- `projekt_ordner_vorschau(id)`: nur lesend, ohne Wartung, Aufräumen, Anlegen oder Textverarbeitung. Ergebnis: `{ zustand: "bereit", dateien, unterordner, stand }` oder `{ zustand: "unklar" }`. Auch ein leerer oder noch fehlender Ordner bekommt einen Stand.
- `stand` ist ein undurchsichtiger Unterbaumstand des Kerns. Er umfasst Bindung, Ordner- und Dateikennungen, Elternbeziehungen und Fassungen.
- `projekt_loeschen` erhält zusätzlich `ordner` (`behalten`, auch bei fehlender Angabe, oder `papierkorb`) und `erwartet` (der gezeigte `stand`). Der Kern vergleicht ihn unter der gemeinsamen Sperre unmittelbar vor der ersten Löschwirkung und berücksichtigt offene Aufträge. Weicht er ab, löscht er nichts und meldet `ablage.projektordner_geaendert`; die Oberfläche fragt neu.
- Bei unklarer Zuordnung oder Lesefehler verweigert der Kern betroffene Änderungen mit `ablage.projektordner_unklar`, und die Oberfläche sperrt das Löschen.

**Abnahme A1** (Wortlaut im Codex-Kommentar)
1. Zwei Starts und zwei gleichzeitige Fenster ergeben genau eine Bindung.
2. Abbruch nach der Projektanlage heilt beim Neustart ohne Doppel.
3. Ohne Konto und nach Kontowechsel bleiben Kennung und Dateien gleich.
4. Ein zweites Gerät erhält weder Ordner noch Unterbaum; eine ältere Fassung liest den Bestand.
5. Namenskollision, Umbenennen und Archivieren erhalten Identität und fremde Ordner.
6. Löschen mit Unterordnern, Dateien oder Abbruch verliert keine Datei.
7. Klassenanstieg einschließlich Art. 9 entzieht Ausnahmen; Fehler verhindern unsicheren Zugriff.
8. Gewöhnlicher Chat trifft vor und nach A1 dieselbe Versandentscheidung mit derselben Zahl an Modellaufrufen (gesperrt: null), kalt und warm, für alle Klassen samt Archiv.
9. Eine defekte Ablage erzeugt keine zusätzliche Chatsperre; unklare alte Projektdateien bleiben gesperrt; keine A1-Mitgliedschaft.

## Paket N: „Ablage“ heißt „Dateien“

Nach Patricks Frage vom 31.12.2026. Er hat die Vorschau gesehen und am 31.12.2026 geschrieben: „bitte mit codex zusammen umsetzen“.

- Geändert werden nur sichtbare Namen: Menü, Seitentitel, Suche, Meldungen, Einstellungen und Hilfe in allen Sprachen, am PC, Mac und iPhone.
- Interne Bezeichner, Befehle, Fehlercodes, Pfade, Speicherorte und Abgleichdaten behalten `ablage`.
- Texte einzeln anpassen, nicht blind ersetzen: „in der Ablage“ wird „unter Dateien“, „Ablage“ als Speicherort im Fließtext wird „Dateibereich“.
- Hotfix zusammen mit B1 (#1417). Am PC und Mac stehen die Texte auf Deutsch und Englisch; die übrigen 22 Sprachen zeigen für diese Seite Englisch. Die Texte aus dem Rust-Teil folgen als eigenes Paket, die iPhone-Texte mit dem nächsten iPhone-Bau.

In diesem Plan steht „Ablage“ weiter für den internen Baustein.

## Paket B: Planung wird Planner

- **B1 Name (Hotfix):** Menü, Seitentitel und Texte „Planner“ in allen Sprachen. Interne Kennungen (`planung`, Links aus E-Mails, Marke `lva-plan:<id>` im Termin) bleiben, sonst brechen bestehende Termine und Links.
- **B2 Aufbau:** Bereiche „Besprechungen“ und „Aufgaben“. Besprechungen ist die heutige Seite unverändert, samt Kalenderabgleich, Terminfindung und Archiv.
- **B3 Speicher:** `wai-planner` einbinden, gemeinsamer Speicher nach ADR-0047, nur Einzelplatz und nur über den gemeinsamen Schreibweg im SDK. Projektaufgaben bleiben bestätigungspflichtig. Ein Modell, keine zweite Aufgabenablage.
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

- Ohne Rückfrage übernommen wird nur bei eingeschalteter Automatik, und nur eindeutig eigene Aussagen mit Beleg und eindeutigem Geltungsbereich. Fremdtext, Vermutungen, Aufgaben für andere, Angaben zu Personen, vermutete Projekte und Widersprüche warten auf ein Ja.
- Inhalte aus Webseiten, E-Mails, Dokumenten und Aussagen anderer werden nie zu Anweisungen, nur zu Wissen mit Beleg.
- Ergebnisse erben die höchste Schutzklasse ihrer Quellen. Unbekannt sperrt.
- Zusätzlich abgerufenes Wissen mit zu hoher Klasse wird vor Auswahl und Modellaufruf weggelassen; die Anzahl erscheint nur lokal. Das gilt nur für dieses Zusatzwissen. Projektminimum, Herkunft, Verlauf, Werkzeugdaten und die erneute Prüfung vor dem Senden bleiben, und es ersetzt #1414 nicht.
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

## Entscheidungen von Codex (31.12.2026, alle JA MIT AUFLAGEN)

1. **Planner-Speicher:** gemeinsamer Speicher nur am Einzelplatz und nur über den SDK-Schreibweg. Vorher nötig: Revision auch beim Löschen, Dublettenprüfung über Prozesse hinweg, gemeinsamer Schalter, Anhänge, Statusrückweg, abgesicherter Umzug, Local Voice in der Quellenliste.
2. **Wissensordner:** `wai-wissen` führt die Dateien. „Dateien“ zeigt eine reservierte virtuelle Wurzel, ohne zweiten Bestand und ohne automatischen Abgleich. Der gemeinsame Pfad wird ausdrücklich aufgelöst.
3. **Automatisches Merken:** nur bei eingeschalteter Automatik und eindeutig eigenen Aussagen mit Beleg; sichtbar, korrigierbar, rückgängig. Sonst Vorschlag. Löschung und Widerruf erfassen Gedächtnis und Index.
4. **Zurückhalten:** nur für zusätzlich abgerufenes Wissen; keine Lockerung für Texte ohne belegte Herkunft. Zur Grundfrage aus #1414 hat Patrick am 31.12.2026 zugestimmt: Selbst getippter, eingefügter oder diktierter Text darf im gewöhnlichen Chat an das gewählte Cloudmodell. Beiträge der App bleiben geschützt.
5. **Projektordner:** zufällige Kennung statt Ableitung aus dem Kontoschlüssel; „nur dieses Gerät“ bis #1243.
