use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{auswertung, AboNutzung, Cli};
use crate::managers::llm::{cli, cli_netz};
use crate::process_guard::{self, Prozessregister};

const INITIALISIEREN: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"local-voice","version":"1"}}}"#;
const INITIALISIERT: &str = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#;
const LIMITS: &str = r#"{"jsonrpc":"2.0","id":2,"method":"account/rateLimits/read","params":{}}"#;

static PROZESSE: once_cell::sync::Lazy<Prozessregister> =
    once_cell::sync::Lazy::new(Prozessregister::default);

pub(crate) fn beenden() {
    PROZESSE.beenden();
}

pub(super) fn beendet() -> bool {
    PROZESSE.beendet()
}

pub(crate) fn abfragen(
    cli: Cli,
    ende: Instant,
    abbruch: &dyn Fn() -> bool,
    pruefen: &dyn Fn() -> Result<(), &'static str>,
) -> super::Ergebnis {
    match starten(cli, ende, abbruch, pruefen) {
        Err("nur_lokal") => Err("nur_lokal"),
        Err("keine_aktive_cli_verbindung") => Err("keine_aktive_cli_verbindung"),
        Err(status) => Ok(AboNutzung::neu(cli, status)),
        Ok(wert) => Ok(wert),
    }
}

fn starten(
    cli: Cli,
    ende: Instant,
    abbruch: &dyn Fn() -> bool,
    pruefen: &dyn Fn() -> Result<(), &'static str>,
) -> super::Ergebnis {
    let binary = cli::locate(cli).ok_or("fehlt")?;
    let (programm, prefix) = cli::launcher(&binary);
    cli::check_cli_program(programm.as_os_str()).map_err(|_| "fehlt")?;
    let ordner = tempfile::Builder::new()
        .prefix("local-voice-abo-")
        .tempdir()
        .map_err(|_| "nicht_verfuegbar")?;
    cli::ancestors_clean(ordner.path()).map_err(|_| "nicht_verfuegbar")?;

    let mut cmd = Command::new(programm);
    cmd.args(prefix)
        .current_dir(ordner.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for name in cli::api_key_vars(cli) {
        cmd.env_remove(name);
    }
    match cli {
        Cli::Claude => {
            cmd.args([
                "-p",
                "/usage",
                "--output-format",
                "stream-json",
                "--verbose",
                "--no-session-persistence",
            ])
            .stdin(Stdio::null());
        }
        Cli::Codex => {
            cmd.arg("app-server").stdin(Stdio::piped());
        }
    }
    cli_netz::anwenden(&mut cmd, cli);
    ausfuehren(&PROZESSE, cmd, cli, ende, abbruch, pruefen)
}

pub(crate) fn mit_startpruefung<T>(
    ende: Instant,
    abbruch: &dyn Fn() -> bool,
    pruefen: &dyn Fn() -> Result<(), &'static str>,
    start: impl FnOnce() -> Result<T, &'static str>,
) -> Result<T, &'static str> {
    pruefen()?;
    if abbruch() || Instant::now() >= ende {
        return Err("nicht_verfuegbar");
    }
    start()
}

fn ausfuehren(
    register: &Prozessregister,
    mut cmd: Command,
    cli: Cli,
    ende: Instant,
    abbruch: &dyn Fn() -> bool,
    pruefen: &dyn Fn() -> Result<(), &'static str>,
) -> super::Ergebnis {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | process_guard::CREATE_SUSPENDED);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let (_lauf, stdin, stdout) = {
        let _sperre = crate::app_context::berechtigung::global().sperren();
        register.starten(|| {
            mit_startpruefung(ende, &|| abbruch() || register.beendet(), pruefen, || {
                cmd.spawn().map_err(|_| "fehlt")
            })
        })?
    };

    // Auch ein blockierter Schreibzugriff oder eine offene Pipe eines Enkels
    // darf die Frist nicht verlaengern. Der Besitzer des Kindes wartet nur
    // auf die ausgewertete Antwort und beendet den Baum auf jedem Ausgang.
    let (sender, empfaenger) = mpsc::channel();
    let _leser = std::thread::Builder::new()
        .spawn(move || {
            let wert = stdout.and_then(|ausgabe| dialog(cli, stdin, ausgabe));
            let _ = sender.send(wert);
        })
        .map_err(|_| "nicht_verfuegbar")?;
    loop {
        let rest = ende.saturating_duration_since(Instant::now());
        if rest.is_zero() || abbruch() || register.beendet() {
            return Err("nicht_verfuegbar");
        }
        match empfaenger.recv_timeout(rest.min(Duration::from_millis(50))) {
            Ok(wert) => return wert.ok_or("nicht_verfuegbar"),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("nicht_verfuegbar"),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn dialog(cli: Cli, mut stdin: Option<impl Write>, stdout: impl Read) -> Option<AboNutzung> {
    if cli == Cli::Codex {
        writeln!(stdin.as_mut()?, "{INITIALISIEREN}").ok()?;
    }
    let mut initialisiert = false;
    for zeile in BufReader::new(stdout.take(4 * 1024 * 1024)).lines() {
        let zeile = zeile.ok()?;
        let Ok(ereignis) = serde_json::from_str::<Value>(&zeile) else {
            continue;
        };
        match cli {
            Cli::Claude => {
                if let Some(wert) = auswertung::claude(&ereignis) {
                    return Some(wert);
                }
            }
            Cli::Codex => match ereignis["id"].as_i64() {
                Some(1) if !initialisiert => {
                    if !ereignis["error"].is_null() {
                        return Some(auswertung::codex(&ereignis));
                    }
                    ereignis.get("result")?;
                    let eingabe = stdin.as_mut()?;
                    writeln!(eingabe, "{INITIALISIERT}").ok()?;
                    writeln!(eingabe, "{LIMITS}").ok()?;
                    initialisiert = true;
                }
                Some(2) if initialisiert => return Some(auswertung::codex(&ereignis)),
                _ => {}
            },
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn testkind(ordner: &std::path::Path) -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "managers::llm::abo::prozess::tests::baum_fixture",
        ])
        .env("LVA_ABO_TESTBAUM", ordner)
        .env_remove("LVA_ABO_TESTENKEL")
        .current_dir(ordner)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        cmd
    }

    #[test]
    fn baum_fixture() {
        let Some(ordner) = std::env::var_os("LVA_ABO_TESTBAUM") else {
            return;
        };
        let ordner = std::path::Path::new(&ordner);
        let enkel = std::env::var_os("LVA_ABO_TESTENKEL").is_some();
        let name = if enkel { "enkel" } else { "kind" };
        let datei = std::fs::File::create(ordner.join(name)).unwrap();
        datei.lock().unwrap();
        if !enkel {
            let _enkel = testkind(ordner)
                .env("LVA_ABO_TESTENKEL", "1")
                // Eine eigene Pipe schlösse mit dem Child-Wert, und der Enkel bräche beim Schreiben ab.
                .stdout(Stdio::inherit())
                .spawn()
                .unwrap();
        }
        std::fs::write(ordner.join(format!("{name}.bereit")), b"").unwrap();
        std::thread::sleep(Duration::from_secs(60));
        drop(datei);
    }

    fn warten(bedingung: impl Fn() -> bool) {
        // Länger als die Frist von 25 s in `baum_pruefen`, kürzer als die 60 s, nach denen das Testkind von selbst endet.
        let ende = Instant::now() + Duration::from_secs(35);
        while !bedingung() {
            assert!(Instant::now() < ende);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn baum_pruefen(abschluss: bool, abbruch: bool) {
        use std::sync::atomic::{AtomicBool, Ordering};

        let ordner = tempfile::tempdir().unwrap();
        let register = Prozessregister::default();
        let abgebrochen = AtomicBool::new(false);
        let cmd = testkind(ordner.path());
        let ende = Instant::now() + Duration::from_secs(25);
        std::thread::scope(|scope| {
            let lauf = scope.spawn(|| {
                ausfuehren(
                    &register,
                    cmd,
                    Cli::Claude,
                    ende,
                    &|| abgebrochen.load(Ordering::SeqCst),
                    &|| Ok(()),
                )
            });
            let dateien = ["kind", "enkel"].map(|name| {
                warten(|| ordner.path().join(format!("{name}.bereit")).exists());
                let datei = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(ordner.path().join(name))
                    .unwrap();
                assert!(datei.try_lock().is_err());
                datei
            });
            if abschluss {
                register.beenden();
                assert!(register.starten(|| panic!("Start nach Abschluss")).is_err());
            } else if abbruch {
                abgebrochen.store(true, Ordering::SeqCst);
            }
            for datei in dateien {
                warten(|| datei.try_lock().is_ok());
            }
            assert_eq!(lauf.join().unwrap().err(), Some("nicht_verfuegbar"));
        });
    }

    #[test]
    fn frist_beendet_prozessbaum() {
        baum_pruefen(false, false);
    }

    #[test]
    fn app_ende_beendet_prozessbaum_und_sperrt_start() {
        baum_pruefen(true, false);
    }

    #[test]
    fn abbruch_beendet_prozessbaum() {
        baum_pruefen(false, true);
    }

    #[test]
    fn codex_dialog_wartet_auf_initialisierung_und_passende_id() {
        let antworten = r#"{"id":2,"error":{"code":-32601}}
{"id":1,"result":{}}
{"method":"account/rateLimits/updated","params":{}}
{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":17}}}}
"#;
        let mut eingabe = Vec::new();
        let wert = dialog(Cli::Codex, Some(&mut eingabe), antworten.as_bytes()).unwrap();
        assert_eq!(wert.fenster[0].prozent, 17.0);
        let text = String::from_utf8(eingabe).unwrap();
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            [INITIALISIEREN, INITIALISIERT, LIMITS]
        );
    }

    #[test]
    fn claude_dialog_ueberspringt_ereignisse_ohne_bericht() {
        let antworten = r#"{"type":"system"}
{"type":"assistant","message":"42%"}
{"type":"assistant","usage_report":{"rate_limits":{"limits":[]}}}
"#;
        let wert = dialog(Cli::Claude, None::<Vec<u8>>, antworten.as_bytes()).unwrap();
        assert_eq!(wert.status, "ok");
        assert!(wert.fenster.is_empty());
    }
}
