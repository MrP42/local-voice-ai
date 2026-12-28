//! lva#1256: „Beenden“ wartet, bis die Oberfläche alle offenen Texte als
//! gesichert bestätigt (`src/lib/beenden.ts`). Ohne diese Bestätigung beendet der
//! Kern nie von selbst: Frist, fehlendes Hauptfenster, Sendefehler und eine
//! ausbleibende Antwort gelten als „nicht gesichert“. Dann kommt das Fenster nach
//! vorn, und die Person entscheidet.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

use crate::tray_i18n::get_tray_translations;

/// Länger als die Frist der Oberfläche (`SICHERN_FRIST_MS`): sie läuft nur ab,
/// wenn die Oberfläche gar nicht antwortet (hängt, abgestürzt).
const ANTWORT_FRIST: Duration = Duration::from_secs(10);

/// Die eine Anfrage: Nummer des aktuellen Versuchs und ob auf ihre Antwort
/// gewartet wird. Antwort und Frist werden unter derselben Sperre zugeordnet.
struct Anfrage {
    nr: u32,
    wartet: bool,
}

impl Anfrage {
    const fn neu() -> Self {
        Self {
            nr: 0,
            wartet: false,
        }
    }

    /// Neuer Versuch; `None`, solange einer auf seine Antwort wartet.
    fn beginnen(&mut self) -> Option<u32> {
        if self.wartet {
            return None;
        }
        self.nr += 1;
        self.wartet = true;
        Some(self.nr)
    }

    /// Antwort oder Fristablauf für `nr`, genau einmal; `false`, wenn überholt.
    fn abschliessen(&mut self, nr: u32) -> bool {
        if !self.wartet || self.nr != nr {
            return false;
        }
        self.wartet = false;
        true
    }

    /// Eine Entscheidung der Person gilt nur für den aktuellen Versuch.
    fn aktuell(&self, nr: u32) -> bool {
        nr != 0 && self.nr == nr
    }

    fn offen(&self) -> Option<u32> {
        self.wartet.then_some(self.nr)
    }
}

static ANFRAGE: Mutex<Anfrage> = Mutex::new(Anfrage::neu());
static BESTAETIGT: AtomicBool = AtomicBool::new(false);

fn anfrage() -> MutexGuard<'static, Anfrage> {
    ANFRAGE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ist das Beenden bestätigt (gesichert oder ausdrücklich „Trotzdem beenden“)?
pub fn bestaetigt() -> bool {
    BESTAETIGT.load(Ordering::SeqCst)
}

fn beende(app: &AppHandle) {
    BESTAETIGT.store(true, Ordering::SeqCst);
    app.exit(0);
}

/// Die Oberfläche um das Sichern bitten; beendet wird mit ihrer Antwort.
pub fn anfragen(app: &AppHandle) {
    let neu = anfrage().beginnen();
    // Eine Anfrage läuft schon: ihre Frist gilt weiter.
    let Some(nr) = neu else {
        return;
    };
    if app.get_webview_window("main").is_none()
        || app.emit_to("main", "app-beenden-angefragt", nr).is_err()
    {
        unbestaetigt(app, nr);
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(ANTWORT_FRIST);
        unbestaetigt(&app, nr);
    });
}

/// Keine Bestätigung der Oberfläche: Fenster zeigen, die Person entscheidet.
fn unbestaetigt(app: &AppHandle, nr: u32) {
    if !anfrage().abschliessen(nr) {
        return;
    }
    log::warn!("Beenden: keine Bestätigung der Oberfläche, frage nach");
    crate::show_main_window(app);
    nachfragen(app, nr);
}

/// Nativer Dialog mit Verlustwarnung: er braucht die Oberfläche nicht. Beendet
/// wird nur mit dem ausdrücklich gewählten „Trotzdem beenden“.
fn nachfragen(app: &AppHandle, nr: u32) {
    let sprache = crate::settings::get_settings(app).app_language;
    let eigene = get_tray_translations(Some(sprache));
    let englisch = get_tray_translations(Some("en".to_string()));
    let oder = |eigen: String, ersatz: String| if eigen.is_empty() { ersatz } else { eigen };
    let erneut = oder(eigene.quit_retry, englisch.quit_retry);
    let trotzdem = oder(eigene.quit_anyway, englisch.quit_anyway);
    let abbrechen = oder(eigene.cancel, englisch.cancel);
    let handle = app.clone();
    app.dialog()
        .message(oder(eigene.quit_unsaved_text, englisch.quit_unsaved_text))
        .title(oder(eigene.quit_unsaved_title, englisch.quit_unsaved_title))
        .kind(MessageDialogKind::Warning)
        // Die erste Schaltfläche ist vorgewählt (Enter), die letzte gilt beim
        // Schließen: beide dürfen nichts verlieren.
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            erneut.clone(),
            trotzdem.clone(),
            abbrechen,
        ))
        .show_with_result(move |wahl| {
            let gewaehlt =
                |knopf: &str| matches!(&wahl, MessageDialogResult::Custom(w) if w == knopf);
            if gewaehlt(&trotzdem) {
                beenden_trotzdem(handle, nr);
            } else if !anfrage().aktuell(nr) {
                // Überholt: ein neuer Versuch gilt.
            } else if gewaehlt(&erneut) {
                anfragen(&handle);
            } else {
                // Die Oberfläche gibt ihre Eingabesperre wieder frei.
                let _ = handle.emit_to("main", "app-beenden-abgebrochen", nr);
            }
        });
}

/// Antwort auf „app-beenden-angefragt“: gesichert beendet, sonst kommt das Fenster nach vorn.
/// `false`: die Anfrage ist überholt (Frist abgelaufen oder neuer Versuch).
#[tauri::command]
#[specta::specta]
pub fn beenden_antworten(app: AppHandle, nr: u32, gesichert: bool) -> bool {
    if !anfrage().abschliessen(nr) {
        return false;
    }
    if gesichert {
        beende(&app);
    } else {
        crate::show_main_window(&app);
    }
    true
}

/// „Trotzdem beenden“ nach der Verlustwarnung, nur für den aktuellen Versuch.
#[tauri::command]
#[specta::specta]
pub fn beenden_trotzdem(app: AppHandle, nr: u32) -> bool {
    let gilt = anfrage().aktuell(nr);
    if gilt {
        beende(&app);
    }
    gilt
}

/// „Erneut versuchen“: eine neue Anfrage mit neuer Nummer und neuer Frist.
#[tauri::command]
#[specta::specta]
pub fn beenden_erneut(app: AppHandle) {
    anfragen(&app);
}

/// Noch offene Anfrage; die Oberfläche holt sie beim Anmelden nach.
#[tauri::command]
#[specta::specta]
pub fn beenden_offen() -> Option<u32> {
    anfrage().offen()
}

#[cfg(target_os = "macos")]
const MENUE_BEENDEN: &str = "app_quit";

/// macOS: „Beenden“ des Standardmenüs ruft `terminate:` und endet ohne
/// `ExitRequested`. Darum ersetzt ein eigenes App-Menü das ganze Standardmenü an
/// erster Stelle, mit eigenem „Beenden“ (Cmd+Q) über denselben Ablauf. Es wird
/// nicht nach dem Text eines Eintrags gesucht: der kann übersetzt sein.
/// Windows und Linux haben kein Hauptmenü (rahmenloses Fenster): dort nimmt die
/// Oberfläche Strg+Q an (`src/lib/beenden.ts`).
/// Offen (lva#1256): Dock „Beenden“, Abmelden und Cmd+Q im App-Umschalter rufen
/// weiter `terminate:`. tao hat kein `applicationShouldTerminate:`, es kommt nur
/// `RunEvent::Exit`, dort lässt sich nichts mehr aufhalten.
#[cfg(target_os = "macos")]
pub fn mac_menue(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
    let paket = app.package_info();
    let konfig = app.config();
    let ueber = AboutMetadata {
        name: Some(paket.name.clone()),
        version: Some(paket.version.to_string()),
        copyright: konfig.bundle.copyright.clone(),
        authors: konfig.bundle.publisher.clone().map(|p| vec![p]),
        ..Default::default()
    };
    let app_menue = Submenu::with_items(
        app,
        paket.name.clone(),
        true,
        &[
            &PredefinedMenuItem::about(app, None, Some(ueber))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::services(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(
                app,
                MENUE_BEENDEN,
                "Quit Local Voice AI",
                true,
                Some("Cmd+Q"),
            )?,
        ],
    )?;
    let menue = Menu::default(app)?;
    menue.remove_at(0)?;
    menue.prepend(&app_menue)?;
    Ok(menue)
}

#[cfg(target_os = "macos")]
pub fn mac_menue_ereignis(app: &AppHandle, ereignis: tauri::menu::MenuEvent) {
    if ereignis.id.as_ref() == MENUE_BEENDEN {
        anfragen(app);
    }
}

#[cfg(test)]
mod tests {
    use super::Anfrage;

    #[test]
    fn frist_und_antwort_gelten_genau_einmal() {
        let mut a = Anfrage::neu();
        let nr = a.beginnen().unwrap();
        assert_eq!(a.beginnen(), None);
        assert_eq!(a.offen(), Some(nr));
        assert!(a.abschliessen(nr));
        assert!(!a.abschliessen(nr));
        assert_eq!(a.offen(), None);
    }

    #[test]
    fn alte_antwort_trifft_die_neue_anfrage_nicht() {
        let mut a = Anfrage::neu();
        let alt = a.beginnen().unwrap();
        assert!(a.abschliessen(alt));
        let neu = a.beginnen().unwrap();
        assert_ne!(alt, neu);
        assert!(!a.abschliessen(alt));
        assert!(!a.aktuell(alt));
        assert_eq!(a.offen(), Some(neu));
    }

    #[test]
    fn trotzdem_gilt_auch_nach_der_antwort_nur_fuer_den_aktuellen_versuch() {
        let mut a = Anfrage::neu();
        assert!(!a.aktuell(0));
        let nr = a.beginnen().unwrap();
        a.abschliessen(nr);
        assert!(a.aktuell(nr));
        assert!(!a.aktuell(nr + 1));
    }
}
