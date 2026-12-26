//! Vorprüfung je Transportversuch (lva#1242 X1, Codex-Auflage HOCH).
//!
//! Wer Projektdaten sendet, legt für die Dauer des Versands eine Prüfung in den Task
//! ([`mit`]). Der Versand ruft sie vor **jedem** Transportversuch, auch bei einer Wiederholung
//! (etwa ohne Streaming), und nach der Verbindungsvorbereitung (Proxyermittlung) noch einmal. Sagt
//! sie nein, geht nichts mehr hinaus: `Gesperrt` mit [`grund::PROJEKT_GEAENDERT`], terminal, ohne
//! weiteren Versuch. Ein schon begonnener Transport bleibt unvermeidbar.
//!
//! Pflicht: Trägt ein Auftrag die Anweisungen eines Projektraums ([`RAUM_MARKE`]), muss eine Prüfung
//! gesetzt sein ([`pflicht`]); sonst wird gesperrt. Die CLI startet ihren Prozess in einem
//! Blocking-Thread; dorthin reist die Prüfung ausdrücklich als `CallOptions::vorstart`
//! ([`fuer_blockierend`]) und wird unmittelbar vor dem Prozessstart gefragt.
//!
//! Ohne gesetzte Prüfung und ohne Raum-Anweisung (alle anderen Zwecke) ändert sich nichts.
//!
//! An denselben Stellen fragt der Versand die Seiten des Tasks ([`crate::seitenschutz`]): Text einer
//! Vorlesen-Seite geht nur an ein Ziel außerhalb dieses Rechners, wenn die Seite jetzt höchstens
//! „intern“ ist (`Gesperrt` mit [`grund::SEITE_NICHT_FREIGEGEBEN`]).

use super::fehler::{grund, VersandFehler};
use super::ziel::ZielArt;
use crate::llm_client::StreamMessage;
use crate::managers::llm::cli::Vorstart;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Die Prüfung: `true` heißt, der Versand darf (weiter) hinaus.
pub type Vorpruefung = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync>;

tokio::task_local! {
    static VORPRUEFUNG: Vorpruefung;
}

/// Beginn des abgegrenzten Blocks der Raum-Anweisungen (`projekte::tor::raum_anweisungen_text`). Der
/// Inhalt ist maskiert und kann die Marke nicht nachbilden.
pub const RAUM_MARKE: &str = "<<<raumanweisungen>>>";

/// Ein Auftrag mit Raum-Anweisungen ohne gesetzte Prüfung wird gesperrt, damit kein Weg sie still
/// auslässt.
pub(crate) fn pflicht(nachrichten: &[StreamMessage]) -> Result<(), VersandFehler> {
    let gesetzt = VORPRUEFUNG.try_with(|_| ()).is_ok();
    if !gesetzt && nachrichten.iter().any(|n| n.content.contains(RAUM_MARKE)) {
        return Err(VersandFehler::gesperrt(grund::PROJEKT_GEAENDERT));
    }
    Ok(())
}

/// Die Prüfung des Tasks als synchroner Aufruf für einen Blocking-Thread (CLI-Prozessstart). Die
/// Prüfung selbst läuft in einer Aufgabe der Laufzeit; der Thread wartet auf ihre Antwort. Muss im
/// Task des Versands (innerhalb von [`mit`]) und in einer Tokio-Laufzeit gerufen werden.
///
/// Eine CLI zählt als Ziel außerhalb dieses Rechners: die Seiten des Tasks werden mitgeprüft.
pub(crate) fn fuer_blockierend() -> Option<Vorstart> {
    let seiten = crate::seitenschutz::aktuell();
    let projekt = VORPRUEFUNG.try_with(Arc::clone).ok().map(|p| {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<tokio::sync::oneshot::Sender<bool>>(1);
        tokio::spawn(async move {
            while let Some(antwort) = rx.recv().await {
                let _ = antwort.send(p().await);
            }
        });
        tx
    });
    if seiten.is_none() && projekt.is_none() {
        return None;
    }
    Some(Vorstart(Arc::new(move || {
        if seiten.as_ref().is_some_and(|s| s.cloud_erlaubt().is_err()) {
            return false;
        }
        projekt.as_ref().map_or(true, |tx| {
            let (antwort, ergebnis) = tokio::sync::oneshot::channel();
            tx.blocking_send(antwort).is_ok() && ergebnis.blocking_recv().unwrap_or(false)
        })
    })))
}

/// Führt `f` mit der Prüfung `p` aus; jeder Transportversuch darin fragt sie vorher.
pub async fn mit<F: Future>(p: Vorpruefung, f: F) -> F::Output {
    VORPRUEFUNG.scope(p, f).await
}

/// Fragt die Prüfung des Tasks, falls eine gesetzt ist, und für ein Ziel außerhalb dieses Rechners
/// die Seiten des Tasks.
pub(crate) async fn pruefen(art: ZielArt) -> Result<(), VersandFehler> {
    if art != ZielArt::Lokal && crate::seitenschutz::cloud_pruefen().is_err() {
        return Err(VersandFehler::gesperrt(grund::SEITE_NICHT_FREIGEGEBEN));
    }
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
        assert!(pruefen(ZielArt::Cloud).await.is_ok());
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
            assert!(pruefen(ZielArt::Cloud).await.is_ok());
            frei.store(false, Ordering::SeqCst);
            assert!(matches!(
                pruefen(ZielArt::Cloud).await,
                Err(VersandFehler::Gesperrt {
                    grund: grund::PROJEKT_GEAENDERT,
                    ..
                })
            ));
        })
        .await;
        assert_eq!(gefragt.load(Ordering::SeqCst), 2);
        assert!(
            pruefen(ZielArt::Cloud).await.is_ok(),
            "nur im Task des Versands"
        );
    }

    #[tokio::test]
    async fn raum_anweisungen_ohne_pruefung_werden_gesperrt() {
        let mit_raum = [
            StreamMessage::new("system", "S"),
            StreamMessage::new("user", format!("Kopf\n{RAUM_MARKE}\nKnapp.")),
        ];
        let ohne = [StreamMessage::new("user", "Frage")];
        assert!(pflicht(&ohne).is_ok());
        assert!(matches!(
            pflicht(&mit_raum),
            Err(VersandFehler::Gesperrt {
                grund: grund::PROJEKT_GEAENDERT,
                ..
            })
        ));
        let p: Vorpruefung = Arc::new(|| Box::pin(async { true }));
        mit(p, async { assert!(pflicht(&mit_raum).is_ok()) }).await;
    }

    /// lva#1242: Seitentext geht nur an ein Cloud-Ziel, solange die Seite jetzt höchstens
    /// „intern“ ist; lokale Ziele bleiben frei; die CLI prüft vor dem Prozessstart frisch.
    #[tokio::test]
    async fn seiten_des_tasks_sperren_cloud_ziele_je_versuch_frisch() {
        use crate::seitenschutz::Seitenpruefung;
        use wai_projekte::Klasse;
        let klasse = Arc::new(std::sync::Mutex::new(Some(Klasse::Internal)));
        let k = klasse.clone();
        let seite = Seitenpruefung::neu(["s1".into()], Arc::new(move |_| *k.lock().unwrap()));
        crate::seitenschutz::mit(seite, async {
            assert!(pruefen(ZielArt::Cloud).await.is_ok());
            let vorstart = fuer_blockierend().expect("Seiten gesetzt");
            let v = vorstart.clone();
            assert!(tokio::task::spawn_blocking(move || (v.0)()).await.unwrap());
            *klasse.lock().unwrap() = Some(Klasse::Special);
            assert!(matches!(
                pruefen(ZielArt::Cloud).await,
                Err(VersandFehler::Gesperrt {
                    grund: grund::SEITE_NICHT_FREIGEGEBEN,
                    ..
                })
            ));
            assert!(pruefen(ZielArt::Lokal).await.is_ok(), "lokal bleibt frei");
            assert!(!tokio::task::spawn_blocking(move || (vorstart.0)())
                .await
                .unwrap());
            *klasse.lock().unwrap() = None;
            assert!(
                pruefen(ZielArt::Cloud).await.is_err(),
                "nicht eingestuft sperrt"
            );
        })
        .await;
    }

    #[tokio::test]
    async fn die_pruefung_erreicht_den_blocking_thread_und_fragt_frisch() {
        assert!(fuer_blockierend().is_none());
        let frei = Arc::new(AtomicBool::new(true));
        let f = frei.clone();
        let p: Vorpruefung = Arc::new(move || {
            let f = f.clone();
            Box::pin(async move { f.load(Ordering::SeqCst) })
        });
        mit(p, async {
            let v = fuer_blockierend().expect("im Task gesetzt");
            let v2 = v.clone();
            assert!(tokio::task::spawn_blocking(move || (v2.0)()).await.unwrap());
            frei.store(false, Ordering::SeqCst);
            assert!(!tokio::task::spawn_blocking(move || (v.0)()).await.unwrap());
        })
        .await;
    }
}
