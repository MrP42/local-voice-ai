# Bekannte Einschränkungen

Ehrliche Liste. Was hier steht, ist nicht implementiert, nicht verifiziert oder prinzipiell
begrenzt — unabhängig davon, wie gut das Gegenteil klingen würde.

## Was „zuverlässig" hier bedeutet — und was nicht

Zugesagt wird genau dies: **eine erfolgreich beendete Aufnahme führt entweder zur vollständigen
Einfügung, oder der vollständige Text bleibt in der Zwischenablage und es erscheint eine
sichtbare Meldung.**

**Nicht** zugesagt wird eine garantierte automatische Texteingabe in jede Windows-Anwendung.
Das ist auf dieser Plattform nicht versprechbar (UIPI, erhöhte Prozesse, uneinheitliches
Verhalten gegenüber `SendInput`), und die Anwendung behauptet es auch nicht.

## Prinzipielle Grenzen der Plattform

| Grenze | Ursache | Umgang |
|---|---|---|
| **Der Hotkey funktioniert nicht, solange ein erhöhtes Fenster den Fokus hat** | Ein Low-Level-Keyboard-Hook in einem nicht erhöhten Prozess erhält keine Tastenereignisse, während ein Fenster höherer Integritätsstufe den Fokus besitzt (UIPI) | **Nicht behebbar ohne Erhöhung.** Es gibt keinen stillen Textverlust — es passiert schlicht nichts, und das Ausbleiben der Aufnahmeanzeige ist sichtbar. Wer dort diktieren will, muss Sprechstift als Administrator starten. Siehe Messung unten. |
| **Einfügen in Fenster mit Administratorrechten schlägt fehl** | Windows UIPI verwirft Eingaben aus Prozessen niedrigerer Integritätsstufe **ohne Fehlermeldung** | Wird **vorab erkannt**: `paste_guard` fragt das Token des Zielprozesses ab und versucht gar nicht erst einzufügen. Text bleibt in der Zwischenablage, Overlay-Meldung erscheint — nativ verifiziert, siehe unten. Behebbar nur über ein UIAccess-Manifest (erzwingt Code-Signatur **und** Installation in Program Files) oder Start als Administrator. Beides ist für v1 bewusst nicht gewählt. |
| **Der Erfolg einer Einfügung ist nicht messbar** | `SendInput` bestätigt nur das Einreihen von Eingaben, nicht die Übernahme durch die Zielanwendung | Alles Beobachtbare *um* den Versuch herum wird geprüft (Zielfenster, Fokus vorher und nachher, Rechtelage, Rücklesen der Zwischenablage). Die Übernahme selbst bleibt unbeobachtbar: **eine Anwendung, die Strg+V ignoriert, sieht für uns aus wie Erfolg.** Der Text steht dann noch im Verlaufsfenster. |
| **Die Zwischenablage lässt sich nicht vollständig wiederherstellen** | Delayed Rendering und OLE-Datenobjekte sind nicht rundreisefähig | Zugesagt werden ausschließlich `CF_UNICODETEXT`, `CF_HTML` und `CF_HDROP`. Exotische Formate gehen verloren. |
| **`RegisterHotKey` liefert kein Key-Up-Ereignis** | Von Windows so vorgesehen. `MOD_KEYUP` existiert nur in der archivierten Windows-CE-Dokumentation und gilt nicht für Desktop-Windows | Push-to-talk läuft über Low-Level-Keyboard-Hooks (`handy-keys`), abgesichert durch mehrere voneinander unabhängige Stopp-Auslöser. |
| **Ein Low-Level-Hook kann still entfernt werden** | Überschreitet er `LowLevelHooksTimeout`, entfernt Windows ihn **ohne jede Benachrichtigung** | Periodisches Neusetzen sowie Neusetzen nach Session-Unlock. |
| **Mikrofon kann still stumm bleiben** | Windows 11 hat einen separaten Schalter für Desktop-App-Mikrofonzugriff. Ist er aus, wird das Gerät weiterhin aufgelistet, liefert aber nur Stille | Erkennung über dauerhaft nahezu null Pegel, dann Verweis auf die Systemeinstellung. |

## Gemessen: Der Hotkey ist gegenüber erhöhten Fenstern blind

**OBSERVED 2026-08-17.** Log-Zuwachs der Anwendung nach genau einem simulierten
Hotkey (`keybd_event`, Strg-links + Windows-links):

| Vordergrundfenster | Log wuchs um |
|---|---|
| Task-Manager (erhöht, verifiziert über `TokenElevation`) | **0 Bytes** — zweimal reproduziert |
| kein erhöhtes Fenster | **8223 Bytes** |

Das ist keine Eigenheit der Simulation, sondern UIPI: Ein Low-Level-Hook in
einem Prozess niedrigerer Integritätsstufe bekommt die Ereignisse nicht.

**Folge für den Vertrag:** In dieser Lage entsteht kein stiller Textverlust,
weil gar keine Aufnahme beginnt oder endet. Der Zweig `TargetElevated` des
Guards ist über den Hotkey deshalb praktisch unerreichbar — erreichbar ist er
über `--toggle-transcription`, und genau so wird er auch getestet.

## Verifiziert: erhöhtes Ziel führt zu Zwischenablage plus Meldung

**OBSERVED 2026-08-17**, Aufnahme per CLI gestartet und gestoppt, Task-Manager
beim Stopp im Vordergrund:

```
paste guard: target=Some(PasteTarget { hwnd: 97263922, pid: 160960 })
             foreground=Some(97263922) self_elevated=false target_elevated=Some(true)
Automatic paste not performed: TargetElevated
Zwischenablage danach: "Der Termin ist am dritten Februar."
```

Kein Einfügeversuch, vollständiges Transkript in der Zwischenablage.

## Der abgesicherte Einfügepfad — was er prüft und was nicht

`paste_guard.rs` + `clipboard::paste_transcript_guarded()`, seit 2026-08-17.

**Geprüft, in dieser Reihenfolge:**

1. Zielfenster wurde beim Stop-Hotkey erfasst (sonst: Fallback `no_target`)
2. Das Vordergrundfenster ist immer noch dasselbe (sonst: `focus_changed`)
3. Der Zielprozess läuft nicht erhöht, während wir es nicht tun (sonst: `target_elevated`) —
   **eine nicht abfragbare Rechtelage gilt als erhöht**, also fail-closed
4. Der Text steht nachweislich in der Zwischenablage; geprüft durch Rücklesen, ein stiller
   Wiederholungsversuch (sonst: `clipboard_unverified`)
5. Genau **ein** Tastendruck — niemals eine Wiederholung, niemals eine zweite Strategie
6. Nach dem Einfügen erneut derselbe Fokus (sonst: `focus_changed_during_paste`)

Erst danach wird die vorherige Zwischenablage wiederhergestellt. Bei jedem Fallback bleibt der
Transkripttext bewusst liegen.

**Nicht geprüft:**

- ob die Zielanwendung den Tastendruck tatsächlich verarbeitet hat
- ob das eingefügte Ergebnis dem Transkript entspricht (kein Rücklesen aus fremden Fenstern)
- Fenster ohne Eingabefeld (z. B. der Explorer): Der Versuch läuft durch, meldet Erfolg, und
  der Text landet nirgends. Er bleibt aber im Verlauf erhalten.

## Live-Injektion des Streams (stream_injection) — funktioniert, abgesichert nach D14

**Der frühere Eintrag „defekt" war überholt und ist am 2026-08-17 durch Messung
widerlegt worden.** Er beschrieb den Stand von Commit `32ee6d3`; beide Ursachen
wurden **danach** behoben, ohne dass jemand nachgemessen hat:

| Symptom | Ursache | behoben in |
|---|---|---|
| `Hi, mein ttttttt ffffffffffff` | `enigo.text()` verliert bei schneller Folge Key-Up-Ereignisse, Windows wiederholt die Taste | `6b9143e` — Fragmente gehen per Ctrl+V raus: zwei Tastenereignisse unabhängig von der Textlänge |
| Kein Text mehr nach der ersten Sprechpause | In transcribe-cpp normalisiert `rebuild_streaming_result_text` Leerzeichen, `token_prefix_raw_bytes` vergleicht dagegen ungetrimmte Token — die Präfixberechnung fror an der ersten Satzgrenze ein | `d223fa8` |

**Verifiziert 2026-08-17** mit Nemotron Streaming 3.5 (Q8_0, SHA-256 gegen den
Katalog geprüft). Der Text wurde jeweils **vor** dem Stopp aus Notepad
zurückgelesen:

| Fixture | Bereits während der Aufnahme im Dokument |
|---|---|
| Normalsatz | „Guten Tag. Dies ist ein Test der lokalen Spracherkennung. Der Termin ist am dritten Februar um vierzehn Uhr dreißig" |
| Drei Absätze mit Pausen | vollständig, alle drei Zeilen |
| Umlaute | „Der ältere Herr aus der Straße hatte großen Ärger mit seinen Fußballschuhen und trank Glühwein in Köln" |

Keine Zeichenwiederholung, keine Duplikate; nach dem Stopp wächst der Text
höchstens um den Rest (etwa den Schlusspunkt) und wird nicht erneut eingefügt.

Die Funktion ist deshalb ein normaler Schalter und nicht mehr zusätzlich
hinter `experimental_enabled` gesperrt. Seit Einstellungsschema 6 (05.11.2026)
ist sie **standardmäßig an**; bestehende Installationen wurden einmalig
umgestellt. Vorher stand der Text bei Neuinstallationen nur in der Vorschau
über der Diktat-Animation und kam erst nach dem Stopp ins Textfeld.

### Fokus- und Rechteprüfung je Fragment (seit D14, Issue #9)

Jedes Fragment geht vor dem Ctrl+V durch denselben Guard wie der Batch-Pfad
(`paste_session.rs`, unabhängig vom Refinement): Zielfenster ist das Fenster beim
ersten Fragment; wechselt der Fokus, ist das Ziel erhöht oder schlägt ein Einfügen fehl,
wird dieses und jedes weitere Fragment **gepuffert statt getippt**. Am Ende erscheint
**ein** Hinweis; der noch nicht eingefügte Rest liegt in der Zwischenablage (oder wird,
falls der Nutzer ins Zielfenster zurückkehrte, dort abgesichert eingefügt). Das
Transkript im Verlauf bleibt vollständig.

Was bleibt:

- **Ein Fragment, dessen Einfügen genau beim Fokuswechsel läuft,** kann im alten oder im
  neuen Fenster angekommen sein. Der Guard erkennt es nachträglich, meldet es
  (`focus_changed_during_paste`) und legt es in die Zwischenablage — **nicht** erneut
  einfügen, sonst droht Doppelung; ob es schon im Zielfenster steht, muss der Nutzer prüfen.
- Der Guard kann nicht beobachten, ob die Zielanwendung Strg+V verarbeitet hat (wie beim
  Batch-Pfad).
- Das Verhalten ist mit simuliertem Desktop getestet; eine Messung am echten Fenstersystem
  und die Abnahme am Installer stehen aus.

### Modellabhängigkeit

Streaming braucht ein Modell mit `capabilities.streaming`. Für Deutsch bietet der
Katalog nur **Nemotron Streaming 3.5** (0,6 B) und **Voxtral Mini 4B Realtime**.
Der stabile Standard Parakeet V3 meldet `supports_streaming: false` und öffnet gar
keinen Stream — dort bleibt der Schalter wirkungslos.

Nemotron normalisiert gesprochene Zahlen **nicht**: „dritten Februar" statt
„3. Februar", „vierzehn Uhr dreißig" statt „14.30 Uhr". Parakeet tut das. Wer
normalisierte Zahlen braucht, verliert sie mit Streaming.

## Datenschutz: Transkripte in Logdateien

Bis 2026-08-17 schrieb STREAMDIAG bei `debug_mode: true` vollständige Transkripte
im Klartext nach `handy.log` — im vorgefundenen Log standen 264 solcher Zeilen mit
Diktatinhalten des Nutzers.

Seither gilt: **kein Klartext**, seit lva#1356 auch nicht in Debug-Builds. Es loggen STREAMDIAG,
der Segmenter, der Abschlusslog der Transkription, das Transkriptionsergebnis und
die Refinement-Ablehnung ausschließlich Längen und Gate-Namen, unabhängig von
`debug_mode`.

**Der erste Anlauf war unvollständig, und das ist der lehrreiche Teil.** Nach der
ersten Runde galt die Sache als erledigt — der Beleg war eine Suche nach den
bekannten Formatzeichenketten im Binary, und die war grün. Der Dauerlauf über 100
Diktate stellte dann 47 vollständige Diktate im Log sicher: `info!("Transcription
result: {}", …)` war beim Quelltext-Audit schlicht nicht aufgefallen, weil das
Suchmuster sie nicht traf.

Konsequenz: Es gibt jetzt ein Testszenario `log-privacy`, das **nach einem echten
Diktat im echten Log** nach den gesprochenen Wörtern sucht. Ein Quelltext-Audit
findet nur, woran man denkt; eine Messung findet auch das Übersehene.

Nicht davon erfasst und weiterhin im Klartext gespeichert — bewusst, weil es die
Kernfunktion ist:

- `history.db` (Verlaufsdatenbank, Transkripte im Klartext)
- die WAV-Aufnahmen unter `%APPDATA%\de.wolffappliedai.localvoiceai\recordings`

Beides ist die vom Nutzer gewollte Verlaufsfunktion und unterliegt der
Aufbewahrungseinstellung, nicht dem Logging.

**Alte Logdateien: Die App fragt und erinnert** (lva#1356, lva#1412). `handy.log` früherer Versionen und Kopien davon
können getippte Diktate im Klartext enthalten, auch im Ordner der früheren Kennung „Sprechstift“. Ausgaben der KI- und
Stimmserver (`llm\server.log`, `llm\embed-server.log`, jeweils mit `.crash.log`, und `fish-speech-start.log`) erfasst die App
ebenfalls. Beim Start zeigt sie die Dateien mit drei Antworten: ausgewählte löschen (der Kern fragt in einem eigenen Systemfenster nach), bewusst
behalten, später entscheiden. Schließen zählt als „Später“, nach sieben Tagen fragt sie erneut, bis dahin bleibt ein
Hinweis über dem Inhalt stehen. Verwalten lässt es sich unter „Einstellungen ▸ Allgemein“ beim Log-Verzeichnis. Grenzen:

- Ohne Bestätigung löscht, verschiebt oder ändert die App keine dieser Dateien. Wer nicht entscheidet, behält den Klartext.
- Nur anzeigen kann sie Dateien, die sie nicht sicher zuordnen kann: Verweise, Hardlinks, Zusatzströme (auch die Markierung
  „aus dem Internet“), reine Cloud-Dateien, unbekannte Namen, Inhalt ohne Kopfzeile der App, Dateien auf Netzlaufwerken und alle
  Ausgaben der KI- und Stimmserver, weil deren Inhalt auch ein anderes Programm geschrieben haben kann.
- Auf macOS und Linux löscht die App gar nicht selbst, weil sich dort der Pfad bis zum Löschen austauschen ließe.
- In umgeleitete Ordner (Verweis, Junction) sieht sie nicht hinein und meldet das.
- Der einmalige Umzug der Daten von „Sprechstift“ benennt den ganzen alten Datenordner um, samt alter Protokolle. Ihr
  Inhalt bleibt gleich, danach fragt die App auch zu ihnen. Ist ein alter Ordner umgeleitet, nicht prüfbar oder in
  Benutzung und fehlt der neue, startet die App nicht, verschiebt keinen weiteren Ordner und sagt, was zu tun ist.
- Jedes Benutzerkonto und jede portable Installation wird beim eigenen Start geprüft, nicht von einem anderen Konto aus.
- Löschen ist ein normales Löschen. Auf SSDs, in Schattenkopien und Datensicherungen kann der Text weiter vorhanden sein.
- Entscheidungen, Dateifassung, Zeitpunkt, Fehler und Ergebnis stehen ohne Inhalte in
  `%LOCALAPPDATA%\de.wolffappliedai.localvoiceai\altprotokolle\entscheidungen.jsonl`. Ohne diesen Nachweis löscht die App nichts.

`scripts/check-old-log.ps1` findet alte Dateien ebenfalls.
Neue Einträge stehen unter `%LOCALAPPDATA%\de.wolffappliedai.localvoiceai\logs\`, eine Datei
`local-voice-<Zeit>-<Prozess>.log` je Programmstart: höchstens 4 MB je Start und 50 MB zusammen. Danach stoppt das
Protokoll mit einer Meldung.

**Eigene Protokolle räumt die App unter Windows auf** (lva#1356), und zwar vor jedem neuen Lauf. Es bleiben je fünf:

- **abgeschlossene Läufe:** der jüngste, der jüngste richtige (ab 4.000 Bytes), bis zu drei mit Fehlern, dann weitere
  richtige vor Kurzstarts;
- **unvollständige Läufe** (Absturz, hartes Ende, Grenze erreicht, Einträge verloren): der jüngste, bis zu drei mit Fehlern,
  dann nach Alter. Ein solcher Lauf geht frühestens, wenn ihn ein zweiter Start unverändert vorfindet.

Grenzen:

- Gelöscht wird nur, was im versiegelten Register `logs\laeufe.jsonl` steht, seither unverändert ist und kein Prozess mehr
  offen hält. Der Schlüssel liegt verschlüsselt im Ordner `secrets` der App-Daten.
- Kopien, umbenannte oder geänderte Dateien, Dateien mit zweitem Namen oder Zusatzstrom und Protokolle von Versionen ohne
  Register bleiben liegen. Die App weist je Datei einmal darauf hin, sobald es mehr als fünf Protokolle sind.
- Fehlt das Register, ist es beschädigt oder passt der Schlüssel nicht (anderes Konto, zurückgespielte Sicherung), bleiben
  alle bisherigen Protokolle für immer liegen. Ein beschädigtes Register heißt danach `laeufe.defekt.jsonl`.
- Lässt sich der Schlüssel nicht lesen, räumt die App nicht mehr auf und weist bei mehr als fünf Protokollen bei jedem Start
  darauf hin. Dann gilt nur die Grenze von 50 MB.
- Das schützt nicht vor einem Programm, das im selben Benutzerkonto läuft und den Schlüssel selbst entschlüsselt.
- Auf macOS und Linux löscht die App nichts. Dort gilt nur die Grenze von 50 MB.

**Achtung bei einem Rückfall auf 0.31.35 oder älter:** Diese Versionen schreiben auf der Stufe Debug wieder getippte
Diktate im Klartext in `handy.log`.

## Besprechungen (Stand 2026-09-29)

Grenzen der Besprechungsfunktion (Goal #59, Anleitung in [BESPRECHUNGEN.md](BESPRECHUNGEN.md)).
Zahlen stammen aus den Messläufen im Branch, Belege in `koordination/granola-besprechungen/`
(GOAL.md, BEFUNDE.md) und `docs/m2-evidence/bench.md`.

| Grenze | Stand | Umgang |
|---|---|---|
| **Sprechertrennung: AMI-DER 15,19 %** | Auf dem AMI-Prüfteil (ES2004a, IS1009a) liegt der DER knapp über der Zielmarke von 15 %; die Entwicklungsstücke kommen auf 14,72 %. Patrick wertet das Ziel als erfüllt (B7), es wurde bewusst nicht nachgetunt. | Sprecher lassen sich im Transkript benennen, zusammenführen und einzeln umhängen. Nemotron-3 (bis 8 Sprecher, im Spike 14,0 %) ist ein Folge-Goal. |
| **Höchstens vier Sprecher je Kanal** | Sortformer 4spk vergibt Labels in Ankunftsreihenfolge. | Mehr Personen lassen sich nicht trennen; Segmente von Hand umhängen. |
| **Deutsche Echtaufnahme für die Diarisierung fehlt** | Die 0,94 % DER auf Deutsch stammen aus synthetischen Szenen (SAPI-Stimmen). Eine echte Aufnahme mit 3 bis 5 Personen folgt (E23). | Bis dahin keine belastbare Zahl für echte deutsche Mehrsprecher-Besprechungen. |
| **Wiedererkennen per Stimmprofil fehlt** | Paket P3d ist nicht enthalten; Sprecher werden je Besprechung neu benannt. | Namen überstehen nur die Neu-Transkription derselben Besprechung. |
| **Echo-Test mit echtem Lautsprecher steht aus** | Die Echo-Unterdrückung ist an einer Fixture gemessen (Gegenseiten-Anteil im Ich-Transkript 0,00 mit, 0,565 ohne AEC). Ein Test mit Lautsprecher und Raum folgt in der Abnahme. | Mit Kopfhörer ist das Problem gegenstandslos; sonst Transkript prüfen. |
| **Kalender nur per ICS-Adresse** | Google, Outlook, iCloud und Nextcloud über den veröffentlichten Link. Die Anbindung über Microsoft Graph folgt; die Client-ID trägt der Nutzer später in den Einstellungen ein (E14). | Veröffentlichte Outlook-Kalender aktualisieren sich beim Anbieter mit Verzögerung von Stunden. Ohne „Alle Details“ fehlen die Teilnehmenden. |
| **Personen und Vorbereitungs-Brief fehlen** | Pakete P5d und P5e sind nicht enthalten (Personenliste, Kurzbrief vor dem Termin). | Suche und Chat nach Namen funktionieren über das Transkript. |
| **Erkennung laufender Besprechungen nur Windows, nur Hinweis** | Liest das Nutzungsprotokoll des Mikrofons (Registry), nie das Mikrofon selbst; startet nie eine Aufnahme. | Auf anderen Systemen erscheint der Punkt als „nicht verfügbar“. |
| **MCP-Server nicht enthalten** | Paket P6e (lokal, stdio, nur lesend, standardmäßig aus) war beim Schreiben dieser Zeilen noch in Arbeit. | [BESPRECHUNGEN.md](BESPRECHUNGEN.md#mcp-in-arbeit) nach dem Einbau anpassen. |
| **Live-Transkript ist keine Endfassung** | Live: Parakeet v3, WER 7,86 % auf FLEURS-de (ONNX); die Umstellung auf die GGUF-Fassung (5,5 %) ist in Arbeit (P2g). Enddurchlauf: Qwen3-ASR 1,7B 4,17 %, Whisper large-v3 4,65 %. Gemessen an gelesener Sprache, nicht an spontaner Besprechung. | Der Enddurchlauf ersetzt das Live-Transkript. Ohne GPU dauert er lang (Qwen3-ASR auf der CPU rund 14 Minuten je Stunde Aufnahme); dann kann „Aus“ sinnvoller sein. |
| **Übersetzung prüft nur Zahlen, Namen und Satzanzahl** | Die Treueprüfung je Satz vergleicht Ziffern (Format-unabhängig), Eigennamen (Großschreibung mitten im Satz, Sprecher, Teilnehmende; im Deutschen nur Abkürzungen) und die Zahl der Sätze. Zahlwörter („zwölf“), umformulierte Zahlen („halb acht“ → „7:30“ wird markiert) und Sinnfehler erkennt sie nicht. Ein Segment aus der Spracherkennung kann mehrere Sätze enthalten (Whisper bis 25 s); dann gilt die Prüfung für das ganze Segment. | Markierte Sätze im Vergleich prüfen; die Übersetzung ist eine Fassung, nie das Original. |
| **KI-Qualität hängt vom lokalen Modell ab** | Der lokale Kontext beträgt 8192 Token, lange Besprechungen laufen daher in Teilschritten. Chat-Eval: 24 Fragen über 5 synthetische Besprechungen, Gemma 4 E4B 100 %; keine Messung an echten Besprechungen. | Einträge „ohne Beleg“ sind markiert. Während einer Aufnahme antwortet der Chat mit lokalem Modell nur auf einem GPU-Backend, damit die Live-Verarbeitung nicht stockt. |
| **PDF-Export nur Windows** | Das PDF entsteht über ein verstecktes WebView2-Fenster. | Ausweg: als HTML speichern und im Browser drucken. |
| **Follow-up-Mail als .eml** | Outlook (klassisch) öffnet die Datei als Entwurf; das neue Outlook und Thunderbird eventuell nur zum Lesen. | „Kopieren“ oder „Im Mailprogramm öffnen“ nutzen. |
| **System-Audio nur unter Windows** | Auf dem Mac läuft die Aufnahme nur über das Mikrofon; die Echo-Unterdrückung braucht den Windows-Systemton, die Erkennung das Windows-Nutzungsprotokoll. | Nicht angegangen; macOS soll nur nicht brechen. |
| **Offline-Nachweis steht aus** | Der Besprechungspfad ist so gebaut, dass Netz nur für Modell-Downloads, ICS-Abruf und einen bewusst gewählten externen Anbieter nötig ist. Die Messung mit Aufzeichnung der Verbindungen (QG5) ist noch nicht gelaufen. | Siehe auch „Noch nicht implementiert“. |

**Lizenzhinweise.** Die Danksagungen unter Info nennen die neuen Modelle und Bibliotheken mit Lizenz, die
vollständige Liste steht in [m2-evidence/ATTRIBUTION.md](m2-evidence/ATTRIBUTION.md). Sortformer steht unter
der NVIDIA Open Model License und wird geladen, nicht mitgeliefert. Im ASR-Katalog liegt seit früher ein
Modell mit CC-BY-NC-4.0 (Canary 1B); es ist nicht vorgewählt und wird nicht für Besprechungen empfohlen.
Unter den Piper-Stimmen sind seit K1 Lessac (Blizzard-2013-Forschungslizenz), Ryan (CC-BY-NC-SA-4.0) und die
davon abgeleiteten Thorsten, Kerstin, Amy, Alan und Alba als „nur nicht-kommerziell“ gekennzeichnet. Beim
Einrichten der Piper-Laufzeit legt die App den espeak-ng-Lizenztext (GPL-3.0-or-later) in deren Ordner.

## Folien-OCR, Workflows und Integrationen (Stand 2026-10-01)

Bekannte Grenzen aus dem Goal „Issues-Abschluss“ (#70), Belege im
Spike-Bericht `koordination/bild-video/spike/spike-bericht.md`.

| Grenze | Stand | Umgang |
|---|---|---|
| **OCR liest „§“ und Tabellen schwach** | Die Folientexterkennung nutzt die Windows-Texterkennung (`Windows.Media.Ocr`, de-DE und en-US). Im Spike verwechselte sie „§ 3“ mit „5 3“ und „27 %“ mit „270/0“, las Tabellen spaltenweise und ließ Zellen fallen (Zahlentreue 47 von 60). Eine genauere Erkennung (RapidOCR, Bildanalyse mit Gemma) ist nicht eingebaut. | Zahlen, Paragrafen und Tabellen aus Folien im Protokoll gegen das Bild prüfen; Fließtext und Überschriften sind belastbar. |
| **Englische Oberfläche zeigt deutsche Meldungen des Programmkerns** | Fehler- und Hinweistexte, die der Rust-Teil selbst formuliert (Workflows, Integrationen: etwa „Der Webhook muss https verwenden“, Läufe und Protokoll), sind deutsch und werden nicht übersetzt. Nur Meldungen mit festem Code (`integrations.errors.*`, `integrations.test.*`) erscheinen in der Sprache der Oberfläche. | Kein Datenverlust, nur Sprachmischung; Eine Übersetzung der Meldungen des Programmkerns steht aus. |
| **Toast-Meldungen nur im Installer geprüft** | Hinweise als Toast sind am echten Fenster nur im Installer-Build abgenommen; die Playwright-Tests prüfen sie gegen die Tauri-Attrappe (`[data-sonner-toast]`). | Bei Änderungen an Toasts den Installer-Build ansehen. |
| **Ein Webhook wird nie durch Senden getestet** | „Verbindung testen“ gibt es für Webhooks bewusst nicht, weil jeder Test den Ablauf in n8n wirklich auslösen würde. Die Adresse wird beim Eintragen auf Form (https, http nur auf diesem Rechner) geprüft, ob sie ankommt, zeigt erst der erste Lauf im Protokoll. | Ablauf in n8n zuerst mit einem harmlosen Schritt anlegen. |

## Segment-Modus (segment_injection) — abgesichert nach D14

Standardmäßig aus. Seit 2026-10-01 (Issue #3) geht jeder Satz durch denselben Guard wie die
Live-Injektion (`paste_session.rs`) und danach durch `paste_transcript_guarded`; der alte,
ungeschützte Pfad `clipboard::paste` wird hier nicht mehr benutzt. Weicht etwas ab (Fokus
gewechselt, Ziel erhöht, Einfügen fehlgeschlagen), werden die folgenden Sätze weiter
transkribiert und im Verlauf gespeichert, aber **nicht mehr eingefügt**. Am Ende erscheint
**ein** Hinweis, der noch nicht eingefügte Rest liegt in der Zwischenablage.

Was bleibt: Jeder Satz wird einzeln transkribiert (weniger Kontext, schwächere Zeichensetzung
als im Batch-Pfad). Ein Abbruch (Esc) verwirft auch den gepufferten Rest. Abnahme am echten
Fenstersystem steht aus.

## Noch nicht implementiert (Stand 2026-08-17)

- Abnahme gegen Browser-Textfeld, Microsoft Word und VS Code. Verifiziert ist bisher
  **Notepad** (UI-Automation-Rücklesung), der Explorer als Fenster ohne Eingabefeld und
  ein erhöhter Task-Manager.
- Regelbasierte Nachbearbeitung, Wörterbuch, Snippets, Formatierungsprofile
- Windows-Installer, SBOM, Third-Party-Notices (die Danksagungen unter Info und `m2-evidence/ATTRIBUTION.md` nennen seit dem 29.09.2026 die für Besprechungen hinzugekommenen Modelle und Bibliotheken; eine vollständige, maschinell erzeugte Liste aller Abhängigkeiten gibt es weiter nicht)
- Benchmarks über die eine gemessene Transkription hinaus
- Offline-Test mit Aufzeichnung der Netzwerkverbindungen

## Bewusst nicht umgesetzt

- **Kein Provider für die Claude-Code-CLI oder die Codex-CLI.** Anthropic untersagt es
  ausdrücklich, Anfragen über Abo-Anmeldedaten durch Dritt-Software zu leiten; OpenAIs Terms
  waren nicht abrufbar (HTTP 403 auf drei URLs). Siehe `DECISIONS.md` D3. Der generische
  OpenAI-kompatible Client erreicht beide Anbieter auf dem erlaubten Weg per nutzereigenem
  API-Schlüssel.
- **Der Direkt-Export nach mp3/opus (`tts_synthesize_to_file`) wird nicht auf gleiche
  Lautheit gezogen.** Der Fish-Server encodiert dort selbst, und die fertige mp3 ließe sich
  nur durch erneutes Decodieren und Encodieren pegeln. Vorlesen, WAV-Export und die
  Referenzaufnahmen sind auf -20 LUFS ausgeglichen (ITU-R BS.1770-4), dieser eine Pfad nicht.
- **Kein Benutzerkonto, keine Telemetrie, kein Update-Server.**
- **Keine automatische LLM-Nachbearbeitung im Standardpfad.** Die Refinement-Stufe
  (`refine_enabled`) ist standardmäßig aus. Seit Issue #5 gibt es sie als **optionalen
  Schalter** (Einstellungen → Diktat → Ausgabe: „Live-Text nachträglich mit Ollama glätten"),
  der nur erscheint, solange die Live-Einfügung (`stream_injection`) an ist. Real gegen ein
  laufendes Ollama geprüft (Modell qwen3:0.6b, privater Dienst): ein Satz kommt als Kandidat
  zurück; wird der Dienst mitten im Diktat beendet, liefert der nächste Satz nach unter 1 s
  `None`, der Originaltext bleibt stehen. Offen bleibt die Ende-zu-Ende-Abnahme des
  Ersetzens in einer Zielanwendung (Notepad, Browser, Word): nicht Teil dieser Prüfung.

## Unsicherheiten, die noch gemessen werden müssen

- Vulkan gegen CPU auf dieser Hardware. **Es existiert kein publizierter Benchmark** dazu, und
  die gemessenen 392 ms Inferenz auf reiner CPU stellen den praktischen Nutzen einer
  GPU-Beschleunigung für Diktatlängen ohnehin infrage.
- Deutsche Interpunktions- und Großschreibqualität über den einen Testsatz hinaus. Gängige
  WER-Benchmarks entfernen Interpunktion vor der Wertung und sagen darüber nichts aus.
- Verhalten der Injektion in Terminals, Electron-Anwendungen und über RDP.
- Ob die 150-ms-Untergrenze nach dem Einfügen für langsame Zielanwendungen (Word beim
  Kaltstart, Electron) ausreicht, bevor die Zwischenablage zurückgesetzt wird.

- Besprechungen, Protokoll: rechnet seit P1k (B12) wie die KI-Notizen in Token-Blöcken mit Halbieren; was auch als Viertel nicht auswertbar ist, steht als Hinweis im Protokoll und als Warnung im Reiter statt still zu fehlen. Das Protokoll folgt der Vorlage der Besprechung („Automatisch (nach Inhalt)“ wählt sie anhand eines kurzen Auszugs, „Allgemein“ bei Unsicherheit); Protokolle von vor P1k behalten ihr altes Format. Mit Qwen3.5-9B dauern KI-Notizen einer Stunde rund 3 min, mit Gemma 4 E4B rund 2,5 min nach Stopp.
- Sprechertrennung: Sehr ähnlich klingende Stimmen (z. B. drei TTS-Stimmen mit fast gleicher Tonhöhe) werden zu einem Sprecher zusammengelegt; Test mit dem Hörspiel „Emilia, Sofie und Mara“: 4 von 7 Stimmen erkannt, DER 33,8 %. Deutlich verschiedene Stimmen werden zuverlässig getrennt. Sprecher lassen sich von Hand korrigieren; eine Nachtrennung per Stimmprofil folgt.

## Suite-Projekte und Recherche

- **Solo-Grenze:** Local Voice AI kennt keine Mehrbenutzer-Anmeldung. Der lokale Benutzer wird als
  `lokaler_principal` mit der Rolle Admin geführt. Damit darf er die SearXNG-Adresse setzen und
  Projekte verknüpfen. Eine Trennung von Rollen (Admin, Mitglied) gibt es erst mit der Suite-Anmeldung;
  die Prüfungen im Backend (Web-Freigabe am Projekt, Freigabe oberhalb PERSONAL, Adressprüfung) laufen
  schon heute serverseitig und gelten dann unverändert.
- **Sprachen:** Die neuen Texte der Projekt- und Recherche-Oberfläche liegen auf Deutsch und Englisch vor;
  in den übrigen Sprachen erscheint Englisch.
- **Nur im Projekt suchen:** Das Backend kennt die Entscheidung „nur im Projekt“, die Oberfläche bietet
  sie noch nicht an.
