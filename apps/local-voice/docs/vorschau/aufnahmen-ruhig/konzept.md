# Aufnahmen – ruhige Ansicht nach Yogurt-Muster (Konzept)

Stand 29.11.2026. Entwurf: Fable 5.2. Umsetzung: Opus-5.5-Worker. Revisor: Codex (GPT 6.1 Sol, Fast Mode).
Vorschau: `vorschau.html` in diesem Ordner (Umschalter oben rechts, `?s=1..6&t=light|dark`), Bilder hell/dunkel 1440 und 390 px.

## Quelle und Grenzen

- Yogurt (github.com/FrigadeHQ/yogurt, MIT, Stand v0.3.87). Übernommen werden Bedienmuster und Funktionsideen.
- Nicht übernommen: Name, Logo, Violett, Schrift, Bilder, Texte, Quelltext der Oberfläche (Electron/Tailwind passt ohnehin nicht).
  Rahmen bleibt Fluent 2, Segoe UI, Akzentfarbe aus dem Erscheinungsbild.
- Die Transkriptions-Feinmechanik (Sprachsperre, Echo-/Halluzinationsfilter, Chunker, Vokabular) läuft in lva#801 und ist hier nicht enthalten.

## Befund Ist-Stand

Die Aufnahmen-Ansicht hat drei Spalten (Projekte, Arbeitsfläche, Bedienung) und rund 25 Symbolknöpfe ohne Beschriftung.
Inhalt (Protokoll, Transkript) bekommt weniger als die Hälfte der Breite. Funktional ist Local Voice weiter als Yogurt
(Sprechertrennung, Vorlagen, Projekte, Export, Vorlesen); es fehlt die Ruhe, nicht der Umfang.

## Leitlinien

1. Eine Besprechung ist ein Blatt: Titel, eine Zeile Eckdaten, ein Reiterband, darunter nur Inhalt (max. ~820 px Lesebreite).
2. Höchstens zwei beschriftete Aktionen im Kopf. Alles andere liegt in zwei Menüs („Kopieren“, „Mehr“).
3. Werkzeuge erscheinen, wenn sie gebraucht werden: Player erst beim Abspielen, Aufnahme-Kapsel nur während der Aufnahme, Fragen als schwebendes Feld.
4. Keine Funktion entfällt. Jede heutige Aktion bekommt einen festen Platz (Tabelle unten).
5. Tastatur zuerst: Strg+K Suche und Befehle, Strg+J Fragen, Strg+F im Transkript, Strg+N neue Aufnahme.

## Aufbau

| Bereich | Inhalt |
|---|---|
| Modulleiste (252 px, einklappbar) | Suchfeld (Strg+K), Alle Aufnahmen, Fragen, Projekte mit Farbe und Zähler, Neues Projekt, Zuletzt (3–5), Papierkorb |
| Wegzeile | Zurück/Vor, Projekt › Titel, „Mehr“-Menü |
| Kopf | Titel (28 px), rechts „Aufnahme fortsetzen“ und „Kopieren ▾“; darunter Marken: Datum, Teilnehmende, Projekt, Sprache |
| Reiterband | Transkript · Meine Notizen · Protokoll (weitere Reiter wie Folien/Dokumente nur, wenn vorhanden); rechts Suche, Neu schreiben, Bearbeiten |
| Statuszeile | „Auf diesem Gerät gespeichert · Dauer · KI-Texte können Fehler enthalten“, rechts „Fragen Strg+J“ |
| Schwebend | Wiedergabe-Leiste, Aufnahme-Kapsel, „Zum Neuesten“, Fragen-Feld, Rückgängig-Hinweis |
| Übersicht | „Als Nächstes“ aus dem Kalender (Mitschreiben, Beitreten, Vorbereiten), darunter Aufnahmen nach Tagen |

## Wohin wandert, was es heute gibt

| Heute | Künftig |
|---|---|
| Spalte „Bedienung“: Aufnahme starten | Kopf „Aufnahme fortsetzen“ bzw. Übersicht „Neue Aufnahme“ |
| Datei importieren, Link (YouTube) | Übersicht „Neue Aufnahme ▾“ und Strg+K |
| Spur-Player | schwebende Wiedergabe-Leiste; bei zwei Spuren Umschalter Ich/Gegenseite in der Leiste |
| Herunterladen, E-Mail, Kopieren, Export | Menü „Kopieren ▾“ (Protokoll, Transkript, Notizen kopieren; Als Markdown speichern; Exportieren …; Per E-Mail) |
| Sprecher, Teilnehmende | Marke „Teilnehmende“ öffnet das bestehende Feld |
| Notizen / KI-Notizen / Fragen (rechts) | „Meine Notizen“ als Reiter; KI-Notizen unter „Protokoll“ (Umschalter Vorlage); Fragen als schwebendes Feld |
| Protokoll-Symbolleiste (8 Knöpfe) | drei Symbole rechts im Reiterband, Rest im Menü „Mehr“ (Vorlesen, Neu transkribieren, Zuschneiden, Übersetzen, Nachfassen, Details, In den Papierkorb) |
| Fortschritt/Warteschlange | eine Zeile unter dem Reiterband, nur solange etwas läuft |

## Neue Funktionen (nach Yogurt)

- Suche und Befehle (Strg+K): Titel, Notizen, Transkriptstellen, dazu Befehle.
- Suche im Transkript (Strg+F) mit Treffernavigation; Klick auf eine Zeile spielt ab.
- Fragen mit Umfang (diese Aufnahme, Projekt, alle) und Quellenangabe mit Zeitmarke.
- Live-Ansicht: vorläufige Zeile in Grau, „Zum Neuesten“, Kapsel mit Pegel, Pause, Beenden.
- Papierkorb mit Rückgängig statt Bestätigungsdialog.
- Automatisch beenden, wenn das Gespräch endet (mit Nachfrage bei selbst gestarteten Aufnahmen).

## Ergebnis der Entwurfsprüfung (Codex, 29.11.2026, Kommentar an lva#1022)

Geändert gegenüber dem ersten Entwurf:

- Reihenfolge: Y1 → Y3 → Y4 → Y5 → Y2 → Y6 → Y7 → Y8 → Y9. Die Spalte „Bedienung“ wird in Y1 einklappbar
  und entfällt erst in Y2, wenn Fragen (Y3), Wiedergabe (Y4) und Aufnahme-Kapsel (Y5) ihren neuen Platz haben.
- Y1 bezieht `MinutesView` ein (Kopieren, Exportieren, Vorlesen liegen dort lokal).
- Y9 bekommt einen eigenen, nicht zerstörenden Papierkorbpfad (`deleted_at` ist vorhanden, keine Migration).
  Der heutige Löschbefehl räumt Kinddaten und Audio ab und wird nicht wiederverwendet. Aufbewahrungsfristen
  gelten auch im Papierkorb. Alt gelöschte Einträge werden nicht als wiederherstellbar angeboten.
- Y10 ist zurückgestellt. Das Ereignis `Ended` der Gesprächserkennung bedeutet nicht „Gespräch beendet“ und
  beruht auf Daten fremder Prozesse. Neuer Ansatz: nur eigene Signale (Stille auf beiden eigenen Spuren über
  eine einstellbare Dauer, Terminende aus dem Kalender), immer als Vorschlag mit Rückfrage.

Bisher nicht zugeordnete Funktionen und ihr Platz:

| Funktion heute | Künftig | Paket |
|---|---|---|
| Verarbeitung pausieren, fortsetzen, stoppen | Fortschrittszeile unter dem Reiterband mit „Pause“ und „Stopp“ | Y3 |
| Warteschlange: vorziehen, entfernen | Fortschrittszeile, Knopf „Warteschlange (n)“ öffnet eine Liste | Y3 |
| Fassungen vergleichen | Menü „Mehr“ | Y1 |
| Sprecher benennen | Marke „Teilnehmende“ | Y1 |
| Vorlage wählen und verwalten | Reiter „Protokoll“, Umschalter Vorlage | Y1 |
| Audio anhängen, Folien erkennen | Menü „Mehr“ | Y1 |
| Aufnahme-, Speicher- und Ausfallwarnungen | Hinweisleiste über dem Blatt, während der Aufnahme zusätzlich an der Kapsel | Y5 |
| Mikrofonwahl, automatische KI-Notizen | „Neue Aufnahme ▾“ und Menü der Kapsel | Y5 |
| Teilnehmerhinweis (PR #504) | in der Kapsel und im Startdialog, unverändert bedienbar | Y5 |
| Vorbereitungskarte (PR #505) | oben in „Meine Notizen“, in der Übersicht unter „Als Nächstes“ | Y2/Y6 |

Weitere Regeln: Fragen-Feld nutzt die bestehenden Chat-Umfänge, kein zweites Backend. Ungespeicherte Notizen und
laufende Antworten bleiben beim Umbau eingehängt. Neue Texte nehmen Rücksicht auf die Umbenennung „Gespräche“ (#656).
Der Papierkorb-Eintrag in der Modulleiste (Y6) wird erst mit Y9 sichtbar.

## Pakete (je ein kleiner PR, in der Reihenfolge der Tabelle)

| Nr. | Inhalt | Hotfix-fähig |
|---|---|---|
| Y1 | Ruhiger Kopf: Titel, Marken, zwei Aktionen, Menüs „Kopieren“ und „Mehr“; „Bedienung“ einklappbar | ja |
| Y3 | Statuszeile, Fortschrittszeile mit Steuerung, schwebendes Fragen-Feld (Strg+J) | ja |
| Y4 | Schwebende Wiedergabe-Leiste, Zeile anklicken spielt ab | ja |
| Y5 | Aufnahme-Kapsel, Live-Ansicht, Warnungen, Mikrofonwahl | ja |
| Y2 | Ein Blatt: Reiterband mit „Meine Notizen“, Spalte „Bedienung“ entfällt, Lesebreite | ja |
| Y6 | Modulleiste und Übersicht nach Tagen mit „Als Nächstes“ | ja |
| Y7 | Suche und Befehle (Strg+K) | ja, wenn ohne neue Abhängigkeit |
| Y8 | Suche im Transkript (Strg+F) | ja |
| Y9 | Papierkorb mit Rückgängig, eigener Backend-Pfad | ja (keine Migration) |
| Y10 | Beenden vorschlagen bei Stille oder Terminende | zurückgestellt |

Jedes Paket: i18n (en Quelle, de), Playwright-Test, Bilder hell/dunkel unter `docs/vorschau/aufnahmen-ruhig/`,
bestehende Tests des Moduls bleiben grün oder werden mit Begründung angepasst. Keine neuen Abhängigkeiten.

## Gemeinsamer Besprechungsraum (Epic lva#1034), Stand nach Codex-Prüfung

- Yjs mit eigener Anbindung an Block-Editor und Protokoll-Textfeld; WebSocket-Relay als Container, am Hub HTTP-Polling
  als Rückfall, SSE erst nach Nachweis am Hosting.
- Sicherheit (K0-Pflicht): Inhalte nach Rechtegrenzen trennen, Transkript separat verschlüsseln, Rechte vor dem Anwenden
  prüfen, Schlüsselwechsel beim Widerruf, Bedrohungsmodell für Metadaten und Client-Auslieferung, Vorlage ADR-0028 E3.8,
  Abweichung von ADR-0022 ausdrücklich entscheiden.
- Aufgaben-Board (K8): ohne Migration in `meetings.metadata_json.kanban` (versioniert), Modell wie wai-planner.
- Whiteboard (K9): Excalidraw 0.18.1 nur mit Bedingungen: Liberation-Schrift klären oder ersetzen, Notices-Generator um
  Schriften und Bundle erweitern, alle Assets lokal ohne CDN-Rückfall, Bibliotheks-Browser, Einbettungen und KI aus,
  Lazy-Chunk. Die App läuft auf React 18.
