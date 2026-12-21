# Fortschritt-Sync: Vertrag und gemeinsame Fixtures (B2a, lva#1014)

Dieser Vertrag gilt für Desktop, iPhone und Mac. B2a ändert kein Laufzeitverhalten.
„Soll“ bezeichnet die Anschlussarbeit in B2d/B2e/B2f, nicht bereits zugesicherte
Gerätekompatibilität. Auslöser, Öffnungsreihenfolge und Geräteabnahme gehören zu
B2b/B2c/B2g. Grundlage für Sitzungen und Historien bleibt
[L1: Lesesitzungen und Fortschritt](l1-reading-log.md).

## Schlüssel und Transport

Schlüssel sind unveränderte, groß-/kleinschreibungssensitive UTF-8-Strings.
Kein Trimmen, keine Unicode-Normalisierung, kein lokaler Speicherpräfix im Hash.
Kennungen stammen aus Metadaten; Reiter wie `translation:en` bleiben vollständig.

| Inhalt | Positionsschlüssel | Einheit |
|---|---|---|
| Originaltext, auch Altbuch ohne Fassungen | `text:<page_id>:original` | `chars` |
| Anderer Textreiter | `text:<page_id>:<tab>` | `chars` |
| Hörbuch ohne Fassungen | `audio:<book_id>` | `ms` |
| Hörbuch einer Fassung | gespeichertes `edition.audio_key` | `ms` |
| Text einer Fassung | `text:<edition.text.page_id>:original` | `chars` |
| Sitzungsprotokoll des übergeordneten Buchs | `reading:<book_id>` | keine Kapitelposition; `offset: 0` |
| Kurzbuch, Soll ab B2e | `kurzbuch:v1:<book_id>:<language>:<blob>` | `chars` |

Ein gespeicherter Audio-Schlüssel hat Vorrang, auch wenn er nicht dem üblichen
Neuschlüssel `audio:<book_id>:<edition_id>` entspricht. Ohne Fassungen wird kein
Fassungssegment erfunden. Bei leerem `audio_key` ergänzen Swift und Rust den
Fassungsneuschlüssel; der direkte TS-Helfer fällt heute auf `audio:<book_id>`
zurück. Die gemeinsame Normalisierung bleibt als B2e-Anschlussfall markiert.

Lokal steht vor Positionsschlüsseln `progress.`, im Desktop-WebView zusätzlich
`lva.ui.`. Die Sammlung `progress` überträgt `{key, record}` unter
`p_` + den ersten 40 kleingeschriebenen Hexzeichen von SHA-256 des Schlüssels.
`reading:<book_id>` ist dabei ebenfalls ein Positionsschlüssel, keine
Transportkennung für die Sammlung `reading_history`.

`reading_history` verwendet die Buchkennung selbst als Objekt-ID und
`{book, records: {<Positionsschlüssel>: <Datensatz>}}` als Nutzlast. Die lokale
Spiegelung heißt `reading_history.<book_id>`. Sitzungen eines Kurzbuchs gehören
zum übergeordneten Buch, seine Position bleibt getrennt. Der `progress`-Drahtwert
lässt `reading_log` und `coordinate_history` weg; `reading_history` erhält auch
den aktiven Stand. Die Datensätze beider Sammlungen werden mit derselben Union
zusammengeführt, einschließlich unbekannter Felder.

Die Sammlung `bookmark` transportiert `{key, value}`; `value` ist ein JSON-String.
Ihre ID ist `b_` + derselbe SHA-256-Ausschnitt über den vollständigen Schlüssel:
`tts.resume.<page_id>:<tab>` oder `tts.bookmarks.<Reader-Schlüssel>`.
Das sind keine `progress`-Datensätze. Desktop vereinigt bei ungesicherten lokalen
Änderungen Lesezeichen, behält dabei aber seine lokale Weiterlese-Stelle.
Vollständiger iPhone-Verbrauch dieser Schlüssel ist ein eigenes Paket; die
ID-Prüfung in VoiceCore bedeutet nicht, dass der iPhone-Reader sie unterstützt.

## Einheiten und Textkoordinaten

`updated`, `start_ms` und `end_ms` sind Unix-Millisekunden. Audiopositionen sind
Millisekunden, keine Sekunden. `chars` zählt UTF-16-Codeeinheiten, keine
UTF-8-Bytes, Unicode-Skalare oder sichtbaren Zeichen. Bereiche sind halboffen
`[von, bis)`. Überlappende und anstoßende Bereiche werden vereinigt.

Desktop schreibt heute Rohtextkoordinaten ohne `source_hash`. iPhone schreibt
normalisierte Textkoordinaten mit `source_hash` und gegebenenfalls
`source_edition`. Die Hash-Eingabe folgt `LiveTranslation.hashInput`: NFC,
CRLF/CR nach LF, führendes BOM entfernen, genau ein Schluss-LF; Positionen
beziehen sich auf diesen normalisierten Text. Markdown-Rohtext und aufbereiteter
Playertext dürfen ebenfalls nicht durch bloßes Kopieren einer Zahl gleichgesetzt
werden. `source_edition` ersetzt weder den Positionsschlüssel noch den Hash.

Nur gleiche nichtleere Hashes oder zwei ungestempelte Rohstände zählen in
gleichen Koordinaten. Andere Koordinaten werden unter `coordinate_history.raw`
beziehungsweise `coordinate_history["hash:<source_hash>"]` ohne rekursive Historie
erhalten. Eine Positionsübernahme benötigt eine geprüfte Abbildung zum aktuellen
Text; bei unsicherer Abbildung darf kein fremder Offset als Rohposition gelten.
Der Desktop-Reader-Verbrauch und die Reiterwahl bleiben B2d. Die Unicode-Fixture
enthält CRLF, CR, ein Surrogatpaar und ein kombinierendes Zeichen: Rohtextlänge 9,
normalisierte Länge einschließlich Schluss-LF 8. Das ist keine allgemeine
Markdown-Abbildungsimplementierung in Rust oder TypeScript.

## Zusammenführen, Herkunft und Gleichstand

Bei verschiedenen `updated` gewinnt die jüngste Weiterlese-Stelle, auch bei
einem absichtlichen Rücksprung. Es gewinnt ausdrücklich nicht der größte Offset.
In denselben Koordinaten bleiben `heard` und `read` vereinigt; `frontier` sinkt
nicht. Altstände ohne Grenze verwenden vorhandene Bereichsenden, sonst ihren
Offset als bisherige Reichweite. `finished` bleibt wahr, wenn eine Seite es setzt.
Sitzungen vereinigen sich je `(device, start_ms)`; `end_ms` und `to` steigen
unabhängig. Begrenzung und Budget sind in L1 festgelegt.

Soll ab B2f: Ein additives `origin: {device, event_id}` gehört zum gewinnenden
Positionsereignis. `device` ist eine stabile zufällige Gerätekennung, `event_id`
eine je Ereignis neu vergebene Kennung; beide enthalten keine Konto-, Text- oder
Dateiinhalte. Ein alter Gewinner ohne Herkunft erbt keine Herkunft des Verlierers.
`source_edition` beschreibt die Textfassung, nicht das schreibende Gerät.

Soll ab B2f: Bei gleichen Zeitstempeln gewinnt das lexikografisch größere Paar
`(origin.device, origin.event_id)` nach UTF-8-Bytes, fehlende Werte als Leerstring.
Bei auch dort gleichem Paar entscheidet die lexikografisch größere kanonische
JSON-Darstellung des Positionsbündels (`offset`, `anchor`, `source_hash`,
`source_edition`, `unit`): Schlüssel nach UTF-8-Bytes sortiert, fehlende Werte als
`null`, endliche Zahlen als kürzeste JSON-Darstellung, ohne Leerraum. Bereiche,
Historien und andere Unionsfelder gehören nicht zu diesem Vergleich. Damit hängt
der Positionsgewinner nicht von der Empfangsreihenfolge ab. B2f muss auch diesen
Altstands-Fallback mit weiteren Vektoren absichern. Heute gewinnt bei Gleichstand
der erste Eingang; die Fixture `gleichstand` ist deshalb auf allen Seiten ausgesetzt.

Zeitstrategie: Wanduhrwerte sind Geräteangaben, keine verlässliche globale Zeit.
B2a führt weder Serverzeitkorrektur noch Hybriduhr ein; eine vorgehende Uhr kann
vorläufig gewinnen. Die monotone Uhr misst Sitzungsdauer, nicht Sync-Reihenfolge.
Die Uhrzeitstrategie und der additive Herkunftsschreibweg werden in B2f umgesetzt.

## Kurzbuch-Versionierung (Soll für B2e)

`v1` versioniert das Schlüsselformat, der vollständige Blob-Verweis den Inhalt.
Gleiches Buch, gleiche Sprache und gleicher Blob ergeben auf allen Geräten
denselben Schlüssel. Neue Sprache oder neuer Blob ergeben einen getrennten
Stand, auch bei gleichem 12-Zeichen-Präfix. Kein Kürzen des Blob-Verweises und
kein Rückschluss aus dem Titel. Die Fixture verwendet synthetische 64-Hex-Blobs.
Ohne vorhandenen gemeinsamen Blob-Verweis wird keine Gleichheit geraten.

Heute verwendet Desktop `doc:<page_id>:<doc_id>`, iPhone
`text:<book_id>_kurzbuch_<language>_<blob-Präfix-12>:original`. B2e muss bestehende
Zuordnungen über Metadaten additiv als Alias/Import übernehmen; Altstände bleiben
erhalten. B2a schreibt keine neuen Schlüssel und migriert keine Daten.

## Fixtures und Testgrenzen

Einzige Datenquelle ist
[`progress-sync-contract.json`](../../local-voice/scripts/fixtures/progress-sync-contract.json),
`schema: 1`. Keine Kopie und keine zur Laufzeit aus Produktivcode erzeugten Sollwerte.

- `keys`: acht Fälle für Altbuch, Fassungen, Reiter, Sitzung, Resume und Lesezeichen
  mit festen Transport-IDs. TS/Swift prüfen ihre vorhandenen Schlüssel-Helfer;
  Rust/Swift ihre produktiven ID-Helfer. TS besitzt keinen Transport-ID-Helfer und
  prüft dafür den unabhängigen SHA-256-Vektor. Sitzungs- und Bookmark-Schlüssel
  sind Transportproben, keine Tests privater iPhone-Aufrufstellen.
- `merges`: sechs aktive Fälle für Rücksprung, Audioeinheit, Altstand,
  Roh-/Hashwechsel und Sitzungsunion; alle drei Sprachen rufen ihre produktive
  Union auf, in beiden Reihenfolgen und mit Wiederholung. Zwei weitere Fälle
  (`gleichstand`, `herkunft-nicht-erben`) prüfen denselben produktiven Weg,
  bleiben aber ausdrücklich für B2f übersprungen/ignoriert.
- `coordinates`: dieselben UTF-16-Längen auf allen Seiten; Swift prüft zusätzlich
  den vorhandenen produktiven Normalisierer. Rückabbildung im Desktop ist B2d.
- `history`: verweist auf denselben Sitzungsfall und legt Buch-ID und
  Datensatzschlüssel des Historienumschlags fest. Rust prüft Empfang und erneutes
  Sammeln, Swift `SyncedReadingHistory.merging`, TS die gemeinsame Datensatzunion
  (der Historientransport liegt im Rust-Kern). Eine Ersatzhistorie ist Gegenprobe.
- `pending_keys`: sechs dokumentarische Anschlussproben für iPhone-Reiter,
  leeren TS-Audioschlüssel und Kurzbuch auf beiden Plattformen, neue Version und
  andere Sprache. Sie sind ausdrücklich übersprungen/ignoriert (B2d/B2e).
  Die heutigen und gewünschten Schlüssel sind Daten, keine nachgebaute
  Produktivimplementierung. Beim Scharfschalten muss der jeweilige produktive
  Aufruf/Alias an die Probe angeschlossen werden; nur `skip` zu löschen reicht
  bei diesen dokumentarischen Fällen nicht.

Gegenproben: falscher lokaler Präfix verletzt jeden ID-Vektor; Ersatzschreiben
verletzt die Merge-Erwartungen; UTF-8-Bytes verletzen die UTF-16-Längenprobe.
Alle Daten sind synthetisch. Die Tests geben keine Nutzinhalte oder Geheimnisse aus.
Testanbindungen: `scripts/fortschritt-sync.test.mjs`, Rust `sync/books.rs` und
VoiceCore `LibraryTests.swift`. Keine neue Abhängigkeit, keine neue Swift-Datei.

B2a wurde im Umsetzungsauftrag ohne Tests oder Builds bearbeitet. Node-, Cargo-
und XCTest-Gates sowie echte Geräteabnahme sind vom ausführenden Thread bzw.
auf dem Mac nachzuholen. Übersprungene Sollfälle gelten nicht als bestandene
Gerätekompatibilität; insbesondere bleibt B2g ein eigenes Integrationsgate.
