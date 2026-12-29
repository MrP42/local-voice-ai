//! Abo-Nutzung nur auf Anforderung. Die Abfrage bleibt auch bei einem
//! abgebrochenen UI-Aufruf fuer die anderen Wartenden erhalten.
mod auswertung;
mod prozess;

use std::collections::HashMap;
use std::sync::Mutex;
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
type Antwort = watch::Receiver<Option<AboNutzung>>;

enum Eintrag {
    Laeuft(Antwort),
    Fertig(Instant, AboNutzung),
}

static CACHE: Lazy<Mutex<HashMap<Schluessel, Eintrag>>> = Lazy::new(|| Mutex::new(HashMap::new()));

fn starten(
    schluessel: Schluessel,
    abfragen: impl FnOnce(Cli, Instant) -> AboNutzung + Send + 'static,
) -> Antwort {
    let (sender, empfaenger) = watch::channel(None);
    let cli = schluessel.1;
    let ende = Instant::now() + FRIST;
    tokio::spawn(async move {
        let arbeit = tokio::task::spawn_blocking(move || abfragen(cli, ende));
        let ergebnis = match tokio::time::timeout_at(ende.into(), arbeit).await {
            Ok(Ok(nutzung)) => nutzung,
            _ => AboNutzung::neu(cli, "nicht_verfuegbar"),
        };
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        cache.insert(
            schluessel,
            Eintrag::Fertig(Instant::now(), ergebnis.clone()),
        );
        sender.send_replace(Some(ergebnis));
    });
    empfaenger
}

pub(crate) async fn nutzung(connection_id: String, cli: Cli, frisch: bool) -> AboNutzung {
    mit_cache(connection_id, cli, frisch, prozess::abfragen).await
}

async fn mit_cache(
    connection_id: String,
    cli: Cli,
    frisch: bool,
    abfragen: impl FnOnce(Cli, Instant) -> AboNutzung + Send + 'static,
) -> AboNutzung {
    let schluessel = (connection_id, cli);
    let mut empfaenger = {
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|_, eintrag| match eintrag {
            Eintrag::Laeuft(_) => true,
            Eintrag::Fertig(zeit, _) => zeit.elapsed() < TTL,
        });
        match cache.get(&schluessel) {
            Some(Eintrag::Laeuft(lauf)) => lauf.clone(),
            Some(Eintrag::Fertig(_, wert)) if !frisch => {
                return wert.clone().aktuell(chrono::Utc::now().timestamp());
            }
            _ => {
                let lauf = starten(schluessel.clone(), abfragen);
                cache.insert(schluessel, Eintrag::Laeuft(lauf.clone()));
                lauf
            }
        }
    };
    let wert = empfaenger
        .wait_for(Option::is_some)
        .await
        .ok()
        .and_then(|antwort| (*antwort).clone())
        .unwrap_or_else(|| AboNutzung::neu(cli, "nicht_verfuegbar"));
    wert.aktuell(chrono::Utc::now().timestamp())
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
            mit_cache(id.to_owned(), Cli::Claude, frisch, move |cli, _| {
                anzahl.fetch_add(1, Ordering::SeqCst);
                AboNutzung::neu(cli, "ok")
            })
        };
        let (a, b) = tokio::join!(abruf("test-a", true), abruf("test-a", true));
        assert_eq!(a.status, "ok");
        assert_eq!(b.status, "ok");
        assert_eq!(anzahl.load(Ordering::SeqCst), 1);
        abruf("test-a", false).await;
        assert_eq!(anzahl.load(Ordering::SeqCst), 1);
        abruf("test-a", true).await;
        abruf("test-b", false).await;
        assert_eq!(anzahl.load(Ordering::SeqCst), 3);
    }

    #[test]
    #[ignore = "Fragt beide installierten CLIs einmal mit der vorhandenen Anmeldung ab"]
    fn handtest_abo_nutzung() {
        for cli in [Cli::Claude, Cli::Codex] {
            let wert = prozess::abfragen(cli, Instant::now() + FRIST);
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
