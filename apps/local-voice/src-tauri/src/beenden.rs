//! Beenden über das Symbol im Infobereich: erst sichert die Oberfläche
//! ungespeicherte Entwürfe, dann endet die App (lva#1360). Antwortet sie nicht,
//! entscheidet der Nutzer in einem Systemdialog (lva#1375).
//!
//! Ablauf je Klick, erkennbar an seiner Nummer:
//!
//! | Ereignis | Folge |
//! |---|---|
//! | gesichert | App endet |
//! | nicht gesichert | App bleibt offen, `HAELT` zeigt für `VERZICHTSFRIST` die Meldung mit „Ohne Sichern beenden“ |
//! | keine Antwort | Systemdialog; nur „Ohne Sichern beenden“ beendet |
//! | „Weiter warten“, Sitzungsende, Verzicht verfallen | `FREIGABE` an die Oberfläche |
//!
//! Ein Klick während des Sicherns oder bei offenem Dialog ändert nichts. Was eine
//! ältere Nummer trägt, zählt nicht mehr. Solange gesichert wird oder der Dialog
//! offen steht, gehört dem Beenden das Tor in `update_gate`: Dann beginnt keine
//! Installation, und während einer Installation beginnt kein Beenden.

mod systemdialog;

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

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
/// Neue Eingabe nach der Meldung: der Verzicht gilt ihr nicht mehr, `{"nummer": n}`.
const ENTWERTET: &str = "app-quit-invalidated";
/// Der Versuch mit dieser Nummer ist vorbei, die App bleibt offen: Sperren lösen,
/// Meldung schließen.
const FREIGABE: &str = "app-quit-released";
/// Länger als die Frist der Oberfläche (8 s).
const FRIST: Duration = Duration::from_secs(10);
/// So lange steht die Meldung (`quitGuard.ts`) und gilt ihr Verzicht.
const VERZICHTSFRIST: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stand {
    Ruhe,
    /// Die Oberfläche sichert.
    Fragt(u64),
    /// Der Systemdialog steht offen.
    Dialog(u64),
    /// Nicht gesichert: bis dahin darf die Meldung der Oberfläche noch beenden.
    Haelt(u64, Instant),
    Ende,
}

impl Stand {
    /// Gehört dem Beenden in diesem Stand das Tor?
    fn besitzt(self) -> bool {
        matches!(self, Stand::Fragt(_) | Stand::Dialog(_) | Stand::Ende)
    }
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
    fn ruecknahme(&self, nummer: u64);
    /// Nach `VERZICHTSFRIST` `Ablauf::verfallen` aufrufen.
    fn verfall_starten(&self, nummer: u64);
    fn jetzt(&self) -> Instant;
    fn zeigen(&self);
    fn beenden(&self);
    /// Abmelden oder Herunterfahren: Windows nicht mit Rückfragen aufhalten.
    fn sitzung_endet(&self) -> bool;
    /// Das Tor für das Beenden nehmen. `false`: ein Update installiert gerade.
    fn tor_nehmen(&self) -> bool;
    fn tor_freigeben(&self);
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

    /// Von genau `von` nach `nach`. `false`: überholt, es gilt nicht mehr. Das Tor
    /// wechselt unter derselben Sperre den Besitzer, sonst träfe die Freigabe
    /// einen schon begonnenen nächsten Versuch.
    fn wechseln(&self, von: Stand, nach: Stand) -> bool {
        let mut stand = self.stand();
        if stand.0 != von {
            return false;
        }
        stand.0 = nach;
        if von.besitzt() && !nach.besitzt() {
            self.umgebung.tor_freigeben();
        }
        true
    }

    /// Klick auf „Beenden“.
    fn anfordern(&self) {
        let nummer = {
            let mut stand = self.stand();
            if !matches!(stand.0, Stand::Ruhe | Stand::Haelt(..)) {
                return;
            }
            if self.umgebung.tor_nehmen() {
                stand.1 += 1;
                stand.0 = Stand::Fragt(stand.1);
                Some(stand.1)
            } else {
                None
            }
        };
        let Some(nummer) = nummer else {
            log::info!("Quit ignored: an update is being installed.");
            self.umgebung.zeigen();
            return;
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
            return;
        }
        let bis = self.umgebung.jetzt() + VERZICHTSFRIST;
        if self.wechseln(Stand::Fragt(nummer), Stand::Haelt(nummer, bis)) {
            log::info!("Quit held back: a draft could not be saved.");
            self.umgebung.zeigen();
            self.umgebung.haelt(nummer);
            self.umgebung.verfall_starten(nummer);
        }
    }

    /// Keine Antwort: weiter entscheidet der Nutzer, eine späte zählt nicht mehr.
    fn frist(&self, nummer: u64) {
        if self.umgebung.sitzung_endet() {
            self.zuruecknehmen(Stand::Fragt(nummer), nummer);
        } else if self.wechseln(Stand::Fragt(nummer), Stand::Dialog(nummer)) {
            log::warn!("Quit: the window did not answer, asking the user.");
            self.umgebung.dialog_oeffnen(nummer);
        }
    }

    /// Ergebnis des Dialogs. Alles außer der ausdrücklichen Wahl hält die App offen.
    fn entschieden(&self, nummer: u64, ohne_sichern: bool) {
        if ohne_sichern {
            self.beenden_aus(Stand::Dialog(nummer));
        } else if self.zuruecknehmen(Stand::Dialog(nummer), nummer)
            && !self.umgebung.sitzung_endet()
        {
            self.umgebung.zeigen();
        }
    }

    /// „Ohne Sichern beenden“ aus der Meldung zu Frage `nummer`.
    fn verzicht(&self, nummer: u64) {
        let gilt = {
            let mut stand = self.stand();
            let Stand::Haelt(aktuell, bis) = stand.0 else {
                return;
            };
            if aktuell != nummer {
                return;
            }
            let gilt = self.umgebung.jetzt() < bis && self.umgebung.tor_nehmen();
            stand.0 = if gilt { Stand::Ende } else { Stand::Ruhe };
            gilt
        };
        if gilt {
            self.umgebung.beenden();
        } else {
            log::info!("Quit ignored: the choice expired or an update is being installed.");
            self.umgebung.ruecknahme(nummer);
        }
    }

    /// Die Meldung zu Frage `nummer` ist abgelaufen oder überholt.
    fn verfallen(&self, nummer: u64) {
        let von = self.stand().0;
        if matches!(von, Stand::Haelt(n, _) if n == nummer) {
            self.zuruecknehmen(von, nummer);
        }
    }

    fn zuruecknehmen(&self, von: Stand, nummer: u64) -> bool {
        let gilt = self.wechseln(von, Stand::Ruhe);
        if gilt {
            self.umgebung.ruecknahme(nummer);
        }
        gilt
    }

    fn beenden_aus(&self, von: Stand) {
        if self.wechseln(von, Stand::Ende) {
            self.umgebung.beenden();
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

    fn ruecknahme(&self, nummer: u64) {
        if let Err(e) = self.app.emit(FREIGABE, nummer) {
            log::warn!("Quit release did not reach the window: {}", e);
        }
    }

    fn verfall_starten(&self, nummer: u64) {
        std::thread::spawn(move || {
            std::thread::sleep(VERZICHTSFRIST);
            mit_ablauf(|a| a.verfallen(nummer));
        });
    }

    fn jetzt(&self) -> Instant {
        Instant::now()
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

    fn tor_nehmen(&self) -> bool {
        crate::update_gate::beenden_beginnen(&self.app)
    }

    fn tor_freigeben(&self) {
        crate::update_gate::beenden_abbrechen(&self.app);
    }
}

fn nummer_aus(wert: &serde_json::Value) -> Option<u64> {
    wert.get("nummer")?.as_u64()
}

fn antwort_aus(nutzlast: &str) -> Option<(u64, bool)> {
    let wert: serde_json::Value = serde_json::from_str(nutzlast).ok()?;
    Some((nummer_aus(&wert)?, wert.get("gesichert")?.as_bool()?))
}

fn versuch_aus(nutzlast: &str) -> Option<u64> {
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
                if let Some(nummer) = versuch_aus(ereignis.payload()) {
                    mit_ablauf(|a| a.verzicht(nummer));
                }
            });
            app.listen(ENTWERTET, |ereignis| {
                if let Some(nummer) = versuch_aus(ereignis.payload()) {
                    mit_ablauf(|a| a.verfallen(nummer));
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
    use crate::update_gate::Gate;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

    /// Zeichnet jeden Aufruf auf. Die Uhr ist der Test: er ruft `frist` und
    /// `verfallen` selbst und stellt `jetzt`. Das Tor ist das echte `Gate`.
    struct Probe {
        jetzt: Mutex<Instant>,
        tor: Mutex<Gate>,
        aufrufe: Mutex<Vec<String>>,
        unerreichbar: AtomicBool,
        sitzung_endet: AtomicBool,
    }

    impl Probe {
        fn notiere(&self, aufruf: impl Into<String>) {
            self.aufrufe.lock().unwrap().push(aufruf.into());
        }
        fn vergeht(&self, zeit: Duration) {
            *self.jetzt.lock().unwrap() += zeit;
        }
        /// Beginnt das Update so, wie es `update_install_begin` tut.
        fn update_beginnt(&self) -> bool {
            let jetzt = self.jetzt();
            self.tor
                .lock()
                .unwrap()
                .begin("1.2.3".into(), None, jetzt)
                .is_ok()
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
        fn ruecknahme(&self, nummer: u64) {
            self.notiere(format!("zurueck {nummer}"));
        }
        fn verfall_starten(&self, nummer: u64) {
            self.notiere(format!("verfall {nummer}"));
        }
        fn jetzt(&self) -> Instant {
            *self.jetzt.lock().unwrap()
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
        fn tor_nehmen(&self) -> bool {
            let jetzt = self.jetzt();
            self.tor.lock().unwrap().beenden_beginnen(jetzt)
        }
        fn tor_freigeben(&self) {
            self.tor.lock().unwrap().beenden_abbrechen();
        }
    }

    fn ablauf() -> Ablauf<Probe> {
        Ablauf::neu(Probe {
            jetzt: Mutex::new(Instant::now()),
            tor: Mutex::default(),
            aufrufe: Mutex::default(),
            unerreichbar: AtomicBool::default(),
            sitzung_endet: AtomicBool::default(),
        })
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
        assert_eq!(
            seither(&a),
            ["frage 1", "uhr 1", "zeigen", "haelt 1", "verfall 1"]
        );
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
        assert_eq!(seither(&a), ["zeigen", "haelt 2", "verfall 2"]);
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
            [
                "frage 1",
                "uhr 1",
                "dialog 1",
                "zurueck 1",
                "zeigen",
                "frage 2",
                "uhr 2"
            ]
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
            assert_eq!(seither(&a), ["zurueck 1", "zeigen", "frage 2", "uhr 2"]);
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
        assert_eq!(seither(&a), ["frage 1", "uhr 1", "zurueck 1"]);
        // Abmelden abgebrochen: Beenden geht wieder.
        a.umgebung.sitzung_endet.store(false, SeqCst);
        a.anfordern();
        a.frist(2);
        assert_eq!(seither(&a), ["frage 2", "uhr 2", "dialog 2"]);
        // Mit offenem Dialog abgemeldet: er schließt, kein Fenster kommt nach vorn.
        a.umgebung.sitzung_endet.store(true, SeqCst);
        a.entschieden(2, false);
        assert_eq!(seither(&a), ["zurueck 2"]);
    }

    #[test]
    fn der_verzicht_verfaellt_mit_der_meldung() {
        let a = ablauf();
        a.anfordern();
        a.antwort(1, false);
        seither(&a);
        // Abgelaufen zählt er nicht, auch wenn die Uhr sich noch nicht gemeldet hat.
        a.umgebung.vergeht(VERZICHTSFRIST);
        a.verzicht(1);
        a.verzicht(1);
        assert_eq!(seither(&a), ["zurueck 1"]);
        a.anfordern();
        a.antwort(2, false);
        seither(&a);
        a.verfallen(1);
        assert!(seither(&a).is_empty(), "die Uhr des alten Versuchs");
        a.umgebung.vergeht(VERZICHTSFRIST - Duration::from_nanos(1));
        a.verzicht(2);
        assert_eq!(seither(&a), ["ende"]);
    }

    #[test]
    fn neue_eingabe_oder_ablauf_nehmen_den_verzicht_zurueck() {
        let a = ablauf();
        a.anfordern();
        a.antwort(1, false);
        seither(&a);
        a.verfallen(1);
        a.verfallen(1);
        a.verzicht(1);
        assert_eq!(seither(&a), ["zurueck 1"]);
        a.anfordern();
        a.verfallen(2);
        assert_eq!(
            seither(&a),
            ["frage 2", "uhr 2"],
            "nur eine gezeigte Meldung verfällt"
        );
    }

    #[test]
    fn waehrend_einer_installation_beginnt_kein_beenden() {
        let a = ablauf();
        assert!(a.umgebung.update_beginnt());
        a.anfordern();
        a.antwort(1, true);
        a.frist(1);
        assert_eq!(seither(&a), ["zeigen"]);
        a.umgebung.tor.lock().unwrap().abort();
        a.anfordern();
        a.antwort(1, true);
        assert_eq!(seither(&a), ["frage 1", "uhr 1", "ende"]);
        assert!(!a.umgebung.update_beginnt(), "die App endet schon");
    }

    #[test]
    fn sichern_und_dialog_verhindern_den_installationsbeginn() {
        let a = ablauf();
        a.anfordern();
        assert!(!a.umgebung.update_beginnt());
        a.frist(1);
        assert!(!a.umgebung.update_beginnt());
        a.entschieden(1, false);
        assert!(
            a.umgebung.update_beginnt(),
            "nach „Weiter warten“ ist das Tor frei"
        );
    }

    #[test]
    fn die_meldung_beendet_keine_inzwischen_begonnene_installation() {
        let a = ablauf();
        a.anfordern();
        a.antwort(1, false);
        assert!(
            a.umgebung.update_beginnt(),
            "die Meldung hält das Update nicht auf"
        );
        seither(&a);
        a.verzicht(1);
        assert_eq!(seither(&a), ["zurueck 1"]);
    }

    #[test]
    fn klick_und_installation_zugleich_genau_einer_gewinnt() {
        for _ in 0..200 {
            let a = ablauf();
            let start = std::sync::Barrier::new(2);
            let update = std::thread::scope(|s| {
                let update = s.spawn(|| {
                    start.wait();
                    a.umgebung.update_beginnt()
                });
                start.wait();
                a.anfordern();
                update.join().unwrap()
            });
            a.antwort(1, true);
            assert_ne!(update, seither(&a).contains(&"ende".to_string()));
        }
    }

    #[test]
    fn nutzlasten() {
        assert_eq!(
            antwort_aus(r#"{"nummer":2,"gesichert":true}"#),
            Some((2, true))
        );
        assert_eq!(antwort_aus("true"), None);
        assert_eq!(antwort_aus("kein JSON"), None);
        assert_eq!(versuch_aus(r#"{"nummer":3}"#), Some(3));
        assert_eq!(versuch_aus("null"), None);
    }
}
