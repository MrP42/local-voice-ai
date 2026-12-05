# Live-Übersetzung überall – Zielbild (Epic, 05.12.2026)

Auftrag Patrick (05.12.2026, 05:06 und 05:07 MEZ):

> Die Live-Übersetzung, die es in der iOS-App in der Bibliothek schon gibt, soll auf PC und Mac
> verfügbar sein – nicht nur in der Bibliothek, sondern auch in Gesprächen, in Medien und über die
> CLI bzw. Schnittstelle für andere Apps. Zum Beispiel im WAI Presenter Untertitel in einer anderen
> Sprache einblenden: live gestreamt und möglichst synchron mit dem gesprochenen Wort für einen
> Live-Vortrag, aber auch, um Vorträge, synthetische Stimmen oder Sprechertext zu übersetzen und
> mit Untertiteln zu versehen. Im Presenter soll man einfach eine Sprache (Ton) und/oder Untertitel
> in einer beliebigen verfügbaren Sprache auswählen können.

## 1. Ist-Stand (geprüft am 05.12.2026, main b67add0)

| Ort | Stand | Beleg |
|---|---|---|
| iPhone, Bibliothek | fertig: satzweise Live-Übersetzung mit Apple `Translation`, Stimme der Zielsprache, Wechsel am Satzende | lva#358, `VoiceCore/LiveTranslation.swift` |
| Desktop (PC + Mac), Bibliothek | **Text** fertig: Live mitlesen in 24 Sprachen (`reader_live_translate`, A1 #950, A2a #948). **Stimme** in der Zielsprache fehlt (A3 Sprechwarteschlange, A2b) | lva#782 |
| Desktop, Medien | Rust-Kern und Verdrahtung gemergt (`media_translation/`, V1a #639, V1b #649); **Player mit Untertiteln (V2) und Synchronsprache (V3) fehlen** | lva#620, Nacharbeiten lva#650 |
| Gespräche (Desktop und iPhone) | **fehlt**. Dolmetscher-Epic geplant, D1 nie gebaut | lva#742 |
| Schnittstelle für andere Apps | Sprachdienst (ADR-0021) kann Hören, Sprechen, Abgleich – **kein Übersetzen** | `src-tauri/src/sprachdienst/`, wai-sdk `crates/wai-voice-dienst` |
| CLI / MCP | nur Sandbox-Befehl `--translate-meeting`; kein allgemeiner Übersetzungsbefehl, kein MCP-Werkzeug | `cli.rs`, `mcp/tools.rs` |
| WAI Presenter | Vertonung des Sprechertexts (lokaler Worker), Publikumsansicht; **keine Untertitel, keine Sprachwahl** | wai-presenter `module/rust/src/vertonen.rs`, `module/frontend/src/audience/` |

Einziger Übersetzungsweg am Desktop ist `translator.rs` (Entscheidung Codex in lva#742). Am iPhone Apple `Translation`.
**Achtung (Codex 05.12., HOCH):** `translator.rs::translate_on` nutzt den aktiven Anbieter einschließlich Cloud.
Die lokale Routenauswahl steckt heute nur in `reader_live`, und der Lokalitätsstatus des Sprachdienstes kennt
keine Übersetzungsengine. Ü1 übernimmt deshalb die lokale Routensperre als Teil des Kerns (der Trait
`Uebersetzer` trägt die Lokalitätsanforderung), und Ü3 prüft sie je Operation.
Mac nutzt dieselbe Tauri-App wie der PC: Desktop-Parität heißt PC **und** Mac.

## 2. Zielbild

Ein **Live-Übersetzungskern** in Local Voice, den alle Orte nutzen, und ein **Untertitelstrom**,
den andere Apps über den Sprachdienst abonnieren.

```text
Quellen                         Kern (Local Voice, Rust)                     Ausgaben
Mikrofon / Systemton  ─STT─┐                                           ┌─ Untertitel (App, Overlay)
Medium (Datei, URL)   ─STT─┼─► Sätze ─► Planer/Vorlauf ─► translator.rs ┼─ Stimme der Zielsprache (Phonon/System)
Text (Buch, Sprechertext) ─┘   (Epoche, Cache, Zeitachse)              ├─ WebVTT/SRT, Tonspur (Export)
                                                                       └─ Sprachdienst / CLI / MCP ─► Presenter u. a.
```

### 2.1 Ein Ereignis für alle: `lva.untertitel/1`

Je Satz (bzw. Satzteil) ein Ereignis, gleich in App, Sprachdienst, CLI-Ausgabe (JSON-Zeilen) und Export:

```json
{ "strom": "…", "epoche": 3, "nr": 41,
  "von_ms": 81200, "bis_ms": 84900,
  "quelle": { "sprache": "de", "text": "…" },
  "ziel":   { "sprache": "en", "text": "…" },
  "stand": "vorlaeufig | endgueltig" }
```

- `nr` ist die stabile Satzkennung je Strom und Epoche: Ein späteres Ereignis mit gleicher `nr` ersetzt das frühere.
- `vorlaeufig`: Quelltext noch im Fluss (Teilerkennung); die Übersetzung darf sich ändern.
- `endgueltig`: Satz abgeschlossen, Übersetzung fest; Export und Cache nehmen nur diese.
- Mehrere Zielsprachen gleichzeitig = mehrere `ziel`-Ströme derselben Quelle (Dolmetscher, Publikum).

### 2.2 Latenz für Live-Vorträge

- Quellzeile (Originaluntertitel) sofort aus der Teilerkennung (≤ 0,5 s).
- Übersetzung am Satz- oder Teilsatzende (Komma, Pause ≥ 350 ms, spätestens nach 12 Wörtern):
  Ziel ≤ 1,5 s nach Satzende mit dem lokalen Modell. Messgröße im Prüfstand, nicht nur geschätzt.
- Anzeige: zwei Zeilen, ältere schiebt hoch; vorläufige Zeile gedämpft, endgültige ersetzt sie ohne Springen.

### 2.3 Orte

| Ort | Untertitel | Ton in Zielsprache | Paket |
|---|---|---|---|
| Bibliothek Desktop | vorhanden | A3 + A2b | lva#782 (bestehend) |
| Medien Desktop | V2 | V3 | lva#620 (bestehend) |
| Gespräche Desktop (Aufnahme, Sprachgespräch, Dolmetscher) | Ü5 | Dolmetscher D4 | neu + lva#742 |
| Gespräche iPhone | Ü8 (Apple `Translation`) | später | neu, in Etappe 1 von lva#1135 eingehängt |
| Andere Apps | Sprachdienst Ü3 | Sprachdienst `sprechen` | neu |
| Skripte / Agenten | CLI + MCP Ü4 | CLI `--ton` | neu |
| WAI Presenter | P1/P2 | P1/P2 | neu (wai-presenter) |

### 2.4 Presenter

Im Steuerpult zwei unabhängige Auswahlen: **Ton** (Original oder jede Sprache mit lokaler Stimme)
und **Untertitel** (aus, Original oder jede Sprache, die das lokale Modell kann). Drei Betriebsarten:

1. **Live-Vortrag:** Mikrofon → Local Voice `untertitel_strom` → Untertitelzeile in der
   Publikumsansicht. Ton in Zielsprache nur auf Wunsch
   (Kopfhörer/Zweitausgang), sonst nur Untertitel.
2. **Vorbereiteter Vortrag:** Sprechertext je Folie vorab übersetzen (Cache im Projekt,
   `privat/uebersetzung/<sprache>.json`, Schlüssel = Hash des Sprechertexts), Vertonung in der
   Zielsprache, Untertitel synchron aus den Satzzeiten der Vertonung.
3. **Export:** WebVTT/SRT je Sprache und übersetzte Tonspur zum Vortragsvideo.

Gestaltung: Komm.ONE-Designsprache, Hell/Dunkel mit Umschalter, Untertitel gut lesbar
(min. 32 px bei 1080p, Kontrast ≥ 7:1, Schatten statt Kasten optional).

## 3. Schnittstelle (Sprachdienst, Vertragserweiterung im WAI SDK)

- Neues Recht **`uebersetzen`**, wie `abgleich` nur gezielt vergeben (ältere Clients scheitern an
  unbekannten Rechten in `willkommen`).
- `start {op: {art: "uebersetzen", text, quelle?, ziel}}` → `teil`-Ereignisse je Satz, dann `ergebnis`.
- `start {op: {art: "untertitel_strom", ziele: ["en","fr"], quelle?: "de"}}` + Audio hinein wie
  `erkennen_strom` → Steuernachrichten `untertitel {…lva.untertitel/1…}`. Verlangt `hoeren` **und** `uebersetzen`.
- **Stimmenabfrage** `stimmen {sprache?}` → Liste mit Kennung, Sprache, Lokalität und Engine der tatsächlich
  auf diesem Gerät verfügbaren Stimmen (heute filtert `sprachdienst/app.rs` über die Fish-Stimmenliste).
- Ton in Zielsprache über `sprechen` mit **verbindlicher Stimme**: Eine unbekannte oder nicht lokale Stimme
  ergibt `fehler {code: "stimme_fehlt"}` statt des heutigen stillen Rückfalls auf die eingestellte Stimme
  (neues Verhalten nur mit Feld `stimme_verbindlich: true`, alte Clients unverändert).
- `souveraenitaet` gilt auch hier und wird **je Operation** geprüft (Erkennen, Übersetzen, Sprechen getrennt):
  `nur_lokal` ohne lokales Übersetzungsmodell → `nicht_lokal`, kein Ausweichen; die lokale Modellwahl und die
  Versandprüfung erzwingt der Kern zentral, nicht der Aufrufer.
- Keine Inhalte im Log (Regel des Vertrags).

## 4. Pakete und Reihenfolge

| Nr. | Repo | Inhalt | Umsetzer |
|---|---|---|---|
| Ü1 | lva | Live-Übersetzungskern `live_uebersetzung/`: Teil-/Endsätze aus Live-Quellen, Epoche, Vorlauf, Cache, Ereignis `lva.untertitel/1`; ersetzt den geplanten Dolmetscher-Kern D1 (lva#742), nutzt `media_translation`-Satzbausteine und `reader_live` statt sie zu doppeln | Codex |
| Ü2 | lva | Live-Untertitel aus Mikrofon/Systemton am Desktop: STT-Strom → Ü1, Befehle + Ereignisse, Latenz-Prüfstand | Codex |
| Ü3 | wai-sdk + lva | Sprachdienst-Vertrag `uebersetzen` / `untertitel_strom`, Stimmenabfrage und verbindliche Stimme, Lokalitätsprüfung je Operation, Client im Crate, Vendoring, Server in lva, Freigabe-Schalter in den Einstellungen | Codex (Schalter-UI Claude) |
| Ü4 | lva | CLI `translate` (Text, Datei, Untertitel aus Audio/Video als VTT/SRT/JSON-Zeilen) + MCP-Werkzeug `uebersetzen` | Codex |
| Ü5 | lva | Gespräche Desktop: Untertitel-Leiste in laufender Aufnahme / Sprachgespräch, Sprachwahl; abgestimmt mit lva#1151/#1152 | Claude-Worker nach HTML-Vorschau |
| Ü8 | lva | iPhone-Gespräche: Live-Untertitel mit Apple `Translation` auf dem Stand-Strom von lva#1139 | Codex (Kern) + Claude (UI) |
| P1 | wai-presenter | Sprachdienst-Client, Untertitelquelle live + vorbereitet, Übersetzungs-Cache, Vertonung in Zielsprache | Codex |
| P2 | wai-presenter | Steuerpult „Ton“/„Untertitel“, Untertitelzeile in der Publikumsansicht (Teilnehmerseite: Folge-Issue) | Claude-Worker nach HTML-Vorschau |
| P3 | wai-presenter | Export WebVTT/SRT + übersetzte Tonspur | Codex |

Bestehende Pakete, die das Epic mitzieht: lva#782 A3/A2b (Bibliothek Ton), lva#620 V2/V3 (Medien).

Reihenfolge: Ü1 → (Ü2 ∥ Ü3 ∥ #782 A3 ∥ #620 V2) → Ü4, Ü5, P1 → P2 → P3, Ü8.
Auslieferung als Hotfix, wo keine Migration und keine neue Abhängigkeit nötig ist (Regel 26.11.).

## 5. Entscheide (Codex, 05.12.2026: alle JA mit Auflagen)

- E1 Presenter übersetzt **nur** über Local Voice (Sprachdienst) – kein zweiter Weg über `wai-ki`/Ollama im Presenter. **JA** – lokale Modellwahl und Versandprüfung zentral erzwingen.
- E2 Teilsatz-Übersetzung (vorläufig) für Live-Vorträge an, für Medien/Bibliothek aus. **JA** – stabile Satzkennung für Ersetzungen; nur endgültige Ergebnisse gehen in Cache, Export und Stimme.
- E3 Ü1 ersetzt D1 von lva#742; der Dolmetscher baut D2 ff. auf Ü1/Ü2. **JA** – Zeitgüte, Synchronisationssperren, Quellkoordinaten, Abbruch- und Epochenschutz bleiben erhalten.
- E4 Teilnehmerseite mit eigener Sprachwahl je Gerät **JA, vollständig als Folge-Issue**; P2 nur Publikumsansicht.
- E5 Zielsprachen für Ton: nur Sprachen mit lokaler Stimme (Phonon en/fr/de/es/pt, dazu Systemstimmen); andere Sprachen nur Untertitel, sichtbar gekennzeichnet. **JA** – tatsächlich verfügbare lokale Stimmen je Gerät und Zielsprache abfragen (Stimmenabfrage, §3); sonst sichtbar „nur Untertitel“, keine Ersatzstimme.

## 6. Abnahme (Epic)

- Am PC und Mac: Bibliothek, Medium, laufendes Gespräch zeigen Live-Untertitel in wählbarer Sprache; Ton in Zielsprache, wo eine lokale Stimme existiert.
- `local-voice translate` übersetzt Text und erzeugt VTT/SRT aus einer Audiodatei; MCP-Werkzeug liefert dasselbe.
- Presenter: Live-Vortrag zeigt Untertitel in gewählter Sprache ≤ 1,5 s nach Satzende (Prüfstand); vorbereiteter Vortrag läuft mit Ton und/oder Untertitel in Zielsprache; Export VTT/SRT.
- Alles lokal ohne Cloud-Rückfall; keine Inhalte im Log.
