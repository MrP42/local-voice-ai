# Live-Übersetzungskern (Ü1, #1158)

Reine Zustandslogik für Mikrofon, Systemton, Medien und Text. Noch keine
Tauri-Befehle, Quellenadapter, Modellaufrufe oder Ereignisverdrahtung.
Grundlage: `docs/plans/2026-12-05_live-uebersetzung-ueberall.md`, §2.1 und §4.

## Vertrag für spätere Adapter

1. Je Quelle einen `Kern` mit neuer eindeutiger Stromkennung, Quellsprache, Zielsprachen und
   `CacheProfil` anlegen. Das Profil muss die tatsächliche Modell-/Routenrevision,
   den Kontext und die Promptversion enthalten. Ein Konfigurationswechsel nutzt
   `konfigurieren` am bestehenden Kern und führt dessen Epoche fort; ein Sprung
   innerhalb derselben Konfiguration nutzt `wechseln`. Ein neuer Kern erhält
   immer eine neue Stromkennung, damit Instanzidentitäten niemals kollidieren.
2. `eingang(Erkennung)` erhält absolute Millisekunden und die aktuelle Epoche
   (anfangs 0). Kennungen steigen je Quellsegment. Wiederholte Teilerkennungen
   derselben Kennung enthalten die ganze aktuelle Fassung, keine Textdeltas.
   Ein endgültiges Segment darf nicht nachträglich geändert werden. Vor dem
   nächsten Segment muss das vorherige endgültig gemeldet werden.
3. Satzende, Komma (außer Dezimalkomma) und spätestens zwölf Wörter bilden
   Einheiten. Abkürzungen und Dezimalpunkte nutzen dieselbe Grenzprüfung wie
   `media_translation::sentences`. Ein endgültiges Segment schließt auch seinen
   Rest. Bei Teilerkennungen schließt `pause(epoche, quellzeit_ms)` den Rest ab
   350 ms nach dem Ende der letzten Erkennung. Es bleibt bis zum endgültigen
   Eingang vorläufig. Wiederholte Eingänge und Pausenticks sind idempotent.
4. `auftraege(position_ms)` liefert Arbeit bis 30 Sekunden Vorlauf, höchstens
   vier offene Aufträge. Der Adapter führt sie über `Uebersetzer` aus und gibt
   Auftrag und Ergebnis an `annehmen` zurück. Asynchrone Ausführung ist außerhalb
   des Kerns möglich. Fehler sind inhaltsfreie Varianten von `Fehler`.
5. `ereignisse()` liefert fertige Nutzlasten für `lva.untertitel/1`, je Zielsprache
   in Quellreihenfolge. Auch nach einer leeren Auftragliste aufrufen: Cachetreffer
   brauchen keinen Übersetzer. Ein Fehler überspringt die betroffene Einheit.
   Eine bei Fehler bereits sichtbare Vorgängerfassung wird explizit geleert.
   Ein verworfener oder bereits angenommener Auftrag liefert bei `annehmen` false.
6. Konsumenten ersetzen nach `(strom, epoche, nr, ziel.sprache)`. Die endgültige
   Fassung benutzt dieselbe Nummer wie die vorläufige. Wenn eine ASR-Korrektur
   Grenzen zurücknimmt, leert ein Ereignis mit denselben Schlüsseln und leeren
   Texten die überzählige Zeile; es ist kein neuer Untertitel. Export behandelt
   diese Ereignisse als Löschung. Leere Texte werden nicht übersetzt oder gecacht.
   Ändern sich nur Zeiten, bleiben laufende Jobs und fertige Übersetzungen gültig;
   die bestehende Zeile wird mit den neuen Zeiten ersetzt.
7. `wechseln()` verwirft offene Eingänge, Ergebnisse und noch nicht abgeholte
   Ereignisse. Konsumenten verwerfen ihre bisherigen Zeilen beim Epochenwechsel.
   Der Besitzer serialisiert Eingang, Wechsel, Ergebnisannahme und Ausgabe unter
   derselben Sperre, wie `reader_live`; dessen Generationenzähler wird mitbenutzt.

Ohne Wortzeiten werden Teilzeiten proportional zur Zeichenzahl angenähert.
Überlappende Quellsegmente werden an das Ende des vorherigen endgültigen Segments
geklemmt. Die Zeitachse ist je Zielsprache und Epoche in Nummernreihenfolge monoton;
Korrekturen aktualisieren eine vorhandene Zeile, statt eine weitere anzuhängen.
Die Millisekunden sind keine Behauptung von Wortgenauigkeit.

Der auf 4 MiB begrenzte Arbeitsspeicher-Cache verwendet unverändert
`media_translation::cache::{Schluessel, Cache, SpeicherAblage}` mit SHA-256-Digest,
Konfigurationsfeldern und Quelltext. Nur erfolgreiche endgültige Ergebnisse
werden aufgenommen. Vorläufige Ergebnisse und überholte Aufträge verändern ihn
nicht. Cachefehler sind ein Miss; Ausgabe bleibt möglich.

Es gibt keine Logaufrufe. Inhaltstragende öffentliche Typen haben kein abgeleitetes
`Debug`; das manuelle `Debug` von `Auftrag` zeigt nur numerische Kennungen.

## Prüfungen

Mit `CARGO_TARGET_DIR=D:/tmp/codex/target-i4` in `src-tauri` nacheinander:

```text
cargo test --offline --locked --lib live_uebersetzung
cargo test --offline --locked --lib media_translation
cargo test --offline --locked --lib reader_live
```

Die Tests decken Ersetzung, revidierte Grenzen, veraltete Jobs/Epochen, mehrere
Zielsprachen, vertauschte Fertigstellung, monotone Zeiten, Pausenschwelle,
Wortlimit, Vorlauf, Auftragslimit, Cache und die beiden JSON-Fixtures ab.
