//! Werkzeuge fuer den Orchestrator des Sprachgespraechs (Stufe 2): `voice_tools_list` und
//! `voice_tool_call`. Die Logik steht in `crate::agent_bridge::voice` (nur lesende Werkzeuge, nur fuer
//! die Wissensbereiche, die der Nutzer freigegeben hat, jeder Aufruf durch das Tor mit Audit); hier nur
//! Zugriff auf Zustand und Blockier-Thread sowie die echte Datenquelle der Wissenswerkzeuge
//! ([`AppKnowledge`]).
//!
//! Fehlermeldungen und Antworten enthalten keine Inhalte ausser dem Ergebnis des Werkzeugs selbst,
//! das an das Sprachmodell geht; nichts davon wird geloggt.

use std::sync::{Arc, Mutex};

use chrono::DateTime;
use once_cell::sync::Lazy;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use wai_notizbuch_zugang::Zugang;

use crate::agent_bridge::runtime::AppBridge;
use crate::agent_bridge::tools::meetings::READ_BUSY_TIMEOUT;
use crate::agent_bridge::voice::areas::{self, Areas};
use crate::agent_bridge::voice::knowledge::{
    notizbuch, ConversationInfo, ConversationView, Dictation, EntryInfo, EntryLine, EventInfo,
    KnowledgeSource, MeetingInfo, PageInfo,
};
use crate::agent_bridge::voice::{self, RateLimiter, Session, VoiceOptions, VoiceToolInfo};
use crate::assistent::schutz;
use crate::conversations::store::ConversationStore;
use crate::managers::history::HistoryManager;
use crate::managers::meetings::store::MeetingStore;
use crate::mcp::tools::{self as mcp_tools, Backend};

/// Aufrufe je Minute (alle Gespräche): eine Schleife des Modells darf die Datenbank nicht fluten.
static LIMITER: Lazy<Mutex<RateLimiter>> = Lazy::new(Default::default);

/// Die freigegebenen Bereiche aus den Einstellungen.
fn options(app: &AppHandle) -> VoiceOptions {
    options_begrenzt(app, None)
}

/// Wie [`options`], geschnitten mit der Begrenzung des gewählten Assistenten (lva#556): `grenze` sind Bereichsschlüssel
/// wie in `voice_call_knowledge`; `None` heißt nicht begrenzt. Die Freigabe der Einstellungen gilt weiter.
fn options_begrenzt(app: &AppHandle, grenze: Option<&[String]>) -> VoiceOptions {
    let settings = crate::settings::get_settings(app);
    let areas = Areas::from_settings(
        &settings.voice_call_knowledge,
        settings.voice_call_read_transcripts,
    );
    VoiceOptions {
        areas: match grenze {
            Some(keys) => areas.begrenzt_auf(keys),
            None => areas,
        },
    }
}

/// „Transkripte im Sprachgespräch lesen“ (Standard aus; wirkt nur mit dem Bereich Besprechungen).
#[tauri::command]
#[specta::specta]
pub fn change_voice_call_read_transcripts_setting(
    app: AppHandle,
    enabled: bool,
) -> Result<(), String> {
    crate::settings::update_settings_gesperrt(&app, |s| s.voice_call_read_transcripts = enabled);
    crate::app_context::service::on_settings_changed(&app);
    Ok(())
}

/// Wissensbereiche, die das Sprachgespräch nachschlagen darf (Standard: keiner). Gespeichert werden
/// nur bekannte Bereiche, ohne Doppelte; „Transkripte“ hat den Unterschalter oben.
#[tauri::command]
#[specta::specta]
pub fn change_voice_call_knowledge_setting(
    app: AppHandle,
    areas: Vec<String>,
) -> Result<(), String> {
    crate::settings::update_settings_gesperrt(&app, |s| {
        s.voice_call_knowledge = areas::normalize_keys(&areas)
    });
    crate::app_context::service::on_settings_changed(&app);
    schutz_nachpruefen(&app);
    Ok(())
}

/// Notizbuch-Abschnitte, die das Gespräch lesen darf (lva#396 N2): `abschnitt:<id>` oder
/// `notizbuch:<id>`. Gespeichert werden nur gültige Einträge, ohne Doppelte.
#[tauri::command]
#[specta::specta]
pub fn change_voice_notebook_sections_setting(
    app: AppHandle,
    sections: Vec<String>,
) -> Result<(), String> {
    crate::settings::update_settings_gesperrt(&app, |s| {
        s.voice_call_notebook_sections = notizbuch::eintraege_normalisieren(&sections)
    });
    crate::app_context::service::on_settings_changed(&app);
    // Widerruf sofort: was nicht mehr freigegeben ist, verschwindet aus Belegen und Ausgaben.
    schutz_nachpruefen(&app);
    Ok(())
}

/// Freigabe-Einträge des Notizbuchs; `None`, wenn der Bereich „Notizbuch“ aus ist.
fn notizbuch_freigabe(app: &AppHandle) -> Option<Vec<String>> {
    let settings = crate::settings::get_settings(app);
    let areas = Areas::from_settings(
        &settings.voice_call_knowledge,
        settings.voice_call_read_transcripts,
    );
    areas
        .has(areas::Area::Notebook)
        .then_some(settings.voice_call_notebook_sections)
}

/// Welche der Seiten unter `eintraege` jetzt sichtbar sind (eine Lesetransaktion).
fn sichtbare_seiten(
    app: &AppHandle,
    eintraege: &[String],
    ids: &[String],
) -> Result<std::collections::BTreeSet<String>, ()> {
    let freigabe = notizbuch::freigabe_aus_einstellung(eintraege);
    let zugang = Zugang::oeffnen(notizbuch_pfad(app).map_err(|_| ())?).map_err(|_| ())?;
    zugang
        .sichtbare_seiten(ids, &freigabe)
        .map(|m| m.wert)
        .map_err(|_| ())
}

/// Sichtbare Abschnitte unter `eintraege` (für Gliederungsergebnisse).
fn sichtbare_abschnitte(
    app: &AppHandle,
    eintraege: &[String],
) -> Result<std::collections::BTreeSet<String>, ()> {
    let freigabe = notizbuch::freigabe_aus_einstellung(eintraege);
    let zugang = Zugang::oeffnen(notizbuch_pfad(app).map_err(|_| ())?).map_err(|_| ())?;
    let baum = zugang.baum(&freigabe).map_err(|_| ())?;
    Ok(baum
        .into_iter()
        .flat_map(|n| n.abschnitte.into_iter().map(|a| a.id))
        .collect())
}

/// Bindet das Schutzregister an seine Datei im App-Datenordner (einmal je Pfad).
fn schutz_speicher(app: &AppHandle) {
    match crate::portable::resolve_app_data(app, "assistent/notizbuch-schutz.json") {
        Ok(p) => schutz::speicher_setzen(&p),
        Err(_) => {
            log::warn!("Notizbuchschutz: kein App-Datenordner");
            schutz::speicher_unmoeglich();
        }
    }
}

/// Prüft die Nachrichten eines Modellaufrufs gegen die Notizbuchfreigabe (Widerruf, Ersetzen,
/// Datenklasse; `assistent::schutz`).
pub fn schutz_pruefen(
    app: &AppHandle,
    nachrichten: Vec<crate::voice_call::VoiceCallMessage>,
    gespraech: Option<&str>,
) -> schutz::Pruefung {
    schutz_speicher(app);
    let eintraege = notizbuch_freigabe(app);
    let sichtbar = |ids: &[String]| match &eintraege {
        Some(e) => sichtbare_seiten(app, e, ids),
        None => Err(()),
    };
    let abschnitte = || match &eintraege {
        Some(e) => sichtbare_abschnitte(app, e),
        None => Err(()),
    };
    schutz::pruefen(
        nachrichten,
        gespraech,
        &schutz::Freigabestand {
            eintraege: eintraege.as_deref(),
            sichtbar: &sichtbar,
            abschnitte: &abschnitte,
        },
    )
}

/// Widerruf nachprüfen ohne Modellaufruf (Einstellung geändert, „wiederholen“).
pub fn schutz_nachpruefen(app: &AppHandle) {
    schutz_speicher(app);
    let eintraege = notizbuch_freigabe(app);
    let sichtbar = |ids: &[String]| match &eintraege {
        Some(e) => sichtbare_seiten(app, e, ids),
        None => Err(()),
    };
    let abschnitte = || match &eintraege {
        Some(e) => sichtbare_abschnitte(app, e),
        None => Err(()),
    };
    schutz::widerruf_pruefen(&schutz::Freigabestand {
        eintraege: eintraege.as_deref(),
        sichtbar: &sichtbar,
        abschnitte: &abschnitte,
    });
}

/// Gliederung des Notizbuchs für die Freigabe-Einstellung (nur Namen und Seitenzahlen, kein
/// Inhalt). Ohne Notizbuch auf dem Gerät: Klartext-Fehler.
#[tauri::command]
#[specta::specta]
pub async fn voice_notebook_outline(app: AppHandle) -> Result<Vec<NotebookOutline>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let zugang =
            Zugang::oeffnen(notizbuch_pfad(&app)?).map_err(|e| notizbuch::fehlertext(&e))?;
        let nbs = zugang
            .gliederung_fuer_einstellung()
            .map_err(|e| notizbuch::fehlertext(&e))?;
        Ok(nbs
            .into_iter()
            .map(|n| NotebookOutline {
                id: n.id,
                name: n.name,
                sections: n
                    .abschnitte
                    .into_iter()
                    .map(|a| NotebookOutlineSection {
                        id: a.id,
                        name: a.name,
                        group: a.gruppe,
                        pages: a.seiten as u32,
                    })
                    .collect(),
            })
            .collect())
    })
    .await
    .map_err(|_| "Das Notizbuch ist gerade nicht lesbar.".to_string())?
}

/// Ein Notizbuch in der Freigabe-Einstellung.
#[derive(Clone, Debug, Serialize, specta::Type)]
pub struct NotebookOutline {
    pub id: String,
    pub name: String,
    pub sections: Vec<NotebookOutlineSection>,
}

/// Ein Abschnitt in der Freigabe-Einstellung.
#[derive(Clone, Debug, Serialize, specta::Type)]
pub struct NotebookOutlineSection {
    pub id: String,
    pub name: String,
    pub group: Option<String>,
    pub pages: u32,
}

/// Ablage der Notizbuch-App (`<Datenordner>/de.wolffappliedai.notizbuch/notizbuch.db`, Spec
/// lva#398 §3.1). Die Portable-Fassung hat kein Notizbuch neben sich.
fn notizbuch_pfad(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    if crate::portable::data_dir().is_some() {
        return Err("Das Notizbuch ist in der portablen Fassung nicht verfügbar.".to_string());
    }
    app.path()
        .data_dir()
        .map(|d| d.join(NOTIZBUCH_KENNUNG).join("notizbuch.db"))
        .map_err(|_| "Das Notizbuch ist hier nicht verfügbar.".to_string())
}

/// Bundle-Kennung der Notizbuch-App (ihr Datenordner).
const NOTIZBUCH_KENNUNG: &str = "de.wolffappliedai.notizbuch";

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Bruecke und Datenbank des Laufs; fehlt eines, ist das ein Klartext (die App startet noch).
fn parts(app: &AppHandle) -> Result<(Arc<AppBridge>, Arc<MeetingStore>), String> {
    let bridge = app
        .try_state::<Arc<AppBridge>>()
        .map(|s| s.inner().clone())
        .ok_or_else(|| "Die Werkzeuge sind noch nicht bereit.".to_string())?;
    let store = app
        .try_state::<Arc<MeetingStore>>()
        .map(|s| s.inner().clone())
        .ok_or_else(|| "Die Besprechungsdatenbank ist noch nicht bereit.".to_string())?;
    Ok((bridge, store))
}

/// Die lesenden Werkzeuge, die das Sprachgespräch jetzt benutzen darf (nach den Bereichen). `grenze`: die Bereiche
/// des gewählten Assistenten (nur schneiden, nie öffnen), `None` ohne Begrenzung.
#[tauri::command]
#[specta::specta]
pub async fn voice_tools_list(
    app: AppHandle,
    grenze: Option<Vec<String>>,
) -> Result<Vec<VoiceToolInfo>, String> {
    let opts = options_begrenzt(&app, grenze.as_deref());
    if opts.areas.is_empty() {
        return Ok(Vec::new());
    }
    let (bridge, _) = parts(&app)?;
    Ok(voice::list(bridge.server().bridge().registry(), opts))
}

/// Die lesenden Werkzeuge der freigegebenen Bereiche, wie die Oberfläche sie dem Modell anbietet.
pub(crate) fn werkzeug_infos(app: &AppHandle) -> Vec<VoiceToolInfo> {
    let opts = options(app);
    if opts.areas.is_empty() {
        return Vec::new();
    }
    let Ok((bridge, _)) = parts(app) else {
        return Vec::new();
    };
    voice::list(bridge.server().bridge().registry(), opts)
}

/// Alle lesenden Werkzeuge, gleich welche Bereiche gerade frei sind. Nur zum Erkennen der Werkzeugliste im
/// Systemtext: Zwischen Aufbau und Prüfung kann sich die Freigabe geändert haben, aufrufen lässt sich
/// damit nichts.
pub(crate) fn werkzeug_katalog(app: &AppHandle) -> Vec<VoiceToolInfo> {
    let Ok((bridge, _)) = parts(app) else {
        return Vec::new();
    };
    voice::list(bridge.server().bridge().registry(), alle_bereiche())
}

pub(crate) fn alle_bereiche() -> VoiceOptions {
    let alle = crate::agent_bridge::voice::areas::Area::ALL.map(|a| a.key().to_owned());
    VoiceOptions {
        areas: Areas::from_settings(&alle, true),
    }
}

/// Die Werkzeuge, die der Orchestrator jetzt aufrufen darf, samt Schema (fuer das Ausgabetor:
/// nur ein Aufruf eines hier genannten Werkzeugs mit gueltigen Argumenten geht roh durch).
pub fn werkzeug_register(app: &AppHandle) -> Vec<crate::assistent::tor::Werkzeug> {
    werkzeug_infos(app)
        .into_iter()
        .filter_map(|i| {
            serde_json::from_str(&i.parameters_json).ok().map(|schema| {
                crate::assistent::tor::Werkzeug {
                    name: i.name,
                    schema,
                }
            })
        })
        .collect()
}

/// Meldung, wenn sich das Ergebnis keinem gespeicherten Gespräch zuordnen lässt.
const OHNE_VERMERK: &str = "Das Ergebnis ließ sich keinem gespeicherten Gespräch zuordnen. Zur Sicherheit wurde nichts ausgeliefert.";

/// Ruft ein lesendes Werkzeug (Bereich frei, Audit über das Tor). `args` ist ein JSON-Objekt als
/// Text, `conversation_id` das laufende Gespräch (es bleibt den Gesprächswerkzeugen verborgen). Die
/// Antwort ist der JSON-Text des Ergebnisses; eine zu lange Antwort wird nie still gekürzt, sondern
/// abgelehnt. `grenze`: wie bei `voice_tools_list` (ein Werkzeug außerhalb der Begrenzung ist „nicht freigegeben“).
#[tauri::command]
#[specta::specta]
pub async fn voice_tool_call(
    app: AppHandle,
    name: String,
    args: String,
    conversation_id: Option<String>,
    grenze: Option<Vec<String>>,
) -> Result<String, String> {
    // Projektgespräch: Werkzeuge sind aus (lva#365 P4c-2, `projekt.werkzeuge_aus`). Das gilt vor allem
    // anderen, auch vor der Begrenzung; ist die Bindung des Gesprächs nicht lesbar, ebenfalls.
    crate::voice_call::projekt::werkzeuge_erlaubt(
        &crate::voice_call::projekt::bindung(&app, conversation_id.as_deref()).await,
    )?;
    let (bridge, store) = parts(&app)?;
    let opts = options_begrenzt(&app, grenze.as_deref());
    let freigabe = crate::settings::get_settings(&app).voice_call_notebook_sections;
    let gespraech = conversation_id.clone();
    let ist_notizbuch = notizbuch::ist_werkzeug(&name);
    let allowed = LIMITER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .allow(now_ms());
    if !allowed {
        return Err(format!(
            "Zu viele Werkzeugaufrufe in kurzer Zeit (höchstens {} pro Minute). Es wurde nichts ausgeführt.",
            RateLimiter::MAX_CALLS
        ));
    }
    let source = AppKnowledge::new(&app, store.clone());
    let ergebnis = tauri::async_runtime::spawn_blocking(move || {
        let conn = store.get_connection().map_err(|e| e.to_string())?;
        let session = Session {
            registry: bridge.server().bridge().registry(),
            source: &source,
            conversation: conversation_id.as_deref(),
        };
        voice::call(&conn, &session, opts, &name, &args, now_ms())
    })
    .await
    .map_err(|e| e.to_string())?;
    // Belegregel im Orchestrator: nur was Rust selbst geliefert hat, gilt dort als Beleg.
    if let Ok(text) = &ergebnis {
        // Datenklasse persönlich: bindet Gespräch und Inhalt an lokale Modelle (Codex lva#414 M1).
        // Erst wenn der Vermerk dauerhaft gesichert ist, verlässt das Ergebnis Rust (Recheck 1).
        if ist_notizbuch {
            schutz_speicher(&app);
            if schutz::notizbuch_ergebnis_merken(text, &freigabe, gespraech.as_deref()).is_err() {
                return Err(schutz::UNGESICHERT.to_string());
            }
        }
        // App-Inhalte verlassen Rust erst, wenn das Gespräch sie dauerhaft vermerkt hat (lva#1414).
        let gemerkt = match (&gespraech, app.try_state::<Arc<ConversationStore>>()) {
            (Some(id), Some(store)) => {
                crate::voice_call::freigabe::app_bezug_merken(store.inner(), id).await
            }
            _ => Err(String::new()),
        };
        if gemerkt.is_err() {
            return Err(OHNE_VERMERK.to_string());
        }
        crate::assistent::tor::werkzeugergebnis_merken(text);
    }
    ergebnis
}

// ---------------------------------------------------------------------------
// Datenquelle der Wissenswerkzeuge
// ---------------------------------------------------------------------------

/// Der echte Zugriff der Wissenswerkzeuge auf die Daten der App. Alles hier liest nur; ein Netzabruf
/// kommt nirgends vor (Termine kommen aus dem Cache der Kalenderquellen).
struct AppKnowledge {
    app: AppHandle,
    store: Arc<MeetingStore>,
}

impl AppKnowledge {
    fn new(app: &AppHandle, store: Arc<MeetingStore>) -> Self {
        Self {
            app: app.clone(),
            store,
        }
    }

    fn history(&self) -> Result<Arc<HistoryManager>, String> {
        self.app
            .try_state::<Arc<HistoryManager>>()
            .map(|s| s.inner().clone())
            .ok_or_else(|| "Der Diktatverlauf ist noch nicht bereit.".to_string())
    }

    fn conversation_store(&self) -> Result<Arc<ConversationStore>, String> {
        self.app
            .try_state::<Arc<ConversationStore>>()
            .map(|s| s.inner().clone())
            .ok_or_else(|| "Der Gesprächsverlauf ist nicht verfügbar.".to_string())
    }
}

/// Millisekunden eines RFC-3339-Zeitstempels (0, wenn nicht lesbar).
fn ts_ms(text: &str) -> i64 {
    DateTime::parse_from_rfc3339(text)
        .map(|d| d.timestamp_millis())
        .unwrap_or(0)
}

/// Aufgerundete Sekunden: ein Eintrag zaehlt ab dem ersten ganzen Zeitpunkt im Fenster.
fn ceil_secs(ms: i64) -> i64 {
    (ms + 999).div_euclid(1000)
}

/// Fehlertext ohne Inhalte (die Datenbankfehler nennen keine Texte, werden aber nie ausgegeben).
fn read_error(what: &str, e: &dyn std::fmt::Display) -> String {
    log::warn!("voice_tools: {what} nicht lesbar: {e}");
    format!("{what} ist gerade nicht lesbar.")
}

/// Die Gesprächswerkzeuge lesen nur Gespräche außerhalb von Projekten (lva#365 P4c-2): Ein Projektgespräch
/// trägt Antworten aus Projektinhalten und verlässt das Projekt nur über das Versandtor, auch nicht über
/// ein Werkzeug im gewöhnlichen Gespräch (und von dort an ein Cloud-Modell). Projektgespräche und
/// Gespräche, deren Zuordnung sich nicht sicher lesen lässt, fehlen in jeder Auskunft.
const GESPRAECH_FEHLT: &str = "Das Gespräch gibt es nicht (mehr).";

fn gespraeche_ausserhalb_projekt(
    store: &ConversationStore,
) -> Result<Vec<ConversationInfo>, String> {
    let list = store
        .list_ohne_projekt(false)
        .map_err(|e| read_error("Der Gesprächsverlauf", &e))?;
    let mut out: Vec<ConversationInfo> = list
        .into_iter()
        .map(|c| ConversationInfo {
            updated_ms: ts_ms(&c.updated_at),
            id: c.id,
            title: c.title,
            entries: c.entry_count,
            last_text: c.last_text,
        })
        .collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.updated_ms));
    Ok(out)
}

fn beitraege_ausserhalb_projekt(
    store: &ConversationStore,
    limit: usize,
) -> Result<Vec<EntryInfo>, String> {
    Ok(store
        .recent_entries(limit)
        .map_err(|e| read_error("Der Gesprächsverlauf", &e))?
        .into_iter()
        .map(|h| EntryInfo {
            at_ms: ts_ms(&h.created_at),
            conversation_id: h.conversation_id,
            title: h.title,
            role: h.role,
            text: h.text,
        })
        .collect())
}

fn gespraech_ausserhalb_projekt(
    store: &ConversationStore,
    id: &str,
) -> Result<ConversationView, String> {
    // Dieselbe Antwort wie bei einem fehlenden Gespräch: Die Auskunft verrät nicht, dass es eines gibt.
    if !store.ausserhalb_projekt_lesbar(id) {
        return Err(GESPRAECH_FEHLT.to_string());
    }
    let detail = store.get(id).map_err(|_| GESPRAECH_FEHLT.to_string())?;
    if detail.conversation.archived {
        return Err(GESPRAECH_FEHLT.to_string());
    }
    Ok(ConversationView {
        id: detail.conversation.id,
        title: detail.conversation.title,
        updated_ms: ts_ms(&detail.conversation.updated_at),
        entries: detail
            .entries
            .into_iter()
            .map(|e| EntryLine {
                at_ms: ts_ms(&e.created_at),
                role: e.role,
                text: e.text,
            })
            .collect(),
    })
}

impl KnowledgeSource for AppKnowledge {
    fn dictations(
        &self,
        from_ms: Option<i64>,
        to_ms: Option<i64>,
        limit: usize,
    ) -> Result<Vec<Dictation>, String> {
        let entries = self
            .history()?
            .dictations_between(from_ms.map(ceil_secs), to_ms.map(ceil_secs), limit)
            .map_err(|e| read_error("Der Diktatverlauf", &e))?;
        Ok(entries
            .into_iter()
            .map(|e| Dictation {
                id: e.id,
                at_ms: e.timestamp * 1000,
                text: e
                    .post_processed_text
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or(e.transcription_text),
            })
            .collect())
    }

    fn conversations(&self) -> Result<Vec<ConversationInfo>, String> {
        gespraeche_ausserhalb_projekt(&*self.conversation_store()?)
    }

    fn conversation_entries(&self, limit: usize) -> Result<Vec<EntryInfo>, String> {
        beitraege_ausserhalb_projekt(&*self.conversation_store()?, limit)
    }

    fn conversation(&self, id: &str) -> Result<ConversationView, String> {
        gespraech_ausserhalb_projekt(&*self.conversation_store()?, id)
    }

    fn calendar(&self, from_ms: i64, to_ms: i64) -> Result<Vec<EventInfo>, String> {
        Ok(self
            .store
            .calendar_events_between(from_ms, to_ms, false)
            .map_err(|e| read_error("Der Kalender-Cache", &e))?
            .into_iter()
            .map(|e| EventInfo {
                title: e.title,
                starts_ms: e.starts_at,
                ends_ms: e.ends_at,
                all_day: e.all_day,
                location: e.location,
            })
            .collect())
    }

    fn meetings(&self, from_ms: i64, to_ms: i64, limit: usize) -> Result<Vec<MeetingInfo>, String> {
        let iso = |ms: i64| {
            DateTime::from_timestamp_millis(ms)
                .map(|d| d.to_rfc3339())
                .unwrap_or_default()
        };
        // Dieselbe Logik und Grenzen wie `meetings_list` (nur fertige Besprechungen, G9a-2: nur
        // fuer KI-Clients freigegebene).
        let ki_quelle = || {
            crate::managers::meetings::ki_freigabe::KiSperre::aus_einstellungen(
                &crate::settings::get_settings(&self.app),
            )
        };
        let backend = Backend {
            db_path: self.store.db_path(),
            busy_timeout: READ_BUSY_TIMEOUT,
            include_transcript: false,
            transcript_page_chars: voice::VOICE_PAGE_CHARS,
            ki_quelle: &ki_quelle,
        };
        let args = json!({ "from": iso(from_ms), "to": iso(to_ms - 1), "limit": limit });
        let outcome = mcp_tools::call("list_meetings", &args, &backend);
        if outcome.is_error {
            return Err(outcome.text);
        }
        let parsed: Value = serde_json::from_str(&outcome.text)
            .map_err(|_| "Die Antwort der Besprechungsdatenbank war nicht lesbar.".to_string())?;
        Ok(parsed["meetings"]
            .as_array()
            .map(|list| {
                list.iter()
                    .map(|m| MeetingInfo {
                        id: m["id"].as_str().unwrap_or_default().to_string(),
                        title: m["title"].as_str().unwrap_or_default().to_string(),
                        started_ms: ts_ms(m["date"].as_str().unwrap_or_default()),
                        minutes: m["duration_seconds"].as_u64().map(|s| s / 60),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn pages(&self) -> Result<Vec<PageInfo>, String> {
        Ok(crate::commands::pages::pages_snapshot(&self.app)
            .map_err(|e| read_error("Die Seitenliste", &e))?
            .into_iter()
            .map(|p| PageInfo {
                id: p.id,
                title: p.title,
                modified_ms: p.modified_ms as i64,
                preview: p.preview,
            })
            .collect())
    }

    fn notizbuch(&self) -> Result<notizbuch::Sicht, String> {
        let settings = crate::settings::get_settings(&self.app);
        let freigabe = notizbuch::freigabe_aus_einstellung(&settings.voice_call_notebook_sections);
        let zugang =
            Zugang::oeffnen(notizbuch_pfad(&self.app)?).map_err(|e| notizbuch::fehlertext(&e))?;
        Ok(notizbuch::Sicht { zugang, freigabe })
    }

    fn page_text(&self, id: &str) -> Result<String, String> {
        let raw = crate::commands::pages::page_state_load(self.app.clone(), id.to_string())
            .map_err(|_| "Die Seite gibt es nicht.".to_string())?;
        if raw.trim().is_empty() {
            return Ok(String::new());
        }
        Ok(serde_json::from_str::<Value>(&raw)
            .ok()
            .and_then(|v| v.get("text").and_then(Value::as_str).map(str::to_string))
            .unwrap_or(raw))
    }
}

#[cfg(test)]
mod projekt_tests;
