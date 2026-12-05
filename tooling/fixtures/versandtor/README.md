# Versandtor: Schutzvertrag R2a (#1150, Etappe 0)

Maßgeblich ist das Zielbild Fassung 4 aus Commit
`c3dc6825b462154eed302800e1b917055694f8e6`, Abschnitte 4.1, 5.2, 8.1, 9.1 und 14.
Rust (`projekte/schutzvertrag.rs`) und Swift (`ModelProtection.swift`) lesen dieselbe
`vectors.json`. Die Daten sind vollständig synthetisch und enthalten keine Gesprächsinhalte.

## Vertrag und Einbindung

- Der Quellspeicher liefert Zweck, sämtliche Quellklassen einschließlich Raum und Herkunft
  übernommener Ergebnisse, Nachweisintervalle, Widerruf, Löschung und aktuelle Schreiber-Epoche.
  Fehlende Pflichtfelder sind ein Lesefehler; unbekannte Werte sind keine Freigabe.
- Klassen heißen auf dem Draht `public`, `internal`, `confidential`, `personal`.
  **„intern“ heißt im bestehenden `sync/ablage.rs` tatsächlich `internal`.** Swift nennt den
  Fall `intern`, sein Rohwert ist `internal`; es wird kein zweiter Speicherwert eingeführt.
- `classes` enthält alle Quellen, keine Vorauswahl nach Modellrang. Das Maximum gilt auch
  für das Ergebnis. Unbekannte oder leere Klassen sperren. `personal` und `confidential`
  bleiben für externe Modellwege und Abgleich lokal; auch ein PC-Relay ist extern.
  Die bestehenden Ablage-Ausnahmen werden damit nicht auf neue Sammlungen ausgeweitet.
- `requires_consent` darf nur für Quellen ohne Einwilligungspflicht falsch sein, etwa eigene
  Texte. Ein Modellzustimmungsdialog ersetzt niemals den Aufnahmenachweis. Jeder verwendete
  Abschnitt muss vollständig von Einwilligungsintervallen zum selben Zweck gedeckt sein,
  auch bei lokaler Auswertung. Zeiten sind Millisekunden, Intervalle halboffen `[start,end)`.
  Angrenzende Intervalle zählen zusammen, Lücken und leere Abschnitte sperren.
- Externe Zustimmung bindet Zweck, konfiguriertes Ziel, Konfigurationsfingerabdruck und
  `data_scope`. Letzteres ist eine vom Quellspeicher bestimmte Fassung des Datenumfangs:
  Quellfassungen, Klassen und verwendete Abschnitte müssen darin berücksichtigt werden.
  Ändert sich einer dieser Werte, ist eine alte Zustimmung unbrauchbar.
- `waehlen`/`select` filtern zuerst sämtliche Schutzregeln und vergleichen erst danach
  Modellränge. Die bestehenden Tore lösen ihre ausdrücklich gewählten Ziele weiterhin aus
  der Konfiguration auf; der Vertrag führt keinen automatischen Modellwechsel ein.
- `abgleich`/`syncParticipation`: `public` und `internal` → `sync`, höhere Klassen → `local`,
  unbekannt/leer → `hold`. Die vorhandene Desktop-Ablage benutzt dieselbe Regel.

Desktop: `ProjektTor` liest den Schutzstand über seine interne `KontextQuelle`, prüft ihn beim
Ausstellen, Fortsetzen und Abschließen und vergleicht den Abschlussstand mit dem Schein.
Der konfigurierte externe Anbieter wird beim Abschluss erneut aufgelöst. Raumklasse gilt
auch ohne bisher ausgewählte Kontexttexte. Der alte Rechercheadapter ohne Tor darf nur lokal senden.

iPhone: `ModelAccessState.setProtection` nimmt den aus dem Speicher gelesenen Stand je
Gegenstand entgegen. `ModelPolicy` prüft zusätzlich die erlaubten Klassen. Ausstellen,
einmaliges Einlösen und Ergebnisprüfung prüfen erneut. Externe Ergebnisse werden begrenzt
gepuffert und innerhalb eines Actor-Schritts mit der letzten Prüfung freigegeben. Nach einem
bestätigten Versand gibt es bei Zustandswechsel keinen automatischen Neuversand.
`ModelSession.resultDataClass` bindet die Ergebnis-Klasse; eine neue Klasse verlangt eine neue Sitzung.
Live-Stand bleibt weiterhin lokal gesperrt für externe Wege; dessen Öffnung gehört I5.

**Migrationsregel:** Die produktiven Apple-Aufrufer liefern ihren Quellstand an
`setSourceProtection`: Protokoll und Live lesen die echten Einwilligungsintervalle aus
`ConsentLog`, der Assistent aus den freigegebenen Quellbereichen, Buchgespräche aus dem
vorhandenen Textbestand. Fehlende Altklassifizierung bedeutet `internal`, explizit unbekannte
Klassen bleiben gesperrt. Der Nachweis bindet das tatsächlich konfigurierte Ziel,
eine stabile fachliche Quell-ID und den SHA-256 des aktuellen `sourceScope`.
Altzustimmungen ohne diesen neuen Nachweis werden nicht migriert: vor dem ersten
externen Versand muss die Person erneut bestätigen. Bis dahin bleibt der Versand
mit `consentMissing` gesperrt. „Freigeben“ erstellt einen neuen Nachweis für den
aktuellen Umfang; bloßes Öffnen, Prüfen und Neustarten erstellt keinen Nachweis.
Neue Nachweise stehen in `modelConsent.sourceProof.v2.*`; alte Migrationsmarken
werden ignoriert. Änderungen von Quellen, Klassen oder Intervallen machen den
Nachweis unpassend. Die Swift-Tests prüfen Speicherung, Neustart und erneute Freigabe.
Die gemeinsamen Vektoren prüfen fehlenden Nachweis, geänderten Umfang bei stabiler
Buch-ID, andere Quell-ID sowie die bewusste Freigabe des neuen Umfangs.
Eine Modellzustimmung ersetzt keine Aufnahme-Einwilligung. Quelländerungen
entwerten laufende Ergebnisse zusätzlich synchron über die Generation der Meldestelle.

Assistent-Endpunkt und produktive Buch-/Assistenten-Relays verwenden `ModelSession`;
auch der alte Relay-Drahtvertrag startet seinen vorbereiteten Upload unmittelbar nach
Einlösen der Tor-Berechtigung. Verbindungsprüfungen haben einen eigenen Gegenstand und
geben ausschließlich den festen Testtext frei. Live bleibt lokal.

Der Desktop-Projektdienst liefert Raumklasse, Archivierungsstand und Quellrevision.
Er besitzt bisher keinen gespeicherten externen Gesprächsnachweis; dieser bleibt deshalb
unbekannt und externe Projektwege gesperrt. Es wird keine Zustimmung aus der bloßen
Anbieterkonfiguration erfunden. Bestehende lokale Wege behalten ihre Quellprüfungen.
Zusätzliche höhere Klassen aus dem Schutzstand gehen in Schein und Antwortregister ein.

## Testkatalog Abschnitt 14, Fälle 1–8

| Fall | Schutzentscheidung dieser Etappe | Spätere Integration |
|---|---|---|
| 1 Offline | extern gesperrt, zulässige lokale Verarbeitung möglich | vollständiger, einmaliger Nachabgleich (S1) |
| 2 Widerruf | weiterer externer Versand gesperrt, laufendes Ergebnis verwerfen | Geräteverteilung des Widerrufs (S1/I5) |
| 3 Einwilligungsintervall | Lücken sperren auch lokale Auswertung | Aufnahme-/Stückspeicher liefert Nachweise |
| 4 Konflikt | alte Schreiber-Epoche sperrt | Wahl der Epoche, Duplikatbehandlung (S2) |
| 5 Gerätewechsel | Ergebnisse alter Epoche sperren | Wechsel PC/Mac und Mitrechner (S2) |
| 6 Klasse | `personal` weder externer Modellweg noch Abgleich | neue Sammlungen müssen die Regel aufrufen (S1) |
| 7 Löschen | gelöschte Quelle sperrt auch Ergebnisübernahme | Löschkaskade und Wiederanlauf (S1/S2) |
| 8 Konfiguration | falsches Ziel/Fingerabdruck entwertet Zustimmung | Rückfall auf lokalen Rechner (I5) |

Die Vektoren prüfen die Schutzentscheidungen, nicht den noch ungebauten Geräteabgleich.
Zusätzlich enthalten sie positive Gegenproben, unbekannte Zustände, vertrauliche Relay-Daten,
angrenzende Intervalle, Profil- und Ziel-Sperren. Rust- und Swift-Tests verlangen Fälle 1–8 vollständig.

## Prüfung und Grenzen

```powershell
$env:CARGO_TARGET_DIR = 'D:/tmp/codex/target-i4'
cargo test --offline --locked --lib projekte::schutzvertrag
cargo test --offline --locked --lib projekte::tests_p4c
cargo test --offline --locked --lib sync::ablage
python -m pytest apps/apple/scripts/test_versandtor_contracts.py
# Isolierter Vertragsprüfstand ohne native App-/C++-Buildskripte (Repo-Wurzel):
cargo test --offline --locked --manifest-path tooling/versandtor-pruefung/Cargo.toml
```

Die Cargo-Befehle laufen in `apps/local-voice/src-tauri`. Auf dem Mac:
`swift test --package-path apps/apple/VoiceCore --filter ModelProtectionTests`, danach die
betroffenen Provider-Tests. Unter Windows wird Swift nicht gebaut.

Die Quelltests prüfen eine explizite Positivliste der Tor-Transportdateien für Swift-Netzaufrufe
und Request-Erzeugung sowie Rust-Clients in Modell-/Provider- und Projektpfaden.
Gegenproben schleusen direkte `bytes`, `data`, `upload`, `dataTask`, `URLRequest` und
`reqwest`-/`Client`-Bypässe außerhalb dieser Liste ein.
Sie sind kein Beweis gegen beliebig neu erfundene Netztransporte. Desktop-Modellpfade außerhalb
der Projekträume verwenden teils noch die Übergangsfassade aus #601; deren vollständige Migration
wird hier nicht als erledigt behauptet.

Bereits gesendete Daten sind nicht rückholbar. Ein Widerruf nach der letzten Versandprüfung
kann den begonnenen Transport nicht ungeschehen machen; erneute Prüfung verwirft dessen Ergebnis.
Quellspeicher müssen Änderungen monoton versionieren und laufende Projektläufe wie bisher
widerrufen; ein nur vorübergehend veränderter und ohne Versionsänderung zurückgesetzter Speicher
kann durch zwei Lesungen allein nicht erkannt werden.

Bewusst Teil b: iPhone-Protokoll ohne Inhalte, Aufbewahrungsfristen und Raum-Paket mit Export/Import.
Keine neue UI oder zusätzliche Ausnahmefreigabe wird eingeführt. Der isolierte Prüfstand
verwendet ausschließlich die bereits vorhandenen Bibliotheken `serde` und `serde_json`.
