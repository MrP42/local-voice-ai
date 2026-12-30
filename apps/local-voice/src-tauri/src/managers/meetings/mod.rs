pub mod audiobook; // lva#806 P1a
pub mod aufnahmequellen;
mod audiobook_schema; // lva#862: Hoerbuchschema schemabasiert nachholen
pub mod basis; // G5: Grundlage und Ausgabesprache von Protokoll und KI-Notizen
pub mod chat; // M4-P4c
pub mod chunker;
pub mod diarize; // M3-P3a
pub mod doc_export; // Etappe 2: Word/PDF mit Briefkopf
pub mod doc_types; // Dokumenttypen neben dem Protokoll (Entwurf 2026-10-13)
pub mod dsp;
pub mod echo;
pub mod empty; // G1 (#70): leerer Eintrag
pub mod export;
pub mod final_pass;
pub mod followup; // P6f (B13)
pub mod hallucination;
pub mod import;
pub mod job; // P8a
pub mod job_harness; // P8a: Pruefhaken fuer den Headless-Lauf
pub mod ki_freigabe; // G9a-2 (lva#578): Freigabe fuer KI-Clients (MCP)
pub mod language; // G5: Sprache erkennen, Modell waehlen
pub mod language_run; // G5: Anbindung an Import, Neu-Transkription, Enddurchlauf
pub mod lifecycle; // lva#538: Lebenszyklus einer Aufnahme unter einer Sperre
pub mod llm_call;
pub mod mail; // M6-P6c
pub mod merge; // A3: KI-Zusammenfuehrung von Fassungen
pub mod metadata; // U7
pub mod mic_capture;
#[cfg(test)]
mod migration_chain; // I1: Migrationskette A1, A3, U7
#[cfg(test)]
mod p5_adoption_tests; // lva#738: P5 an frueherer Stelle der Migrationskette (vor Hoerbuch und Terminfindung)
pub mod minutes;
pub mod notes;
pub mod notice; // G2 (#497): Hinweis an Teilnehmende, Nachweis an der Besprechung
pub mod notizbuch; // lva#396 N4a
pub mod parts; // Mehrere Audiodateien (Teile) je Besprechung
pub mod pdf; // M6-P6b
pub mod playback; // #537: YouTube-Besprechung beim Abspielen mitschreiben
pub mod polls; // TF2: Graph-Adapter und lokale Terminabstimmungen
pub mod project_minutes_store; // G3 (#70): Projekt-Protokolle
pub mod projekt; // ADR-0026 PR-7: Besprechungsordner <-> Suite-Projekt
pub mod queue; // U7
pub mod queue_store; // U7
pub mod recorder;
pub mod relabel; // #242: Sprechernamen in gespeicherten Texten
pub mod rerun_state; // lva#523: Stopp/Fehler/Absturz einer Neu-Transkription
pub mod retention;
pub mod retranscribe;
pub mod search;
pub mod segmenter;
pub mod signal_watch; // M2-P2e
pub mod simulate;
pub mod slides; // D1 (#70, M7): Folien aus Videos
pub mod speaker_merges; // #266: Sprecher zusammenführen und trennen
pub mod speaker_names; // U8
pub mod speakers; // M3-P3b
#[cfg(test)]
mod sqlite_upgrade; // RUSTSEC-2026-0459: Altbestaende aus rusqlite 0.37 unter 0.41
pub mod stats;
pub mod store;
pub mod subtitle;
pub mod text_import; // lva#1344 K3: fertiger Text als Transkript
pub mod translate; // G5: Uebersetzung als neue Fassung
pub mod trim; // lva#522: Bereich einer Aufnahme (transkribieren, zuschneiden)
pub mod variants; // A3: Transkript-Fassungen
pub mod voiceprint; // Stimmprofile 2a: Stimmabdruecke innerhalb einer Besprechung

use std::path::{Path, PathBuf};

/// M2-P2c2: Dateiname der Mikrofonspur ohne Echo, neben `mic.wav` im
/// Besprechungsordner. Sie steht in keiner DB-Spalte (keine Migration, B5).
pub const MIC_AEC_FILE: &str = "mic_aec.wav";

/// Dateien, die aus einer Audiodatei der Besprechung abgeleitet sind und mit
/// ihr geloescht werden muessen (Aufbewahrung, Loeschen). Heute: `mic_aec.wav`
/// neben einer `mic.wav`. Pfad als Text, weil die Loeschwege Texte fuehren.
pub fn derived_audio_paths(path: &str) -> Vec<String> {
    let p = Path::new(path);
    if p.file_name().and_then(|n| n.to_str()) != Some("mic.wav") {
        return Vec::new();
    }
    p.with_file_name(MIC_AEC_FILE)
        .to_str()
        .map(|s| vec![s.to_string()])
        .unwrap_or_default()
}

/// Overrides the meetings data directory (DB + per-meeting audio folders).
/// Exists so the acceptance harness can run against a sandbox and NEVER
/// touches the productive meetings.db (M8 acceptance ruling: a test harness
/// must not be able to write production data). Models and all other app data
/// stay at their normal location on purpose — only the meetings store moves.
pub const MEETINGS_DIR_ENV: &str = "LVA_MEETINGS_DIR";

/// Pure decision behind `meetings_data_dir`: a non-empty override wins over
/// the default `<default_parent>/meetings`.
pub fn meetings_dir_from(env_override: Option<&str>, default_parent: &Path) -> PathBuf {
    match env_override.map(str::trim) {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => default_parent.join("meetings"),
    }
}

/// The meetings data directory, honoring `LVA_MEETINGS_DIR`.
pub fn meetings_data_dir(app: &tauri::AppHandle) -> anyhow::Result<PathBuf> {
    let default_parent = crate::portable::app_data_dir(app)?;
    Ok(meetings_dir_from(
        std::env::var(MEETINGS_DIR_ENV).ok().as_deref(),
        &default_parent,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_echo_free_track_is_derived_only_from_a_live_mic_wav() {
        let mic = Path::new("C:/m/01ABC").join("mic.wav");
        let derived = derived_audio_paths(mic.to_str().unwrap());
        assert_eq!(
            derived,
            vec![Path::new("C:/m/01ABC")
                .join(MIC_AEC_FILE)
                .to_str()
                .unwrap()
                .to_string()]
        );
        assert!(derived_audio_paths("C:/m/01ABC/system.wav").is_empty());
        assert!(derived_audio_paths("C:/import/interview.wav").is_empty());
    }

    #[test]
    fn without_override_the_meetings_dir_lives_under_the_app_data_dir() {
        let d = meetings_dir_from(None, Path::new("C:/data"));
        assert_eq!(d, Path::new("C:/data").join("meetings"));
    }

    #[test]
    fn a_sandbox_override_replaces_the_directory_entirely() {
        let d = meetings_dir_from(Some("C:/tmp/harness"), Path::new("C:/data"));
        assert_eq!(d, PathBuf::from("C:/tmp/harness"));
    }

    #[test]
    fn empty_or_blank_overrides_are_ignored() {
        assert_eq!(
            meetings_dir_from(Some(""), Path::new("C:/data")),
            Path::new("C:/data").join("meetings")
        );
        assert_eq!(
            meetings_dir_from(Some("   "), Path::new("C:/data")),
            Path::new("C:/data").join("meetings")
        );
    }
}
