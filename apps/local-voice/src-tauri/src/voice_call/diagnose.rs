//! Eine inhaltsfreie Diagnose je fehlgeschlagenem Turn, auch vor dem Versand.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::llm_versand::fehler::grund;
use once_cell::sync::Lazy;

mod protokoll;

/// Warum eine Äußerung im Gespräch keinen Beitrag ergeben hat (Stufe vor dem Turn).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum Verwerfgrund {
    /// Laut genug für Sprache, aber Silero hat keinen Sprechbeginn erkannt.
    KeinBeginn,
    /// Weniger Sprache als die Mindestdauer.
    ZuKurz,
    /// Während die KI sprach, ohne sie zu unterbrechen.
    KiSpricht,
    /// Kein Ton mehr im Puffer.
    KeinTon,
    /// Ohne Pause bis zur Höchstdauer.
    Hoechstdauer,
    /// Die Spracherkennung lieferte keinen verwertbaren Text.
    OhneText,
}

pub(super) fn verworfen(grund: Verwerfgrund, dauer_ms: u32) {
    protokoll::verworfen_schreiben(grund, dauer_ms);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Code {
    CliMissing,
    CliLogin,
    CliLimit,
    Zeitueberschreitung,
    Abgebrochen,
    TorVerworfen,
    SchutzGesperrt,
    SchutzHerkunft,
    SchutzLesefehler,
    SchutzZeit,
    SchutzAltbestand,
    SchutzAppBezug,
    SchutzAnweisung,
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
            Self::SchutzHerkunft => "schutz_herkunft",
            Self::SchutzLesefehler => "schutz_lesefehler",
            Self::SchutzZeit => "schutz_zeit",
            Self::SchutzAltbestand => "schutz_altbestand",
            Self::SchutzAppBezug => "schutz_app_bezug",
            Self::SchutzAnweisung => "schutz_anweisung",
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
        "schutz_herkunft" => Code::SchutzHerkunft,
        "schutz_lesefehler" => Code::SchutzLesefehler,
        "schutz_zeit" => Code::SchutzZeit,
        "schutz_altbestand" => Code::SchutzAltbestand,
        "schutz_app_bezug" => Code::SchutzAppBezug,
        "schutz_anweisung" => Code::SchutzAnweisung,
        "besprechung_cloud_gesperrt" => match crate::llm_versand::fehler::sperrgrund_aus_text(text) {
            Some(grund::UNBESTIMMT) => Code::SchutzHerkunft,
            Some(grund::LESEFEHLER) => Code::SchutzLesefehler,
            Some(grund::PRUEFZEIT) => Code::SchutzZeit,
            Some(grund::ALTBESTAND) => Code::SchutzAltbestand,
            Some(grund::APP_BEZUG) => Code::SchutzAppBezug,
            Some(grund::ANWEISUNG) => Code::SchutzAnweisung,
            _ => Code::SchutzGesperrt,
        },
        "cli_missing" | "claude_not_native" => Code::CliMissing,
        "cli_login" | "cli_not_logged_in" => Code::CliLogin,
        "cli_limit" | "cli_limit_reached" => Code::CliLimit,
        "zeitueberschreitung" | "cli_timeout" => Code::Zeitueberschreitung,
        "abgebrochen" | "cli_cancelled" => Code::Abgebrochen,
        "tor_verworfen" => Code::TorVerworfen,
        "schutz_gesperrt" | "projekt.ki_gesperrt" |
        "projekt.bindung" | "projekt.register" | "projekt.fremdkontext" |
        "projekt.ablage" | "projekt.stand_veraltet" => Code::SchutzGesperrt,
        "nur_lokal" | "projekt.ziel_lokal" | "projekt.ziel_compliance" => Code::NurLokal,
        "einstufung" | "projekt.klasse_ziel" | "projekt.anfrage" => Code::Einstufung,
        "anbieter_fehlt" | "projekt.kein_modell" | "projekt.ziel_fenster" => Code::AnbieterFehlt,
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
/// Anbieterart des letzten Versands je Anfrage, nur für den Fehlerhinweis. Älteste zuerst.
type Versandziele = std::collections::VecDeque<(String, String)>;
static VERSANDZIELE: Lazy<Mutex<Versandziele>> = Lazy::new(Default::default);
const VERSANDZIELE_MAX: usize = 64;
tokio::task_local! {
    static LAUF: Geteilt;
    static ANFRAGE: String;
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

fn versandziel_merken(ziele: &mut Versandziele, id: &str, art: &str) {
    ziele.retain(|(alt, _)| alt != id);
    if ziele.len() >= VERSANDZIELE_MAX {
        ziele.pop_front();
    }
    ziele.push_back((id.to_owned(), art.to_owned()));
}

/// An welche Anbieterart (`claude_cli`, `codex_cli`, …) die Anfrage zuletzt ging. `None`, solange
/// sie nichts versandt hat. Die Einstellungen können inzwischen etwas anderes sagen.
pub(super) fn versandziel(id: &str) -> Option<String> {
    let ziele = VERSANDZIELE.lock().unwrap_or_else(|e| e.into_inner());
    ziele
        .iter()
        .find(|(i, _)| i == id)
        .map(|(_, art)| art.clone())
}

pub(super) fn versand(provider: &crate::settings::PostProcessProvider, model: &str) {
    let _ = ANFRAGE.try_with(|id| {
        let mut ziele = VERSANDZIELE.lock().unwrap_or_else(|e| e.into_inner());
        versandziel_merken(&mut ziele, id, &provider.id);
    });
    let weg = if crate::managers::llm::cli::Cli::from_base_url(&provider.base_url).is_some() {
        Weg::Cli
    } else if super::receiver_is_local(provider, model) {
        Weg::Lokal
    } else {
        Weg::Http
    };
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
    let (result, weg) = WEG
        .scope(std::cell::Cell::new(Weg::VorVersand), async {
            let result = ANFRAGE
                .scope(id.to_owned(), LAUF.scope(lauf.clone(), turn))
                .await;
            (result, WEG.with(std::cell::Cell::get))
        })
        .await;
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
                "projekt.ziel_fenster"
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

    #[tokio::test]
    async fn versandziel_gehoert_zur_anfrage_nicht_zu_den_einstellungen() {
        let anbieter = |art: &str| {
            let mut p = crate::settings::get_default_settings()
                .post_process_providers
                .remove(0);
            p.id = art.to_owned();
            p
        };
        let limit = |id: &'static str, art: &'static str| {
            let p = anbieter(art);
            beobachten(id, async move {
                versand(&p, "m");
                Err("cli_limit_reached:".to_owned())
            })
        };
        // Zwei Anfragen überlappen, dazwischen wechselt die Wahl.
        let (a, b) = tokio::join!(limit("ziel-a", "claude_cli"), limit("ziel-b", "codex_cli"));
        assert!(a.is_err() && b.is_err());
        assert_eq!(versandziel("ziel-a").as_deref(), Some("claude_cli"));
        assert_eq!(versandziel("ziel-b").as_deref(), Some("codex_cli"));
        let vorher = beobachten("ziel-c", async { Err("cli_missing:".to_owned()) }).await;
        assert!(vorher.is_err());
        assert_eq!(versandziel("ziel-c"), None);
    }

    #[tokio::test]
    async fn versandziel_je_durchgang_auch_nach_dem_ende() {
        let mut p = crate::settings::get_default_settings()
            .post_process_providers
            .remove(0);
        for (id, art) in [("ziel-d~1", "claude_cli"), ("ziel-d~2", "codex_cli")] {
            p.id = art.to_owned();
            let p = p.clone();
            let ergebnis = beobachten(id, async move {
                versand(&p, "m");
                Err("cli_limit_reached:".to_owned())
            })
            .await;
            assert!(ergebnis.is_err());
        }
        ende("ziel-d");
        assert_eq!(versandziel("ziel-d~1").as_deref(), Some("claude_cli"));
        assert_eq!(versandziel("ziel-d~2").as_deref(), Some("codex_cli"));
        assert_eq!(versandziel("ziel-d"), None);
    }

    #[test]
    fn versandziele_bleiben_begrenzt() {
        let mut ziele = Versandziele::new();
        for i in 0..VERSANDZIELE_MAX + 3 {
            versandziel_merken(&mut ziele, &i.to_string(), "x");
        }
        versandziel_merken(&mut ziele, "10", "y");
        assert_eq!(ziele.len(), VERSANDZIELE_MAX);
        assert_eq!(ziele.front().unwrap().0, "3");
        assert_eq!(ziele.back().unwrap().1, "y");
    }

    #[test]
    fn claude_limit_vom_json_bis_zum_gespraechsfehler() {
        let json = r#"{"is_error":true,"result":"You’ve hit your weekly limit · resets Mon 12:00am GEHEIM"}"#;
        let roh = crate::managers::llm::cli::parse_claude(json).unwrap_err();
        let versand = crate::llm_versand::claude_fehler_fuer_diagnosetest(&roh);
        assert!(versand.starts_with("cli_limit_reached:"));
        assert!(!versand.contains("GEHEIM"));
        assert_eq!(code(&versand).fehler(), "voiceCall.fehler.cli_limit");
    }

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
            ("besprechung_cloud_gesperrt:nur_lokal", Code::SchutzGesperrt),
            ("besprechung_cloud_gesperrt:unbestimmt", Code::SchutzHerkunft),
            ("besprechung_cloud_gesperrt:lesefehler", Code::SchutzLesefehler),
            ("besprechung_cloud_gesperrt:pruefzeit", Code::SchutzZeit),
            ("besprechung_cloud_gesperrt:altbestand", Code::SchutzAltbestand),
            ("besprechung_cloud_gesperrt:app_bezug", Code::SchutzAppBezug),
            ("besprechung_cloud_gesperrt:anweisung", Code::SchutzAnweisung),
            ("voiceCall.fehler.schutz_herkunft", Code::SchutzHerkunft),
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
