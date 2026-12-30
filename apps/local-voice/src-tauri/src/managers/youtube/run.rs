//! Ein Lauf des selbst installierten `yt-dlp` mit Zeitlimit, Abbruch und
//! begrenzter Ausgabe (A3). Gegenstueck zu `tool::run_version`, das nur die
//! Version liest.
//!
//! Sicherheit (gleiche Regeln wie `tool`):
//! - Der Start bekommt immer den absoluten Pfad aus der Erkennung, nie einen Namen.
//! - Die Argumente baut allein dieses Modul aus validierten Teilen (Video-ID,
//!   Sprachcode); nichts Freies vom Nutzer, `--ignore-config` immer dabei.
//! - Der Kindprozess haengt unter Windows im Job-Objekt (`process_guard`: RAM-
//!   und CPU-Deckel, niedrige Prioritaet, KILL_ON_JOB_CLOSE): Zeitlimit, Stopp und
//!   App-Ende beenden auch Kinder des Programms.
//! - Arbeitsordner ist ein eigener Temp-Ordner; der Ausgabename ist relativ
//!   (`%(id)s.%(ext)s`), es entsteht nichts ausserhalb davon.
//! - Stdout und Stderr werden nebenher gelesen (kein Haengen an vollen Puffern), nur
//!   ein begrenzter Teil wird behalten.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[cfg(windows)]
const MEMORY_CAP_MB: u64 = 1024;
#[cfg(windows)]
const CPU_CAP_PERCENT: u32 = 50;
/// Wie lange nach dem Ende des Prozesses auf den Rest der Ausgabe gewartet wird.
const DRAIN_GRACE: Duration = Duration::from_secs(2);
/// Behaltene Fehlerausgabe (Ende), fuer die Einordnung des Fehlers.
const STDERR_KEEP: usize = 4096;

pub struct RunOpts<'a> {
    pub timeout: Duration,
    /// Mehr Standardausgabe wird gelesen und verworfen.
    pub max_stdout: usize,
    pub cancel: Option<&'a AtomicBool>,
    /// Arbeitsordner des Prozesses (der Temp-Ordner dieses Laufs).
    pub cwd: Option<&'a Path>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RunEnd {
    Finished {
        /// `-1`, wenn das Betriebssystem keinen Code nennt.
        code: i32,
        stdout: Vec<u8>,
        stderr_tail: String,
    },
    LocalOnly,
    TimedOut,
    Cancelled,
}

fn read_limited(mut pipe: impl Read, keep: usize, tail: bool) -> Vec<u8> {
    let mut kept: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    while let Ok(n) = pipe.read(&mut buf) {
        if n == 0 {
            break;
        }
        kept.extend_from_slice(&buf[..n]);
        if kept.len() > keep {
            if tail {
                let cut = kept.len() - keep;
                kept.drain(..cut);
            } else {
                kept.truncate(keep);
            }
        }
    }
    kept
}

/// Startet `exe args...` (siehe Moduldoku). `Err` nur, wenn der Start selbst
/// scheitert (Art des Fehlers, ohne Pfad).
pub fn run(exe: &Path, args: &[String], opts: &RunOpts<'_>) -> Result<RunEnd, String> {
    if opts.cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return Ok(RunEnd::Cancelled);
    }
    if !exe.is_file() {
        return Err("not_found".to_string());
    }
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = opts.cwd {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | crate::process_guard::CREATE_SUSPENDED);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    // Profiländerungen und den Start mit der vorhandenen Einstellungssperre
    // ordnen. Weder beim Warten auf das Kind noch beim Aufräumen halten.
    let sperre = crate::app_context::berechtigung::global().sperren_wenn_noetig();
    let Some(stand) = super::profilstand() else {
        return Ok(RunEnd::LocalOnly);
    };
    let mut child = cmd.spawn().map_err(|e| e.kind().to_string())?;
    #[cfg(windows)]
    let job = crate::process_guard::ProcessGuard::attach_suspended(
        &mut child,
        Some(MEMORY_CAP_MB),
        CPU_CAP_PERCENT,
    )?;
    #[cfg(not(windows))]
    let job: Option<crate::process_guard::ProcessGuard> = None;

    drop(sperre);
    let (out_tx, out_rx) = mpsc::channel::<Vec<u8>>();
    if let Some(stdout) = child.stdout.take() {
        let keep = opts.max_stdout;
        std::thread::spawn(move || {
            let _ = out_tx.send(read_limited(stdout, keep, false));
        });
    } else {
        drop(out_tx);
    }
    let (err_tx, err_rx) = mpsc::channel::<Vec<u8>>();
    if let Some(stderr) = child.stderr.take() {
        std::thread::spawn(move || {
            let _ = err_tx.send(read_limited(stderr, STDERR_KEEP, true));
        });
    } else {
        drop(err_tx);
    }

    let deadline = Instant::now() + opts.timeout;
    let stop_child = |child: &mut std::process::Child, job: Option<_>| {
        #[cfg(unix)]
        crate::ablage::textlauf::gruppe_beenden(child.id());
        crate::process_guard::kill_tree(child, job);
    };
    let mut next_check = Instant::now();
    let status = loop {
        if Instant::now() >= next_check {
            if super::profilstand() != Some(stand) {
                stop_child(&mut child, job);
                return Ok(RunEnd::LocalOnly);
            }
            next_check = Instant::now() + Duration::from_millis(100);
        }
        // Unix: Die Gruppe beenden, solange der Leiter die Kennung noch hält.
        match crate::ablage::textlauf::kind_pruefen(&mut child) {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if opts.cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                    stop_child(&mut child, job);
                    return Ok(RunEnd::Cancelled);
                }
                if Instant::now() >= deadline {
                    stop_child(&mut child, job);
                    return Ok(RunEnd::TimedOut);
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                stop_child(&mut child, job);
                return Err(e.kind().to_string());
            }
        }
    };
    // Der Job bleibt bis zum Ende der Ausgabe unter Profilkontrolle.
    let mut stdout = None;
    let mut stderr = None;
    let drain_deadline = Instant::now() + DRAIN_GRACE;
    while stdout.is_none() || stderr.is_none() {
        if super::profilstand() != Some(stand) {
            drop(job);
            return Ok(RunEnd::LocalOnly);
        }
        if Instant::now() >= drain_deadline {
            break;
        }
        if stdout.is_none() {
            stdout = out_rx.try_recv().ok();
        }
        if stderr.is_none() {
            stderr = err_rx.try_recv().ok();
        }
        if stdout.is_none() || stderr.is_none() {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    drop(job);
    if super::profilstand() != Some(stand) {
        return Ok(RunEnd::LocalOnly);
    }
    let stdout = stdout.unwrap_or_else(|| out_rx.recv_timeout(DRAIN_GRACE).unwrap_or_default());
    let stderr = stderr.unwrap_or_else(|| err_rx.recv_timeout(DRAIN_GRACE).unwrap_or_default());
    if super::profilstand() != Some(stand) {
        return Ok(RunEnd::LocalOnly);
    }
    Ok(RunEnd::Finished {
        code: status.code().unwrap_or(-1),
        stdout,
        stderr_tail: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

#[cfg(all(test, unix))]
#[test]
fn yt_dlp_beendet_enkel_mit_geerbter_ausgabe() {
    let dir = tempfile::tempdir().unwrap();
    let profil = dir.path().join("profil.json");
    std::fs::write(&profil, r#"{"settings":{"compliance_profile":"eu"}}"#).unwrap();
    crate::projekte::versandschutz::testprofil(&profil);
    let opts = RunOpts {
        timeout: Duration::from_secs(30),
        max_stdout: 100,
        cancel: None,
        cwd: Some(dir.path()),
    };
    // Der Leser liefert den Marker erst bei EOF, also nach dem Ende des Enkels.
    let args = ["-c".into(), "sleep 30 & printf bereit; exit 0".into()];
    let result = run(Path::new("/bin/sh"), &args, &opts).unwrap();
    assert_eq!(
        result,
        RunEnd::Finished {
            code: 0,
            stdout: b"bereit".to_vec(),
            stderr_tail: String::new(),
        }
    );
}
