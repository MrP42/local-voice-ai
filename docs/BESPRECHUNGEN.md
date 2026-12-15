# Besprechungen aufnehmen, ordnen und wiederfinden

Kurzanleitung für die Seite **Aufnahmen** in der Seitenleiste (Stand 30.09.2026).
Alles läuft auf diesem Rechner, ohne Konto, ohne Abo und ohne Bot im Videocall. Was
noch nicht geht, steht in [KNOWN-LIMITATIONS.md](KNOWN-LIMITATIONS.md#besprechungen-stand-2026-09-29).

## Die Seite im Überblick

Drei Spalten, jede scrollt für sich; Breiten, Auswahl und Reiter bleiben über einen Neustart erhalten.

- **Projekte** (links): „Alle Aufnahmen“, „Ohne Projekt“ und Ihre Projekte, darunter ihre Besprechungen, oben Suche und Filter; **Als Nächstes** zeigt den nächsten Termin.
- **Arbeitsfläche** (Mitte): Titel und die Reiter **Notizen**, **KI-Notizen**, **Protokoll**.
- **Bedienung** (rechts): Aufnahme, Import, Symbolzeile und Menü **☰** (Neu transkribieren, Vorlage, Verschieben, Details, Löschen); darunter **Transkript** und **Fragen**.
- **Schmales Fenster** (neben dem Videocall): Projekte in einer Schublade, Arbeitsfläche und Transkript teilen sich die Höhe.

## Aufnehmen und mitschreiben

1. In der Bedienung **Aufnahme starten** wählen; der Startdialog fragt Titel, Projekt und Vorlage
   (oder unter **Als Nächstes** einen Kalendertermin aufnehmen, siehe unten).
2. Beim ersten Start bestätigen Sie, dass **alle Beteiligten zugestimmt haben** (§ 201 StGB). Die App
   hält einen Hinweistext zum Kopieren in den Meeting-Chat bereit.
3. **System-Audio (Gegenseite) mitschneiden** ist vorgewählt: Mikrofon = „Ich“, Systemton = „Gegenseite“.
   Ohne Kopfhörer rechnet die **Echo-Unterdrückung** die Lautsprecher aus Ihrer Spur, damit nichts doppelt steht.
4. Im **Notizblock** genügen Stichpunkte. Jeder Punkt merkt sich die Aufnahmezeit; Aufgaben lassen sich abhaken.
   Der Block wird laufend gesichert, auch bei einem Absturz.
5. Das **Live-Transkript** erscheint mit wenigen Sekunden Verzögerung. Zeigt die Warnleiste „kein Signal“
   oder „übersteuert“, stimmt am Mikrofon oder am Systemton etwas nicht.
6. **Beenden**: Ein **Enddurchlauf** mit einem genaueren Modell ersetzt das Live-Transkript
   (Einstellungen → Diktat → Besprechungen → Enddurchlauf; „Aus“ behält das Live-Transkript).

Während einer Aufnahme ist das Diktat gesperrt. Dateien (Audio, Video, VTT, SRT) importieren Sie mit dem Symbol
**Datei importieren** (auch mehrere auf einmal) oder indem Sie sie auf die Arbeitsfläche ziehen; sie landen im
gewählten Projekt. Bei laufender Verarbeitung: **Pausieren** gibt den Rechner frei, **Stoppen** behält das bisherige Transkript.

**Wiederholungsschleifen:** Die Erkennungsmodelle Nemotron und Parakeet bleiben an unsicheren Stellen manchmal an einem
Wort hängen und wiederholen es bis zu zehnmal („if if if if if“, „s s s s sort“). Beim Erzeugen eines Transkripts
(Aufnahme, Neu-Transkription, Import, YouTube, Diktat) fasst die App solche Läufe zusammen: ab **vier** gleichen Wörtern
in Folge bleibt eines, ein Wortbruchstück vor seinem Wort („cre cre cre created“) entfällt. Bis zu drei Wiederholungen
(„no no no“), Zahlen, Lachen („ha ha ha“) und getrennte Sätze („Go. Go. Go. Go.“) bleiben unverändert. Bereits gespeicherte
Transkripte, Anzeige und Export werden **nicht** nachträglich verändert; **Neu transkribieren** wendet die Zusammenfassung an.

### Import-Warteschlange und gleichzeitige Transkriptionen

- Weitere Dateien lassen sich **jederzeit** hinzufügen. Jede bekommt sofort ihre Besprechung (Status **Wartet**, Platz in
  Liste und Kopf) und läuft in der Reihenfolge des Hinzufügens. Wartende ziehen Sie nach vorn oder nehmen sie heraus
  (Kontextmenü oder Bedienspalte; herausgenommen = abgebrochen, **Wieder einreihen** stellt sie hinten an); eine laufende stoppen Sie wie bisher.
- Die Warteschlange steht in der Datenbank und übersteht einen Neustart. Lief eine Datei beim Absturz noch vor dem ersten
  Audio (Dekodieren), wartet sie wieder an ihrer Stelle; hatte sie schon Audio und Teiltranskript, holt die
  Wiederherstellung nach einem Absturz den Rest nach. Eine Datei, die vor ihrem Start gelöscht wurde, scheitert sichtbar
  („Die Datei wurde gelöscht oder verschoben …“), die Warteschlange läuft weiter.
- **Aufnahme hat Vorrang:** Während einer Live-Aufnahme beginnt nichts Neues, laufende Importe halten am nächsten Block an
  und setzen danach fort. Die gemeinsame Engine gehört in dieser Zeit der Aufnahme, und eine zweite würde Rechenzeit und
  Grafikspeicher nehmen, die das Mitschreiben in Echtzeit braucht.
- **Gleichzeitige Transkriptionen** (Einstellungen → Diktat → Besprechungen, 1 bis 3, Standard 1): transcribe.cpp erlaubt je
  Modell nur einen laufenden Aufruf, echte Gleichzeitigkeit braucht ein **eigenes Modell je Lauf** und damit das Modell noch
  einmal im Speicher. Ein weiterer Lauf beginnt nur, wenn RAM (Modellgröße × 1,5 + 512 MB, plus Systemreserve: ein Fünftel des Gesamtspeichers, 3 bis 6 GB) und bei
  GPU-Modellen der freie Grafikspeicher (Modell × 1,25 + 1 GB) reichen; sonst wartet die Datei („Wartet auf Arbeitsspeicher“).
  Es lädt immer nur eine weitere Engine zugleich. Laufende Läufe werden nie abgebrochen, auch nicht bei knappem Speicher.

### Metadaten bearbeiten

**Details → Bearbeiten** ändert Titel, **Beschreibung** (mehrzeilig, bis 4 000 Zeichen), Datum und Uhrzeit, Teilnehmende (vorhandene
Personen) und Projekte in einem Schritt (alles oder nichts). Dateiname und Quelle bleiben unverändert. Die Beschreibung
ist durchsuchbar (Suche zeigt „Treffer in: Titel oder Beschreibung“) und Hintergrund für Chat (Karte der Besprechung),
KI-Notizen, Protokoll, Follow-up und den lokalen MCP-Server (`list_meetings`, `get_meeting`).

## KI-Notizen und Vorlagen

Nach dem Stopp macht die KI aus Ihren Stichpunkten und dem Transkript geordnete Notizen
(Reiter **KI-Notizen**). Automatisch nur, wenn ein Sprachmodell eingerichtet ist (Einstellungen → Sprachmodelle);
sonst per **KI-Notizen erzeugen**.

- **Ihr Text bleibt Ihr Text**: Er wird nie verändert und ist vom KI-Text (grau) unterscheidbar.
- **Jede KI-Aussage hat einen Beleg.** Ein Klick auf die Quelle springt ins Transkript und ins Audio.
  Einträge „ohne Beleg“ sind markiert und wollen selbst geprüft werden.
- Klicken zum Bearbeiten; danach zählt der Eintrag als Ihr Text. Mit einer Anweisung (z. B. „kürzer“)
  lassen sich die Notizen umschreiben. Aufgaben stehen als Checkliste da.
- **Vorlagen** legen die Abschnitte fest. Mitgeliefert sind acht deutsche (Allgemein, Kundengespräch, Jour fixe,
  Projekt-Kickoff, Interview, Workshop, Lenkungskreis). Gewechselt wird im Menü ☰ (**Vorlage wechseln …**); „Automatisch“ wählt nach Inhalt.
  **Vorlagen verwalten …**: eigene anlegen, duplizieren, als Datei (`.lvtemplate.json`) austauschen.
  Die Standardvorlage wählen Sie in den Einstellungen.

## Sprache, Übersetzung und Grundlage

**Sprache.** Beim Import und bei der Neu-Transkription bestimmt die App die Sprache der Aufnahme (Einstellung
„Transkriptionssprache: Automatisch erkennen“): eine kurze Hörprobe läuft durch das geladene Modell; hat es eine eigene
Spracherkennung (Whisper, Qwen3-ASR, Parakeet v3 als GGUF), zählt sie, sonst wird die Sprache am Text geschätzt. Das
Modell bleibt, wenn es die Sprache kann (Deutsch: das bisherige Standardmodell); sonst nimmt die App ein installiertes
mehrsprachiges Modell, nur wenn der Speicher reicht. **Ihre Wahl hat immer Vorrang**: ein von Ihnen gewähltes Modell, eine feste
Sprache in den Einstellungen und eine im Chip gesetzte Sprache werden nie überstimmt (widerspricht der Text einer festen
Einstellung deutlich, zeigt der Chip die Sprache des Textes und nennt die Einstellung). Die Sprache steht als **Chip im
Kopf** (z. B. „Englisch“); ein Klick zeigt die Herkunft (Spracherkennung des Modells, am Text geschätzt, von Ihnen gewählt)
und erlaubt die Korrektur, auf Wunsch gleich mit **Neu transkribieren** und dem passenden Modell. Die Neu-Transkription legt
eine neue Fassung an; die bisherige bleibt.

**Übersetzen.** Menü ☰ → **Übersetzen nach …** (auch im Fassungs-Chip und im Sprach-Dialog): Das lokale Sprachmodell übersetzt
das Transkript Satz für Satz in die Zielsprache und legt eine **neue Fassung** („Übersetzung“) an. Zeitmarken und Sprecher
bleiben, das **Original bleibt unverändert und aktiv** und ist jederzeit über den Fassungs-Chip wählbar. Der Lauf ist ein
Auftrag mit Fortschritt, Pause und Stopp; ein Stopp, ein Fehler oder ein Absturz legt keine Fassung an. Jeder Satz wird auf
**Zahlen, Eigennamen und Satzanzahl** geprüft; Abweichungen sind im Reiter **Vergleich** Satz für Satz neben dem Original
markiert (mit Zeitmarke und Grund), nie still verworfen. Die Herkunft (Modell, Token, Ausgangsfassung, Zeitpunkt) steht
im Menü **Herkunft**.

**Grundlage und Sprache von Protokoll und KI-Notizen.** Beim Erzeugen (Menü ☰ → **Neu erzeugen mit Vorlage …**) wählen Sie
die **Fassung** (Original oder Übersetzung; Standard: die aktive) und die **Sprache des Dokuments** (Standard: Ihre letzte Wahl,
sonst die Sprache der App). Der Prompt fordert die Sprache ausdrücklich. Beides steht im Kopf des Protokolls
(„Grundlage: Original (Englisch) · Protokoll auf Deutsch“), über den KI-Notizen und im Info-Dialog.
## Mehrere Aufnahmen gemeinsam protokollieren (Projekt-Protokoll)

In einem Projekt lassen sich mehrere Aufnahmen zu **einem** Protokoll oder **einer** Zusammenfassung verbinden.

1. Projekt wählen, dann ☰ → **Gemeinsam protokollieren** (oder Rechtsklick auf das Projekt). In der Liste erscheinen Häkchen,
   oben stehen der Zähler sowie **Alle** und **Keine**. Nur Aufnahmen **mit Transkript** sind wählbar; die anderen stehen
   ausgegraut mit ihrem Grund („Kein Transkript“, „Läuft noch“, „Leer“).
2. **Gemeinsam protokollieren …** (ab zwei Aufnahmen): Vorlage wählen (auch **Automatisch**, dann nach dem Inhalt aller
   Aufnahmen) und die Art, **Protokoll** (die Abschnitte der Vorlage, ausführlich) oder **Zusammenfassung** (dieselben
   Abschnitte, knapp).
3. Die Aufnahmen werden nach Datum zusammengeführt, je Aufnahme ein Block mit Kopfzeile; ist alles zu lang für einen
   Durchlauf, nutzt die App dieselbe Block- und Verdichtungslogik wie beim Einzelprotokoll. Fortschritt und **Stopp** stehen
   wie bei der Einzelverarbeitung in der Arbeitsfläche und im Projekt; Pausieren gibt es wie dort nicht. Der Lauf gehört
   dem Programm, ein Seitenwechsel ändert nichts daran.
4. Das Ergebnis steht **im Projekt** als Eintrag „Projekt-Protokoll“ (oder „Projekt-Zusammenfassung“), lässt sich erneut
   öffnen, kopieren und als Word, Text oder Markdown herunterladen. **Jede Aussage nennt ihre Quelle** (Aufnahme und Zeit);
   ein Klick öffnet die Aufnahme und springt im Transkript und im Ton an die Stelle. Aussagen ohne Beleg sind markiert.
   **Herkunft** zeigt Modell, Vorlage, Zeitpunkt und Verfahren; Lücken (ein Teil ließ sich nicht auswerten) stehen im Dokument.

Eine Aufnahme ohne Transkript weist den ganzen Lauf ab, es wird nichts halb geschrieben. Löschen Sie das Dokument, bleiben
die Aufnahmen unverändert; Löschen Sie das Projekt, verschwinden seine Projekt-Protokolle aus der Liste (die Zeilen bleiben
in der Datenbank).

## Sprecher

Nach dem Stopp, beim Import und bei der Neu-Transkription trennt ein lokales Modell die Sprecher je Kanal
(bis zu vier) und beschriftet sie „Gegenseite 1“, „Person 2“ usw. Im Transkript klicken Sie auf den
Sprecher, um ihn zu **benennen**, mit einem anderen **zusammenzuführen** oder **nur ein Segment** umzuhängen. Namen
überstehen eine Neu-Transkription. Sitzen mehrere Personen am selben Mikrofon, aktivieren Sie
**Mehrere Personen am Mikrofon**. Ausschalten: Einstellungen → Diktat → Besprechungen → Sprecher automatisch trennen.
Das Modell (NVIDIA Sortformer) wird bei Bedarf geladen; seine Lizenz steht unter Info → Danksagungen.

**Zusammenführen und Trennen** geht auch in der Tabelle „Sprecher & Redeanteile“ im Protokoll: Steht derselbe
Name mehrfach da, bietet ein Hinweis an, die Zeilen zu einem Sprecher zusammenzuführen. Der Knopf neben dem
Namensfeld führt eine Zeile mit einem anderen Sprecher derselben Spur zusammen, auch „Aufnahme“ (Stellen ohne
Sprecher). Es bleibt der Sprecher mit der längeren Redezeit, ein vergebener Name geht nicht verloren. Die Änderung gilt
in der ganzen Besprechung (Transkript, Protokoll, KI-Notizen, Fragen, Export). Direkt danach gibt es „Rückgängig“,
später steht unter dem Namen „Zusammengeführt aus … Trennen“. Eine neue Sprechertrennung oder Neu-Transkription
beginnt von vorn, ältere Zusammenführungen lassen sich danach nicht mehr trennen.

**Gleiche Stimmen erkennen**: Teilt die Sprechertrennung eine Person auf, schlägt die Tabelle das Zusammenführen vor
(„„Person 3“ und „Patrick Wolff“ klingen gleich (87 % ähnlich). Ist das dieselbe Person?“). Dafür rechnet ein kleines
lokales Modell (CAM++, Apache-2.0, 30 MB, nur per Knopf in Einstellungen → Diktat → Besprechungen → Stimmmodell) je
Sprecher einen Stimmabdruck aus bis zu 60 s seiner längsten Sätze. Vorgeschlagen wird ab 65 % Ähnlichkeit und mindestens
8 s Sprache je Sprecher, nur innerhalb derselben Spur und nicht, wenn beide Sprecher schon verschiedene Namen haben.
„Verschiedene Personen“ verwirft den Vorschlag bis zur nächsten Sprechertrennung. Die Abdrücke bleiben im
Arbeitsspeicher, werden nie gespeichert und nie mit anderen Besprechungen verglichen; gespeichert wird nur, welche
Vorschläge verworfen wurden. Stimmprofile über Besprechungen hinweg: [Konzept](konzept-stimmprofile.md) (Schritt 2b).

## Chat und Suche

- **Suche** (oben in der Projekte-Spalte): Stichworte im gewählten Projekt (oder über „Alle Aufnahmen“), Filter nach Zeitraum, Quelle und „Mit Notizen“.
  Mit dem Suchmodell **BGE-M3** (einmalig 635 MB, Einstellungen → Besprechungen → Semantische Suche) findet sie
  auch nach Bedeutung.
- **Projekte**: Eine Besprechung kann in mehreren Projekten liegen. Ziehen auf ein Projekt verschiebt, **Strg+Ziehen** legt dazu;
  ohne Maus über ☰ → **In Projekt verschieben …**. Löschen eines Projekts löscht keine Besprechung.
- **Fragen** (Reiter rechts, Strg+J) öffnet den Chat zu einer Besprechung, auch während der Aufnahme, oder über alle
  Besprechungen eines Projekts (Symbol **Alle Besprechungen fragen**). Jede Antwort zitiert Stellen, die zum Transkript und Audio springen. Findet die
  App nichts, sagt sie das. **Recipes** (Eingabe „/“) sind gespeicherte Fragen mit Variablen wie Person,
  Ordner oder Zeitraum, etwa „Offene Aufgaben von … seit …“.
- Antwortet ein **externer** Anbieter, steht das in einer Leiste und Sie bestätigen einmal je Anbieter.

## Kalender und Erkennung

- **Kalender verbinden** (Einstellungen → Diktat → Besprechungen): ICS-Adresse von Outlook, Google, iCloud oder
  Nextcloud einfügen; der Dialog erklärt, wo Sie sie finden. Die Adresse wird verschlüsselt (Windows-Benutzerkonto)
  gespeichert. Termine kommen alle 15 Minuten und liefern Titel und Teilnehmende.
- **Als Nächstes** (Projekte-Spalte) zeigt den nächsten Termin mit „Termin aufnehmen“.
- Eine Minute vor Beginn erscheint ein **Hinweisfenster** mit „Aufnahme starten“, nur bei Besprechungen
  (ab zwei Teilnehmenden oder mit Beitritts-Adresse) und nie während einer Aufnahme.
- **Laufende Besprechungen erkennen**: Nutzt ein Programm das Mikrofon (Teams, Zoom, Webex, Browser …),
  fragt die App, ob sie aufnehmen soll. Sie startet nie von selbst; gelesen wird nur das Windows-Nutzungsprotokoll.

## Export und Follow-up

- **Exportieren** (Symbol in der Bedienung): Word, Text, Markdown, HTML, PDF, SRT, VTT oder JSON. Sie wählen die Teile (Notizen,
  Transkript …). Untertitel enthalten nur das Transkript; Audio wird nie exportiert. **Formatiert kopieren**
  legt HTML und Klartext in die Zwischenablage.
- **Follow-up-Mail**: Die App schreibt einen Entwurf. Sie prüfen ihn und wählen **Kopieren**, **Im Mailprogramm
  öffnen** oder **Als .eml speichern**. Versendet wird nie automatisch.

## MCP (in Arbeit)

Ein lokaler, nur lesender MCP-Server soll Claude, Codex und ähnlichen Werkzeugen Zugriff auf Ihre
Besprechungen geben. Er ist im Entwurf **standardmäßig aus** und warnt beim Einschalten, weil Inhalte dann an den
Anbieter des KI-Werkzeugs gehen. Dieser Stand enthält ihn noch nicht.

## Datenschutz

Aufnahme, Transkription, Sprechertrennung, Suche, Chat und Export laufen **lokal**. Nichts geht an einen
Dienst der App; es gibt keine Telemetrie. Netzverkehr entsteht nur, wenn Sie ihn auslösen:

| Anlass | Was geht raus |
|---|---|
| Modell laden (Transkription, Suche, Sprecher, Sprachmodell) | Download von Hugging Face bzw. dem Katalog-Spiegel blob.handy.computer, keine Inhalte |
| Kalender verbunden | Abruf der ICS-Adresse beim Kalenderanbieter |
| Externer Sprachmodell-Anbieter gewählt | Auszüge für KI-Notizen, Chat oder Follow-up, mit Hinweis vorab |

### Ton löschen

Über das Datum der Besprechung öffnen Sie **Details**. **Ton löschen** entfernt die Tonspuren
einschließlich der bereinigten Spur und der Schnittkopien. Die Besprechung, das Transkript
und Ihre Notizen bleiben erhalten. Die App löscht den Ton einer Aufnahme automatisch mit dem
Protokoll, spätestens 24 Stunden nach Aufnahmeende. Die einstellbare Aufbewahrung gilt für
Importe. Die ursprüngliche Importdatei bleibt bei Ihnen.

Widerruft eine anwesende Person ihre Zustimmung, endet die Aufnahme auf beiden Spuren.
Ab diesem Zeitpunkt verwirft die App auch gepufferten Ton ohne Nachfrist. Für den vorherigen
Ton beginnt die Löschung sofort und ohne Rückfrage. Die Frist beträgt höchstens eine Stunde.
Auch Transkriptfassungen, KI-Zusammenfassungen und daraus erzeugte Notizen entfallen.
Eigene Einträge im Notizblock bleiben erhalten. Eine erneute Zustimmung gibt die alte Aufnahme
nicht wieder frei.

Bei einem Löschfehler bleibt der Ton gesperrt. Die App versucht die Löschung im laufenden
Betrieb und beim nächsten Start erneut. Über **Ton löschen** im Widerrufshinweis oder in den
Details können Sie den Versuch wiederholen. Schließen Sie gegebenenfalls andere Programme,
die die Datei geöffnet haben. Bei ausgeschaltetem Gerät oder geschlossener App kann die
Löschung erst beim nächsten Start erfolgen. Bereits exportierte Kopien verwalten Sie separat.

### Verwaltungen in Baden-Württemberg

Prüfen Sie vor der Einführung mit dem Personalrat, ob die Technik zur Überwachung von
Verhalten und Leistung der Beschäftigten geeignet ist. Dann greift die eingeschränkte
Mitbestimmung nach [§ 75 Abs. 4 Nr. 11 LPVG BW](https://www.landesrecht-bw.de/bsbw/document/jlr-PersVGBW2015V10P75).
Regeln Sie Zweck, Zugriffsrechte, Widerruf, Löschfristen und den Umgang mit Exporten in einer
Dienstvereinbarung, soweit [§ 85 LPVG BW](https://www.landesrecht-bw.de/bsbw/?query=DOKNR%3Ajlr-NNLBW00007FD7NN00000000123&source=PermaLink)
dies zulässt.
