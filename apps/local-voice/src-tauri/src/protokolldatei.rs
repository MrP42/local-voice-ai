//! Was in `local-voice.log` steht und wie lange es bleibt.
//!
//! Fremdbibliotheken protokollieren auf den Stufen Debug und Trace auch Inhalte: `enigo`
//! schreibt dort jeden getippten Text aus, also das Diktat. Ihre Stufe ist deshalb fest
//! gedeckelt, unabhängig von der Einstellung des Nutzers.
use log::{LevelFilter, Metadata};
use std::io;
use std::path::Path;

/// Name der Datei ohne Endung.
pub const NAME: &str = "local-voice";
/// Danach beginnt das Log-Plugin die Datei neu.
pub const MAX_BYTES: u128 = 5_000_000;
/// So hieß die Datei früher; darin können getippte Diktate stehen.
const ALT: &str = "handy.log";

/// Eigene Crates; alles andere gilt als fremd, auch künftige Abhängigkeiten.
const EIGENE: [&str; 5] = [
    "local_voice_ai",
    "local_voice_ai_lib",
    "lva_extrakt",
    "hoersync",
    "besprechungsplanung",
];
const EIGENES_PRAEFIX: &str = "wai_";

fn grenze(target: &str) -> LevelFilter {
    let krate = target.split("::").next().unwrap_or_default();
    if EIGENE.contains(&krate) || krate.starts_with(EIGENES_PRAEFIX) {
        LevelFilter::Trace
    } else if krate == "enigo" {
        // Auch Warnungen nennen dort einzelne getippte Zeichen.
        LevelFilter::Error
    } else {
        LevelFilter::Info
    }
}

/// Kommt der Eintrag aus der Tipp-Bibliothek und kann Getipptes nennen? Gilt auch für die Konsole, dort ist sonst alles
/// erlaubt, was `RUST_LOG` verlangt.
pub fn tippt(metadata: &Metadata) -> bool {
    metadata.target().split("::").next() == Some("enigo") && metadata.level() > LevelFilter::Error
}

/// Darf der Eintrag in Datei und Protokollansicht? `eingestellt` ist die Stufe des Nutzers.
pub fn erlaubt(metadata: &Metadata, eingestellt: LevelFilter) -> bool {
    metadata.level() <= eingestellt.min(grenze(metadata.target()))
}

/// Entfernt das Protokoll früherer Versionen. Läuft bei jedem Start und braucht keinen Vermerk: Neue Einträge stehen
/// unter anderem Namen, weder ein zweiter Start noch eine zweite Instanz kann sie treffen. Ist `handy.log` ein Verweis,
/// verschwindet nur der Verweis.
pub fn altes_entfernen(ordner: &Path) {
    match std::fs::remove_file(ordner.join(ALT)) {
        Ok(()) => log::info!("Protokoll früherer Versionen entfernt"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => log::warn!(
            "Protokoll früherer Versionen nicht entfernt, neuer Versuch beim nächsten Start: {e}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::Level;

    fn darf(target: &str, level: Level, eingestellt: LevelFilter) -> bool {
        let metadata = Metadata::builder().target(target).level(level).build();
        erlaubt(&metadata, eingestellt)
    }

    #[test]
    fn getipptes_diktat_kommt_auf_keiner_stufe_ins_protokoll() {
        for ziel in [
            "enigo",
            "enigo::platform::win_impl",
            "enigo::platform::macos_impl",
        ] {
            for level in [Level::Warn, Level::Info, Level::Debug, Level::Trace] {
                assert!(!darf(ziel, level, LevelFilter::Trace), "{ziel} {level}");
            }
            assert!(darf(ziel, Level::Error, LevelFilter::Debug));
        }
    }

    #[test]
    fn fremde_nur_ab_info_eigene_nach_einstellung() {
        for ziel in [
            "reqwest::connect",
            "sqlx::query",
            "hyper_util::client",
            "local_voice_ai_fremd",
            "",
        ] {
            assert!(!darf(ziel, Level::Debug, LevelFilter::Trace), "{ziel}");
            assert!(darf(ziel, Level::Info, LevelFilter::Debug), "{ziel}");
            assert!(!darf(ziel, Level::Info, LevelFilter::Warn), "{ziel}");
        }
        for ziel in [
            "local_voice_ai_lib::managers::transcription",
            "local_voice_ai",
            "wai_projekte",
        ] {
            assert!(darf(ziel, Level::Debug, LevelFilter::Debug), "{ziel}");
            assert!(!darf(ziel, Level::Debug, LevelFilter::Info), "{ziel}");
            assert!(darf(ziel, Level::Trace, LevelFilter::Trace), "{ziel}");
        }
    }

    #[test]
    fn konsole_zeigt_getipptes_auch_mit_rust_log_nicht() {
        let tippt_ =
            |ziel: &str, level| tippt(&Metadata::builder().target(ziel).level(level).build());
        assert!(tippt_("enigo::platform::win_impl", Level::Debug));
        assert!(tippt_("enigo", Level::Warn));
        assert!(!tippt_("enigo", Level::Error));
        assert!(!tippt_("hyper", Level::Trace));
    }

    /// lva#1356: Auch ein Debug-Bau schreibt Diktiertes nicht aus.
    #[test]
    fn debug_bau_hat_keine_eigenen_protokollzeilen_mit_diktat() {
        for (datei, quelle) in [
            ("actions.rs", include_str!("actions.rs")),
            ("segmenter.rs", include_str!("segmenter.rs")),
            (
                "transcription.rs",
                include_str!("managers/transcription.rs"),
            ),
        ] {
            let zeilen: Vec<&str> = quelle.lines().map(str::trim).collect();
            for (n, _) in zeilen
                .iter()
                .enumerate()
                .filter(|(_, z)| z.contains("(debug_assertions)"))
            {
                let danach = zeilen[n + 1..zeilen.len().min(n + 5)].join(" ");
                for makro in ["trace!", "debug!", "info!", "warn!", "error!"] {
                    assert!(!danach.contains(makro), "{datei}:{}", n + 1);
                }
            }
        }
    }

    #[test]
    fn nur_das_alte_protokoll_verschwindet_auch_bei_wiederholten_starts() {
        let temp = tempfile::tempdir().unwrap();
        let ordner = temp.path();
        std::fs::write(ordner.join(ALT), "Merkwort-Zimtstern").unwrap();
        let bleibt = [format!("{NAME}.log"), "handy_notizen.log".into()];
        for name in &bleibt {
            std::fs::write(ordner.join(name), "neu").unwrap();
        }
        for _ in 0..2 {
            altes_entfernen(ordner);
            assert!(!ordner.join(ALT).exists());
            for name in &bleibt {
                assert_eq!(std::fs::read_to_string(ordner.join(name)).unwrap(), "neu");
            }
        }
        altes_entfernen(&ordner.join("fehlt"));
    }

    #[cfg(unix)]
    #[test]
    fn ist_das_alte_protokoll_ein_verweis_bleibt_sein_ziel() {
        let temp = tempfile::tempdir().unwrap();
        let fremd = temp.path().join("fremd.txt");
        std::fs::write(&fremd, "fremd").unwrap();
        std::os::unix::fs::symlink(&fremd, temp.path().join(ALT)).unwrap();
        altes_entfernen(temp.path());
        assert!(!temp.path().join(ALT).exists());
        assert_eq!(std::fs::read_to_string(&fremd).unwrap(), "fremd");
    }
}
