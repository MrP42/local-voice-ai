"""Synthetische Ausspracheproben für das Local-Voice-AI-Lexikon (lva#943)."""

import argparse
import hashlib
import json
import os
import re
import stat
import struct
import subprocess
import sys
import tempfile
import unicodedata
from dataclasses import dataclass, field
from importlib.metadata import version
from pathlib import Path, PurePath

from ttsbench import corpus, normalize

ROOT = Path(__file__).resolve().parents[3]
TEXTE = Path(__file__).resolve().parent / "corpus" / "aussprache-v1.jsonl"
SEED = 4242424242424242
NORM_VERSION = f"aussprache-v3+{normalize.NORM_VERSION}"
MAX_WAV_BYTES = 256 * 1024 * 1024


def normalisiere(text: str) -> str:
    # Die Expansion zu „und so weiter“ übernimmt die Benchmark-Normalisierung.
    text = re.sub(r"\bu\.\s*s\.\s*w\.", "usw.", text, flags=re.I)
    # Mindestens drei Buchstaben, auch über Bindestriche hinweg (K.I.-V.O.).
    # „z. B.“ und „d. h.“ bleiben damit beim Benchmark.
    text = re.sub(
        r"\b(?:[a-z]\.\s*(?:[-‐‑–—]\s*)?){2,}[a-z]\b",
        lambda m: m[0].replace(".", " "),
        text,
        flags=re.I,
    )
    text = re.sub(r"\bAbs\.\s*(?=\d)", "Absatz ", text, flags=re.I)
    text = normalize.normalize(text)
    text = re.sub(r"\bparagraph\b", "paragraf", text)
    text = re.sub(r"\bki vo\b", "kivo", text)
    text = re.sub(r"\bbund (?:id|i de)\b", "bundid", text)
    return re.sub(r"\b(euro) (?:und )?(\d{1,2}) cent\b", r"\1 \2", text)


def laden(pfad: Path) -> tuple[list[dict], str]:
    pfad = lokal(pfad)
    if pfad.parent != TEXTE.parent or not pfad.match("aussprache-*.jsonl"):
        raise ValueError("Nur synthetische corpus/aussprache-*.jsonl sind zulässig.")
    daten = pfad.read_bytes()
    proben = []
    for nr, zeile in enumerate(daten.decode("utf-8").splitlines(), 1):
        if zeile.strip():
            try:
                proben.append(json.loads(zeile))
            except json.JSONDecodeError as exc:
                raise ValueError(f"{pfad}:{nr}: ungültiges JSON ({exc})") from exc
    return validieren(proben), hashlib.sha256(daten).hexdigest()


def validieren(proben: list[dict]) -> list[dict]:
    if not 1 <= len(proben) <= 4096:
        raise ValueError("Erwartet werden 1 bis 4096 Proben.")
    gesehen = set()
    for nr, probe in enumerate(proben, 1):
        if (
            not isinstance(probe, dict)
            or set(probe) != {"wort", "text", "aussprache"}
            or not all(
                isinstance(v, str) and v and v == v.strip() and v.isprintable()
                for v in probe.values()
            )
        ):
            raise ValueError(f"Ungültige Probe in Zeile {nr}.")
        wort, text, laut = (
            unicodedata.normalize("NFC", probe[k])
            for k in ("wort", "text", "aussprache")
        )
        if (
            wort in gesehen
            or len(text) > 8000
            or text.startswith(("-", "@"))
            or not text.endswith(f" {wort}.")
            or text.count(wort) != 1
            or len(laut) > 160
            or not any(c.isalpha() for c in laut)
            or not all(c.isalnum() or c in " -’'.," for c in laut)
        ):
            raise ValueError(
                f"Ungültiges Prüfwort oder ungültige Lesart in Zeile {nr}."
            )
        # Das Prüfwort ist bereits im Satz enthalten. Keine Kontaktdaten ausgeben.
        if corpus.contact_errors(text) or corpus.contact_errors(laut):
            raise ValueError(f"Mögliche Kontaktdaten in Zeile {nr}.")
        gesehen.add(wort)
        probe.update(wort=wort, text=text, aussprache=laut)
    return proben


def vergleichen(probe: dict, ist: str) -> dict:
    wort, text, laut = probe["wort"], probe["text"], probe["aussprache"]
    anfang = text.removesuffix(wort + ".")
    soll = anfang + laut + "."
    erkannt, kontext = normalisiere(ist), normalisiere(anfang)
    ok = erkannt in (normalisiere(soll), normalisiere(text))
    regel = None
    hinweis = ""
    if not ok:
        # Konservative Teilmenge von LexikonEintrag in managers/tts/lexikon/mod.rs.
        if not (
            len(wort) <= 80
            and any(c.isalpha() for c in wort)
            and re.fullmatch(r"\w+(?:[-’']\w+)*", wort)
        ):
            hinweis = "Kein Einzelwort im Lexikon. Lesart im Text prüfen."
        elif not erkannt.startswith(kontext + " ") or any(
            f" {normalisiere(ziel)} " in f" {erkannt.removeprefix(kontext)} "
            for ziel in (wort, laut)
        ):
            hinweis = "Abweichung nicht eindeutig zuordenbar. Hörprobe prüfen."
        else:
            regel = {"wort": wort, "aussprache": laut, "gross_klein": True}
            hinweis = f"{wort} → {laut}"
    return {
        **probe,
        "soll": soll,
        "ist": ist,
        "ok": ok,
        "regel": regel,
        "hinweis": hinweis,
    }


def berichte(zeilen: list[dict], lauf: dict) -> dict[str, str]:
    fehler = [z for z in zeilen if not z["ok"]]
    regeln = [z["regel"] for z in fehler if z["regel"]]
    md = [
        f"# Aussprache mit Phonon und {lauf['stimme']}",
        "",
        f"{len(fehler)} von {len(zeilen)} Proben weichen ab. {len(regeln)} Regelvorschläge.",
        "Auch Whisper kann sich irren. Vor jeder Übernahme die WAV anhören.",
        "",
        "## Fehlerliste",
        "",
    ]
    for z in fehler:
        md.extend(
            [
                f"### {z['wort']}",
                "",
                f"- Eingabe [{z['text']}]({z['wav']})",
                f"- Soll „{z['soll']}“",
                f"- Erkannt „{z['ist'] or '∅'}“",
                f"- {z['hinweis']}",
                "",
            ]
        )
    if not fehler:
        md.append("Keine Abweichungen.")

    def als_json(daten: dict) -> str:
        return json.dumps(daten, indent=2, ensure_ascii=False) + "\n"

    return {
        "bericht.json": als_json(
            {"lauf": lauf, "fehler": len(fehler), "proben": zeilen}
        ),
        "bericht.md": "\n".join(md) + "\n",
        "vorschlaege.json": als_json({"fassung": 1, "eintraege": regeln}),
    }


def mountname(pfad: str) -> str:
    if sys.platform == "darwin":
        # macOS stellt u. a. /Volumes auch unter dem Datenvolume bereit.
        pfad = unicodedata.normalize("NFD", pfad).casefold()
        if pfad.startswith("/system/volumes/data/"):
            return pfad.removeprefix("/system/volumes/data")
    return pfad


@dataclass
class Mounts:
    gesperrt: set[str] = field(default_factory=set)
    wurzel_id: int | None = None
    kinder: dict[tuple[int, str], int] = field(default_factory=dict)
    ausgabe_gesperrt: set[int] = field(default_factory=set)

    def pruefe_ausgabe(self, ziel: PurePath) -> None:
        sichtbar = self.wurzel_id
        if sichtbar is None:  # Nur Linux liefert Mount-IDs.
            return
        # Nur Kinder des gerade sichtbaren Mounts sind erreichbar. Am selben
        # Einhängepunkt können mehrere Mounts übereinanderliegen.
        for pfad in (*reversed(ziel.parents), ziel):
            name = mountname(pfad.as_posix())
            while (sichtbar, name) in self.kinder:
                sichtbar = self.kinder[sichtbar, name]
        if sichtbar in self.ausgabe_gesperrt:
            raise ValueError("Kein eindeutiges Dateisystem für die Ausgabe.")


def mounttabelle() -> Mounts:
    """Mount-Tabelle lesen, ohne die eingehängten Pfade selbst abzufragen."""
    mounts = Mounts()
    if sys.platform == "win32":
        return mounts  # GetDriveTypeW übernimmt die Prüfung.

    fehler = "Dateisystem nicht eindeutig lokal."
    wurzel = False
    if sys.platform == "linux":
        daten = Path("/proc/self/mountinfo").read_bytes()
        mount_ids: set[int] = set()
        mount_je_geraet: dict[bytes, int] = {}
        lokaltypen = {
            "ext2",
            "ext3",
            "ext4",
            "xfs",
            "btrfs",
            "f2fs",
            "zfs",
            "tmpfs",
            "ramfs",
            "vfat",
            "exfat",
            "ntfs3",
            "squashfs",
            "iso9660",
        }
    elif sys.platform == "darwin":
        daten = subprocess.check_output(["/sbin/mount"], timeout=10)
        lokaltypen = {"apfs", "hfs", "msdos", "exfat", "ntfs", "cd9660", "udf"}
    else:
        raise ValueError(fehler)

    for zeile in daten.splitlines():
        if sys.platform == "linux":
            links, _, rechts = zeile.partition(b" - ")
            felder, details = links.split(b" "), rechts.split(b" ")
            if len(felder) < 6 or len(details) < 3:
                raise ValueError(fehler)
            # mountinfo kodiert u. a. Leerzeichen und Backslashes oktal.
            pfad = os.fsdecode(
                re.sub(rb"\\([0-7]{3})", lambda m: bytes([int(m[1], 8)]), felder[4])
            )
            mount_id, eltern_id = int(felder[0]), int(felder[1])
            if mount_id in mount_ids or (eltern_id, pfad) in mounts.kinder:
                raise ValueError(fehler)
            mount_ids.add(mount_id)
            mounts.kinder[eltern_id, pfad] = mount_id
            erlaubt = os.fsdecode(details[0]) in lokaltypen
            # Feld 4 ist die eingehängte Wurzel im Dateisystem. Bei einem
            # Teilbaum kann ein Bind-Mount die übergeordnete .git verdecken.
            if erlaubt:
                if felder[3] != b"/":
                    mounts.ausgabe_gesperrt.add(mount_id)
                elif felder[2] in mount_je_geraet:
                    # Dieselbe Gerätekennung an mehreren Einhängepunkten.
                    mounts.ausgabe_gesperrt.update(
                        (mount_je_geraet[felder[2]], mount_id)
                    )
                else:
                    mount_je_geraet[felder[2]] = mount_id
        else:
            eintrag = re.fullmatch(r".+? on (/.*) \(([^()]+)\)", os.fsdecode(zeile))
            if not eintrag or " on /" in eintrag[1]:
                raise ValueError(fehler)
            pfad = eintrag[1]
            optionen = eintrag[2].split(", ")
            erlaubt = optionen[0] in lokaltypen and "local" in optionen
        if not pfad.startswith("/"):
            raise ValueError(fehler)
        if pfad == "/":
            wurzel = True
        if not erlaubt:
            mounts.gesperrt.add(mountname(pfad))
    if not wurzel or "/" in mounts.gesperrt:
        raise ValueError(fehler)
    if sys.platform == "linux":
        # Der Eltern-Mount der Wurzel kann außerhalb der Prozesssicht liegen.
        wurzeln = [
            (eltern_id, pfad)
            for (eltern_id, pfad), mount_id in mounts.kinder.items()
            if eltern_id not in mount_ids or eltern_id == mount_id
        ]
        if len(wurzeln) != 1 or wurzeln[0][1] != "/":
            raise ValueError(fehler)
        mounts.wurzel_id = mounts.kinder.pop(wurzeln[0])
    return mounts


def lokal(
    name: str | Path,
    basis: Path | None = None,
    links: int = 0,
    *,
    ausgabe: bool = False,
) -> Path:
    """Erst jedes Linkziel prüfen. resolve() könnte bereits die Freigabe öffnen."""
    roh = os.fspath(name)
    if links > 40:
        raise ValueError("Zu viele Verknüpfungen im Pfad.")
    # readlink gibt absolute Windows-Ziele (auch Junctions) mit Gerätepräfix aus.
    if links and re.match(r"^\\\\\?\\[A-Za-z]:\\", roh):
        roh = roh[4:]
    if roh.replace("\\", "/").startswith("//") or "://" in roh:
        raise ValueError("Nur lokale Pfade zulässig.")
    pfad = Path(roh)
    if pfad.anchor and not pfad.is_absolute():
        raise ValueError("Eindeutigen lokalen Pfad angeben.")
    pfad = (basis or Path.cwd()) / pfad
    if os.name == "nt":
        import ctypes

        # Nur Wechselmedien, lokale Festplatten, CD-ROM und RAM-Disk.
        if not re.fullmatch(r"[A-Za-z]:", pfad.drive) or (
            ctypes.windll.kernel32.GetDriveTypeW(pfad.anchor) not in (2, 3, 5, 6)
        ):
            raise ValueError("Nur lokale Laufwerke zulässig.")

    mounts = mounttabelle()
    aktuell = Path(pfad.anchor)
    for teil in pfad.parts[1:]:
        if teil == "..":
            aktuell = aktuell.parent
            continue
        if os.name == "nt" and ":" in teil:
            raise ValueError("Ungültiger lokaler Pfad.")
        kandidat = aktuell / teil
        if mounts.gesperrt and mountname(kandidat.as_posix()) in mounts.gesperrt:
            raise ValueError("Nur eindeutige lokale Dateisysteme zulässig.")
        try:
            info = kandidat.lstat()
        except FileNotFoundError:
            aktuell = kandidat  # Ausgabeordner darf noch fehlen.
            continue
        if stat.S_ISLNK(info.st_mode) or (
            getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
        ):
            aktuell = lokal(os.readlink(kandidat), aktuell, links + 1)
        else:
            aktuell = kandidat
    if ausgabe:
        mounts.pruefe_ausgabe(aktuell)
    return aktuell


def ausgabeordner(pfad: Path) -> Path:
    pfad = lokal(pfad, ausgabe=True)
    if pfad.is_relative_to(ROOT) or any(
        lokal(p / ".git").exists() for p in (pfad, *pfad.parents)
    ):
        raise ValueError("Bitte einen Ausgabeordner außerhalb des Repos wählen.")
    pfad.mkdir(parents=True, exist_ok=True)
    return Path(tempfile.mkdtemp(prefix="lva-aussprache-", dir=pfad))


def datei(pfad: Path) -> Path:
    pfad = lokal(pfad)
    if not pfad.is_file() or not pfad.stat().st_size:
        raise FileNotFoundError(f"Lokale Datei fehlt oder ist leer: {pfad}")
    return pfad


def sha256(pfad: Path) -> str:
    with datei(pfad).open("rb") as quelle:
        return hashlib.file_digest(quelle, "sha256").hexdigest()


def konfiguration_sha256(ordner: Path, optional: tuple[str, ...]) -> dict[str, str]:
    summen = {name: sha256(ordner / name) for name in ("config.json", "tokenizer.json")}
    for name in optional:
        pfad = lokal(ordner / name)
        if pfad.is_file():
            summen[name] = sha256(pfad)
    return summen


def stimmdatei(modell: Path, name: str) -> Path:
    if not re.fullmatch(r"[\w-]+", name):
        raise ValueError("Stimmname ohne Pfad und Dateiendung erwartet.")
    stimme = modell / "voices" / f"{name}.safetensors"
    datei(stimme)
    return stimme  # ptts braucht die Endung auch bei einem Link auf einen Blob.


def whisper_laden(ordner: Path):
    # Ohne tokenizer.json kann faster-whisper selbst einen Hub-Tokenizer anfordern.
    datei(ordner / "model.bin")
    summen = konfiguration_sha256(
        ordner, ("vocabulary.json", "vocabulary.txt", "preprocessor_config.json")
    )
    if not ("vocabulary.json" in summen or "vocabulary.txt" in summen):
        raise FileNotFoundError("Whisper benötigt vocabulary.json oder vocabulary.txt.")
    from faster_whisper import WhisperModel

    whisper = WhisperModel(
        str(ordner), device="cpu", compute_type="int8", local_files_only=True
    )
    if "de" not in whisper.supported_languages:
        raise ValueError("Whisper benötigt ein mehrsprachiges Modell mit Deutsch.")
    return whisper, summen


def abhoeren(whisper, wav: Path) -> str:
    # Wie ttsbench.asr.FasterWhisperEngine, aber mit explizitem lokalem Snapshot.
    segmente, info = whisper.transcribe(
        str(wav),
        language="de",
        beam_size=5,
        temperature=0.0,
        condition_on_previous_text=False,
        vad_filter=False,
    )
    if info.language != "de":
        raise ValueError(f"Whisper meldet Sprache {info.language!r} statt 'de'.")
    return " ".join(s.text.strip() for s in segmente).strip()


def pruefe_wav(wav: Path) -> None:
    """Phonon-WAV vor Whisper prüfen, ohne die Audiodaten in den Speicher zu laden."""
    with datei(wav).open("rb") as quelle:
        groesse = quelle.seek(0, os.SEEK_END)
        if groesse > MAX_WAV_BYTES:
            raise ValueError("ptts-WAV überschreitet das Größenlimit von 256 MiB.")
        quelle.seek(0)

        def lies(muster: str) -> tuple:
            n = struct.calcsize(muster)
            daten = quelle.read(n)
            if len(daten) != n:
                raise ValueError("Abgeschnittener WAV-Header.")
            return struct.unpack(muster, daten)

        # Wie in providers/wav.rs stehen 0 und UINT32_MAX für Streaming.
        unbekannt = (0, 0xFFFFFFFF)
        riff, laenge, wave = lies("<4sI4s")
        if riff != b"RIFF" or wave != b"WAVE":
            raise ValueError("ptts lieferte kein RIFF/WAVE.")
        if laenge not in unbekannt and laenge + 8 != groesse:
            raise ValueError("WAV-Dateigröße stimmt nicht mit dem RIFF-Header überein.")

        frame = rate = 0
        audio = False
        while quelle.tell() < groesse:
            kennung, n = lies("<4sI")
            start = quelle.tell()
            if kennung == b"data" and n in unbekannt:
                n = groesse - start
            ende = start + n + n % 2
            if ende > groesse:
                raise ValueError("Abgeschnittener WAV-Chunk.")
            if kennung == b"fmt ":
                if frame or n < 16:
                    raise ValueError("Ungültiger WAV-Formatblock.")
                code, kanaele, rate, byte_rate, frame, bits = lies("<HHIIHH")
                if code == 0xFFFE and n >= 40:  # WAVE_FORMAT_EXTENSIBLE
                    quelle.seek(start + 24)
                    (code,) = lies("<H")
                if (
                    (code, bits) not in ((1, 8), (1, 16), (1, 24), (1, 32), (3, 32))
                    or not kanaele
                    or not rate
                    or frame != kanaele * (bits // 8)
                    or byte_rate != rate * frame
                ):
                    raise ValueError("Ungültiges WAV-Audioformat.")
            elif kennung == b"data":
                if audio or not frame or n % frame or n // frame * 1000 < rate:
                    raise ValueError("Ungültige oder zu kurze WAV-Nutzdaten.")
                audio = True
            quelle.seek(ende)
        if not audio:
            raise ValueError("WAV ohne Nutzdaten.")


def synthese(befehl: list[str], text: str, wav: Path) -> None:
    subprocess.run(
        [*befehl, text, "-o", str(wav)],
        check=True,
        timeout=120,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
    )
    pruefe_wav(wav)


def messen(
    proben: list[dict], ziel: Path, lauf: dict, befehl: list[str], whisper
) -> None:
    zeilen = []
    for nr, probe in enumerate(proben, 1):
        wav = ziel / f"{nr:04}.wav"
        synthese(befehl, probe["text"], wav)
        zeilen.append({**vergleichen(probe, abhoeren(whisper, wav)), "wav": wav.name})
    for name, inhalt in berichte(zeilen, lauf).items():
        (ziel / name).write_text(inhalt, encoding="utf-8", newline="\n")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--stimme", default="Anton", help="Name in voices/ (Standard Anton)"
    )
    parser.add_argument(
        "--texte", type=lokal, default=TEXTE, help="corpus/aussprache-*.jsonl"
    )
    parser.add_argument(
        "--ausgabe", type=lokal, required=True, help="Ordner außerhalb des Repos"
    )
    parser.add_argument(
        "--ptts", type=lokal, required=True, help="Lokale ptts-Programmdatei"
    )
    parser.add_argument(
        "--modell", type=lokal, required=True, help="Phonon-40m-de mit q8"
    )
    parser.add_argument(
        "--whisper", type=lokal, required=True, help="Lokaler faster-whisper-Ordner"
    )
    try:
        args = parser.parse_args()
        os.environ.update(
            HF_HUB_OFFLINE="1",
            HF_HUB_DISABLE_IMPLICIT_TOKEN="1",
            HF_HUB_DISABLE_TELEMETRY="1",
        )
        proben, korpus_sha256 = laden(args.texte)
        datei(args.ptts)
        datei(args.modell / "model.q8.gguf")
        phonon_config = konfiguration_sha256(
            args.modell,
            ("generation_config.json", "tokenizer_config.json", "tokenizer.model"),
        )
        for name in ("model.safetensors", "default-voice.safetensors"):
            lokal(args.modell / name)
        stimme = stimmdatei(args.modell, args.stimme)
        ziel = ausgabeordner(args.ausgabe)
        print(f"Prüflauf in {ziel}", flush=True)
        whisper, whisper_config = whisper_laden(args.whisper)
        lauf = {
            "stimme": args.stimme,
            "ptts": subprocess.check_output(
                [str(args.ptts), "--version"], timeout=30, text=True
            ).strip(),
            "modell": args.modell.name,
            "quant": "q8",
            "seed": SEED,
            "faster-whisper": version("faster-whisper"),
            "whisper": args.whisper.name,
            "skript_sha256": sha256(Path(__file__)),
            "korpus_sha256": korpus_sha256,
            "modell_sha256": sha256(args.modell / "model.q8.gguf"),
            "phonon_config_sha256": phonon_config,
            "stimme_sha256": sha256(stimme),
            "whisper_sha256": sha256(args.whisper / "model.bin"),
            "whisper_config_sha256": whisper_config,
            "normalisierung": NORM_VERSION,
        }
        befehl = [
            str(args.ptts),
            "--model",
            str(args.modell),
            "--lang",
            "de",
            "--quant",
            "q8",
            "--voice",
            str(stimme),
            "--threads",
            "2",
            "--seed",
            str(SEED),
        ]
        messen(proben, ziel, lauf, befehl, whisper)
        print(ziel / "bericht.md")
    except (
        OSError,
        ValueError,
        RuntimeError,
        ImportError,
        subprocess.SubprocessError,
    ) as exc:
        parser.exit(2, f"Prüflauf abgebrochen: {exc}\n")


if __name__ == "__main__":
    main()
