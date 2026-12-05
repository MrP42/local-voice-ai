# Desktop-Live-Untertitel (Ü2, lva#1159)

`untertitel_starten { quelle: "mikrofon" | "systemton", ziele: ["en"],
quellsprache?: "de" }` startet genau eine Sitzung. `untertitel_stoppen` ist
idempotent. Vor invoke auf `untertitel` und `untertitel-fehler` hören.
Kein lokales Übersetzungsmodell: `no_local_model`, noch vor Aufnahmebeginn.
Ein zweiter Start ergibt `already_running`; Startfehler geben den Slot frei.

Die lokale Auswahl stammt aus `reader_live::route`: aktives lokales Modell,
sonst ein anderes aktiviertes lokales Modell; eingebauter Server muss bereit
sein. Das Ziel bleibt für die Sitzung fest. Versand ausschließlich über
`llm_versand` mit `translator::translation_prompt`; kein Cloud- oder CLI-Rückfall.
Die Erkennung nutzt das gewählte lokale ASR-Modell, lädt es bei Bedarf nach
und berücksichtigt die Quellsprache nur für diesen Aufruf. Ohne Vorgabe gilt
`auto` (auch als Sprachkennung im Ereignis); es werden keine Einstellungen geändert.

Aufnahme: vorhandene `MeetingMicCapture` / `LoopbackCapture`, 16 kHz mono;
derselbe `VadSegmenter` mit 350 ms Pause (30-ms-Raster: Entscheidung bei 360 ms).
Momentaufnahmen alle 400 ms gehen kumulativ an die vorhandene ASR; endgültige
Segmente bleiben in Reihenfolge erhalten. VAD, ASR und Übersetzung arbeiten
getrennt. Audio- und ASR-Queues sind begrenzt; überholte Teilerkennungen werden
zusammengefasst. Auch der Übersetzungsrückstand ist auf 64 Einheiten bzw.
30 Sekunden begrenzt. Überlauf meldet einen Fehler und beendet die Aufnahme.
Laufzeitfehler verlangen vor einem Neustart `untertitel_stoppen`.

Ereignis `untertitel`: Nutzlast **lva.untertitel/1**. Übersetzungen nutzen Ü1
unverändert, einschließlich Satzgrenzen (Komma / zwölf Wörter), Ersetzung,
Cache und Epochen. Originalzeilen erscheinen sofort nach der Teilerkennung
im eigenen Strom `<strom>/original`: ihre `nr` ist die stabile ASR-Segmentkennung,
während übersetzte Teilsätze eigene Satzkennungen haben. Konsumenten ersetzen
nach `(strom, epoche, nr, ziel.sprache)`. Leere Texte sind Löschungen. Nach
Stopp gelangen keine verspäteten Ergebnisse in Ausgabe oder Cache. Laufender
lokaler HTTP-Versand wird abgebrochen; native ASR läuft gegebenenfalls aus.
Es werden keine Untertiteltexte protokolliert oder als Aufnahme gespeichert.

## Prüfungen ohne App-Build

Von der Repo-Wurzel in PowerShell:

```powershell
$env:CARGO_TARGET_DIR = 'D:/tmp/codex/target-i4'
& ./apps/local-voice/scripts/untertitel-pruefen.ps1
```

Der Prüfstand verwendet vorhandene, zusammengehörige Rust-Artefakte aus
`src-tauri/target/debug/deps` und kompiliert Originalquellen von Ü1, Medienkern
und Ü2. Beim Meeting-Segmentierer entfällt ausschließlich das letzte native
Silero-Fixture-Testmodul; seine Produktion und Unit-Tests bleiben gleich.
Der VAD-Trait wird ohne ONNX eingebunden. **Nicht abgedeckt:** `untertitel/app.rs`,
Tauri, Hardware, vollständiger Reader und der native ASR-Adapter. Das Windows-Tor
muss die App kompilieren und die von Hand ergänzten Bindings abgleichen:

```powershell
cargo run --offline --locked --example bindings_export -- ../src/bindings.ts
```

## Opt-in-Latenzprüfung mit echtem Modell

App im Entwicklungsmodus mit `LVA_UNTERTITEL_LATENZ=1` starten (lokales
Übersetzungsmodell/Server bereitstellen, ASR-Modell wählen). In der DevTools-Konsole:

```javascript
const { pruefen } = await import('/src/tools/untertitelLatenz.ts');
await pruefen('mikrofon', ['en'], 30, 'de');
// oder: await pruefen('systemton', ['en'], 30, 'de');
```

Währenddessen vollständige Sätze mit Pausen sprechen/abspielen. Das Werkzeug
startet und stoppt die Sitzung, liefert Einzelwerte, p50, p95, Maximum und
`ziel_erreicht` (alle Werte ≤ 1500 ms). Gemessen wird bis zur endgültigen
Übersetzungsausgabe, einschließlich VAD-Nachlauf, ASR, Queues und Modellaufruf.
Null Messwerte sind ein Fehler. Auf Windows wird die Uhr am QPC-Stempel des
ersten Audioblocks verankert, einschließlich Verzögerung bis zum Callback.
Ohne gültigen Stempel wird konservativ ab Capture-Start einschließlich Aufbau
gemessen; ohne Hardware-Wortzeiten sind Teilzeiten proportional angenähert.
Dies ist eine Messung auf der Capture-Zeitachse, keine behauptete
Wortzeitgenauigkeit. Modell, Hardware und Messwerte für die Abnahme festhalten.
Das Quellzeilenziel ≤ 500 ms hängt von der tatsächlichen ASR-Geschwindigkeit ab.

**Plattformgrenze:** Mikrofon nutzt den plattformübergreifenden Meeting-Capture.
Der vorhandene Systemton-Capture unterstützt Windows; auf macOS/Linux schlägt
er fehl (`capture_failed`). Mac-Systemton und echte Latenzwerte bleiben offen.
Es wurde keine zweite Aufnahmepipeline eingeführt.
