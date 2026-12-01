//! Startsperre der Fish-Engine: genau EIN Startversuch zur Zeit, jeder weitere
//! Auftrag WARTET auf diesen Start (#987).
//!
//! Vorher meldete der zweite Ausloeser (etwa die Live-Sprechwarteschlange
//! nach einem Positionswechsel waehrend des Kaltstarts) sofort "Der Server
//! startet bereits", statt auf den laufenden Start zu warten; die Wiedergabe
//! musste neu angestossen werden. Die Sperre bleibt atomar (kein zweiter
//! Server, siehe 21.08.2026), nur der Umgang mit dem Verlierer ist ein anderer.
//!
//! Das Modul haengt bewusst nur an `std` und `tokio`, damit die Nebenlaeufigkeit
//! ohne Tauri-Anwendung testbar ist.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::Notify;

/// Meldung, wenn der Start, auf den gewartet wurde, vom Nutzer abgebrochen wurde.
pub const START_ABGEBROCHEN: &str = "Start abgebrochen";

#[derive(Default)]
pub struct StartGate {
    claimed: AtomicBool,
    released: Notify,
}

/// Haelt die Startsperre, solange ein Startversuch laeuft, und gibt sie beim
/// Verlassen wieder frei -- auch auf jedem Fehlerpfad. Genau deshalb ein
/// Drop-Typ und kein Flag von Hand: ein vergessener Ruecksetzer bedeutete,
/// dass der Server nie wieder startet. Beim Freigeben werden alle Wartenden
/// geweckt.
pub struct StartClaim<'a>(&'a StartGate);

impl Drop for StartClaim<'_> {
    fn drop(&mut self) {
        self.0.claimed.store(false, Ordering::Release);
        self.0.released.notify_waiters();
    }
}

/// Ergebnis von [`StartGate::claim_or_join`].
pub enum Claim<'a> {
    /// Die Sperre gehoert jetzt dem Aufrufer: er startet den Server selbst.
    Own(StartClaim<'a>),
    /// Ein anderer Start ist fertig geworden (oder abgebrochen); der Aufrufer
    /// ist damit erledigt und gibt dieses Ergebnis zurueck.
    Joined(Result<(), String>),
}

impl StartGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// Atomar beanspruchen; `None`, wenn ein Start laeuft.
    pub fn try_claim(&self) -> Option<StartClaim<'_>> {
        self.claimed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| StartClaim(self))
    }

    pub fn is_claimed(&self) -> bool {
        self.claimed.load(Ordering::Acquire)
    }

    /// Wartet, bis die Sperre frei ist. Das `Notified` wird VOR der Pruefung
    /// angemeldet: ein Freigeben dazwischen geht nicht verloren.
    pub async fn wait_released(&self) {
        loop {
            let notified = self.released.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !self.is_claimed() {
                return;
            }
            notified.await;
        }
    }

    /// Sperre beanspruchen oder auf den laufenden Start warten.
    ///
    /// Nach dem Warten gilt: Hat der Nutzer waehrenddessen abgebrochen
    /// (`stop_requested`), endet auch der wartende Auftrag mit
    /// [`START_ABGEBROCHEN`] und startet NICHTS neu. Sonst prueft `server_ready`,
    /// ob der Start geglueckt ist; dann ist der Auftrag erledigt. Nur wenn der
    /// Start gescheitert ist, probiert der Wartende es selbst (oder reiht sich
    /// hinter einen dritten Auftrag, der inzwischen gestartet hat).
    pub async fn claim_or_join<'a, F, Fut>(
        &'a self,
        stop_requested: &AtomicBool,
        mut server_ready: F,
    ) -> Claim<'a>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = bool>,
    {
        loop {
            if let Some(claim) = self.try_claim() {
                return Claim::Own(claim);
            }
            self.wait_released().await;
            if stop_requested.load(Ordering::Acquire) {
                return Claim::Joined(Err(START_ABGEBROCHEN.to_string()));
            }
            if server_ready().await {
                return Claim::Joined(Ok(()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;
    use std::time::Duration;

    /// Attrappe fuer `try_start_server`: Sperre nehmen, "starten", Ergebnis
    /// merken. `up` ist der Zustand "Server antwortet".
    async fn start_like_manager(
        gate: &StartGate,
        stop: &AtomicBool,
        up: &AtomicBool,
        spawns: &AtomicUsize,
        start_ms: u64,
        start_ok: bool,
    ) -> Result<(), String> {
        let _claim = match gate
            .claim_or_join(stop, || async { up.load(Ordering::Acquire) })
            .await
        {
            Claim::Own(claim) => claim,
            Claim::Joined(result) => return result,
        };
        stop.store(false, Ordering::Release);
        spawns.fetch_add(1, Ordering::AcqRel);
        tokio::time::sleep(Duration::from_millis(start_ms)).await;
        if stop.load(Ordering::Acquire) {
            return Err(START_ABGEBROCHEN.to_string());
        }
        if start_ok {
            up.store(true, Ordering::Release);
            Ok(())
        } else {
            Err("Start gescheitert".to_string())
        }
    }

    #[tokio::test]
    async fn zweiter_auftrag_wartet_auf_laufenden_start_und_ist_danach_erfolgreich() {
        let gate = Arc::new(StartGate::new());
        let stop = Arc::new(AtomicBool::new(false));
        let up = Arc::new(AtomicBool::new(false));
        let spawns = Arc::new(AtomicUsize::new(0));

        let erster = {
            let (g, s, u, n) = (gate.clone(), stop.clone(), up.clone(), spawns.clone());
            tokio::spawn(async move { start_like_manager(&g, &s, &u, &n, 150, true).await })
        };
        while !gate.is_claimed() {
            tokio::task::yield_now().await;
        }
        // Ersatzauftrag waehrend desselben Starts: darf NICHT sofort scheitern.
        let zweiter = {
            let (g, s, u, n) = (gate.clone(), stop.clone(), up.clone(), spawns.clone());
            tokio::spawn(async move { start_like_manager(&g, &s, &u, &n, 150, true).await })
        };
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!zweiter.is_finished(), "der zweite Auftrag muss warten");

        assert_eq!(erster.await.unwrap(), Ok(()));
        assert_eq!(zweiter.await.unwrap(), Ok(()));
        assert_eq!(spawns.load(Ordering::Acquire), 1, "genau EIN Serverstart");
        assert!(!gate.is_claimed());
    }

    #[tokio::test]
    async fn mehrere_wartende_werden_alle_mit_einem_start_bedient() {
        let gate = Arc::new(StartGate::new());
        let stop = Arc::new(AtomicBool::new(false));
        let up = Arc::new(AtomicBool::new(false));
        let spawns = Arc::new(AtomicUsize::new(0));
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let (g, s, u, n) = (gate.clone(), stop.clone(), up.clone(), spawns.clone());
            tasks.push(tokio::spawn(async move {
                start_like_manager(&g, &s, &u, &n, 100, true).await
            }));
        }
        for task in tasks {
            assert_eq!(task.await.unwrap(), Ok(()));
        }
        assert_eq!(spawns.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn abbruch_waehrend_des_wartens_startet_nichts_neu() {
        let gate = Arc::new(StartGate::new());
        let stop = Arc::new(AtomicBool::new(false));
        let up = Arc::new(AtomicBool::new(false));
        let spawns = Arc::new(AtomicUsize::new(0));

        let erster = {
            let (g, s, u, n) = (gate.clone(), stop.clone(), up.clone(), spawns.clone());
            tokio::spawn(async move { start_like_manager(&g, &s, &u, &n, 150, true).await })
        };
        while !gate.is_claimed() {
            tokio::task::yield_now().await;
        }
        let zweiter = {
            let (g, s, u, n) = (gate.clone(), stop.clone(), up.clone(), spawns.clone());
            tokio::spawn(async move { start_like_manager(&g, &s, &u, &n, 150, true).await })
        };
        tokio::time::sleep(Duration::from_millis(30)).await;
        stop.store(true, Ordering::Release);

        assert_eq!(erster.await.unwrap(), Err(START_ABGEBROCHEN.to_string()));
        assert_eq!(zweiter.await.unwrap(), Err(START_ABGEBROCHEN.to_string()));
        assert_eq!(spawns.load(Ordering::Acquire), 1);
        assert!(!gate.is_claimed());
    }

    #[tokio::test]
    async fn gescheiterter_start_laesst_den_wartenden_selbst_starten() {
        let gate = Arc::new(StartGate::new());
        let stop = Arc::new(AtomicBool::new(false));
        let up = Arc::new(AtomicBool::new(false));
        let spawns = Arc::new(AtomicUsize::new(0));

        let erster = {
            let (g, s, u, n) = (gate.clone(), stop.clone(), up.clone(), spawns.clone());
            tokio::spawn(async move { start_like_manager(&g, &s, &u, &n, 100, false).await })
        };
        while !gate.is_claimed() {
            tokio::task::yield_now().await;
        }
        let zweiter = {
            let (g, s, u, n) = (gate.clone(), stop.clone(), up.clone(), spawns.clone());
            tokio::spawn(async move { start_like_manager(&g, &s, &u, &n, 50, true).await })
        };
        assert_eq!(erster.await.unwrap(), Err("Start gescheitert".to_string()));
        assert_eq!(zweiter.await.unwrap(), Ok(()));
        assert_eq!(spawns.load(Ordering::Acquire), 2);
    }

    #[tokio::test]
    async fn sperre_wird_auch_beim_drop_ohne_ergebnis_frei() {
        let gate = StartGate::new();
        {
            let _claim = gate.try_claim().expect("frei");
            assert!(gate.try_claim().is_none(), "zweite Sperre darf es nicht geben");
        }
        assert!(gate.try_claim().is_some());
    }
}
