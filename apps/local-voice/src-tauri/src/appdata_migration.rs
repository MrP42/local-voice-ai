//! Einmalige Übernahme der App-Daten nach dem Rebranding.
//!
//! Der Bundle-Identifier wechselte am 19.08.2026 von
//! `de.wolffappliedai.sprechstift` zu `de.wolffappliedai.localvoiceai`.
//! Tauri leitet daraus die Datenpfade ab (Settings-Store, Verlauf,
//! heruntergeladene Modelle, Logs, WebView-Cache) — ohne Umzug würde die App
//! nach der Umbenennung wie frisch installiert wirken und mehrere Gigabyte
//! Modelle erneut laden. Beim Start wird deshalb je Wurzel (Roaming + Local)
//! der alte Ordner auf den neuen Namen verschoben — nur, wenn der neue noch
//! nicht existiert: vorhandene neue Daten gewinnen immer.
//!
//! Lässt sich ein alter Ordner nicht übernehmen (umgeleitet, nicht prüfbar, in Benutzung) und fehlt der neue, startet
//! die App nicht (lva#1412). Sie legte sonst einen leeren neuen Ordner an, und der verhinderte den Umzug für immer.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub const OLD_IDENTIFIER: &str = "de.wolffappliedai.sprechstift";
pub const NEW_IDENTIFIER: &str = "de.wolffappliedai.localvoiceai";

/// Warum ein alter Ordner nicht übernommen werden konnte.
#[derive(Debug, PartialEq, Eq)]
enum Hindernis {
    /// Er selbst oder ein Ordner darüber ist ein Verweis.
    Umgeleitet,
    NichtPruefbar,
    /// Das Umbenennen ist gescheitert, meist ist noch etwas darin geöffnet.
    Benutzt,
}

/// Muss der alte Ordner dieser Wurzel umziehen? Sieht nur nach.
fn pruefen(root: &Path) -> Result<bool, Hindernis> {
    // Ein Verweis unter dem neuen Namen zählt als vorhanden. So lässt sich ein umgeleiteter Ordner von Hand übernehmen.
    if std::fs::symlink_metadata(root.join(NEW_IDENTIFIER)).is_ok() {
        return Ok(false);
    }
    let old_dir = root.join(OLD_IDENTIFIER);
    match std::fs::symlink_metadata(&old_dir) {
        Ok(_) => match crate::altprotokolle::umleitung(&old_dir) {
            Ok(None) => Ok(true),
            Ok(Some(_)) => Err(Hindernis::Umgeleitet),
            Err(_) => Err(Hindernis::NichtPruefbar),
        },
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // „Fehlt“ gilt nicht, wenn nur das Ziel der Umleitung gerade nicht erreichbar ist.
            let abgehaengt = std::fs::metadata(root).is_err()
                && matches!(crate::altprotokolle::umleitung(root), Ok(Some(_)));
            if abgehaengt {
                Err(Hindernis::NichtPruefbar)
            } else {
                Ok(false)
            }
        }
        Err(_) => Err(Hindernis::NichtPruefbar),
    }
}

/// Erst alle Wurzeln prüfen, dann verschieben: Hindert eine, bleibt auch die andere, wie sie ist.
fn migrate_roots(roots: &[PathBuf]) -> Result<(), Vec<(PathBuf, Hindernis)>> {
    let (mut umzuege, mut hindernisse) = (Vec::new(), Vec::new());
    for root in roots {
        match pruefen(root) {
            Ok(true) => umzuege.push(root),
            Ok(false) => {}
            Err(h) => hindernisse.push((root.clone(), h)),
        }
    }
    if hindernisse.is_empty() {
        for root in umzuege {
            let umbenannt =
                std::fs::rename(root.join(OLD_IDENTIFIER), root.join(NEW_IDENTIFIER)).is_ok();
            // Ein gleichzeitig gestarteter Prozess kann schneller gewesen sein.
            if !umbenannt && pruefen(root) != Ok(false) {
                hindernisse.push((root.clone(), Hindernis::Benutzt));
            }
        }
    }
    if hindernisse.is_empty() {
        Ok(())
    } else {
        Err(hindernisse)
    }
}

fn meldung(hindernisse: &[(PathBuf, Hindernis)], deutsch: bool) -> String {
    let mut text = if deutsch {
        "Local Voice kann die Daten aus „Sprechstift“ noch nicht übernehmen und startet deshalb nicht. Es wurde nichts gelöscht.\n"
    } else {
        "Local Voice cannot take over the data from “Sprechstift” yet and therefore does not start. Nothing was deleted.\n"
    }
    .to_string();
    for (root, hindernis) in hindernisse {
        let grund = match (hindernis, deutsch) {
            (Hindernis::Umgeleitet, true) => "Der alte Datenordner ist umgeleitet.",
            (Hindernis::NichtPruefbar, true) => {
                "Der Ordner lässt sich nicht prüfen. Ist das Laufwerk verbunden und hast du Zugriff?"
            }
            (Hindernis::Benutzt, true) => {
                "Der alte Datenordner ließ sich nicht umbenennen. Beende Sprechstift oder starte den Rechner neu."
            }
            (Hindernis::Umgeleitet, false) => "The old data folder is redirected.",
            (Hindernis::NichtPruefbar, false) => {
                "The folder cannot be checked. Is the drive connected and do you have access?"
            }
            (Hindernis::Benutzt, false) => {
                "The old data folder could not be renamed. Close Sprechstift or restart the computer."
            }
        };
        text.push_str(&format!("\n{}\n{grund}\n", root.display()));
    }
    text.push_str(&if deutsch {
        format!("\nSo geht es weiter: Benenne in jedem genannten Ordner „{OLD_IDENTIFIER}“ in „{NEW_IDENTIFIER}“ um und starte Local Voice neu. Brauchst du die alten Daten nicht, gib dem Ordner einen anderen Namen.")
    } else {
        format!("\nWhat to do: In each folder listed, rename “{OLD_IDENTIFIER}” to “{NEW_IDENTIFIER}” and start Local Voice again. If you do not need the old data, give the folder a different name.")
    });
    text
}

/// Vor jeder Store-/Pfadnutzung aufrufen (und nie im portablen Modus, dort
/// liegen die Daten neben der EXE und kennen keinen Identifier). Kehrt nur
/// zurück, wenn der Start weitergehen darf. `still`: ohne Fenster.
pub fn migrate_legacy_app_data(still: bool) {
    if crate::portable::is_portable() {
        return;
    }
    let roots: Vec<PathBuf> = ["APPDATA", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect();
    let Err(hindernisse) = migrate_roots(&roots) else {
        return;
    };
    // Die Einstellungen liegen in dem Ordner, um den es geht: Es zählt die Sprache des Systems.
    let deutsch =
        tauri_plugin_os::locale().is_some_and(|sprache| sprache.to_lowercase().starts_with("de"));
    let text = meldung(&hindernisse, deutsch);
    eprintln!("{text}");
    #[cfg(windows)]
    if !still {
        crate::webview_start::fehlermeldung(&text);
    }
    #[cfg(not(windows))]
    let _ = still;
    crate::protokolldatei::beenden(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Zwei Wurzeln wie Roaming und Local.
    struct Ort {
        _temp: tempfile::TempDir,
        basis: PathBuf,
    }

    impl Ort {
        fn neu() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            // Auf dem Mac liegt der Testordner selbst hinter einem Verweis.
            let basis = fs::canonicalize(tmp.path()).unwrap();
            let basis = PathBuf::from(basis.to_str().unwrap().trim_start_matches(r"\\?\"));
            let ort = Self { _temp: tmp, basis };
            for root in ort.wurzeln() {
                fs::create_dir_all(&root).unwrap();
            }
            ort
        }
        fn wurzeln(&self) -> [PathBuf; 2] {
            [self.basis.join("Roaming"), self.basis.join("Local")]
        }
    }

    fn altbestand(root: &Path) {
        fs::create_dir_all(root.join(OLD_IDENTIFIER)).unwrap();
        fs::write(root.join(OLD_IDENTIFIER).join("daten.json"), b"{}").unwrap();
    }

    fn da(root: &Path, kennung: &str) -> bool {
        fs::symlink_metadata(root.join(kennung)).is_ok()
    }

    #[test]
    fn beide_ordner_ziehen_einmal_um() {
        let ort = Ort::neu();
        let wurzeln = ort.wurzeln();
        // Ohne Altbestand: nichts zu tun, nichts angelegt.
        assert_eq!(migrate_roots(&wurzeln), Ok(()));
        assert!(!da(&wurzeln[0], NEW_IDENTIFIER));

        wurzeln.iter().for_each(|w| altbestand(w));
        assert_eq!(migrate_roots(&wurzeln), Ok(()));
        for w in &wurzeln {
            assert!(w.join(NEW_IDENTIFIER).join("daten.json").exists());
            assert!(!da(w, OLD_IDENTIFIER));
        }

        // Vorhandene neue Daten gewinnen, der alte Ordner bleibt liegen.
        altbestand(&wurzeln[0]);
        fs::write(wurzeln[0].join(NEW_IDENTIFIER).join("daten.json"), b"neu").unwrap();
        assert_eq!(migrate_roots(&wurzeln), Ok(()));
        assert!(da(&wurzeln[0], OLD_IDENTIFIER));
        assert_eq!(
            fs::read(wurzeln[0].join(NEW_IDENTIFIER).join("daten.json")).unwrap(),
            b"neu"
        );
    }

    #[test]
    fn die_meldung_sagt_was_zu_tun_ist() {
        for deutsch in [true, false] {
            for h in [
                Hindernis::Umgeleitet,
                Hindernis::NichtPruefbar,
                Hindernis::Benutzt,
            ] {
                let text = meldung(&[(PathBuf::from("Wurzel-A"), h)], deutsch);
                for teil in ["Wurzel-A", OLD_IDENTIFIER, NEW_IDENTIFIER] {
                    assert!(text.contains(teil), "{text}");
                }
            }
        }
    }

    /// Verweis auf einen Ordner. Windows: Junction, dafür braucht es keine besonderen Rechte.
    fn umleiten(ziel: &Path, verweis: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(ziel, verweis).unwrap();
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([verweis, ziel])
            .output()
            .unwrap()
            .status
            .success());
    }

    #[test]
    fn umgeleitet_heisst_stopp_fuer_beide_ordner() {
        let ort = Ort::neu();
        let wurzeln = ort.wurzeln();
        let ziel = ort.basis.join("anderswo");
        altbestand(&wurzeln[0]);
        fs::create_dir(&ziel).unwrap();
        fs::write(ziel.join("daten.json"), b"{}").unwrap();
        umleiten(&ziel, &wurzeln[1].join(OLD_IDENTIFIER));
        let stopp = Err(vec![(wurzeln[1].clone(), Hindernis::Umgeleitet)]);
        // Auch beim zweiten Versuch: Es ist nichts verschoben und nichts angelegt.
        for _ in 0..2 {
            assert_eq!(migrate_roots(&wurzeln), stopp);
            for w in &wurzeln {
                assert!(da(w, OLD_IDENTIFIER) && !da(w, NEW_IDENTIFIER));
            }
        }
        // Von Hand umbenannt, wie es die Meldung sagt: Die App startet mit den alten Daten.
        fs::rename(
            wurzeln[1].join(OLD_IDENTIFIER),
            wurzeln[1].join(NEW_IDENTIFIER),
        )
        .unwrap();
        assert_eq!(migrate_roots(&wurzeln), Ok(()));
        assert!(wurzeln
            .iter()
            .all(|w| w.join(NEW_IDENTIFIER).join("daten.json").exists()));
    }

    #[test]
    fn eine_umgeleitete_wurzel_haelt_nur_ungeklaerten_altbestand_auf() {
        let ort = Ort::neu();
        let echt = ort.basis.join("echt");
        let verweis = ort.basis.join("verweis");
        fs::create_dir(&echt).unwrap();
        umleiten(&echt, &verweis);
        let wurzeln = [verweis.clone()];
        // Neuinstallation auf umgeleitetem Profil.
        assert_eq!(migrate_roots(&wurzeln), Ok(()));
        altbestand(&echt);
        assert_eq!(
            migrate_roots(&wurzeln),
            Err(vec![(verweis.clone(), Hindernis::Umgeleitet)])
        );
        // Schon umgezogen.
        fs::create_dir(echt.join(NEW_IDENTIFIER)).unwrap();
        assert_eq!(migrate_roots(&wurzeln), Ok(()));
        // Das Ziel ist nicht erreichbar: Dann ist auch nicht bekannt, ob es alte Daten gibt.
        fs::rename(&echt, ort.basis.join("abgehaengt")).unwrap();
        assert_eq!(
            migrate_roots(&wurzeln),
            Err(vec![(verweis, Hindernis::NichtPruefbar)])
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_ein_geoeffneter_alter_ordner_stoppt_bis_er_frei_ist() {
        use std::os::windows::fs::OpenOptionsExt;
        let ort = Ort::neu();
        let wurzeln = ort.wurzeln();
        altbestand(&wurzeln[0]);
        let offen = fs::File::options()
            .read(true)
            .share_mode(0)
            .open(wurzeln[0].join(OLD_IDENTIFIER).join("daten.json"))
            .unwrap();
        assert_eq!(
            migrate_roots(&wurzeln),
            Err(vec![(wurzeln[0].clone(), Hindernis::Benutzt)])
        );
        drop(offen);
        assert_eq!(migrate_roots(&wurzeln), Ok(()));
        assert!(wurzeln[0].join(NEW_IDENTIFIER).join("daten.json").exists());
    }
}
