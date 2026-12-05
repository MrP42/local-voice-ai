# iOS Live-Besprechung #1197: Gerätenachweis

Status: Plan, noch kein Gerätenachweis. Windows-Vertragstests ersetzen weder
Swift-6-Kompilierung noch einen Lauf auf einem physischen iPhone.

## Übergabe an die Oberfläche

- `MeetingLibrary.shared.liveMeeting` ist der appweite Halter. `present()` öffnet
  eine neue oder die bestehende Sitzung, `minimize()` schließt nur das Vollbild,
  `returnToMeeting()` kehrt zurück. `model`, `isRunning`, `duration` und
  `isPresented` sind abfragbar; Modelländerungen werden an Beobachter weitergegeben.
- `liveMeeting.status.snapshot` bündelt Phase, laufend/verkleinert und Dauer für
  kleine Ansichten. Phase und Verkleinerungszustand erscheinen sofort, damit
  Pause und Ende ohne Verzögerung sichtbar sind. Nur reine Daueraktualisierungen
  sind auf höchstens eine pro Sekunde begrenzt; bei `.finished` wird die zuletzt
  eingegangene Enddauer (in ganzen Sekunden) sofort mitveröffentlicht.
- `LiveMeetingScreen(model:)` verwendet dieses Modell. Bei Rückkehr startet kein
  neues Einwilligungsblatt; eine Stopp-Abfrage ist keine Eigenschaft der Sitzung.
- KI-Änderung: `requestScopeChange(aiAnalysis:)`, dann bei der Nutzerbestätigung
  `scopeChangeRecord()` und `await confirmScopeChange(record)`. Abbrechen:
  `cancelScopeChange()`. `pendingConsentReason` unterscheidet Person, Freigabe und
  Widerruf. Während des Blatts steht die Aufnahme an der exakten Dateiposition;
  erst nach dauerhaftem Nachweis läuft sie weiter. Eine vorher manuell pausierte
  Aufnahme bleibt pausiert. KI-Widerruf löscht keinen bisherigen Stand.

## Einstellungsentscheidung

`model.access(to:)` liefert `editable`, `locked` oder `requiresConsent`:

| Einstellung | Während der Sitzung | Grund |
|---|---|---|
| Sprache, Erkennungsmodell (auch dessen Entfernung), Glossar, Mikrofonverarbeitung | gesperrt | Einheitliche Pipeline und Sprachzuordnung; Snapshot vor dem ersten await |
| Zweck, Verantwortlicher, Frist, Hinweisfassung | gesperrt | KI-Umfangsänderung darf keine anderen Bedingungen ersetzen |
| KI-Auswertung | nur eigener Einwilligungsablauf | Nachweis ab exakter Audiostelle, auch für den Widerruf |
| Darstellung, Wiedergabe-Einstellungen, Vorgaben für spätere Aufnahmen | änderbar | Kein Eingriff in die laufende Pipeline |

Die Sperre gilt auch pausiert und verkleinert. Andere Einstellungsseiten dürfen
Defaults für die nächste Aufnahme ändern; die laufende Sitzung übernimmt sie
nicht. Die Oberfläche nutzt den abfragbaren Zustand für deaktivierte Bedienelemente.
Tatsächliche konkurrierende Audio-Wiedergabe kann eine Audio-Unterbrechung auslösen.

## Vorbereitung

Auf dem Mac `bash apps/apple/scripts/validate_live_swift6.sh` ausführen. Danach
Testbau auf physisches iPhone installieren; Modell und Apple-Sprachassets vorher
laden, genügend Speicher, normale Temperatur. iPhone/iOS/Build, Modell, Sprache,
Stromsparmodus und Startzeit notieren. Fortlaufende Sprachvorlage mit einer
hörbaren nummerierten Marke alle 15 Sekunden über ein zweites Gerät abspielen.

## Schritte und Kriterien

1. Ohne KI starten, zwei Minuten sprechen, Notiz setzen. Verkleinern, durch alle
   Reiter und Einstellungen wechseln, zurückkehren, dreimal wiederholen.
   Erwartet: dieselbe Sitzung, Notiz und Segmente; Uhr zählt; kein erneuter Start,
   kein Start-Einwilligungsblatt und keine selbstständig geöffnete Stopp-Abfrage.
2. KI anfordern, vor Bestätigung „vor Freigabe“ sprechen, dann bestätigen und
   „nach Freigabe“ sprechen. Nachweis auf `aiAnalysisGranted` samt Dateiposition
   prüfen. Erwartet: Stand/Belege nur aus vollständig freigegebenen Intervallen;
   grenzüberschreitende Segmente werden konservativ ausgeschlossen.
3. KI widerrufen, weiter sprechen, erneut freigeben. Erwartet: eigener Nachweis
   `aiAnalysisRevoked`, Audio und Transkript laufen nach Bestätigung weiter;
   kein KI-Ergebnis aus der Widerrufszeit, auch kein verspäteter Takt. Vorhandener
   Stand bleibt. Abbruch und Änderung aus manueller Pause ebenfalls prüfen.
4. Zehn Minuten manuell sperren, danach zehn Minuten eine andere App ohne Audio
   verwenden, durchgehend Sprachmarken abspielen. Erwartet: jede Marke in Audio
   und Live-Transkript (normale Erkennungslatenz zulässig), keine neue Pausenstelle;
   Uhr und CAF-Dauer unterscheiden sich höchstens um eine Anzeige-Sekunde.
   Nach Rückkehr startet das Nachholen des Stands ohne 90-Sekunden-Wartezeit und
   arbeitet nötigenfalls mehrere Promptbudgets ab.
5. Schritt 4 mit automatischer Sprachwahl und fester Sprache, jeweils Apple-
   Assets vorhanden sowie Whisper als einzigem Erkenner wiederholen. Auf Wärme,
   Warteschlangenüberlauf und `deferredRefinement` achten: verlorene Sprachmarken
   oder nur nach Aufnahmeende verfügbare Transkriptteile sind ein Fehler.
6. Anruf/Siri, Bluetooth abziehen/wechseln, konkurrierende Audio-App starten.
   Erwartet: saubere Pause mit Grund und markierter Lücke, keine weiterzählende
   Audiozeit; „Weiter“ nimmt auf derselben Dateizeitleiste wieder auf. Optional
   Audiodienste zurücksetzen; die Engine wird beim Fortsetzen neu aufgebaut.
7. Während verkleinerter Aufnahme zweite Besprechung/Diktat starten und
   Wiederherstellung auslösen. Erwartet: nur eine aktive Sitzung, keine doppelte
   Archivübernahme. Nach erzwungenem App-Ende: gesicherte Sitzung wie bisher
   einmalig übernehmen; Mikrofonaufnahme startet nicht selbstständig neu.

Fehler sind außerdem Abbruch beim Sperren, Schreibfehler unter Dateischutz,
fehlende/duplizierte Segmente, ein rückwirkender KI-Beleg oder ein Nachweis mit
falschem Anlass/Offset. Nach dem Test Original, `sitzung.json`/Archivnachweis,
Sprachmarkenliste, Logs und Beobachtungen sichern; keine Gesprächsinhalte ins Issue.

`UIBackgroundModes` enthält bereits `audio` und `processing` (auch im Generator).
Live-Whisper bleibt CPU, statt beim App-Wechsel einen Metal-zu-CPU-Neustart zu
benötigen. Der Live-Stand nutzt derzeit ausschließlich Apples Systemmodell und
pausiert im Hintergrund. PC-/Cloud-Auswertung ist hier noch kein Live-Rechenweg;
eine zukünftige Anbindung muss ihre Hintergrundfähigkeit gesondert nachweisen.
