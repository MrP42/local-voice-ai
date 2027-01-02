//! Alle Dateien sind erfunden und liegen in eigenen Testordnern.
use super::*;
use crate::protokolldatei::{belegt, oeffnen, Neu, Stoerung, MAX_GESAMT, MAX_JE_LAUF};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

struct Ort {
    _temp: tempfile::TempDir,
    logs: PathBuf,
}

/// Ein laufender Prozess. Ohne `endet` hört er mit `drop` auf wie nach einem Absturz.
struct Prozess(Neu);

impl Prozess {
    fn schreibt(mut self, text: &str) -> Self {
        self.0.datei.write_all(text.as_bytes()).unwrap();
        self.0.zaehler.as_mut().unwrap().dazu(text.as_bytes());
        self
    }

    fn endet(mut self) {
        let schluss = self.0.zaehler.as_ref().unwrap().schluss();
        self.0.datei.write_all(schluss.as_bytes()).unwrap();
    }
}

fn name(nr: u32) -> String {
    format!("local-voice-202701020000{nr:02}-7.log")
}

fn namen(nr: impl IntoIterator<Item = u32>) -> Vec<String> {
    nr.into_iter().map(name).collect()
}

impl Ort {
    fn neu() -> Self {
        let temp = tempfile::tempdir().unwrap();
        // Auf dem Mac liegt der Testordner selbst hinter einem Verweis.
        let wurzel = fs::canonicalize(temp.path()).unwrap();
        let wurzel = PathBuf::from(wurzel.to_str().unwrap().trim_start_matches(r"\\?\"));
        let logs = wurzel.join("logs");
        fs::create_dir(&logs).unwrap();
        Self { _temp: temp, logs }
    }

    fn versuch(&self, nr: u32) -> Result<Prozess, Stoerung> {
        oeffnen(&self.logs, &format!("202701020000{nr:02}"), 7).map(Prozess)
    }

    fn start(&self, nr: u32) -> Prozess {
        let prozess = self.versuch(nr).unwrap();
        assert!(!prozess.0.geblieben);
        prozess
    }

    fn voll(&self, nr: impl IntoIterator<Item = u32>) {
        nr.into_iter()
            .for_each(|nr| self.start(nr).schreibt("Zeile\n").endet());
    }

    fn pfad(&self, nr: u32) -> PathBuf {
        self.logs.join(name(nr))
    }

    fn da(&self) -> Vec<String> {
        let mut n: Vec<String> = fs::read_dir(&self.logs)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| ist_eigene(n))
            .collect();
        n.sort();
        n
    }
}

#[test]
fn fuenf_vollstaendige_bleiben_samt_kurzstarts_und_laufende_zaehlen_nicht() {
    let ort = Ort::neu();
    // Der älteste Lauf ist noch offen, etwa ein zweites Programm seit gestern.
    let laufend = ort.start(1).schreibt("läuft noch\n");
    ort.voll(2..=6);
    (7..=9).for_each(|nr| ort.start(nr).endet());
    let eigener = ort.start(10);
    assert_eq!(ort.da(), namen([1, 5, 6, 7, 8, 9, 10]));
    drop((laufend, eigener));
}

/// Gleiche Sekunde, fallende Prozessnummern, und einmal geht die Uhr nach.
#[test]
fn der_spaetere_start_gilt_als_juenger_egal_was_der_name_sagt() {
    let ort = Ort::neu();
    let start = |zeit: &str, prozess| {
        Prozess(oeffnen(&ort.logs, zeit, prozess).unwrap()).endet();
    };
    (1..=7).for_each(|nr| start("20270102000000", 100 - nr));
    start("20270101000000", 5);
    let jung = |zeit: &str, prozess: u32| format!("local-voice-{zeit}-{prozess}.log");
    let mut erwartet: Vec<String> = (3..=7).map(|nr| jung("20270102000000", 100 - nr)).collect();
    erwartet.push(jung("20270101000000", 5));
    erwartet.sort();
    assert_eq!(ort.da(), erwartet);
    // Auch nach einem Lauf aus der Zukunft beginnt der nächste später.
    let zukunft = u64::MAX / 2;
    let pfad = ort.logs.join(&erwartet[0]);
    let kopf = kopf(&File::open(&pfad).unwrap(), &pfad, &erwartet[0], zukunft).unwrap();
    assert!(kopf.contains(&format!(" {:016x}", zukunft + 1)));
}

#[test]
fn unvollstaendige_bleiben_alle_und_verdraengen_nichts() {
    let ort = Ort::neu();
    ort.voll(1..=5);
    (11..=30).for_each(|nr| drop(ort.start(nr).schreibt("Zeile\n")));
    // Mitten in der letzten Zeile beendet.
    let mut halb = ort.start(31).schreibt("Zeile\n");
    let schluss = halb.0.zaehler.as_ref().unwrap().schluss();
    halb.0.datei.write_all(&schluss.as_bytes()[..50]).unwrap();
    drop(halb);
    drop(ort.start(32));
    assert_eq!(ort.da(), namen((1..=5).chain(11..=32)));
}

#[test]
fn geaendertes_und_fremdes_bleibt() {
    let ort = Ort::neu();
    ort.voll(1..=5);
    let roh = |nr| fs::read(ort.pfad(nr)).unwrap();
    let ersetzen = |nr, inhalt: &[u8]| {
        let mut datei = File::options()
            .write(true)
            .truncate(true)
            .open(ort.pfad(nr))
            .unwrap();
        datei.write_all(inhalt).unwrap();
    };
    // Im Text geändert, hinter dem Schluss ergänzt, anderes Format, Kopf fort, alles von einem anderen Lauf.
    let (eins, zwei, drei, vier) = (roh(1), roh(2), roh(3), roh(4));
    let geaendert = String::from_utf8(eins.clone()).unwrap();
    ersetzen(1, geaendert.replace("Zeile", "Zeilf").as_bytes());
    ersetzen(2, &[&zwei[..], b"Notiz\n"].concat());
    let neuer = String::from_utf8(drei).unwrap();
    ersetzen(
        3,
        neuer
            .replacen("[Protokoll 1 ", "[Protokoll 2 ", 1)
            .as_bytes(),
    );
    ersetzen(4, &vier[20..]);
    ersetzen(5, &eins);
    ort.voll(10..=20);
    assert_eq!(ort.da(), namen((1..=5).chain(15..=20)));
}

#[test]
fn kopie_austausch_umbenennung_und_zweiter_name_bleiben() {
    let ort = Ort::neu();
    ort.voll(10..=14);
    // Passender Name, echter Inhalt, aber eine Kopie.
    fs::copy(ort.pfad(10), ort.pfad(1)).unwrap();
    // Unter dem alten Namen liegt jetzt eine andere Datei mit demselben Inhalt.
    fs::rename(ort.pfad(10), ort.logs.join("gemerkt.txt")).unwrap();
    fs::copy(ort.pfad(1), ort.pfad(10)).unwrap();
    fs::rename(ort.pfad(11), ort.pfad(2)).unwrap();
    fs::hard_link(ort.pfad(12), ort.logs.join("zweiter.txt")).unwrap();
    for fremd in ["handy.log", "local-voice-notizen.log", "notiz.txt"] {
        fs::write(ort.logs.join(fremd), "Merkwort-Zimtstern").unwrap();
    }
    ort.voll(20..=28);
    assert_eq!(ort.da(), namen([1, 2, 10, 12].into_iter().chain(23..=28)));
    for bleibt in [
        "handy.log",
        "local-voice-notizen.log",
        "notiz.txt",
        "gemerkt.txt",
        "zweiter.txt",
    ] {
        assert!(ort.logs.join(bleibt).exists(), "{bleibt}");
    }
}

#[test]
fn ein_lauf_bleibt_samt_kopf_und_abschluss_in_seiner_grenze() {
    let ort = Ort::neu();
    let lauf = ort.start(1);
    let text = "x".repeat(lauf.0.rest as usize - 1) + "\n";
    lauf.schreibt(&text).endet();
    assert_eq!(fs::metadata(ort.pfad(1)).unwrap().len(), MAX_JE_LAUF);
    assert!(ist_vollstaendig(&ort.pfad(1)));
}

#[test]
fn belegt_zaehlt_fremdes_und_reserviert_fuer_laufende() {
    let ort = Ort::neu();
    let belegen = |laenge| {
        let datei = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(ort.pfad(1))
            .unwrap();
        datei.set_len(laenge).unwrap();
    };
    belegen(MAX_GESAMT - 99_999);
    assert_eq!(ort.versuch(2).err(), Some(Stoerung::Gesamt));
    // Platz für einen ganzen und einen halben Lauf: Der erste nimmt sich seinen, auch wenn er noch leer ist.
    belegen(MAX_GESAMT - MAX_JE_LAUF * 3 / 2);
    let erster = ort.start(3);
    let zweiter = ort.start(4);
    let (viel, wenig) = (erster.0.rest, zweiter.0.rest);
    assert_eq!(viel - wenig, MAX_JE_LAUF / 2);
    assert_eq!(ort.versuch(5).err(), Some(Stoerung::Gesamt));
    drop((erster, zweiter));
    assert_eq!(ort.da(), namen([1, 3, 4]));
}

#[test]
fn starts_zugleich_vergeben_den_platz_nur_einmal() {
    let ort = Ort::neu();
    let fremd = File::create(ort.pfad(1)).unwrap();
    fremd.set_len(MAX_GESAMT - 3 * MAX_JE_LAUF).unwrap();
    drop(fremd);
    let gestartet: Vec<_> = std::thread::scope(|s| {
        let faeden: Vec<_> = (20..28)
            .map(|nr| {
                let ort = &ort;
                s.spawn(move || ort.versuch(nr))
            })
            .collect();
        faeden.into_iter().map(|f| f.join().unwrap()).collect()
    });
    // Alle leben noch: genau drei passen, die anderen schreiben nichts.
    assert_eq!(gestartet.iter().filter(|g| g.is_ok()).count(), 3);
    assert!(gestartet
        .iter()
        .all(|g| g.as_ref().err().is_none_or(|e| *e == Stoerung::Gesamt)));
    assert_eq!(ort.da().len(), 4);
}

#[test]
fn ohne_sperre_entsteht_keine_datei() {
    let ort = Ort::neu();
    ort.voll(1..=6);
    let vorher = ort.da();
    let sperre = crate::altprotokolle::Sperre::nehmen(&ort.logs, Default::default()).unwrap();
    std::thread::scope(|s| {
        let start = s.spawn(|| ort.versuch(7).map(|_| ()));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!start.is_finished());
        assert_eq!(ort.da(), vorher);
        drop(sperre);
        assert!(start.join().unwrap().is_ok());
    });
    // Lässt sich die Sperre gar nicht anlegen, gibt es auch kein Protokoll.
    let ort = Ort::neu();
    fs::create_dir(ort.logs.join("sperre")).unwrap();
    assert_eq!(ort.versuch(1).err(), Some(Stoerung::Ordner));
    assert!(ort.da().is_empty());
}

/// Was sich nicht öffnen lässt, wird gemeldet und verhindert weder Aufräumen noch Start.
#[cfg(unix)]
#[test]
fn unlesbares_wird_gemeldet() {
    use std::os::unix::fs::PermissionsExt;
    let ort = Ort::neu();
    ort.voll(1..=6);
    fs::set_permissions(ort.pfad(4), fs::Permissions::from_mode(0)).unwrap();
    if File::open(ort.pfad(4)).is_ok() {
        // Der Administrator darf alles lesen.
        return;
    }
    assert!(ort.versuch(7).unwrap().0.geblieben);
    assert!(ort.pfad(4).exists());
}

/// Endet ein Lauf, zählt sofort seine wirkliche Größe statt der reservierten.
#[test]
fn nach_dem_ende_zaehlt_die_wirkliche_groesse() {
    let ort = Ort::neu();
    let lauf = ort.start(1).schreibt("Zeile\n");
    assert_eq!(belegt(&ort.logs).unwrap(), MAX_JE_LAUF);
    lauf.endet();
    let laenge = fs::metadata(ort.pfad(1)).unwrap().len();
    assert_eq!(belegt(&ort.logs).unwrap(), laenge);
}

#[cfg(unix)]
#[test]
fn verweise_bleiben_unberuehrt() {
    use std::os::unix::fs::symlink;
    let ort = Ort::neu();
    let ziel = ort.logs.with_file_name("ziel.log");
    fs::write(&ziel, "fremd\n").unwrap();
    symlink(&ziel, ort.pfad(1)).unwrap();
    ort.voll(2..=9);
    assert_eq!(fs::read_to_string(&ziel).unwrap(), "fremd\n");
    assert_eq!(ort.da(), namen([1].into_iter().chain(4..=9)));
}

#[cfg(windows)]
#[test]
fn zusatzstrom_bleibt_und_umgeleiteter_ordner_wird_nicht_angefasst() {
    let ort = Ort::neu();
    ort.voll(1..=5);
    fs::write(format!("{}:notiz", ort.pfad(2).display()), "angehängt").unwrap();
    ort.voll(6..=12);
    assert_eq!(ort.da(), namen([2].into_iter().chain(7..=12)));

    let umweg = ort.logs.with_file_name("umweg");
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&umweg)
        .arg(&ort.logs)
        .status()
        .unwrap();
    assert!(status.success());
    let vorher = ort.da();
    let lauf = oeffnen(&umweg, "20270102000050", 7);
    assert_eq!(lauf.err(), Some(Stoerung::Ordner));
    assert_eq!(aufraeumen(&umweg), Geraeumt::default());
    assert_eq!(ort.da(), vorher);
}

/// Wer eine Datei offen hält, verhindert das Löschen; beim nächsten Start ist sie wieder an der Reihe.
#[cfg(windows)]
#[test]
fn geoeffnete_datei_bleibt_bis_zum_naechsten_start() {
    let ort = Ort::neu();
    ort.voll(1..=5);
    let leser = File::open(ort.pfad(1)).unwrap();
    // Ein fremder Leser ist kein laufender Prozess, und die App sagt, dass sie nicht löschen konnte.
    assert!(!laeuft(&ort.pfad(1)));
    ort.voll([6]);
    (7..=8).for_each(|nr| {
        let lauf = ort.versuch(nr).unwrap();
        assert!(lauf.0.geblieben);
        lauf.endet();
    });
    assert_eq!(ort.da(), namen([1].into_iter().chain(3..=8)));
    drop(leser);
    ort.voll([9]);
    assert_eq!(ort.da(), namen(4..=9));
}
