//! Start des Hauptfensters absichern (Windows), lva#1318.
//!
//! Läuft direkt nach einem Update noch der WebView2-Browserprozess der alten
//! Version auf demselben Datenordner, lehnt WebView2 ein Fenster mit anderen
//! Browser-Argumenten ab (`ERROR_INVALID_STATE`). Tauri meldet das nicht:
//! `build()` liefert `Ok`, der Fehler steht nur im Log, und die App liefe ohne
//! Fenster weiter. Das Fensterlabel ist dann vergeben, ein zweiter Versuch im
//! selben Prozess scheidet aus. Deshalb startet sich die App begrenzt oft neu
//! und zeigt danach einen Hinweis.

/// Nummer des laufenden Wiederholungsversuchs, von Prozess zu Prozess gereicht.
#[cfg(windows)]
const VERSUCH_ENV: &str = "LOCAL_VOICE_FENSTER_VERSUCH";
/// Mit je einer Sekunde Pause bleiben dem alten Prozess rund zehn Sekunden.
const HOECHSTENS: u32 = 10;
#[cfg(windows)]
const PAUSE: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
enum Schritt {
    Weiter,
    NeuStarten { versuch: u32 },
    Hinweis,
}

#[cfg_attr(not(windows), allow(dead_code))]
fn naechster_schritt<T, E>(fenster: &Result<T, E>, versuch: u32) -> Schritt {
    match fenster {
        Ok(_) => Schritt::Weiter,
        Err(_) if versuch < HOECHSTENS => Schritt::NeuStarten {
            versuch: versuch + 1,
        },
        Err(_) => Schritt::Hinweis,
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn hinweis(sprache: &str) -> &'static str {
    if sprache.to_lowercase().starts_with("de") {
        "Local Voice konnte sein Fenster nicht öffnen. Vermutlich ist die vorherige Version noch nicht vollständig beendet.\n\nBitte warte einen Moment und starte Local Voice erneut. Hilft das nicht, starte Windows neu."
    } else {
        "Local Voice could not open its window. The previous version has probably not closed completely yet.\n\nPlease wait a moment and start Local Voice again. If that does not help, restart Windows."
    }
}

/// Direkt nach `build()` des Hauptfensters auf dem Hauptthread aufrufen.
/// Kehrt nur zurück, wenn der Start weitergehen soll.
#[cfg(windows)]
pub fn absichern<R: tauri::Runtime>(fenster: &tauri::WebviewWindow<R>, sprache: &str) {
    let versuch = std::env::var(VERSUCH_ENV)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    // Nicht an spätere Kindprozesse vererben.
    std::env::remove_var(VERSUCH_ENV);

    // Ohne WebView2-Laufzeit hilft kein Neustart; dafür hat Tauri einen eigenen Dialog.
    if tauri::webview_version().is_err() {
        return;
    }
    // Ist die Erstellung gescheitert, kennt die Laufzeit das Fenster nicht und jede Abfrage schlägt fehl.
    match naechster_schritt(&fenster.scale_factor(), versuch) {
        Schritt::Weiter => {}
        Schritt::NeuStarten { versuch } => {
            log::warn!("Hauptfenster nicht erstellt; Neustart {versuch} von {HOECHSTENS}");
            std::thread::sleep(PAUSE);
            // Sonst hielte der neue Prozess diesen für die laufende App und beendete sich.
            tauri_plugin_single_instance::destroy(fenster);
            let gestartet = std::env::current_exe().and_then(|exe| {
                std::process::Command::new(exe)
                    .args(std::env::args_os().skip(1))
                    .env(VERSUCH_ENV, versuch.to_string())
                    .spawn()
            });
            if let Err(fehler) = gestartet {
                log::error!("Neustart gescheitert: {fehler}");
                fehlermeldung(hinweis(sprache));
            }
            std::process::exit(1);
        }
        Schritt::Hinweis => {
            log::error!("Hauptfenster nach {HOECHSTENS} Neustarts nicht erstellt");
            fehlermeldung(hinweis(sprache));
            std::process::exit(1);
        }
    }
}

#[cfg(windows)]
pub fn fehlermeldung(text: &str) {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    // SAFETY: beide Texte sind nullterminiert und leben bis zum Ende des Aufrufs.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("Local Voice AI"),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// HRESULT_FROM_WIN32(ERROR_INVALID_STATE)
    const INVALID_STATE: u32 = 0x8007_139F;

    /// Spielt die Kette der Prozessstarts durch; `fenster` erhält die Startnummer ab 0.
    fn starte(fenster: impl Fn(u32) -> Result<(), u32>) -> (u32, Schritt) {
        let (mut starts, mut versuch) = (0, 0);
        loop {
            let schritt = naechster_schritt(&fenster(starts), versuch);
            starts += 1;
            match schritt {
                Schritt::NeuStarten { versuch: naechster } => versuch = naechster,
                ende => return (starts, ende),
            }
        }
    }

    #[test]
    fn fenster_sofort_da_startet_nicht_neu() {
        assert_eq!(starte(|_| Ok(())), (1, Schritt::Weiter));
    }

    #[test]
    fn erst_invalid_state_dann_erfolg_geht_ohne_hinweis_weiter() {
        let fenster = |start| {
            if start < 3 {
                Err(INVALID_STATE)
            } else {
                Ok(())
            }
        };
        assert_eq!(starte(fenster), (4, Schritt::Weiter));
    }

    #[test]
    fn dauerhaft_invalid_state_endet_begrenzt_mit_hinweis() {
        assert_eq!(
            starte(|_| Err(INVALID_STATE)),
            (HOECHSTENS + 1, Schritt::Hinweis)
        );
    }

    #[test]
    fn hinweis_folgt_der_sprache() {
        assert!(hinweis("de-DE").contains("starte Local Voice erneut"));
        assert!(hinweis("fr").contains("start Local Voice again"));
    }
}
