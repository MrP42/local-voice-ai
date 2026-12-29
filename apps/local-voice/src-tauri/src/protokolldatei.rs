//! Was in `handy.log` steht und wie lange es bleibt.
//!
//! Fremdbibliotheken protokollieren auf den Stufen Debug und Trace auch Inhalte: `enigo`
//! schreibt dort jeden getippten Text aus, also das Diktat. Ihre Stufe ist deshalb fest
//! gedeckelt, unabhängig von der Einstellung des Nutzers.
use log::{LevelFilter, Metadata};
use std::path::Path;
use tauri::{plugin::TauriPlugin, Wry};

/// Größe einer Datei. Mit den Archiven belegt das Protokoll höchstens rund 10 MB.
pub const MAX_BYTES: u128 = 2_000_000;
/// Ältere Dateien (`handy_<Datum>.log`) neben der laufenden.
pub const ARCHIVE: usize = 4;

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

/// Darf der Eintrag in Datei und Protokollansicht? `eingestellt` ist die Stufe des Nutzers.
pub fn erlaubt(metadata: &Metadata, eingestellt: LevelFilter) -> bool {
    metadata.level() <= eingestellt.min(grenze(metadata.target()))
}

const VERMERK: &str = ".ohne-diktat";

/// Löscht einmalig das Protokoll früherer Versionen, das getippte Diktate enthalten kann;
/// sonst würde die längere Aufbewahrung es archivieren. Ohne Erfolg folgt beim nächsten
/// Start ein neuer Versuch.
fn altbestand_loeschen(ordner: &Path) -> std::io::Result<()> {
    let vermerk = ordner.join(VERMERK);
    if vermerk.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(ordner)?;
    match std::fs::remove_file(ordner.join("handy.log")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::fs::write(vermerk, "")
}

/// Kommandozeilenläufe (`aktiv == false`) fassen die Datei der laufenden App nicht an.
pub fn altbestand_plugin(aktiv: bool) -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("protokoll-altbestand")
        .setup(move |app, _| {
            if aktiv {
                let ergebnis = crate::portable::app_log_dir(app)
                    .map_err(|e| e.to_string())
                    .and_then(|ordner| altbestand_loeschen(&ordner).map_err(|e| e.to_string()));
                // Das Protokoll ist hier noch nicht offen; der App-Start darf daran nie scheitern.
                if let Err(e) = ergebnis {
                    eprintln!("Altes Protokoll nicht gelöscht: {e}");
                }
            }
            Ok(())
        })
        .build()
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
    fn altes_protokoll_wird_genau_einmal_geloescht() {
        let temp = tempfile::tempdir().unwrap();
        let ordner = temp.path().join("logs");
        altbestand_loeschen(&ordner).unwrap();
        std::fs::remove_file(ordner.join(VERMERK)).unwrap();

        let datei = ordner.join("handy.log");
        let fremd = ordner.join("anderes.txt");
        std::fs::write(&datei, "alt").unwrap();
        std::fs::write(&fremd, "bleibt").unwrap();
        altbestand_loeschen(&ordner).unwrap();
        assert!(!datei.exists());
        assert!(fremd.exists());

        std::fs::write(&datei, "neu").unwrap();
        altbestand_loeschen(&ordner).unwrap();
        assert_eq!(std::fs::read_to_string(&datei).unwrap(), "neu");
    }
}
