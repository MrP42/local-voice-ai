//! Eine Projektliste für Gespräche, Vorlesen und den Chat auf „Start“ (lva#1211, Patrick 25.12.2026).
//!
//! „Gespräche“ zeigt Besprechungsordner (`meeting_folders`), Vorlesen und Start zeigen Suite-Projekte
//! (`projekte.db`). Der Angleich verknüpft beide Seiten über den vorhandenen Verweis
//! `meeting_folders.projekt_id` (ADR-0026), ohne Schemaänderung:
//!
//! * Ein Ordner auf oberster Ebene ohne Verweis bekommt ein Suite-Projekt gleichen Namens. Gibt es genau ein lebendes Projekt dieses Namens, auf das kein
//!   Ordner zeigt und dessen Klasse mindestens `PERSONAL` ist, wird es verknüpft statt verdoppelt.
//!   Neue Projekte starten mit `PERSONAL`, der Klasse der Besprechungen: der Schutz bleibt gleich.
//! * Ein vorhandener Verweis wird nie überschrieben, auch nicht auf ein archiviertes oder unbekanntes
//!   Projekt. Unterordner werden nie über den Namen verknüpft.
//! * Ein Suite-Projekt (mindestens `PERSONAL`), auf das kein Ordner zeigt, bekommt einen
//!   Besprechungsordner gleichen Namens, wenn der Titel unverkürzt als Ordnername passt.
//! * Mehrdeutiges (gleiche Vergleichsform bei zwei Ordnern oder zwei freien Projekten), zu lange
//!   Namen und schwächere Klassen bleiben offen und werden nicht als erledigt gemerkt.
//! * Besprechungen werden weder verschoben noch gelöscht; der Abgleich ordnet sie nur als Verweis zu.
//!   Die allgemeine Bereinigung verwaister Einträge läuft im automatischen Lauf nicht.
//!
//! Wiederholbar: Jede Seite wird je Kennung genau einmal angeglichen, und zwar erst, wenn ihre
//! Besprechungen vollständig zugeordnet sind. Die erledigten Kennungen stehen in einer kleinen Datei
//! neben `projekte.db` (plus Sicherungskopie `.bak`), die nach jeder erledigten Seite geschrieben
//! wird. Löst jemand danach eine Verknüpfung oder löscht eine Seite, legt der nächste Lauf sie nicht
//! wieder an. Fehlen Zettel und Kopie, beginnt der Angleich von vorn (Folge: #1243).
//!
//! Grenze: Der Zettel kennt keinen Mandanten und wird nicht abgeglichen. Die App arbeitet mit einem
//! festen lokalen Konto und genau einem Dienst je Datenordner (Einzelinstanz; OPDS, Agentenbrücke
//! und Oberfläche teilen denselben Dienst und seine Sperre). Mandanten und zweites Gerät: #1243.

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
    /// Liest den Merkzettel; fehlt er, gilt die Sicherungskopie daneben (`.bak`), fehlen beide, ist
    /// nichts angeglichen. Ein unlesbarer Zettel ist ein Fehler: sonst würde ein Lauf gelöste
    /// Verknüpfungen wieder anlegen.
    pub fn lesen(pfad: &Path) -> Result<Self, String> {
        match Self::lesen_eine(pfad)? {
            Some(z) => Ok(z),
            None => Ok(Self::lesen_eine(&sicherung(pfad))?.unwrap_or_default()),
        }
    }

    fn lesen_eine(pfad: &Path) -> Result<Option<Self>, String> {
        match std::fs::read(pfad) {
            Ok(b) => serde_json::from_slice(&b)
                .map(Some)
                .map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Schreibt Zettel und Sicherungskopie, jeweils über eine Zwischendatei, damit ein Abbruch nie
    /// einen halben Zettel hinterlässt.
    pub fn schreiben(&self, pfad: &Path) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        for ziel in [pfad.to_path_buf(), sicherung(pfad)] {
            let tmp: PathBuf = ziel.with_extension("tmp");
            std::fs::write(&tmp, &text).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &ziel).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

/// Pfad der Sicherungskopie neben dem Zettel.
pub fn sicherung(pfad: &Path) -> PathBuf {
    pfad.with_extension("json.bak")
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
    /// Seiten, die bewusst offen bleiben (mehrdeutig, zu lang, schwächere Klasse, Name vergeben).
    pub offen: u32,
}

impl Angleich {
    pub fn geaendert(&self) -> bool {
        self.projekte_angelegt + self.projekte_verknuepft + self.ordner_angelegt > 0
    }
}
