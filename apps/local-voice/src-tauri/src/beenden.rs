//! Beenden über das Symbol im Infobereich: erst sichert die Oberfläche
//! ungespeicherte Entwürfe, dann endet die App (lva#1360). Antwortet sie nicht,
//! entscheidet der Nutzer in einem Systemdialog (lva#1375).
//!
//! Ablauf je Klick, erkennbar an seiner Nummer:
//!
//! | Ereignis | Folge |
//! |---|---|
//! | gesichert | App endet |
//! | nicht gesichert | App bleibt offen, `HAELT` zeigt die Meldung mit „Ohne Sichern beenden“ |
//! | keine Antwort | Systemdialog; nur „Ohne Sichern beenden“ beendet |
//!
//! Ein Klick während des Sicherns oder bei offenem Dialog ändert nichts. Was eine
//! ältere Nummer trägt, zählt nicht mehr.

mod systemdialog;

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Listener};

/// Frage an die Oberfläche, Nutzlast ist die Nummer. `src/lib/quitGuard.ts`
/// antwortet mit `ANTWORT`.
const FRAGE: &str = "app-quit-requested";
/// `{"nummer": n, "gesichert": bool}`.
const ANTWORT: &str = "app-quit-ready";
/// Die App bleibt offen; die Oberfläche zeigt für diese Nummer ihre Meldung.
const HAELT: &str = "app-quit-held";
/// „Ohne Sichern beenden“ aus der Meldung, `{"nummer": n}`.
const VERZICHT: &str = "app-quit-discard";
/// Länger als die Frist der Oberfläche (8 s).
const FRIST: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stand {
    Ruhe,
    /// Die Oberfläche sichert.
    Fragt(u64),
    /// Der Systemdialog steht offen.
    Dialog(u64),
    /// Nicht gesichert: die Meldung der Oberfläche darf noch beenden.
    Haelt(u64),
    Ende,
}

/// Was der Ablauf außerhalb seiner selbst braucht; im Test gezählt.
trait Umgebung: Send + Sync + 'static {
    /// `false`: die Frage hat die Oberfläche nicht erreicht.
    fn fragen(&self, nummer: u64) -> bool;
    /// Nach `FRIST` `Ablauf::frist` aufrufen.
    fn frist_starten(&self, nummer: u64);
    /// Dialog öffnen, ohne zu warten; danach `Ablauf::entschieden` aufrufen.
    fn dialog_oeffnen(&self, nummer: u64);
    fn haelt(&self, nummer: u64);
    fn zeigen(&self);
    fn beenden(&self);
    /// Abmelden oder Herunterfahren: Windows nicht mit Rückfragen aufhalten.
    fn sitzung_endet(&self) -> bool;
    /// Der Installer eines Updates läuft: nicht dazwischen beenden.
    fn update_installiert(&self) -> bool;
}

struct Ablauf<U: Umgebung> {
    umgebung: U,
    stand: Mutex<(Stand, u64)>,
}

impl<U: Umgebung> Ablauf<U> {
    fn neu(umgebung: U) -> Self {
        Self {
            umgebung,
            stand: Mutex::new((Stand::Ruhe, 0)),
        }
    }

    fn stand(&self) -> MutexGuard<'_, (Stand, u64)> {
        self.stand.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Von genau `von` nach `nach`. `false`: überholt, es gilt nicht mehr.
    fn wechseln(&self, von: Stand, nach: Stand) -> bool {
        let mut stand = self.stand();
        let gilt = stand.0 == von;
        if gilt {
            stand.0 = nach;
        }
        gilt
    }

    /// Klick auf „Beenden“.
    fn anfordern(&self) {
        let nummer = {
            let mut stand = self.stand();
            if !matches!(stand.0, Stand::Ruhe | Stand::Haelt(_)) {
                return;
            }
            stand.1 += 1;
            stand.0 = Stand::Fragt(stand.1);
            stand.1
        };
        if self.umgebung.fragen(nummer) {
            self.umgebung.frist_starten(nummer);
        } else {
            self.frist(nummer);
        }
    }

    /// Antwort der Oberfläche.
    fn antwort(&self, nummer: u64, gesichert: bool) {
        if gesichert {
            self.beenden_aus(Stand::Fragt(nummer));
        } else if self.wechseln(Stand::Fragt(nummer), Stand::Haelt(nummer)) {
            log::info!("Quit held back: a draft could not be saved.");
            self.umgebung.zeigen();
            self.umgebung.haelt(nummer);
        }
    }

    /// Keine Antwort: weiter entscheidet der Nutzer, eine späte zählt nicht mehr.
    fn frist(&self, nummer: u64) {
        let nach = if self.umgebung.sitzung_endet() {
            Stand::Ruhe
        } else {
            Stand::Dialog(nummer)
        };
        if self.wechseln(Stand::Fragt(nummer), nach) && nach != Stand::Ruhe {
            log::warn!("Quit: the window did not answer, asking the user.");
            self.umgebung.dialog_oeffnen(nummer);
        }
    }

    /// Ergebnis des Dialogs. Alles außer der ausdrücklichen Wahl hält die App offen.
    fn entschieden(&self, nummer: u64, ohne_sichern: bool) {
        if ohne_sichern {
            self.beenden_aus(Stand::Dialog(nummer));
        } else if self.wechseln(Stand::Dialog(nummer), Stand::Ruhe)
            && !self.umgebung.sitzung_endet()
        {
            self.umgebung.zeigen();
        }
    }

    /// „Ohne Sichern beenden“ aus der Meldung zu Frage `nummer`.
    fn verzicht(&self, nummer: u64) {
        self.beenden_aus(Stand::Haelt(nummer));
    }

    fn beenden_aus(&self, von: Stand) {
        let nach = if self.umgebung.update_installiert() {
            Stand::Ruhe
        } else {
            Stand::Ende
        };
        if !self.wechseln(von, nach) {
            return;
        }
        if nach == Stand::Ende {
            self.umgebung.beenden();
        } else {
            log::info!("Quit ignored: an update is being installed.");
        }
    }
}

struct App {
    app: AppHandle,
    zeigen: fn(&AppHandle),
}

static ABLAUF: OnceLock<Arc<Ablauf<App>>> = OnceLock::new();

/// Für Rückrufe aus Threads und Ereignissen.
fn mit_ablauf(f: impl FnOnce(&Ablauf<App>)) {
    if let Some(ablauf) = ABLAUF.get() {
        f(ablauf);
    }
}

impl Umgebung for App {
    fn fragen(&self, nummer: u64) -> bool {
        self.app
            .emit(FRAGE, nummer)
            .inspect_err(|e| log::warn!("Quit request did not reach the window: {}", e))
            .is_ok()
    }

    fn frist_starten(&self, nummer: u64) {
        std::thread::spawn(move || {
            std::thread::sleep(FRIST);
            mit_ablauf(|a| a.frist(nummer));
        });
    }

    fn dialog_oeffnen(&self, nummer: u64) {
        let sprache = crate::settings::get_settings(&self.app).app_language;
        systemdialog::fragen(&self.app, &sprache, move |ohne_sichern| {
            mit_ablauf(|a| a.entschieden(nummer, ohne_sichern));
        });
    }

    fn haelt(&self, nummer: u64) {
        if let Err(e) = self.app.emit(HAELT, nummer) {
            log::warn!("Quit notice did not reach the window: {}", e);
        }
    }

    fn zeigen(&self) {
        (self.zeigen)(&self.app);
    }

    fn beenden(&self) {
        self.app.exit(0);
    }

    fn sitzung_endet(&self) -> bool {
        systemdialog::sitzung_endet()
    }

    fn update_installiert(&self) -> bool {
        crate::update_gate::installiert()
    }
}

fn nummer_aus(wert: &serde_json::Value) -> Option<u64> {
    wert.get("nummer")?.as_u64()
}

fn antwort_aus(nutzlast: &str) -> Option<(u64, bool)> {
    let wert: serde_json::Value = serde_json::from_str(nutzlast).ok()?;
    Some((nummer_aus(&wert)?, wert.get("gesichert")?.as_bool()?))
}

fn verzicht_aus(nutzlast: &str) -> Option<u64> {
    nummer_aus(&serde_json::from_str(nutzlast).ok()?)
}

/// Klick auf „Beenden“. `zeigen` holt das Hauptfenster nach vorn, wenn die App
/// offen bleibt.
pub fn anfordern(app: &AppHandle, zeigen: fn(&AppHandle)) {
    ABLAUF
        .get_or_init(|| {
            app.listen(ANTWORT, |ereignis| {
                if let Some((nummer, gesichert)) = antwort_aus(ereignis.payload()) {
                    mit_ablauf(|a| a.antwort(nummer, gesichert));
                }
            });
            app.listen(VERZICHT, |ereignis| {
                if let Some(nummer) = verzicht_aus(ereignis.payload()) {
                    mit_ablauf(|a| a.verzicht(nummer));
                }
            });
            Arc::new(Ablauf::neu(App {
                app: app.clone(),
                zeigen,
            }))
        })
        .anfordern();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

    /// Zeichnet jeden Aufruf auf. Die Uhr ist der Test: er ruft `frist` selbst.
    #[derive(Default)]
    struct Probe {
        aufrufe: Mutex<Vec<String>>,
        unerreichbar: AtomicBool,
        sitzung_endet: AtomicBool,
        update: AtomicBool,
    }

    impl Probe {
        fn notiere(&self, aufruf: impl Into<String>) {
            self.aufrufe.lock().unwrap().push(aufruf.into());
        }
    }

    impl Umgebung for Probe {
        fn fragen(&self, nummer: u64) -> bool {
            self.notiere(format!("frage {nummer}"));
            !self.unerreichbar.load(SeqCst)
        }
        fn frist_starten(&self, nummer: u64) {
            self.notiere(format!("uhr {nummer}"));
        }
        fn dialog_oeffnen(&self, nummer: u64) {
            self.notiere(format!("dialog {nummer}"));
        }
        fn haelt(&self, nummer: u64) {
            self.notiere(format!("haelt {nummer}"));
        }
        fn zeigen(&self) {
            self.notiere("zeigen");
        }
        fn beenden(&self) {
            self.notiere("ende");
        }
        fn sitzung_endet(&self) -> bool {
            self.sitzung_endet.load(SeqCst)
        }
        fn update_installiert(&self) -> bool {
            self.update.load(SeqCst)
        }
    }

    fn ablauf() -> Ablauf<Probe> {
        Ablauf::neu(Probe::default())
    }

    /// Die Aufrufe seit der letzten Abfrage.
    fn seither(a: &Ablauf<Probe>) -> Vec<String> {
        std::mem::take(&mut *a.umgebung.aufrufe.lock().unwrap())
    }

    #[test]
    fn gesichert_beendet_genau_einmal() {
        let a = ablauf();
        a.anfordern();
        a.antwort(1, true);
        a.antwort(1, true);
        a.frist(1);
        a.anfordern();
        assert_eq!(seither(&a), ["frage 1", "uhr 1", "ende"]);
    }

    #[test]
    fn mehrfachklicks_fragen_nur_einmal_und_beenden_nichts() {
        let a = ablauf();
        a.anfordern();
        a.anfordern();
        a.anfordern();
        assert_eq!(seither(&a), ["frage 1", "uhr 1"]);
        a.frist(1);
        a.anfordern();
        assert_eq!(seither(&a), ["dialog 1"], "auch bei offenem Dialog");
    }

    #[test]
    fn nicht_gesichert_haelt_offen_bis_zum_ausdruecklichen_verzicht() {
        let a = ablauf();
        a.anfordern();
        a.antwort(1, false);
        a.frist(1);
        assert_eq!(seither(&a), ["frage 1", "uhr 1", "zeigen", "haelt 1"]);
        a.verzicht(1);
        assert_eq!(seither(&a), ["ende"]);
    }

    #[test]
    fn eine_alte_meldung_ueberholt_keinen_neuen_versuch() {
        let a = ablauf();
        a.anfordern();
        a.antwort(1, false);
        a.anfordern();
        seither(&a);
        a.verzicht(1);
        assert!(seither(&a).is_empty(), "Versuch 2 sichert noch");
        a.antwort(2, false);
        a.verzicht(1);
        assert_eq!(seither(&a), ["zeigen", "haelt 2"]);
        a.verzicht(2);
        assert_eq!(seither(&a), ["ende"]);
    }

    #[test]
    fn ohne_antwort_beendet_nur_die_wahl_im_dialog() {
        let a = ablauf();
        a.anfordern();
        a.frist(1);
        assert_eq!(seither(&a), ["frage 1", "uhr 1", "dialog 1"]);
        a.entschieden(1, true);
        assert_eq!(seither(&a), ["ende"]);
    }

    #[test]
    fn weiter_warten_laesst_offen_und_einen_neuen_versuch_zu() {
        let a = ablauf();
        a.anfordern();
        a.frist(1);
        a.entschieden(1, false);
        a.entschieden(1, true);
        a.anfordern();
        a.frist(1);
        assert_eq!(
            seither(&a),
            ["frage 1", "uhr 1", "dialog 1", "zeigen", "frage 2", "uhr 2"]
        );
        a.antwort(2, true);
        assert_eq!(seither(&a), ["ende"]);
    }

    #[test]
    fn eine_spaete_antwort_loest_nichts_aus() {
        for gesichert in [true, false] {
            let a = ablauf();
            a.anfordern();
            a.frist(1);
            seither(&a);
            a.antwort(1, gesichert);
            a.verzicht(1);
            assert!(seither(&a).is_empty(), "bei offenem Dialog");
            a.entschieden(1, false);
            a.antwort(1, gesichert);
            a.anfordern();
            a.antwort(1, gesichert);
            assert_eq!(seither(&a), ["zeigen", "frage 2", "uhr 2"]);
        }
    }

    #[test]
    fn unerreichbare_oberflaeche_fuehrt_sofort_zum_dialog() {
        let a = ablauf();
        a.umgebung.unerreichbar.store(true, SeqCst);
        a.anfordern();
        assert_eq!(seither(&a), ["frage 1", "dialog 1"]);
    }

    #[test]
    fn beim_sitzungsende_keine_rueckfrage() {
        let a = ablauf();
        a.anfordern();
        a.umgebung.sitzung_endet.store(true, SeqCst);
        a.frist(1);
        assert_eq!(seither(&a), ["frage 1", "uhr 1"]);
        // Abmelden abgebrochen: Beenden geht wieder.
        a.umgebung.sitzung_endet.store(false, SeqCst);
        a.anfordern();
        a.frist(2);
        assert_eq!(seither(&a), ["frage 2", "uhr 2", "dialog 2"]);
        // Mit offenem Dialog abgemeldet: er schließt, kein Fenster kommt nach vorn.
        a.umgebung.sitzung_endet.store(true, SeqCst);
        a.entschieden(2, false);
        assert!(seither(&a).is_empty());
    }

    #[test]
    fn eine_laufende_installation_wird_nicht_unterbrochen() {
        let a = ablauf();
        a.umgebung.update.store(true, SeqCst);
        a.anfordern();
        a.antwort(1, true);
        a.anfordern();
        a.frist(2);
        a.entschieden(2, true);
        a.anfordern();
        a.antwort(3, false);
        a.verzicht(3);
        assert!(!seither(&a).contains(&"ende".to_string()));
        // Installation abgebrochen: Beenden geht wieder.
        a.umgebung.update.store(false, SeqCst);
        a.anfordern();
        a.antwort(4, true);
        assert_eq!(seither(&a), ["frage 4", "uhr 4", "ende"]);
    }

    #[test]
    fn nutzlasten() {
        assert_eq!(
            antwort_aus(r#"{"nummer":2,"gesichert":true}"#),
            Some((2, true))
        );
        assert_eq!(antwort_aus("true"), None);
        assert_eq!(antwort_aus("kein JSON"), None);
        assert_eq!(verzicht_aus(r#"{"nummer":3}"#), Some(3));
        assert_eq!(verzicht_aus("null"), None);
    }
}
