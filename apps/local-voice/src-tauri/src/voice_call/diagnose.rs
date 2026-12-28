//! Eine inhaltsfreie Diagnose je fehlgeschlagenem Turn, auch vor dem Versand.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use once_cell::sync::Lazy;

mod protokoll;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Code {
    CliMissing,
    CliLogin,
    CliLimit,
    Zeitueberschreitung,
    Abgebrochen,
    TorVerworfen,
    SchutzGesperrt,
    NurLokal,
    Einstufung,
    AnbieterFehlt,
    Netz,
    Http(u16),
    Unbekannt,
}

impl Code {
    pub(super) fn text(self) -> String {
        match self {
            Self::CliMissing => "cli_missing",
            Self::CliLogin => "cli_login",
            Self::CliLimit => "cli_limit",
            Self::Zeitueberschreitung => "zeitueberschreitung",
            Self::Abgebrochen => "abgebrochen",
            Self::TorVerworfen => "tor_verworfen",
            Self::SchutzGesperrt => "schutz_gesperrt",
            Self::NurLokal => "nur_lokal",
            Self::Einstufung => "einstufung",
            Self::AnbieterFehlt => "anbieter_fehlt",
            Self::Netz => "netz",
            Self::Http(status) => return format!("http_status={status}"),
            Self::Unbekannt => "unbekannt",
        }.to_string()
    }

    pub(super) fn fehler(self) -> String {
        format!("voiceCall.fehler.{}", self.text())
    }
}

/// Übergangsfassade liefert noch Strings: nur feste Präfixe lesen, nie den Rest weiterreichen.
pub(super) fn code(roh: &str) -> Code {
    let text = roh.strip_prefix("voiceCall.fehler.").unwrap_or(roh);
    let kopf = text.split(':').next().unwrap_or_default();
    match kopf {
        "cli_missing" | "claude_not_native" => Code::CliMissing,
        "cli_login" | "cli_not_logged_in" => Code::CliLogin,
        "cli_limit" | "cli_limit_reached" => Code::CliLimit,
        "zeitueberschreitung" | "cli_timeout" => Code::Zeitueberschreitung,
        "abgebrochen" | "cli_cancelled" => Code::Abgebrochen,
        "tor_verworfen" => Code::TorVerworfen,
        "schutz_gesperrt" | "besprechung_cloud_gesperrt" | "projekt.ki_gesperrt" |
        "projekt.bindung" | "projekt.register" | "projekt.fremdkontext" |
        "projekt.ablage" | "projekt.stand_veraltet" => Code::SchutzGesperrt,
        "nur_lokal" | "projekt.ziel_lokal" | "projekt.ziel_compliance" => Code::NurLokal,
        "einstufung" | "projekt.klasse_ziel" | "projekt.anfrage" => Code::Einstufung,
        "anbieter_fehlt" | "projekt.kein_modell" | "projekt.ziel_fenster" |
        "projekt.modell_fehlt" | "projekt.modell_unlesbar" |
        "projekt.cloud_bestaetigen" => Code::AnbieterFehlt,
        "netz" => Code::Netz,
        _ if text.starts_with("Zeitlimit überschritten") => Code::Zeitueberschreitung,
        _ if text.starts_with("HTTP request failed:") => Code::Netz,
        _ => {
            let status = text.strip_prefix("API request failed with status ")
                .or_else(|| text.strip_prefix("request_failed: HTTP "))
                .or_else(|| text.strip_prefix("http_status="));
            status.and_then(|s| s.split_whitespace().next())
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|s| (100..=599).contains(s))
                .map(Code::Http).unwrap_or(Code::Unbekannt)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Weg { VorVersand, Cli, Http, Lokal }

struct Lauf {
    start: Instant, weg: Weg, frist: bool, gemeldet: bool, fertig: bool,
    fehler: Option<(Weg, Code)>,
}
type Geteilt = Arc<Mutex<Lauf>>;
static LAEUFE: Lazy<Mutex<HashMap<String, Geteilt>>> = Lazy::new(Default::default);
static FRISTEN: Lazy<Mutex<super::Vorgemerkt>> = Lazy::new(Default::default);
tokio::task_local! {
    static LAUF: Geteilt;
    static WEG: std::cell::Cell<Weg>;
}

fn gehoert_zu(turn: &str, id: &str) -> bool {
    turn == id || turn.strip_prefix(id).is_some_and(|s| s.starts_with('~'))
}

fn gespraechsturn(id: &str) -> &str {
    let id = id.split('~').next().unwrap_or(id);
    id.strip_suffix(":sofort").unwrap_or(id)
}

fn neuer_lauf() -> Geteilt {
    Arc::new(Mutex::new(Lauf {
        start: Instant::now(), weg: Weg::VorVersand, frist: false, gemeldet: false,
        fertig: false, fehler: None,
    }))
}

/// Nur der logische Turn schließt die Sammeldiagnose, nicht jeder Modell-Unterturn.
pub(super) fn ende(id: &str) {
    let lauf = LAEUFE.lock().unwrap_or_else(|e| e.into_inner())
        .get(gespraechsturn(id)).cloned();
    if let Some(lauf) = lauf {
        abschliessen(&mut lauf.lock().unwrap_or_else(|e| e.into_inner()));
    }
}

pub(super) fn versand(provider: &crate::settings::PostProcessProvider) {
    let weg = if crate::managers::llm::cli::Cli::from_base_url(&provider.base_url).is_some() {
        Weg::Cli
    } else if super::receiver_is_local(provider) { Weg::Lokal } else { Weg::Http };
    let _ = WEG.try_with(|w| w.set(weg));
    let _ = LAUF.try_with(|l| l.lock().unwrap_or_else(|e| e.into_inner()).weg = weg);
}

/// Die Oberfläche meldet ihre Frist vor dem Abbruch, auch für die Unterturns des Orchestrators.
pub(super) fn frist(id: &str) {
    let lauf = LAEUFE.lock().unwrap_or_else(|e| e.into_inner())
        .entry(gespraechsturn(id).to_string()).or_insert_with(neuer_lauf).clone();
    let mut l = lauf.lock().unwrap_or_else(|e| e.into_inner());
    if l.fertig { return; }
    // IPC kann den Modellstart überholen. Der vorgezogene Ablauf verhindert dann den Versand.
    FRISTEN.lock().unwrap_or_else(|e| e.into_inner()).merke(id);
    l.frist = true;
    melden(&mut l, Code::Zeitueberschreitung);
    if !id.contains('~') { abschliessen(&mut l); }
}

fn melden(l: &mut Lauf, code: Code) {
    if l.fertig { return; }
    // Der erste Fehler erklärt den fehlgeschlagenen Turn, auch wenn der Rückfall danach scheitert.
    if l.fehler.is_none() || matches!(l.fehler, Some((_, Code::Abgebrochen)))
        || code == Code::Zeitueberschreitung {
        l.fehler = Some((l.weg, code));
    }
}

fn abschliessen(l: &mut Lauf) {
    if l.fertig || l.gemeldet { return; }
    l.fertig = true;
    let Some((weg, code)) = l.fehler else { return; };
    l.gemeldet = true;
    protokoll::schreiben(weg, code, l.start.elapsed().as_millis());
}

pub(super) async fn beobachten(
    id: &str,
    turn: impl std::future::Future<Output = Result<String, String>>,
) -> Result<String, String> {
    let lauf = {
        let mut laeufe = LAEUFE.lock().unwrap_or_else(|e| e.into_inner());
        // Kurzer Nachlauf: Rust kann schon fertig sein, während die Oberfläche ihre Frist meldet.
        // Nur Metadaten behalten; höchstens 256 fertige Läufe, laufende nie verdrängen.
        laeufe.retain(|_, l| {
            let l = l.lock().unwrap_or_else(|e| e.into_inner());
            !l.fertig || l.start.elapsed() < super::EARLY_TTL
        });
        if laeufe.len() >= 256 {
            let alt = laeufe.iter().filter_map(|(id, l)| {
                let l = l.lock().unwrap_or_else(|e| e.into_inner());
                l.fertig.then(|| (id.clone(), l.start))
            }).min_by_key(|(_, start)| *start).map(|(id, _)| id);
            if let Some(alt) = alt { laeufe.remove(&alt); }
        }
        laeufe.entry(gespraechsturn(id).to_string()).or_insert_with(neuer_lauf).clone()
    };
    let abgelaufen = FRISTEN.lock().unwrap_or_else(|e| e.into_inner()).0.iter()
        .any(|(key, seit)| (gehoert_zu(id, key) || gespraechsturn(id) == gespraechsturn(key))
            && seit.elapsed() < super::EARLY_TTL);
    if abgelaufen { frist(id); }
    if abgelaufen {
        return Err(Code::Zeitueberschreitung.fehler());
    }
    let (result, weg) = WEG.scope(std::cell::Cell::new(Weg::VorVersand), async {
        let result = LAUF.scope(lauf.clone(), turn).await;
        (result, WEG.with(std::cell::Cell::get))
    }).await;
    let mut l = lauf.lock().unwrap_or_else(|e| e.into_inner());
    l.weg = weg;
    if l.frist { return Err(Code::Zeitueberschreitung.fehler()); }
    match result {
        Err(roh) => {
            let code = code(&roh);
            melden(&mut l, code);
            if !id.contains('~') { abschliessen(&mut l); }
            // Projektcodes sind app-eigen; nur den Code erhalten, nie den begleitenden Text.
            let projekt = roh.split(':').next().unwrap_or_default();
            if matches!(projekt,
                "projekt.bindung" | "projekt.budget" | "projekt.stand_veraltet" |
                "projekt.klasse_ziel" | "projekt.ablage" | "projekt.widerrufen" |
                "projekt.anfrage" | "projekt.ki_gesperrt" | "projekt.ungueltig" |
                "projekt.fremdkontext" | "projekt.register" | "projekt.verspaetet" |
                "projekt.kein_modell" | "projekt.ziel_lokal" | "projekt.ziel_compliance" |
                "projekt.ziel_fenster" | "projekt.modell_fehlt" | "projekt.modell_unlesbar" |
                "projekt.cloud_bestaetigen"
            ) { return Err(format!("{projekt}:")); }
            if code == Code::Abgebrochen { Ok(String::new()) } else { Err(code.fehler()) }
        }
        Ok(text) => {
            if text.is_empty() { melden(&mut l, Code::Abgebrochen); }
            if !id.contains('~') { abschliessen(&mut l); }
            Ok(text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abbildung_und_logzeile_enthalten_keinen_rohtext() {
        for (roh, erwartet) in [
            ("cli_missing: GEHEIM", Code::CliMissing),
            ("cli_not_logged_in: GEHEIM", Code::CliLogin),
            ("cli_limit_reached: GEHEIM", Code::CliLimit),
            ("cli_timeout: GEHEIM", Code::Zeitueberschreitung),
            ("cli_cancelled: GEHEIM", Code::Abgebrochen),
            ("API request failed with status 407 GEHEIM", Code::Http(407)),
            ("HTTP request failed: GEHEIM", Code::Netz),
            ("voiceCall.fehler.tor_verworfen", Code::TorVerworfen),
            ("voiceCall.fehler.schutz_gesperrt", Code::SchutzGesperrt),
            ("voiceCall.fehler.nur_lokal", Code::NurLokal),
            ("voiceCall.fehler.einstufung", Code::Einstufung),
            ("voiceCall.fehler.anbieter_fehlt", Code::AnbieterFehlt),
            ("GEHEIM", Code::Unbekannt),
        ] {
            assert_eq!(code(roh), erwartet);
            let log = protokoll::zeile(Weg::Cli, code(roh), 12);
            assert_eq!(log, format!("voice_call: weg=cli code={} dauer_ms=12", erwartet.text()));
            assert!(!log.contains("GEHEIM"));
            assert!(!code(roh).fehler().contains("GEHEIM"));
        }
    }

    #[tokio::test]
    async fn rohfehler_wird_einmal_protokolliert_und_nie_ausgeliefert() {
        crate::testlog::installieren();
        let zeilen = || crate::testlog::zeilen().into_iter()
            .filter(|z| z.contains("voice_call: weg=vor_versand code=http_status=599 "))
            .collect::<Vec<_>>();
        let vorher = zeilen().len();
        let r = beobachten("diagnose-synthetisch-http", async {
            Err("API request failed with status 599 GEHEIM-TEST".into())
        }).await;
        assert_eq!(r, Err(Code::Http(599).fehler()));
        let neu = zeilen();
        assert_eq!(neu.len(), vorher + 1);
        assert!(!neu.last().unwrap().contains("GEHEIM-TEST"));
    }

    /// Die Oberfläche braucht den Code der Modellwahl eines Raums, um den passenden Hinweis zu zeigen
    /// (lva#1242 X3).
    #[tokio::test]
    async fn codes_der_raumwahl_kommen_bei_der_oberflaeche_an() {
        for code in [
            "projekt.modell_fehlt",
            "projekt.modell_unlesbar",
            "projekt.cloud_bestaetigen",
        ] {
            let r = beobachten(&format!("diagnose-synthetisch-{code}"), async move {
                Err(format!("{code}: GEHEIM-TEST"))
            })
            .await;
            assert_eq!(r, Err(format!("{code}:")));
        }
    }

    #[tokio::test]
    async fn frist_hat_vorrang_vor_dem_abbruch_und_wird_nur_einmal_gemeldet() {
        let r = beobachten("diagnose-synthetisch-frist", async {
            frist("diagnose-synthetisch-frist");
            frist("diagnose-synthetisch-frist");
            LAUF.with(|l| {
                let l = l.lock().unwrap();
                assert!(l.frist && l.gemeldet);
            });
            Ok(String::new())
        }).await;
        assert_eq!(r, Err(Code::Zeitueberschreitung.fehler()));
        assert_eq!(beobachten("diagnose-synthetisch-abbruch", async {
            Err("cli_cancelled: GEHEIM-TEST".into())
        }).await, Ok(String::new()));
    }

    #[tokio::test]
    async fn vorgezogene_frist_verhindert_auch_den_versand_eines_unterturns() {
        frist("diagnose-synthetisch-frueh");
        let r = beobachten("diagnose-synthetisch-frueh~0", async {
            panic!("Ein abgelaufener Turn darf nicht mehr starten")
        }).await;
        assert_eq!(r, Err(Code::Zeitueberschreitung.fehler()));
    }

    #[tokio::test]
    async fn denker_und_rueckfall_schreiben_erst_am_turnende_eine_fehlerzeile() {
        crate::testlog::installieren();
        let anzahl = || crate::testlog::zeilen().iter().filter(|z|
            z.contains("voice_call: ") &&
                (z.contains("code=http_status=598 ") || z.contains("code=http_status=597 "))
        ).count();
        let vorher = anzahl();
        for (id, status) in [("diagnose-synthetisch-sammeln~0", 598),
            ("diagnose-synthetisch-sammeln~1", 597)] {
            assert!(beobachten(id, async {
                Err(format!("API request failed with status {status} SYNTHETISCH"))
            }).await.is_err());
        }
        assert_eq!(anzahl(), vorher, "Unterturns dürfen noch nicht protokollieren");
        ende("diagnose-synthetisch-sammeln");
        ende("diagnose-synthetisch-sammeln");
        frist("diagnose-synthetisch-sammeln");
        assert_eq!(anzahl(), vorher + 1);
        let laeufe = LAEUFE.lock().unwrap();
        let l = laeufe.get("diagnose-synthetisch-sammeln").unwrap().lock().unwrap();
        assert_eq!(l.fehler.map(|(_, c)| c), Some(Code::Http(598)));
        assert!(!l.frist);
    }

    #[tokio::test]
    async fn fertiger_erfolgreicher_turn_wird_durch_spaete_frist_nicht_zum_fehler() {
        let id = "diagnose-synthetisch-erfolg";
        assert_eq!(beobachten(&format!("{id}~0"), async { Ok("Antwort".into()) }).await,
            Ok("Antwort".into()));
        ende(id);
        frist(id);
        let laeufe = LAEUFE.lock().unwrap();
        let l = laeufe.get(id).unwrap().lock().unwrap();
        assert!(l.fertig && !l.gemeldet && !l.frist && l.fehler.is_none());
    }
}
