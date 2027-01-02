//! Eigene Protokolle aufräumen (lva#1356): höchstens `BEHALTEN` abgeschlossene Läufe bleiben liegen.
//!
//! Gelöscht wird nur, was nachweislich uns gehört und abgeschlossen ist. Der Name genügt nicht: Die Datei muss mit
//! der Kopfzeile beginnen, die `protokolldatei` beim Anlegen schreibt und die ihren Namen nennt, eine gewöhnliche
//! Datei mit genau einem Namen sein und in einem nicht umgeleiteten Ordner liegen. Geprüft und entfernt wird
//! dasselbe geöffnete Objekt. Im Zweifel bleibt die Datei und die App warnt. Alte Protokolle (`handy.log`), die
//! Diktate enthalten können, fasst dieses Modul nicht an; das regelt `altprotokolle`.
use crate::altprotokolle::{ordner_umgeleitet, sperren, Grund, Original};
use crate::protokolldatei::{ist_eigene, kopf, MAX_JE_LAUF};
use std::collections::BTreeSet;
use std::io::{self, Read};
use std::path::Path;

const BEHALTEN: usize = 5;
/// So viele Plätze sind für die jüngsten Läufe mit Fehlern reserviert.
const MIT_FEHLER: usize = 3;
/// Ein Lauf darunter endete gleich nach dem Start, etwa weil die App schon lief.
const KURZ: u64 = 4_000;

struct Lauf {
    datei: Original,
    laenge: u64,
    fehler: bool,
}

enum Fund {
    Abgeschlossen(Lauf),
    /// Läuft noch, entsteht gerade oder ist schon weg.
    Nichts,
    Unklar,
}

fn einordnen(pfad: &Path, name: &str) -> Fund {
    let mut datei = match Original::oeffnen(pfad) {
        Ok(datei) => datei,
        // Windows: Der schreibende Lauf hält seine Datei offen.
        Err(Grund::Benutzt) => return Fund::Nichts,
        Err(_) => {
            return match std::fs::symlink_metadata(pfad) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Fund::Nichts,
                _ => Fund::Unklar,
            }
        }
    };
    if !datei.eindeutig().unwrap_or(false) {
        return Fund::Unklar;
    }
    // Mac und Linux: Der schreibende Lauf hält die Sperre auf seiner Datei. Ohne Sperren gilt sie als laufend.
    if cfg!(not(windows)) && datei.datei.try_lock().is_err() {
        return Fund::Nichts;
    }
    let mut inhalt = Vec::new();
    if (&mut datei.datei)
        .take(MAX_JE_LAUF + 1)
        .read_to_end(&mut inhalt)
        .is_err()
    {
        return Fund::Unklar;
    }
    let laenge = inhalt.len() as u64;
    if laenge == 0 {
        return Fund::Nichts;
    }
    if laenge > MAX_JE_LAUF || !inhalt.starts_with(kopf(name).as_bytes()) {
        return Fund::Unklar;
    }
    const FEHLER: &[u8] = b"[ERROR]";
    Fund::Abgeschlossen(Lauf {
        datei,
        laenge,
        fehler: inhalt.windows(FEHLER.len()).any(|w| w == FEHLER),
    })
}

/// Welche Läufe bleiben? `laeufe` (kurz, mit Fehler) vom jüngsten zum ältesten. Viele Kurzstarts verdrängen so weder
/// den letzten richtigen Lauf noch die jüngsten Fehler.
fn auswahl(laeufe: &[(bool, bool)]) -> BTreeSet<usize> {
    let alle = || 0..laeufe.len();
    let mut bleibt = BTreeSet::new();
    for nr in alle()
        .take(1)
        .chain(alle().filter(|n| !laeufe[*n].0).take(1))
        .chain(alle().filter(|n| laeufe[*n].1).take(MIT_FEHLER))
        .chain(alle().filter(|n| !laeufe[*n].0))
        .chain(alle())
    {
        if bleibt.len() == BEHALTEN {
            break;
        }
        bleibt.insert(nr);
    }
    bleibt
}

/// `false`: Es wäre etwas zu löschen gewesen, ließ sich aber nicht sicher zuordnen oder entfernen.
pub(crate) fn aufraeumen(ordner: &Path, sperrordner: &Path) -> bool {
    let eintraege = match std::fs::read_dir(ordner) {
        Ok(e) => e,
        // Ein fehlender oder unlesbarer Ordner ist schon beim Schreiben gemeldet.
        Err(_) => return true,
    };
    let mut namen: Vec<String> = eintraege
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| ist_eigene(name))
        .collect();
    if namen.len() <= BEHALTEN {
        return true;
    }
    if ordner_umgeleitet(ordner) {
        return false;
    }
    // Zwei Starts zugleich: Einer räumt auf, der andere lässt es.
    let _sperre = match sperren(sperrordner) {
        Ok(Some(sperre)) => sperre,
        Ok(None) => return true,
        Err(_) => return false,
    };
    // Der Name beginnt mit der Zeit: jüngste zuerst.
    namen.sort_by(|a, b| b.cmp(a));
    let (mut laeufe, mut unklar) = (Vec::new(), 0);
    for name in &namen {
        match einordnen(&ordner.join(name), name) {
            Fund::Abgeschlossen(lauf) => laeufe.push(lauf),
            Fund::Nichts => {}
            Fund::Unklar => unklar += 1,
        }
    }
    let mut gut = unklar == 0 || laeufe.len() + unklar <= BEHALTEN;
    let merkmale: Vec<_> = laeufe.iter().map(|l| (l.laenge < KURZ, l.fehler)).collect();
    let bleibt = auswahl(&merkmale);
    for (nr, lauf) in laeufe.into_iter().enumerate() {
        if !bleibt.contains(&nr) {
            gut &= lauf.datei.entfernen(lauf.laenge).is_ok();
        }
    }
    gut
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protokolldatei::oeffnen;
    use std::io::Write;
    use std::path::PathBuf;

    struct Ort {
        _temp: tempfile::TempDir,
        logs: PathBuf,
        sperre: PathBuf,
    }

    impl Ort {
        fn neu() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let logs = temp.path().join("logs");
            std::fs::create_dir(&logs).unwrap();
            Self {
                logs,
                sperre: temp.path().join("altprotokolle"),
                _temp: temp,
            }
        }

        fn name(nr: u32) -> String {
            format!("local-voice-202701020000{nr:02}-7.log")
        }

        /// Ein Lauf, der seine Datei offen hält, angelegt vom echten Schreiber.
        fn lauf(&self, nr: u32, text: &str) -> std::fs::File {
            let (mut datei, _) = oeffnen(&self.logs, &format!("202701020000{nr:02}"), 7).unwrap();
            datei.write_all(text.as_bytes()).unwrap();
            datei
        }

        fn lang(&self, nr: u32) {
            drop(self.lauf(nr, &"Zeile\n".repeat(1000)));
        }

        fn da(&self) -> Vec<String> {
            let mut n: Vec<String> = std::fs::read_dir(&self.logs)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            n.sort();
            n
        }

        fn aufraeumen(&self) -> bool {
            aufraeumen(&self.logs, &self.sperre)
        }
    }

    fn namen(nr: impl IntoIterator<Item = u32>) -> Vec<String> {
        nr.into_iter().map(Ort::name).collect()
    }

    #[test]
    fn fuenf_abgeschlossene_bleiben_und_laufende_zaehlen_nicht() {
        let ort = Ort::neu();
        // Der älteste Lauf ist noch offen, etwa ein zweites Programm seit gestern.
        let laufend = ort.lauf(1, "läuft noch");
        (2..=9).for_each(|nr| ort.lang(nr));
        let eigener = ort.lauf(10, "dieser Start");
        assert!(ort.aufraeumen());
        assert_eq!(ort.da(), namen([1, 5, 6, 7, 8, 9, 10]));
        drop((laufend, eigener));
        assert!(ort.aufraeumen());
        assert_eq!(ort.da().len(), BEHALTEN);
    }

    #[test]
    fn bis_fuenf_bleibt_alles() {
        let ort = Ort::neu();
        (1..=5).for_each(|nr| ort.lang(nr));
        assert!(ort.aufraeumen());
        assert_eq!(ort.da(), namen(1..=5));
    }

    #[test]
    fn viele_kurzstarts_verdraengen_weder_fehler_noch_den_letzten_richtigen_lauf() {
        let ort = Ort::neu();
        for nr in 1..=4 {
            drop(ort.lauf(
                nr,
                "[2027-01-02][00:00:00][local_voice_ai_lib][ERROR] kaputt\n",
            ));
        }
        ort.lang(5);
        (6..=30).for_each(|nr| drop(ort.lauf(nr, "kurz\n")));
        assert!(ort.aufraeumen());
        assert_eq!(ort.da(), namen([2, 3, 4, 5, 30]));
    }

    #[test]
    fn ohne_nachweis_bleibt_alles_liegen_und_die_app_warnt() {
        let ort = Ort::neu();
        (10..=16).for_each(|nr| ort.lang(nr));
        // Passender Name, aber nicht von uns: fremder Inhalt und die Kopie eines anderen Laufs.
        std::fs::write(ort.logs.join(Ort::name(1)), "Merkwort-Zimtstern").unwrap();
        std::fs::copy(ort.logs.join(Ort::name(10)), ort.logs.join(Ort::name(2))).unwrap();
        // Hardlink auf eine echte eigene Datei.
        std::fs::hard_link(ort.logs.join(Ort::name(11)), ort.logs.join("gemerkt.txt")).unwrap();
        for name in ["handy.log", "local-voice-notizen.log", "notiz.txt"] {
            std::fs::write(ort.logs.join(name), "Merkwort-Zimtstern").unwrap();
        }
        assert!(!ort.aufraeumen());
        let mut soll = namen([1, 2, 11, 12, 13, 14, 15, 16]);
        soll.extend(
            [
                "gemerkt.txt",
                "handy.log",
                "local-voice-notizen.log",
                "notiz.txt",
            ]
            .map(String::from),
        );
        soll.sort();
        assert_eq!(ort.da(), soll);
    }

    #[test]
    fn ein_gerade_entstehender_lauf_ist_kein_zweifel() {
        let ort = Ort::neu();
        (1..=5).for_each(|nr| ort.lang(nr));
        std::fs::write(ort.logs.join(Ort::name(6)), "").unwrap();
        assert!(ort.aufraeumen());
        assert_eq!(ort.da(), namen(1..=6));
    }

    #[test]
    fn raeumt_schon_ein_anderer_start_auf_geschieht_nichts() {
        let ort = Ort::neu();
        (1..=8).for_each(|nr| ort.lang(nr));
        let sperre = sperren(&ort.sperre).unwrap().unwrap();
        assert!(ort.aufraeumen());
        assert_eq!(ort.da().len(), 8);
        drop(sperre);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| assert!(ort.aufraeumen()));
            }
        });
        assert_eq!(ort.da(), namen(4..=8));
    }

    #[cfg(unix)]
    #[test]
    fn verweise_und_umgeleitete_ordner_bleiben_unberuehrt() {
        use std::os::unix::fs::symlink;
        let ort = Ort::neu();
        (2..=8).for_each(|nr| ort.lang(nr));
        let umweg = ort.sperre.with_file_name("umweg");
        symlink(&ort.logs, &umweg).unwrap();
        assert!(!aufraeumen(&umweg, &ort.sperre));
        assert_eq!(ort.da().len(), 7);
        let ziel = ort.sperre.with_file_name("ziel.log");
        std::fs::write(&ziel, kopf(&Ort::name(1))).unwrap();
        symlink(&ziel, ort.logs.join(Ort::name(1))).unwrap();
        assert!(!ort.aufraeumen());
        assert!(ziel.exists());
        assert_eq!(ort.da(), namen([1, 4, 5, 6, 7, 8]));
    }
}
