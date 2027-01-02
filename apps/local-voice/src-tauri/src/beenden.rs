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
//! | keine Antwort bis `FRIST`, Webview abgestürzt oder neu geladen | Systemdialog; nur „Ohne Sichern beenden“ beendet |
//! | „Weiter warten“, Sitzungsende, Verzicht verfallen | `FREIGABE` an die Oberfläche |
//!
//! Ein Klick während des Sicherns oder bei offenem Dialog ändert nichts. Was eine
//! ältere Nummer trägt, zählt nicht mehr. Solange gesichert wird oder der Dialog
//! offen steht, gehört dem Beenden das Tor in `update_gate`: Dann beginnt keine
//! Installation, und während einer Installation beginnt kein Beenden. Geht eine
//! `FREIGABE` verloren, sagt `quit_attempt`, ob der Versuch noch läuft.

pub mod systemdialog;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use tauri::webview::PageLoadEvent;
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
    /// Die Oberfläche sichert und muss bis dahin antworten.
    Fragt(u32, Instant),
    /// Der Systemdialog steht offen.
    Dialog(u32),
    /// Nicht gesichert: bis dahin darf die Meldung der Oberfläche noch beenden.
    Haelt(u32, Instant),
    Ende(u32),
}

impl Stand {
    /// Gehört dem Beenden in diesem Stand das Tor?
    fn besitzt(self) -> bool {
        self.laufend().is_some()
    }

    /// Der Versuch, für den die Oberfläche noch gesperrt bleibt.
    fn laufend(self) -> Option<u32> {
        match self {
            Stand::Fragt(n, _) | Stand::Dialog(n) | Stand::Ende(n) => Some(n),
            Stand::Ruhe | Stand::Haelt(..) => None,
        }
    }

    fn fragt(self, nummer: u32) -> bool {
        matches!(self, Stand::Fragt(n, _) if n == nummer)
    }

    fn haelt(self, nummer: u32) -> bool {
        matches!(self, Stand::Haelt(n, _) if n == nummer)
    }
}

/// Was der Ablauf außerhalb seiner selbst braucht; im Test gezählt.
trait Umgebung: Send + Sync + 'static {
    /// `false`: die Frage hat die Oberfläche nicht erreicht.
    fn fragen(&self, nummer: u32) -> bool;
    /// Zum Zeitpunkt `bis` `Ablauf::frist` aufrufen. `false`: das geht nicht.
    fn frist_starten(&self, nummer: u32, bis: Instant) -> bool;
    /// Dialog öffnen, ohne zu warten; danach in jedem Fall `Ablauf::entschieden`
    /// aufrufen. `false`: das geht nicht.
    fn dialog_oeffnen(&self, nummer: u32) -> bool;
    fn haelt(&self, nummer: u32);
    fn ruecknahme(&self, nummer: u32);
    /// Zum Zeitpunkt `bis` `Ablauf::verfallen` aufrufen.
    fn verfall_starten(&self, nummer: u32, bis: Instant);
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
    stand: Mutex<(Stand, u32)>,
}

impl<U: Umgebung> Ablauf<U> {
    fn neu(umgebung: U) -> Self {
        Self {
            umgebung,
            stand: Mutex::new((Stand::Ruhe, 0)),
        }
    }

    fn stand(&self) -> MutexGuard<'_, (Stand, u32)> {
        self.stand.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Nach `nach`, wenn der Stand `gilt`. `false`: überholt. Das Tor wechselt unter
    /// derselben Sperre den Besitzer, sonst träfe die Freigabe einen schon
    /// begonnenen nächsten Versuch.
    fn wechseln(&self, gilt: impl FnOnce(Stand) -> bool, nach: Stand) -> bool {
        let mut stand = self.stand();
        let von = stand.0;
        if !gilt(von) {
            return false;
        }
        stand.0 = nach;
        if von.besitzt() && !nach.besitzt() {
            self.umgebung.tor_freigeben();
        }
        true
    }

    /// Nummer des Versuchs, der noch läuft.
    fn laufend(&self) -> Option<u32> {
        self.stand().0.laufend()
    }

    /// Klick auf „Beenden“.
    fn anfordern(&self) {
        let versuch = {
            let mut stand = self.stand();
            if !matches!(stand.0, Stand::Ruhe | Stand::Haelt(..)) {
                return;
            }
            if self.umgebung.tor_nehmen() {
                stand.1 += 1;
                let bis = self.umgebung.jetzt() + FRIST;
                stand.0 = Stand::Fragt(stand.1, bis);
                Some((stand.1, bis))
            } else {
                None
            }
        };
        let Some((nummer, bis)) = versuch else {
            log::info!("Quit ignored: an update is being installed.");
            self.umgebung.zeigen();
            return;
        };
        if !self.umgebung.fragen(nummer) || !self.umgebung.frist_starten(nummer, bis) {
            self.frist(nummer);
        }
    }

    /// Antwort der Oberfläche. Nach der Frist zählt sie nicht mehr, auch wenn sich
    /// die Uhr noch nicht gemeldet hat.
    fn antwort(&self, nummer: u32, gesichert: bool) {
        // Die Zeit unter der Sperre lesen: vorher gelesen könnte sie beim Wechsel
        // schon überholt sein.
        let bis = {
            let mut stand = self.stand();
            let jetzt = self.umgebung.jetzt();
            let bis = jetzt + VERZICHTSFRIST;
            match stand.0 {
                Stand::Fragt(n, frist) if n == nummer && jetzt < frist => {
                    if gesichert {
                        stand.0 = Stand::Ende(nummer);
                    } else {
                        stand.0 = Stand::Haelt(nummer, bis);
                        self.umgebung.tor_freigeben();
                    }
                    Some(bis)
                }
                _ => None,
            }
        };
        let Some(bis) = bis else {
            self.frist(nummer);
            return;
        };
        if gesichert {
            self.umgebung.beenden();
            return;
        }
        log::info!("Quit held back: a draft could not be saved.");
        self.umgebung.zeigen();
        self.umgebung.haelt(nummer);
        self.umgebung.verfall_starten(nummer, bis);
    }

    /// Keine Antwort: weiter entscheidet der Nutzer, eine späte zählt nicht mehr.
    fn frist(&self, nummer: u32) {
        if self.umgebung.sitzung_endet() {
            self.zuruecknehmen(|s| s.fragt(nummer), nummer);
        } else if self.wechseln(|s| s.fragt(nummer), Stand::Dialog(nummer)) {
            log::warn!("Quit: the window did not answer, asking the user.");
            if !self.umgebung.dialog_oeffnen(nummer) {
                self.entschieden(nummer, false);
            }
        }
    }

    /// Die Oberfläche ist abgestürzt oder lädt neu: auf ihre Antwort wartet
    /// niemand mehr.
    fn kanal_verloren(&self) {
        let stand = self.stand().0;
        if let Stand::Fragt(nummer, _) = stand {
            self.frist(nummer);
        }
    }

    /// Ergebnis des Dialogs. Alles außer der ausdrücklichen Wahl hält die App offen.
    fn entschieden(&self, nummer: u32, ohne_sichern: bool) {
        let gilt = |s| s == Stand::Dialog(nummer);
        if ohne_sichern {
            if self.wechseln(gilt, Stand::Ende(nummer)) {
                self.umgebung.beenden();
            }
        } else if self.zuruecknehmen(gilt, nummer) && !self.umgebung.sitzung_endet() {
            self.umgebung.zeigen();
        }
    }

    /// „Ohne Sichern beenden“ aus der Meldung zu Frage `nummer`.
    fn verzicht(&self, nummer: u32) {
        let gilt = {
            let mut stand = self.stand();
            let Stand::Haelt(aktuell, bis) = stand.0 else {
                return;
            };
            if aktuell != nummer {
                return;
            }
            let gilt = self.umgebung.jetzt() < bis && self.umgebung.tor_nehmen();
            stand.0 = if gilt {
                Stand::Ende(nummer)
            } else {
                Stand::Ruhe
            };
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
    fn verfallen(&self, nummer: u32) {
        self.zuruecknehmen(|s| s.haelt(nummer), nummer);
    }

    fn zuruecknehmen(&self, gilt: impl FnOnce(Stand) -> bool, nummer: u32) -> bool {
        let gilt = self.wechseln(gilt, Stand::Ruhe);
        if gilt {
            self.umgebung.ruecknahme(nummer);
        }
        gilt
    }
}

struct App {
    app: AppHandle,
    zeigen: fn(&AppHandle),
}

static ABLAUF: OnceLock<Ablauf<App>> = OnceLock::new();
/// Der Prozess der Oberfläche ist ausgefallen und sie hat noch nicht neu geladen.
static KANAL_TOT: AtomicBool = AtomicBool::new(false);

/// Für Rückrufe aus Threads und Ereignissen.
fn mit_ablauf(f: impl FnOnce(&Ablauf<App>)) {
    if let Some(ablauf) = ABLAUF.get() {
        f(ablauf);
    }
}

/// `false`, wenn Windows keinen Thread mehr hergibt.
fn im_thread(f: impl FnOnce() + Send + 'static) -> bool {
    std::thread::Builder::new()
        .spawn(f)
        .inspect_err(|e| log::error!("Quit: no thread available: {}", e))
        .is_ok()
}

impl Umgebung for App {
    fn fragen(&self, nummer: u32) -> bool {
        if KANAL_TOT.load(Ordering::SeqCst) {
            return false;
        }
        self.app
            .emit(FRAGE, nummer)
            .inspect_err(|e| log::warn!("Quit request did not reach the window: {}", e))
            .is_ok()
    }

    fn frist_starten(&self, nummer: u32, bis: Instant) -> bool {
        im_thread(move || {
            std::thread::sleep(bis.saturating_duration_since(Instant::now()));
            mit_ablauf(|a| a.frist(nummer));
        })
    }

    fn dialog_oeffnen(&self, nummer: u32) -> bool {
        let app = self.app.clone();
        im_thread(move || {
            // Auch ein Absturz (etwa beim Lesen der Einstellungen) muss den Versuch
            // beenden, sonst bliebe das Tor zu.
            let ohne_sichern = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let sprache = crate::settings::get_settings(&app).app_language;
                systemdialog::fragen(&app, &sprache)
            }))
            .unwrap_or(false);
            mit_ablauf(|a| a.entschieden(nummer, ohne_sichern));
        })
    }

    fn haelt(&self, nummer: u32) {
        if let Err(e) = self.app.emit(HAELT, nummer) {
            log::warn!("Quit notice did not reach the window: {}", e);
        }
    }

    fn ruecknahme(&self, nummer: u32) {
        if let Err(e) = self.app.emit(FREIGABE, nummer) {
            log::warn!("Quit release did not reach the window: {}", e);
        }
    }

    fn verfall_starten(&self, nummer: u32, bis: Instant) {
        // Ohne Thread verfällt der Verzicht trotzdem: `verzicht` prüft die Zeit.
        im_thread(move || {
            std::thread::sleep(bis.saturating_duration_since(Instant::now()));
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

fn nummer_aus(wert: &serde_json::Value) -> Option<u32> {
    wert.get("nummer")?.as_u64()?.try_into().ok()
}

fn antwort_aus(nutzlast: &str) -> Option<(u32, bool)> {
    let wert: serde_json::Value = serde_json::from_str(nutzlast).ok()?;
    Some((nummer_aus(&wert)?, wert.get("gesichert")?.as_bool()?))
}

fn versuch_aus(nutzlast: &str) -> Option<u32> {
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
            Ablauf::neu(App {
                app: app.clone(),
                zeigen,
            })
        })
        .anfordern();
}

/// Nummer des Versuchs, der noch läuft, sonst `null`: Dann bleibt die App offen und
/// die Oberfläche löst ihre Sperren, auch wenn `app-quit-released` verloren ging.
#[tauri::command]
#[specta::specta]
pub fn quit_attempt() -> Option<u32> {
    ABLAUF.get().and_then(Ablauf::laufend)
}

/// Die Seite des Hauptfensters lädt (neu). Wer vorher gefragt wurde, antwortet nicht
/// mehr. macOS lädt nach einem Absturz des Webinhalts von selbst neu.
pub fn seite_laedt(fenster: &str, ereignis: PageLoadEvent) {
    if fenster == "main" && ereignis == PageLoadEvent::Started {
        KANAL_TOT.store(false, Ordering::SeqCst);
        mit_ablauf(Ablauf::kanal_verloren);
    }
}

/// Meldet einen Absturz der Oberfläche sofort; WebView2 lädt danach nicht neu.
#[cfg(windows)]
pub fn kanal_beobachten(fenster: &tauri::WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    };
    use webview2_com::ProcessFailedEventHandler;
    let ergebnis = fenster.with_webview(|webview| {
        let handler = ProcessFailedEventHandler::create(Box::new(|_, args| {
            let mut art = Default::default();
            if let Some(args) = args {
                // SAFETY: Ausgabe-Zeiger auf lokale Variable.
                unsafe { args.ProcessFailedKind(&mut art)? };
            }
            if art == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                || art == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
            {
                log::error!("The window process failed (kind {}).", art.0);
                KANAL_TOT.store(true, Ordering::SeqCst);
                mit_ablauf(Ablauf::kanal_verloren);
            }
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: gültiger Rückruf, Token-Zeiger auf lokale Variable.
        let eingerichtet = unsafe {
            webview
                .controller()
                .CoreWebView2()
                .and_then(|w| w.add_ProcessFailed(&handler, &mut token))
        };
        if let Err(e) = eingerichtet {
            log::warn!("Window process is not being watched: {}", e);
        }
    });
    if let Err(e) = ergebnis {
        log::warn!("Window process is not being watched: {}", e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update_gate::Gate;
    use std::sync::atomic::Ordering::SeqCst;

    /// Zeichnet jeden Aufruf auf. Die Uhr ist der Test: er ruft `frist` und
    /// `verfallen` selbst und stellt `jetzt`. Das Tor ist das echte `Gate`.
    struct Probe {
        jetzt: Mutex<Instant>,
        sendedauer: Mutex<Duration>,
        uhr: Mutex<Option<Instant>>,
        tor: Mutex<Gate>,
        aufrufe: Mutex<Vec<String>>,
        unerreichbar: AtomicBool,
        ohne_thread: AtomicBool,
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
        fn fragen(&self, nummer: u32) -> bool {
            self.vergeht(*self.sendedauer.lock().unwrap());
            self.notiere(format!("frage {nummer}"));
            !self.unerreichbar.load(SeqCst)
        }
        fn frist_starten(&self, nummer: u32, bis: Instant) -> bool {
            *self.uhr.lock().unwrap() = Some(bis);
            self.notiere(format!("uhr {nummer}"));
            !self.ohne_thread.load(SeqCst)
        }
        fn dialog_oeffnen(&self, nummer: u32) -> bool {
            self.notiere(format!("dialog {nummer}"));
            !self.ohne_thread.load(SeqCst)
        }
        fn haelt(&self, nummer: u32) {
            self.notiere(format!("haelt {nummer}"));
        }
        fn ruecknahme(&self, nummer: u32) {
            self.notiere(format!("zurueck {nummer}"));
        }
        fn verfall_starten(&self, nummer: u32, bis: Instant) {
            assert_eq!(bis, self.jetzt() + VERZICHTSFRIST);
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
            sendedauer: Mutex::default(),
            uhr: Mutex::default(),
            tor: Mutex::default(),
            aufrufe: Mutex::default(),
            unerreichbar: AtomicBool::default(),
            ohne_thread: AtomicBool::default(),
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
    fn die_frist_gilt_auch_wenn_die_uhr_sich_verspaetet() {
        for gesichert in [true, false] {
            let a = ablauf();
            a.anfordern();
            a.umgebung.vergeht(FRIST);
            a.antwort(1, gesichert);
            a.frist(1);
            assert_eq!(seither(&a), ["frage 1", "uhr 1", "dialog 1"]);
            a.entschieden(1, false);
            a.anfordern();
            seither(&a);
            a.umgebung.vergeht(FRIST - Duration::from_nanos(1));
            a.antwort(2, true);
            assert_eq!(seither(&a), ["ende"]);
        }
    }

    #[test]
    fn die_frist_zaehlt_ab_dem_klick_nicht_ab_dem_senden() {
        let a = ablauf();
        let klick = a.umgebung.jetzt();
        *a.umgebung.sendedauer.lock().unwrap() = Duration::from_secs(3);
        a.anfordern();
        assert_eq!(*a.umgebung.uhr.lock().unwrap(), Some(klick + FRIST));
        a.umgebung.vergeht(FRIST - Duration::from_secs(3));
        a.antwort(1, true);
        assert_eq!(seither(&a), ["frage 1", "uhr 1", "dialog 1"]);
    }

    #[test]
    fn ein_abgestuerztes_fenster_fuehrt_sofort_zum_dialog() {
        let a = ablauf();
        a.kanal_verloren();
        assert!(seither(&a).is_empty(), "ohne Versuch");
        a.anfordern();
        a.kanal_verloren();
        a.kanal_verloren();
        assert_eq!(seither(&a), ["frage 1", "uhr 1", "dialog 1"]);
        a.entschieden(1, false);
        a.anfordern();
        a.antwort(2, false);
        seither(&a);
        a.kanal_verloren();
        assert!(seither(&a).is_empty(), "nach der Antwort");
    }

    #[test]
    fn ohne_thread_bleibt_die_app_offen_und_das_tor_frei() {
        let a = ablauf();
        a.umgebung.ohne_thread.store(true, SeqCst);
        a.anfordern();
        assert_eq!(
            seither(&a),
            ["frage 1", "uhr 1", "dialog 1", "zurueck 1", "zeigen"]
        );
        assert_eq!(a.laufend(), None);
        assert!(a.umgebung.update_beginnt());
    }

    #[test]
    fn der_laufende_versuch_ist_abfragbar() {
        let a = ablauf();
        assert_eq!(a.laufend(), None);
        a.anfordern();
        assert_eq!(a.laufend(), Some(1));
        a.frist(1);
        assert_eq!(a.laufend(), Some(1), "bei offenem Dialog");
        a.entschieden(1, false);
        assert_eq!(a.laufend(), None);
        a.anfordern();
        a.antwort(2, false);
        assert_eq!(a.laufend(), None, "zurückgehalten");
        a.anfordern();
        a.antwort(3, true);
        assert_eq!(a.laufend(), Some(3), "bis die App endet");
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
        a.umgebung.tor.lock().unwrap().aufgeben(1).unwrap();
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
