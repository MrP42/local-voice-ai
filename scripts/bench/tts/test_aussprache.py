"""Prüfstand ohne Audio, App oder Modellgewichte testen."""

import hashlib
import io
import json
import os
import stat
import struct
import subprocess
import sys
import tempfile
from pathlib import Path, PurePosixPath
from types import SimpleNamespace
from unittest.mock import Mock

import pytest

import aussprache as pruefstand


@pytest.mark.parametrize(
    ("schrift", "gelesen"),
    [
        ("Die DSGVO.", "DIE de es ge vau o!"),
        ("D.S.G.V.O.", "D S G V O"),
        ("u. s. w.", "und so weiter"),
        ("Ämter U.S.W.", "Ämter und so weiter"),
        ("KI-VO", "Ka I Vau O"),
        ("§ 34 Abs. 2", "Paragraph vierunddreißig Absatz zwei"),
        ("1.250,50 €", "eintausendzweihundertfünfzig Euro fünfzig Cent"),
        ("12.12.2026", "zwölfter Dezember zweitausendsechsundzwanzig"),
        ("Prüfung", "Pru\u0308fung."),
    ],
)
def test_gleiche_lesart(schrift, gelesen):
    assert pruefstand.normalisiere(schrift) == pruefstand.normalisiere(gelesen)


@pytest.mark.parametrize(
    ("soll", "ist"),
    [
        ("DSGVO", "DSGWO"),
        ("KI-VO", "KI"),
        ("1.250,50 €", "1.250,15 €"),
        ("12.12.2026", "12.11.2026"),
        ("§ 34 Abs. 2", "34 Absatz zwei"),
    ],
)
def test_abweichungen_bleiben_sichtbar(soll, ist):
    assert pruefstand.normalisiere(soll) != pruefstand.normalisiere(ist)


def test_korpus_und_lesarten():
    proben, _ = pruefstand.laden(pruefstand.TEXTE)
    assert {
        "DSGVO",
        "KI-VO",
        "Komm.ONE",
        "§ 34 Abs. 2",
        "1.250,50 €",
        "12.12.2026",
    } <= {p["wort"] for p in proben}
    for p in proben:
        for ist in (p["text"], p["text"].replace(p["wort"], p["aussprache"])):
            ergebnis = pruefstand.vergleichen(p, ist)
            assert ergebnis["ok"]
            assert ergebnis["regel"] is None


def test_bundid_nur_mit_richtigem_buchstaben():
    proben, _ = pruefstand.laden(pruefstand.TEXTE)
    probe = next(p for p in proben if p["wort"] == "BundID")
    anfang = "Der Antrag läuft über die "
    for form in ("Bund-ID", "Bund ID", "BundID", "Bund I De"):
        treffer = pruefstand.vergleichen(probe, anfang + form + ".")
        assert treffer["ok"] and treffer["regel"] is None
        assert pruefstand.normalisiere(form) == "bundid"
    fehler = pruefstand.vergleichen(probe, anfang + "Bund I Te.")
    assert not fehler["ok"] and fehler["regel"]["wort"] == "BundID"


def test_nur_zielwort_fehler_ergibt_vorschlag():
    probe = {
        "text": "Es gilt die DSGVO.",
        "wort": "DSGVO",
        "aussprache": "De Es Ge Vau O",
    }
    fehler = pruefstand.vergleichen(probe, "Es gilt die DSV.")
    assert not fehler["ok"]
    assert fehler["regel"] == {
        "wort": "DSGVO",
        "aussprache": "De Es Ge Vau O",
        "gross_klein": True,
    }
    for ist in ("Es gilt eine DSGVO.", "", "Es gilt die."):
        ergebnis = pruefstand.vergleichen(probe, ist)
        assert not ergebnis["ok"]
        assert ergebnis["regel"] is None


@pytest.mark.parametrize(
    "wort", ["Komm.ONE", "§ 34 Abs. 2", "1.250,50 €", "12.12.2026", "123", "ein Wort"]
)
def test_kein_ungueltiger_lexikonschluessel(wort):
    probe = {"text": f"Hier steht {wort}.", "wort": wort, "aussprache": "Beispiel"}
    ergebnis = pruefstand.vergleichen(probe, "Hier steht etwas.")
    assert not ergebnis["ok"]
    assert ergebnis["regel"] is None
    assert "Lexikon" in ergebnis["hinweis"]


def test_berichte_trennen_treffer_hinweise_und_regeln():
    daten, _ = pruefstand.laden(pruefstand.TEXTE)
    proben = {p["wort"]: p for p in daten}
    zeilen = [
        pruefstand.vergleichen(proben["DSGVO"], "Es gilt die DSV."),
        pruefstand.vergleichen(proben["KI-VO"], proben["KI-VO"]["text"]),
        pruefstand.vergleichen(proben["Komm.ONE"], "Die Kommune nutzt Kommode."),
    ]
    for nr, zeile in enumerate(zeilen, 1):
        zeile["wav"] = f"{nr:03}.wav"
    dateien = pruefstand.berichte(zeilen, {"stimme": "Anton"})
    assert json.loads(dateien["bericht.json"])["fehler"] == 2
    assert json.loads(dateien["vorschlaege.json"]) == {
        "fassung": 1,
        "eintraege": [
            {"wort": "DSGVO", "aussprache": "De Es Ge Vau O", "gross_klein": True}
        ],
    }
    md = dateien["bericht.md"]
    assert "Anton" in md and "Es gilt die DSV." in md and "DSGVO → De Es Ge Vau O" in md
    assert "Kommode" in md and "Komm Wan" in md and "KI-VO" not in md


def test_ausgabe_im_repo_auch_mit_umweg_verboten():
    with pytest.raises(ValueError, match="außerhalb"):
        pruefstand.ausgabeordner(Path(__file__).parent / ".." / "test")


@pytest.mark.parametrize(
    "pfad", ["hf://anbieter/modell", "//server/freigabe", r"\\server\stimme"]
)
def test_keine_netzpfade(pfad):
    with pytest.raises(ValueError):
        pruefstand.lokal(pfad)


@pytest.mark.parametrize("typ", ["nfs4", "cifs", "fuse.sshfs", "unbekannt"])
def test_linux_mountinfo(monkeypatch, typ):
    daten = (
        "1 0 8:1 / / rw - ext4 /dev/sda1 rw\n"
        "2 1 0:2 / /tmp rw - tmpfs tmpfs rw\n"
        f"3 1 0:3 / /mnt/mit\\040Leerzeichen rw shared:3 - {typ} quelle rw\n"
    )
    monkeypatch.setattr(sys, "platform", "linux")
    monkeypatch.setattr(Path, "read_bytes", lambda self: daten.encode())
    assert pruefstand.mounttabelle().gesperrt == {"/mnt/mit Leerzeichen"}


def test_btrfs_systemwurzel_erlaubt_ausgabe_nur_auf_eigenem_tmpfs(monkeypatch):
    daten = (
        b"1 0 0:1 /@ / rw - btrfs /dev/sda1 rw\n"
        b"2 1 0:2 / /tmp rw - tmpfs tmpfs rw\n"
        b"3 2 0:1 /@/repo/docs /tmp/alias rw - btrfs /dev/sda1 rw\n"
    )
    wurzel = Path(pruefstand.ROOT.anchor)
    tmp = wurzel / "tmp"
    link = tmp / "zurueck"

    def lstat(pfad):
        if pfad == link:
            return SimpleNamespace(st_mode=stat.S_IFLNK)
        if pfad in (tmp, tmp / "alias"):
            return SimpleNamespace(st_mode=stat.S_IFDIR)
        raise FileNotFoundError

    monkeypatch.setattr(sys, "platform", "linux")
    monkeypatch.setattr(pruefstand, "mountname", lambda p: p.removeprefix(wurzel.drive))
    monkeypatch.setattr(Path, "read_bytes", lambda self: daten)
    monkeypatch.setattr(Path, "lstat", lstat)
    monkeypatch.setattr(os, "readlink", lambda pfad: "..")
    monkeypatch.setattr(Path, "exists", lambda self: False)
    mkdir = Mock()
    monkeypatch.setattr(Path, "mkdir", mkdir)
    ziel = tmp / "neu"
    monkeypatch.setattr(tempfile, "mkdtemp", Mock(return_value=str(ziel / "lauf")))

    for pfad in (wurzel / "tmp2", tmp / ".." / "neu", tmp / "alias", link / "neu"):
        with pytest.raises(ValueError, match="Dateisystem"):
            pruefstand.ausgabeordner(pfad)
    mkdir.assert_not_called()
    assert pruefstand.lokal(link / "tmp" / "neu", ausgabe=True) == ziel
    assert pruefstand.ausgabeordner(ziel) == ziel / "lauf"
    tempfile.mkdtemp.assert_called_once_with(prefix="lva-aussprache-", dir=ziel)


def test_bind_mount_eines_repo_unterordners_verhindert_ausgabe(monkeypatch):
    daten = (
        b"1 0 8:1 / / rw - ext4 /dev/sda1 rw\n"
        b"2 1 8:1 /repo/docs /mnt/mit\\040Leerzeichen rw - ext4 /dev/sda1 rw\n"
        b"3 1 0:2 / /tmp rw - tmpfs tmpfs rw\n"
    )
    # Auch unter Windows eine Linux-Mount-Tabelle ohne echte Mounts prüfen.
    wurzel = Path(pruefstand.ROOT.anchor)
    ziel = wurzel / "mnt" / "mit Leerzeichen" / "neu"
    monkeypatch.setattr(sys, "platform", "linux")
    monkeypatch.setattr(pruefstand, "ROOT", wurzel / "repo")
    monkeypatch.setattr(pruefstand, "mountname", lambda p: p.removeprefix(ziel.drive))
    monkeypatch.setattr(Path, "read_bytes", lambda self: daten)
    monkeypatch.setattr(Path, "mkdir", Mock(side_effect=AssertionError("mkdir")))
    monkeypatch.setattr(Path, "exists", lambda self: False)
    assert pruefstand.lokal(ziel) == ziel
    with pytest.raises(ValueError, match="Mount|Dateisystem"):
        pruefstand.ausgabeordner(ziel)
    assert pruefstand.mounttabelle().ausgabe_gesperrt == {2}


@pytest.mark.parametrize("eltern_id", [1, 3], ids=["verdeckt", "sichtbar"])
def test_tmpfs_unter_bind_mount(monkeypatch, eltern_id):
    daten = (
        "1 0 8:1 / / rw - ext4 /dev/sda1 rw\n"
        f"2 {eltern_id} 0:2 / /mnt/out/cache rw - tmpfs tmpfs rw\n"
        "3 1 8:1 /repo/docs /mnt/out rw - ext4 /dev/sda1 rw\n"
    )
    monkeypatch.setattr(sys, "platform", "linux")
    monkeypatch.setattr(Path, "read_bytes", lambda self: daten.encode())
    mounts = pruefstand.mounttabelle()
    ziel = PurePosixPath("/mnt/out/cache/neu")
    if eltern_id == 1:
        with pytest.raises(ValueError, match="Dateisystem"):
            mounts.pruefe_ausgabe(ziel)
    else:
        mounts.pruefe_ausgabe(ziel)


def test_gestapelter_bind_mount_verdeckt_kind_des_unteren_mounts(monkeypatch):
    daten = (
        b"4 2 8:1 /repo/docs /mnt/out rw - ext4 /dev/sda1 rw\n"
        b"3 2 0:3 / /mnt/out/cache rw - tmpfs tmpfs rw\n"
        b"2 1 0:2 / /mnt/out rw - tmpfs tmpfs rw\n"
        b"1 1 8:1 / / rw - ext4 /dev/sda1 rw\n"
    )
    monkeypatch.setattr(sys, "platform", "linux")
    monkeypatch.setattr(Path, "read_bytes", lambda self: daten)
    mounts = pruefstand.mounttabelle()
    with pytest.raises(ValueError, match="Dateisystem"):
        mounts.pruefe_ausgabe(PurePosixPath("/mnt/out/cache/neu"))


def test_doppelt_eingehaengtes_dateisystem_als_ausgabe_gesperrt(monkeypatch):
    daten = (
        b"1 0 8:1 / / rw - ext4 /dev/sda1 rw\n"
        b"2 1 8:2 / /tmp/alias rw - ext4 /dev/sda2 rw\n"
        b"3 1 8:2 / /repo/docs rw - ext4 /dev/sda2 rw\n"
    )
    monkeypatch.setattr(sys, "platform", "linux")
    monkeypatch.setattr(Path, "read_bytes", lambda self: daten)
    mounts = pruefstand.mounttabelle()
    assert mounts.gesperrt == set()
    for pfad in ("/tmp/alias", "/repo/docs"):
        with pytest.raises(ValueError, match="Dateisystem"):
            mounts.pruefe_ausgabe(PurePosixPath(pfad))


def test_macos_mounts(monkeypatch):
    daten = (
        "/dev/disk1 on / (apfs, sealed, local, read-only)\n"
        "/dev/disk2 on /Volumes/Lokal (apfs, local)\n"
        "//server/share on /Volumes/Im Netz (smbfs, nodev, nosuid)\n"
        "server:/export on /System/Volumes/Data/Volumes/NFS (nfs)\n"
        "quelle on /Volumes/Unbekannt (unbekannt, local)\n"
        "quelle on /Volumes/Unklar (apfs, read-only)\n"
    )
    monkeypatch.setattr(sys, "platform", "darwin")
    monkeypatch.setattr(subprocess, "check_output", Mock(return_value=daten.encode()))
    assert pruefstand.mounttabelle().gesperrt == {
        "/volumes/im netz",
        "/volumes/nfs",
        "/volumes/unbekannt",
        "/volumes/unklar",
    }


@pytest.mark.parametrize(
    "daten", [b"", b"unvollstaendig", b"1 0 0:1 / / rw - nfs x rw"]
)
def test_keine_lokale_wurzel(monkeypatch, daten):
    monkeypatch.setattr(sys, "platform", "linux")
    monkeypatch.setattr(Path, "read_bytes", lambda self: daten)
    with pytest.raises(ValueError, match="lokal"):
        pruefstand.mounttabelle()


@pytest.fixture
def modellordner():
    with tempfile.TemporaryDirectory(dir=pruefstand.ROOT) as temp:
        ordner = Path(temp)
        (ordner / "voices").mkdir()
        for name in (
            "ptts.exe",
            "model.q8.gguf",
            "voices/Anton.safetensors",
            "model.bin",
            "config.json",
            "tokenizer.json",
            "vocabulary.json",
        ):
            (ordner / name).write_bytes(b"Testinhalt " + name.encode())
        yield ordner


def simuliere_links(monkeypatch, links):
    # Keine echten Netzwerkziele anlegen oder abfragen, auch bei einer Regression.
    original = Path.stat

    def metadaten(pfad, *, follow_symlinks=True):
        assert not pfad.as_posix().startswith("//")
        assert pfad.drive != "Z:"
        if follow_symlinks:
            assert not any(pfad.is_relative_to(link) for link in links)
        if pfad in links:
            if pfad.name == "voices":  # Windows-Junction
                return SimpleNamespace(
                    st_mode=stat.S_IFDIR,
                    st_file_attributes=stat.FILE_ATTRIBUTE_REPARSE_POINT,
                )
            return SimpleNamespace(st_mode=stat.S_IFLNK)
        return original(pfad, follow_symlinks=follow_symlinks)

    monkeypatch.setattr(Path, "stat", metadaten)
    monkeypatch.setattr(os, "readlink", lambda pfad: links[Path(pfad)])
    monkeypatch.setattr(Path, "resolve", lambda *a, **kw: pytest.fail("resolve"))


@pytest.mark.parametrize(
    "name",
    [
        "voices",
        "voices/Anton.safetensors",
        "model.bin",
        "vocabulary.json",
        "preprocessor_config.json",
    ],
)
def test_netzlink_vor_zugriff_abweisen(monkeypatch, modellordner, name):
    links = {
        modellordner / name: "umweg",
        (modellordner / name).parent / "umweg": r"\\server\freigabe\datei",
    }
    with monkeypatch.context() as m:
        simuliere_links(m, links)
        m.setitem(sys.modules, "faster_whisper", None)
        with pytest.raises(ValueError, match="lokal"):
            if name.startswith("voices"):
                pruefstand.stimmdatei(modellordner, "Anton")
            else:
                pruefstand.whisper_laden(modellordner)


def test_lokaler_snapshot_link(monkeypatch, modellordner):
    blob = modellordner / "blobs" / "gewicht"
    blob.parent.mkdir()
    blob.write_bytes(b"lokal")
    link = modellordner / "snapshots" / "stand" / "model.bin"
    link.parent.mkdir(parents=True)
    with monkeypatch.context() as m:
        simuliere_links(m, {link: "../../blobs/gewicht"})
        assert pruefstand.lokal(link) == blob


def test_mount_vor_modellzugriff_und_ausgabe_abweisen(monkeypatch, modellordner):
    mount = modellordner / "freigabe"
    link = modellordner / "modell"
    original = Path.lstat

    def lstat(pfad):
        assert not pfad.is_relative_to(mount)
        return original(pfad)

    with monkeypatch.context() as m:
        simuliere_links(m, {link: "freigabe"})
        m.setattr(Path, "lstat", lstat)
        mounts = pruefstand.Mounts(gesperrt={pruefstand.mountname(mount.as_posix())})
        m.setattr(pruefstand, "mounttabelle", lambda: mounts)
        with pytest.raises(ValueError, match="lokal"):
            pruefstand.datei(link / "model.bin")
        with pytest.raises(ValueError, match="lokal"):
            pruefstand.ausgabeordner(mount / "neu")


@pytest.mark.skipif(os.name != "nt", reason="Windows-Netzlaufwerk")
def test_netzlaufwerk_vor_dateizugriff_abweisen(monkeypatch, modellordner):
    import ctypes

    laufwerkstyp = ctypes.windll.kernel32.GetDriveTypeW
    link = modellordner / "model.bin"
    with monkeypatch.context() as m:
        simuliere_links(m, {link: r"\\?\Z:\modelle\whisper"})
        m.setattr(
            ctypes.windll.kernel32,
            "GetDriveTypeW",
            lambda root: 4 if root == "Z:\\" else laufwerkstyp(root),
        )
        with pytest.raises(ValueError, match="lokal"):
            pruefstand.lokal(r"Z:\modelle\whisper")
        with pytest.raises(ValueError, match="lokal"):
            pruefstand.datei(link)


def test_nur_mehrsprachiges_whisper(monkeypatch, modellordner):
    modell = SimpleNamespace(supported_languages=["en"])
    monkeypatch.setitem(
        sys.modules,
        "faster_whisper",
        SimpleNamespace(WhisperModel=Mock(return_value=modell)),
    )
    with pytest.raises(ValueError, match="mehrsprachig"):
        pruefstand.whisper_laden(modellordner)


def test_englischer_rueckfall_stoppt_ohne_bericht(monkeypatch, modellordner):
    monkeypatch.setattr(pruefstand, "synthese", lambda *args: None)
    whisper = Mock()
    whisper.transcribe.return_value = ([], SimpleNamespace(language="en"))
    proben, _ = pruefstand.laden(pruefstand.TEXTE)
    with pytest.raises(ValueError, match="en"):
        pruefstand.messen(proben[:1], modellordner, {"stimme": "Anton"}, [], whisper)
    assert not list(modellordner.glob("bericht.*"))
    assert not (modellordner / "vorschlaege.json").exists()


def test_nur_korpus_aus_dem_repo():
    with pytest.raises(ValueError, match="synthetische"):
        pruefstand.laden(Path("aussprache-fremd.jsonl"))


@pytest.mark.parametrize(
    "kontakt",
    ["+49 000 0000000", "0000/000-0000", "probe@verwaltung.invalid"],
)
def test_korpus_mit_kontaktdaten_abgelehnt(monkeypatch, modellordner, kontakt):
    monkeypatch.setattr(pruefstand, "TEXTE", modellordner / "aussprache-v1.jsonl")
    zusatz = modellordner / "aussprache-zusatz.jsonl"
    probe = {"wort": "KI", "text": f"Kontakt {kontakt} für KI.", "aussprache": "Ka I"}
    zusatz.write_bytes(json.dumps(probe).encode())
    with pytest.raises(ValueError, match="Kontaktdaten") as exc:
        pruefstand.laden(zusatz)
    assert kontakt not in str(exc.value)


def test_beispieldomain_bleibt_erlaubt():
    probe = {
        "wort": "KI",
        "text": "Kontakt test@example.org für KI.",
        "aussprache": "Ka I",
    }
    assert pruefstand.validieren([probe]) == [probe]


@pytest.mark.parametrize(
    "fehler",
    [
        {"aussprache": "[lachen]"},
        {"aussprache": "123"},
        {"aussprache": "Telefon 0000 0000000"},
        {"aussprache": "a" * 161},
        {"wort": "DSV"},
        {"text": "DSGVO und DSGVO."},
        {"text": "--list-voices DSGVO."},
        {"text": "Die DSGVO.\n"},
        {"audio": "aufnahme.wav"},
        {},
    ],
)
def test_ungueltige_oder_doppelte_proben_stoppen_vor_der_synthese(fehler):
    probe = {"text": "Die DSGVO.", "wort": "DSGVO", "aussprache": "De Es Ge Vau O"}
    daten = [probe, probe] if not fehler else [{**probe, **fehler}]
    with pytest.raises(ValueError):
        pruefstand.validieren(daten)


def test_buchstabieren_mit_abstaenden_und_punkten():
    assert pruefstand.normalisiere("D. S. G. V. O.") == "dsgvo"
    assert pruefstand.normalisiere("d.s.g.v.o.") == "dsgvo"
    assert pruefstand.normalisiere("z. B.") == "zum beispiel"


@pytest.mark.parametrize("kuerzel", ["K.I.-V.O.", "K. I. – V. O.", "k.i.-v.o."])
def test_getrennte_buchstabengruppen(kuerzel):
    probe = {
        "text": "Der Leitfaden erläutert die KI-VO.",
        "wort": "KI-VO",
        "aussprache": "Ka I Vau O",
    }
    anfang = "Der Leitfaden erläutert die "
    treffer = pruefstand.vergleichen(probe, anfang + kuerzel)
    assert treffer["ok"] and treffer["regel"] is None
    fehler = pruefstand.vergleichen(probe, anfang + "K.I.-W.O.")
    assert not fehler["ok"] and fehler["regel"]["wort"] == "KI-VO"


@pytest.mark.parametrize("name", ["../Anton", "Anton.wav", "hf://Anton", ""])
def test_nur_lokale_modellstimmen(name):
    with pytest.raises(ValueError):
        pruefstand.stimmdatei(Path.cwd(), name)


def test_fehlende_stimme_ist_kein_rueckfall_auf_standard():
    with pytest.raises(FileNotFoundError, match="Anton.safetensors"):
        pruefstand.stimmdatei(Path.cwd(), "Anton")


def test_keine_regel_wenn_whisper_nur_text_anhaengt():
    probe = {
        "text": "Es gilt die DSGVO.",
        "wort": "DSGVO",
        "aussprache": "De Es Ge Vau O",
    }
    ergebnis = pruefstand.vergleichen(probe, "Es gilt die DSGVO heute.")
    assert not ergebnis["ok"] and ergebnis["regel"] is None


def test_kein_start_ohne_lokalen_tokenizer():
    with tempfile.TemporaryDirectory(dir=pruefstand.ROOT) as temp:
        ordner = Path(temp)
        for datei in ("model.bin", "config.json", "vocabulary.json"):
            (ordner / datei).write_bytes(b"x")
        with pytest.raises(FileNotFoundError, match="tokenizer.json"):
            pruefstand.whisper_laden(ordner)


def wav_bytes(daten=bytes(96), *, laenge=None, riff=None, formatcode=1):
    fmt = struct.pack("<HHIIHH", formatcode, 1, 24000, 48000, 2, 16)
    inhalt = b"WAVEfmt " + struct.pack("<I", len(fmt)) + fmt
    inhalt += b"data" + struct.pack("<I", len(daten) if laenge is None else laenge)
    inhalt += daten
    return b"RIFF" + struct.pack("<I", len(inhalt) if riff is None else riff) + inhalt


def wav_im_speicher(monkeypatch, daten):
    datei = pruefstand.datei

    def oeffnen(pfad):
        if pfad.suffix == ".wav":
            return SimpleNamespace(open=lambda modus: io.BytesIO(daten))
        return datei(pfad)

    monkeypatch.setattr(pruefstand, "datei", oeffnen)


@pytest.mark.parametrize(
    "daten",
    [
        b"kein WAV",
        wav_bytes()[:-2],  # Noch dekodierbar, aber kürzer als im RIFF-Header.
        wav_bytes(laenge=100),  # RIFF stimmt, data ist abgeschnitten.
        wav_bytes(laenge=100, riff=0xFFFFFFFF),
        wav_bytes(b""),
        wav_bytes(bytes(46)),  # Unter einer Millisekunde.
        wav_bytes(bytes(95), laenge=0xFFFFFFFF, riff=0xFFFFFFFF),
        wav_bytes(formatcode=0),
        wav_bytes().replace(b"fmt ", b"JUNK"),
        wav_bytes().replace(b"data", b"JUNK"),
    ],
    ids=[
        "riff",
        "dateiende",
        "data",
        "stream",
        "leer",
        "kurz",
        "frame",
        "format",
        "ohne-fmt",
        "ohne-data",
    ],
)
def test_defekte_wav_stoppt_vor_whisper(monkeypatch, modellordner, daten):
    monkeypatch.setattr(
        subprocess, "run", Mock(return_value=subprocess.CompletedProcess([], 0))
    )
    wav_im_speicher(monkeypatch, daten)
    whisper = Mock()
    with pytest.raises(ValueError, match="WAV"):
        pruefstand.messen([{"text": "Test."}], modellordner, {}, ["ptts"], whisper)
    whisper.transcribe.assert_not_called()
    assert not list(modellordner.glob("bericht.*"))


def test_wav_groessenlimit(monkeypatch):
    assert pruefstand.MAX_WAV_BYTES == 256 * 1024 * 1024
    daten = wav_bytes()
    wav_im_speicher(monkeypatch, daten)
    monkeypatch.setattr(pruefstand, "MAX_WAV_BYTES", len(daten) - 1)
    with pytest.raises(ValueError, match="WAV"):
        pruefstand.pruefe_wav(Path("probe.wav"))


@pytest.mark.parametrize("platzhalter", [0, 0xFFFFFFFF])
def test_phonon_streaming_header(monkeypatch, platzhalter):
    wav_im_speicher(monkeypatch, wav_bytes(laenge=platzhalter, riff=platzhalter))
    pruefstand.pruefe_wav(Path("probe.wav"))


def test_wav_mit_zusatzblock_und_fuellbyte(monkeypatch):
    daten = wav_bytes(riff=0xFFFFFFFF)
    zusatz = b"JUNK" + struct.pack("<I", 3) + b"abc\0"
    wav_im_speicher(monkeypatch, daten[:12] + zusatz + daten[12:])
    pruefstand.pruefe_wav(Path("probe.wav"))


@pytest.mark.parametrize(
    ("optionen", "name", "vokabular"),
    [
        ([], "Anton", "vocabulary.json"),
        (["--stimme", "Test"], "Test", "vocabulary.txt"),
    ],
)
def test_cli_ohne_audio(monkeypatch, modellordner, optionen, name, vokabular):
    ziel = modellordner
    ptts = str(ziel / "ptts.exe")
    stimme = ziel / "voices" / f"{name}.safetensors"
    stimme.write_bytes(b"Stimme")
    whisper_ordner = ziel / "whisper"
    whisper_ordner.mkdir()
    for dateiname in ("model.bin", "config.json", "tokenizer.json", vokabular):
        (whisper_ordner / dateiname).write_bytes(b"Whisper " + dateiname.encode())
    (whisper_ordner / "preprocessor_config.json").write_bytes(b"Vorverarbeitung")
    (ziel / "tokenizer_config.json").write_bytes(b"Tokenizer")
    korpus = ziel / "aussprache-test.jsonl"
    daten = b"\n".join(pruefstand.TEXTE.read_bytes().splitlines()[:2]) + b"\n"
    korpus.write_bytes(daten)
    monkeypatch.setattr(pruefstand, "TEXTE", ziel / "aussprache-standard.jsonl")
    monkeypatch.setattr(
        sys,
        "argv",
        [
            "aussprache.py",
            *optionen,
            "--texte",
            str(korpus),
            "--ausgabe",
            str(ziel),
            "--ptts",
            ptts,
            "--modell",
            str(ziel),
            "--whisper",
            str(whisper_ordner),
        ],
    )
    offline = (
        "HF_HUB_OFFLINE",
        "HF_HUB_DISABLE_IMPLICIT_TOKEN",
        "HF_HUB_DISABLE_TELEMETRY",
    )
    for key in offline:
        monkeypatch.setenv(key, "0")

    def modell_laden(*args, **kwargs):
        assert all(os.environ[k] == "1" for k in offline)
        korpus.write_bytes(b"ausgetauscht")  # Bericht muss den gelesenen Stand belegen.
        return whisper

    whisper = Mock(supported_languages=["de", "en"])
    whisper.transcribe.side_effect = [
        ([SimpleNamespace(text=t)], SimpleNamespace(language="de"))
        for t in ("Es gilt die DSV.", "Der Leitfaden erläutert die KI-VO.")
    ]
    modell = Mock(side_effect=modell_laden)
    monkeypatch.setitem(
        sys.modules, "faster_whisper", SimpleNamespace(WhisperModel=modell)
    )
    monkeypatch.setattr(pruefstand, "version", lambda paket: "1.1.1")
    monkeypatch.setattr(pruefstand, "ausgabeordner", lambda pfad: pfad)
    # Unter macOS verwendet auch die Mount-Prüfung subprocess.check_output.
    monkeypatch.setattr(pruefstand, "mounttabelle", pruefstand.Mounts)
    # Der simulierte Prozess erzeugt keine WAV im Arbeitsbaum.
    wav_im_speicher(monkeypatch, wav_bytes())
    version = Mock(return_value="ptts 0.4.2\n")
    monkeypatch.setattr(subprocess, "check_output", version)

    def prozess(befehl, **kwargs):
        env = kwargs.get("env", os.environ)
        assert all(env[k] == "1" for k in offline)

    starten = Mock(side_effect=prozess)
    monkeypatch.setattr(subprocess, "run", starten)
    pruefstand.main()
    version.assert_called_once_with([ptts, "--version"], timeout=30, text=True)
    modell.assert_called_once_with(
        str(whisper_ordner), device="cpu", compute_type="int8", local_files_only=True
    )
    assert starten.call_count == whisper.transcribe.call_count == 2
    for i, zeile in enumerate(daten.splitlines()):
        wav = str(ziel / f"{i + 1:04}.wav")
        assert starten.call_args_list[i].args[0] == [
            ptts,
            "--model",
            str(ziel),
            "--lang",
            "de",
            "--quant",
            "q8",
            "--voice",
            str(stimme),
            "--threads",
            "2",
            "--seed",
            "4242424242424242",
            json.loads(zeile)["text"],
            "-o",
            wav,
        ]
        assert starten.call_args_list[i].kwargs["check"] is True
        aufruf = whisper.transcribe.call_args_list[i]
        assert aufruf.args == (wav,)
        assert aufruf.kwargs == dict(
            language="de",
            beam_size=5,
            temperature=0.0,
            condition_on_previous_text=False,
            vad_filter=False,
        )
    bericht = json.loads((ziel / "bericht.json").read_bytes())
    lauf = bericht["lauf"]
    assert lauf["stimme"] == name
    assert lauf["normalisierung"] == "aussprache-v3+norm-v1"
    assert (
        lauf["skript_sha256"]
        == hashlib.sha256(Path(pruefstand.__file__).read_bytes()).hexdigest()
    )
    assert lauf["korpus_sha256"] == hashlib.sha256(daten).hexdigest()
    assert (
        lauf["modell_sha256"] == hashlib.sha256(b"Testinhalt model.q8.gguf").hexdigest()
    )
    assert lauf["stimme_sha256"] == hashlib.sha256(b"Stimme").hexdigest()
    assert lauf["whisper_sha256"] == hashlib.sha256(b"Whisper model.bin").hexdigest()
    assert lauf["phonon_config_sha256"] == {
        dateiname: hashlib.sha256((ziel / dateiname).read_bytes()).hexdigest()
        for dateiname in ("config.json", "tokenizer.json", "tokenizer_config.json")
    }
    assert lauf["whisper_config_sha256"] == {
        pfad.name: hashlib.sha256(pfad.read_bytes()).hexdigest()
        for pfad in whisper_ordner.iterdir()
        if pfad.name != "model.bin"
    }
    assert [p["ok"] for p in bericht["proben"]] == [False, True]
    assert bericht["fehler"] == 1
    assert "DSV" in (ziel / "bericht.md").read_text(encoding="utf-8")
    assert json.loads((ziel / "vorschlaege.json").read_bytes())["fassung"] == 1


def test_fehlgeschlagene_synthese_ergibt_keinen_erfolgsbericht(monkeypatch):
    def fehler(*args):
        raise subprocess.TimeoutExpired("ptts", 120)

    monkeypatch.setattr(pruefstand, "synthese", fehler)
    with tempfile.TemporaryDirectory(dir=pruefstand.ROOT) as temp:
        with pytest.raises(subprocess.TimeoutExpired):
            proben, _ = pruefstand.laden(pruefstand.TEXTE)
            pruefstand.messen(proben, Path(temp), {}, None, None)
        assert not list(Path(temp).iterdir())
