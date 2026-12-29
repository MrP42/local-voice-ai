//! Beenden über das Symbol im Infobereich: erst sichert die Oberfläche
//! ungespeicherte Entwürfe, dann endet die App (lva#1360).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Listener};

/// Frage an die Oberfläche: `src/lib/quitGuard.ts` antwortet mit `ANTWORT`.
const FRAGE: &str = "app-quit-requested";
/// Nutzlast `{"nummer": n, "gesichert": bool}`; `n` ist die Nummer der Frage.
const ANTWORT: &str = "app-quit-ready";
/// Länger als die Frist der Oberfläche (8 s). Antwortet niemand, endet die App.
const FRIST: Duration = Duration::from_secs(10);

static LAEUFT: AtomicBool = AtomicBool::new(false);
static NUMMER: AtomicU64 = AtomicU64::new(0);

/// Die Antwort auf Frage `nummer`, sonst `None` (fremde, verspätete oder
/// unlesbare Antwort: weiter warten).
fn antwort_auf(nummer: u64, nutzlast: &str) -> Option<bool> {
    let wert: serde_json::Value = serde_json::from_str(nutzlast).ok()?;
    if wert.get("nummer")?.as_u64()? != nummer {
        return None;
    }
    wert.get("gesichert")?.as_bool()
}

/// Endet die App? Nur ein ausdrückliches „nicht gesichert“ hält sie offen.
fn darf_enden(antwort: Result<bool, RecvTimeoutError>) -> bool {
    antwort.unwrap_or(true)
}

/// Ein weiterer Klick, während noch gesichert wird, ändert nichts: sonst ginge
/// gerade der Entwurf verloren. Das Warten endet spätestens nach `FRIST`; ohne
/// Sichern beendet nur die ausdrückliche Wahl in der Meldung (`quitGuard.ts`).
fn darf_fragen(laeuft: &AtomicBool) -> bool {
    !laeuft.swap(true, Ordering::SeqCst)
}

/// Fragt die Oberfläche und beendet die App. `zeigen` holt das Hauptfenster nach
/// vorn, wenn ein Entwurf nicht gesichert werden konnte.
pub fn anfordern(app: &AppHandle, zeigen: fn(&AppHandle)) {
    if !darf_fragen(&LAEUFT) {
        return;
    }
    let nummer = NUMMER.fetch_add(1, Ordering::SeqCst) + 1;
    let (senden, empfangen) = mpsc::channel::<bool>();
    let hoerer = app.listen(ANTWORT, move |ereignis| {
        if let Some(gesichert) = antwort_auf(nummer, ereignis.payload()) {
            let _ = senden.send(gesichert);
        }
    });
    if let Err(e) = app.emit(FRAGE, nummer) {
        log::warn!("Quit request did not reach the window: {}", e);
        app.exit(0);
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let antwort = empfangen.recv_timeout(FRIST);
        app.unlisten(hoerer);
        if darf_enden(antwort) {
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
    fn ein_zweiter_klick_waehrend_des_sicherns_aendert_nichts() {
        let laeuft = AtomicBool::new(false);
        assert!(darf_fragen(&laeuft));
        assert!(!darf_fragen(&laeuft));
        // Entwurf nicht gesichert, die App blieb offen: wieder fragen.
        laeuft.store(false, Ordering::SeqCst);
        assert!(darf_fragen(&laeuft));
    }

    #[test]
    fn nur_ein_offener_entwurf_haelt_die_app_offen() {
        assert!(darf_enden(Ok(true)));
        assert!(!darf_enden(Ok(false)));
        assert!(darf_enden(Err(RecvTimeoutError::Timeout)));
        assert!(darf_enden(Err(RecvTimeoutError::Disconnected)));
    }

    #[test]
    fn nur_die_antwort_auf_die_eigene_frage_zaehlt() {
        let antwort = r#"{"nummer":2,"gesichert":true}"#;
        assert_eq!(antwort_auf(2, antwort), Some(true));
        assert_eq!(antwort_auf(3, antwort), None);
        assert_eq!(
            antwort_auf(3, r#"{"nummer":3,"gesichert":false}"#),
            Some(false)
        );
        assert_eq!(antwort_auf(1, "true"), None);
        assert_eq!(antwort_auf(1, "kein JSON"), None);
    }
}
