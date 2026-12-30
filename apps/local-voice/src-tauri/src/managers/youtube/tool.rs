//! Erkennung eines SELBST installierten `yt-dlp` (A2, E1 „privat“).
//!
//! Die App buendelt yt-dlp nicht und laedt es nicht herunter (R1, R2). Hier wird
//! nur gefunden und die Version gezeigt: konfigurierter Pfad (Datei oder Ordner)
//! oder Suche im `PATH`. A3 darf das Programm spaeter nur benutzen, wenn der
//! Schalter „privat“ an ist UND das Tor `media.fetch` erlaubt.
//!
//! Sicherheit:
//! - Nie ueber den Namen starten: gesucht wird selbst, und zwar nur in absoluten
//!   `PATH`-Eintraegen. Windows wuerde einen blossen Namen zuerst im Arbeitsordner
//!   suchen (DLL-/EXE-Unterschiebung); der Start bekommt immer den absoluten Pfad.
//! - Nur ein Programm, dessen Dateiname mit `yt-dlp` beginnt (Windows: `.exe`,
//!   keine Skripte): ein falsch eingetragener Pfad startet nichts anderes.
//! - Feste Argumente (`--ignore-config --version`), nichts vom Nutzer; `--version`
//!   beendet yt-dlp vor jedem Netzzugriff und vor jedem Laden einer Konfigdatei.
//! - Kindprozess im Job-Objekt (`process_guard`: RAM-Deckel 1 GB, CPU-Deckel,
//!   niedrige Prioritaet, KILL_ON_JOB_CLOSE), Zeitlimit, Ausgabe begrenzt.
//! - Die Ausgabe muss genau eine Versionszeile sein (`2026.09.01`); alles andere
//!   heisst „kein yt-dlp“.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::run::{self, RunEnd, RunOpts};

use serde::Serialize;
use specta::Type;

#[cfg(test)]
mod tests;

/// Wie lange `--version` hoechstens dauern darf. PyInstaller-Programme entpacken
/// beim ersten Start in einen Temp-Ordner; Virenscanner bremsen zusaetzlich.
pub const VERSION_TIMEOUT: Duration = Duration::from_secs(15);
/// Mehr Ausgabe wird gelesen und verworfen.
pub const MAX_OUTPUT_BYTES: usize = 4096;

/// Was bei der Erkennung schiefgehen kann; `code()` ist der Text fuer die Oberflaeche.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolError {
    LocalOnly,
    NotFound,
    NotAbsolute,
    BadName,
    Timeout,
    /// Beendet mit einem Fehlercode.
    Failed(i32),
    StartFailed(String),
    /// Lief, antwortete aber nicht mit einer Versionszeile.
    NotYtdlp,
}

impl ToolError {
    pub fn code(&self) -> &'static str {
        match self {
            ToolError::LocalOnly => super::BLOCKED,
            ToolError::NotFound => "not_found",
            ToolError::NotAbsolute => "not_absolute",
            ToolError::BadName => "bad_name",
            ToolError::Timeout => "timeout",
            ToolError::Failed(_) => "failed",
            ToolError::StartFailed(_) => "start_failed",
            ToolError::NotYtdlp => "not_ytdlp",
        }
    }
}

/// Ergebnis der Erkennung fuer die Oberflaeche.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
pub struct ToolStatus {
    pub found: bool,
    /// Der geprueft Pfad (auch wenn es misslang, zur Anzeige).
    pub path: Option<String>,
    pub version: Option<String>,
    /// `configured` oder `path`.
    pub source: Option<String>,
    /// Code eines Fehlers (siehe `ToolError::code`), sonst `None`.
    pub error: Option<String>,
}

impl ToolStatus {
    fn failed(path: Option<&Path>, source: Option<&str>, error: &ToolError) -> Self {
        Self {
            found: false,
            path: path.map(|p| p.display().to_string()),
            version: None,
            source: source.map(str::to_string),
            error: Some(error.code().to_string()),
        }
    }
}

/// `2026.09.01` oder `2026.09.01.232345` (Nightly), genau eine Zeile.
pub fn parse_version(output: &str) -> Option<String> {
    let text = output.trim_start_matches('\u{feff}').trim();
    if text.is_empty() || text.lines().count() != 1 {
        return None;
    }
    let ok = {
        let mut parts = text.split('.');
        let date_ok = matches!(
            (parts.next(), parts.next(), parts.next()),
            (Some(y), Some(m), Some(d))
                if y.len() == 4 && m.len() == 2 && d.len() == 2
                    && [y, m, d].iter().all(|p| p.bytes().all(|b| b.is_ascii_digit()))
        );
        let build_ok = match parts.next() {
            None => true,
            Some(b) => !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()),
        };
        date_ok && build_ok && parts.next().is_none()
    };
    ok.then(|| text.to_string())
}

/// Sieht der Dateiname nach yt-dlp aus (siehe Moduldoku)?
pub fn plausible_name(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(OsStr::to_str) else {
        return false;
    };
    if !stem.to_ascii_lowercase().starts_with("yt-dlp") {
        return false;
    }
    if cfg!(windows) {
        path.extension()
            .and_then(OsStr::to_str)
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    } else {
        true
    }
}

fn tool_file_name() -> &'static str {
    if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

/// Erstes `yt-dlp` in einem ABSOLUTEN Eintrag von `path_var`. Relative Eintraege
/// (auch `.`) zaehlen nie.
pub fn find_in_path(path_var: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path_var)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(tool_file_name()))
        .find(|candidate| candidate.is_file())
}

/// Erkennung mit untergeschobenem Start (`run` liefert die Ausgabe von
/// `--version`). Reihenfolge: konfigurierter Pfad (gewinnt), sonst `PATH`.
pub fn detect_with(
    configured: Option<&str>,
    path_var: Option<&OsStr>,
    run: impl Fn(&Path) -> Result<String, ToolError>,
) -> ToolStatus {
    let probe = |exe: &Path, source: &str| match run(exe) {
        Ok(out) => match parse_version(&out) {
            Some(version) => ToolStatus {
                found: true,
                path: Some(exe.display().to_string()),
                version: Some(version),
                source: Some(source.to_string()),
                error: None,
            },
            None => ToolStatus::failed(Some(exe), Some(source), &ToolError::NotYtdlp),
        },
        Err(e) => ToolStatus::failed(Some(exe), Some(source), &e),
    };

    let configured = configured.map(str::trim).filter(|c| !c.is_empty());
    if let Some(value) = configured {
        let given = PathBuf::from(value);
        let fail = |e: ToolError| ToolStatus::failed(Some(&given), Some("configured"), &e);
        if !given.is_absolute() {
            return fail(ToolError::NotAbsolute);
        }
        if !given.exists() {
            return fail(ToolError::NotFound);
        }
        let exe = if given.is_dir() {
            let inside = given.join(tool_file_name());
            if !inside.is_file() {
                return fail(ToolError::NotFound);
            }
            inside
        } else {
            given.clone()
        };
        if !plausible_name(&exe) {
            return fail(ToolError::BadName);
        }
        return probe(&exe, "configured");
    }
    match path_var.and_then(find_in_path) {
        Some(exe) => probe(&exe, "path"),
        None => ToolStatus::failed(None, None, &ToolError::NotFound),
    }
}

/// Erkennung mit dem echten `PATH` und dem echten Start.
pub fn detect(configured: Option<&str>) -> ToolStatus {
    if super::profilstand().is_none() {
        return ToolStatus::failed(None, None, &ToolError::LocalOnly);
    }
    detect_with(configured, std::env::var_os("PATH").as_deref(), |exe| {
        run_version(exe, VERSION_TIMEOUT)
    })
}

/// Startet die Versionsprobe über denselben Prozessschutz.
pub fn run_version(exe: &Path, timeout: Duration) -> Result<String, ToolError> {
    if !exe.is_file() {
        return Err(ToolError::NotFound);
    }
    let end = run::run(
        exe,
        &["--ignore-config".into(), "--version".into()],
        &RunOpts {
            timeout,
            max_stdout: MAX_OUTPUT_BYTES,
            cancel: None,
            cwd: None,
        },
    )
    .map_err(ToolError::StartFailed)?;
    match end {
        RunEnd::Finished {
            code: 0, stdout, ..
        } => Ok(String::from_utf8_lossy(&stdout).into_owned()),
        RunEnd::Finished { code, .. } => Err(ToolError::Failed(code)),
        RunEnd::TimedOut | RunEnd::Cancelled => Err(ToolError::Timeout),
        RunEnd::LocalOnly => Err(ToolError::LocalOnly),
    }
}
