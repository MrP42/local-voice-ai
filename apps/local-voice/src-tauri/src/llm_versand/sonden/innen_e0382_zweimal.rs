//! Eine übergebene Freigabe ist verbraucht: die zweite Übergabe ist ein Zugriff nach dem Move.

use crate::llm_versand::pruefer::auftrag_uebergang;
use crate::llm_versand::quellen::Quellen;
use crate::llm_versand::ziel::Ziel;

fn uebergeben() {
    let ziel = Ziel::http("anbieter", "https://api.example.invalid/v1", "modell");
    let quellen = Quellen::keine();
    let freigabe = auftrag_uebergang(&ziel).freigabe;
    let erstes = freigabe.uebergabe(&ziel, &quellen);
    #[cfg(not(lva_sonde = "kontrolle"))]
    let zweites = freigabe.uebergabe(&ziel, &quellen);
    #[cfg(lva_sonde = "kontrolle")]
    let zweites = auftrag_uebergang(&ziel)
        .freigabe
        .uebergabe(&ziel, &quellen);
}

#[cfg(lva_sonde = "kontrolle")]
const _: () = super::kontrollmarke();
