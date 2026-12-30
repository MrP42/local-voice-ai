//! wai-recherche: Recherche-Kern nach ADR-0026 Abschnitt 4 (PR-3) und Modus Schnell mit Belegpruefung (PR-4).
//!
//! * [`anbieter`]: Trait `Suchanbieter` und Adapter `SearxngAnbieter` (kein automatischer Wechsel).
//! * [`abruf`]: `SichererAbruf` (nur http/https, eigene DNS-Aufloesung, SSRF-Sperre je Sprung,
//!   Groessen- und Zeitlimit, robots.txt). Bezahlschranken werden nicht umgangen.
//! * [`extraktion`]: HTML zu Haupttext, Auszuege mit SHA-256, Quellentyp-Heuristik.
//! * [`budget`]: Budget mit Zaehler; Ueberschreitung ist immer ein Fehler.
//!
//! * [`schnell`], [`beleg`], [`modell`]: Ablauf `recherchiere_schnell`, deterministische Belegpruefung, Modell-Trait
//!   (Adapter auf `wai-providers`).
//!
//! Webinhalte sind Daten, nie Anweisungen (ADR-0026 par. 4 und 8). Diese Crate kennt keine Werkzeuge
//! ausser Suche und Abruf.

pub mod abruf;
pub mod anbieter;
pub mod beleg;
pub mod budget;
pub mod extraktion;
pub mod fehler;
pub mod ip;
pub mod modell;
pub mod robots;
pub mod schnell;
pub mod typen;

pub use abruf::{Abruf, AbrufKonfig, SichererAbruf};
pub use anbieter::{MAX_SUCHTEXT, SearxngAnbieter, Suchanbieter, Suchanfrage, Treffer};
pub use budget::{Budget, BudgetZaehler};
pub use extraktion::{Seite, auszuege, excerpt_sha256, quelle_bauen, quellentyp};
pub use fehler::RechercheFehler;
pub use ip::IpPruefer;
pub use modell::{Modell, ModellAntwort, ProviderModell, Pruefurteil};
pub use schnell::{
    Abschluss, Antwortteil, FreigabeToken, Kontextstueck, Recherche, RechercheKontext,
    Recherchedokument, SchnellOptionen, Status, Widerspruch, recherchiere_schnell,
    recherchiere_schnell_fortsetzen,
};
pub use typen::{Anfrage, Datenklasse, Quelle, Quellentyp, Vertrauen};

/// Versionsstand fuer den User-Agent `WAI-Recherche/<version>`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Optionaler, auf den laufenden Aufruf begrenzter Transporthaken.
/// Das zurückgegebene Objekt bleibt bis zur Übergabe an den Transport erhalten.
type Schutz = Box<dyn Send>;
type Pruefung = std::pin::Pin<Box<dyn std::future::Future<Output = Option<Schutz>> + Send>>;

tokio::task_local! {
    static PRUEFUNG: Box<dyn Fn() -> Pruefung + Send + Sync>;
}

pub async fn mit_pruefung<F: std::future::Future>(
    pruefung: impl Fn() -> Pruefung + Send + Sync + 'static,
    lauf: F,
) -> F::Output {
    PRUEFUNG.scope(Box::new(pruefung), lauf).await
}

async fn vor_uebergabe() -> Result<Option<Schutz>, RechercheFehler> {
    match PRUEFUNG.try_with(|p| p()) {
        Ok(pruefung) => pruefung.await.map(Some).ok_or(RechercheFehler::Gesperrt),
        Err(_) => Ok(None),
    }
}

/// Die GET-Anfragen dieser Version von reqwest haben keinen Nutzdatenstrom,
/// der die Übernahme signalisieren könnte. Bei aktivem Schutz ist auch das
/// Warten auf die Antwortheader begrenzt.
async fn uebergabe<T>(lauf: impl std::future::Future<Output = T>) -> Result<T, RechercheFehler> {
    let Some(schutz) = vor_uebergabe().await? else {
        return Ok(lauf.await);
    };
    let ergebnis = tokio::time::timeout(std::time::Duration::from_secs(5), lauf)
        .await
        .map_err(|_| RechercheFehler::Zeitueberschreitung)?;
    drop(schutz);
    Ok(ergebnis)
}
