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

36 Vektoren decken die Abnahme und zusätzliche Randfälle ab: alle Eintragsarten,
fehlende/ungültige Belege, Modellvorschlag und Personbestätigung, Empfehlung und
Übernahme/Verwerfen, doppelte IDs einschließlich widersprüchlicher Nutzlasten,
Epochenwechsel, Offline-Schreiber, unbekannte Ziele/Vorgänger, transitive Ablehnung,
Zyklen, Agenda, wörtliche Zuständigkeit/Termin, Blockabschluss und Wiederöffnen,
Kurzfassung, Sonderzeichen und verlustfreie, wiederholbare v1-Migration. Zwei
Dezimalgrenzen verhindern plattformabhängige Zeitrundung beim v1-Öffnen.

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
