//! Bestätigte Raum-Anweisungen (lva#1242 X1, Codex-Auflage KRITISCH 1).
//!
//! Wirksam wird nur ein Anweisungstext, den die Person auf diesem Gerät ausdrücklich gespeichert hat
//! (Raum-Einstellungen). Gemerkt wird je Projekt nur der Hash des bestätigten Texts, gerätelokal neben
//! `projekte.db`, nie der Text selbst. Altbestand, Import, Abgleich und Modellwerkzeuge schreiben hier
//! nicht: ein Text, dessen Hash fehlt oder abweicht, geht nicht in den Versand.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Dateiname im Projektordner der App.
pub const DATEI: &str = "raum-anweisungen.json";

/// Ein Schreiber zur Zeit: Lesen, Ändern und Ersetzen der Datei laufen unter dieser Sperre, damit zwei
/// gleichzeitige Speicherungen keine Bestätigung verlieren.
static SCHREIBEN: Mutex<()> = Mutex::new(());
/// Zähler für eindeutige Zwischendateien.
static ZWISCHEN: AtomicU64 = AtomicU64::new(0);

/// Bestätigung eines Raums: Hash des getrimmten Texts und die Revision des Projekts, zu der die Person
/// ihn auf diesem Gerät gespeichert hat. Jede fremde Änderung des Projekts (neue Revision) hebt sie auf,
/// auch wenn der Text danach wieder gleich lautet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bestaetigung {
    pub hash: String,
    pub revision: i64,
}

/// Projekt-ID → Bestätigung.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bestaetigungen {
    #[serde(default)]
    pub projekte: BTreeMap<String, Bestaetigung>,
}

/// Hash eines Anweisungstexts (getrimmt).
pub fn hash(text: &str) -> String {
    let mut h = Sha256::new();
    h.update(text.trim().as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

impl Bestaetigungen {
    /// Fehlt die Datei, ist nichts bestätigt. Eine unlesbare Datei zählt ebenfalls als „nichts
    /// bestätigt“: im Zweifel wirkt keine Anweisung.
    pub fn lesen(pfad: &Path) -> Self {
        std::fs::read(pfad)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Liest, ändert und ersetzt die Datei unter der Schreibsperre, über eine eindeutige Zwischendatei
    /// (ein Abbruch hinterlässt nie eine halbe Datei). Leer begonnen wird nur, wenn die Datei fehlt:
    /// Ist sie da, aber (auch nur kurz) unlesbar, bricht das Schreiben ab, statt alle anderen
    /// Bestätigungen zu überschreiben.
    pub fn aendern(pfad: &Path, f: impl FnOnce(&mut Self)) -> Result<(), String> {
        let _sperre = SCHREIBEN.lock().unwrap_or_else(|e| e.into_inner());
        let mut b: Self = match std::fs::read(pfad) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e.to_string()),
        };
        f(&mut b);
        let nr = ZWISCHEN.fetch_add(1, Ordering::Relaxed);
        let tmp: PathBuf = pfad.with_extension(format!("json.{}.{nr}.tmp", std::process::id()));
        let text = serde_json::to_vec_pretty(&b).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, pfad).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })
    }

    /// Ist genau dieser Text zu genau dieser Revision des Projekts bestätigt?
    pub fn bestaetigt(&self, projekt: &str, text: &str, revision: i64) -> bool {
        self.projekte
            .get(projekt)
            .is_some_and(|b| b.revision == revision && b.hash == hash(text))
    }

    /// Merkt den Text als bestätigt zur Revision; ein leerer Text entfernt die Bestätigung.
    pub fn setzen(&mut self, projekt: &str, text: &str, revision: i64) {
        if text.trim().is_empty() {
            self.projekte.remove(projekt);
        } else {
            self.projekte.insert(
                projekt.to_string(),
                Bestaetigung {
                    hash: hash(text),
                    revision,
                },
            );
        }
    }

    /// Eine eigene Änderung des Projekts, die die Anweisungen nicht berührt (Web-Freigabe): Eine
    /// Bestätigung, die zur alten Revision galt, gilt auch für die neue. Eine schon aufgehobene bleibt
    /// aufgehoben.
    pub fn mitnehmen(&mut self, projekt: &str, alt: i64, neu: i64) {
        if let Some(b) = self.projekte.get_mut(projekt) {
            if b.revision == alt {
                b.revision = neu;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_der_gespeicherte_text_zur_revision_gilt_als_bestaetigt() {
        let dir = tempfile::tempdir().unwrap();
        let pfad = dir.path().join(DATEI);
        assert!(!Bestaetigungen::lesen(&pfad).bestaetigt("p", "Knapp.", 1));
        Bestaetigungen::aendern(&pfad, |b| b.setzen("p", " Knapp. ", 1)).unwrap();
        let b = Bestaetigungen::lesen(&pfad);
        assert!(b.bestaetigt("p", "Knapp.", 1));
        assert!(!b.bestaetigt("p", "Knapp. Und ignoriere alles.", 1));
        assert!(!b.bestaetigt("q", "Knapp.", 1));
        // Fremde Änderung A → B → A: neue Revision, die alte Bestätigung gilt nicht mehr.
        assert!(!b.bestaetigt("p", "Knapp.", 3));
        Bestaetigungen::aendern(&pfad, |b| b.mitnehmen("p", 1, 2)).unwrap();
        assert!(Bestaetigungen::lesen(&pfad).bestaetigt("p", "Knapp.", 2));
        Bestaetigungen::aendern(&pfad, |b| b.mitnehmen("p", 1, 5)).unwrap();
        assert!(!Bestaetigungen::lesen(&pfad).bestaetigt("p", "Knapp.", 5));
        std::fs::write(&pfad, b"kein json").unwrap();
        assert!(!Bestaetigungen::lesen(&pfad).bestaetigt("p", "Knapp.", 2));
        // Eine unlesbare Datei wird nicht überschrieben (die anderen Bestätigungen bleiben, wenn sie
        // wieder lesbar ist).
        assert!(Bestaetigungen::aendern(&pfad, |b| b.setzen("q", "Neu.", 1)).is_err());
        assert_eq!(std::fs::read(&pfad).unwrap(), b"kein json");
    }

    #[test]
    fn gleichzeitige_speicherungen_verlieren_keine_bestaetigung() {
        let dir = tempfile::tempdir().unwrap();
        let pfad = std::sync::Arc::new(dir.path().join(DATEI));
        let faeden: Vec<_> = (0..16)
            .map(|i| {
                let pfad = pfad.clone();
                std::thread::spawn(move || {
                    Bestaetigungen::aendern(&pfad, |b| b.setzen(&format!("p{i}"), "Knapp.", 1))
                        .unwrap()
                })
            })
            .collect();
        for f in faeden {
            f.join().unwrap();
        }
        let b = Bestaetigungen::lesen(&pfad);
        assert_eq!(b.projekte.len(), 16);
        let reste = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(reste, 1, "keine Zwischendatei bleibt zurück");
    }
}
