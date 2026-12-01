//! Startsperre der Fish-Engine: genau EIN Startversuch zur Zeit, jeder weitere
//! Auftrag WARTET auf diesen Start (#987).
//!
//! Vorher meldete der zweite Ausloeser (etwa die Live-Sprechwarteschlange
//! nach einem Positionswechsel waehrend des Kaltstarts) sofort "Der Server
//! startet bereits", statt auf den laufenden Start zu warten; die Wiedergabe
//! musste neu angestossen werden. Die Sperre bleibt atomar (kein zweiter
//! Server, siehe 21.08.2026), nur der Umgang mit dem Verlierer ist ein anderer.
//!
//! Regeln fuer Wartende:
//! - Sie bekommen das ERGEBNIS des Starts, auf den sie gewartet haben (auch
//!   den Fehler), und starten nach einem Fehlschlag NICHT selbst neu.
//! - Nutzerabbruch ([`StartGate::request_abort`]) beendet sie, auch waehrend
//!   ihrer Gesundheitsabfrage und unmittelbar vor der Uebernahme der Sperre:
//!   Die Pruefung geschieht unter derselben Sperre wie die Uebernahme. Nach
//!   einem Abbruch startet kein Wartender Fish neu (RAM/VRAM).
//! - Das Warten hat eine Gesamtfrist.
//! - Nur wenn der Halter ohne Ergebnis verschwindet (Future abgebrochen),
//!   versucht ein Wartender den Start selbst.
//!
//! Das Modul haengt bewusst nur an `std` und `tokio`, damit die Nebenlaeufigkeit
//! ohne Tauri-Anwendung testbar ist.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::Instant;

/// Meldung, wenn der Nutzer den Start abgebrochen hat.
pub const START_ABGEBROCHEN: &str = "Start abgebrochen";

/// Meldung, wenn die Gesamtfrist fuers Warten abgelaufen ist.
pub const WARTEN_ZEITUEBERSCHREITUNG: &str =
    "Zeitüberschreitung beim Warten auf den laufenden Serverstart";

/// Ergebnisfach EINES Starts. Wartende bekommen beim Beitreten eine Referenz
/// darauf und lesen spaeter genau dieses Fach: Kein spaeterer Start kann das
/// Ergebnis ueberschreiben oder verdraengen, und es gibt keine Aufbewahrungsgrenze.
type Slot = Arc<Mutex<Option<Result<(), String>>>>;

#[derive(Default)]
struct State {
    /// Nummer und Ergebnisfach des laufenden Starts, falls einer laeuft.
    running: Option<(u64, Slot)>,
    /// Zaehler der bisherigen Starts (Quelle der Nummern).
    count: u64,
    /// Waechst mit jedem Nutzerabbruch.
    abort_epoch: u64,
}

#[derive(Default)]
pub struct StartGate {
    state: Mutex<State>,
    changed: Notify,
}

/// Haelt die Startsperre, solange ein Startversuch laeuft, und gibt sie beim
/// Verlassen wieder frei -- auch auf jedem Fehlerpfad. Genau deshalb ein
/// Drop-Typ und kein Flag von Hand: ein vergessener Ruecksetzer bedeutete,
/// dass der Server nie wieder startet. Beim Freigeben werden alle Wartenden
/// geweckt.
pub struct StartClaim<'a> {
    gate: &'a StartGate,
    epoch: u64,
    slot: Slot,
    result: Option<Result<(), String>>,
}

impl StartClaim<'_> {
    /// Ergebnis festhalten, das die Wartenden dieses Starts bekommen, und die
    /// Sperre freigeben.
    pub fn finish(mut self, result: &Result<(), String>) {
        self.result = Some(result.clone());
    }

    /// Hat der Nutzer seit der Uebernahme der Sperre abgebrochen?
    pub fn aborted(&self) -> bool {
        self.gate.lock().abort_epoch != self.epoch
    }
}

impl Drop for StartClaim<'_> {
    fn drop(&mut self) {
        {
            let mut state = self.gate.lock();
            state.running = None;
            if let Some(result) = self.result.take() {
                *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
            }
        }
        self.gate.changed.notify_waiters();
    }
}

/// Ergebnis von [`StartGate::claim_or_join`].
pub enum Claim<'a> {
    /// Die Sperre gehoert jetzt dem Aufrufer: er startet den Server selbst.
    Own(StartClaim<'a>),
    /// Der Aufrufer ist erledigt und gibt dieses Ergebnis zurueck.
    Joined(Result<(), String>),
}

impl StartGate {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Der Nutzer hat gestoppt. Wartende enden, und eine Uebernahme der Sperre,
    /// die vor diesem Aufruf begann zu warten, scheitert. VOR dem Setzen anderer
    /// Stopp-Flags aufrufen.
    pub fn request_abort(&self) {
        self.lock().abort_epoch += 1;
        self.changed.notify_waiters();
    }

    /// Sperre beanspruchen oder auf den laufenden Start warten.
    ///
    /// `server_ready` fragt, ob schon ein Server antwortet; es wird nur
    /// gefragt, wenn der Start, auf den gewartet wurde, ohne Fehlschlag
    /// endete (oder verschwand). `budget` ist die Gesamtfrist fuers Warten.
    pub async fn claim_or_join<'a, F, Fut>(
        &'a self,
        budget: Duration,
        mut server_ready: F,
    ) -> Claim<'a>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = bool>,
    {
        let deadline = Instant::now() + budget;
        let epoch = self.lock().abort_epoch;
        loop {
            let (waiting_for, slot) = {
                let mut state = self.lock();
                if state.abort_epoch != epoch {
                    return Claim::Joined(Err(START_ABGEBROCHEN.to_string()));
                }
                match &state.running {
                    Some((id, slot)) => (*id, slot.clone()),
                    None => {
                        state.count += 1;
                        let slot = Slot::default();
                        state.running = Some((state.count, slot.clone()));
                        return Claim::Own(StartClaim {
                            gate: self,
                            epoch,
                            slot,
                            result: None,
                        });
                    }
                }
            };
            if !self.wait_done(waiting_for, epoch, deadline).await {
                return Claim::Joined(Err(WARTEN_ZEITUEBERSCHREITUNG.to_string()));
            }
            if self.lock().abort_epoch != epoch {
                return Claim::Joined(Err(START_ABGEBROCHEN.to_string()));
            }
            let outcome = slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(Err(error)) = outcome {
                return Claim::Joined(Err(error));
            }
            if server_ready().await {
                // Der Abbruch kann waehrend der Abfrage gekommen sein.
                if self.lock().abort_epoch != epoch {
                    return Claim::Joined(Err(START_ABGEBROCHEN.to_string()));
                }
                return Claim::Joined(Ok(()));
            }
            // Naechste Runde: Abbruchpruefung und Uebernahme geschehen unter
            // derselben Sperre, ein Stopp waehrend der Abfrage geht nicht verloren.
        }
    }

    /// Wartet, bis der Start `id` beendet ist, ein Abbruch kam (`true`) oder
    /// die Frist ablief (`false`). Das `Notified` wird VOR der Pruefung
    /// angemeldet: ein Freigeben dazwischen geht nicht verloren.
    async fn wait_done(&self, id: u64, epoch: u64, deadline: Instant) -> bool {
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let state = self.lock();
                if state.running.as_ref().map(|(running, _)| *running) != Some(id)
                    || state.abort_epoch != epoch
                {
                    return true;
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    const BUDGET: Duration = Duration::from_secs(10);

    /// Attrappe fuer `try_start_server`: Sperre nehmen, "starten", Ergebnis
    /// festhalten. `up` ist der Zustand "Server antwortet", `stop` das
    /// `stop_requested` des Managers.
    async fn start_like_manager(
        gate: &StartGate,
        stop: &AtomicBool,
        up: &AtomicBool,
        spawns: &AtomicUsize,
        start_ms: u64,
        start_ok: bool,
    ) -> Result<(), String> {
        let claim = match gate
            .claim_or_join(BUDGET, || async { up.load(Ordering::Acquire) })
            .await
        {
            Claim::Own(claim) => claim,
            Claim::Joined(result) => return result,
        };
        stop.store(false, Ordering::Release);
        spawns.fetch_add(1, Ordering::AcqRel);
        tokio::time::sleep(Duration::from_millis(start_ms)).await;
        let result = if stop.load(Ordering::Acquire) || claim.aborted() {
            Err(START_ABGEBROCHEN.to_string())
        } else if start_ok {
            up.store(true, Ordering::Release);
            Ok(())
        } else {
            Err("Start gescheitert".to_string())
        };
        claim.finish(&result);
        result
    }

    /// Wie `kill_server_hard`/`stop_server`: erst das Tor, dann das Flag.
    fn stop_now(gate: &StartGate, stop: &AtomicBool) {
        gate.request_abort();
        stop.store(true, Ordering::Release);
    }

    struct Fixture {
        gate: Arc<StartGate>,
        stop: Arc<AtomicBool>,
        up: Arc<AtomicBool>,
        spawns: Arc<AtomicUsize>,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                gate: Arc::new(StartGate::new()),
                stop: Arc::new(AtomicBool::new(false)),
                up: Arc::new(AtomicBool::new(false)),
                spawns: Arc::new(AtomicUsize::new(0)),
            }
        }

        fn start(&self, start_ms: u64, ok: bool) -> tokio::task::JoinHandle<Result<(), String>> {
            let (g, s, u, n) = (
                self.gate.clone(),
                self.stop.clone(),
                self.up.clone(),
                self.spawns.clone(),
            );
            tokio::spawn(async move { start_like_manager(&g, &s, &u, &n, start_ms, ok).await })
        }

        /// Wartet, bis ein Start laeuft.
        async fn wait_running(&self) {
            while self.gate.lock().running.is_none() {
                tokio::task::yield_now().await;
            }
        }

        fn spawns(&self) -> usize {
            self.spawns.load(Ordering::Acquire)
        }
    }

    #[tokio::test]
    async fn zweiter_auftrag_wartet_auf_laufenden_start_und_ist_danach_erfolgreich() {
        let f = Fixture::new();
        let erster = f.start(150, true);
        f.wait_running().await;
        // Ersatzauftrag waehrend desselben Starts: darf NICHT sofort scheitern.
        let zweiter = f.start(150, true);
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!zweiter.is_finished(), "der zweite Auftrag muss warten");

        assert_eq!(erster.await.unwrap(), Ok(()));
        assert_eq!(zweiter.await.unwrap(), Ok(()));
        assert_eq!(f.spawns(), 1, "genau EIN Serverstart");
        assert!(f.gate.lock().running.is_none());
    }

    #[tokio::test]
    async fn mehrere_wartende_werden_alle_mit_einem_start_bedient() {
        let f = Fixture::new();
        let tasks: Vec<_> = (0..8).map(|_| f.start(100, true)).collect();
        for task in tasks {
            assert_eq!(task.await.unwrap(), Ok(()));
        }
        assert_eq!(f.spawns(), 1);
    }

    #[tokio::test]
    async fn abbruch_waehrend_des_wartens_startet_nichts_neu() {
        let f = Fixture::new();
        let erster = f.start(150, true);
        f.wait_running().await;
        let zweiter = f.start(150, true);
        tokio::time::sleep(Duration::from_millis(30)).await;
        stop_now(&f.gate, &f.stop);

        assert_eq!(erster.await.unwrap(), Err(START_ABGEBROCHEN.to_string()));
        assert_eq!(zweiter.await.unwrap(), Err(START_ABGEBROCHEN.to_string()));
        assert_eq!(f.spawns(), 1);
        assert!(f.gate.lock().running.is_none());
    }

    #[tokio::test]
    async fn erstfehler_wird_an_den_wartenden_weitergereicht_ohne_neustart() {
        let f = Fixture::new();
        let erster = f.start(100, false);
        f.wait_running().await;
        let zweiter = f.start(50, true);
        assert_eq!(erster.await.unwrap(), Err("Start gescheitert".to_string()));
        assert_eq!(zweiter.await.unwrap(), Err("Start gescheitert".to_string()));
        assert_eq!(f.spawns(), 1, "kein Neustart nach Fehlschlag");
    }

    #[tokio::test]
    async fn nach_einem_fehlschlag_kann_ein_spaeterer_auftrag_neu_starten() {
        let f = Fixture::new();
        assert_eq!(
            f.start(10, false).await.unwrap(),
            Err("Start gescheitert".to_string())
        );
        assert_eq!(f.start(10, true).await.unwrap(), Ok(()));
        assert_eq!(f.spawns(), 2);
    }

    #[tokio::test]
    async fn stop_waehrend_der_gesundheitsabfrage_des_wartenden_startet_nichts_neu() {
        let f = Fixture::new();
        // Halter verschwindet ohne Ergebnis: der Wartende prueft selbst.
        let halter = f.gate.claim_or_join(BUDGET, || async { false }).await;
        let Claim::Own(halter) = halter else { panic!("frei") };
        let zweiter = {
            let (g, s) = (f.gate.clone(), f.stop.clone());
            tokio::spawn(async move {
                let ready = || {
                    let (g, s) = (g.clone(), s.clone());
                    async move {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        stop_now(&g, &s);
                        false
                    }
                };
                match g.claim_or_join(BUDGET, ready).await {
                    Claim::Own(_claim) => Err("Gate uebernommen".to_string()),
                    Claim::Joined(result) => result,
                }
            })
        };
        tokio::time::sleep(Duration::from_millis(30)).await;
        drop(halter);
        assert_eq!(zweiter.await.unwrap(), Err(START_ABGEBROCHEN.to_string()));
        assert!(f.gate.lock().running.is_none());
    }

    #[tokio::test]
    async fn verschwindet_der_halter_ohne_ergebnis_startet_der_wartende_selbst() {
        let f = Fixture::new();
        let Claim::Own(halter) = f.gate.claim_or_join(BUDGET, || async { false }).await else {
            panic!("frei")
        };
        let zweiter = f.start(20, true);
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!zweiter.is_finished());
        drop(halter);
        assert_eq!(zweiter.await.unwrap(), Ok(()));
        assert_eq!(f.spawns(), 1);
    }

    #[tokio::test]
    async fn warten_hat_eine_gesamtfrist() {
        let f = Fixture::new();
        let Claim::Own(_halter) = f.gate.claim_or_join(BUDGET, || async { false }).await else {
            panic!("frei")
        };
        let Claim::Joined(result) = f
            .gate
            .claim_or_join(Duration::from_millis(50), || async { false })
            .await
        else {
            panic!("Gate ist belegt")
        };
        assert_eq!(result, Err(WARTEN_ZEITUEBERSCHREITUNG.to_string()));
    }

    #[tokio::test]
    async fn sperre_wird_auch_beim_drop_ohne_ergebnis_frei() {
        let gate = StartGate::new();
        {
            let Claim::Own(_claim) = gate.claim_or_join(BUDGET, || async { false }).await else {
                panic!("frei")
            };
            assert!(gate.lock().running.is_some());
        }
        assert!(matches!(
            gate.claim_or_join(BUDGET, || async { false }).await,
            Claim::Own(_)
        ));
    }

    #[tokio::test]
    async fn wartender_bekommt_genau_das_ergebnis_seiner_startgeneration() {
        let f = Fixture::new();
        let Claim::Own(erster) = f.gate.claim_or_join(BUDGET, || async { false }).await else {
            panic!("frei")
        };
        // Der Wartende wartet auf Generation 1 (current_thread: er laeuft erst,
        // wenn der Test das erste Mal abgibt).
        let wartender = {
            let g = f.gate.clone();
            tokio::spawn(async move {
                match g.claim_or_join(BUDGET, || async { true }).await {
                    Claim::Own(_) => Err("Gate uebernommen".to_string()),
                    Claim::Joined(result) => result,
                }
            })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        // Generation 1 scheitert, Generation 2 laeuft und gelingt, BEVOR der
        // Wartende wieder zum Zug kommt (kein await dazwischen).
        erster.finish(&Err("Fehler der ersten Generation".to_string()));
        let Claim::Own(zweiter) = f.gate.claim_or_join(BUDGET, || async { false }).await else {
            panic!("frei")
        };
        zweiter.finish(&Ok(()));
        assert_eq!(
            wartender.await.unwrap(),
            Err("Fehler der ersten Generation".to_string()),
            "der Erstfehler darf nicht von einer spaeteren Generation ueberschrieben werden"
        );
    }

    #[tokio::test]
    async fn ergebnis_geht_nicht_verloren_auch_nach_vielen_spaeteren_starts() {
        let f = Fixture::new();
        let Claim::Own(erster) = f.gate.claim_or_join(BUDGET, || async { false }).await else {
            panic!("frei")
        };
        let wartender = {
            let g = f.gate.clone();
            tokio::spawn(async move {
                // Gesundheitsabfrage meldet "Server antwortet": darf den
                // Erstfehler nicht in Erfolg verwandeln.
                match g.claim_or_join(BUDGET, || async { true }).await {
                    Claim::Own(_) => Err("Gate uebernommen".to_string()),
                    Claim::Joined(result) => result,
                }
            })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        erster.finish(&Err("Fehler der ersten Generation".to_string()));
        for _ in 0..100 {
            let Claim::Own(spaeter) = f.gate.claim_or_join(BUDGET, || async { false }).await
            else {
                panic!("frei")
            };
            spaeter.finish(&Ok(()));
        }
        assert_eq!(
            wartender.await.unwrap(),
            Err("Fehler der ersten Generation".to_string())
        );
    }
}
