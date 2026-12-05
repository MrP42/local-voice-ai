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
- **Archivgrenze (UI-Entscheidung, 06.12.2026):** Im Einwilligungsblatt ausdrücklich
  übernommene und bestätigte Werte gelten danach als Nutzerinhalt wie getippte
  Besprechungsdaten. Titel, Teilnehmende, Agenda samt Status/Transkriptbelegen
  und der mit freigegebenem Kontext erzeugte Live-Stand bleiben beim Abschluss
  und Wiederanlauf erhalten. Ein bloßer Kalenderzugriff oder das Anzeigen eines
  Vorschlags reicht nicht. E7 trennt Übernahme und Weitergabe; eine pauschale
  Löschung beim Abschluss würde den bestätigten Übernahmezweck vereiteln.
  `withoutCalendarForArchive()` rekonstruiert zuerst die aktuell erlaubten Werte
  über `localCalendarSafeSnapshot()` und entfernt danach `calendarOrigin` sowie
  die Terminverknüpfung der übernommenen Agenda. Deren ID wird stabil aus der
  Sitzungs-ID gebildet, damit Wiederanlauf und Importwiederholung identisch sind.
  Rohereignis, Kalender-ID, nicht übernommene Felder und Modellfreigaben gelangen
  nicht ins Archiv. Zeit/Ort haben dort keine eigenen Zielfelder; die nur lokal
  gesicherten Herkunftswerte werden nicht zusätzlich archiviert. Bereits im
  freigegebenen Stand enthaltene Ableitungen bleiben als Besprechungsinhalt.
  `calendarDerivedFieldsRemoved` bleibt für neue Übernahmen `nil`; alte
  Löschmerker bleiben lesbar, bereits entfernte Altinhalte werden nicht rekonstruiert.
- **Weitergabe/Sync:** „Kein Kalenderinhalt verlässt das Gerät außer über den
  Abgleich der Planung“ wird auf die Kalenderquelle und nicht bestätigte Kopien
  angewendet. Die ausdrücklich und mit untenstehendem Hinweis bestätigte Kopie
  wird zu Nutzerinhalt. Das ist eine bewusste Produktentscheidung: Bestätigte
  Übernahmen tragen nach Archivierung keinen zusätzlichen Kalenderschutz mehr.
  Export, Assistent, spätere Modellnutzung und ein künftiger Besprechungsabgleich
  erhalten dieselben Grenzen wie getippte Werte; die Übernahme selbst aktiviert
  keinen dieser Wege und erteilt keine Anbieter-/Modell-/Sync-Freigabe. Die
  getrennte Modellfreigabe bleibt während der laufenden Sitzung erforderlich und
  wird nicht dauerhaft übernommen. `LibrarySync` überträgt Bibliotheksdaten,
  Fortschritt, Lesehistorie/-seiten und Stimmzuordnungen, keine Besprechungen;
  `AblageSync` liest die Dokumentenablage. Beide werden hier nicht erweitert.
  Ein Planungs- oder Besprechungsabgleich wird in PR B nicht eingeführt.
- Modellwiderruf entfernt alle kalenderbeeinflussten Stand-Kontexte und bricht
  den laufenden Takt ab; eine Revisionsprüfung verwirft späte Antworten. Die
  neue lokale Sicherung ersetzt den vorherigen Stand seriell. Bereits gesendete
  Eingaben können nicht zurückgerufen werden. Das Systemmodell arbeitet lokal.
  Modellwiderruf allein entfernt keine weiterhin fürs Gespräch freigegebenen
  Felder; Gesprächswiderruf entfernt diese auch aus der lokalen Sicherung.
- Kalenderwiderruf und gewöhnliche Checkpoints teilen `LiveConsentCheckpoint`.
  Während einer Consent-Sicherung wird kein zusätzlicher Snapshot erstellt;
  die Sicherungsanforderung wird vorgemerkt. Erst nach Rücksetzung auf den
  gültigen Consent-Log (Fehler) bzw. Übernahme des gesicherten Logs (Erfolg)
  entsteht ein neuer Checkpoint mit den inzwischen widerrufenen Feldern.
  Das gilt für Umfangsänderungen und „Person kommt hinzu“ gleichermaßen.
- Kalendernamen gehen in den Startzustand, aber **nicht** in den Whisper-Prompt:
  der langlebige STT-Kontext kann nicht feldweise widerrufen werden. Nur separat
  eingegebene Namen dürfen bei Aufnahmen ohne Terminübernahme dort wie bisher
  verwendet werden. Bei Terminübernahme bleibt dieser Hinweis vollständig leer.
- **Bewusste Ladeaktion:** Der Tipp auf den Kalender-Knopf öffnet das Blatt und
  erzeugt genau eine `CalendarSuggestionLoadAction`. Das Blatt behält dieses
  Objekt pro Öffnung und reicht es beim ersten Laden an `loadFromUserAction`.
  Die Aktion wird vor dem Zugriff verbraucht, auch bei Fehler oder fehlendem
  Kalenderrecht. Wiederholte Ladecallbacks derselben Öffnung sind wirkungslos.
  Rückkehr zur App und `EKEventStoreChanged` verwerfen nur den Zwischenstand;
  weder sie noch wiederholtes `onAppear` dürfen laden oder eine Aktion erzeugen.
  Ein neuer Versuch benötigt einen erneuten bewussten Kalender-Tipp. Ein eigener
  zusätzlicher Lade-Knopf im Blatt ist dafür nicht nötig.
- Vorschläge: nur nach diesem expliziten Laden, flüchtig,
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

// Im Kalender-Knopf-Handler: genau ein Objekt erzeugen und dem neuen Blatt geben.
let action = CalendarSuggestionLoadAction()
// Im ersten Loader des Blatts: genau diese Aktion behalten und weiterreichen.
// Der Reader/Adapter wird erst hier angelegt, nicht im App-/Sitzungshalter.
try owner.calendarSuggestions.loadFromUserAction(action: action, reader: reader, in: window, drafts: ownDrafts)
// Kein neues action-Objekt in .task/onAppear, scenePhase oder EKEventStoreChanged!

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

// Vorbereitung abbrechen (nur .idle); das bestehende Startblatt ruft dies auf:
owner.model?.cancelPreparation()
```

`prepareCalendarMeeting(_:permissions:)` setzt Auswahl/Freigaben nur in `.idle`;
der Halter öffnet keine zweite laufende Aufnahme. Eine neue Auswahl erzeugt eine
neue lokale ID und startet mit einem frischen Stand. Die Freigaben gelten genau
für diese Auswahl/Sitzung und werden weder aus EventKit-Rechten noch aus
`ConsentRecord.scopes` abgeleitet. `ConsentRecord` bleibt unverändert: die
bestehende Aufnahme-/Transkriptions-/KI-Einwilligung ist weiterhin zusätzlich
erforderlich. Die Modellfelder alleine erlauben keine Anfrage.

`CalendarMeetingPreparation` kapselt die flüchtige Auswahl. Beim Abbruch des
Start-Einwilligungsblatts verwirft `cancelPreparation()` Auswahl, Titelvorbelegung,
Namen, Stand und sämtliche Kalenderfreigaben. Auch `present()` verwirft eine
alte Vorbereitung bei Wiederverwendung eines `.idle`-Modells, bevor eine etwaige
neue Terminauswahl installiert wird. Ein folgender gewöhnlicher Start erhält
dadurch keinen Kalenderkontext. Verkleinern einer laufenden Aufnahme bleibt
unabhängig davon; dort greift die `.idle`-Schranke nicht.

`CalendarMeetingTakeover` hält Rohereignis, Freigaben und Revision nur im Speicher.
`permissions` ist `public private(set)`: Die UI liest den aktuellen Zustand,
Änderungen laufen ausschließlich über `updateCalendarPermissions` bzw. den
gekapselten `updatePermissions`-Pfad samt Revision, Widerruf und Sicherung.
`available: CalendarFieldPermissions` zeigt unabhängig von Freigaben nur die
Existenz der fünf Felder. Titel, Ort und Agenda benötigen nichtleeren Text nach
Entfernen von Leerraum; Teilnehmende mindestens einen nichtleeren Namen. Zeit
benötigt endliche Grenzen und `end >= start`; ein Nulltermin ist gültig.
Fehlender Ort/fehlende Agenda, leere Listen und ungültige Zeiten bleiben aus.
Verfügbarkeit ist keine Einwilligung und legt keinen Rohwert offen. Für die
Vorschau der Auswahl hat das Blatt den bewusst geladenen `CalendarEvent`; nach
Übernahme liest es freigegebene Werte aus `conversationFields`, einschließlich
Ort und optionaler Agenda. Die beiden Freigabespalten starten weiterhin mit
allen Schaltern aus.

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
sichert dann die neue Fassung. Läuft eine Consent-Transaktion, kehrt der Aufruf
nach Vormerkung der Sicherung zurück: Die gemeinsame Checkpoint-Schranke hält
zusätzliche Snapshots zurück, bis der vorläufige Consent-Kandidat verworfen oder
bestätigt ist. Danach wird der aktuelle Widerruf mit dem gültigen Consent-Log
gesichert, auch nach einem fehlgeschlagenen Consent-Schreibversuch. Der UI-Thread
soll den Aufruf abwarten und direkte Speicherfehler anzeigen; Fehler eines
nachgeholten Checkpoints meldet das Modell über `error`/`saveFailed()`. Bei einem
Schreibfehler bleibt die Freigabe im Speicher widerrufen und die Aufnahme pausiert;
eine zuvor geschriebene Datei lässt sich bei einem defekten/vollen Datenträger
nicht zuverlässig überschreiben. Nach erfolgreicher Sicherung können ältere
wartende Revisionen den Widerruf nicht überholen. Der Sitzungswriter schreibt
weiterhin atomar und seriell.

Herkunft bleibt bei einem im Einwilligungsblatt bearbeiteten Kalendertitel
konservativ erhalten. Spätere Änderungen der Kalenderfreigaben projizieren den
Titel neu aus dem Termin; bei Widerruf wird er geleert. Bei Archivierung bleibt
der bestätigte, gegebenenfalls bearbeitete Titel erhalten. Eigenständige Titel einer Aufnahme ohne
Kalendertitel-Freigabe bleiben davon unberührt.

### Verbindlicher Hinweis im Übernahme-/Einwilligungsblatt

„Die ausgewählten Angaben werden in diese Besprechung übernommen und bleiben
mit dem freigegebenen Stand im lokalen Archiv. Danach gelten sie wie selbst
eingegebene Inhalte – auch beim Export, bei freigegebener KI-Nutzung und beim
Abgleich von Besprechungen, sofern dieser verfügbar und aktiviert ist.
Der ursprüngliche Termin und seine Kalenderkennung werden nicht übernommen.
Die Freigabe für die KI während der Aufnahme wählst du getrennt.“

Die UI muss diesen Hinweis vor der Bestätigung zeigen; die Feldfreigaben allein
dürfen nicht als stillschweigende Weitergabeerlaubnis dargestellt werden. Kein
zusätzliches Archiv-Opt-in: Die informierte Bestätigung der Übernahme ist die
Übernahmeentscheidung. Widerruf während der Sitzung entfernt weiterhin die
betroffenen Felder und gegebenenfalls den gesamten beeinflussten Stand. Eine
spätere Änderung im Kalender oder seiner OS-Berechtigung löscht dagegen keine
bereits bestätigten archivierten Nutzerinhalte.

## Prüfung und offene Punkte

- Angelegt: `VoiceCore/Tests/VoiceCoreTests/CalendarTakeoverTests.swift` mit
  Fake-Store, Prompt-Erfassung, verzögertem Modell-Gate und Fake-Persistenz.
  Abgedeckt sind Standardverweigerung, alle fünf Feldgates, Teilwiderruf,
  Widerruf vor Versand und während einer Antwort, lokale Sicherung und
  Wiederanlauf-/Archivprojektion, Zeitfenstergrenzen, Verfall und Start ohne Lesen.
  Vor dieser UI-Entscheidungsrunde ergänzt: Abbruch mit anschließendem gewöhnlichem Start
  sowie suspendierte Consent-Sicherung mit gleichzeitigem Kalenderwiderruf
  (Fake-Persistenz, Fehler- und Erfolgsausgang). Im Fehlerfall darf kein
  gespeicherter Zwischenstand den Kandidaten enthalten; der Widerruf gilt sofort.
  In dieser Runde ergänzt: Erhalt bestätigter Titel/Namen/Agenda samt Status und
  Belegen sowie Modellstand nach Fake-Sicherung und Dekodierung; Entfernung der
  Herkunft/Terminverknüpfung, stabile wiederholte Archivprojektion, Teilübernahme
  ohne fremde Felder und Widerruf vor Archivierung. Außerdem Verfügbarkeit bei
  leeren/fehlenden Feldern und ungültigen Zeiten, unabhängige Freigaben sowie
  einmaliger Ladeversuch pro Aktion mit Fake-Store (Blattwiederholung,
  Invalidierung, neuer Cache, Fehler und verweigerter Zugriff).
- Angelegt: `scripts/test_calendar_takeover_contracts.py` mit Gegenproben im
  Speicher für Gesprächsfelder im Prompt, fehlenden Widerruf/Revisionsschutz,
  Kalenderlesen im Startpfad und Persistenz/Archivierung ohne Herkunftsschutz.
  Zusätzliche Gegenproben entfernen Installation, Titelvorbelegung, Abbruch-
  und Wiederverwendungsbereinigung oder die gemeinsame Consent-Schranke samt
  nachgeholtem Checkpoint. Weitere Mutanten beschränken die Herkunftsaktualisierung
  im Snapshot auf `.idle` (direkt und als äußerer Block). Die Aktualisierung muss
  auch während der Aufnahme erfolgen, damit Widerruf und lokale Sicherung den
  tatsächlichen Modelleinsatz abbilden. Neue Gegenproben schützen den Erhalt der
  bestätigten Archivwerte, die Entfernung ihrer Herkunft, die lesbaren und nur
  gekapselt änderbaren Freigaben sowie verfügbare optionale Felder. Weitere
  Mutanten entfernen die Einmal-Schranke, setzen sie bei Invalidierung zurück
  oder laden/erzeugen Aktionen in `onAppear`-, `scenePhase`-/Kalenderänderungs-
  Hooks. Bibliotheks-/Ablage-Sync dürfen keinen Zugriff auf Kalender- oder
  Besprechungsquellen erhalten; Gegenproben injizieren solche Zugriffe in beide.
  Diese Quellenverträge sind Stolperdrähte, kein Beweis des Laufzeitverhaltens.
- Vor den Fixrunden: Projektgenerator wegen neuer Produktionsquelle.
  In dieser Runde: Python-Vertragsdatei ausschließlich per AST auf Syntax
  gelesen, Diff statisch gesichtet und `git diff --check` geprüft. Keine neue
  Quelldatei; Generator und Projektdatei benötigen keine Anpassung.
- **Nicht ausgeführt:** Swift-/Python-Tests, Swift-/Xcode-Build. Swift ist in
  dieser Windows-Arbeitskopie nicht verfügbar. Swift-6-Kompilierung und sämtliche
  Testläufe bleiben als Mac-Prüfung offen. Der bestehende Xcode-Generator setzt
  weiterhin Swift 5; VoiceCore verwendet Swift-Tools 6.0. Für die spätere Prüfung
  der iPhone-Verdrahtung Swift 6/strict concurrency explizit aktivieren, ohne in
  diesem Logik-PR sämtliche Targets umzustellen.
- Offen für UI: Auswahl-/Freigabecontrols mit obigem Hinweis, Kalender-Knopf mit
  einer Aktion je Blattöffnung, Darstellung des Kapselvorschlags sowie
  Fehlerbehandlung beim Widerruf. Keine automatische Auswahl. Der erste
  Blattloader darf die vom Tipp erhaltene Aktion verwenden (auch in einer
  einmaligen `.task`); wiederholte Ausführung derselben Aktion liest nicht neu.
  Generische App-/Sitzungs-Tasks, `onAppear`, Aktivierung und
  `EKEventStoreChanged` dürfen weder laden noch neue Aktionen erzeugen.
- Bestätigte Übernahmen bleiben künftig im Besprechungsarchiv erhalten. Im
  Gespräch tatsächlich ausgesprochene Inhalte und von Hand geschriebene Notizen
  sind ebenfalls eigenständiger Nutzerinhalt; es gibt keinen textuellen Filter
  gegen zufällig gleiche Kalenderwerte. Für künftigen Besprechungs-Sync gelten
  genau die Grenzen getippter Werte, ohne neue Berechtigung durch Terminübernahme.
