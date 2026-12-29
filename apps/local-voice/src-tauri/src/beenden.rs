//! Ende der App kurz aufhalten, bis die Oberfläche offene Gesprächsbeiträge gespeichert hat (lva#1367).
//!
//! Gescheiterte Speicheraufträge und laufende Erkennungen kennt nur die Oberfläche (`voiceCallStore.ts`). Sie bekommt
//! deshalb vor dem Ende ein Ereignis und meldet sich mit `beenden_bereit`. Antwortet sie nicht, endet die App nach
//! `FRIST` trotzdem; ein zweites „Beenden“ wirkt sofort.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, ExitRequestApi, Manager};

const EREIGNIS: &str = "app-beenden";
/// Etwas länger als `BEENDEN_FRIST_MS` in `voiceCallStore.ts`.
const FRIST: Duration = Duration::from_secs(6);

static GEFRAGT: AtomicBool = AtomicBool::new(false);
static FERTIG: AtomicBool = AtomicBool::new(false);
static CODE: AtomicI32 = AtomicI32::new(0);

/// Nur beim ersten Mal, nur mit Oberfläche und nie beim Neustart (den kann Tauri nicht aufhalten).
fn aufhalten(code: Option<i32>, fenster: bool, gefragt: &AtomicBool) -> bool {
    code != Some(tauri::RESTART_EXIT_CODE) && fenster && !gefragt.swap(true, Ordering::AcqRel)
}

pub fn angefragt(app: &AppHandle, code: Option<i32>, api: &ExitRequestApi) {
    if !aufhalten(code, app.get_webview_window("main").is_some(), &GEFRAGT) {
        return;
    }
    let code = code.unwrap_or(0);
    CODE.store(code, Ordering::Release);
    if app.emit(EREIGNIS, ()).is_err() {
        return;
    }
    api.prevent_exit();
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FRIST);
        if !FERTIG.load(Ordering::Acquire) {
            log::warn!("beenden: keine Antwort der Oberflaeche, die App endet jetzt");
            app.exit(code);
        }
    });
}

/// Die Oberfläche ist fertig. Ohne laufendes Beenden ohne Wirkung.
#[tauri::command]
#[specta::specta]
pub fn beenden_bereit(app: AppHandle) {
    if GEFRAGT.load(Ordering::Acquire) {
        FERTIG.store(true, Ordering::Release);
        app.exit(CODE.load(Ordering::Acquire));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haelt_genau_einmal_auf() {
        let gefragt = AtomicBool::new(false);
        assert!(aufhalten(Some(0), true, &gefragt));
        assert!(
            !aufhalten(Some(0), true, &gefragt),
            "zweites Beenden wirkt sofort"
        );
    }

    #[test]
    fn ohne_fenster_und_beim_neustart_nie() {
        let gefragt = AtomicBool::new(false);
        assert!(!aufhalten(Some(0), false, &gefragt));
        assert!(!aufhalten(Some(tauri::RESTART_EXIT_CODE), true, &gefragt));
        assert!(
            aufhalten(None, true, &gefragt),
            "beides verbraucht den Aufschub nicht"
        );
    }
}
