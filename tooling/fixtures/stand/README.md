# Gemeinsame Stand-Vektoren (`lva.stand/2`)

Synthetische Daten ohne Aufnahmen oder Personendaten. Der Vertrag dient VoiceCore
und Rust sowie dem gemeinsamen Besprechungsraum **#1034 K0/K1**. Er legt keine
Transport-, CRDT-, Berechtigungs- oder Kalenderanbindung fest.

Jede JSON-Datei enthält:

- `name`, `beschreibung`: stabile Fallkennung und Zweck.
- `ausgang`: `null` für leer oder ein unveränderter `LiveState` v1 mit Zeiten in Sekunden.
- `segmente`: synthetisches, vertrauenswürdiges Belegregister; Zeiten bereits in Millisekunden.
- `schritte`: Schritte im v2-Wire-Format, auch absichtlich ungültige.
- `erwartet.stand`: **String mit den exakten kanonischen UTF-8-JSON-Bytes**, ohne abschließenden Zeilenumbruch.
- `erwartet.verworfen`: nach Schritt-ID sortierte Liste `{schritt_id, grund}`.
- `merge: true` optional: beide Tests prüfen zusätzlich **jede Permutation** der Ankunft,
  materialisieren jeden Zwischenstand und spielen anschließend alle Schritte nochmals ein.

61 Vektoren decken die Abnahme und zusätzliche Randfälle ab: alle Eintragsarten,
fehlende/ungültige Belege, Modellvorschlag und Personbestätigung, Empfehlung und
Übernahme/Verwerfen, doppelte IDs einschließlich widersprüchlicher Nutzlasten,
Epochenwechsel, Offline-Schreiber, unbekannte Ziele/Vorgänger, transitive Ablehnung,
Zyklen, Agenda, wörtliche Zuständigkeit/Termin, Blockabschluss und Wiederöffnen,
Kurzfassung, Sonderzeichen und verlustfreie, wiederholbare v1-Migration. Zwei
Dezimalgrenzen verhindern plattformabhängige Zeitrundung beim v1-Öffnen.

## Schreibautorität und Textregeln

Ein Stand hat eine gemeinsame Schreibautorität. Der Personenschritt
`schreibrecht_uebernehmen {neuer_schreiber, epoche, bestaetigt_bis}` überträgt sie
mit streng steigender Epoche; `writer` und `writer_epoch` entsprechen dem neuen
Schreiber und der neuen Epoche. Die Map `bestaetigt_bis` ordnet Schreiber-IDs ihre
letzte anerkannte Nummer zu (fehlend: 0). Ein alter Schritt wird nur innerhalb
seiner Schreibphase und bis zur Grenze der ersten folgenden Übergabe akzeptiert.
Diese bestätigte Historie bleibt bei jeder weiteren Übergabe erhalten. Auch
Personenschritte oberhalb der Grenze werden mit `veraltete_epoche` verworfen.
Gleichzeitige Übergaben gleicher Epoche wählen die nach UTF-8-Bytes kleinere neue
Schreiber-ID, danach Schritt-ID; der Verlierer wird verworfen und bestätigt nichts.
Die zweistufige Auswertung prüft zunächst die kausale Gültigkeit **aller** Übergaben
unabhängig vom Wahlsieg, einschließlich streng steigender Vorgängerepochen. Erst
danach wählen gültige Übergaben die Autoritätskette. Hängt eine Übergabe von einem
gewöhnlichen Schritt ab, dessen Annahme von der Wahl abhängt, werden die
Gültigkeitsfehler synchron bis zum Fixpunkt neu berechnet. Vorläufig gescheiterte
Kandidaten können wieder gültig werden. Nach höchstens `T + 1` Runden pro Versuch
werden wechselnde Kandidaten als `causal_cycle` fixiert und der Versuch neu gestartet;
insgesamt höchstens `(T + 1)²` Runden bei `T` eindeutigen Übergaben, identisch in
Rust und Swift. Ungültige oder kausal scheiternde Übergaben setzen keine Sperre. Der v1-Import ist
keine Schreibautorität und wird durch Übergaben nicht gesperrt.

Die Fälle 10, 11 und 32 sind an dieses Modell angepasst; alle bisherigen Fallkennungen
bleiben erhalten. Fälle 37–40 und 47–55 prüfen insbesondere verspätete Schritte vor
und nach der Grenze, zwei Übergaben, konkurrierende Übergaben, Personenschritte,
fehlende/verworfene Vorgänger und unberechtigte Epochen. Fälle 56–61 ergänzen das
A/B/C-Gegenbeispiel (ungültiger Gewinner A in Epoche 2, gültiges B samt B/2 und
Folgeübernahme C in Epoche 3), zirkuläre Autoritätsabhängigkeiten, streng steigende
kausale Epochen, echte Vorgängerzyklen, Inhalt eines Wahlverlierers und die Gültigkeit
eines Übergabevorgängers unabhängig von dessen Wahlsieg. Alle sechs
laufen einschließlich aller Permutationen, Präfixmaterialisierung und Duplikate.
Die markierten Fälle laufen
auf Rust und Swift durch sämtliche Ankunftspermutationen mit Präfixmaterialisierung.

Für Trim und Leerheit gilt ausschließlich **U+0009–U+000D, U+0020, U+0085, U+00A0,
U+1680, U+2000–U+200A, U+2028, U+2029, U+202F, U+205F, U+3000**. U+200B zählt
als Inhalt. Satztrenner sind ausschließlich `.`, `!`, `?`; nur nichtleere Teile
zählen. Kurzfassungen sind auf fünf Teile und 1000 Unicode-Skalare begrenzt. Die
Migration trimmt, liest bis zu dieser Skalar-/Satzgrenze und trimmt abschließend;
der Originaltext bleibt im Archiv. NFD wird nicht normalisiert. Fälle 41–46 und 49
prüfen diese Regeln einschließlich kombinierender Zeichen. Die Swift-Goldentests
vergleichen `Data(utf8)`, damit kanonische String-Gleichheit keine Byteabweichung
verdeckt. Die vollständige Anfangsautoritäts- und Replay-Regel steht im Vertrag.

`build_vectors.py` schreibt die Dateien aus **expliziten Erwartungen**, nicht aus
dem produktiven Reducer. Es braucht nur Python-Standardbibliothek. Nach Änderungen
`python tooling/fixtures/stand/build_vectors.py` ausführen und die Golden-Diffs prüfen.

## Prüfen

Rust (App, PowerShell, offline):

```powershell
$env:CARGO_NET_OFFLINE = 'true'
$env:CARGO_TARGET_DIR = 'D:/tmp/codex/target-i4'
cargo test --offline --locked --lib live_stand
```

Ausführung im Verzeichnis `apps/local-voice/src-tauri`. Wenn native App-Abhängigkeiten
den Lauf verhindern, bindet der kleine Prüfstand **dieselben Produktionsdateien und
Tests** direkt ein, ohne Tauri oder eine Kopie des Reducers:

```powershell
cargo test --offline --locked --manifest-path tooling/fixtures/stand/rust-check/Cargo.toml
python -m ruff check tooling/fixtures/stand/build_vectors.py
```

Dieser zweite Befehl läuft ab Repo-Wurzel. Die serde-Versionen entsprechen dem
App-Lockfile. `float_roundtrip` aktiviert nur korrekt gerundetes Parsing in der
vorhandenen serde_json-Abhängigkeit, ohne zusätzliche Crates.

Swift auf einem Mac, im Verzeichnis `apps/apple/VoiceCore`:

```sh
swift test --filter LiveStandV2GoldenTests
```

Beide Leser finden die Fixtures automatisch. Optional kann `STAND_FIXTURES` auf
einen anderen Ordner zeigen. Swift wird im Windows-Arbeitsbaum nicht gebaut.

Vertragsdetails: [lva.stand/2](../../../apps/local-voice/docs/live-stand-v2.md).
