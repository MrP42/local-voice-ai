use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Instant;

use serde_json::Value;

use super::{auswertung, AboNutzung, Cli};
use crate::managers::llm::{cli, cli_netz};
use crate::process_guard::{self, ProcessGuard};

const INITIALISIEREN: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"local-voice","version":"1"}}}"#;
const INITIALISIERT: &str = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#;
const LIMITS: &str = r#"{"jsonrpc":"2.0","id":2,"method":"account/rateLimits/read","params":{}}"#;

pub(super) fn abfragen(cli: Cli, ende: Instant) -> AboNutzung {
    match starten(cli, ende) {
        Ok(wert) => wert,
        Err(status) => AboNutzung::neu(cli, status),
    }
}

fn starten(cli: Cli, ende: Instant) -> Result<AboNutzung, &'static str> {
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
    if Instant::now() >= ende {
        return Err("nicht_verfuegbar");
    }
    let mut kind = cmd.spawn().map_err(|_| "fehlt")?;
    let job =
        ProcessGuard::attach_suspended(&mut kind, None, 100).map_err(|_| "nicht_verfuegbar")?;

    // Auch ein blockierter Schreibzugriff oder eine offene Pipe eines Enkels
    // darf die Frist nicht verlaengern. Der Besitzer des Kindes wartet nur
    // auf die ausgewertete Antwort und beendet den Baum auf jedem Ausgang.
    let (sender, empfaenger) = mpsc::channel();
    let stdin = kind.stdin.take();
    let stdout = kind.stdout.take();
    let leser = std::thread::Builder::new().spawn(move || {
        let wert = stdout.and_then(|ausgabe| dialog(cli, stdin, ausgabe));
        let _ = sender.send(wert);
    });
    let wert = leser
        .ok()
        .and_then(|_| {
            empfaenger
                .recv_timeout(ende.saturating_duration_since(Instant::now()))
                .ok()
        })
        .flatten();
    #[cfg(unix)]
    cli::kill_group(&mut kind);
    process_guard::kill_tree(&mut kind, job);
    wert.ok_or("nicht_verfuegbar")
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
