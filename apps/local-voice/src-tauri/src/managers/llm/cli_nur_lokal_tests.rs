//! lva#1405: Unter „Nur lokal“ startet kein Weg ein Abo-Programm; nach dem Rueckwechsel gilt
//! alles sofort wieder.

use super::*;
use crate::managers::llm::cli_install::InstallFehler;
use crate::managers::llm::preview;

struct Profil {
    ordner: tempfile::TempDir,
}

impl Profil {
    fn neu() -> Self {
        let profil = Self { ordner: tempfile::tempdir().unwrap() };
        profil.setzen("local_only");
        crate::projekte::versandschutz::testprofil(&profil.ordner.path().join("profil.json"));
        profil
    }

    fn setzen(&self, wert: &str) {
        let roh = serde_json::json!({ "settings": { "compliance_profile": wert } });
        std::fs::write(self.ordner.path().join("profil.json"), roh.to_string()).unwrap();
    }

    /// Synthetische Programmdatei: Der Startversuch zaehlt, auch wenn das System sie ablehnt.
    fn programm(&self, name: &str) -> PathBuf {
        let pfad = self.ordner.path().join(name);
        std::fs::write(&pfad, b"MZ-synthetisch").unwrap();
        pfad
    }
}

/// Startversuche waehrend `lauf`.
fn starts(lauf: impl FnOnce()) -> u32 {
    let vorher = STARTS.with(std::cell::Cell::get);
    lauf();
    STARTS.with(std::cell::Cell::get) - vorher
}

#[test]
fn status_startet_nichts_und_kommt_nach_dem_rueckwechsel_wieder() {
    let profil = Profil::neu();
    let bin = profil.programm("claude.exe");
    for cli in [Cli::Claude, Cli::Codex] {
        assert_eq!(starts(|| {
            assert_eq!(status(cli).err().as_deref(), Some(NUR_LOKAL));
            assert_eq!(status_von(cli, &bin).err().as_deref(), Some(NUR_LOKAL));
        }), 0);
        profil.setzen("eu");
        assert_eq!(starts(|| assert!(status_von(cli, &bin).unwrap().0.installed)), 1);
        profil.setzen("local_only");
    }
}

#[test]
fn relaypruefung_und_isolationsprobe_starten_nichts() {
    let profil = Profil::neu();
    let bin = profil.programm("codex.exe");
    assert_eq!(starts(|| {
        // Mit API-Schluessel in der Umgebung ist schon vorher Schluss.
        for cli in [Cli::Claude, Cli::Codex].into_iter().filter(|c| !api_key_in_env(*c)) {
            assert_eq!(relay_ready(cli).err().as_deref(), Some(NUR_LOKAL));
        }
        assert_eq!(relay_schalter(Cli::Codex, &bin).err().as_deref(), Some(NUR_LOKAL));
        assert_eq!(codex_isolation_args(&bin, &[]).err().as_deref(), Some(NUR_LOKAL));
    }), 0);
    profil.setzen("eu");
    assert_eq!(starts(|| assert_eq!(relay_schalter(Cli::Codex, &bin), Ok(false))), 1);
    assert_eq!(starts(|| assert!(codex_isolation_args(&bin, &[]).is_err())), 1);
}

#[test]
fn versionsabfrage_startet_nichts() {
    if !preview::platform_supported() {
        return; // Dort scheitert schon das Oeffnen, eine Versionsabfrage gibt es nicht.
    }
    let profil = Profil::neu();
    let bin = profil.programm("claude.exe");
    assert_eq!(starts(|| {
        assert_eq!(preview::identity(&bin).err().as_deref(), Some(NUR_LOKAL));
    }), 0);
    profil.setzen("eu");
    assert_eq!(starts(|| assert!(preview::identity(&bin).is_err())), 1);
}

#[test]
fn anmeldung_startet_nichts() {
    let profil = Profil::neu();
    let bin = profil.programm("claude.exe");
    assert_eq!(starts(|| {
        for cli in [Cli::Claude, Cli::Codex] {
            assert_eq!(open_login(cli).err().as_deref(), Some(NUR_LOKAL));
        }
        let abbruch = crate::managers::llm::cli_install::Abbruch::default();
        let fehler = open_download_login(Cli::Claude, &bin, &abbruch).unwrap_err();
        assert_eq!(fehler, if cfg!(windows) { InstallFehler::Richtlinie } else { InstallFehler::Ungueltig });
    }), 0);
}

#[test]
fn profilwechsel_zwischen_pruefung_und_start_sperrt() {
    let profil = Profil::neu();
    profil.setzen("eu");
    assert_eq!(nur_lokal_pruefen(), Ok(()));
    profil.setzen("local_only");
    let start = start_wenn_erlaubt("gesperrt", || -> Result<(), &str> { panic!("gestartet") });
    assert_eq!(start, Err("gesperrt"));
}

/// Ein neuer Start ohne Sperre faellt hier auf, auch wenn er keinen eigenen Test hat.
#[test]
fn jeder_start_im_quelltext_laeuft_ueber_die_sperre() {
    for (datei, quelltext, erwartet) in [
        ("cli.rs", include_str!("cli.rs"), 5),
        ("preview.rs", include_str!("preview.rs"), 1),
    ] {
        let quelltext = quelltext.replace("\r\n", "\n");
        // Testmodule stehen am Dateiende.
        let ende = quelltext.rfind("mod tests {").unwrap();
        let programm = &quelltext[..ende];
        let stellen: Vec<usize> = programm.match_indices(".spawn()").map(|(i, _)| i).collect();
        assert_eq!(stellen.len(), erwartet, "{datei}");
        for stelle in stellen {
            let davor: String = programm[..stelle].chars().rev().take(160).collect::<Vec<_>>()
                .into_iter().rev().collect();
            assert!(davor.contains("start_wenn_erlaubt("), "{datei}: {davor}");
        }
    }
}
