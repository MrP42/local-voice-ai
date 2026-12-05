//! Nutzlast für App, JSON-Zeilen und Sprachdienst; kein Tauri-Ereignis.

use serde::{Deserialize, Serialize};

pub const EREIGNIS: &str = "lva.untertitel/1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stand {
    Vorlaeufig,
    Endgueltig,
}

// Absichtlich kein Debug: Inhalte gehören nicht in Diagnoseausgaben.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    pub sprache: String,
    pub text: String,
}

/// (strom, epoche, nr, ziel.sprache) ist der Ersetzungsschlüssel.
/// Eine zurückgezogene vorläufige Einheit wird mit leeren Texten ersetzt;
/// ihr Stand folgt weiterhin der aktuellen Erkennung (kein vorzeitiger Abschluss).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Untertitel {
    pub strom: String,
    pub epoche: u64,
    pub nr: u64,
    pub von_ms: u64,
    pub bis_ms: u64,
    pub quelle: Text,
    pub ziel: Text,
    pub stand: Stand,
}
