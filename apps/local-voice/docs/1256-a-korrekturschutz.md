# PR A (lva#1256): Schutz offener Korrekturen, main gegenüber A

Stand: Zweig `local/1256-a` auf `origin/main` 241bdbbf7. Zeilennummern zu diesem
Stand (Spalte „main“: zu main). „TS“ =
`src/components/settings/tts/TtsSettings.tsx`, „Spec“ =
`tests/readaloud-translate.spec.ts`, „Ablage“ =
`src/lib/reader/korrekturAblage.ts`, „AblageApp“ =
`src/lib/reader/korrekturAblageApp.ts`, „Automat“ =
`src/lib/reader/feldZustand.ts`, „mod.rs“ = `src-tauri/src/managers/tts/mod.rs`,
„Node“ = `scripts/korrektur-ablage.test.mjs`.

## Jeder Weg, auf dem eine Korrektur verschwinden kann

| Weg | Wodurch geschlossen | Test |
| --- | --- | --- |
| Tippen und Puffer (Ruhezeit, ältere Antwort kommt zuletzt) | Eine Schreibkette je Schlüssel, nie zwei Schreibvorgänge zugleich, der neueste Stand gewinnt. Jede Eingabe steht zusätzlich sofort in der Vormerkung (`localStorage`). | Node „zwei schnelle Änderungen, erste Antwort kommt zuletzt“, „Schreibketten: B verdrängt das gescheiterte A nicht …“, „Vormerkung: jede Eingabe steht sofort im Speicher …“; Spec „neuerer Text während eines hängenden Schreibens …“ |
| Seitenwechsel | Die Warteschlange gehört der App, nicht der Ansicht; der Schlüssel trägt die Seite. | Spec „Seitenwechsel innerhalb der Ruhezeit …“ |
| Sprachwechsel | Der Schlüssel trägt die Sprache; das Feld nimmt bis zum Treffer nichts an. | Spec „tippen und binnen 600 ms Sprache wechseln und zurück …“, „nach dem Sprachwechsel nimmt das Feld bis zum Treffer keine Eingaben an“; Node „Schlüssel sind getrennt …“ |
| Neuladen, auch während ein Schreiben läuft | Vormerkung. Beim nächsten Start prüft das Hauptfenster: Seite vorhanden, dann schreiben, sonst mit Kopieren und Verwerfen anbieten. In der neuen Sitzung Getipptes gewinnt. | Spec „Neuladen, während ein Schreiben läuft …“, „Neuladen, Seite inzwischen weg …“; Node „Vormerkung: nach dem Neustart erst prüfen, dann schreiben …“, „Vormerkung: fehlt das Ziel …“ |
| Fensterschluss, Beenden, Update | Wie main: sofort schreiben bei `pagehide`, `beforeunload`, `visibilitychange`. Zusätzlich die Vormerkung. Das Warten auf den Abschluss kommt erst mit PR B. **Offen:** WebView2 schreibt `localStorage` verzögert auf den Datenträger; endet der Prozess unmittelbar nach der Eingabe, kann die Vormerkung fehlen (am PC prüfen). | Kein eigener Test für das Beenden; die Neuladen-Tests belegen Vormerkung und Wiederaufnahme |
| Schreibfehler | Der Text bleibt vorgemerkt, Meldung, Wiederholung; Übersetzen und Live starten nicht. | Node „Schreibfehler: Text bleibt vorgemerkt …“, „Schreibfehler, dann neuere Eingabe …“; Spec „Start mit nicht speicherbarer Korrektur wird verweigert …“ |
| Platte voll | Der Kern schreibt über Zwischendatei und Umbenennen, die alte Datei bleibt; der Text bleibt vorgemerkt. Ist auch `localStorage` voll, wird der ältere Stand entfernt und gemeldet. **Offen:** Ist beides voll und die App wird geschlossen, ist der gemeldete, ungespeicherte Text verloren. | Node „schreibe(): ein Fehlschlag (Platte voll) …“, „Vormerkung: ist der Speicher voll …“ |
| Seite löschen | Ab Löschbeginn sind die offenen Texte der Seite festgehalten, auch wenn sich der laufende Auftrag vor der Löschantwort bestätigt. Danach Karte mit Kopieren und Verwerfen; scheitert die Löschung, geht das Schreiben weiter. | Spec „Seite löschen mit offener Korrektur …“, „Seite löschen: bestätigt sich das Schreiben vor der Löschantwort …“; Node „Löschen: …“ |
| Buch löschen (Papierkorb, endgültig, Aufräumen nach 30 Tagen) | Vor dem Papierkorb wird geschrieben; alle offenen Texte sind für die Dauer festgehalten; danach wird jedes Ziel geprüft (alle Seiten, auch Nebenfassungen). Ziel weg oder nicht prüfbar: Karte. | `library.spec.ts` „Endgültig löschen: die offene Korrektur einer Nebenfassung bleibt erreichbar“; Node „Sicherung: …“ (zwei Fälle). Das Aufräumen nach 30 Tagen nutzt dieselbe Sicherung, ohne eigenen Test |
| Hörbuch ersetzen (alte Transkriptseite entfällt) | Läuft über `loescheSeite` wie „Seite löschen“. | Kein eigener Test |
| Zusammenführen | Eine Sicherung über den ganzen Vorgang: Quellseite weg oder Original der Zielseite geändert, dann Karte. Schon gespeicherte Übersetzungen der Quellseiten bleiben wie in main ohne Seite liegen. | `library.spec.ts` „Zusammenführen: wechselt das Original der Zielseite …“; Node „Sicherung: …“ |
| Originalwechsel | Schlüssel aus Seite, Original und Sprache: eine Korrektur landet nie bei einem anderen Original. Offene Texte zum alten Original werden unter dem alten Schlüssel geschrieben. Wie main: gespeicherte Korrekturen zum alten Original zeigt das Feld nicht, die Datei bleibt. | `library.spec.ts` „Zusammenführen …“; Node „Schlüssel sind getrennt …“ |
| Abbruch während des Schreibens (Absturz, Prozessende, keine Antwort) | Kern: Zwischendatei und Umbenennen, nie eine halbe Datei. Die Vormerkung entfällt erst nach bestätigtem Schreiben. Ein hängender Aufruf blockiert weder Lesen noch andere Schlüssel. | Node „hängender Aufruf blockiert …“, „schreibe(): ein hängendes Schreiben endet nach der Frist …“; Spec „Neuladen, während ein Schreiben läuft …“ |
| Korrekturdatei nicht lesbar | Fehler statt „nicht vorhanden“, nichts wird überschrieben. | Rust `unlesbare_korrektur_ist_ein_fehler_nicht_die_maschinelle_fassung`; Spec „nicht lesbare Übersetzung: Feld bleibt gesperrt …“ |
| Übersetzungsstart (Vorlesen, Bibliothek, Live) | Vor jedem Start wird geschrieben, sonst kein Start. Die Startkennung entsteht vor dem Aufruf; das Feld bleibt gesperrt, bis der Kern genau diese Kennung als beendet oder abgelehnt meldet. Ein ausdrücklicher Start liefert die vorhandene Korrektur der Seite. | Spec „Start während eines laufenden Schreibens wartet …“, drei „Startkennung: …“; `readaloud-reader.spec.ts` „Live-Übersetzung: eine offene Korrektur der Seite wird vor der Bestellung gesichert“; Rust `an_unknown_start_id_is_never_idle_and_cancel_seals_it`, `a_start_id_runs_once_and_keeps_its_result`, `start_ids_are_bounded_and_checked`, `ausdruecklicher_start_liefert_die_korrektur_der_seite`. Die Bibliothek (`bookJobs.ts`) hat keinen eigenen Test |
| Übernahme der Fassung v2 (Bestand aus main) | v2-Dateien werden nie geändert oder gelöscht, eine vorhandene Fassung v3 wird nie ersetzt; selbst übernommen wird nur bei eindeutiger Zuordnung, sonst nur angeboten (siehe unten). | Rust `mehrdeutige_fruehere_fassung_wird_nur_angeboten`, `seitenstand_fuer_die_zuordnung`, `uebernahme_ersetzt_keine_korrektur_und_weicht_v3`, `unlesbare_fruehere_fassung_ist_ein_fehler_und_bleibt`; Spec „ohne Beleg in der Seite wird die Fassung v2 nur angeboten …“ |
| Rückkehr zu einer älteren App-Fassung | **Nicht geschlossen:** main liest nur v2 und zeigt Korrekturen aus v3 nicht. Die Dateien bleiben und erscheinen nach dem erneuten Update wieder. | Kein Test |
| Geräteabgleich (Bestand, eigenes Issue) | Nicht in A: Der Abgleich überträgt den Seitenstand ohne die Übersetzungsdateien, wie in main. Eigenes Issue vor der nächsten Desktop-Auslieferung mit Seitenabgleich. | Kein Test |
| Zwei Instanzen (Bestand) | Nicht in A: Die App läuft nur einmal (single-instance; der Kopflos-Modus hat keine Oberfläche). Schreiben dennoch zwei Prozesse dieselbe Datei, gilt wie in main der letzte Stand. | Kein Test |

## Was main heute schützt

| Schutz auf main (Datei:Zeile) | in A (Datei:Zeile) | Test auf A grün |
| --- | --- | --- |
| Lesefehler der Seite: nichts anzeigen, sichtbar melden (lva#1250, TS:1428-1432) | TS:2206-2210 (unverändert) | Spec „ein Lesefehler zeigt die Seite nicht leer und speichert nichts, bis sie wieder geladen ist (lva#1250)“ |
| `savePageState` schreibt nie für eine nicht geladene Seite (TS:1607-1610) | TS:2385-2388 (unverändert) | Spec „Wechsel zu einer Seite mit Lesefehler: kein Text der vorigen Seite, nichts für sie gespeichert (lva#1250)“ |
| `ladestand`/`giltNoch`: Ergebnisse nur für denselben Ladevorgang (TS:547-560) | TS:612-623; dazu „bereit“ nur mit gleicher Ladenummer (Automat:107-113) | Spec „A→B→A: die verspätete Antwort für B erreicht das Feld von A nicht (lva#1256)“ |
| Gesperrtes Feld, solange die Seite nicht geladen ist (`seiteGesperrt`, TS:521) | TS:584; Bearbeiten zusätzlich nur bei `feldBereit` (TS:4571-4574, 6854) | Spec „nach dem Sprachwechsel nimmt das Feld bis zum Treffer keine Eingaben an (lva#1249)“ |
| Korrektur nur, wenn das Feld zu Original und Sprache gehört (`translationFor`, TS:4147) | TS:1018-1032 (`korrigiere` nur bei `feldBereit`, Schlüssel aus dem Feld) und Ablage:102 (Schlüssel Seite, Original, Sprache) | Spec „tippen und binnen 600 ms Sprache wechseln und zurück: die Bearbeitung bleibt (lva#1249)“; Node „Schlüssel sind getrennt“ |
| Unveränderte maschinelle Übersetzung wird nicht abgelegt (TS:4148) | TS:1029 | Spec „eine unveränderte maschinelle Übersetzung wird nicht noch einmal abgelegt“ |
| Zurückändern innerhalb der Ruhezeit schreibt keinen Zwischenstand | TS:1029 (`ablage.offen`) | Spec „ändern und binnen 600 ms zurückändern: der Zwischenstand kommt nie zurück (lva#1249)“ |
| Teilergebnis wird nie als Übersetzung abgelegt (TS:4151) | Automat:194-200 (`teilstand` ist nicht bearbeitbar, `korrigiere` nimmt nichts an) | Spec „neu übersetzen mit Start und Abschnitt vor dem Ende legt nichts ab (lva#1249)“ |
| Korrektur nur auf dem geladenen Stand (TS:4157) | TS:1018-1021 (`feldBereitJetzt`) | Spec „Sprachwechsel mit Lesefehler: Abspielen und Speichern gesperrt, keine Kernaufrufe (lva#1256)“ |
| Ruhezeit 600 ms und Nachschreiben bei Seitenwechsel (TS:4161-4173) | Ablage:181-243 (Kette je Schlüssel, übersteht den Seitenwechsel), AblageApp: Sofortschreiben bei `pagehide`, `beforeunload`, `visibilitychange` | Spec „Seitenwechsel innerhalb der Ruhezeit: die Korrektur wird für die alte Seite gespeichert (lva#1256)“ |
| Geladene Übersetzung ist nicht wegrückgängig machbar (`syncPresent`, TS:1255) | TS:978-994 (`gibFeldFrei`) | Spec „eine aus dem Speicher geladene Übersetzung lässt sich nicht wegundo-n“ |
| Vorhandene, nicht lesbare Übersetzungsdatei bleibt stehen (lva#1252, mod.rs:2727, Rust-Test `uebersetzung_ohne_gueltigen_text_wird_nicht_ersetzt`) | mod.rs:2785 (`translation_ablegen` unverändert, Test mod.rs:9677) | Rust-Test, in der Cloud nur als herausgelöste Fassung ohne Tauri übersetzt und grün; `cargo test` am PC nötig |

## Was A zusätzlich schützt

| Fall | in A | Test |
| --- | --- | --- |
| Älteres Schreiben antwortet später | Ablage:181-243 | Node „zwei schnelle Änderungen, erste Antwort kommt zuletzt“; Spec „neuerer Text während eines hängenden Schreibens“ |
| Start mit offener oder nicht speicherbarer Korrektur | Ablage:287 (`schreibe`), TS `translateText` | Spec „Start mit nicht speicherbarer Korrektur wird verweigert …“, „Start während eines laufenden Schreibens wartet …“ |
| Verweigerter Start, während Status oder Lesung noch laufen: die Lesung gilt weiter, das Feld bleibt nicht gesperrt | Automat `startAngefragt`/`startEnde` sperren nur über `start`, ohne neue Generation | `feld-zustand.test.mjs` „verweigerter Start entwertet keine laufende Lesung …“; Spec „verweigerter Start, während die Lesung/Statusabfrage läuft …“, „Lesung endet, während der Start auf ein hängendes Ablegen wartet …“ |
| Start ist unbestätigt: die Antwort fehlt, der Kern kennt die Kennung noch nicht, oder die Statusabfrage fällt aus | `src/lib/reader/offeneStarts.ts`, TS `translateText` und Wache, `translator.rs` `StartBuch`: kein „bereit“ ohne Auskunft zu genau dieser Kennung; bei dauerhaftem Ausfall bleibt die Sperre mit Hinweis | Spec „Startkennung: …“ (drei Fälle), „Antwort des Übersetzungsaufrufs geht verloren …“, „geworfenes Error aus dem Übersetzungsaufruf …“ |
| Seite wird gelöscht | AblageApp:107-120, `KorrekturVerwaist.tsx` | Spec „Seite löschen mit offener Korrektur …“, Node „Löschen: …“ |
| Nicht lesbare Korrektur gilt nicht als „nicht vorhanden“ | mod.rs:2845 (`uebersetzung_nachschlagen`) | Rust-Test `unlesbare_korrektur_ist_ein_fehler_nicht_die_maschinelle_fassung`; Spec „nicht lesbare Übersetzung: Feld bleibt gesperrt …“ |

## Bestand aus main: Übernahme der Fassung v2

main legte Übersetzungen und Korrekturen ohne Seite unter dem Schlüssel
`v2-geschuetzte-marken` ab. A liest unter `v3-nur-maschinell` und je Seite.

- Wann: beim Lesen (`leseUebersetzung`), also im Vorlesen und in der Bibliothek,
  jeweils erst beim Zugriff.
- Selbst übernommen wird nur, wenn v3 nichts liefert, die Seite die Sprache in
  `translatedLangs` führt und die Zuordnung eindeutig ist:
  - beide Zeiten sind bekannt (Kennung `page_<ms>`, Änderungszeit der
    v2-Datei) und die Seite ist nicht nach der v2-Datei angelegt,
  - genau eine Seite hat dieses Original (auch ohne Seitenmarken) und diese
    Sprache; Seiten von Büchern im Papierkorb zählen mit, ein nicht lesbarer
    Stand zählt als Anwärter,
  - `state.json` dieser Seite wurde seit der v2-Datei nicht neu geschrieben.
- Sonst wird nur angeboten („Frühere Korrektur gefunden“).
- v2-Dateien werden nie gelöscht oder geändert. Eine vorhandene Fassung v3 wird
  nie ersetzt. Unlesbare Dateien sind Fehler. Scheitert das Ablegen (etwa
  Datenträger voll), wird der Text gezeigt und beim nächsten Lesen erneut
  übernommen.

**Folge, vor dem Merge zu entscheiden:** main trägt nach jeder Übersetzung
`translatedLangs` in `state.json` ein, und die Oberfläche sichert den Stand auch
beim Öffnen einer Seite neu. Bei Daten aus main ist `state.json` damit praktisch
immer jünger als die v2-Datei: Die selbsttätige Übernahme greift dort so gut wie
nie, es wird nur angeboten. Bis zur Übernahme fehlt die Sprache in den Fassungen
und im Export der Bibliothek (main zeigte sie). Verloren geht nichts. Ein
anderer Beleg, dass das Original unverändert ist, steht in den Daten aus main
nicht zur Verfügung.

Code: mod.rs `fruehere_uebernehmen`, `seiten_stand`, `zuordnung_eindeutig`,
Befehl `tts_adopt_earlier_translation`, `commands/pages.rs` `seiten_ordner`,
AblageApp `kenntSprache` und `leseUebersetzung`.

Tests: Rust `fruehere_fassung_wird_einmal_als_korrektur_der_seite_uebernommen`,
`mehrdeutige_fruehere_fassung_wird_nur_angeboten`,
`seitenstand_fuer_die_zuordnung`,
`uebernahme_ersetzt_keine_korrektur_und_weicht_v3`,
`spaeter_angelegte_seite_uebernimmt_nichts`,
`aeltere_schreibweise_wird_unter_dem_original_abgelegt`,
`unlesbare_fruehere_fassung_ist_ein_fehler_und_bleibt`,
`scheiterndes_ablegen_liefert_den_text_und_wird_wiederholt` (in der Cloud als
herausgelöste Fassung grün; `cargo test` am PC nötig). Spec „Bestand aus main …“,
„ohne Beleg in der Seite …“, „Fassung v2 nicht lesbar …“;
`library-fassungen.spec.ts` „Bestand aus main: Fassungen und Export …“. Die
Specs stellen die Antwort des Kerns nach; die Regeln der Zuordnung belegen nur
die Rust-Tests.

Live-Vorlesen in der Zielsprache sichert offene Korrekturen vorher und sucht
auch ohne Seitenmarken. v2 übernimmt Live nicht: Wurde die Seite seit dem Umstieg
noch nie gelesen, übersetzt Live neu (ohne abzulegen).

## Bleibt bei PR B

Schließen der App und Update: A schreibt bei `pagehide`/`beforeunload` sofort und
merkt jede Eingabe vor. Das Warten auf den Abschluss vor dem Beenden gibt erst B.
