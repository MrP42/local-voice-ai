# Zielbild: Von der Erfassung zum Wissen (iPhone, Watch, Desktop)

Stand 05.12.2026, Fassung 6 (Abschnitt 7 an den umgesetzten Stand-Vertrag aus I4 angeglichen; Kopfzeile mit zwei Symbolen und Kalender oben rechts in Gespräche, Abschnitt 4.1; Ablage als Knopf oben statt Reiter, Patrick 05:32 MEZ; Auflagen der Codex-Prüfung zu Fassung 1 eingearbeitet, Abschnitt 14; Rechenverteilung nach Patricks Ergänzung von 05:11 MEZ, Abschnitt 8.1). Auftrag Patrick 05.12.2026, 04:55, 05:00 und 05:11 MEZ.
Gilt für `apps/apple` (iPhone, Watch) und `apps/local-voice` (Windows, macOS). Dieses Dokument ist der Plan;
die Umsetzung läuft über das Epic #1135 und seine Pakete (Abschnitt 11).

## 1. Auftrag in einem Satz

Alles, was spontan anfällt (diktierte Gedanken, Aufgaben, Erinnerungen, Gespräche, Mitschnitte, Dokumente,
E-Mails, Bilder), soll ohne Umweg in einem Termin-, Themen- oder Projektkontext landen, dort zu Wissen
werden und sich von Hand oder automatisch in Dokumente (eml, docx, pptx, pdf) verwandeln lassen, die
sortiert in der Ablage liegen. Das gilt sofort am iPhone und abgeglichen mit PC und Mac, auch live während
einer Besprechung.

Lesart zweier Diktatfehler im Auftrag: „porch“ = pptx, „Claus Modelle“ = Cloud-Modelle.

## 2. Ausgangslage (geprüft am Code, main b67add0)

| Bereich | Heute | Lücke gegenüber dem Auftrag |
|---|---|---|
| iPhone „Sprechen“ | Sprachnotiz mit höchstens 30 s, Gespräch mit Assistent, Verlauf als Unterseite | Längeres Diktieren fehlt; eigene Liste neben den Besprechungen |
| iPhone „Transkripte“ | Besprechung aufnehmen oder importieren, Zwei-Pass-Transkription (#801), Live-Stand mit Themen, Entscheidungen, Aufgaben, offenen Fragen, Vorschlägen (#247) | Live-Stand rechnet nur lokal mit dem Apple-Modell (4096 Token); kein Verlauf nach Themen; kein Terminbezug; heißt anders als am PC |
| iPhone „Ablage“ | Leseansicht des PC-Dateibaums mit Suche (D5) | iPhone kann nichts hineinlegen |
| Watch | Sprachnotiz über das iPhone; Besprechungsaufnahme in Stücken ist geplant (#252) | Watch als Tischmikrofon fehlt |
| Desktop „Gespräche“ | Neue ruhige Ansicht (Epic #1022, Y1 bis Y9), Protokoll nach der Aufnahme, Chat während der Aufnahme, Export docx, pptx, pdf, Folge-Mail als .eml | Kein laufender Stand während der Aufnahme; Diktatverlauf ist ein eigenes Modul |
| Projekte | Am Desktop vorhanden: Suite-Projekte (ADR-0026, `wai-projekte`), Räume im Start-Chat (#826), Versandtor, Kontextschalter, Protokoll ohne Inhalte | Projekte gibt es am iPhone nicht; Kontextschalter sind gerätelokal; Wissen je Raum ist nur geplant (#827) |
| Wissen | Bausteine: Ablage-Index (FTS5 und e5-small), Notizbuch-Zugang (#396), Gedächtnis-Plan (#492) | Kein Modul, keine gemeinsame Ansicht |
| Abgleich | Bücher, Seiten, Lesefortschritt, Ablage, Modell-Relay | Gespräche, Stand, Projekte und Planung werden nicht abgeglichen |
| Modellwege am iPhone | Lokal, API-Endpunkt, PC-Relay (`model_chat`) für Protokolle (#801 T4) | Für den Live-Stand gesperrt („immer lokal“); der Weg wird von Hand gewählt, es gibt keinen Rückfall; Protokolle am iPhone entstehen derzeit gar nicht (Reparatur im Thread „Protokoll am iPhone reparieren“) |
| Transkription am iPhone | Sofortanzeige (Apple) und Feinfassung (whisper turbo) nur auf dem iPhone | langsam; ein erreichbarer PC wird nicht genutzt |

## 3. Leitgedanken

1. **Ein Weg statt fünf Eingänge.** Erfassen, verstehen, zuordnen, wissen, erzeugen, ablegen. Jede Erfassung
   durchläuft dieselben Stufen, egal ob sie eine Sprachnotiz, ein Foto oder eine zweistündige Besprechung ist.
2. **Erst aufnehmen, dann einordnen.** Das eigene Diktat startet ohne Rückfrage. Termin, Raum und Thema schlägt
   die App danach vor; ein Tipp bestätigt. Was unbestätigt bleibt, liegt im Eingang und geht nicht verloren.
   Sobald andere Personen zu hören sein können, steht die Einwilligung vor der Aufnahme, nicht danach.
3. **Der Projektraum ist die Klammer.** Termin, Thema und Projekt sind Sichten auf denselben Raum. Der Raum
   trägt Wissen, Rechte, Datenklasse und Modellfreigaben für alle Module (Abschnitt 5).
4. **Der Stand ist ein Objekt, kein Bildschirm.** Der Live-Stand einer Besprechung ist ein versioniertes,
   abgeglichenes Objekt. Welches Gerät ihn rechnet, ist eine Einstellung. Jedes Gerät kann ihn zeigen.
5. **Es funktioniert immer, und so schnell und gut wie erlaubt.** Jede Aufgabe (Feintranskription, Stand,
   Protokoll, Fragen) nimmt den schnellsten und besten Weg, der gerade erreichbar und erlaubt ist: erst der
   eigene PC oder Mac, dann je nach Einstellung die Cloud. Das iPhone allein ist der Rückfall, der immer
   bereitsteht. Was das Gerät verlässt, braucht Datenklasse, Richtlinie und Zustimmung; Verschlüsselung
   allein ist keine Freigabe zur Übertragung, und ein unbekannter Stand sperrt den externen Weg, nie die Aufgabe.
6. **Markdown als Wahrheit.** Wissen liegt als lesbare Markdown-Dateien vor. Indizes sind abgeleitet und
   werden nie abgeglichen.
7. **Gleiche Namen, gleiches Bild.** „Gespräche“, „Wissen“, „Ablage“, „Projekt“ heißen und funktionieren
   auf iPhone, PC und Mac gleich. Die Gestaltung folgt dem Desktop-Modul Gespräche (Muster Yogurt und Granola).

## 4. Modulschnitt

### 4.1 iPhone (vier Reiter, Ablage über einen Knopf oben)

| Reiter neu | Entsteht aus | Inhalt |
|---|---|---|
| **Gespräche** | Sprechen + Transkripte | Eine kompakte Liste aller gesprochenen Erfassungen (Notiz, Diktat, Besprechung, Gespräch mit Assistent); Aufnahme-Kapsel; oben rechts Kalender und Plus (Ablage und Einstellungen im Plus-Menü) |
| Vorlesen | unverändert (PR #1134) | Texte und Seiten |
| Bibliothek | unverändert | Bücher und Hörbücher |
| **Wissen** | neu | Notizbuch-Darstellung: Räume, Abschnitte, Seiten; Suchen und Fragen; Eingang; Gedächtnis |
| Ablage (kein Reiter) | erweitert | Dateien aller Geräte, erzeugte Dokumente sortiert; iPhone darf hineinlegen |

Patrick 05.12., 05:32 MEZ: Die Ablage ist kein eigener Menüpunkt unten, sondern oben über einen Knopf
erreichbar. Die Reiterleiste hat damit vier Einträge: Gespräche, Vorlesen, Bibliothek, Wissen. Der
Ordner-Knopf steht in der Kopfzeile links vom Plus und öffnet die Ablage als eigene Seite mit Zurück.

Neben dem großen Titel ist nur Platz für zwei Symbole (gemessen an PR #1175: drei Symbole kürzen den Titel).
Einstellungen liegen deshalb in jedem Reiter im Plus-Menü. In „Gespräche“ belegt das Kalender-Symbol den
Platz oben rechts neben dem Plus, wie von Patrick gewünscht; die Ablage steht dort als eigener, klar
beschrifteter Abschnitt „Ablage öffnen“ im Plus-Menü. Vorlesen, Bibliothek und Wissen behalten den
sichtbaren Ordner-Knopf. Das ist eine bewusste Ausnahme von „an derselben Stelle“ (Codex-Entscheid 05.12.).

Umsetzungsschritt in Paket I3: Der Vertragstest `apps/apple/scripts/test_ios_tab_header_contracts.py` verlangt
heute „Ablage links vom Plus in jedem Reiter“. Er wird im selben PR wie der Kalender-Knopf geändert: in
„Gespräche“ Kalender links vom Plus und „Ablage öffnen“ als eigener Abschnitt im Plus-Menü, in den anderen
Reitern unverändert. Bis dahin gilt auf `main` der bisherige Vertrag (Ablage und Plus in jedem Reiter). Aus einem Gespräch oder einem Raum heraus öffnet er gleich
den zugehörigen Ordner. Der Abgleichzustand der Ablage steht dort als Statuszeile, nicht mehr als Wolke.

Kopfzeilen, Suche und Listenform folgen den iOS-Regeln vom 05.12. (#1134): Titel groß oben, runde Suche erst
beim Herunterziehen, Plus-Menü statt Kacheln, kompakte Zeilen, eine Scrollleiste.

**Gespräche im Einzelnen**

- Aufnahme-Kapsel unten mit zwei Wegen. **Diktat** (nur die eigene Stimme): ein Tipp startet sofort, ohne
  Längengrenze (die 30 s gelten nur noch für den Sprechbeitrag an den Assistenten und für die
  Watch-Sprachnotiz). **Besprechung**: startet erst nach dem Einwilligungsnachweis; ohne Nachweis gibt es
  weder Aufnahme noch Transkription (bestehender Nachweis `ConsentRecord` in VoiceCore).
- Die Arterkennung ordnet nur ein (Notiz, Aufgabe, Erinnerung, längeres Diktat). Sie ersetzt das Tor nicht.
  Hört die App im Diktat weitere Stimmen, pausiert sie und verlangt den Nachweis, bevor es weitergeht
  (Regel aus #247: „Person kommt hinzu“ = pausieren und neu bestätigen).
- Plus-Menü: Besprechung aufnehmen, Mit Assistent sprechen, Audio importieren, Foto oder Scan, Text einfügen,
  Termin planen; darunter als eigene Abschnitte „Ablage öffnen“ und „Einstellungen“.
- Kalender-Symbol oben rechts (Trefferfläche 44 × 44 pt, eigene VoiceOver-Beschriftung „Termine“): Blatt „Termine“ mit geplanten Terminen (aus der Besprechungsplanung und aus
  dem Gerätekalender, nur lesend, nach ausdrücklicher Erlaubnis) und „Termin planen“. Aus einem Termin heraus
  startet die Aufnahme mit Titel, Teilnehmenden, Agenda und Raum. Was aus dem Termin ins Gespräch übernommen
  und was davon an ein Modell weitergegeben wird, ist getrennt einstellbar (Titel, Teilnehmende, Agenda).
- Detailseite wie am Desktop: ein Blatt mit dem Reiterband Transkript · Meine Notizen · Protokoll,
  Statuszeile, Feld „Fragen“, schwebender Player, Menüs „Kopieren“ und „Mehr“.

### 4.2 Desktop

| Modul | Änderung |
|---|---|
| Start (Chat, Projekträume) | bleibt Einstieg; Raum zeigt künftig alle Module des Projekts (Gespräche, Wissen, Dateien, Termine) |
| **Gespräche** | nimmt den Diktatverlauf und die Mitschriften der Sprachgespräche als Arten auf; laufender Stand während der Aufnahme; Strom (Abschnitt 6) |
| Planung | liefert Termine und Agenda an Gespräche und ans iPhone |
| **Wissen** | neu; führt #827 (Abruf je Raum), #492 (Gedächtnis) und #396 (Notizbuch-Zugang) in einer Notizbuch-Ansicht zusammen |
| Ablage | Zielort der erzeugten Dokumente mit fester Ordnung (Abschnitt 8) |
| Vorlesen, Bibliothek, Modelle, Integrationen, Assistenten, Einstellungen | unverändert |

Das Modul „Verlauf“ (Diktate) entfällt als eigener Menüpunkt, sobald seine Einträge in Gespräche stehen.

## 5. Projekträume als Struktur- und Betriebsschicht

Patrick 05.12., 05:00 MEZ: Wissen und Kontext sollen als Projekte (Räume) modulübergreifend in die Apps.
Am Desktop steht der Kern (ADR-0026, `wai-projekte`, `src-tauri/src/projekte`, Räume im Start-Chat #826).
Das Zielbild macht daraus die gemeinsame Schicht aller Module und Geräte.

### 5.1 Struktur

```
Raum (Projekt, wai://projekte/projekt/<ULID>)
├─ Mitgliedschaften (Verweise, keine Kopien)
│   Gespräche · Termine · Dateien/Ordner der Ablage · Bücher · Recherchen · Wissensseiten
├─ Wissen (Notizbuch des Raums: Abschnitte → Seiten, Markdown)
├─ Aufgaben und offene Fragen (aus Gesprächen übernommen, mit Beleg)
└─ Regeln (Datenklasse, Modellfreigaben, Kontextschalter, Aufbewahrung)
```

- Zwei feste Räume ohne Projekt: **Eingang** (alles noch nicht Zugeordnete) und **Mein Wissen** (global,
  gilt in jedem Gespräch, abschaltbar; entspricht #827).
- **Termin** ist kein eigener Behälter, sondern ein Mitglied des Raums. Eine Terminserie bildet im Wissen
  einen Abschnitt; jede Besprechung daraus eine Seite. **Thema** ist ein Abschnitt oder ein Schlagwort.
- Einträge bleiben Verweise (`wai://lva/...`). Löschen der Quelle entfernt den Verweis und den Indexeintrag
  (Löschkaskade wie ADR-0026).

### 5.2 Betrieb (für alle Module gleich)

| Aufgabe | Regel | Baustein (vorhanden / neu) |
|---|---|---|
| Kontext an ein Modell geben | nur über das gemeinsame Versandtor; es prüft auf jedem Gerät vor jedem externen Aufruf Zweck, Einwilligungsintervalle, Datenklassen und Widerruf; Ziel kommt aus der Konfiguration, nie aus der Oberfläche; unbekannter Stand sperrt | `ProjektTor::vor_versand` (vorhanden), am iPhone `ModelGate` (vorhanden; `ModelPolicy` prüft heute keine Datenklassen) → gemeinsamer Schutzvertrag (neu, R2) |
| Kontextschalter „Als Kontext“ | je Mitgliedschaft, abgeglichen; „aus“ gewinnt bei Widerspruch, späteres bewusstes Einschalten bleibt möglich; getrennt von der Ablage-Freigabe an/aus/gesperrt | `projekte/kontext.json` (vorhanden, gerätelokal) → Abgleich (neu) |
| Datenklasse | je Raum und Ordner; „personal“ nie Cloud, „confidential“ nur mit Ausnahme; die höchste Klasse der Quellen gilt für das Ergebnis | ADR-0029 (vorhanden) → gilt auch für Gespräche und Wissen (neu) |
| Teilnahme am Abgleich | folgt der Ablage: „personal“ bleibt auf dem Gerät, „confidential“ nur mit ausdrücklicher Ausnahme je Raum; gilt für jede neue Sammlung, für den Mitrechner und für Aufträge | `sync/ablage.rs` (vorhanden) → gemeinsame Regel für alle Sammlungen (neu) |
| Zustimmung und Einwilligung | Modellweg je Gespräch, Aufnahme-Einwilligung je Sitzung; Nachweis reist mit dem Gespräch | `ModelConsentRecord`, `ki_freigabe` (vorhanden) → im Abgleich (neu) |
| Protokoll ohne Inhalte | jede KI-Nutzung und jede Erzeugung mit Lauf, Raum, Ziel, Dauer | `projekte/audit.rs` (vorhanden) → am iPhone (neu) |
| Abgleich | Ende-zu-Ende über den eigenen Hub; Raum, Mitgliedschaften, Wissen, Gespräche | Sammlungen neu (Abschnitt 9) |
| Aufbewahrung und Löschen | Fristen je Raum; Papierkorb mit Rückgängig; Löschen wirkt auf allen Geräten und im Index; Kaskade nach 9.2 | #1109, Y9 (in Arbeit) |
| Sicherung und Umzug | Raum als Paket exportieren und einlesen (Markdown, Dateien, Verweise) | neu |

Am iPhone erscheint der Raum an drei Stellen: als Filter und Marke in Gespräche, als Notizbuch in Wissen und
als Ordner in der Ablage. Es gibt keinen eigenen Reiter „Projekte“.

## 6. Der Erfassungsweg

| Stufe | Was geschieht | Wo |
|---|---|---|
| 1 Erfassen | Ton, Text, Foto oder Scan, Datei, E-Mail (Teilen-Menü) | iPhone, Watch, Desktop |
| 2 Verstehen | Sofortanzeige auf dem Gerät; Feintranskription auf dem schnellsten erlaubten Weg (8.1); Texterkennung für Bilder; Textfassung für Dateien | Gerät, PC, Cloud nach 8.1 |
| 3 Zuordnen | Vorschlag Termin (zeitliche Überschneidung), Projekt, Thema; Bestätigung mit einem Tipp; sonst Eingang | Gerät, lokal |
| 4 Auswerten | Stand: Zusammenfassung, Verlauf nach Themen, Fragen, Entscheidungen, Aufgaben, Empfehlungen | gewählter Modellweg |
| 5 Wissen | Seite im Notizbuch des Raums; Aufgaben und offene Fragen in den Raum; Merksätze als Vorschlag | Gerät, abgeglichen |
| 6 Erzeugen | Vorlage → eml, docx, pptx, pdf, md; von Hand oder nach Regel | Desktop (iPhone: md, pdf, eml) |
| 7 Ablegen | Datei in die Ablage des Raums, auf allen Geräten sichtbar | Ablage, abgeglichen |

**Sitzung und Strom.** Während einer Aufnahme bündelt die Sitzung alles, was in ihrem Zeitraum anfällt:
Transkript, getippte Notizen, Fotos von Tafel und Folien, hineingeteilte Dateien und E-Mails, Merker
(„wichtig“, „Aufgabe“) vom iPhone oder von der Watch. Jedes Stück trägt einen Zeitstempel und geht in den
Stand ein. Der Strom ist auf jedem Gerät derselbe, weil er abgeglichen wird (Abschnitt 9).

**Aufgaben und Erinnerungen.** Eine diktierte Aufgabe oder Erinnerung wird als solche erkannt, bekommt
Zuständige und Termin nur, wenn sie wörtlich genannt sind, und steht in der Aufgabenliste des Raums.
Optional übergibt das iPhone sie an Apple Erinnerungen, der Desktop an das Board der Besprechung (K8).

## 7. Der Live-Stand (Vertrag `lva.stand/2`)

Ziel: Noch während der Veranstaltung liegt eine brauchbare Zusammenfassung vor. Erste Fassung spätestens
zwei Minuten nach Beginn, danach Aktualisierung im Takt von 20 bis 40 Sekunden, je nach Modellweg.

```
Stand
├─ Kurzfassung            höchstens fünf Sätze, laufend
├─ Verlauf                Themenblöcke in der Reihenfolge des Gesprächs (Beginn, Ende, Titel)
│   └─ je Block           Kernaussagen · Fragen (offen/beantwortet) · Entscheidungen · Aufgaben
│                         (Zuständige und Termin nur wörtlich belegt)
├─ Agenda                 geplante Punkte aus dem Termin: behandelt / offen / nicht geplant
└─ Empfehlungen der KI    noch zu klärende Fragen · nächste Schritte (sichtbar als Vorschlag markiert)
```

Regeln (aus #247 übernommen und erweitert):

- Jeder Eintrag trägt Belege (Transkriptfassung, Segment, Zeitbereich). Ohne Beleg kein Eintrag.
- Empfehlungen sind kein Gesprächsinhalt. Sie stehen getrennt, sind als Vorschlag gekennzeichnet und
  wandern nur nach einem Tipp ins Protokoll.
- „Erledigt“ und „beantwortet“ setzt nur die Person oder ein Beleg, nie das Modell allein.
- Der Stand wird als Folge von Schritten fortgeschrieben (hinzufügen, ändern, beantworten, Block öffnen und
  schließen). Jeder Schritt hat eine stabile ID, nennt die Schritte, auf denen er aufbaut, und verweist auf
  Belege mit fester Transkriptfassung. Dieselben Schritte ergeben auf jedem Gerät denselben Stand.
- **Ein Schreiber je Epoche.** Je Stand gibt es genau eine Schreibautorität, nicht eine höchste Epoche je
  Gerät. Das aufnehmende Gerät besitzt die Sitzung. Ein Mitrechner schreibt nur in seiner gültigen Epoche.
- **Übernahme als eigener Schritt.** Wechselt das Schreibrecht (zum Beispiel vom PC zurück zum iPhone nach
  einem Ausfall), schreibt der neue Schreiber einen Schritt `schreibrecht_uebernehmen` mit streng höherer
  Epoche. Urheber ist die Person, nie das Modell. Der Schritt nennt in `bestaetigt_bis` die letzte
  anerkannte Nummer je Schreiber; ein Schreiber, der dort fehlt, hat die Grenze 0. Schritte bis zur Grenze
  bleiben erhalten, auch wenn sie erst später eintreffen; Schritte darüber werden als `veraltete_epoche`
  verworfen. Das gilt auch für Schritte der Person. Bestätigte Historie wird durch spätere Übernahmen
  nie rückwirkend entfernt.
- **Autorität vor Inhalt.** Übernahmen bauen kausal nur auf anderen Übernahmen auf; der Bezug zum Inhalt
  läuft allein über `bestaetigt_bis`. Eine Übernahme mit einem Inhaltsschritt als Vorgänger ist ungültig
  (`ungueltige_uebernahme`). Wer vor der ersten Übernahme schreibt, ergibt sich aus dem kleinsten
  gewöhnlichen Schritt mit gültigem Umschlag nach (Epoche, Nummer, Schreiber, Schritt-ID); ohne Übernahmen
  gilt das für die ganze Menge. Nicht mitgezählt werden dabei Schritte, die schon zur neuen Schreibphase
  eines strukturell gültigen Übernahmekandidaten gehören (gleiche Epoche und gleicher Schreiber wie der
  Kandidat, Nummer größer als seine). Sonst könnte eine neue Schreibphase ihre eigene Übernahme ungültig
  machen. Jeder Wechsel danach ergibt sich allein aus den Übernahmen. Diese Kette der Schreibphasen
  steht fest, bevor Inhalt angewandt wird. Danach wird jeder Inhaltsschritt genau einmal gegen sie
  geprüft und angewandt. Konkurrieren zwei Übernahmen in derselben Epoche, gewinnt die nach Bytefolge
  kleinere Schreiber-ID, danach die kleinere Schritt-ID; der Verlierer und seine Schritte entfallen.
- **Abgleich über die Schrittmenge.** Geräte tauschen Schritte, nicht den fertigen Stand. Jedes Gerät
  behält die vollständige Schrittmenge und berechnet den Stand daraus neu. Dieselbe Menge ergibt auf jedem
  Gerät denselben Stand, unabhängig von der Reihenfolge der Ankunft. Wiederholte Schritte erkennt die ID;
  ein Schritt mit noch unbekanntem Vorgänger kann gültig werden, wenn der Vorgänger später eintrifft, und
  wird dann wie jeder andere geprüft.
- Fassung 1 (`LiveItem`) wird verlustfrei und wiederholbar umgerechnet.
- Am Ende entsteht aus dem Stand und der Feinfassung des Transkripts das Protokoll (bestehende Vorlagen).
  Der Stand bleibt als Verlauf erhalten.

Heute kennt `LiveItem` die Arten Thema, Entscheidung, Aufgabe, offene Frage, Vorschlag. Neu sind der
Themenblock als Klammer, der Agenda-Abgleich, die Art „nächster Schritt“ und die Schrittfolge für den Abgleich.

Umgesetzt mit I4 (#1139, PR #1183). Der genaue Datenvertrag mit Feldern, Schrittarten, Ablehnungsgründen und
der Reihenfolge der Auswertung steht in [`docs/live-stand-v2.md`](../live-stand-v2.md). Rust
(`src-tauri/src/live_stand/`) und Swift (`VoiceCore`, `LiveStand*.swift`) rechnen gegen dieselben
Testvektoren unter `tooling/fixtures/stand/`. Der Besprechungsraum (#1034) übernimmt diesen Vertrag und
führt keinen eigenen Stand.

**Tischmodus.** Liegt das iPhone auf dem Tisch, zeigt die Live-Ansicht den Stand groß und ruhig, hält den
Bildschirm wach und bietet zwei Knöpfe: Merker und Pause. Mit der Watch als Mikrofon (#252) nimmt die Watch
in Stücken auf, das iPhone transkribiert und rechnet, die Watch zeigt nur Dauer, Pegel und den Merker-Knopf.

## 8. Modellwege und Erzeugung

### 8.1 Rechenverteilung und Modellwege

Patrick 05.12., 05:11 MEZ: Wenn der PC deutlich schneller ist, übernimmt er (wenn erreichbar), sonst je nach
Einstellung die Cloud; der langsame Weg auf dem iPhone nur, wenn es nicht anders geht. Es muss immer
funktionieren.

**Verteiler.** Eine Stelle in VoiceCore entscheidet je Aufgabe, wer rechnet. Die Oberfläche fragt nicht,
sie zeigt nur an, wer gerade rechnet.

| Aufgabe | Bevorzugt | Dann | Rückfall, immer bereit |
|---|---|---|---|
| Sofortanzeige des Gesagten | iPhone (Apple-Erkennung) | – | – |
| Feintranskription (Zwei-Pass, Sprecher) | eigener PC oder Mac: großes Modell, Sprechertrennung | Cloud-Erkennung, nur wenn ausdrücklich eingeschaltet | iPhone (whisper turbo) |
| Live-Stand | eigener PC (lokales Modell oder Abo) | Cloud direkt | iPhone (Apple-Modell) |
| Protokoll und Erzeugung | eigener PC | Cloud direkt | iPhone (lokales Modell, Abschnitt für Abschnitt) |
| Fragen an Gespräch und Wissen | eigener PC (mit Bedeutungssuche) | Cloud direkt | iPhone (Stichwortsuche, lokales Modell) |

Regeln des Verteilers:

- **Einstellung „Rechnen“** mit drei Stufen: Automatisch (schnellster erlaubter Weg, Standard), Nur eigene
  Geräte, Nur dieses iPhone. Je Aufgabe und je Gespräch änderbar. Raum, Datenklasse und Kundenprofil
  schränken die Auswahl ein, nie erweitern sie sie.
- **Leistung messen statt raten.** Jedes gekoppelte Gerät meldet je Aufgabe einen gemessenen Wert (Sekunden
  Rechenzeit je Minute Ton, Token je Sekunde). Der Verteiler wählt den Weg mit der kürzesten erwarteten
  Zeit bis zum Ergebnis, Übertragung eingerechnet. Ein anderer Weg gewinnt erst bei deutlichem Vorsprung
  (Schwelle festlegen und messen), damit die Wahl nicht pendelt.
- **Frist und Übernahme.** Jeder Auftrag hat eine Frist bis zum ersten Teilergebnis. Verstreicht sie, bricht
  die Verbindung ab oder wird die Freigabe widerrufen, übernimmt der nächste Weg mit dem bisherigen
  Zwischenstand. Der iPhone-Weg ist nie gesperrt und braucht kein Netz.
- **Erst schnell, dann besser.** Liefert der Rückfall zuerst, bleibt das Ergebnis gültig. Wird später ein
  besserer Weg erreichbar, entsteht eine neue Fassung (Feintranskript, Protokoll); nichts wird überschrieben,
  und von Hand Geändertes bleibt führend.
- **Herkunft sichtbar.** Jedes Ergebnis nennt Gerät, Modell und Weg. Die Statuszeile zeigt den laufenden Weg
  und jeden Wechsel.
- **Ton ist die empfindlichste Fracht.** Ton geht nur an den eigenen PC, wenn die Datenklasse es erlaubt, die
  Kopplung das Recht trägt und der Hinweis an die Teilnehmenden es nennt. Ton an eine Cloud-Erkennung
  verlangt zusätzlich die ausdrückliche Einstellung und ist bei „confidential“ und „personal“ gesperrt
  (Entscheid E10). Die Kopplung trägt dafür ein eigenes Recht zur Tonverarbeitung, Standard aus. Der PC
  löscht vorübergehende Tonkopien nach der Rückgabe und ebenso bei Abbruch, Fristablauf und Widerruf. Ein
  dauerhafter Abgleich des Tons ist eine gesonderte Freigabe (9.1).

**Modellwege** (für alles, was ein Sprachmodell rechnet):

| Weg | Rechnet | Transport | Wann |
|---|---|---|---|
| A Lokal am iPhone | Apple-Modell oder geladenes lokales Modell | keiner | Rückfall, offline, immer bereit |
| B1 Eigener PC oder Mac, lokal | lokales Modell am PC | Ende-zu-Ende verschlüsselt über den Hub (`model_chat` vorhanden), später direkter Kanal | wenn der PC läuft und gekoppelt ist |
| B2 Eigener PC als Brücke zur Cloud | Abo-CLI (Claude, Codex) am PC | wie B1, dann vom PC zum Anbieter | zählt als Cloud: gleiche Zustimmung, gleicher Hinweis, gleiche Sperren wie C |
| C Cloud direkt vom iPhone | API-Endpunkt (Anthropic, OpenAI-kompatibel) | TLS zum Anbieter | unterwegs ohne PC, mit eigenem Schlüssel |

- Die Wahl gilt je Zweck (Live-Stand, Protokoll, Fragen) und kann je Gespräch geändert werden. Der Picker,
  die Zustimmung und die Richtlinie stammen aus #801 T4 und #810 und werden für den Live-Stand geöffnet.
  Das hebt die bisherige Festlegung „Live-Stand immer lokal“ auf Patricks Wort vom 05.12. auf. Voraussetzung
  ist der Schutzvertrag aus R2: Erst wenn das gemeinsame Versandtor Datenklassen, Einwilligungsintervalle und
  Widerruf prüft, wird ein externer Weg für den Live-Stand freigeschaltet.
- Die Zustimmung ist gebunden an Zweck, Anbieter, Ziel, Konfiguration (Fingerabdruck) und Datenumfang. Ändert
  sich eines davon, gilt sie nicht mehr.
- Abos (Claude, Codex) lassen sich nach heutigem Stand nur über die CLI am PC oder Mac nutzen (Weg B2, wie
  #804). Direkt vom iPhone geht die Cloud über einen API-Schlüssel (Weg C). Sobald ein Anbieter die
  Abo-Anmeldung für Dritt-Apps erlaubt, kommt sie als weiterer Endpunkt hinzu.
- Weg B hat zwei Ausbaustufen. **Stufe 1 (Etappe 1): je Anfrage.** Das iPhone schickt je Takt eine Anfrage
  über das bestehende `model_chat` an den PC und schreibt die Schritte selbst in den Stand. Dafür braucht es
  weder abgeglichene Gespräche noch einen zweiten Schreiber. **Stufe 2 (Etappe 3, erst nach S1 und S2):
  Mitrechner.** Der PC abonniert die laufende Sitzung, liest die neuen Transkriptstücke aus dem Abgleich,
  schreibt Schritte in den Stand und das iPhone zeigt sie an.
  Der Mitrechner braucht ein eigenes Recht je Kopplung (wie `model_chat_models`, Standard aus) und eine
  gültige Schreiber-Epoche (Abschnitt 7). Fällt der PC aus, übernimmt Weg A in einer neuen Epoche.
- Alle Wege außer A sind Übertragungen. Sie verlangen die Zustimmung je Gespräch, die passende Datenklasse
  und den Hinweis an die Teilnehmenden (Aufnahme, Transkription, KI, Anbieter). Ein Kundenprofil und die
  Regeln des Raums können B1, B2 und C einzeln sperren.

### 8.2 Dokumente erzeugen

- **Von Hand:** „Erzeugen“ an jedem Gespräch und jeder Wissensseite: Vorlage (Protokoll, Ergebnisvermerk,
  Aufgabenliste, Folge-Mail, Folien) → Format → Ziel. Vorhanden am Desktop: docx, pptx, pdf, .eml.
- **Automatisch:** Regeln der Workflow-Engine, zum Beispiel „nach jeder Besprechung in Raum X: Protokoll
  als docx und Folge-Mail als Entwurf“. Jede Regel zeigt vorab, was sie erzeugt und wohin; E-Mails
  entstehen immer als Entwurf, nie als Versand.
- **Am iPhone:** md, pdf und eml entstehen direkt. docx und pptx erzeugt der PC als Auftrag über den
  Abgleich; die Datei erscheint danach in der Ablage. Ohne erreichbaren PC bleibt der Auftrag sichtbar wartend.
  Ein Auftrag ist gebunden an Zielgerät, Quellfassung und Freigabestand, hat ein Ablaufdatum, lässt sich
  widerrufen und ergibt bei Wiederholung dieselbe Datei statt einer zweiten.
- **Schreibvertrag der Ablage** (Paket A1) ist Voraussetzung für beides: Wer darf wohin schreiben, mit
  welcher Klasse, als welche Fassung.
- **Ablageordnung:** `Projekte/<Raum>/<JJJJ-MM-TT Titel>/<Art> <Titel>.<Endung>`, ohne Raum
  `Eingang/<JJJJ-MM>/...`. Nie überschreiben, neue Fassung statt Ersatz (ADR-0029). Die Datenklasse des
  Ordners ist mindestens die höchste Klasse der Quellen.

## 9. Abgleich

### 9.1 Sammlungen

Neue Ende-zu-Ende-verschlüsselte Sammlungen im bestehenden Konto-Abgleich über den Hub. Jedes Objekt trägt
eine Schema-Version; Löschmarken sind authentisiert (versiegelte Grabsteine wie in der Ablage). Welche
Objekte überhaupt teilnehmen, entscheidet die Datenklasse (5.2).

| Sammlung | Inhalt | Besonderheit |
|---|---|---|
| `raum` | Raum, Mitgliedschaften, Regeln, Kontextschalter | Sperre gewinnt vor Freigabe |
| `gespraech` | Kopf: Art, Titel, Zeit, Gerät, Raum, Termin, Teilnehmende, Status, Einwilligungs- und Zustimmungsnachweis | klein, sofort |
| `gespraech_teil` | Transkriptstücke, Notizen, Merker, Anhänge des Stroms (Blobs) | nur anhängen, fortlaufende Nummer |
| `gespraech_stand` | Schrittfolge des Stands | nur anhängen; Schreiber-Epochen, Schritt-IDs, Abhängigkeiten (Abschnitt 7) |
| `auftrag` | Erzeugungsaufträge und Mitrechner-Anmeldung | gebunden an Zielgerät, Quellfassung, Freigabestand; läuft ab, widerrufbar, quittiert |
| `planung` (lesend am iPhone) | Termine und Agenda | führend bleibt die Planung am Desktop |

- Ton wird nicht automatisch abgeglichen. Einstellung „Ton auf andere Geräte laden“: aus, bei Bedarf, im WLAN.
- Während einer Sitzung schiebt das aufnehmende Gerät Stücke im Takt von etwa zehn Sekunden. Damit sieht
  der Desktop die iPhone-Sitzung live und kann mitrechnen oder mitschreiben.
- Der gemeinsame Besprechungsraum für andere Personen (Epic #1034) bleibt getrennt (Link, eigener
  Schlüssel, CRDT). Er übernimmt das Stand-Format, nicht den Konto-Abgleich.
- Indizes (FTS5, Vektoren) bleiben gerätelokal und abgeleitet.
- Wissensseiten haben keine eigene Sammlung. Sie sind Dateien der Ablage (`ablage_datei`) in einer
  reservierten Wurzel, mit stabiler Seiten-ID im Dateikopf. Es gibt genau eine maßgebliche Fassung.

### 9.2 Löschen über Sammlungen

| Gelöscht wird | Folgt mit | Bleibt |
|---|---|---|
| Gespräch | Teile, Ton, Stand, offene Aufträge, Indexeinträge, die abgeleitete Gesprächsseite im Wissen, übernommene Aufgaben und Fragen mit diesem Beleg | bewusst erzeugte Dokumente in der Ablage (Vermerk „Quelle gelöscht“, eigene Frist) |
| Wissensseite | Indexeintrag, Verweise darauf | das Gespräch |
| Raum | Mitgliedschaften, Regeln, Kontextschalter | die Einträge selbst; sie fallen in den Eingang |

- Die Löschmarke gewinnt immer. Ein Gerät, das offline war, stellt Gelöschtes nicht wieder her.
- Verspätete Schritte, Antworten eines Mitrechners und Ergebnisse alter Aufträge zu Gelöschtem werden
  verworfen und nie neu verarbeitet; der Hub weist sie wie in der Ablage ab.
- Abgeleitete Inhalte tragen ihre Herkunft, damit die Kaskade sie findet.

## 10. Das Modul „Wissen“

- **Darstellung** wie OneNote und WAI Notizbuch: links Räume als Notizbücher (Eingang, Mein Wissen, je
  Projekt eines), darin Abschnitte, darin Seiten. Am iPhone als drei Ebenen einer Liste.
- **Seitenarten:** Notiz (frei), Gesprächsseite (Zusammenfassung mit Verweis auf das Gespräch), Gedächtnis
  (Merksätze des Assistenten nach #492, nur nach Freigabe), Quelle (Verweis auf Datei, Buch, Webseite),
  Aufgaben und offene Fragen des Raums.
- **Speicher:** Markdown-Dateien, je Seite eine Datei mit Kopf (Seiten-ID, Art, Raum, Herkunft, Zeit), in
  einer reservierten Wurzel der Ablage. Fassungen, Konflikte, Textfassung, Index und Abgleich kommen aus
  der Ablage; es gibt keine zweite Wahrheit daneben (Entscheid E1).
- **Abruf:** kombiniert Stichwort und Bedeutung (`wai-retrieval`, `ablage/semantik`); im Raum zuerst das
  Raumwissen, dann Mein Wissen; Antwort mit Quelle oder ehrlich „kein Beleg“. Am iPhone Stichwortsuche
  lokal (FTS5 vorhanden), Bedeutungssuche über den PC, wenn erreichbar.
- **Fragen ans Wissen:** dasselbe Feld „Fragen“ wie in Gespräche, mit Belegen und Sprung zur Stelle.
- **WAI Notizbuch** (eigene App): freigegebene Abschnitte erscheinen am Desktop als Notizbücher „aus WAI
  Notizbuch“, nur lesend (#396). Kein zweiter Editor, keine Kopie.

## 11. Pakete

Umsetzer nach Projektregel: Kernlogik, Verträge und Abgleich baut Codex am PC; sichtbare Oberflächen bauen
Claude-Worker nach HTML-Vorschau; Codex prüft alles. iOS-Merge nach Mac-Tor und Simulatorbildern.

| Etappe | Ergebnis für den Nutzer | Pakete |
|---|---|---|
| 0 Grundlagen | Schutzvertrag und Stand-Vertrag stehen, bevor etwas das Gerät verlässt | R2 Teil a, I4 |
| 1 Live am iPhone | Ein Reiter Gespräche, Ablage über den Knopf oben, Kalender oben rechts (lokal), Stand mit Verlauf und Empfehlungen, danach Rechenverteilung mit Rückfall für Stand und Protokoll; externe Wege nur je Anfrage über das bestehende `model_chat`, noch kein abonnierender Mitrechner | I1, I11, I2, I3, I6, dann I5 und V1 |
| 2 Räume | Projekträume auf allen Geräten, Regeln und Klassen gelten überall | R1, R2 Teil b |
| 3 Über Geräte | Gespräche und Stand auf allen Geräten, der PC wird abonnierender Mitrechner (erst jetzt freigeschaltet) und transkribiert laufend, Dokumente landen sortiert in der Ablage | S1, dann S2, D2 und V2; S3; A1, dann I8 und D5 |
| 4 Wissen | Modul Wissen auf allen Geräten, Zuordnung mit Vorschlag | D1, D4, I7, I9 |
| 5 Automatik und Strom | Regeln erzeugen Dokumente, Watch als Tischmikrofon, Fotos, Dateien und Mails im Strom | D3, D6, I10, #252 |

Vor der Umsetzung von S1, S2, I5 und V1 werden die Fälle Offline, Widerruf, Konflikt und Gerätewechsel als
Prüffälle festgeschrieben (Abschnitt 14) und in die Testvektoren übernommen.

Epic #1135. Jedes Paket nennt Ziel, Umfang, Abnahme und Abhängigkeit.

| Paket | Issue | Inhalt |
|---|---|---|
| I1 | #1136 | iPhone: Reiter Gespräche |
| I2 | #1137 | iPhone: Gespräch-Detail wie am Desktop |
| I3 | #1138 | iPhone: Kalender oben rechts |
| I4 | #1139 | Stand-Vertrag lva.stand/2 |
| I5 | #1140 | iPhone: Modellweg für den Live-Stand |
| I6 | #1141 | iPhone: Live-Ansicht und Tischmodus |
| I7 | #1142 | iPhone: Reiter Wissen |
| I8 | #1143 | iPhone: Erzeugen und Ablage-Schreibweg |
| I9 | #1144 | iPhone: Zuordnen und Eingang |
| I10 | #1145 | iPhone: Strom der Sitzung |
| I11 | #1171 | iPhone: Ablage über den Knopf oben statt als Reiter |
| S1 | #1146 | Abgleich Gespräche |
| S2 | #1147 | Abgleich Stand und Mitrechner |
| S3 | #1148 | Abgleich Planung zum iPhone |
| R1 | #1149 | Räume über Geräte |
| R2 | #1150 | Betriebsschicht der Räume |
| D1 | #1151 | Desktop: Diktate und Sprachgespräche in Gespräche |
| D2 | #1152 | Desktop: laufender Stand und Mitrechner |
| D3 | #1153 | Desktop: Strom der Sitzung |
| D4 | #1154 | Desktop: Modul Wissen |
| D5 | #1155 | Desktop: Erzeugen und Ablageordnung |
| D6 | #1156 | Desktop: Regeln und Zuordnung |
| A1 | #1166 | Schreibvertrag der Ablage (iPhone, Aufträge) |
| V1 | #1167 | Rechenverteilung für Live-Stand und Fragen, Einstellung „Rechnen“, Leistungswerte (setzt auf den Weg-Wähler aus #1170 auf) |
| V2 | #1168 | Laufende Feinfassung am PC während der Sitzung (über `transcribe_job` aus #1170) |
| – | #1170 | Weg-Wähler in VoiceCore, Feintranskription und Protokoll nach der Aufnahme am PC (Thread „Protokoll am iPhone reparieren“) |

## 12. Entscheide (Codex-Urteil 05.12.: alle JA mit Auflagen)

| Nr. | Entscheid | Auflage |
|---|---|---|
| E1 | Wissen als Markdown in reservierter Ablage-Wurzel | eine maßgebliche Fassung mit stabiler Seiten-ID; keine zweite Sammlung neben `ablage_datei` |
| E2 | Eigene Sammlungen für Gespräche im Konto-Abgleich | Schema-Version, authentisierte Löschmarken, Teilnahme am Abgleich je Datenklasse. Auf main bleibt „confidential“ heute vollständig lokal; eine Ausnahme je Raum ist eine neue Umsetzung, kein Schalter |
| E3 | Mitrechner zuerst über den Hub, direkter Kanal später | Kopplungsrechte erhalten, Wiederholungen erkennen, Wechsel des Mitrechners gegen verspätete Schreibzugriffe sichern |
| E4 | docx und pptx am iPhone als Auftrag an den PC | Auftrag an Zielgerät, Quellfassung und Freigabestand binden; wiederholbar ohne Doppel, widerrufbar, mit Ablaufdatum |
| E5 | Diktate ziehen am Desktop nach Gespräche; Sprachgespräche als Verweise | bestehende IDs, Verweise, Audiodateien und Löschregeln bleiben |
| E6 | Live-Stand über externe Wege | gemeinsames Versandtor vor der Freischaltung; Zustimmung an Zweck, Anbieter, Ziel, Konfiguration, Datenumfang binden; PC mit Cloud-CLI zählt als Cloud |
| E7 | Gerätekalender am iPhone nur lesend | Zugriff ausdrücklich erlauben; Übernahme und Weitergabe von Titel, Teilnehmenden, Agenda getrennt begrenzen |
| E8 | `lva.stand/2` als Schrittfolge | stabile Schritt-IDs, kausale Abhängigkeiten, deterministische Zusammenführung, versionsfeste Belege; Umrechnung von Fassung 1 verlustfrei und wiederholbar |
| E9 | Kontextschalter abgleichen | „aus“ gewinnt; späteres bewusstes Einschalten möglich; Mitgliedschaftsschalter und Ablage-Freigabe an/aus/gesperrt getrennt |
| E10 | Ton zur Feintranskription an den eigenen PC, Cloud-Erkennung nur ausdrücklich (Codex 05.12.: JA mit Auflage) | eigenes Recht zur Tonverarbeitung je Kopplung, Standard aus; Ton an den PC nur bis Klasse „intern“ und mit Hinweis an die Teilnehmenden; Cloud-Erkennung getrennt einschalten, für „confidential“ und „personal“ gesperrt; vorübergehende Tonkopien auch bei Abbruch, Fristablauf und Widerruf löschen; dauerhafter Tonabgleich braucht eine gesonderte Freigabe |

## 13. Abgrenzung zu laufenden Strängen

| Strang | Verhältnis |
|---|---|
| #1022 Gespräche ruhig (Y1 bis Y10) | Vorbild für iPhone (I2); keine Änderung am Plan dort |
| #1034 Gemeinsamer Besprechungsraum | übernimmt `lva.stand/2`; K6 zeigt denselben Stand für Gäste |
| #534 Planung, #845 Terminfindung | liefern Termine und Agenda (S3); Einladungen bleiben dort |
| #826, #835 Projekträume, #827 Wissen je Raum | #827 geht in D4 auf; R1 und R2 erweitern die Räume |
| #396 Notizbuch für den Assistenten, #492 Gedächtnis | werden Seitenarten im Wissen (D4) |
| #395 Ablage | bleibt Speicher und Index; neu sind Schreibweg am iPhone (I8) und Ablageordnung (D5) |
| #247, #252, #253 iOS und Watch live | #252 wird in Etappe 4 fortgeführt; #248 (Stand) wird durch I4 abgelöst |
| #801 Transkription und Modellwahl | Grundlage für I5 und V1; V2 ergänzt die Feintranskription am PC |
| Thread „Protokoll am iPhone reparieren“ (#1169, #1170) | #1169 behebt den heutigen Ausfall der Protokollerzeugung; #1170 baut den einen Weg-Wähler und `transcribe_job`; V1 und V2 setzen darauf auf |
| #1134 iOS Vorlesen, Kopfzeilen | I1 baut auf den vereinheitlichten Kopfzeilen auf |
| #1011 Bibliothek und Vorlesen-Abgleich | unberührt |

## 14. Auflagen der Codex-Prüfung und Prüffälle

Befunde zu Fassung 1 (Kopf bfb909d8) und wo sie eingearbeitet sind:

| Stufe | Befund | Eingearbeitet in |
|---|---|---|
| KRITISCH | Einwilligung erst nach Erkennung weiterer Stimmen ist zu spät | 3 (Leitgedanke 2), 4.1 |
| KRITISCH | Neue Sammlungen dürfen die gerätelokale Haltung von „personal“ und „confidential“ nicht umgehen | 3 (Leitgedanke 5), 5.2, 9.1 |
| KRITISCH | Versandtor muss auf beiden Geräten Zweck, Einwilligungsintervalle, Klassen und Widerruf prüfen | 5.2, 8.1, Paket R2 Teil a vor I5 |
| HOCH | Gleichzeitiges Schreiben von PC und iPhone bei Netztrennung | 7 (Schreiber-Epochen), 9.1 |
| HOCH | Löschkaskaden über Sammlungen und abgeleitete Seiten | 9.2 |
| Reihenfolge | Schutzvertrag und Stand-Vertrag zuerst, Räume vor geräteübergreifenden Gesprächen, Schreibvertrag der Ablage vor Erzeugung | 11 |
| HOCH (zu Fassung 3) | Etappe 1 setzte für Weg B einen abonnierenden Mitrechner voraus, den es erst mit S1 und S2 gibt | 8.1 (zwei Ausbaustufen), 11 |

Prüffälle, die vor S1, S2 und I5 als Tests feststehen:

1. **Offline:** iPhone nimmt ohne Netz auf; nach Rückkehr erscheinen Gespräch und Stand vollständig und einmal.
2. **Widerruf:** Zustimmung wird mitten in der Sitzung widerrufen; ab dem Widerruf verlässt kein Stück das
   Gerät, laufende Anfragen werden verworfen, der Stand rechnet lokal weiter.
3. **Einwilligungsintervall:** Stücke aus einer Zeit ohne Nachweis gehen an kein Modell, auch nicht lokal
   in die Auswertung.
4. **Konflikt:** PC und iPhone schreiben nach einer Netztrennung beide; es gilt nur die aktuelle Epoche,
   kein Eintrag doppelt, keiner verloren, der zum gültigen Schreiber gehört.
5. **Gerätewechsel:** Mitrechner wechselt von PC zu Mac; verspätete Schritte des PC werden nicht angewandt.
6. **Klasse:** Gespräch in einem Raum der Klasse „personal“ erscheint auf keinem anderen Gerät und in
   keinem Auftrag.
7. **Löschen:** Gespräch wird am iPhone gelöscht, während der PC offline einen Auftrag dazu bearbeitet; das
   Ergebnis wird verworfen, nichts taucht wieder auf.
8. **Konfigurationswechsel:** Modell oder Ziel am PC ändert sich während der Sitzung; die Zustimmung gilt
   nicht mehr, der externe Weg hält an, bis neu zugestimmt ist, das iPhone rechnet weiter.
9. **Übernahme:** Der PC verschwindet mitten in Protokoll oder Feintranskription; das iPhone liefert ohne
   Zutun ein vollständiges Ergebnis. Kehrt der PC zurück, entsteht eine bessere Fassung, ohne Handänderungen
   zu verlieren.
10. **Ton und Klasse:** Ton eines Gesprächs der Klasse „personal“ oder „confidential“ erreicht weder PC noch
    Cloud; die Aufgabe läuft trotzdem auf dem iPhone durch.
11. **Kein Weg erlaubt, kein Netz, voller Speicher:** Das Protokoll entsteht trotzdem (abschnittsweise), oder
    die App sagt genau, was fehlt, und setzt ohne Verlust fort.
