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

#[cfg(windows)]
#[test]
fn cli_testkind() {
    let Some(pfad) = std::env::var_os("LVA_CLI_TESTKIND") else {
        return;
    };
    if std::env::var_os("LVA_CLI_LIEST_NICHT").is_some() {
        std::fs::write(pfad, b"aktiv").unwrap();
        std::thread::sleep(Duration::from_secs(30));
    } else {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes).unwrap();
        std::fs::write(pfad, bytes).unwrap();
    }
}

#[cfg(windows)]
fn testkind(pfad: &Path) -> Command {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    // PATH und SystemRoot braucht das Testprogramm selbst, sonst fehlt ihm transcribe.dll.
    cmd.env_clear()
        .envs(["PATH", "SystemRoot"].into_iter().filter_map(|n| Some((n, std::env::var_os(n)?))))
        .env("LVA_CLI_TESTKIND", pfad)
        .current_dir(pfad.parent().unwrap())
        .args([
            "--exact",
            "managers::llm::cli::nur_lokal_tests::cli_testkind",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

#[cfg(windows)]
#[test]
fn wechsel_zwischen_anhalten_und_freigabe() {
    use crate::app_context::berechtigung::global;
    let profil = Profil::neu();
    profil.setzen("eu");
    let marke = profil.ordner.path().join("marke");
    let pfad = profil.ordner.path().join("profil.json");
    let (tx, rx) = std::sync::mpsc::channel();
    let (wechsel, fertig) = std::sync::mpsc::channel();
    let schreiber = std::thread::spawn(move || {
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        wechsel.send(()).unwrap();
        let _sperre = global().sperren();
        std::fs::write(pfad, r#"{"settings":{"compliance_profile":"local_only"}}"#).unwrap();
    });
    let pruefmarke = marke.clone();
    crate::process_guard::VOR_FREIGABE.with(|h| {
        h.set(Some(Box::new(move || {
            assert!(!pruefmarke.exists());
            tx.send(()).unwrap();
            fertig.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(global().von_mir_gehalten());
        })))
    });
    let out = start_und_warten(testkind(&marke), Duration::from_secs(10)).unwrap();
    schreiber.join().unwrap();
    assert!(out.status.success());
    assert!(marke.exists());
    assert_eq!(nur_lokal_pruefen(), Err(NUR_LOKAL.to_string()));
}

#[cfg(windows)]
fn versandkind(marke: &Path, liest: bool) -> std::process::Child {
    use std::os::windows::process::CommandExt;
    let mut cmd = testkind(marke);
    if !liest {
        cmd.env("LVA_CLI_LIEST_NICHT", "1");
    }
    cmd.stdin(Stdio::piped())
        .creation_flags(0x0800_0000 | crate::process_guard::CREATE_SUSPENDED)
        .spawn()
        .unwrap()
}

#[cfg(windows)]
#[test]
fn entzug_zwischen_projektpruefung_und_stdin() {
    use crate::projekte::tests_p4c::{auszug_fuer_versand, entziehen};
    use crate::projekte::versandschutz::{ONLINE_TESTS, TESTBESTAND};
    let _test = ONLINE_TESTS.blocking_lock();
    let profil = Profil::neu();
    profil.setzen("eu");
    let (e, ordner, f) = tauri::async_runtime::block_on(auszug_fuer_versand(false));
    let nachweis = f.schein.nachweis();
    let bestand = (e.dienst.clone(), e.ordner.parent().unwrap().to_owned());
    let schutz = tauri::async_runtime::block_on(
        TESTBESTAND.scope(bestand.clone(), nachweis.clone().cloud()),
    ).unwrap();
    assert!(schutz.hat_ablageschutz());
    let (entzug, mut begonnen) = entziehen(&e, ordner);
    let (start, signal) = std::sync::mpsc::channel();
    let (weiter, warten) = std::sync::mpsc::channel();
    VOR_UEBERGABE.with(|h| {
        h.set(Some(Box::new(move || {
            start.send(()).unwrap();
            warten.recv_timeout(Duration::from_secs(5)).unwrap();
        })))
    });
    let schreiber = std::thread::spawn(move || {
        signal.recv_timeout(Duration::from_secs(10)).unwrap();
        tauri::async_runtime::block_on(async {
            tokio::pin!(entzug);
            assert!(futures_util::poll!(&mut entzug).is_pending());
            assert!(matches!(
                begonnen.try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            ));
            weiter.send(()).unwrap();
            let (ergebnis, signal) = tokio::join!(entzug, begonnen);
            signal.unwrap();
            ergebnis.unwrap();
        });
    });
    let marke = profil.ordner.path().join("eingabe");
    let text = f.nachrichten.last().unwrap().text.as_bytes().to_vec();
    let out = run_mit_schutz(
        versandkind(&marke, true),
        Some(text.clone()),
        Duration::from_secs(10),
        None,
        false,
        None,
        Some(schutz),
    ).unwrap();
    schreiber.join().unwrap();
    assert!(out.status.success());
    assert_eq!(std::fs::read(marke).unwrap(), text);
    assert!(tauri::async_runtime::block_on(TESTBESTAND.scope(bestand, nachweis.cloud())).is_err());
}

#[cfg(windows)]
#[test]
fn wechsel_zwischen_freigabe_und_uebergabe() {
    use crate::projekte::versandschutz::{profil_gewechselt, Nachweis, ONLINE_TESTS};
    let _test = ONLINE_TESTS.blocking_lock();
    let profil = Profil::neu();
    profil.setzen("eu");
    let marke = profil.ordner.path().join("eingabe");
    let schutz = tauri::async_runtime::block_on(Nachweis::ohne().cloud()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let (weiter, warten) = std::sync::mpsc::channel();
    VOR_UEBERGABE.with(|h| {
        h.set(Some(Box::new(move || {
            tx.send(()).unwrap();
            warten.recv_timeout(Duration::from_secs(3)).unwrap();
        })))
    });
    let schreiber = std::thread::spawn(move || {
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        tauri::async_runtime::block_on(async {
            let wechsel = profil_gewechselt();
            tokio::pin!(wechsel);
            assert!(futures_util::poll!(&mut wechsel).is_pending());
            weiter.send(()).unwrap();
            let _guard = wechsel.await.unwrap();
            profil.setzen("local_only");
        });
        // Der Ordner muss bleiben, bis das Kind seine Datei geschrieben hat.
        profil
    });
    let out = run_mit_schutz(
        versandkind(&marke, true),
        Some(b"Text".to_vec()),
        Duration::from_secs(10),
        None,
        false,
        None,
        Some(schutz),
    )
    .unwrap();
    let _profil = schreiber.join().unwrap();
    assert!(out.status.success());
    assert_eq!(std::fs::read(marke).unwrap(), b"Text");
}

#[cfg(windows)]
#[test]
fn nichtlesendes_kind_blockiert_profilwechsel_nicht() {
    use crate::projekte::versandschutz::{profil_gewechselt, Nachweis, ONLINE_TESTS};
    let _test = ONLINE_TESTS.blocking_lock();
    let profil = Profil::neu();
    profil.setzen("eu");
    let marke = profil.ordner.path().join("aktiv");
    let schutz = tauri::async_runtime::block_on(Nachweis::ohne().cloud()).unwrap();
    let kind = versandkind(&marke, false);
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let abbruch = cancel.clone();
    let lauf = std::thread::spawn(move || {
        run_mit_schutz(
            kind,
            Some(vec![b'x'; 8 << 20]),
            Duration::from_secs(15),
            Some(&abbruch),
            false,
            None,
            Some(schutz),
        )
    });
    let frist = std::time::Instant::now() + Duration::from_secs(5);
    while !marke.exists() && std::time::Instant::now() < frist {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(marke.exists());
    tauri::async_runtime::block_on(async {
        let _guard = tokio::time::timeout(Duration::from_secs(3), profil_gewechselt())
            .await
            .unwrap()
            .unwrap();
        profil.setzen("local_only");
    });
    assert!(!lauf.is_finished());
    cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(lauf
        .join()
        .unwrap()
        .unwrap_err()
        .starts_with("cli_cancelled"));
}

/// Ein neuer Start ohne Sperre faellt hier auf, auch wenn er keinen eigenen Test hat.
#[test]
fn jeder_start_im_quelltext_laeuft_ueber_die_sperre() {
    for (datei, quelltext, erwartet) in [
        ("cli.rs", include_str!("cli.rs"), 3),
        ("preview.rs", include_str!("preview.rs"), 0),
    ] {
        let quelltext = quelltext.replace("\r\n", "\n");
        // Testmodule stehen am Dateiende.
        let ende = quelltext.rfind("mod tests {").unwrap();
        let programm = &quelltext[..ende];
        let pruefungen = if datei == "cli.rs" { 3 } else { 1 };
        assert_eq!(
            programm.matches("start_und_warten(cmd,").count(),
            pruefungen
        );
        let stellen: Vec<usize> = programm.match_indices(".spawn()").map(|(i, _)| i).collect();
        assert_eq!(stellen.len(), erwartet, "{datei}");
        for stelle in stellen {
            let davor: String = programm[..stelle].chars().rev().take(160).collect::<Vec<_>>()
                .into_iter().rev().collect();
            assert!(davor.contains("start_wenn_erlaubt("), "{datei}: {davor}");
            if davor.contains("let mut child") {
                let danach = &programm[stelle..];
                let freigabe = danach.find("::attach_suspended(").unwrap();
                assert!(freigabe < danach.find("})?;").unwrap());
            }
        }
    }
}
