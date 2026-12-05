# I4: Umsetzung `lva.stand/2`

Auftrag: #1139, Zielbild Abschnitt 7. Umsetzung im vorhandenen Arbeitsbaum,
ohne Commit, Push, Netzwerk oder zusätzliche Abhängigkeiten.

- [x] Gemeinsame synthetische Golden-Vektoren und generische Swift-/Rust-Leser anlegen.
- [x] Typisierte Wire-Modelle, deterministischen Replay und Belegprüfung in Rust bauen.
- [x] Dieselben Regeln in Foundation-only Swift abbilden.
- [x] v1 verlustfrei öffnen, ursprüngliche Daten archivieren und Import als Schritt darstellen.
- [x] Alle Vektoren im reinen Rust-Prüfstand prüfen; Merge-Fälle in sämtlichen
  Permutationen und nach jedem Präfix einspielen. Nur berührte Rust-Dateien formatieren.

Verifikation: 36 Vektoren im originalen Rust-Modul grün. App-Testlauf offline mit
`CARGO_TARGET_DIR=D:/tmp/codex/target-i4` versucht: nativer CMake-/MSBuild-Build von
`transcribe-cpp-sys` bricht vor den Rust-Tests ab. Swift unter Windows nicht gebaut.
Unabhängige Codeprüfung fand Dezimalrundung beim v1-Einlesen; zwei reproduzierende
Vektoren und `serde_json/float_roundtrip` beheben sie ohne zusätzliche Crates.

Entscheid: Der Abgleich behält die gesamte Schrittmenge und berechnet nach jeder
Erweiterung neu. Ein inkrementeller Reducer ohne Log könnte bei verspäteten
Vorgängern oder höheren Epochen nicht konvergieren. Die feste Ordnung ist eine
topologische Auswahl des jeweils kleinsten verfügbaren Schritts nach
(Epoche, Nummer, Schreiber, Schritt-ID), jeweils UTF-8-Byteordnung.

Prüfschwerpunkte: unbekannte/verworfene Vorgänger, Zyklen, widersprüchliche gleiche
Schritt-IDs, veraltete Epochen, unbelegte Zuständigkeiten/Termine, Empfehlungen
und v1-Status ohne belegtes Original. Die vollständige v1-Quelle bleibt erhalten;
der interne Import ist vom gewöhnlichen Bearbeiten getrennt.
