//! Vorprüfung je Transportversuch (lva#1242 X1, Codex-Auflage HOCH).
//!
//! Wer Projektdaten sendet, legt für die Dauer des Versands eine Prüfung in den Task
//! ([`mit`]). Der Versand ruft sie vor **jedem** Transportversuch, auch bei einer Wiederholung
//! (etwa ohne Streaming), und nach der Verbindungsvorbereitung (Proxyermittlung) noch einmal. Sagt
//! sie nein, geht nichts mehr hinaus: `Gesperrt` mit [`grund::PROJEKT_GEAENDERT`], terminal, ohne
//! weiteren Versuch. Ein schon begonnener Transport bleibt unvermeidbar.
//!
//! Ohne gesetzte Prüfung (alle anderen Zwecke) ändert sich nichts.

use super::fehler::{grund, VersandFehler};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Die Prüfung: `true` heißt, der Versand darf (weiter) hinaus.
pub type Vorpruefung = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync>;

tokio::task_local! {
    static VORPRUEFUNG: Vorpruefung;
}

/// Führt `f` mit der Prüfung `p` aus; jeder Transportversuch darin fragt sie vorher.
pub async fn mit<F: Future>(p: Vorpruefung, f: F) -> F::Output {
    VORPRUEFUNG.scope(p, f).await
}

/// Fragt die Prüfung des Tasks, falls eine gesetzt ist.
pub(super) async fn pruefen() -> Result<(), VersandFehler> {
    let Ok(p) = VORPRUEFUNG.try_with(Arc::clone) else {
        return Ok(());
    };
    if p().await {
        Ok(())
    } else {
        Err(VersandFehler::gesperrt(grund::PROJEKT_GEAENDERT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    #[tokio::test]
    async fn ohne_pruefung_frei_mit_pruefung_je_aufruf_frisch() {
        assert!(pruefen().await.is_ok());
        let frei = Arc::new(AtomicBool::new(true));
        let gefragt = Arc::new(AtomicU32::new(0));
        let (f, g) = (frei.clone(), gefragt.clone());
        let p: Vorpruefung = Arc::new(move || {
            let (f, g) = (f.clone(), g.clone());
            Box::pin(async move {
                g.fetch_add(1, Ordering::SeqCst);
                f.load(Ordering::SeqCst)
            })
        });
        mit(p, async {
            assert!(pruefen().await.is_ok());
            frei.store(false, Ordering::SeqCst);
            assert!(matches!(
                pruefen().await,
                Err(VersandFehler::Gesperrt {
                    grund: grund::PROJEKT_GEAENDERT,
                    ..
                })
            ));
        })
        .await;
        assert_eq!(gefragt.load(Ordering::SeqCst), 2);
        assert!(pruefen().await.is_ok(), "nur im Task des Versands");
    }
}
