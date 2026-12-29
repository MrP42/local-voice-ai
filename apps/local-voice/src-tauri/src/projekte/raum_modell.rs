//! Modellwahl je Raum (lva#1242 X3): eine Datei je Projekt, `projekte/<id>/modell.json`.
//!
//! Die Kennungen unter `llm_models` gelten nur auf diesem Gerät, darum liegt die Wahl beim Gerät und
//! nicht im Projektverzeichnis der Suite. Ein Projekt ohne Datei nutzt den Standard der App; es gibt
//! keine Migration. Beim Löschen des Projekts geht die Datei mit dem Projektordner in den Papierkorb.
//!
//! - Schreiben erst in eine Zwischendatei, dann atomar umbenennen: Ein Abbruch lässt den alten Stand.
//! - Eine nicht lesbare Datei wird nie still als „keine Wahl“ behandelt: Das Tor sendet dann nichts.
//!   Wählt die Person neu, wird die kaputte Datei beiseitegelegt, nie gelöscht.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub const DATEI: &str = "modell.json";
const VERSION: u32 = 1;
/// Mehr steht nie in dieser Datei; alles Größere gilt als beschädigt.
const MAX_BYTES: u64 = 64 * 1024;

/// Die am Raum gespeicherte Wahl.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wahl {
    /// Kennung aus `llm_models`.
    pub modell: String,
    /// Eigene Denktiefe des Raums; `None` wie bei der Wahl in den Einstellungen.
    #[serde(default)]
    pub effort: Option<String>,
    /// Name beim Speichern, damit der Hinweis „nicht mehr vorhanden“ ihn nennen kann.
    #[serde(default)]
    pub remote_id: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Serialize, Deserialize)]
struct Inhalt {
    version: u32,
    #[serde(flatten)]
    wahl: Wahl,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gespeichert {
    /// Keine eigene Wahl: Es gilt der Standard der App.
    Keine,
    Wahl(Wahl),
    /// Datei vorhanden, aber nicht lesbar (beschädigt, neuere Version oder Lesefehler).
    Unlesbar,
}

enum Roh {
    Fehlt,
    Wahl(Wahl),
    Defekt,
    Gesperrt(io::Error),
}

fn roh(pfad: &Path) -> Roh {
    let meta = match fs::symlink_metadata(pfad) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Roh::Fehlt,
        Err(e) => return Roh::Gesperrt(e),
    };
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Roh::Defekt;
    }
    match fs::read(pfad) {
        Ok(bytes) => match serde_json::from_slice::<Inhalt>(&bytes) {
            Ok(i) if i.version == VERSION && !i.wahl.modell.trim().is_empty() => Roh::Wahl(i.wahl),
            _ => Roh::Defekt,
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Roh::Fehlt,
        Err(e) => Roh::Gesperrt(e),
    }
}

/// Liest die Wahl aus dem Projektordner.
pub fn lesen(ordner: &Path) -> Gespeichert {
    match roh(&ordner.join(DATEI)) {
        Roh::Fehlt => Gespeichert::Keine,
        Roh::Wahl(w) => Gespeichert::Wahl(w),
        Roh::Defekt | Roh::Gesperrt(_) => Gespeichert::Unlesbar,
    }
}

/// Speichert die Wahl (`None`: Standard der App). Bei jedem Fehler bleibt der bisherige Stand.
pub fn speichern(ordner: &Path, wahl: Option<&Wahl>) -> io::Result<()> {
    static SCHREIBEN: Mutex<()> = Mutex::new(());
    static ZAEHLER: AtomicU64 = AtomicU64::new(0);
    let _g = SCHREIBEN.lock().unwrap_or_else(|e| e.into_inner());
    let pfad = ordner.join(DATEI);
    let nr = ZAEHLER.fetch_add(1, Ordering::Relaxed);
    let zeit = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    match roh(&pfad) {
        // Nicht lesbar heißt nicht kaputt (Rechte, Datenträger): nichts anfassen.
        Roh::Gesperrt(e) => return Err(e),
        Roh::Defekt => fs::rename(&pfad, ordner.join(format!("{DATEI}.defekt-{zeit}-{nr}")))?,
        Roh::Fehlt | Roh::Wahl(_) => {}
    }
    let Some(wahl) = wahl else {
        return match fs::remove_file(&pfad) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    let bytes = serde_json::to_vec_pretty(&Inhalt {
        version: VERSION,
        wahl: wahl.clone(),
    })?;
    fs::create_dir_all(ordner)?;
    let zwischen = ordner.join(format!(".{DATEI}.{}-{nr}.tmp", std::process::id()));
    let ergebnis = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&zwischen)
        .and_then(|mut f| {
            f.write_all(&bytes)?;
            f.sync_all()
        })
        .and_then(|()| fs::rename(&zwischen, &pfad));
    if ergebnis.is_err() {
        let _ = fs::remove_file(&zwischen);
    }
    ergebnis
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wahl(modell: &str) -> Wahl {
        Wahl {
            modell: modell.into(),
            effort: Some("low".into()),
            remote_id: "sonnet".into(),
            label: "Claude Sonnet".into(),
        }
    }

    fn namen(dir: &Path) -> Vec<String> {
        let mut n: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        n.sort();
        n
    }

    #[test]
    fn ohne_datei_gilt_der_standard_auch_ohne_ordner() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(lesen(d.path()), Gespeichert::Keine);
        assert_eq!(lesen(&d.path().join("fehlt")), Gespeichert::Keine);
    }

    #[test]
    fn speichern_ersetzen_und_zuruecksetzen() {
        let d = tempfile::tempdir().unwrap();
        let ordner = d.path().join("p");
        speichern(&ordner, Some(&wahl("a"))).unwrap();
        assert_eq!(lesen(&ordner), Gespeichert::Wahl(wahl("a")));
        speichern(&ordner, Some(&wahl("b"))).unwrap();
        assert_eq!(lesen(&ordner), Gespeichert::Wahl(wahl("b")));
        speichern(&ordner, None).unwrap();
        assert_eq!(lesen(&ordner), Gespeichert::Keine);
        speichern(&ordner, None).unwrap();
        assert!(namen(&ordner).is_empty(), "keine Reste");
    }

    #[test]
    fn gleichzeitiges_speichern_hinterlaesst_immer_eine_ganze_datei() {
        let d = tempfile::tempdir().unwrap();
        std::thread::scope(|s| {
            for i in 0..8 {
                let ordner = d.path();
                s.spawn(move || {
                    for k in 0..20 {
                        speichern(ordner, Some(&wahl(&format!("m-{i}-{k}")))).unwrap();
                        assert!(matches!(lesen(ordner), Gespeichert::Wahl(_)));
                    }
                });
            }
        });
        assert_eq!(namen(d.path()), [DATEI]);
    }

    #[test]
    fn rest_einer_abgebrochenen_schreibung_aendert_nichts() {
        let d = tempfile::tempdir().unwrap();
        speichern(d.path(), Some(&wahl("a"))).unwrap();
        fs::write(d.path().join(".modell.json.1-0.tmp"), b"{\"vers").unwrap();
        assert_eq!(lesen(d.path()), Gespeichert::Wahl(wahl("a")));
        speichern(d.path(), Some(&wahl("b"))).unwrap();
        assert_eq!(lesen(d.path()), Gespeichert::Wahl(wahl("b")));
    }

    #[test]
    fn schreibfehler_meldet_sich_und_laesst_nichts_halbes() {
        let d = tempfile::tempdir().unwrap();
        // Der Ordner des Projekts ist eine Datei: Anlegen und Schreiben scheitern.
        let ordner = d.path().join("p");
        fs::write(&ordner, b"x").unwrap();
        assert!(speichern(&ordner, Some(&wahl("a"))).is_err());
        assert_eq!(fs::read(&ordner).unwrap(), b"x");
    }

    #[test]
    fn kaputte_datei_ist_unlesbar_und_wird_erst_bei_neuer_wahl_beiseitegelegt() {
        for inhalt in [
            &b"{\"version\":1,\"mod"[..],
            b"",
            b"{\"version\":2,\"modell\":\"a\"}",
            b"{\"version\":1,\"modell\":\"  \"}",
        ] {
            let d = tempfile::tempdir().unwrap();
            fs::write(d.path().join(DATEI), inhalt).unwrap();
            assert_eq!(lesen(d.path()), Gespeichert::Unlesbar);
            // Lesen allein ändert nichts.
            assert_eq!(fs::read(d.path().join(DATEI)).unwrap(), inhalt);
            speichern(d.path(), Some(&wahl("b"))).unwrap();
            assert_eq!(lesen(d.path()), Gespeichert::Wahl(wahl("b")));
            let alt = namen(d.path())
                .into_iter()
                .find(|n| n.starts_with("modell.json.defekt-"))
                .expect("kaputte Datei bleibt erhalten");
            assert_eq!(fs::read(d.path().join(alt)).unwrap(), inhalt);
        }
    }

    #[test]
    fn zuruecksetzen_bewahrt_eine_kaputte_datei() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(DATEI), b"kaputt").unwrap();
        speichern(d.path(), None).unwrap();
        assert_eq!(lesen(d.path()), Gespeichert::Keine);
        assert_eq!(namen(d.path()).len(), 1);
        assert!(namen(d.path())[0].starts_with("modell.json.defekt-"));
    }
}
