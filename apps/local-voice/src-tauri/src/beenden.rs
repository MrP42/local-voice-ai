//! lva#1256: „Beenden“ aus dem Infobereich wartet, bis die Oberfläche alle
//! offenen Texte als gesichert bestätigt (`src/lib/beenden.ts`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};

/// Länger als die Frist der Oberfläche (`SICHERN_FRIST_MS`): nur wenn sie gar
/// nicht antwortet (hängt, abgestürzt), beendet der Kern von sich aus.
const ANTWORT_FRIST: Duration = Duration::from_secs(10);

/// Nummer der offenen Anfrage, 0 = keine.
static OFFEN: AtomicU64 = AtomicU64::new(0);
static FOLGE: AtomicU64 = AtomicU64::new(0);

/// Die Oberfläche um das Sichern bitten; beendet wird mit ihrer Antwort.
pub fn anfragen(app: &AppHandle) {
    let nr = FOLGE.fetch_add(1, Ordering::SeqCst) + 1;
    // Eine Anfrage läuft schon: ihre Frist gilt weiter.
    if OFFEN
        .compare_exchange(0, nr, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    if app.get_webview_window("main").is_none()
        || app.emit_to("main", "app-beenden-angefragt", ()).is_err()
    {
        app.exit(0);
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(ANTWORT_FRIST);
        if OFFEN.load(Ordering::SeqCst) == nr {
            log::warn!("Beenden: keine Antwort der Oberfläche, beende nach Frist");
            app.exit(0);
        }
    });
}

/// Antwort auf „app-beenden-angefragt“: `true` beendet, `false` (Sichern
/// gescheitert) holt das Fenster mit dem Hinweis nach vorn.
#[tauri::command]
#[specta::specta]
pub fn beenden_antworten(app: AppHandle, beenden: bool) {
    OFFEN.store(0, Ordering::SeqCst);
    if beenden {
        app.exit(0);
    } else {
        crate::show_main_window(&app);
    }
}
