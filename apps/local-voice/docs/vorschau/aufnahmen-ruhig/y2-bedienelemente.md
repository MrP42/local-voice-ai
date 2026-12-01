# Y2 – Aufnahme als ein Blatt (lva#1024)

Die Detailansicht hat keine Spalte „Bedienung“ und keine untere Teilung mehr.
Der Inhalt steht mit maximal 820 px Breite im Blatt. Fluent-Reiter, Segoe UI,
Akzentfarbe und die vorhandenen Handler bleiben erhalten. Die Übersicht ohne
gewählte Aufnahme behält ihren bisherigen Aufbau; ihre Ablösung gehört zu Y6.

## Inventar der bisherigen Bedienung und neuer Ort

| Bisheriges Element | Neuer Ort in der Detailansicht |
|---|---|
| Aufnahme starten; Startdialog öffnen | Aufnahmezeile über dem Blatt; gleicher Startdialog |
| Datei importieren | Aufnahmezeile über dem Blatt; außerdem bisheriger Importweg per Ablage/Befehlssuche |
| YouTube-Link einfügen | Aufnahmezeile über dem Blatt; außerdem Befehlssuche |
| Titel, Projekt, Vorlage, System-Audio, mehrere Personen, Einwilligung vor dem Start | Unverändert im Startdialog |
| Laufzustand, Uhr und Pegel | Aufnahmezeile über dem Blatt |
| Aufnahme pausieren, fortsetzen und beenden | Aufnahmezeile über dem Blatt, unabhängig vom gewählten Reiter |
| Hinweis zur Aufnahme/Chat-Verarbeitung | Aufnahmezeile und Startdialog |
| Mikrofon bei Ausfall wählen | Warnung an der Aufnahmezeile, öffnet die bestehenden Einstellungen |
| Aufnahme-, Speicher-, Ausfall- und KI-Notizen-Statusmeldungen | Über dem Blatt in derselben dauerhaft eingehängten Aufnahmekarte |
| Mikrofon-/Import-Spur-Player | Wiedergabe-Leiste; „Mehr → Wiedergabe öffnen“ oder Zeitmarke/Transkriptzeile |
| Gegenseite-Spur-Player | Spurwahl in derselben Wiedergabe-Leiste |
| Wiedergabeposition, Pause/Weiter, Tempo, Sprünge, Schließen | Wiedergabe-Leiste; dieselben Audioquellen, keine zweite Wiedergabe |
| Fortschritt mit Pause/Fortsetzen und Stopp | Bestehende Fortschrittszeile unmittelbar unter dem Reiterband |
| Warteschlangenposition und Grund | Fortschrittszeile |
| Warteschlange: vorziehen und entfernen | Liste unter „Warteschlange (n)“ in der Fortschrittszeile |
| Exportieren | „Kopieren → Exportieren …“ |
| Follow-up-Mail | „Kopieren → Per E-Mail“ |
| Transkript mit Zeitmarken kopieren | „Kopieren → Transkript kopieren“ |
| Nur Text kopieren | „Kopieren → Nur Text kopieren“ |
| Transkript als Datei speichern | „Kopieren → Transkript speichern …“ |
| Personen verwalten | „Mehr → Personen“; zusätzlich Marke „Teilnehmende“ |
| Fragen öffnen/schließen | Statuszeile „Fragen“, Strg+J/⌘J und „Mehr → Fragen“; schwebendes Feld |
| Neu transkribieren | „Mehr → Neu transkribieren …“ |
| Aufnahme zuschneiden | „Mehr → Aufnahme zuschneiden …“ |
| Audiodatei anhängen | „Mehr → Audiodatei anhängen …“, wenn die Quelle es erlaubt |
| Fassungen vergleichen | Reiter Vergleich und „Mehr → Fassungen vergleichen“, wenn Fassungen vorhanden |
| Übersetzen | „Mehr → Übersetzen nach …“ |
| KI-Notizen neu erzeugen | „Mehr → KI-Notizen neu erzeugen“; zeigt Protokoll → KI-Notizen |
| Protokoll neu erzeugen | „Mehr → Protokoll neu erzeugen“ |
| Neu erzeugen mit Vorlage | „Mehr → Neu erzeugen mit Vorlage …“ |
| Vorlage wählen | Umschalter Vorlage im Protokoll und „Mehr → Vorlage wählen …“ |
| Vorlagen verwalten | „Mehr → Vorlagen verwalten …“ |
| Sprecher benennen | Marke Teilnehmende und „Mehr → Sprecher benennen …“ |
| Folien erkennen | „Mehr → Folien erkennen“, wenn Video vorhanden |
| Umbenennen | Titel, F2 und „Mehr → Umbenennen“ |
| In Projekt verschieben | Projektmarke und „Mehr → In Projekt verschieben …“ |
| Details | Datumsmarke und „Mehr → Details …“ |
| Löschen | „Mehr → Besprechung löschen …“; bisherige Bestätigung bis Y9 |
| Meine Notizen mit Block-Editor, Aufgaben, Zeitmarken und Autosave | Eigener Blattreiter „Meine Notizen“; bleibt beim Reiterwechsel eingehängt |
| KI-Notizen mit Bearbeitung, Quellen, Aufgaben und Export | Protokoll → KI-Notizen; bleibt beim Reiterwechsel eingehängt |
| Protokoll/Dokument kopieren, speichern, exportieren und per E-Mail | Menü Kopieren im Kopf; vorhandene Dokument-Handler |
| Protokoll/Dokument vorlesen, Audio speichern, bearbeiten und neu erzeugen | Menü Mehr im Kopf; vorhandene Dokument-Handler |

## Anschlussstellen und Entscheidungen

- `MeetingDetail.participantNoticeSlot`: benannte React-Prop mit Kommentar für
  #504 (Hinweis an Teilnehmende), vor dem Kopf des Blatts.
- `MeetingDetail.errorCodesSlot`: benannte React-Prop mit Kommentar für #505
  (Fehlercodes), unmittelbar unter der Fortschrittszeile.
- Beide Props sind optional und standardmäßig leer. Keine Backend-Schnittstelle
  vorweggenommen. Der ältere Konzepttext nennt bei #505 eine Vorbereitungskarte;
  dieser Auftrag verlangt ausdrücklich den Anschluss für Fehlercodes.
- Die Spur-Player sind als Bedienoberfläche verborgen. Ihre bestehenden
  Audioelemente/Handles bleiben als Quellen für Leiste, Zeitmarken, Zuschneiden
  und Spurwechsel erhalten; so bleibt der bestehende Freigabepfad erhalten.
- KI-Notizen liegen als Unteransicht im Protokoll. Quellen springen zum Transkript;
  der KI-Notizen-Zustand bleibt dabei eingehängt. Ein neues Backend ist nicht nötig.

## Prüfung und Vorschaubilder

- `node --test tests/unit/meetingOneSheet.test.mjs` prüft den neuen gespeicherten
  Reiter mit Gegenprobe: dieselbe Prüfung ohne die neue Y2-Bedingung muss scheitern.
- `meeting-one-sheet.spec.ts` prüft 1440/390 px, Reiter und Tastatur, Entwurfserhalt,
  Lesebreite, Mehr/Wiedergabe, fehlendes Audio und Fragen-Erhalt. Ohne Y2 fehlen
  Reiter/Einblattansicht/Menüeintrag: diese Regressionstests sind dann rot.
- Bestehende Meeting-Specs werden an die neuen Orte angepasst, statt gestrichen.
- Vite separat starten, `LV_DEV_PORT` passend setzen und
  `node scripts/vorschau-y2.mjs` aus `apps/local-voice` ausführen. Das Skript nutzt
  die synthetischen Meeting-Attrappen und schreibt
  `y2-blatt-{1440,390}-{hell,dunkel}.png` in diesen Ordner. Es lädt nichts herunter.
- Builds, Typecheck, Playwright und Bilder werden laut Auftrag anschließend vom
  ausführenden Thread geprüft; hier keine laufende App oder Server angerührt.

## Geänderte Dateien und empfohlene Läufe

Frontend (`src/components/settings/meetings/`): `RecWorkspace.tsx`,
`MeetingDetail.tsx`, `MeetingHeader.tsx`, `MeetingActions.tsx`,
`MeetingsSettings.tsx`, `ProgressLine.tsx`. Außerdem `src/lib/meetingTabs.ts`
und `src/i18n/locales/{en,de}/translation.json`.

Neu: dieses Inventar, `scripts/vorschau-y2.mjs`,
`tests/meeting-one-sheet.spec.ts`, `tests/unit/meetingOneSheet.test.mjs`.

Angepasste vorhandene Specs (unter `tests/`, jeweils `.spec.ts`):
`meeting-a11y`, `meeting-chat`, `meeting-command-search`, `meeting-empty-entry`,
`meeting-header`, `meeting-layout`, `meeting-live-narrow`, `meeting-notes`,
`meeting-play-dock`, `meeting-player`, `meeting-progress`, `meeting-screens`,
`meeting-slides`, `meeting-status-ask`, `meeting-tabs-g4`, `meeting-translation`,
`meeting-trim`, `projekte-recherche`, `youtube-source`.

Zuerst Typecheck und `meeting-one-sheet.spec.ts`, danach die oben genannten
angepassten Specs zusammen mit `meeting-quiet-header.spec.ts` und
`meeting-transcript-find.spec.ts` laufen lassen. Bestehende Testfälle wurden
beibehalten; entfallene Spalten-Annahmen prüfen nun die neuen Bedienwege.
Die reine Node-Prüfung benötigt in dieser Sandbox
`node --test --test-isolation=none tests/unit/meetingOneSheet.test.mjs`, weil
der normale Test-Runner keinen Kindprozess starten darf (`EPERM`).

Offen sind der tatsächliche Browserlauf, Typecheck und der visuelle Vergleich
mit den vier anschließend zu erzeugenden Bildern. Keine Änderungen an Backend,
Abhängigkeiten oder Migrationen; keine Git-Schreibaktionen.
