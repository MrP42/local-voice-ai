//! Abo-Nutzung nur auf Anforderung. Der letzte Wartende beendet die Abfrage.
mod auswertung;
mod prozess;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use tokio::sync::watch;

use super::cli::Cli;

#[derive(Clone, serde::Serialize, specta::Type)]
pub struct AboNutzung {
    pub anbieter: String,
    pub status: String,
    pub fenster: Vec<AboFenster>,
    pub stand: i64,
}

#[derive(Clone, serde::Serialize, specta::Type)]
pub struct AboFenster {
    pub art: String,
    pub fuer: Option<String>,
    pub prozent: f64,
    pub zurueck_um: Option<i64>,
    pub dauer_min: Option<i64>,
}

impl AboNutzung {
    fn neu(cli: Cli, status: &str) -> Self {
        Self {
            anbieter: match cli {
                Cli::Claude => "claude",
                Cli::Codex => "codex",
            }
            .into(),
            status: status.into(),
            fenster: Vec::new(),
            stand: chrono::Utc::now().timestamp(),
        }
    }

    fn aktuell(mut self, jetzt: i64) -> Self {
        self.fenster
            .retain(|f| f.zurueck_um.is_none_or(|ende| ende > jetzt));
        self
    }
}

const TTL: Duration = Duration::from_secs(60);
const FRIST: Duration = Duration::from_secs(15);

type Schluessel = (String, Cli);
pub(crate) type Ergebnis = Result<AboNutzung, &'static str>;
type Sender = Arc<watch::Sender<Option<Ergebnis>>>;
type Antwort = watch::Receiver<Option<Ergebnis>>;

enum Eintrag {
    Laeuft(Sender),
    Fertig(Instant, AboNutzung),
}

static CACHE: Lazy<Mutex<HashMap<Schluessel, Eintrag>>> = Lazy::new(|| Mutex::new(HashMap::new()));

#[cfg(test)]
pub(crate) use prozess::mit_startpruefung;
pub(crate) use prozess::{abfragen, beenden};

fn starten(
    schluessel: Schluessel,
    abfragen: impl FnOnce(Cli, Instant, &dyn Fn() -> bool) -> Ergebnis + Send + 'static,
) -> (Sender, Antwort) {
    let (sender, empfaenger) = watch::channel(None);
    let sender = Arc::new(sender);
    let lauf = sender.clone();
    let cli = schluessel.1;
    let ende = Instant::now() + FRIST;
    tokio::spawn(async move {
        let arbeit = lauf.clone();
        let abfrage =
            tokio::task::spawn_blocking(move || abfragen(cli, ende, &|| arbeit.is_closed()));
        let ergebnis = tokio::time::timeout_at(ende.into(), abfrage).await;
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        // Ein neuer Abruf kann einen abgebrochenen Lauf bereits ersetzt haben.
        if matches!(cache.get(&schluessel), Some(Eintrag::Laeuft(s)) if Arc::ptr_eq(s, &lauf)) {
            match &ergebnis {
                Ok(Ok(Ok(wert))) if !lauf.is_closed() => {
                    cache.insert(schluessel, Eintrag::Fertig(Instant::now(), wert.clone()));
                }
                _ => {
                    cache.remove(&schluessel);
                }
            }
        }
        let antwort = match ergebnis {
            Ok(Ok(wert)) => wert,
            _ => Ok(AboNutzung::neu(cli, "nicht_verfuegbar")),
        };
        lauf.send_replace(Some(antwort));
    });
    (sender, empfaenger)
}

pub(crate) async fn nutzung(
    connection_id: String,
    cli: Cli,
    frisch: bool,
    abfragen: impl FnOnce(Cli, Instant, &dyn Fn() -> bool) -> Ergebnis + Send + 'static,
) -> Ergebnis {
    if prozess::beendet() {
        return Err("nicht_verfuegbar");
    }
    let schluessel = (connection_id, cli);
    let mut empfaenger = {
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|_, eintrag| match eintrag {
            Eintrag::Laeuft(sender) => !sender.is_closed(),
            Eintrag::Fertig(zeit, _) => zeit.elapsed() < TTL,
        });
        match cache.get(&schluessel) {
            Some(Eintrag::Laeuft(sender)) => sender.subscribe(),
            Some(Eintrag::Fertig(_, wert)) if !frisch => {
                return Ok(wert.clone().aktuell(chrono::Utc::now().timestamp()));
            }
            _ => {
                let (sender, empfaenger) = starten(schluessel.clone(), abfragen);
                cache.insert(schluessel, Eintrag::Laeuft(sender));
                empfaenger
            }
        }
    };
    let wert = empfaenger
        .wait_for(Option::is_some)
        .await
        .ok()
        .and_then(|antwort| (*antwort).clone())
        .unwrap_or_else(|| Ok(AboNutzung::neu(cli, "nicht_verfuegbar")))?;
    Ok(wert.aktuell(chrono::Utc::now().timestamp()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cache_teilt_laufende_abfragen_und_beachtet_frisch() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let anzahl = Arc::new(AtomicUsize::new(0));
        let abruf = |id: &str, frisch| {
            let anzahl = anzahl.clone();
            nutzung(id.to_owned(), Cli::Claude, frisch, move |cli, _, _| {
                anzahl.fetch_add(1, Ordering::SeqCst);
                Ok(AboNutzung::neu(cli, "ok"))
            })
        };
        let (a, b) = tokio::join!(abruf("test-a", true), abruf("test-a", true));
        assert_eq!(a.unwrap().status, "ok");
        assert_eq!(b.unwrap().status, "ok");
        assert_eq!(anzahl.load(Ordering::SeqCst), 1);
        abruf("test-a", false).await.unwrap();
        assert_eq!(anzahl.load(Ordering::SeqCst), 1);
        abruf("test-a", true).await.unwrap();
        abruf("test-b", false).await.unwrap();
        assert_eq!(anzahl.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn letzter_wartender_bricht_ab() {
        let (bereit, gestartet) = tokio::sync::oneshot::channel();
        let (fertig, beendet) = tokio::sync::oneshot::channel();
        let abruf = tokio::spawn(nutzung(
            "test-abbruch".into(),
            Cli::Claude,
            false,
            move |cli, ende, abbruch| {
                let _ = bereit.send(());
                while !abbruch() && Instant::now() < ende {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let _ = fertig.send(abbruch());
                Ok(AboNutzung::neu(cli, "nicht_verfuegbar"))
            },
        ));
        gestartet.await.unwrap();
        abruf.abort();
        assert!(tokio::time::timeout(Duration::from_secs(5), beendet)
            .await
            .unwrap()
            .unwrap());
    }

    #[test]
    #[ignore = "Fragt beide installierten CLIs einmal mit der vorhandenen Anmeldung ab"]
    fn handtest_abo_nutzung() {
        for cli in [Cli::Claude, Cli::Codex] {
            let wert =
                prozess::abfragen(cli, Instant::now() + FRIST, &|| false, &|| Ok(())).unwrap();
            if wert.fenster.is_empty() {
                println!("anbieter={} status={}", wert.anbieter, wert.status);
            }
            for f in wert.fenster {
                println!(
                    "anbieter={} status={} art={} prozent={} zurueck_um={:?}",
                    wert.anbieter, wert.status, f.art, f.prozent, f.zurueck_um
                );
            }
        }
    }
}
