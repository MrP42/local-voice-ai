//! Beenden über das Symbol im Infobereich: erst sichert die Oberfläche
//! ungespeicherte Entwürfe, dann endet die App (lva#1360).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Listener};

/// Frage an die Oberfläche: `src/lib/quitGuard.ts` antwortet mit `ANTWORT`.
const FRAGE: &str = "app-quit-requested";
/// Nutzlast `true`: alles gesichert. `false`: ein Entwurf ist noch offen.
const ANTWORT: &str = "app-quit-ready";
/// Länger als die Frist der Oberfläche (8 s). Antwortet niemand, endet die App.
const FRIST: Duration = Duration::from_secs(10);

static LAEUFT: AtomicBool = AtomicBool::new(false);

/// Endet die App? Nur ein ausdrückliches „nicht gesichert“ hält sie offen.
fn darf_enden(antwort: Result<String, RecvTimeoutError>) -> bool {
    antwort.map_or(true, |nutzlast| nutzlast != "false")
}

/// Fragt die Oberfläche und beendet die App. `zeigen` holt das Hauptfenster nach
/// vorn, wenn ein Entwurf nicht gesichert werden konnte.
pub fn anfordern(app: &AppHandle, zeigen: fn(&AppHandle)) {
    // Zweiter Klick, während noch gewartet wird: sofort beenden.
    if LAEUFT.swap(true, Ordering::SeqCst) {
        app.exit(0);
        return;
    }
    let (senden, empfangen) = mpsc::channel::<String>();
    app.once(ANTWORT, move |ereignis| {
        let _ = senden.send(ereignis.payload().to_string());
    });
    if let Err(e) = app.emit(FRAGE, ()) {
        log::warn!("Quit request did not reach the window: {}", e);
        app.exit(0);
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        if darf_enden(empfangen.recv_timeout(FRIST)) {
            app.exit(0);
            return;
        }
        log::info!("Quit held back: a draft could not be saved.");
        LAEUFT.store(false, Ordering::SeqCst);
        zeigen(&app);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_ein_offener_entwurf_haelt_die_app_offen() {
        assert!(darf_enden(Ok("true".into())));
        assert!(!darf_enden(Ok("false".into())));
        assert!(darf_enden(Err(RecvTimeoutError::Timeout)));
        assert!(darf_enden(Err(RecvTimeoutError::Disconnected)));
    }
}
