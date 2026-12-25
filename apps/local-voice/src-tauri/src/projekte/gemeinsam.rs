//! Eine Projektliste für Gespräche, Vorlesen und den Chat auf „Start“ (lva#1211, Patrick 25.12.2026).
//!
//! „Gespräche“ zeigt Besprechungsordner (`meeting_folders`), Vorlesen und Start zeigen Suite-Projekte
//! (`projekte.db`). Der Angleich verknüpft beide Seiten über den vorhandenen Verweis
//! `meeting_folders.projekt_id` (ADR-0026), ohne Schemaänderung:
//!
//! * Ein Ordner ohne (lebenden) Verweis bekommt ein Suite-Projekt gleichen Namens. Gibt es schon ein
//!   lebendes Projekt dieses Namens, auf das kein Ordner zeigt, wird es verknüpft statt verdoppelt.
//!   Neue Projekte starten mit `PERSONAL`, der Klasse der Besprechungen: der Schutz bleibt gleich.
//! * Ein Suite-Projekt, auf das kein Ordner zeigt, bekommt einen Besprechungsordner gleichen Namens.
//! * Besprechungen werden weder verschoben noch gelöscht; der Abgleich ordnet sie nur als Verweis zu.
//!
//! Wiederholbar: Jede Seite wird je Kennung genau einmal angeglichen. Die erledigten Kennungen stehen
//! in einer kleinen Datei neben `projekte.db`. Löst jemand danach eine Verknüpfung oder löscht eine
//! Seite, legt der nächste Lauf sie nicht wieder an.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Dateiname des Merkzettels im Projektordner der App.
pub const DATEI: &str = "gemeinsame-projekte.json";

/// Bereits angeglichene Kennungen beider Seiten.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merkzettel {
    #[serde(default)]
    pub ordner: BTreeSet<String>,
    #[serde(default)]
    pub projekte: BTreeSet<String>,
}

impl Merkzettel {
    /// Liest den Merkzettel; fehlt er, ist nichts angeglichen. Ein unlesbarer Zettel ist ein Fehler:
    /// sonst würde ein Lauf gelöste Verknüpfungen wieder anlegen.
    pub fn lesen(pfad: &Path) -> Result<Self, String> {
        match std::fs::read(pfad) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Schreibt über eine Zwischendatei, damit ein Abbruch nie einen halben Zettel hinterlässt.
    pub fn schreiben(&self, pfad: &Path) -> Result<(), String> {
        let tmp: PathBuf = pfad.with_extension("json.tmp");
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, pfad).map_err(|e| e.to_string())
    }
}

/// Vergleichsform eines Namens: ohne Rand, ohne Groß-/Kleinschreibung.
pub fn name_schluessel(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Ordnernamen sind in „Gespräche“ auf 60 Zeichen begrenzt.
pub fn ordnername(titel: &str) -> String {
    titel
        .trim()
        .chars()
        .take(60)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Ergebnis eines Laufs (nur Zähler, keine Namen).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Angleich {
    pub projekte_angelegt: u32,
    pub projekte_verknuepft: u32,
    pub ordner_angelegt: u32,
}

impl Angleich {
    pub fn geaendert(&self) -> bool {
        self.projekte_angelegt + self.projekte_verknuepft + self.ordner_angelegt > 0
    }
}
