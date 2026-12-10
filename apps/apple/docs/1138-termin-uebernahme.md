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
- **Archivgrenze (Entscheidung durch Patrick offen):** Genau eine öffentliche,
  unveränderliche Konstante an `CalendarMeetingTakeover` entscheidet die Grenze:
  `public static let archiveKeepsConfirmedTakeover: Bool = false`.
  `nonisolated` erlaubt den Zugriff auch bei Wiederanlauf außerhalb des MainActor.
  `withoutCalendarForArchive()` liest ausschließlich diese Konstante und ruft
  die interne `calendarArchiveProjection(keepingConfirmedTakeover:)` auf. Deren
  Parameter macht beide Werte testbar; produktive Aufrufer dürfen ihn nicht
  umgehen. Für eine spätere Umstellung der Produktlogik genügt diese eine Zeile.
  Der Python-Vertrag sichert den derzeit beauftragten Standard `false`; bei einer
  bewussten Umstellung muss auch seine Standardvorgabe angepasst werden.
  Die Oberfläche (Seite „Aus dem Termin aufnehmen“) liest die Konstante genau einmal, in
  `CalendarTakeoverText.keepsTakeover`, um den zur aktiven Grenze passenden Hinweis zu zeigen. Sie entscheidet damit
  keinen Archivinhalt; `archive_policy_guard` erlaubt genau diesen einen Anzeige-Leser.
  - **`false` (Standard, Grenze wie in `30f65029`):** Titel und Namen aus dem
    Termin werden vor der Archivierung geleert, die übernommene Agenda und
    kalenderbeeinflusster Stand entfernt. „Kein Kalenderinhalt verlässt das Gerät
    außer über den Abgleich der Planung“. Auch ein im Einwilligungsblatt
    bearbeiteter Kalendertitel behält seine Herkunft und wird entfernt.
  - **`true` (Variante A):** Im Einwilligungsblatt ausdrücklich bestätigte
    Übernahmen von Titel, Namen und Agenda gelten ab Bestätigung als Nutzerinhalt
    dieser Besprechung, auch für Archiv, Export und vom Nutzer ausgelöste
    Weitergabe. Ein bloßer Kalenderzugriff oder das Anzeigen eines Vorschlags
    reicht nicht. Die Terminverknüpfung der bestätigten Agenda wird entfernt;
    ihre ID entsteht stabil aus der Sitzungs-ID für Wiederanlauf/Importwiederholung.
- **Inhaltsbereinigung bei beiden Varianten:**
  `calendarArchiveContent()` entfernt zuerst den gesamten Stand, wenn
  `modelInfluencedStand` gesetzt ist: Zusammenfassung, Blöcke, offene Vorschläge
  sowie abgeleitete Agendastatus und Transkriptbelege. Anschließend rekonstruiert
  `localCalendarSafeSnapshot()` die aktuell erlaubten Gesprächswerte; eine solche
  Agenda beginnt wieder mit `open` und ohne Belege. Eine Modellfreigabe bestätigt
  keine daraus erzeugten Inhalte. Es gibt keine neue Einzelbestätigung von
  Modellinhalten. Auch ausschließlich für Zeit/Ort freigegebener Modellkontext
  kann den Stand beeinflussen und löst dieselbe Entfernung aus. Der Merker bleibt
  in der lokalen Sitzung bis zu dieser Bereinigung wirksam, auch nach Wiederanlauf.
  Ohne Modelleinsatz bleiben eigenständiger Stand und eigene Agenda samt Belegen
  erhalten; die übernommene Agenda bleibt nur bei `true` erhalten.
  Rohereignis, Kalender-ID, nicht übernommene Felder, Modellfreigaben und vom
  Modell beeinflusster Stand aus Kalenderfeldern verlassen das Gerät nie und
  werden vor Archivierung entfernt. `calendarOrigin` wird bei beiden Werten
  entfernt. Zeit/Ort haben im Archiv keine eigenen Zielfelder.
  `calendarDerivedFieldsRemoved` wird bei Entfernung beeinflussten Stands `true`,
  bei `false` wie bisher auch bei Entfernung der Kalenderkopien. Bestehende
  Löschmerker bleiben erhalten; entfernte Altinhalte werden nicht rekonstruiert.
- **Weitergabe/Sync:** Patrick entscheidet zwischen den beiden Grenzen; bis
  dahin gilt `false`. Die Übernahme aktiviert keinen Weitergabeweg und erteilt
  keine Anbieter-/Modell-/Sync-Freigabe. Die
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
  erzeugt genau eine `CalendarSuggestionLoadAction`. Erzeugung und Übergabe an
  `loadFromUserAction` erfolgen ausschließlich direkt in diesem Knopf-Handler,
  ohne Hilfsfunktion und ohne verschachtelte `Task`. Das Blatt zeigt danach nur
  den Speicherstand. Der Quellenvertrag erlaubt hierfür ausschließlich die unten
  gezeigte explizite `Button`-Form und, seit der Messung am Mac vom 06.12.2026
  (die Titelform misst in der Kopfleiste nur 41 × 36 pt), die gleichwertige Form
  `Button { … } label: { Image(systemName: "calendar")… }`, die die Oberfläche
  verwendet; andere Verdrahtungen benötigen neue Gegenproben.
  Die Aktion wird vor dem Zugriff verbraucht, auch bei Fehler oder fehlendem
  Kalenderrecht. Wiederholte Ladecallbacks derselben Öffnung sind wirkungslos.
  Rückkehr zur App und `EKEventStoreChanged` verwerfen nur den Zwischenstand;
  weder sie noch `.task` (auch mit `id: scenePhase`), `onAppear`, `onChange` oder
  `onReceive` dürfen laden oder eine Aktion erzeugen. Das gilt auch transitiv
  über Hilfsfunktionen und über Dateigrenzen hinweg.
  Ein neuer Versuch benötigt einen erneuten bewussten Kalender-Tipp. Ein eigener
  zusätzlicher Lade-Knopf im Blatt ist dafür nicht nötig.
- Vorschläge: nur nach diesem expliziten Laden, flüchtig,
  maximal 15 Minuten alt, bei rückwärts laufender Uhr ungültig. Fenster
  `[Beginn − 10 Minuten, Ende + 15 Minuten)`, untere Grenze inklusive, obere
  exklusive. Entwürfe ohne Beginn (`hasSchedule == false`), ganztägige und
  ungültige Termine sind ausgeschlossen. Sortierung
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

// Künftige UI: Erzeugen UND Laden direkt im Kalender-Knopf-Handler.
Button("Kalender", systemImage: "calendar") {
    let action = CalendarSuggestionLoadAction()
    // Reader/Adapter erst hier anlegen; Fehler im späteren UI behandeln.
    let reader = CalendarReader(store: EventKitCalendarStore())
    do {
        // Im tatsächlichen Handler direkt aufrufen, nicht in einem Task/Helper.
        try owner.calendarSuggestions.loadFromUserAction(action: action, reader: reader, in: window, drafts: ownDrafts)
    } catch { /* Ladefehler anzeigen */ }
    // Blatt öffnen; dort ausschließlich suggestions()/invalidate().
}
// Keine Erzeugung und kein Laden in .task/onAppear oder Lifecycle-Helfern!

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
benötigt `event.hasSchedule`, endliche Grenzen und `end >= start`; ein
Nulltermin mit vorhandenem Beginn ist gültig.
Fehlender Ort/fehlende Agenda, leere Listen und ungültige Zeiten bleiben aus.
Verfügbarkeit ist keine Einwilligung und legt keinen Rohwert offen. Für die
Vorschau der Auswahl hat das Blatt den bewusst geladenen `CalendarEvent`; nach
Übernahme liest es freigegebene Werte aus `conversationFields`, einschließlich
Ort und optionaler Agenda. Die beiden Freigabespalten starten weiterhin mit
allen Schaltern aus.

**Pflicht für den Aufrufer im folgenden UI-PR:** Beim Erzeugen eines
`CalendarEvent` aus einem Entwurf ohne Beginn muss `hasSchedule: false` gesetzt
werden, auch wenn für `start`/`end` synthetische Platzhalter benötigt werden.
Diese Entwurfskonvertierung ist `MeetingPlanDraft.takeoverEvent(now:)` in
`CalendarTakeoverChoice.swift`; sie setzt `hasSchedule: false` (Vertrag `takeover_guard`). Der letzte Init-Parameter hat für
bestehende Aufrufer und den EventKit-Adapter den Standard `true`. Bei `false`
bleibt „Zeit“ unverfügbar; `start`, `end` und `isAllDay` gehen auch bei erteilter
Zeit-Freigabe weder ins Gespräch noch ans Modell. Solche Entwürfe erscheinen
auch nicht als aktueller Vorschlag.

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
der bestätigte, gegebenenfalls bearbeitete Titel nur bei `true` erhalten.
Eigenständige Titel einer Aufnahme ohne
Kalendertitel-Freigabe bleiben davon unberührt.

### Hinweistext im Übernahme-/Einwilligungsblatt bei `false` (Standard)

„Was du einschaltest, steht während der Aufnahme auf diesem iPhone bereit. Nach dem Ende bleiben Ton, Transkript und deine Notizen; die Angaben aus dem Termin werden wieder entfernt.“

### Hinweisentwurf bei `true` (Variante A, Entscheidung offen)

„Die ausgewählten Angaben werden in diese Besprechung übernommen und bleiben
im lokalen Archiv. Ungeprüfter, durch Kalenderkontext beeinflusster KI-Stand
wird beim Archivieren entfernt. Danach gelten die bestätigten Angaben wie selbst
eingegebene Inhalte – auch beim Export und bei einer von dir ausgelösten
Weitergabe über die dafür freigegebenen Wege.
Der ursprüngliche Termin und seine Kalenderkennung werden nicht übernommen.
Die Freigabe für die KI während der Aufnahme wählst du getrennt.“

Der Hinweis für Variante A gilt erst nach Patricks Entscheidung für `true`.
Die UI muss den zur aktiven Grenze passenden Hinweis vor der Bestätigung zeigen;
die Feldfreigaben allein
dürfen nicht als stillschweigende Weitergabeerlaubnis dargestellt werden. Kein
zusätzliches Archiv-Opt-in: Die informierte Bestätigung der Übernahme ist die
Übernahmeentscheidung. Widerruf während der Sitzung entfernt weiterhin die
betroffenen Felder und gegebenenfalls den gesamten beeinflussten Stand. Eine
spätere Änderung im Kalender oder seiner OS-Berechtigung löscht bei Variante A
dagegen keine bereits bestätigten archivierten Nutzerinhalte. In PR B werden
diese Texte dokumentiert; sichtbare UI bleibt Gegenstand des folgenden PRs.

## Prüfung und offene Punkte

- Archivgrenzenrunde: Swift-Fälle für beide Parameterwerte mit Fake-Persistenz
  und JSON-Wiederanlauf, mit/ohne Modelleinsatz, bestätigtem bearbeitetem Titel,
  Teilfreigaben und Widerruf. Geprüfte Erwartungen: Erhalt eigener Inhalte,
  Entfernung von Rohkennung/Herkunft/nicht übernommenen Feldern und Modellstand,
  stabile Projektion/Agenda-ID, unveränderte Quelle und zentrale öffentliche
  Standardprojektion. Bestehende Erhaltungstests verwenden ausdrücklich `true`.
  Python-Vertrag: genau eine Konstante mit Standard `false`, genau ein produktiver
  Leser in `withoutCalendarForArchive()`, keine weiteren produktiven Aufrufer der
  internen Projektion. Die kleine Archivprojektion hat eine geschlossene
  Quellengrammatik. Gegenproben ändern Standard, Sichtbarkeit, Leser, Zweig und
  Entfernungsschritte oder injizieren zweite Definitionen, Leser und Umgehungen
  in anderen Produktionsdateien. Testdateien dürfen beide Werte explizit setzen.
- Angelegt: `VoiceCore/Tests/VoiceCoreTests/CalendarTakeoverTests.swift` mit
  Fake-Store, Prompt-Erfassung, verzögertem Modell-Gate und Fake-Persistenz.
  Abgedeckt sind Standardverweigerung, alle fünf Feldgates, Teilwiderruf,
  Widerruf vor Versand und während einer Antwort, lokale Sicherung und
  Wiederanlauf-/Archivprojektion, Zeitfenstergrenzen, Verfall und Start ohne Lesen.
  Vor dieser UI-Entscheidungsrunde ergänzt: Abbruch mit anschließendem gewöhnlichem Start
  sowie suspendierte Consent-Sicherung mit gleichzeitigem Kalenderwiderruf
  (Fake-Persistenz, Fehler- und Erfolgsausgang). Im Fehlerfall darf kein
  gespeicherter Zwischenstand den Kandidaten enthalten; der Widerruf gilt sofort.
  Fixrunde HOCH 2: Der bisherige Erhaltungstest für „Kalenderableitung“ ist
  umgekehrt. Nach Fake-Sicherung und Dekodierung bleiben bestätigte Titel/Namen
  und Agendatexte, während beeinflusster Stand, offene Vorschläge und abgeleitete
  Agendastatus/-belege entfernt werden. Weitere Fälle: ausschließlich Zeit oder
  Ort im Modell, wirksamer Herkunftsmerker nach Dekodierung, unveränderte Quelle
  und Erhalt eigenständigen Stands samt Agendabelegen ohne Modelleinsatz; Entfernung der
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
  bestätigten Archivwerte, Entfernung ungeprüften Modellstands vor erneuter
  Gesprächsprojektion, Erhalt des Löschmerkers, die Entfernung ihrer Herkunft, die lesbaren und nur
  gekapselt änderbaren Freigaben sowie verfügbare optionale Felder. Weitere
  Mutanten entfernen die Einmal-Schranke, setzen sie bei Invalidierung zurück
  oder laden/erzeugen Aktionen in `.task`, `.task(id: scenePhase)`, `onAppear`,
  `onChange` und `onReceive`. Gegenproben bilden beide im Urteil überlebenden
  Mutanten ab: frische Aktion plus Laden im Scene-Task und Kalenderänderung über
  Hilfsfunktionen. Zusätzlich: zwei Hilfsschritte über Dateigrenzen, unqualifizierte
  Ladeaufrufe, fremde/inline erzeugte Aktionen, Methoden-/Konstruktorreferenzen und
  verschachtelte Tasks im Knopf-Handler. Der Vertrag liest alle produktiven
  Swift-Quellen, nicht nur drei bisher bekannte Lifecycle-Dateien. Er arbeitet
  mit einer geschlossenen erlaubten Knopf-Verdrahtung: Jede sensible Operation
  in einer Hilfsfunktion scheitert bereits am Endpunkt, unabhängig von der Länge
  der Aufrufkette. Ein allgemeiner Swift-Aufrufgraph wird nicht behauptet.
  Positive Quellenproben erlauben den Kalender-Knopf samt synchroner
  Fehlerbehandlung und reine Speicherabfragen/Invalidierung in Lifecycle-Hooks.
  Bibliotheks-/Ablage-Sync dürfen keinen Zugriff auf Kalender- oder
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
  Blattloader entfällt: Nur der Kalender-Knopf lädt direkt mit seiner eigenen
  frischen Aktion. App-/Sitzungs-/Blatt-Tasks, `onAppear`, Aktivierung und
  `EKEventStoreChanged` dürfen weder direkt noch über Helfer laden oder Aktionen
  erzeugen. Das Blatt fragt ausschließlich den flüchtigen Speicher ab.
- Die Weitergabepolitik bestätigter Archivwerte bleibt bis zur Entscheidung
  Patricks offen (HOCH 1); bis dahin gilt die strikte Grenze `false`. Die
  Inhaltsbereinigung ist davon getrennt. Im
  Gespräch tatsächlich ausgesprochene Inhalte und von Hand geschriebene Notizen
  sind ebenfalls eigenständiger Nutzerinhalt; es gibt keinen textuellen Filter
  gegen zufällig gleiche Kalenderwerte. PR B führt keinen Besprechungs-Sync ein.
