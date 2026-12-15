# Aussprache mit Phonon und Anton prüfen

Der [Prüfstand](../../scripts/bench/tts/aussprache.py) liest 14 [synthetische Sätze](../../scripts/bench/tts/corpus/aussprache-v1.jsonl) vor und lässt lokales Whisper jede Probe auf Deutsch zurücklesen. Damit lassen sich Kandidaten für das Aussprache-Lexikon aus lva#943 finden. Ein Unterschied kann auch bei der Erkennung entstehen. Vor jeder Übernahme die verlinkte WAV anhören.

## Voraussetzungen

- Python 3.11 mit dem bereits im [TTS-Benchmark](../../scripts/bench/tts/requirements.txt) verwendeten `faster-whisper` (hier 1.1.1). Für die Vergleichstests genügen Python und pytest.
- Lokales `ptts` (hier 0.4.2) und das deutsche Phonon-Modell mit `config.json`, `tokenizer.json`, `model.q8.gguf` und `voices/Anton.safetensors`. Die [Lizenz des deutschen Modells](licenses.md) erlaubt nur nichtkommerzielle Nutzung.
- Ein vorhandener mehrsprachiger **faster-whisper**-Modellordner mit `model.bin`, `config.json`, `tokenizer.json` und `vocabulary.json` oder `vocabulary.txt`. Eine einzelne GGUF-Datei der Desktop-App reicht dafür nicht.
- Ein lokaler Ausgabeordner außerhalb jedes Git-Arbeitsbaums. Der Prüfstand legt pro Lauf einen eigenen Unterordner `lva-aussprache-…` an. Es gibt keine Downloads und keine Mikrofoneingabe.

Die Pfadprüfung gilt auch für Modell- und Stimmdateien. Sie folgt lokalen Snapshot-Links schrittweise und weist UNC-Pfade sowie unter Windows verbundene Netzlaufwerke vor dem Dateizugriff zurück. Unter Linux liest sie `/proc/self/mountinfo`, unter macOS die Ausgabe von `/sbin/mount`. Bei einem Netzdateisystem, einem unbekannten Dateisystemtyp im Pfad oder einer unlesbaren Mount-Tabelle bricht der Lauf ab. Unter macOS muss das Dateisystem zusätzlich als `local` gekennzeichnet sein. Modellordner, Links und Einhängepunkte während des Laufs unverändert lassen.

Für die Ausgabe schließt der Prüfstand unter Linux auch eingehängte Teilverzeichnisse und mehrfach eingehängte Dateisystemwurzeln aus. Ein Bind-Mount könnte sonst einen Repo-Unterordner außerhalb des Arbeitsbaums zugänglich machen und dabei das übergeordnete `.git` verbergen. Maßgeblich ist das Dateisystem des aufgelösten Ausgabeordners. Liegt `/` auf dem Btrfs-Subvolume `/@`, kann ein separat und eindeutig eingehängtes `tmpfs` unter `/tmp` weiterhin als Ausgabeziel dienen.

## Aufruf aus der Repo-Wurzel

PowerShell-Beispiel mit lokalem Snapshot von Whisper large-v3. Die Pfade an die bereits vorhandenen Dateien anpassen.

```powershell
$whisper = "$HOME/.cache/huggingface/hub/models--Systran--faster-whisper-large-v3/snapshots/edaa852ec7e145841d8ffdb056a99866b5f0a478"
python -B scripts/bench/tts/aussprache.py `
  --ptts D:/lv-build/phonon/bin/ptts-0.4.2-x86_64-pc-windows-msvc/ptts.exe `
  --modell D:/lv-build/phonon/models/phonon-40m-de `
  --whisper $whisper `
  --stimme Anton `
  --texte scripts/bench/tts/corpus/aussprache-v1.jsonl `
  --ausgabe "$env:TEMP/lva-bench"
```

`--stimme` und `--texte` haben die gezeigten Standardwerte. Fehlt die Stimmdatei, bricht der Lauf ab. Für einen Vergleich dieselben Modellstände, Programmversionen und Texte verwenden. Wie beim [Phonon-Adapter](../../apps/local-voice/src-tauri/src/managers/tts/providers/phonon.rs) bekommt `ptts` einen Satz je Aufruf. Der Prüfstand setzt zwei CPU-Threads und den Seed 4242424242424242. Er prüft Phonon direkt. Die Textaufbereitung und gespeicherte Regeln der App sind dabei ausgeschaltet.

Vor der Übergabe an Whisper prüft das Skript die WAV-Struktur, die angegebenen Längen und das Limit von 256 MiB. Es verlangt vollständige Audioframes für mindestens eine Millisekunde. Bei Streaming-Headern mit unbekannter Länge (`0` oder `0xFFFFFFFF`) zählt die tatsächlich vorhandene Datenmenge. Fehlen dort ganze Frames am Ende, lässt sich das ohne Soll-Länge nicht erkennen.

Whisper läuft wie im [Benchmark](../../scripts/bench/tts/ttsbench/asr.py) mit CPU/int8, Beam-Größe 5 und Temperatur 0. Es erhält nur die WAV. Der Solltext fließt erst beim Vergleich ein. Unterstützt das Modell kein Deutsch oder meldet Whisper bei einer Probe eine andere Sprache als `de`, bricht der Prüfstand ohne Ergebnisbericht und Regelvorschläge ab.

## Ergebnis lesen

Ein abgeschlossener Lauf endet mit Exit-Code 0, auch bei Abweichungen. Bei einem Eingabe- oder Laufzeitfehler endet das Skript mit Code 2. Der ausgegebene Ordner kann dann schon einzelne WAVs enthalten.

| Datei | Inhalt |
|---|---|
| `0001.wav` usw. | Synthetische Proben in Korpusreihenfolge |
| `bericht.md` | Fehlerliste mit Hörlinks, Soll, erkanntem Text und Vorschlägen |
| `bericht.json` | Laufdaten mit Prüfsummen, Fehleranzahl und alle Proben einschließlich Treffer |
| `vorschlaege.json` | Nur passende Kandidaten im [Lexikonformat](../../apps/local-voice/src-tauri/src/managers/tts/lexikon/mod.rs) der Fassung 1 |

Im Abschnitt `lauf` stehen die SHA-256-Prüfsummen für `model.q8.gguf` (`modell_sha256`), die gewählte Stimmdatei (`stimme_sha256`), Whisper `model.bin` (`whisper_sha256`) und die tatsächlich eingelesenen Korpusbytes einschließlich Zeilenenden (`korpus_sha256`).

Auch bei gleichen Gewichten können sich zwei Läufe unterscheiden. Für den Vergleich enthält `lauf` weitere Angaben.

- `phonon_config_sha256` und `whisper_config_sha256` enthalten pro Dateiname die Prüfsumme von `config.json` und `tokenizer.json`. Hinzu kommen bei Phonon vorhandene `generation_config.json`, `tokenizer_config.json` und `tokenizer.model`, bei Whisper das Vokabular und eine vorhandene `preprocessor_config.json`.
- `skript_sha256` kennzeichnet den genauen Stand von `aussprache.py`. `normalisierung` nennt die Versionen der eigenen Regeln und der Benchmark-Basis, derzeit `aussprache-v3+norm-v1`.

Das Skript schreibt nie ins App-Lexikon. Wurde nur das Kürzel falsch erkannt, kann ein Vorschlag so aussehen.

```json
{"fassung":1,"eintraege":[{"wort":"DSGVO","aussprache":"De Es Ge Vau O","gross_klein":true}]}
```

Die [Normalisierung](../../scripts/bench/tts/corpus/normalization.md) berücksichtigt unter anderem deutsche Zahlwörter, Datumsangaben und buchstabierte Kürzel. Der Prüfstand ergänzt Schreibweisen wie „Abs. 2“ und „fünfzig Cent“. „BundID“, „Bund-ID“, „Bund ID“ und „Bund I De“ gelten als gleichwertig. Für „KI-VO“ gilt „K.I.-V.O.“ als Treffer, „K.I.-W.O.“ als Abweichung. Sowohl die normalisierte Schreibweise als auch die vorgegebene Lesart gelten als Treffer. Dadurch kann Whisper eine falsche Aussprache verdecken.

## Korpus ergänzen

Nur synthetische Sätze ohne Personenbezug unter `scripts/bench/tts/corpus/aussprache-*.jsonl` verwenden. Je Zeile ein JSON-Objekt in UTF-8. Das einmalige Prüfwort steht nach einem Leerzeichen am Satzende vor dem Schlusspunkt. Die Lesarten sind redaktionelle Vorgaben für diesen Test.

Vor der Synthese prüft der [Korpusfilter](../../scripts/bench/tts/ttsbench/corpus.py) die Sätze und Lesarten auf telefonnummernartige Ziffernfolgen und E-Mail-Adressen außerhalb der Beispieldomains `example.org`, `example.com`, `example.net` und `example.de`. Diese Muster erkennen nur einen Teil möglicher Personendaten. Jeden neuen Satz auch selbst prüfen.

```json
{"text":"Es gilt die DSGVO.","wort":"DSGVO","aussprache":"De Es Ge Vau O"}
```

Der Sollsatz entsteht durch Ersetzen des Prüfworts mit der Lesart. Bei abweichendem Satzanfang, fehlendem Zielwort oder zusätzlichen Wörtern um ein korrekt erkanntes Ziel bleibt es beim Prüfhinweis. Ganze Ausdrücke wie „Komm.ONE“, „§ 34 Abs. 2“, „1.250,50 €“ und „12.12.2026“ sind keine gültigen Lexikonschlüssel. Sie erscheinen bei Abweichungen nur mit ihrer Soll-Lesart im Bericht.

## Tests ohne Audio und Modellzugriff

```powershell
python -B -m pytest scripts/bench/tts/test_aussprache.py -q -p no:cacheprovider
```

## Lokale Vorprüfung vom 12.12.2026

Unter Windows meldete sich `ptts` mit Version 0.4.2. Phonon q8, Anton und alle 14 Korpussätze waren lesbar. Faster-Whisper 1.1.1 lud den oben genannten Snapshot von large-v3 offline und bestätigte Deutsch als unterstützte Sprache.

| Eingabe | SHA-256 |
|---|---|
| Phonon q8 | `f8680286808bccc1a158a4ba5a2a143b17542f84023f4b7ef9f26bd0e1d08cb4` |
| Anton | `b645c79148a02f6cd2ef7a6b3658373166e19a9a1c49fb81408be5d79667e6cb` |
| Whisper large-v3 | `69f74147e3334731bc3a76048724833325d2ec74642fb52620eda87352e3d4f1` |
| aussprache-v1.jsonl | `64227edaa54bfcdcc7610718ecf69696109a98ef8d46379cd7f821bf984c3685` |

Für den Audiolauf fehlte die Schreibfreigabe für einen Ausgabeordner außerhalb des Arbeitsbaums. Im Arbeitsbaum sind WAVs ausgeschlossen. Es wurden keine Hörproben erzeugt. Eine gemessene Fehlerliste und Regelvorschläge liegen daher noch nicht vor.
