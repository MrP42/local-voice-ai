# I3/E7 PR B: Terminübernahme (nur Logik)

## Auftrag und Umsetzungsschritte

Aufbau auf PR A (`1138-calendar-logic.md`), ohne neue sichtbare UI, Commit,
Branchwechsel oder Testausführung. Swift 6; ausschließlich synthetische Tests.

1. Tests für Übernahme, zweckgetrennte Prompts, Widerruf, lokale Persistenz und
   Archivgrenze sowie den ausschließlich explizit gefüllten Vorschlagsstand anlegen.
2. VoiceCore: widerrufbarer Sitzungskontext, Herkunft und Archivprojektion;
   Vorschläge aus einem flüchtigen Zwischenstand.
3. LiveMeetingModel/SessionStore, bestehendes Einwilligungsblatt und
   LiveSummarizer verdrahten; Archivimport über die bereinigte Projektion.
4. Python-Verträge mit Gegenproben im Speicher ergänzen; Quellenliste und nur
   bei deren Änderung das Projekt regenerieren. Abschließend statisch sichten.

## Entscheidungen

Separate, widerrufbare Projektionen aus dem gewählten Termin sind verbindlich.
Ein gemeinsamer Gesprächs-/Modellkontext würde die Freigabegrenze aufheben.
Ein automatisches Nachladen würde den Kalender beim Start berühren. Beides
scheidet aus. Die folgenden Regeln sind Implementierungsentscheidungen aus
dem Auftrag, keine zusätzliche globale Einwilligung.

- Gesprächsfreigabe erlaubt lokale Sicherung der ausgewählten Felder in
  `sitzung.json`, einschließlich Herkunft. Rohereignis, Kalender-ID und
  Modellfreigaben bleiben ausschließlich im Speicher. `appointment_id` ist eine
  zufällige lokale Übernahme-ID, keine EventKit-ID oder Planungs-Sync-ID.
- **Archivgrenze:** Kalenderfelder werden beim Abschluss und Wiederanlauf
  entfernt. Ein mit Kalenderkontext möglicherweise beeinflusster Live-Stand
  wird vollständig entfernt, weil seine einzelnen Formulierungen nicht sicher
  entmischt werden können. Audio, eigenständiges Transkript, manuelle Notizen,
  Merker und Einwilligungsnachweis bleiben erhalten. Im Archiv steht nur ein
  inhaltsfreier Herkunftsmerker. Dadurch gelangen Kalenderinhalte weder über
  Besprechungsexport/Assistent/Modellanfragen noch über künftigen Gesprächs-Sync
  nach außen. Der vorhandene LibrarySync transportiert Bücher/Fortschritt,
  AblageSync lädt Ablageinhalte; beide erhalten keine Kalenderdaten. Ein
  Planungsabgleich wird in PR B nicht eingeführt.
- Modellwiderruf entfernt alle kalenderbeeinflussten Stand-Kontexte und bricht
  den laufenden Takt ab; eine Revisionsprüfung verwirft späte Antworten. Die
  neue lokale Sicherung ersetzt den vorherigen Stand seriell. Bereits gesendete
  Eingaben können nicht zurückgerufen werden. Das Systemmodell arbeitet lokal.
  Modellwiderruf allein entfernt keine weiterhin fürs Gespräch freigegebenen
  Felder; Gesprächswiderruf entfernt diese auch aus der lokalen Sicherung.
- Kalendernamen gehen in den Startzustand, aber **nicht** in den Whisper-Prompt:
  der langlebige STT-Kontext kann nicht feldweise widerrufen werden. Nur separat
  eingegebene Namen dürfen bei Aufnahmen ohne Terminübernahme dort wie bisher
  verwendet werden. Bei Terminübernahme bleibt dieser Hinweis vollständig leer.
- Vorschläge: nur nach explizitem Laden durch eine Nutzeraktion, flüchtig,
  maximal 15 Minuten alt, bei rückwärts laufender Uhr ungültig. Fenster
  `[Beginn − 10 Minuten, Ende + 15 Minuten)`, untere Grenze inklusive, obere
  exklusive. Ganztägige und ungültige Termine sind ausgeschlossen. Sortierung
  nach Abstand zum Beginn, dann ID; keine automatische Auswahl/Übernahme.
  Start/Erscheinen können ausschließlich diesen Speicher abfragen; sie erzeugen
  keinen Reader und berühren EventKit nicht. Bei Aktivierung wird der Zwischenstand
  vorsorglich verworfen, ohne die Systemberechtigung abzufragen. Auch Ablauf,
  Zeitrücksprung und fehlgeschlagenes Neuladen verwerfen den Zwischenstand.

## UI-Schnittstelle

Alle folgenden Aufrufe auf `@MainActor`. Keine neue View und keine neuen Controls
sind Bestandteil dieses PRs. Das bestehende Einwilligungsblatt hat lediglich
einen Initialwert für seinen Titelzustand erhalten.

```swift
let owner = MeetingLibrary.shared.liveMeeting

// NUR im Handler einer bewussten Ladeaktion im künftigen Termine-Blatt:
// Der Reader/Adapter wird dort angelegt, nicht im App-/Sitzungshalter.
try owner.calendarSuggestions.loadFromUserAction(reader: reader, in: window, drafts: ownDrafts)

// Aufnahme-Kapsel: reine Speicherabfrage; niemals dabei nachladen.
let proposals = owner.calendarSuggestions.suggestions(at: Date())

// Nach Auswahl UND ausdrücklichen Feldfreigaben (Standard weiterhin alles aus):
owner.presentCalendarMeeting(selectedEvent, permissions: permissions)
// model.title enthält den Gesprächstitel. Das vorhandene Einwilligungsblatt
// übernimmt ihn in seinen State; Aufnahme startet erst nach dessen Bestätigung.
// Der bestehende Startaufruf reicht model.calendarParticipantNames an
// start(title:consent:participantNames:) weiter. Agenda erhält appointment_id.

// Feldänderungen/Widerruf WÄHREND der Sitzung, inklusive Teilwiderruf:
permissions.model = CalendarFieldPermissions()
try await owner.model?.updateCalendarPermissions(permissions)

// Auch Gesprächsfelder widerrufen (entfernt die zugehörigen lokalen Werte):
permissions.conversation = CalendarFieldPermissions()
try await owner.model?.updateCalendarPermissions(permissions)

// Auswahl/Blattkopien bei Kalenderänderung oder Berechtigungswiderruf verwerfen:
owner.calendarSuggestions.invalidate()
```

`prepareCalendarMeeting(_:permissions:)` setzt Auswahl/Freigaben nur in `.idle`;
der Halter öffnet keine zweite laufende Aufnahme. Eine neue Auswahl erzeugt eine
neue lokale ID und startet mit einem frischen Stand. Die Freigaben gelten genau
für diese Auswahl/Sitzung und werden weder aus EventKit-Rechten noch aus
`ConsentRecord.scopes` abgeleitet. `ConsentRecord` bleibt unverändert: die
bestehende Aufnahme-/Transkriptions-/KI-Einwilligung ist weiterhin zusätzlich
erforderlich. Die Modellfelder alleine erlauben keine Anfrage.

`CalendarMeetingTakeover` hält Rohereignis, Freigaben und Revision nur im Speicher.
`conversationFields` und `modelFields` werden immer neu projiziert. Der Prompt
akzeptiert ausschließlich den getrennten Typ `CalendarModelContext`; diesen
kann nur die Implementierung aus `modelFields` erzeugen. Termindaten werden als
unbestätigte Daten, niemals als Transkriptbelege eingefügt und auf 1200 Zeichen
begrenzt; das bestehende Tokenbudget misst danach den vollständigen Prompt.
Die V1-Standprojektion enthält keine lokale StandAgenda. Kein Kontext wird in
einer dauerhaften LanguageModelSession gehalten (weiterhin frische Session je
Takt). Vor Versand nach dem Inferenz-Gate und vor Ergebnisübernahme wird die
Kalenderrevision erneut geprüft.

`updateCalendarPermissions` wirkt im Speicher vor seinem ersten `await` und
sichert dann die neue Fassung. Der UI-Thread soll den Aufruf abwarten und einen
Speicherfehler anzeigen. Bei einem Schreibfehler bleibt die Freigabe im Speicher
widerrufen und die Aufnahme pausiert; eine zuvor geschriebene Datei lässt sich
bei einem defekten/vollen Datenträger nicht zuverlässig überschreiben. Nach
erfolgreicher Sicherung können ältere wartende Revisionen den Widerruf nicht
überholen. Der Sitzungswriter schreibt weiterhin atomar und seriell.

Herkunft bleibt bei einem im Einwilligungsblatt bearbeiteten Kalendertitel
konservativ erhalten. Spätere Änderungen der Kalenderfreigaben projizieren den
Titel neu aus dem Termin; bei Widerruf wird er geleert. Bei Archivierung wird
auch der bearbeitete Titel entfernt. Eigenständige Titel einer Aufnahme ohne
Kalendertitel-Freigabe bleiben davon unberührt.

## Prüfung und offene Punkte

- Angelegt: `VoiceCore/Tests/VoiceCoreTests/CalendarTakeoverTests.swift` mit
  Fake-Store, Prompt-Erfassung, verzögertem Modell-Gate und Fake-Persistenz.
  Abgedeckt sind Standardverweigerung, alle fünf Feldgates, Teilwiderruf,
  Widerruf vor Versand und während einer Antwort, lokale Sicherung und
  Wiederanlauf-/Archivprojektion, Zeitfenstergrenzen, Verfall und Start ohne Lesen.
- Angelegt: `scripts/test_calendar_takeover_contracts.py` mit Gegenproben im
  Speicher für Gesprächsfelder im Prompt, fehlenden Widerruf/Revisionsschutz,
  Kalenderlesen im Startpfad und Persistenz/Archivierung ohne Herkunftsschutz.
  Diese Quellenverträge sind Stolperdrähte, kein Beweis des Laufzeitverhaltens.
- Ausgeführt: Projektgenerator wegen neuer Produktionsquelle; Python-Dateien
  ausschließlich per AST auf Syntax gelesen, Diff statisch gesichtet.
- **Nicht ausgeführt:** Swift-/Python-Tests, Swift-/Xcode-Build. Swift ist in
  dieser Windows-Arbeitskopie nicht verfügbar. Swift-6-Kompilierung und sämtliche
  Testläufe bleiben als Mac-Prüfung offen. Der bestehende Xcode-Generator setzt
  weiterhin Swift 5; VoiceCore verwendet Swift-Tools 6.0. Für die spätere Prüfung
  der iPhone-Verdrahtung Swift 6/strict concurrency explizit aktivieren, ohne in
  diesem Logik-PR sämtliche Targets umzustellen.
- Offen für UI: Auswahl-/Freigabecontrols, bewusste Ladeaktion, Darstellung des
  Kapselvorschlags sowie Fehlerbehandlung beim Widerruf. Keine automatische
  Auswahl und kein Kalenderladen aus `.task`, `onAppear` oder Aktivierung.
- Bewusste Produktgrenze: Kalenderübernahmen werden noch nicht dauerhaft im
  Besprechungsarchiv angezeigt. Für eine spätere lokale Aufbewahrung dort braucht
  es eine separate, durchgängige Projektion vor jedem Modell-/Export-/Sync-Pfad;
  ein bloßes zusätzliches Opt-in darf den jetzigen Herkunftsschutz nicht umgehen.
  Im Gespräch tatsächlich ausgesprochene Inhalte und von Hand geschriebene
  Notizen werden als eigenständige Gesprächsinhalte behandelt, nicht textuell
  gegen Kalenderwerte gefiltert.
