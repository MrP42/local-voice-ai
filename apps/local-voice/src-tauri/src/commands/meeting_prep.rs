//! Duenne Huelle um die Terminvorbereitung (G4, #499). Die Logik steht in
//! `managers/people/prep.rs` (rein, ohne Tauri); hier stehen nur die
//! Einstellungen, die Wahl zwischen Modell und Regeln, der Modellaufruf und die
//! Erzeugung vorab.
//!
//! Systemschutz: kein neuer Kindprozess. Ein lokales Modell startet nur ueber den
//! bestehenden Weg (`llm_versand`, damit RAM-Start-Gate und Job-Objekt); bei knappem
//! RAM, laufender Aufnahme auf der CPU oder laufenden KI-Notizen wird das Modell
//! gar nicht erst gefragt, es gilt der regelbasierte Rueckfall. Der Prompt ist klein
//! (hoechstens zwoelf Zeilen), ein Modellaufruf hat ein Zeitlimit. Die Sperre
//! (`MODEL_SLOT`) haelt nur den einzelnen Modellaufruf; ein Oeffnen durch den
//! Nutzer hat Vorrang vor der Erzeugung vorab, und ist das Modell besetzt, zeigt
//! die Karte sofort das Regel-Ergebnis.
//!
//! Datenschutz (ADR-0014): nichts wird gespeichert; das Ergebnis haengt am Termin
//! (Arbeitsspeicher, `prep::cache_get`, begrenzte Lebensdauer, geleert beim Loeschen
//! einer Besprechung). Ein nicht-lokales Modell bekommt nur auf Klick des Nutzers
//! etwas (`prep::decide`), vorab nie. Logzeilen nennen nur Zahlen und feste Codes.

use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Manager, State};

use crate::llm_versand::anwendung::{chat_geprueft, chat_lokal_geprueft};
use crate::llm_versand::{ChatInhalt, Quellen, Ziel};
use crate::managers::compliance;
use crate::managers::meetings::llm_call::{resolve_provider_coded, ResolvedProvider};
use crate::managers::meetings::recorder::MeetingRecorderManager;
use crate::managers::meetings::store::MeetingStore;
use crate::managers::people::prep::{
    self, Decision, ModelChoice, OneAtATime, OpenCount, PrefetchDay, Prep, PrepMode, PrepTrigger,
    Trigger,
};
use crate::managers::usage::Purpose;
use crate::projekte::versandschutz::Nachweis;
use crate::settings::{self, AppSettings};

/// Zeitlimit fuer den Modellaufruf; danach gilt der Rueckfall.
const MODEL_TIMEOUT: Duration = Duration::from_secs(60);
/// So viele Termine des Tages werden vorab vorbereitet.
const PREFETCH_MAX_EVENTS: usize = 12;

/// Ein Modellaufruf gleichzeitig (ein lokales Modell wird nicht doppelt belastet).
/// Gehalten wird die Sperre nur um den Aufruf selbst, nicht um den ganzen Lauf.
static MODEL_SLOT: OneAtATime = OneAtATime::new();
/// Laufende Oeffnungen durch den Nutzer; sie haben Vorrang vor der Erzeugung vorab.
static OPENINGS: OpenCount = OpenCount::new();
/// Ein Vorab-Lauf gleichzeitig.
static PREFETCH_RUN: OneAtATime = OneAtATime::new();
/// Der Tag, fuer den die Erzeugung vorab vollstaendig durchlief.
static PREFETCH_DAY: PrefetchDay = PrefetchDay::new();

fn vorab_erlaubt(settings: &AppSettings) -> bool {
    settings.meeting_prep_enabled
        && settings.meeting_prep_prefetch
        && settings.meeting_prep_prefetch_bestaetigt
}

fn is_recording(app: &AppHandle) -> bool {
    app.try_state::<Arc<MeetingRecorderManager>>()
        .is_some_and(|r| r.is_recording())
}

fn configured_choice(resolved: &ResolvedProvider, allowed: bool, busy: bool) -> ModelChoice {
    ModelChoice {
        configured: true,
        local: crate::llm_versand::ziel::modell_lokal(&resolved.0, &resolved.1),
        allowed,
        busy,
    }
}

fn model_allowed(settings: &AppSettings, resolved: &ResolvedProvider) -> bool {
    compliance::assess(
        settings.compliance_profile,
        &resolved.0,
        &resolved.1,
        compliance::training_opt_out_for(settings, &resolved.0),
        &compliance::today(),
    )
    .allows_context()
}

/// Was ueber das gewaehlte Modell feststeht, samt dem aufloesten Anbieter.
async fn model_choice(
    app: &AppHandle,
    settings: &AppSettings,
) -> (ModelChoice, Option<ResolvedProvider>) {
    let Ok(resolved) = resolve_provider_coded(settings) else {
        let none = ModelChoice {
            configured: false,
            local: false,
            allowed: false,
            busy: false,
        };
        return (none, None);
    };
    let provider = &resolved.0;
    // Auch ein Cloudmodell kann einen lokalen Dienst beanspruchen.
    let local_service = Ziel::aus_provider(provider, "").ist_lokal();
    let ram_low = local_service && {
        let free = crate::process_guard::available_ram_mb();
        free != 0 && free < crate::process_guard::ram_reserve_mb()
    };
    let mut busy = ram_low || crate::commands::meeting_chat::enhance_running();
    if !busy && local_service && is_recording(app) {
        busy = crate::commands::meeting_chat::local_backend_is_cpu(app).await;
    }
    let choice = configured_choice(&resolved, model_allowed(settings, &resolved), busy);
    (choice, Some(resolved))
}

/// Setzt, ob die Karte „Mit KI zusammenfassen“ anbietet: nur beim Regel-Ergebnis,
/// ohne Fehlschlag, mit Punkten und wenn ein erlaubtes Modell bereitstuende.
fn finish(mut prep: Prep, decision: Decision, failed: bool) -> Prep {
    prep.summarizable =
        decision.summarizable && prep.mode == PrepMode::Rules && !failed && !prep.points.is_empty();
    prep
}

#[derive(Debug, PartialEq)]
enum ModelReply {
    Answer(Option<String>),
    Blocked,
}

/// Ein Modellaufruf mit Zeitlimit. `Err(())` beendet den Vorab-Lauf bei fehlender Freigabe.
/// `Answer(None)` bei Fehler oder Zeitlimit; im Log steht
/// nur ein fester Code, nie der Fehlertext (er kann Teile der Anfrage enthalten).
async fn call_model(
    trigger: Trigger,
    resolved: ResolvedProvider,
    input: &prep::PrepInput,
    lesen: impl FnOnce() -> AppSettings,
) -> Result<ModelReply, ()> {
    let (provider, model, api_key) = resolved;
    let cands = prep::model_candidates(&input.ranked);
    // Genau die Besprechungen, deren Punkte im Prompt stehen.
    let quellen = Quellen::besprechungen(cands.iter().map(|r| r.source.meeting_id.as_str()));
    let inhalt = ChatInhalt {
        nutzer: prep::user_prompt(&cands),
        system: Some(prep::system_prompt()),
        schema: None,
        reasoning_effort: None,
        reasoning: None,
    };
    let call = async {
        if trigger == Trigger::Prefetch {
            // Auch ein lokaler Ollama-Alias kann laut Modellauskunft weiterleiten.
            Nachweis::geschuetzt()
                .mit(chat_lokal_geprueft(
                    Purpose::Extract, &provider, api_key, &model, inhalt, &quellen,
                ))
                .await
        } else {
            chat_geprueft(Purpose::Extract, &provider, api_key, &model, inhalt, &quellen).await
        }
    };
    if trigger == Trigger::Prefetch && !vorab_erlaubt(&lesen()) {
        return Err(());
    }
    Ok(match tokio::time::timeout(MODEL_TIMEOUT, call).await {
        Ok(Ok(reply)) => ModelReply::Answer(reply.content),
        Ok(Err(e)) if trigger == Trigger::Prefetch && nicht_lokal(&e) => ModelReply::Blocked,
        Ok(Err(e)) => {
            log::warn!(
                "Terminvorbereitung: Modell fehlgeschlagen ({}), Regeln",
                prep::error_code(&e)
            );
            ModelReply::Answer(None)
        }
        Err(_) => {
            log::warn!("Terminvorbereitung: Zeitlimit, Regeln");
            ModelReply::Answer(None)
        }
    })
}

/// Das Modell arbeitet nicht auf diesem Rechner: dem Namen nach, oder laut Auskunft
/// des lokalen Ollama (Aliasname).
fn nicht_lokal(fehler: &str) -> bool {
    use crate::llm_versand::fehler::{grund, sperrgrund_aus_text};
    fehler == "lokales_modell_erforderlich"
        || sperrgrund_aus_text(fehler) == Some(grund::NUR_LOKAL)
}

fn cached(event_key: &str, input: &prep::PrepInput, decision: Decision) -> Option<Prep> {
    let hit = prep::cache_get(event_key, &input.fingerprint, decision.mode).or_else(|| {
        (decision.mode == PrepMode::Rules && decision.summarizable)
            .then(|| prep::cache_get(event_key, &input.fingerprint, PrepMode::Model))
            .flatten()
            .filter(|h| !h.failed)
    });
    hit.map(|h| finish(h.prep, decision, h.failed))
}

fn model_outcome(input: &prep::PrepInput, reply: ModelReply) -> Option<prep::ModelOutcome> {
    match reply {
        ModelReply::Answer(content) => Some(prep::model_prep(input, content.as_deref())),
        ModelReply::Blocked => None,
    }
}

fn finish_and_cache(
    event_key: &str,
    input: &prep::PrepInput,
    decision: Decision,
    outcome: Option<prep::ModelOutcome>,
) -> Prep {
    let Some(outcome) = outcome else {
        // Den nächsten Termin vorbereiten, ohne einen Modellfehler zu speichern.
        return finish(prep::rules_prep(input), decision, false);
    };
    prep::cache_put(
        event_key,
        &input.fingerprint,
        decision.mode,
        &outcome.prep,
        outcome.failed,
    );
    finish(outcome.prep, decision, outcome.failed)
}

/// Erzeugt die Vorbereitung zu einem Termin. Fehler nur bei unbekanntem Termin
/// oder Speicherfehler; jede Schwierigkeit mit dem Modell endet im Rueckfall.
/// `Ok(None)` nur bei [`Trigger::Prefetch`]: der Lauf gibt auf, weil das Modell
/// besetzt ist, der Nutzer gerade etwas öffnet oder die Freigabe fehlt.
async fn run(
    app: &AppHandle,
    store: Arc<MeetingStore>,
    event_key: &str,
    trigger: Trigger,
) -> Result<Option<Prep>, String> {
    let settings = settings::get_settings(app);
    if trigger == Trigger::Prefetch && !vorab_erlaubt(&settings) {
        return Ok(None);
    }
    if !settings.meeting_prep_enabled {
        return Ok(Some(Prep::empty()));
    }
    let _opening = (trigger != Trigger::Prefetch).then(|| OPENINGS.enter());

    let own = settings.meeting_self_emails.clone();
    let now = chrono::Utc::now().timestamp();
    let input = {
        let store = Arc::clone(&store);
        let key = event_key.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            let event = store
                .calendar_event(&key)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "calendar_event_not_found".to_string())?;
            prep::prepare_input(&store, &event, &own, now).map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())??
    };
    // Kein frueherer Stoff: nichts anzeigen, kein Modell, kein Fuelltext.
    if input.is_empty() {
        return Ok(Some(Prep {
            points: Vec::new(),
            mode: PrepMode::Rules,
            meetings: input.meetings,
            summarizable: false,
        }));
    }

    let (choice, resolved) = model_choice(app, &settings).await;
    let decision = prep::decide(trigger, choice);
    // Schluessel: Termin, Fingerabdruck der Quellen, ANGEFRAGTER Modus. Beim
    // Anzeigen gilt zusaetzlich ein frueheres Ergebnis
    // des Modells (nach Klick): es wird ohne neuen Versand wieder gezeigt.
    if let Some(hit) = cached(event_key, &input, decision) {
        return Ok(Some(hit));
    }

    let outcome = match (decision.mode, resolved) {
        (PrepMode::Model, Some(resolved)) => {
            if trigger == Trigger::Prefetch && OPENINGS.waiting() {
                return Ok(None);
            }
            let Some(_slot) = MODEL_SLOT.try_acquire() else {
                // Besetzt: vorab geben wir auf, der Nutzer sieht sofort die Regeln
                // (nicht gemerkt, der naechste Versuch darf das Modell fragen).
                if trigger == Trigger::Prefetch {
                    return Ok(None);
                }
                return Ok(Some(finish(prep::rules_prep(&input), decision, false)));
            };
            let Ok(reply) =
                call_model(trigger, resolved, &input, || settings::get_settings(app)).await
            else {
                return Ok(None);
            };
            model_outcome(&input, reply)
        }
        _ => Some(prep::ModelOutcome {
            prep: prep::rules_prep(&input),
            failed: false,
        }),
    };
    let result = finish_and_cache(event_key, &input, decision, outcome);
    log::info!(
        "Terminvorbereitung: {} Punkte aus {} Besprechungen ({:?})",
        result.points.len(),
        result.meetings,
        result.mode
    );
    Ok(Some(result))
}

/// Die Vorbereitung zu einem Termin. `view`: die Karte wird angezeigt (nur Regeln
/// oder ein vorhandenes Ergebnis); `click`: der Nutzer hat „Mit KI zusammenfassen“
/// gedrueckt (erst dann geht etwas an ein nicht-lokales Modell). Leer (`points`
/// leer), wenn die Funktion aus ist oder es keinen frueheren Stoff gibt: die
/// Oberflaeche zeigt dann nichts. `calendar_event_not_found` bei unbekanntem Termin.
#[tauri::command]
#[specta::specta]
pub async fn meeting_prep_get(
    app: AppHandle,
    store: State<'_, Arc<MeetingStore>>,
    event_key: String,
    trigger: PrepTrigger,
) -> Result<Prep, String> {
    run(&app, Arc::clone(&store), &event_key, trigger.into())
        .await
        .map(|prep| prep.unwrap_or_else(Prep::empty))
}

/// Einstellung „Vorbereitung vor dem Termin“ (Standard aus).
#[tauri::command]
#[specta::specta]
pub fn change_meeting_prep_enabled_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    let mut settings = settings::get_settings(&app);
    settings.meeting_prep_enabled = enabled;
    settings::write_settings(&app, settings);
    Ok(())
}

/// Einstellung „Vorab fuer die Termine des Tages erzeugen“ (Standard aus).
#[tauri::command]
#[specta::specta]
pub fn change_meeting_prep_prefetch_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::vorab_wahl_speichern(&app, enabled)
}

/// Ende des heutigen Kalendertags (lokal) in Millisekunden; im Zweifel jetzt + 24 h.
fn end_of_today_ms(now_ms: i64) -> i64 {
    use chrono::{Local, TimeZone};
    Local::now()
        .date_naive()
        .and_hms_opt(23, 59, 59)
        .and_then(|t| Local.from_local_datetime(&t).single())
        .map_or(now_ms + 24 * 3_600_000, |t| t.timestamp_millis())
}

/// Erzeugt die Vorbereitung fuer die restlichen Termine des Tages, einmal je
/// Kalendertag (nach dem ersten Kalenderabruf, den der Takt des Kalenders
/// ausloest). Nur mit eingeschalteter Funktion und bestätigtem Vorab-Schalter;
/// vorab geht nie etwas an einen Cloud-Anbieter (`prep::decide`). Der Tag gilt erst
/// nach vollstaendigem Durchlauf als erledigt: bei Abbruch (Aufnahme laeuft, Modell
/// besetzt, Freigabe fehlt, Nutzer öffnet etwas, Kalender nicht lesbar) bleibt er offen
/// und der naechste Kalenderabruf versucht es erneut; ein leerer Kalender zaehlt als
/// vollstaendig. Schon Erzeugtes steht im Zwischenspeicher und kostet nichts.
pub async fn prefetch_today(app: AppHandle, store: Arc<MeetingStore>) {
    let settings = settings::get_settings(&app);
    if !vorab_erlaubt(&settings) || is_recording(&app) {
        return;
    }
    let day = {
        use chrono::Datelike;
        i64::from(chrono::Local::now().date_naive().num_days_from_ce())
    };
    if PREFETCH_DAY.is_done(day) {
        return;
    }
    let Some(_run) = PREFETCH_RUN.try_acquire() else {
        return;
    };
    let now_ms = chrono::Utc::now().timestamp_millis();
    let events = {
        let store = Arc::clone(&store);
        let to = end_of_today_ms(now_ms);
        tauri::async_runtime::spawn_blocking(move || {
            store.calendar_events_between(now_ms, to, false)
        })
        .await
    };
    let Ok(Ok(events)) = events else {
        log::warn!("Terminvorbereitung vorab: Termine nicht lesbar");
        return;
    };
    let mut done = 0usize;
    let mut complete = true;
    for event in events
        .into_iter()
        .filter(|e| !e.all_day)
        .take(PREFETCH_MAX_EVENTS)
    {
        if !prep::prefetch_may_continue(is_recording(&app), OPENINGS.waiting()) {
            complete = false;
            break;
        }
        match run(&app, Arc::clone(&store), &event.key, Trigger::Prefetch).await {
            Ok(Some(_)) => done += 1,
            Ok(None) => {
                complete = false;
                break;
            }
            // Ein verschwundener oder unlesbarer Termin haelt den Tag nicht auf.
            Err(_) => {}
        }
    }
    PREFETCH_DAY.finish(day, complete);
    log::info!("Terminvorbereitung vorab: {done} Termine (vollstaendig: {complete})");
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;
    use crate::llm_versand::anwendung::testen;
    use crate::managers::meetings::llm_call::test_support::{
        chat_body, settings_with_mock_provider, spawn_llm_mock, spawn_llm_mock_with, MockReply,
    };
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};

    fn vorab_bestaetigt() -> AppSettings {
        let mut settings = settings::get_default_settings();
        settings.meeting_prep_enabled = true;
        settings.meeting_prep_prefetch = true;
        settings.meeting_prep_prefetch_bestaetigt = true;
        settings
    }

    #[test]
    fn eu_erlaubt_keine_terminpunkte_fuer_ollama_cloud() {
        let mut s = AppSettings::test_ollama();
        s.compliance_profile = compliance::ComplianceProfile::Eu;
        let mut resolved = resolve_provider_coded(&s).unwrap();
        assert!(!model_allowed(&s, &resolved));
        assert!(Ziel::aus_provider(&resolved.0, "").ist_lokal());
        resolved.1 = "probe:klein".into();
        assert!(model_allowed(&s, &resolved));
        s.compliance_profile = compliance::ComplianceProfile::None;
        resolved.1 = "probe:cloud".into();
        assert!(model_allowed(&s, &resolved));
    }

    #[test]
    fn vorab_folgt_der_vertragstabelle() {
        let mut settings = settings::get_default_settings();
        for enabled in [false, true] {
            for prefetch in [false, true] {
                for bestaetigt in [false, true] {
                    settings.meeting_prep_enabled = enabled;
                    settings.meeting_prep_prefetch = prefetch;
                    settings.meeting_prep_prefetch_bestaetigt = bestaetigt;
                    assert_eq!(
                        vorab_erlaubt(&settings),
                        (enabled, prefetch, bestaetigt) == (true, true, true)
                    );
                }
            }
        }
    }

    fn input_mit_zwei_besprechungen() -> prep::PrepInput {
        let material: Vec<_> = ["m1", "m2"]
            .into_iter()
            .map(|id| prep::Material {
                meeting: prep::PastMeeting {
                    id: id.into(),
                    title: "Synthetische Besprechung".into(),
                    at: 1_800_000_000,
                    series: true,
                    shared_people: 1,
                    participants: 1,
                    title_match: false,
                },
                items: vec![prep::Candidate {
                    kind: prep::PrepKind::Task,
                    text: format!("Testaufgabe {id} pruefen"),
                    assignee: None,
                    due: None,
                    done: false,
                }],
            })
            .collect();
        prep::PrepInput {
            ranked: prep::rank_open(&material),
            meetings: 2,
            fingerprint: "synthetisch".into(),
        }
    }

    #[tokio::test]
    async fn altbestand_und_nein_stoppen_den_modellaufruf() {
        let mut settings: AppSettings = serde_json::from_value(serde_json::json!({
            "meeting_prep_enabled": true,
            "meeting_prep_prefetch": true,
        }))
        .unwrap();
        let input = input_mit_zwei_besprechungen();
        let aufrufe = Arc::new(AtomicUsize::new(0));
        let zaehler = Arc::clone(&aufrufe);
        let port = spawn_llm_mock_with(move |_| {
            zaehler.fetch_add(1, Ordering::SeqCst);
            MockReply::Body(chat_body("synthetische Antwort"))
        })
        .await;
        let adresse = format!("http://127.0.0.1:{port}/v1");
        let _cloud = testen::cloud_einrichten(&adresse, false, &["m1", "m2"]);
        let provider = crate::llm_versand::testhilfe::anbieter("custom", &adresse);
        let resolved = (provider, "test-model".into(), String::new());
        assert!(!settings.meeting_prep_prefetch_bestaetigt);
        assert!(!vorab_erlaubt(&settings));
        assert_eq!(
            call_model(Trigger::Prefetch, resolved.clone(), &input, || settings
                .clone())
            .await,
            Err(())
        );
        assert_eq!(aufrufe.load(Ordering::SeqCst), 0);

        // Erster Termin nach „Ja“, dann „Nein“ vor dem nächsten Termin.
        settings.meeting_prep_prefetch_bestaetigt = true;
        assert!(vorab_erlaubt(&settings));
        let reply = call_model(Trigger::Prefetch, resolved.clone(), &input, || {
            settings.clone()
        })
        .await
        .unwrap();
        assert_eq!(
            reply,
            ModelReply::Answer(Some("synthetische Antwort".into()))
        );
        assert_eq!(aufrufe.load(Ordering::SeqCst), 1);
        settings.meeting_prep_prefetch = false;
        assert!(!vorab_erlaubt(&settings));
        assert_eq!(
            call_model(Trigger::Prefetch, resolved, &input, || settings).await,
            Err(())
        );
        assert_eq!(aufrufe.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn modellaufruf_prueft_alle_promptquellen_und_liefert_den_inhalt() {
        let input = input_mit_zwei_besprechungen();
        let port = spawn_llm_mock(chat_body("synthetische Antwort")).await;
        let cloud =
            testen::cloud_einrichten(&format!("http://127.0.0.1:{port}/v1"), false, &["m1"]);
        let resolved = (testen::cloud_anbieter(), "test-model".into(), String::new());

        // m2 fehlt: auch bei freigegebenem m1 gilt der regelbasierte Rueckfall.
        assert_eq!(
            call_model(Trigger::Click, resolved.clone(), &input, || unreachable!())
                .await
                .unwrap(),
            ModelReply::Answer(None)
        );
        assert!(cloud.lesungen() > 0);
        cloud.freigeben("m2");
        assert_eq!(
            call_model(Trigger::Click, resolved, &input, || unreachable!())
                .await
                .unwrap(),
            ModelReply::Answer(Some("synthetische Antwort".into()))
        );
    }

    #[tokio::test]
    async fn vorab_sperrt_weiterleitenden_ollama_alias_trotz_cloud_freigabe() {
        let input = input_mit_zwei_besprechungen();
        let lokal = Arc::new(AtomicBool::new(false));
        let auskunft = Arc::clone(&lokal);
        let server = FakeServer::start(move |req| match req.path.as_str() {
            "/api/show" if auskunft.load(Ordering::SeqCst) => {
                Reply::json(200, serde_json::json!({"details": {}}))
            }
            "/api/show" => {
                Reply::json(200, serde_json::json!({"remote_host": "https://ollama.com"}))
            }
            "/v1/chat/completions" => Reply::text(200, &chat_body("synthetische Antwort")),
            _ => Reply::text(404, ""),
        })
        .await;
        let basis = format!("{}/v1", server.root);
        let _cloud = testen::cloud_einrichten(&basis, false, &["m1", "m2"]);
        let provider = crate::llm_versand::testhilfe::anbieter("ollama", &basis);
        let alias = (provider, "alias".into(), String::new());
        let choice = configured_choice(&alias, true, false);
        assert!(choice.local);

        let reply = call_model(Trigger::Prefetch, alias.clone(), &input, vorab_bestaetigt)
            .await
            .unwrap();
        assert_eq!(server.count("/api/show"), 1);
        assert_eq!(server.count("/v1/chat/completions"), 0);

        let event_key = "evt:ollama-alias";
        {
            let _guard = prep::tests::cache_guard();
            let prefetch = prep::decide(Trigger::Prefetch, choice);
            assert_eq!(prefetch.mode, PrepMode::Model);
            finish_and_cache(event_key, &input, prefetch, model_outcome(&input, reply));

            let view = prep::decide(Trigger::View, choice);
            let shown = cached(event_key, &input, view)
                .unwrap_or_else(|| finish(prep::rules_prep(&input), view, false));
            assert!(shown.summarizable);
            let click = prep::decide(Trigger::Click, choice);
            assert_eq!(click.mode, PrepMode::Model);
            assert!(cached(event_key, &input, click).is_none());
        }

        // Die Freigabe reicht beim Klick auch für das weiterleitende Modell.
        let reply = call_model(Trigger::Click, alias.clone(), &input, || unreachable!())
            .await
            .unwrap();
        assert_eq!(reply, ModelReply::Answer(Some("synthetische Antwort".into())));
        assert_eq!(server.count("/v1/chat/completions"), 1);

        lokal.store(true, Ordering::SeqCst);
        let reply = call_model(Trigger::Prefetch, alias, &input, vorab_bestaetigt)
            .await
            .unwrap();
        assert_eq!(reply, ModelReply::Answer(Some("synthetische Antwort".into())));
        assert_eq!(server.count("/api/show"), 3);
        assert_eq!(server.count("/v1/chat/completions"), 2);
    }

    #[tokio::test]
    async fn vorab_nur_lokal_auch_bei_freigegebener_cloud_auf_localhost() {
        let input = input_mit_zwei_besprechungen();
        let treffer = Arc::new(AtomicUsize::new(0));
        let zaehler = Arc::clone(&treffer);
        let port = spawn_llm_mock_with(move |_| {
            zaehler.fetch_add(1, Ordering::SeqCst);
            MockReply::Body(chat_body("synthetische Antwort"))
        })
        .await;
        let local = resolve_provider_coded(&settings_with_mock_provider(port)).unwrap();
        let _cloud = testen::cloud_einrichten(&local.0.base_url, false, &["m1", "m2"]);
        let mut cloud_model = local.clone();
        cloud_model.1 = "test-model:cloud".into();

        let choice = configured_choice(&cloud_model, true, false);
        let decision = prep::decide(Trigger::Prefetch, choice);
        assert_eq!(decision.mode, PrepMode::Rules);
        assert!(finish(prep::rules_prep(&input), decision, false).summarizable);
        // Auch bei direktem Aufruf muss die zweite Sperre greifen.
        let reply = call_model(
            Trigger::Prefetch,
            cloud_model.clone(),
            &input,
            vorab_bestaetigt,
        )
        .await
        .unwrap();
        assert_eq!(treffer.load(Ordering::SeqCst), 0);
        assert_eq!(reply, ModelReply::Blocked);

        assert_eq!(prep::decide(Trigger::Click, choice).mode, PrepMode::Model);
        let reply = call_model(Trigger::Click, cloud_model, &input, || unreachable!())
            .await
            .unwrap();
        assert_eq!(treffer.load(Ordering::SeqCst), 1);
        assert_eq!(reply, ModelReply::Answer(Some("synthetische Antwort".into())));

        let choice = configured_choice(&local, true, false);
        assert_eq!(prep::decide(Trigger::Prefetch, choice).mode, PrepMode::Model);
        let reply = call_model(Trigger::Prefetch, local, &input, vorab_bestaetigt)
            .await
            .unwrap();
        assert_eq!(treffer.load(Ordering::SeqCst), 2);
        assert_eq!(reply, ModelReply::Answer(Some("synthetische Antwort".into())));
    }
}
