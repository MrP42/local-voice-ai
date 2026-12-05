# Live-Stand `lva.stand/2` (I4, #1139)

Der Stand ist ein reines Datenobjekt aus einer vollständigen Schrittmenge. Swift:
`LiveStandV2`, `StandLog`, `StandReducer`, `StandMigration`; Rust: `live_stand` mit
`Stand`, `StandLog`, `reduce`, `migrate`, `open_stand`. Keine Tauri-Befehle, keine
Netzwerkzugriffe. Der Aufrufer liefert bereits finalisierte Transkriptsegmente aus
seiner vertrauenswürdigen Quelle; der Reducer startet keine Transkription.

## Felder

Das kanonische JSON trägt `schema: "lva.stand/2"`. Feldnamen sind snake_case,
Objektschlüssel rekursiv nach UTF-8-Bytes sortiert, Strings unnormalisiertes UTF-8
mit JSON-Escapes für Anführungszeichen, Backslash und Steuerzeichen. Keine unnötigen
Leerzeichen, kein BOM, kein abschließender Zeilenumbruch, kein Slash-Escaping.
Optionale Felder werden als `null` geschrieben. Zeiten sind vorzeichenbehaftete
64-Bit-Ganzzahlen in Millisekunden; es gibt keine JSON-Fließkommazahlen.

| Feld | Inhalt |
|---|---|
| `summary`, `summary_evidence` | Kurzfassung, höchstens fünf Sätze, und Belege |
| `blocks` | Themenblöcke nach `(start, id)`: `id`, `title`, `start`, `end`, `status` (`open`, `closed`), `evidence`, `items` |
| `blocks[].items` | `id`, `kind` (`statement`, `question`, `decision`, `task`), `text`, `status`, `owner`, `due`, `evidence`, `answer_evidence` |
| `agenda` | `id`, `title`, `appointment_id` (Herkunft aus der Planung), `status` (`covered`, `open`, `unplanned`), `evidence` |
| `recommendations` | `id`, `kind` (`open_question`, `next_step`), `text`, `status` (`proposed`, `adopted`, `discarded`), `is_proposal: true`, `evidence` |
| `transcript_version`, `processed_through` | Höchste angewandte Belegversion und Audioposition |
| `rejected`, `stale_epochs` | Anzahl aktuell verworfener eindeutiger Schritte, einschließlich veralteter Epochen; `rejected` enthält zusätzlich den übernommenen v1-Zähler |
| `legacy_v1` | Verlustfreies v1-Archiv oder `null` |

Ein Beleg hat `transcript_version`, `segment_id`, `start`, `end`. Version und Segment
müssen im übergebenen Register vorkommen, der nichtnegative Zeitbereich muss ganz
im Segment liegen. Namen und Termine müssen wörtlich, einschließlich Großschreibung,
in Text oder Sprecherfeld der **zitierten** Segmente vorkommen; unbelegte Werte
werden nicht gesetzt. Ein Eintrag beginnt immer `open`; Abschlüsse sind eigene Schritte.
Für die deterministische Satzgrenze werden `.`, `!`, `?` verwendet; leere Teile
zählen nicht. Kürzel mit Punkten können deshalb mehrere Teile belegen.

## Schritte

Jeder Schritt enthält `step_id` (stabil, vom Schreiber vergeben), `writer` (Gerät),
`writer_epoch` (nichtnegativ), `sequence` (positiver Zähler je Schreiber/Epoche),
`author` (`modell` oder `person`), optionale `predecessors` und `evidence` (beide
ohne Angabe leer). IDs werden ohne Unicode-Normalisierung nach ihren UTF-8-Bytes
verglichen. Der Schreiber vergibt Sequenznummern monoton; fehlende Nummern müssen
wegen Offline-Transport nicht zusammenhängend eintreffen.

| `op` | Nutzlast |
|---|---|
| `open_block` | Neuer `block` ohne verschachtelte Einträge; alternativ `target_id` zum Wiederöffnen |
| `close_block` | `target_id`; Ende ist das späteste Ende der Schrittbelege |
| `add` | `block_id`, `item`; Status und mitgelieferte Item-Belege werden durch validierte Schrittwerte ersetzt |
| `change` | `target_id`, `item` mit gleicher Art und neuem Text, optional Zuständigkeit/Termin; bestehender Status bleibt erhalten |
| `answer`, `complete` | `target_id` einer Frage bzw. Aufgabe |
| `set_agenda_status` | `target_id`, `status`; für einen neuen Punkt zusätzlich `agenda` |
| `add_recommendation` | `recommendation`; wird stets als Vorschlag angelegt |
| `discard_recommendation` | `target_id`, nur `person` |
| `adopt_recommendation` | `target_id`, `block_id`, `item` mit neuer ID, nur `person` |
| `set_summary` | `summary` und Belege; mehr als fünf Sätze verwirft den Schritt |

`appointment_id` wird von der Planungsanbindung geliefert, nicht aus Modelltext
abgeleitet. Ohne diese Herkunft bleibt ein Agenda-Punkt immer `unplanned`, auch
wenn ein Schritt `covered` verlangt. Auch spontane Agenda-Punkte brauchen Belege.

Kein neuer Inhalt und keine Inhaltsänderung ohne gültigen Schrittbeleg. Reine
Personenschritte (`answer`, `complete`, Übernehmen, Verwerfen) dürfen auf bestehende
Belege des Ziels zurückgreifen. Ein `answer` vom Modell ohne neuen Beleg setzt bei
einer bereits belegten offenen Frage lediglich `answer_proposed`; es schließt sie
nicht ab und öffnet keine abgeschlossene Frage erneut. Personbestätigung setzt
`answered`, ein belegter Modellschritt darf das ebenfalls. Aufgabenabschluss
entsprechend `done`; ohne Beleg kann das Modell ihn nicht setzen.

Empfehlungen bleiben getrennt. Nur `adopt_recommendation` legt einen Verlaufseintrag
an: Text und Belege stammen aus dem Vorschlag, Art aus dessen Art (Frage oder Aufgabe),
Status ist `open`. Mitgelieferte geänderte Texte, Zuständigkeiten und Termine werden
bei der Übernahme nicht als neue Tatsachen übernommen. Ein späteres `change` braucht
erneut Belege. Ein übernommener/verworfener Vorschlag bleibt als solcher sichtbar.

## Abgleich und Ablehnung

`StandLog.merge` behält die Schrittmenge, `result` berechnet den Stand neu. Ein
unbekannter Vorgänger kann nach späterer Ankunft gültig werden. Nur den materialisierten
Stand fortzuschreiben reicht für Offline-Abgleich nicht aus.

1. Gleiche Schritt-ID einmal berücksichtigen. Bei widersprüchlicher Nutzlast gewinnt
   die nach UTF-8-Bytes kleinste kanonische Schritt-Nutzlast, unabhängig von Ankunft.
2. Höchste Epoche jedes Schreibers über die gesamte Menge bestimmen; ältere Schritte
   als `stale_epoch` verwerfen und zählen.
3. Unbekannte Vorgänger als `unknown_predecessor` verwerfen. Ein verworfener Vorgänger
   verwirft abhängig folgende Schritte transitiv als `rejected_predecessor`.
4. Unter den kausal verfügbaren Schritten jeweils das Minimum nach
   **(Epoche, Nummer, Schreiber, Schritt-ID)** anwenden. Ein Schritt ist erst nach
   allen erfolgreich angewandten Vorgängern verfügbar. Verbleibende Zyklen heißen
   `causal_cycle`.
5. Jeder Schritt wird auf einer Kopie angewandt; bei Fehler bleibt der Inhalt samt
   Fortschrittsmetadaten unverändert. Unbekanntes Ziel: `unknown_target`; weitere
   Gründe beispielsweise `missing_evidence`, `invalid_evidence`, `invalid_payload`,
   `person_required`, `summary_too_long`. Zähler/Ablehnungsbericht ändern sich trotzdem.

Ziel-IDs erzeugender Schritte sollten als kausale Vorgänger angegeben werden;
der Reducer erfindet keine Kausalbeziehung aus einer Ziel-ID. Der Ablehnungsbericht
ist nach Schritt-ID sortiert. Wiederholte Anlieferung erhöht keine Zähler.

## Öffnen von Fassung 1

Swift `LiveState.standV2()` / `standV2Steps()`, Rust `open_stand()` / `decode_v1()`
und `migration_steps()` öffnen denselben v1-Stand. `topic` wird zum Block, folgende
`decision`/`todo`/`open` zum Eintrag im zuletzt gesehenen Block, vorherige Einträge
zum Block „Ohne Thema“. `suggestion` wird ausschließlich zur Empfehlung. Status,
Antwortbelege, alle Originalfelder, `tick`, Zähler und Zusammenfassung bleiben im
`legacy_v1`-Archiv erhalten. Eine zu lange alte Kurzfassung wird für die v2-Ansicht
auf fünf Sätze gekürzt; der vollständige Text bleibt archiviert.

Das Archiv verwendet ebenfalls snake_case und Millisekunden. Zusätzliche
`start_seconds_bits`, `end_seconds_bits` und `processed_through_seconds_bits` sind
je 16 hexadezimale Zeichen des ursprünglichen IEEE-754-Double-Bitmusters. Damit
bleibt auch Genauigkeit unterhalb einer Millisekunde exakt erhalten. Die Umrechnung
in Millisekunden rundet zur nächsten Ganzzahl, bei halben Werten von null weg.
Rust nutzt das `float_roundtrip`-Feature der bereits vorhandenen serde_json-Bibliothek,
damit das Einlesen alter Dezimalwerte wie in Swift korrekt gerundet wird.

Der reservierte interne Schritt `import_v1` (ID und Schreiber `migration/v1`,
Epoche 0, Nummer 1, `person`, Nutzlast `legacy_v1`) stellt den Import als Schritt dar.
Er ist ausschließlich auf leerem Stand zulässig und übernimmt den bereits früher
geprüften Altbestand ohne neue Belegpflicht. Das ist eine Migrationsschnittstelle,
kein vom Modell auszugebender Bearbeitungsschritt. Danach erzeugte Schritte sollen
den Import als Vorgänger nennen. Wahlweise wird v1 als unveränderliche Ausgangsbasis
übergeben; beide Wege werden nicht miteinander vermischt. Ein bereits geöffnetes
`lva.stand/2` wird unverändert gelesen; wiederholtes Öffnen migriert nicht erneut.

Die [gemeinsamen Golden-Vektoren](../../../tooling/fixtures/stand/README.md) werden
von Swift und Rust gelesen, einschließlich aller Merge-Permutationen.
