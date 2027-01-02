use super::register::{DEFEKT, REGISTER};
use super::*;
use crate::protokolldatei::MAX_GESAMT;
use std::fs;
use std::path::PathBuf;

const LANG: usize = 1_000;
const FEHLER: &str = "[2027-01-02][00:00:00][x][ERROR] kaputt\n";

struct Ort {
    _temp: tempfile::TempDir,
    logs: PathBuf,
}

/// Ein laufender Prozess.
struct Prozess(Angelegt);

impl Prozess {
    fn schreibt(mut self, text: &str) -> Self {
        self.0.datei.write_all(text.as_bytes()).unwrap();
        self.0.siegel.as_mut().unwrap().dazu(text.as_bytes());
        self
    }

    /// Regulär, sonst endet er mit `drop` wie nach einem Absturz.
    fn endet(mut self) {
        let schluss = self.0.siegel.as_ref().unwrap().schluss();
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

    fn versuch(&self, nr: u32, schluessel: Option<u8>) -> Result<Angelegt, Stoerung> {
        let zeit = format!("202701020000{nr:02}");
        let holen = || schluessel.map(Schluessel::test);
        anlegen_mit(&self.logs, &holen, true, &zeit, 7)
    }

    fn start(&self, nr: u32) -> Prozess {
        Prozess(self.versuch(nr, Some(1)).unwrap())
    }

    /// Ein Start, der sofort wieder endet: Hat er auf etwas hingewiesen?
    fn hinweis(&self, nr: u32) -> bool {
        let prozess = self.start(nr);
        let hinweis = prozess.0.hinweisen;
        prozess.endet();
        hinweis
    }

    fn lang(&self, nr: u32) {
        self.start(nr).schreibt(&"Zeile\n".repeat(LANG)).endet();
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
fn fuenf_vollstaendige_bleiben_und_laufende_zaehlen_nicht() {
    let ort = Ort::neu();
    // Der älteste Lauf ist noch offen, etwa ein zweites Programm seit gestern.
    let laufend = ort.start(1).schreibt("läuft noch\n");
    (2..=9).for_each(|nr| ort.lang(nr));
    let eigener = ort.start(10);
    assert!(!eigener.0.hinweisen);
    assert_eq!(ort.da(), namen([1, 5, 6, 7, 8, 9, 10]));
    drop((laufend, eigener));
}

#[test]
fn fuenf_unvollstaendige_bleiben_zusaetzlich() {
    let ort = Ort::neu();
    (1..=7).for_each(|nr| drop(ort.start(nr).schreibt("Zeile\n")));
    (11..=30).for_each(|nr| ort.lang(nr));
    assert!(!ort.hinweis(31));
    assert_eq!(ort.da(), namen((3..=7).chain(26..=31)));
}

#[test]
fn viele_kurzstarts_verdraengen_weder_fehler_noch_den_letzten_richtigen_lauf() {
    let ort = Ort::neu();
    (1..=4).for_each(|nr| ort.start(nr).schreibt(FEHLER).endet());
    ort.lang(5);
    (6..=30).for_each(|nr| ort.start(nr).endet());
    drop(ort.start(31));
    assert_eq!(ort.da(), namen([2, 3, 4, 5, 30, 31]));

    // Abgestürzte Kurzstarts: der jüngste und drei Fehlerläufe zuerst, dann nach Alter.
    let ort = Ort::neu();
    (1..=4).for_each(|nr| drop(ort.start(nr).schreibt(FEHLER)));
    (5..=30).for_each(|nr| drop(ort.start(nr)));
    ort.start(31).endet();
    // Nr. 30 zählt schon, den ältesten überzähligen trifft es ab dem zweiten Blick.
    assert_eq!(ort.da(), namen([2, 3, 4, 29, 30, 31]));
}

#[test]
fn ein_unvollstaendiger_lauf_wird_erst_beim_zweiten_blick_und_nur_unveraendert_geloescht() {
    let ort = Ort::neu();
    let offen: Vec<_> = (1..=7).map(|nr| ort.start(nr)).collect();
    drop(offen);
    // Zum ersten Mal beendet vorgefunden: merken, nicht löschen.
    assert!(!ort.hinweis(20));
    assert_eq!(ort.da(), namen((1..=7).chain([20])));
    let mut datei = fs::OpenOptions::new()
        .append(true)
        .open(ort.pfad(1))
        .unwrap();
    datei.write_all(b"Notiz von mir\n").unwrap();
    drop(datei);
    assert!(ort.hinweis(21));
    assert_eq!(ort.da(), namen([1, 3, 4, 5, 6, 7, 20, 21]));
}

#[test]
fn geaendertes_abgeschnittenes_und_fremdes_bleibt_und_wird_einmal_gemeldet() {
    let ort = Ort::neu();
    (1..=5).for_each(|nr| ort.lang(nr));
    let roh = |nr| fs::read(ort.pfad(nr)).unwrap();
    let ersetzen = |nr, inhalt: &[u8]| {
        let mut datei = fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(ort.pfad(nr))
            .unwrap();
        datei.write_all(inhalt).unwrap();
    };
    // Mitten im Text geändert, hinter dem Schluss ergänzt, letzte Zeile halb, Kopf fort, Kopf und Inhalt von einem anderen.
    let (eins, zwei, drei, vier) = (roh(1), roh(2), roh(3), roh(4));
    let mut neu = eins.clone();
    neu[500] ^= 1;
    ersetzen(1, &neu);
    ersetzen(2, &[&zwei[..], b"Notiz\n"].concat());
    ersetzen(3, &drei[..drei.len() - 10]);
    ersetzen(4, &vier[20..]);
    ersetzen(5, &eins);
    (10..=14).for_each(|nr| {
        let _ = ort.hinweis(nr);
    });
    assert!(!ort.hinweis(15));
    (16..=20).for_each(|nr| assert!(!ort.hinweis(nr)));
    assert_eq!(ort.da(), namen((1..=5).chain(15..=20)));
}

#[test]
fn kopie_austausch_umbenennung_und_zweiter_name_bleiben() {
    let ort = Ort::neu();
    (10..=14).for_each(|nr| ort.lang(nr));
    // Passender Name, echter Kopf, derselbe Inhalt, aber eine Kopie.
    fs::copy(ort.pfad(10), ort.pfad(1)).unwrap();
    // Unter einem eingetragenen Namen liegt jetzt eine andere Datei mit demselben Inhalt.
    fs::rename(ort.pfad(10), ort.logs.join("gemerkt.txt")).unwrap();
    fs::copy(ort.pfad(1), ort.pfad(10)).unwrap();
    // Eine eingetragene Datei trägt einen anderen Namen.
    fs::rename(ort.pfad(11), ort.pfad(2)).unwrap();
    fs::hard_link(ort.pfad(12), ort.logs.join("zweiter.txt")).unwrap();
    for fremd in ["handy.log", "local-voice-notizen.log", "notiz.txt"] {
        fs::write(ort.logs.join(fremd), "Merkwort-Zimtstern").unwrap();
    }
    assert!(ort.hinweis(20));
    (21..=28).for_each(|nr| assert!(!ort.hinweis(nr)));
    // Nr. 13 und 14 sind echt und vollständig, richtige Läufe bleiben vor Kurzstarts.
    assert_eq!(ort.da(), namen([1, 2, 10, 12, 13, 14, 25, 26, 27, 28]));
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

/// Wer das Register fälscht, ändert oder kürzt, bekommt nichts gelöscht.
#[test]
fn geaendertes_register_sperrt_die_loeschung_und_nimmt_nichts_wieder_auf() {
    let fremd = |ort: &Ort| fs::write(ort.pfad(1), "fremd\n").unwrap();
    let register = |ort: &Ort| fs::read_to_string(ort.logs.join(REGISTER)).unwrap();
    type Eingriff = fn(&Ort, String) -> Option<String>;
    let faelle: [(&str, bool, Eingriff); 6] = [
        ("gefälschte Zeile mit echter Kennung", true, |ort, text| {
            let datei = allein_oeffnen(&ort.pfad(1)).unwrap();
            let (volume, nummer) = kennung(&datei, &ort.pfad(1)).unwrap();
            let zeile = format!(
                r#"{{"zeile":{{"angelegt":{{"lauf":"00","name":"{}","volume":"{volume}","datei":"{nummer}"}}}},"siegel":"{}"}}"#,
                name(1),
                "0".repeat(64)
            );
            Some(text + &zeile + "\n")
        }),
        ("Name ausgetauscht", true, |_, text| {
            Some(text.replacen(&name(11), &name(1), 1))
        }),
        ("Zeile entfernt", true, |_, text| {
            Some(text.split_inclusive('\n').skip(1).collect())
        }),
        ("halbe Zeile", true, |_, text| {
            Some(text[..text.len() - 9].to_string())
        }),
        ("kein Text", true, |_, _| Some("Unsinn".into())),
        ("fehlt", true, |_, _| None),
    ];
    for (fall, hinweis, eingriff) in faelle {
        let ort = Ort::neu();
        (11..=16).for_each(|nr| ort.lang(nr));
        fremd(&ort);
        let vorher = ort.da();
        match eingriff(&ort, register(&ort)) {
            Some(neu) => fs::write(ort.logs.join(REGISTER), neu).unwrap(),
            None => fs::remove_file(ort.logs.join(REGISTER)).unwrap(),
        }
        assert_eq!(ort.hinweis(20), hinweis, "{fall}");
        assert_eq!(ort.da(), [vorher.clone(), namen([20])].concat(), "{fall}");
        assert_eq!(ort.logs.join(DEFEKT).exists(), fall != "fehlt", "{fall}");
        // Danach geht es mit neuen Läufen weiter, die alten bleiben für immer liegen.
        (21..=27).for_each(|nr| assert!(!ort.hinweis(nr), "{fall}"));
        assert_eq!(ort.da(), [vorher, namen(22..=27)].concat()[..], "{fall}");
    }
}

#[test]
fn anderer_oder_unlesbarer_schluessel_loescht_nichts() {
    let ort = Ort::neu();
    (1..=8).for_each(|nr| drop(ort.versuch(nr, Some(1)).unwrap()));
    let vorher = fs::read(ort.logs.join(REGISTER)).unwrap();
    // Nicht lesbar: Das Register bleibt, der neue Lauf ist nicht eingetragen.
    let ohne = ort.versuch(9, None).unwrap();
    assert!(ohne.siegel.is_none() && ohne.hinweisen);
    drop(ohne);
    assert_eq!(fs::read(ort.logs.join(REGISTER)).unwrap(), vorher);
    // Anderes Konto oder anderer Rechner.
    let bisher = ort.da();
    let anderer = ort.versuch(10, Some(2)).unwrap();
    assert!(anderer.siegel.is_some() && anderer.hinweisen);
    assert_eq!(ort.da(), [bisher, namen([10])].concat());
}

#[test]
fn zehn_volle_laeufe_lassen_platz_fuer_den_naechsten() {
    let voll = "x".repeat(MAX_JE_LAUF as usize - 1) + "\n";
    let ort = Ort::neu();
    for nr in 1..=6 {
        ort.start(nr).schreibt(&voll).endet();
        drop(ort.start(nr + 10).schreibt(&voll));
    }
    let erster = ort.start(20);
    assert_eq!(erster.0.rest, MAX_JE_LAUF);
    assert_eq!(ort.da().len(), 11);
    // Der laufende Nachbar behält seinen Platz, auch wenn er ihn noch nicht gefüllt hat.
    let zweiter = ort.start(21);
    assert_eq!(zweiter.0.rest, MAX_JE_LAUF);
    let dritter = ort.start(22);
    assert!(dritter.0.rest < MAX_JE_LAUF && dritter.0.rest > MAX_JE_LAUF / 3);
    assert_eq!(ort.versuch(23, Some(1)).err(), Some(Stoerung::Gesamt));
    drop((erster, zweiter, dritter));
}

#[test]
fn fremde_belegung_wird_nicht_fuer_platz_geopfert() {
    let ort = Ort::neu();
    let fremd = File::create(ort.pfad(1)).unwrap();
    fremd.set_len(MAX_GESAMT - 99_999).unwrap();
    drop(fremd);
    assert_eq!(ort.versuch(2, Some(1)).err(), Some(Stoerung::Gesamt));
    let fremd = File::options().write(true).open(ort.pfad(1)).unwrap();
    fremd.set_len(MAX_GESAMT - 100_000).unwrap();
    drop(fremd);
    assert_eq!(ort.start(2).0.rest, 100_000);
    assert_eq!(ort.da(), namen([1, 2]));
}

#[test]
fn starts_zugleich_kommen_sich_nicht_in_die_quere() {
    let ort = Ort::neu();
    (1..=8).for_each(|nr| ort.lang(nr));
    std::thread::scope(|s| {
        (20..26).for_each(|nr| {
            let ort = &ort;
            s.spawn(move || ort.start(nr).schreibt("Zeile\n").endet());
        });
    });
    assert!(!ort.hinweis(30));
    assert!(!ort.logs.join(DEFEKT).exists());
    assert_eq!(ort.da(), namen([5, 6, 7, 8, 25, 30]));
}

#[test]
fn ohne_sperre_laeuft_der_start_weiter_und_loescht_nichts() {
    let ort = Ort::neu();
    (1..=6).for_each(|nr| ort.lang(nr));
    let vorher = ort.da();
    let sperre = sperren(&ort.logs).unwrap();
    let lauf = ort.versuch(7, Some(1)).unwrap();
    assert!(lauf.siegel.is_none() && !lauf.hinweisen);
    assert_eq!(ort.da(), [vorher, namen([7])].concat());
    drop(sperre);
}

#[cfg(unix)]
#[test]
fn verweise_bleiben_unberuehrt() {
    use std::os::unix::fs::symlink;
    let ort = Ort::neu();
    (2..=8).for_each(|nr| ort.lang(nr));
    let ziel = ort.logs.with_file_name("ziel.log");
    fs::write(&ziel, "fremd\n").unwrap();
    symlink(&ziel, ort.pfad(1)).unwrap();
    assert!(ort.hinweis(9));
    assert_eq!(fs::read_to_string(&ziel).unwrap(), "fremd\n");
    assert_eq!(ort.da(), namen([1, 4, 5, 6, 7, 8, 9]));
    // Ein Verweis als Register wird weder gelesen noch beschrieben.
    fs::remove_file(ort.logs.join(REGISTER)).unwrap();
    symlink(&ziel, ort.logs.join(REGISTER)).unwrap();
    assert!(ort.versuch(10, Some(1)).unwrap().siegel.is_none());
    assert_eq!(fs::read_to_string(&ziel).unwrap(), "fremd\n");
}

#[cfg(windows)]
#[test]
fn zusatzstrom_bleibt_und_umgeleiteter_ordner_wird_nicht_angefasst() {
    let ort = Ort::neu();
    (1..=6).for_each(|nr| ort.lang(nr));
    fs::write(format!("{}:notiz", ort.pfad(2).display()), "angehängt").unwrap();
    assert!(ort.hinweis(7));
    (8..=12).for_each(|nr| assert!(!ort.hinweis(nr)));
    assert!(ort.pfad(2).exists());

    let umweg = ort.logs.with_file_name("umweg");
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&umweg)
        .arg(&ort.logs)
        .status()
        .unwrap();
    assert!(status.success());
    let vorher = ort.da();
    let holen = || Some(Schluessel::test(1));
    let lauf = anlegen_mit(&umweg, &holen, true, "20270102000050", 7);
    assert_eq!(lauf.err(), Some(Stoerung::Ordner));
    assert_eq!(ort.da(), vorher);
}

/// Der Schlüssel liegt beim Benutzerkonto, bleibt gleich und wird nach einer Beschädigung nicht still ersetzt.
#[cfg(windows)]
#[test]
fn schluessel_kommt_aus_dem_geheimnisspeicher() {
    let temp = tempfile::tempdir().unwrap();
    let erster = Schluessel::holen(temp.path()).unwrap();
    assert!(Schluessel::holen(temp.path()) == Some(erster));
    let datei = fs::read_dir(temp.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(datei, "kaputt").unwrap();
    assert!(Schluessel::holen(temp.path()).is_none());
}
