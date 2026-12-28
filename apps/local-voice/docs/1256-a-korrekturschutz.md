# PR A (lva#1256): Schutz offener Korrekturen, main gegenüber A

Stand: Zweig `local/1256-a` auf `origin/main` 241bdbbf7. Zeilennummern zu diesem
Stand. „TS“ = `src/components/settings/tts/TtsSettings.tsx`, „Spec“ =
`tests/readaloud-translate.spec.ts`, „Ablage“ =
`src/lib/reader/korrekturAblage.ts`, „AblageApp“ =
`src/lib/reader/korrekturAblageApp.ts`, „Automat“ =
`src/lib/reader/feldZustand.ts`, „mod.rs“ = `src-tauri/src/managers/tts/mod.rs`.

## Was main heute schützt

| Schutz auf main (Datei:Zeile) | in A (Datei:Zeile) | Test auf A grün |
| --- | --- | --- |
| Lesefehler der Seite: nichts anzeigen, sichtbar melden (lva#1250, TS:1428-1432) | TS:2160-2164 (unverändert) | Spec „ein Lesefehler zeigt die Seite nicht leer und speichert nichts, bis sie wieder geladen ist (lva#1250)“ |
| `savePageState` schreibt nie für eine nicht geladene Seite (TS:1607-1610) | TS:2339-2342 (unverändert) | Spec „Wechsel zu einer Seite mit Lesefehler: kein Text der vorigen Seite, nichts für sie gespeichert (lva#1250)“ |
| `ladestand`/`giltNoch`: Ergebnisse nur für denselben Ladevorgang (TS:547-560) | TS:606-619; dazu „bereit“ nur mit gleicher Ladenummer (Automat:106-112) | Spec „A→B→A: die verspätete Antwort für B erreicht das Feld von A nicht (lva#1256)“ |
| Gesperrtes Feld, solange die Seite nicht geladen ist (`seiteGesperrt`, TS:521) | TS:578; Bearbeiten zusätzlich nur bei `feldBereit` (TS:4525-4528, 6793) | Spec „nach dem Sprachwechsel nimmt das Feld bis zum Treffer keine Eingaben an (lva#1249)“ |
| Korrektur nur, wenn das Feld zu Original und Sprache gehört (`translationFor`, TS:4147) | TS:1012-1027 (`korrigiere` nur bei `feldBereit`, Schlüssel aus dem Feld) und Ablage:74 (Schlüssel Seite, Original, Sprache) | Spec „tippen und binnen 600 ms Sprache wechseln und zurück: die Bearbeitung bleibt (lva#1249)“; Unit „Schlüssel sind getrennt“ (`scripts/korrektur-ablage.test.mjs`) |
| Unveränderte maschinelle Übersetzung wird nicht abgelegt (TS:4148) | TS:1023 | Spec „eine unveränderte maschinelle Übersetzung wird nicht noch einmal abgelegt“ |
| Zurückändern innerhalb der Ruhezeit schreibt keinen Zwischenstand | TS:1023 (`ablage.offen`) | Spec „ändern und binnen 600 ms zurückändern: der Zwischenstand kommt nie zurück (lva#1249)“ |
| Teilergebnis wird nie als Übersetzung abgelegt (TS:4151) | Automat:193-199 (`teilstand` ist nicht bearbeitbar, `korrigiere` nimmt nichts an) | Spec „neu übersetzen mit Start und Abschnitt vor dem Ende legt nichts ab (lva#1249)“ |
| Korrektur nur auf dem geladenen Stand (TS:4157) | TS:1012-1015 (`feldBereitJetzt`) | Spec „Sprachwechsel mit Lesefehler: Abspielen und Speichern gesperrt, keine Kernaufrufe (lva#1256)“ |
| Ruhezeit 600 ms und Nachschreiben bei Seitenwechsel (TS:4161-4173) | Ablage:128-183 (Kette je Schlüssel, übersteht den Seitenwechsel), AblageApp: Sofortschreiben bei `pagehide`, `beforeunload`, `visibilitychange` | Spec „Seitenwechsel innerhalb der Ruhezeit: die Korrektur wird für die alte Seite gespeichert (lva#1256)“ |
| Geladene Übersetzung ist nicht wegrückgängig machbar (`syncPresent`, TS:1255) | TS:972-988 (`gibFeldFrei`) | Spec „eine aus dem Speicher geladene Übersetzung lässt sich nicht wegundo-n“ |
| Vorhandene, nicht lesbare Übersetzungsdatei bleibt stehen (lva#1252, mod.rs:2727, Rust-Test `uebersetzung_ohne_gueltigen_text_wird_nicht_ersetzt`) | mod.rs:2775 (`translation_ablegen` unverändert, Test mod.rs:9430) | Rust-Test, in der Cloud nur als herausgelöste Fassung ohne Tauri übersetzt und grün; `cargo test` am PC nötig |

## Was A zusätzlich schützt

| Fall | in A | Test |
| --- | --- | --- |
| Älteres Schreiben antwortet später | Ablage:128-183 | Unit „zwei schnelle Änderungen, erste Antwort kommt zuletzt“; Spec „neuerer Text während eines hängenden Schreibens“ |
| Start mit offener oder nicht speicherbarer Korrektur | Ablage:231 (`schreibe`), TS `translateText` | Spec „Start mit nicht speicherbarer Korrektur wird verweigert …“, „Start während eines laufenden Schreibens wartet …“ |
| Seite wird gelöscht | AblageApp:49-62, `KorrekturVerwaist.tsx` | Spec „Seite löschen mit offener Korrektur …“, Unit „Löschen: …“ |
| Nicht lesbare Korrektur gilt nicht als „nicht vorhanden“ | mod.rs:2805 (`uebersetzung_nachschlagen`) | Rust-Test `unlesbare_korrektur_ist_ein_fehler_nicht_die_maschinelle_fassung`; Spec „nicht lesbare Übersetzung: Feld bleibt gesperrt …“ |

## Sichtbare Änderung gegenüber main

Korrekturen, die main unter dem Schlüssel `v2-geschuetzte-marken` abgelegt hat,
bleiben als Dateien liegen, werden aber nicht mehr automatisch gezeigt. Die
Oberfläche bietet sie als „Frühere Korrektur gefunden“ an
(Rust-Test `fruehere_korrektur_wird_trotz_maschineller_fassung_angeboten`).

## Bleibt bei PR B

Schließen der App und Update: A schreibt nur bei `pagehide`/`beforeunload`
sofort; eine Zusage, dass dabei nichts verloren geht, gibt erst B.
