# I3/E7: Kalenderlogik für „Termine“ (lva#1138)

Stand: 06.12.2026. Nur Logik-Vorlauf. Keine View, kein Knopf, kein Aufruf beim
App-Start, kein Abgleich, keine Änderung am Aufnahme- oder Modellversandweg.
Maßgeblich: `apps/local-voice/docs/plans/2026-12-05_erfassung-bis-wissen.md`,
Abschnitte 4.1 (Gespräche), 11 (I3) und 12 (E7).

## Aufbau und Umsetzungsfolge

1. VoiceCore: Werttypen, Statusabbildung, Zeitfenster und Freigabeprojektionen;
   `CalendarEventStore` als Fake-fähige MainActor-Schnittstelle, `CalendarReader`
   für explizite Zugriffsabfrage und die Zusammenführung mit eigenen Entwürfen.
2. iPhone: `EventKitCalendarStore` mit privatem, verzögert erzeugtem Store.
   Alle Store-Zugriffe bleiben auf MainActor. Die Berechtigungsantwort übergibt
   nur Bool/Error über eine Continuation; keine EventKit-Objekte wechseln Actors.
3. Generator und erzeugte Dateien: die drei Produktionsdateien ausschließlich
   in VoicePhone aufnehmen; deutsche Usage-Description im iPhone-Plist erzeugen.
4. XCTest mit synthetischem Store und Python-Vertrag mit Gegenproben im Speicher.
   Auf Auftrag **keine Tests ausführen**, auch nicht die Python-Vertragstests.

Eine reine iPhone-Implementierung würde den Fake-Test im vorhandenen
VoiceCore-Testtarget erschweren. Eine Einbindung in Shared würde Kalenderzugriff
unnötig auf Watch/Share ausweiten. Daher Kern in VoiceCore, Adapter am iPhone.
Keine neuen Abhängigkeiten. Keine Commits, kein Branchwechsel.

## Schnittstelle für den UI-Thread

Alle folgenden Reader-/Store-Aufrufe erfolgen auf `@MainActor`. Der Reader ist
kein ObservableObject; die spätere UI hält ihre angezeigte Liste und aktualisiert
sie nach Aktionen sowie nach der Rückkehr aus den Systemeinstellungen.

```swift
let reader = CalendarReader(store: EventKitCalendarStore())
// Die Konstruktion liest keine Ereignisse und öffnet keinen Systemdialog.

// Ausschließlich im Handler einer bewussten Aktion „Kalender erlauben“:
try await reader.requestAccessFromUserAction()
// Anschließend reader.access prüfen; eine Ablehnung ist kein Lesefehler.

// Nur laden; hier wird niemals eine Berechtigung erfragt:
if let window = CalendarTimeWindow.today.interval() {
    let rows = try reader.events(in: window, drafts: ownDrafts)
    // rows nur im lokalen Blatt anzeigen; nicht loggen/persistieren/abgleichen.
}
```

`access` bildet notDetermined, restricted, denied, fullAccess und writeOnly ab;
unbekannte Werte sperren das Lesen. `authorized` hat denselben EventKit-Rohwert 3
wie fullAccess. Das iPhone-Ziel hat Deployment 26.0, VoiceCore mindestens iOS 17;
ein alter `requestAccess(to:)`-Pfad wird nicht benötigt. Vollzugriff wird nur aus
notDetermined oder writeOnly angefragt. denied/restricted gehen über die
Systemeinstellungen, nicht über wiederholte Dialogversuche.

`isRequestingAccess` verhindert parallele Dialoganfragen. Bei fehlendem Vollzugriff
wird der Store nicht gelesen; `events(in:)` liefert nur eigene Entwürfe im
Zeitfenster oder eine leere Liste. Eigene Entwürfe werden vom Aufrufer übergeben,
nicht hier gespeichert. Ein tatsächlicher System-/Storefehler kann werfen.
Es gibt keinen Ereigniscache. Nach einem Widerruf erneut laden und vorhandene
UI-Kopien sowie nicht übernommene Auswahl/Freigaben verwerfen.

`CalendarTimeWindow` verwendet die lokale Zeitzone und bürgerliche Tage:
heute = dieser Kalendertag, upcoming = 30 Tage ab morgen, past = die 30 Tage vor
heute. Fenster sind halb offen; überlappende und ganztägige Ereignisse werden
einbezogen. Wiederholungen erhalten IDs aus Kalenderobjekt-ID und Beginn.
Diese IDs sind ausschließlich lokale Anzeigeidentitäten, keine Sync-IDs.
`CalendarEvent.isAllDay` übernimmt die Ganztägigkeit aus EventKit ausdrücklich;
identische Mitternachtsgrenzen reichen nicht zur Unterscheidung von zeitgebundenen
Terminen. Eigene Entwürfe sind ohne Angabe standardmäßig zeitgebunden.

## Übernahme und Modellweitergabe

Eine Liste nach Kalenderfreigabe darf lokale `CalendarEvent`-Werte anzeigen.
Diese Rohwerte sind **kein** Gesprächs- oder Modellkontext. Sie sind bewusst
nicht Codable. Die UI hält für jeden ausgewählten Termin und jedes Gespräch
einen neuen `CalendarSharingPermissions`-Wert im Speicher, Standard überall aus:

```swift
var permissions = CalendarSharingPermissions()
permissions.conversation.title = true  // erst nach ausdrücklicher Auswahl
let imported = event.conversationFields(using: permissions)
// Nur imported in die spätere Gesprächsübernahme geben.

permissions.model.title = true         // separate ausdrückliche Auswahl
let context = event.modelFields(using: permissions)
// Nur context für eine spätere Modellanfrage verwenden, nie event/imported.
```

Für beide Zwecke sind Titel, Zeit, Ort/Raum, Teilnehmenden-Namen und Agenda
einzeln schaltbar. `modelFields` liefert die Schnittmenge von Übernahme- und
Modellfreigabe je Feld. Ohne Freigabe ist ein Feld nil; auch ID und sonstige
Metadaten werden nicht mitgegeben. Beim Wechsel von Termin/Gespräch Freigaben
neu beginnen; vorhandene Projektionen nach Änderungen verwerfen und frisch
berechnen. Die Werte selbst sind keine widerrufbaren Zugriffsobjekte.
Ganztägigkeit ist Teil der Zeitfreigabe: `CalendarEventFields.isAllDay` wird wie
Beginn/Ende nur mit `conversation.time`, im Modellkontext zusätzlich mit
`model.time` freigegeben. Ohne diese Freigaben bleibt der Wert nil, auch bei
zeitgebundenen Terminen (`false`). Es gibt kein zusätzliches Inhaltsfeld-Recht.

Kalendernotizen sind keine verlässliche Agenda. Der Adapter liest deshalb weder
Notizen noch URLs, Organisator- oder E-Mail-Adressen; nur Titel, Beginn, Ende, Ganztägigkeit,
Ort und vorhandene Teilnehmenden-Namen. `agenda` bleibt bei Gerätekalenderdaten
nil und kann von eigenen Entwürfen ausdrücklich gesetzt werden.

Die Projektion verschickt nichts und erteilt keine Anbieter-/Transportfreigabe.
Im Vorlauf bleiben sämtliche Kalenderinhalte auf dem Gerät. Eine spätere
Modellanbindung muss zusätzlich das bestehende Versand-/Einwilligungstor nutzen
und kalenderabgeleitete Gesprächsfelder im Persistenz-/Sync-Pfad schützen.

## Prüfung und offene Integration

- Angelegt: `VoiceCore/Tests/VoiceCoreTests/CalendarTests.swift` mit Fake für
  Status, ausdrückliche Aktion, verweigerte Rechte, Widerruf, Entwürfe,
  parallele Anfragen/Fehler, Fenstergrenzen, Sommerzeit und Feldfreigaben.
  Ergänzt in der Fixrunde: Ganztägigkeit gegenüber zeitgebundenen Terminen mit
  identischen Mitternachtsgrenzen im Fake-Store sowie die Zeitfreigabe für beide Werte.
- Angelegt: `scripts/test_calendar_contracts.py` für Schreibverbote auch über
  Store-Aliase, Zugriff nur aus Nutzeraktionsmethoden, lokale Datenverarbeitung,
  Isolation, Plist/Generator-Konsistenz und ausschließliches VoicePhone-Target.
  Jeder Schutz hat eine Gegenprobe im Speicher.
  Ergänzt in der Fixrunde: Whitespace-tolerante Prüfung der fünf ausgeschalteten
  Feld-Defaults und beider Zweck-Defaults, einschließlich einzelner `true`-Mutanten
  im Speicher für jedes Feld und jeden Zweck.
- Ausgeführt: Projektgenerator; statische Sichtung und Diff-/Syntaxprüfung.
- Fixrunde: Quellenlisten unverändert, daher kein erneuter Generatorlauf;
  ausschließlich statische Sichtung und Diff-Prüfung, keine Tests ausgeführt.
- **Nicht ausgeführt:** XCTest, Python-Tests, Swift-/Xcode-Build. Swift 6 und
  EventKit-SDK müssen auf dem Mac geprüft werden; hier ist kein Swift verfügbar.

Offen für den UI-Strang: Blatt und Aktionen, lokale Entwurfsablage,
Freigabe-Controls je Auswahl/Gespräch, Neuerladen nach Systemeinstellungen und
Kalenderänderungen, Übernahme-/Versandtor einschließlich Widerruf und Schutz vor
unbeabsichtigtem Gesprächs-Sync. Keine EventKit-Schreibfunktionen ergänzen.
Der bisherige Header-Vertrag bleibt bis zur sichtbaren I3-Umsetzung unverändert.

Apple-Vertrag für Vollzugriff und die Antwort auf beliebiger Queue:
[requestFullAccessToEvents(completion:)](https://developer.apple.com/documentation/eventkit/ekeventstore/requestfullaccesstoevents%28completion%3A%29).
Die Systemberechtigung ist technisch Vollzugriff; der Adapter nutzt ihn ausschließlich lesend.

## Oberfläche Teil A (Blatt „Termine“ und „Termin planen“)

Gebaut auf dieser Logik, ohne Änderung an Adapter, Reader und Werttypen:

- Kopfzeile „Gespräche“: Kalender (`conversationsCalendar`) und Plus. Die Ablage ist dort der Abschnitt „Ablage öffnen“
  im Plus-Menü, direkt über den Einstellungen; „Termin planen“ steht darüber. Andere Reiter behalten den Ordner-Knopf.
- `CalendarAgenda` (VoiceCore) hält den `CalendarReader` und liefert je Zeitraum (`CalendarListRange`: Anstehend,
  Vergangen) einen `CalendarAgendaSnapshot`. Laden fragt nie; die Abfrage hat genau eine Kette:
  Knopf „Kalender erlauben“ → `CalendarSheetModel.allowFromUserAction()` → `CalendarAgenda` → `CalendarReader` → Adapter.
- `CalendarSheetModel` gehört dem Blatt (`@StateObject`) und entsteht erst mit ihm. Neu gelesen wird beim Erscheinen,
  beim Zurückkehren in die App und nach `EKEventStoreChanged`. Gerätetermine stehen nur im Speicher des Blatts, sind
  nicht antippbar und werden nirgends gesichert, protokolliert oder weitergegeben.
- Eigene Entwürfe: `MeetingPlanDraft`/`MeetingPlanDrafts` (VoiceCore), abgelegt von `CalendarDraftStore` in
  `Application Support/Termine/entwuerfe.json` (geschützt, nicht im Backup, kein Abgleich). Eine unlesbare oder neuere
  Datei wird nie überschrieben. Ein Entwurf entsteht nur aus dem Formular, nie aus einem Gerätetermin.
- Probe für UI-Tests und Bilder (nur DEBUG): `--calendar-probe`, dazu `--calendar-probe-access <ask|denied|restricted|writeOnly|full|unknown>`,
  `--calendar-probe-decline`, `--calendar-probe-empty`. Kein EventKit, kein Systemdialog, Entwürfe in einer frischen Datei.
- Prüfung: `CalendarAgendaTests`, `MeetingPlanDraftTests` (XCTest), `scripts/test_calendar_view_contracts.py`,
  `scripts/test_ios_tab_header_contracts.py`, UI-Tests `testCalendar…` in `UITests/VoiceUITests.swift`.

Noch offen (Teil B): Aufnahme aus einem Termin starten (Übernahme über `conversationFields`, Weitergabe ans Modell
über `modelFields`, je Aufnahme einzeln schaltbar), Vorschlag in der Aufnahme-Kapsel für einen laufenden Termin,
Raum am Entwurf, Abgleich der Entwürfe mit der Besprechungsplanung am PC.

## Oberfläche Teil B (Aufnahme aus einem Termin)

Logik und Schnittstelle: `1138-termin-uebernahme.md`. Vorschau: `apps/local-voice/docs/vorschau/erfassung-bis-wissen`,
Bildschirme 15, 29 und 30.

- Blatt „Termine“: Anstehende Gerätetermine und eigene Entwürfe tragen „Aufnehmen“ (`calendarRecordEvent`,
  `calendarRecordDraft`), Vergangenes nicht. Die Zeile eines Gerätetermins bleibt reine Anzeige. Läuft schon eine
  Aufnahme oder ein Diktat, sind die Knöpfe aus und das Blatt nennt den Grund (`calendarRecordingBlocked`).
- Seite „Aus dem Termin aufnehmen“ (`CalendarTakeoverPage`, im Stapel des Blatts): je vorhandener Angabe ein Schalter
  für die Übernahme in die Besprechung und einer für das Sprachmodell. Alles beginnt aus; das Sprachmodell ist nur für
  Übernommenes bedienbar und fällt mit der Übernahme weg. „Alle übernehmen“ schaltet nur die Übernahme. Die Regeln
  liegen in `CalendarTakeoverChoice` (VoiceCore, mit Tests), nicht in der Ansicht.
- Weg hinaus: allein „Weiter zur Einwilligung“. Das Blatt schließt, danach ruft „Gespräche“
  `presentCalendarMeeting(event, permissions:)`; die Aufnahme startet erst mit der bestehenden Einwilligung.
  „Abbrechen“ dort verwirft die Vorbereitung. Termin und Freigaben stehen auf diesem Weg nur im Speicher.
- Die Auswahl eines Gerätetermins ist eine Kopie. Ändert sich der Kalender oder ist der Zugriff nach der Rückkehr
  entzogen, verwirft das Blatt sie; nach Zugriff gefragt wird dabei nie.
- Archivgrenze: Ob bestätigte Übernahmen bei der gesicherten Besprechung bleiben, entscheidet allein
  `CalendarMeetingTakeover.archiveKeepsConfirmedTakeover` in der Logik: **Variante A, Patrick, 09.12.2026, `true`**.
  Nur ausdrücklich bestätigte, weiterhin freigegebene Titel, Namen und Agenda bleiben als Besprechungsinhalt;
  Rohereignis, Kalenderkennung, lokale Terminverknüpfung und kalenderbeeinflusster Modellstand werden entfernt.
  Zeit und Ort haben keine Archivzielfelder. Abschluss und Wiederherstellung nutzen denselben bereinigten Import.
  Die Oberfläche liest die Konstante an genau einer Stelle, `CalendarTakeoverText.keepsTakeover`, und zeigt den dazu
  passenden Satz: bei `false` „… die Angaben aus dem Termin werden wieder entfernt“, bei `true` den Hinweis für Variante A
  aus `1138-termin-uebernahme.md`. Der Satz zum Stand („wird nach dem Ende nicht aufbewahrt“) steht bei beiden Werten da,
  weil ein von Kalenderangaben beeinflusster Stand nie ins Archiv kommt. Verträge: `text_guard` und `archive_policy_guard`
  (der eine Anzeige-Leser ist dort ausdrücklich erlaubt, jeder weitere Leser fällt durch).
- Vorschlag über der Aufnahme-Kapsel (`CalendarSuggestionBar`, Vorschau Bildschirm 30): Läuft ein Termin oder beginnt er
  gleich, steht er über der Kapsel, solange keine Besprechung läuft. Gelesen wird dafür genau einmal je Tipp auf den
  Kalender-Knopf: `CalendarButton` erzeugt die `CalendarSuggestionLoadAction` und ruft `loadFromUserAction` unmittelbar in
  seinem Handler, mit `CalendarSheetModel.suggestionReader()`, dem Fenster `CalendarAgenda.suggestionWindow(around:)`
  (15 Minuten zurück, 30 voraus) und den eigenen Entwürfen mit Beginn. Gefragt wird dabei nie; ohne vollen Zugriff zählen
  nur die Entwürfe. Der Knopf hat die Form `Button { … } label: { Image(systemName: "calendar")… }` mit eigenem
  44-pt-Rahmen wie Ordner und Plus (mit Titel und Symbol als Etikett maß er am Mac nur 41 × 36 pt); der Vertrag der Logik
  lässt genau diese Form und die Titelform zu. Blatt, Zeile, Rückkehr in die App und `EKEventStoreChanged` laden nicht; eine Kalenderänderung macht
  den Stand nur ungültig. Ein Tipp auf den Vorschlag öffnet dieselbe Auswahl wie im Blatt (`CalendarSuggestionSheet`),
  „Schließen“ an der Zeile verwirft den Stand.
- Während der Aufnahme: Im Menü der Live-Ansicht steht bei einer Besprechung aus einem Termin „Angaben aus dem Termin“
  (`liveCalendarGrants`). Das Blatt `CalendarGrantsSheet` zeigt dieselben getrennten Schalter mit dem, was gerade gilt
  (`CalendarTakeoverChoice(available:permissions:)`), und nur Werte, die schon in der Besprechung stehen. Geändert wird
  erst mit „Sichern“ über `LiveMeetingModel.updateCalendarPermissions`; ausgeschaltete Angaben verschwinden aus der
  Besprechung, und ändert sich die Weitergabe an das Sprachmodell, beginnt ein davon beeinflusster Stand neu. Das sagt
  das Blatt vor dem Sichern. Sein Titel heißt kurz „Angaben“, damit er zwischen „Abbrechen“ und „Sichern“ passt.
- Nach den Simulatorbildern vom 06.12.2026: „Aufnehmen“ ist Bild und Text statt Label und bleibt in einer Zeile
  (bei sehr großer Schrift unter dem Titel, notfalls etwas kleiner); die Marke „Entwurf“ steht unter den Angaben, damit
  der Titel neben „Aufnehmen“ Platz hat; der Vorschlag über der Kapsel zeigt bei großer Schrift Stand und „Aufnehmen“
  in eigenen Zeilen; die Schalter zeigen von einer Angabe bei großer Schrift bis zu acht statt drei Zeilen.
- Entwurf ohne Beginn: `MeetingPlanDraft.takeoverEvent` setzt Platzhalter für Beginn und Ende und `hasSchedule: false`.
  „Zeit“ steht dann weder vor dem Start noch während der Aufnahme zur Wahl, und die Logik gibt die Platzhalter auch mit
  erteilter Freigabe nicht ins Gespräch oder an das Sprachmodell.
- Verträge: `scripts/test_calendar_view_contracts.py` (`takeover_guard`, `suggestion_guard`, `grants_guard`, je mit
  Gegenproben). UI-Tests mit der Probe: `testCalendarRecordingTakesOverOnlyWhatIsSwitchedOn`,
  `testCalendarDraftRecordingStaysUsableAtLargestTextSize`, `testCalendarRecordingIsOffWhileAMeetingRuns`,
  `testCalendarSuggestionOffersTheRunningAppointmentOnlyAfterACalendarTap`,
  `testCalendarGrantsChangeDuringTheMeetingAndWithdrawalTakesTheModelAlong` (mit `--live-calendar-probe`).
- UI-Folgeumfang zur entschiedenen Variante A: Namen und Agenda je Feld über die vorhandenen Übernahmeschalter
  bestätigen, gewählte Werte vor dem Start prüfen und den kurzen Hinweis b) aus `1138-termin-uebernahme.md` zeigen.
  Dort stehen die Begründungen und die konkreten UI-Zeilen für den Claude-Thread. Zusätzliche Archivfreigaben entfallen;
  getrennte Modellfreigabe und bestehende Anbieter-/Versandfreigaben bleiben erforderlich.
