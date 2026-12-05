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
| `summary`, `summary_evidence` | Kurzfassung, höchstens fünf Satzteile und 1000 Unicode-Skalare, und Belege |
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
Für die deterministische Satzgrenze werden ausschließlich die Skalare U+002E (`.`),
U+0021 (`!`), U+003F (`?`) verwendet; nach dem Trimmen leere Teile zählen nicht.
Ein letzter Teil ohne Satzzeichen zählt ebenfalls. Kürzel mit Punkten können deshalb
mehrere Teile belegen. Zeichen werden als **Unicode-Skalare** gezählt, nicht als
UTF-8-Bytes, UTF-16-Codeeinheiten oder Grapheme. NFD bleibt unverändert: `A` und ein
kombinierendes Trema sind zwei Skalare.

Trimmen und Leer-Prüfung verwenden in beiden Implementierungen diese feste
Unicode-White_Space-Menge, unabhängig von Foundation oder Rusts Unicode-Version:
**U+0009–U+000D, U+0020, U+0085, U+00A0, U+1680, U+2000–U+200A, U+2028,
U+2029, U+202F, U+205F, U+3000**. U+200B gehört ausdrücklich nicht dazu und zählt
als Inhalt. Diese Regel gilt für Titel, Eintragstexte, Empfehlungen, Zuständigkeit,
Termin und Kurzfassung. Inhaltsfelder werden nur auf Leerheit geprüft; ihr Text
wird dabei nicht verändert.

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
| `set_summary` | `summary` und Belege; mehr als fünf Satzteile oder 1000 Skalare verwirft den Schritt |
| `schreibrecht_uebernehmen` | `neuer_schreiber`, `epoche`, `bestaetigt_bis` (Map Schreiber-ID → letzte anerkannte `sequence`), nur `person` |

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

### Gemeinsame Schreibautorität

Je Stand gibt es **eine gemeinsame Schreibautorität**, keine unabhängige höchste
Epoche pro Gerät. Ein Übergabeschritt wird vom neuen Schreiber geschrieben:
`writer == neuer_schreiber`, `writer_epoch == epoche`; seine Epoche muss streng
größer als die vorherige sein. `bestaetigt_bis` ist erforderlich, enthält nur
nichtleere Schreiber-IDs und nichtnegative Ganzzahlen; fehlende Schreiber haben
Grenze 0. Die Übergabe benötigt keinen Transkriptbeleg, mitgelieferte Belege müssen
aber gültig sein. Sie ändert keine Inhalts- oder Fortschrittsfelder.

Beispiel PC → iPhone: `op: "schreibrecht_uebernehmen"`, `writer: "iphone"`,
`writer_epoch: 2`, `neuer_schreiber: "iphone"`, `epoche: 2`,
`bestaetigt_bis: {"pc": 12}`. PC-Schritte aus der vorigen Schreibphase mit Nummer
≤ 12 bleiben erhalten oder werden nach späterer Ankunft aufgenommen. PC-Schritte
darüber werden als `veraltete_epoche` verworfen. **Personenschritte unterliegen
derselben Sperre**; `author: "person"` umgeht sie nicht.

Die Grenze der ersten folgenden gültigen Übergabe schließt eine Schreibphase
dauerhaft ab. Eine zweite Übergabe iPhone → Tablet sperrt die iPhone-Phase mit
deren eigener Grenze; sie entfernt niemals bereits bestätigte PC-Schritte, auch
wenn ihre Map keinen PC mehr nennt oder dessen kleinere Nummer enthält. Jede
historische Phase behält ihre Abschlussgrenze. Übergabeschritte selbst bleiben
Teil der Historie. Bloß vorläufig materialisierte Schritte ohne Bestätigung dürfen
beim Eintreffen einer Übergabe oberhalb ihrer Grenze entfallen; bestätigte Historie
wird durch spätere Epochenwechsel nicht rückwirkend entfernt.

Vor der ersten expliziten Übergabe bestimmt das Minimum nach
`(writer_epoch, sequence, writer, step_id)` unter den gewöhnlichen Schritten mit
gültigem Umschlag die Anfangsautorität. Schritte, deren Paar `(writer_epoch, writer)`
einem gültigen Übergabekandidaten entspricht und deren `sequence` größer als dessen
Nummer ist, gehören zu dessen neuer Schreibphase und bestimmen diese Anfangsautorität
nicht. Kleinere/gleiche Nummern können eine bereits vorhandene Anfangsautorität
nachweisen: Eine Übergabe in derselben Epoche ist dann nicht streng steigend und
wird verworfen. Auch ein später wegen kausaler Fehler ausgeschlossener Kandidat
erteilt seiner Folgephase kein implizites Anfangsschreibrecht. Ohne übrige Schritte startet die
Übergabefolge bei Epoche 0 ohne Schreiber.
Ohne Übergaben bestimmt dasselbe Minimum die Anfangsautorität der gesamten Menge.
`import_v1` vergibt kein Schreibrecht und bleibt von der Epochensperre ausgenommen.
Eine höhere Epoche in einem Inhaltsschritt allein erteilt kein Schreibrecht.

Bei konkurrierenden Übergaben derselben Epoche gewinnt die nach UTF-8-Bytes
kleinere neue Schreiber-ID, danach die kleinere Schritt-ID. Verlierer und ihre
Inhaltsschritte werden mit `veraltete_epoche` verworfen; ihre Bestätigungs-Maps
werden nicht vereinigt. Dies ist eine deterministische Konfliktregel im Datenvertrag,
keine Identitätsprüfung durch einen Transportdienst.

1. Gleiche Schritt-ID einmal berücksichtigen. Bei widersprüchlicher Nutzlast gewinnt
   die nach UTF-8-Bytes kleinste kanonische Schritt-Nutzlast, unabhängig von Ankunft.
2. **Stufe 1, kausale Gültigkeit:** Alle Übergaben unabhängig von der Autoritätswahl
   prüfen, auch spätere Wahlverlierer. Umschlag, Person als Urheber, Nutzlast und
   Belege müssen gültig sein. Alle Vorgänger müssen bekannt und selbst gültig sein.
   Unbekannte Vorgänger heißen `unknown_predecessor`, verworfene Vorgänger führen
   transitiv zu `rejected_predecessor`, verbleibende Vorgängerzyklen zu `causal_cycle`.
   Die Übergabeepoche muss größer als 0, die Anfangsepoche und jede transitive
   Vorgängerepoche sein; andernfalls gilt `veraltete_epoche`. Dafür wird beim
   topologischen Anwenden die höchste Vorgängerepoche mitgeführt. In dieser ersten
   Auswertung werden gewöhnliche Schritte ohne Autoritätssperre angewandt.
3. **Stufe 2, Autoritätswahl:** Nur gültige Übergaben nach
   `(epoche, neuer_schreiber, step_id)` sortieren. Pro Epoche den ersten Kandidaten
   nehmen, nur streng steigende Epochen zulassen. Daraus die Schreibphasen und ihre
   Abschlussgrenzen bestimmen und gewöhnliche Schritte mit diesen Sperren auswerten.
   Unberechtigte Schritte als `veraltete_epoche` verwerfen und in `stale_epochs`
   zählen. Die kausale Gültigkeit einer Übergabe erfordert keinen Wahlsieg ihrer
   Übergabevorgänger. Gewöhnliche Schritte benötigen dagegen erfolgreich angewandte
   Vorgänger; Inhalt, der von einer verlorenen Übergabe abhängt, ist keine gültige
   Basis einer weiteren Übergabe.
4. Unter den kausal verfügbaren gewöhnlichen Schritten jeweils das Minimum nach
   **(Epoche, Nummer, Schreiber, Schritt-ID)** anwenden. Ein Schritt ist erst nach
   allen erfolgreich angewandten Vorgängern verfügbar. Verbleibende Zyklen heißen
   `causal_cycle`.
5. Jeder Schritt wird auf einer Kopie angewandt; bei Fehler bleibt der Inhalt samt
   Fortschrittsmetadaten unverändert. Unbekanntes Ziel: `unknown_target`; weitere
   Gründe beispielsweise `missing_evidence`, `invalid_evidence`, `invalid_payload`,
   `person_required`, `summary_too_long`. Zähler/Ablehnungsbericht ändern sich trotzdem.

Eine Übergabe kann von einem gewöhnlichen Schritt abhängen, dessen Annahme erst
durch die Autoritätswahl feststeht. Diese Rückkopplung wird in Rust und Swift mit
derselben **synchronen Fixpunktiteration** aufgelöst. Start ist die Fehler-Map aus
Stufe 1. Aus der aktuellen Map wird ein Plan gewählt; anschließend werden alle
Übergaben erneut kausal geprüft, ohne Wahlsieg als Voraussetzung. Gewöhnliche
Vorgänger unterliegen jetzt dem Plan. Die neue Fehler-Map **ersetzt** die vorige;
vorläufige Fehler werden nicht gesammelt. Nur die autoritätsunabhängigen Fehler
aus Stufe 1 bleiben fest. So kann eine vorläufig gescheiterte Übergabe wieder gültig
werden. Stabilität bedeutet Gleichheit der gesamten Fehler-Map einschließlich Gründen.

Bei `T` eindeutigen Übergaben werden je Versuch höchstens `T + 1` solcher Runden
ausgeführt. Ist die Map dann nicht stabil, erhalten alle Übergaben, deren Eintrag
(Anwesenheit oder Grund) innerhalb dieses Versuchs wechselte, fest `causal_cycle`.
Danach startet der Versuch erneut mit den Fehlern aus Stufe 1 und diesen festen
Zyklusfehlern. Jeder Neustart fixiert mindestens eine weitere Übergabe; nach
höchstens `T + 1` Versuchen und damit `(T + 1)²` Runden ist die Map stabil. Diese
konservative Obergrenze ist Teil des Vertrags, keine zeitabhängige Abbruchentscheidung.
Am Fixpunkt wird die endgültige Autoritätskette gewählt. Ausgewählte Übergaben
übernehmen ihr bereits geprüftes Gültigkeitsergebnis; gewöhnliche Schritte werden
anschließend atomar und kausal angewandt. Die Prüfungsauswertungen verändern den
Ergebnisstand und seine Zähler nicht.

Beispiel: A und B konkurrieren in Epoche 2, A gewinnt lexikographisch, nennt aber
einen unbekannten Vorgänger. C in Epoche 3 bestätigt B bis Sequenz 2 und hängt von
B/2 ab. A scheidet vor der Wahl aus. B, B/2 und C werden gültig; C behält keinen
vorläufigen Fehler aus einem Plan mit A. Eine Übergabe auf unbekannter, verworfener
oder zyklischer Basis erzeugt keine Sperre anderer Schritte. Alle Regeln arbeiten
auf der vollständigen eindeutigen Menge und sind unabhängig von der Ankunftsreihenfolge;
auch verspätete Vorgänger werden bei jedem `result` neu bewertet.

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
auf fünf Satzteile und 1000 Unicode-Skalare gekürzt; der vollständige Text bleibt
archiviert. Zuerst wird mit der festen White_Space-Menge getrimmt, dann werden
höchstens 1000 Skalare gelesen. Sobald fünf nichtleere Teile durch `.`, `!`, `?`
abgeschlossen sind, endet das Lesen vor dem nächsten Nicht-Leerraum-Skalar.
Abschließend wird erneut mit derselben Menge getrimmt. Es gibt keine Normalisierung
und keine nachträglich angehängten Auslassungszeichen.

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
