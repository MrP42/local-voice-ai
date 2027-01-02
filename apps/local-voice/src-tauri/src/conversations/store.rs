//! Speicher der Sprachgespräche: `conversations.db` im App-Datenordner.
//!
//! Das Datenmodell folgt dem Unterhaltungs-Vertrag der Suite (wai-sdk,
//! `conversation.schema.json` und `conversation-entry.schema.json`, Version
//! 0.1.3): Feldnamen englisch in snake_case, skalare Felder als eigene
//! Spalten, verschachtelte Felder (`scope`, `participants`, `context`,
//! `attachments`, `variants`, `sources`, `ext`) als JSON-Text.
//!
//! Verbrauch (Token, Ledger-Kennungen, Anbieter) gehört nicht in den Vertrag
//! und steht nur lokal in `ext["local-voice-ai"]`. Rohaudio wird nie
//! gespeichert. Inhalte (Titel, Beitragstexte) stehen weder im Log noch in
//! Fehlermeldungen.

use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Utc};
use log::info;
use rusqlite::{params, Connection, OptionalExtension};
use rusqlite_migration::{Migrations, M};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use tauri::AppHandle;
use ulid::Ulid;

/// Vertragsversion, gegen die diese Datei schreibt.
pub const SCHEMA_VERSION: &str = "0.1.3";
/// `kind` einer Unterhaltung aus dem Sprachgespräch.
pub const KIND_VOICE: &str = "voice";
/// Kennung der Person, die das Gespräch führt (lokal immer der Besitzer).
pub const OWNER_ID: &str = "local";
/// Kennung der KI-Stimme als Teilnehmer.
pub const VOICEBOT_ID: &str = "voicebot";
/// Titel, wenn keiner angegeben ist.
pub const DEFAULT_TITLE: &str = "Neues Gespräch";
/// Standard-Datenklasse (Vertrag `DataClass`).
pub const DEFAULT_DATA_CLASS: &str = "INTERNAL";
/// Die Datenklassen eines Projekts (`projekte::dienst::klasse_text`); eine andere Angabe legt kein
/// Gespräch an.
const PROJEKT_KLASSEN: [&str; 5] = ["PUBLIC", "INTERNAL", "PERSONAL", "SPECIAL", "RESTRICTED"];

pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_TEXT_CHARS: usize = 200_000;
const MAX_ATTACHMENTS: usize = 50;
const MAX_VARIANTS: usize = 100;
const MAX_SOURCES: usize = 50;
const MAX_SOURCE_CHARS: usize = 2000;
const MAX_REFERENCE_CHARS: usize = 1000;
const MAX_EXT_BYTES: usize = 16 * 1024;
const MAX_LIST_ROWS: i64 = 500;
/// So weit darf `created_at` eines Beitrags in der Zukunft liegen (Uhrenabweichung).
const MAX_FUTURE_MINUTES: i64 = 5;
const MAX_EXT_ID_CHARS: usize = 128;
const MAX_MODEL_CHARS: usize = 256;
const MAX_LAST_TEXT_CHARS: usize = 120;

const TS_FORMAT: &str = "%Y-%m-%dT%H:%M:%S%.3fZ";
const CROCKFORD: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

const ROLES: &[&str] = &["user", "assistant", "system", "tool"];
const MODES: &[&str] = &["typed", "spoken", "dictated", "transcribed", "system"];
const STATUSES: &[&str] = &["complete", "interrupted", "error"];

static MIGRATIONS: &[M] = &[
    M::up(
        "CREATE TABLE IF NOT EXISTS conversations (
        id TEXT PRIMARY KEY NOT NULL,
        schema_version TEXT NOT NULL,
        ts TEXT NOT NULL,
        trace_id TEXT NOT NULL,
        title TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        kind TEXT NOT NULL,
        scope TEXT NOT NULL,
        participants TEXT NOT NULL,
        context TEXT NOT NULL,
        pinned INTEGER NOT NULL DEFAULT 0,
        archived INTEGER NOT NULL DEFAULT 0,
        ext TEXT
    );
    CREATE INDEX IF NOT EXISTS conversations_order
        ON conversations(archived, pinned, updated_at);
    CREATE TABLE IF NOT EXISTS conversation_entries (
        id TEXT PRIMARY KEY NOT NULL,
        conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
        schema_version TEXT NOT NULL,
        ts TEXT NOT NULL,
        trace_id TEXT NOT NULL,
        role TEXT NOT NULL,
        mode TEXT NOT NULL,
        text TEXT NOT NULL,
        status TEXT NOT NULL,
        author_id TEXT,
        triggered_by TEXT,
        model TEXT,
        attachments TEXT NOT NULL,
        variants TEXT NOT NULL,
        active_variant INTEGER,
        sources TEXT NOT NULL,
        untrusted INTEGER,
        reply_to TEXT,
        created_at TEXT NOT NULL,
        ext TEXT
    );
    CREATE INDEX IF NOT EXISTS conversation_entries_conv
        ON conversation_entries(conversation_id, created_at);",
    ),
    // Zeitpunkt des Anheftens (ms seit Epoche): angeheftete Gespräche stehen nach
    // diesem Wert absteigend, das zuletzt angeheftete oben. Bereits angeheftete
    // Gespräche übernehmen ihre letzte Änderung als Zeitpunkt.
    M::up(
        "ALTER TABLE conversations ADD COLUMN pinned_at INTEGER;
         UPDATE conversations
            SET pinned_at = CAST(strftime('%s', updated_at) AS INTEGER) * 1000
          WHERE pinned = 1;",
    ),
];

// ---------------------------------------------------------------------------
// Vertragstypen
// ---------------------------------------------------------------------------

/// Bereich der Unterhaltung (Vertrag `ConversationScope`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ConversationScope {
    pub data_class: String,
    pub special_category: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knowledge_area: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sovereignty: Option<String>,
}

/// Der Teil von `scope`, den `project_binding` liest.
#[derive(Deserialize)]
struct NurBindung {
    #[serde(default)]
    project_id: Option<String>,
}

/// Projektbindung eines Gesprächs (`scope.project_id`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectBinding {
    /// Das Gespräch gibt es (noch) nicht.
    Missing,
    /// Gespräch ohne Projekt.
    None,
    /// Gespräch im Projekt.
    Project(String),
}

/// Teilnehmer (Vertrag `ConversationParticipant`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ConversationParticipant {
    pub id: String,
    /// `person`, `ai`, `agent` oder `voicebot`.
    pub kind: String,
    /// `owner`, `member` oder `reader`.
    pub role: String,
    pub added_by: String,
    pub since: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_from_entry_id: Option<String>,
}

/// Verknüpfte Quelle (Vertrag `ContextSource`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ContextSource {
    /// `meeting`, `document`, `case` oder `conversation`.
    pub kind: String,
    /// `wai://`-Kennung.
    #[serde(rename = "ref")]
    pub reference: String,
    pub added_by: String,
    pub added_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_release_id: Option<String>,
}

/// Verbrauch und Herkunft einer Antwort. Nur lokal, nie Teil des Vertrags.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct VoiceExt {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_tokens: Option<u32>,
    /// Ereignisse des Verbrauchs-Ledgers (`usage.db`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usage_event_ids: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<bool>,
}

/// Erweiterung je Herkunft (Vertrag `ConversationExt`): diese App schreibt nur ihren Schlüssel.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct ConversationExt {
    #[serde(
        rename = "local-voice-ai",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub local_voice_ai: Option<VoiceExt>,
}

/// Anhang eines Beitrags (Vertrag `ConversationAttachment`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ConversationAttachment {
    pub id: String,
    pub name: String,
    pub mime: String,
    /// Fehlt, wenn die Größe nicht zu ermitteln war.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u32>,
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

/// Eine Antwortfassung (Vertrag `Variant`, ohne Quellen- und Werkzeugfelder).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct EntryVariant {
    pub id: String,
    pub text: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    pub status: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

/// Unterhaltung (Vertrag `Conversation`; ohne `shared`, `ai_settings` und
/// `cost_bearer`: Sprachgespräche sind persönlich und haben keinen Kostenträger).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct Conversation {
    pub schema_version: String,
    pub id: String,
    pub ts: String,
    pub trace_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub kind: String,
    pub scope: ConversationScope,
    pub participants: Vec<ConversationParticipant>,
    pub context: Vec<ContextSource>,
    pub pinned: bool,
    pub archived: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ext: Option<ConversationExt>,
}

/// Beitrag (Vertrag `ConversationEntry`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ConversationEntry {
    pub schema_version: String,
    pub id: String,
    pub ts: String,
    pub trace_id: String,
    pub conversation_id: String,
    /// `user`, `assistant`, `system` oder `tool`.
    pub role: String,
    /// `typed`, `spoken`, `dictated`, `transcribed` oder `system`.
    pub mode: String,
    pub text: String,
    /// `complete`, `interrupted` oder `error`.
    pub status: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triggered_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<ConversationAttachment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<EntryVariant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_variant: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub untrusted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ext: Option<ConversationExt>,
}

/// Was die Oberfläche beim Anhängen mitbringt. Kennung, Zeit, Trace und
/// Schema-Version setzt der Speicher.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct NewEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub role: String,
    pub mode: String,
    pub text: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triggered_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<ConversationAttachment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<EntryVariant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_variant: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub untrusted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ext: Option<ConversationExt>,
}

/// Zeile der Verlaufsliste.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ConversationSummary {
    pub id: String,
    pub title: String,
    pub updated_at: String,
    pub pinned: bool,
    pub archived: bool,
    pub entry_count: u32,
    /// Anfang des jüngsten Beitrags, höchstens 120 Zeichen, einzeilig.
    pub last_text: String,
    /// Projekt des Gesprächs (`scope.project_id`, nur wenn es ein Text ist); `None` außerhalb eines
    /// Projekts. Nur für die Einordnung in der Seitenleiste (lva#826), keine Freigabe.
    #[serde(default)]
    pub project_id: Option<String>,
}

/// Ein Beitrag mit Gespräch und Titel (Suche des Sprachgesprächs, nur lesend).
#[derive(Debug, Clone, PartialEq)]
pub struct EntryHit {
    pub conversation_id: String,
    pub title: String,
    pub role: String,
    pub created_at: String,
    pub text: String,
}

/// Unterhaltung samt Beiträgen, älteste zuerst.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ConversationDetail {
    pub conversation: Conversation,
    pub entries: Vec<ConversationEntry>,
}

// ---------------------------------------------------------------------------
// Hilfen
// ---------------------------------------------------------------------------

fn now_ts() -> String {
    Utc::now().format(TS_FORMAT).to_string()
}

/// Bringt einen RFC-3339-Zeitstempel in die Vertragsform (UTC, `Z`, Millisekunden).
fn normalize_ts(value: &str) -> Result<String> {
    let parsed =
        DateTime::parse_from_rfc3339(value).map_err(|_| anyhow!("Ungültiger Zeitstempel."))?;
    Ok(parsed.with_timezone(&Utc).format(TS_FORMAT).to_string())
}

/// Wie `normalize_ts`, aber nicht weiter als `MAX_FUTURE_MINUTES` in der Zukunft:
/// ein falsch gehender Browser-Takt würde sonst die Reihenfolge der Beiträge zerlegen.
fn capped_ts(value: &str) -> Result<String> {
    let parsed = DateTime::parse_from_rfc3339(value)
        .map_err(|_| anyhow!("Ungültiger Zeitstempel."))?
        .with_timezone(&Utc);
    let limit = Utc::now() + chrono::Duration::minutes(MAX_FUTURE_MINUTES);
    Ok(parsed.min(limit).format(TS_FORMAT).to_string())
}

/// 32 Hexzeichen, wie das W3C-Trace-Context verlangt.
fn new_trace_id() -> String {
    format!("{:032x}", rand::random::<u128>())
}

fn new_id(prefix: &str) -> String {
    format!("{}_{}", prefix, Ulid::new())
}

/// Vertrags-`Id`: `<präfix>_<ULID>`.
fn valid_id(value: &str) -> bool {
    let Some((prefix, rest)) = value.split_once('_') else {
        return false;
    };
    (2..=12).contains(&prefix.len())
        && prefix.chars().all(|c| c.is_ascii_lowercase())
        && rest.chars().count() == 26
        && rest.chars().all(|c| CROCKFORD.contains(c))
}

fn check_id(value: &str) -> Result<()> {
    if valid_id(value) {
        Ok(())
    } else {
        bail!("Ungültige Kennung.")
    }
}

fn check_ext_id(value: &str) -> Result<()> {
    let len = value.chars().count();
    if len == 0 || len > MAX_EXT_ID_CHARS {
        bail!("Ungültige Kennung.");
    }
    Ok(())
}

fn clean_title(value: &str) -> Result<String> {
    let title = value.trim();
    if title.is_empty() {
        bail!("Der Titel darf nicht leer sein.");
    }
    if title.chars().count() > MAX_TITLE_CHARS {
        bail!("Der Titel darf höchstens {MAX_TITLE_CHARS} Zeichen lang sein.");
    }
    Ok(title.to_string())
}

fn check_enum(value: &str, allowed: &[&str], what: &str) -> Result<()> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        bail!("Ungültiger Wert für {what}.")
    }
}

fn to_json<T: Serialize>(value: &T) -> Result<String> {
    Ok(serde_json::to_string(value)?)
}

fn from_json<T: DeserializeOwned>(text: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|_| anyhow!("Gespeicherte Daten sind beschädigt."))
}

fn opt_to_json<T: Serialize>(value: &Option<T>) -> Result<Option<String>> {
    value.as_ref().map(to_json).transpose()
}

/// Freigabevermerk eines Gesprächs in `ext["local-voice-ai"].versand`. Nur dieser Speicher schreibt
/// ihn; er steht bewusst nicht im Typ `VoiceExt`, den auch die Oberfläche für Beiträge benutzt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Versandstand {
    /// Ohne Projekt angelegt, bisher ohne App-Inhalte.
    Frei,
    /// Werkzeugdaten, App-Kontext oder Anhänge waren im Spiel.
    AppBezug,
    /// Kein Vermerk (älteres Gespräch): nicht frei.
    Fehlt,
    /// Beschädigter oder unbekannter Vermerk.
    Ungueltig,
    /// Dauerhaft gesperrt, siehe [`ConversationStore::unfreie_sperren`]; der Wert nennt den Grund.
    Gesperrt { app_bezug: bool },
}

const VERSAND_VERSION: u64 = 1;

fn versandvermerk(stand: &str) -> String {
    serde_json::json!({"local-voice-ai": {"versand": {"version": VERSAND_VERSION, "stand": stand}}})
        .to_string()
}

/// Derselbe Vermerk als dauerhafte Sperre; anderes im `ext` bleibt stehen.
fn sperrvermerk(ext: Option<&str>, app_bezug: bool) -> String {
    use serde_json::{json, Value};
    let mut ext = ext
        .and_then(|e| serde_json::from_str::<Value>(e).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    if !ext["local-voice-ai"].is_object() {
        ext["local-voice-ai"] = json!({});
    }
    let warum = if app_bezug { "app_bezug" } else { "altbestand" };
    ext["local-voice-ai"]["versand"] =
        json!({"version": VERSAND_VERSION, "stand": "gesperrt", "grund": warum});
    ext.to_string()
}

fn versandstand(ext: Option<&str>) -> Versandstand {
    let Some(ext) = ext else {
        return Versandstand::Fehlt;
    };
    let Ok(ext) = serde_json::from_str::<serde_json::Value>(ext) else {
        return Versandstand::Ungueltig;
    };
    let Some(eigene) = ext.as_object().map(|o| o.get("local-voice-ai")) else {
        return Versandstand::Ungueltig;
    };
    let Some(vermerk) = eigene.and_then(|e| e.get("versand")) else {
        return Versandstand::Fehlt;
    };
    match (vermerk["version"].as_u64(), vermerk["stand"].as_str()) {
        (Some(VERSAND_VERSION), Some("frei")) => Versandstand::Frei,
        (Some(VERSAND_VERSION), Some("app_bezug")) => Versandstand::AppBezug,
        (Some(VERSAND_VERSION), Some("gesperrt")) => Versandstand::Gesperrt {
            app_bezug: vermerk["grund"] == "app_bezug",
        },
        _ => Versandstand::Ungueltig,
    }
}

const SPERREN_VERSION: u64 = 1;

/// Dauerhaft gesperrte Gesprächskennungen, zusätzlich zum Vermerk am Gespräch in einer eigenen Datei
/// neben der Datenbank. Sie enthält nur Kennungen. Geht eine der beiden Sicherungen verloren, trägt die
/// andere.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sperrdatei {
    version: u64,
    gesperrt: BTreeSet<String>,
}

enum Sperrablage {
    Datei(PathBuf),
    /// Speicher ohne Datei (Tests).
    Fluechtig(Mutex<BTreeSet<String>>),
}

impl Sperrablage {
    fn lesen(&self) -> Result<BTreeSet<String>> {
        let pfad = match self {
            Self::Fluechtig(menge) => {
                return Ok(menge.lock().unwrap_or_else(|e| e.into_inner()).clone())
            }
            Self::Datei(pfad) => pfad,
        };
        let roh = match std::fs::read(pfad) {
            Ok(roh) => roh,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
            Err(_) => bail!("Die Gesprächssperren sind nicht lesbar."),
        };
        match serde_json::from_slice::<Sperrdatei>(&roh) {
            Ok(d) if d.version == SPERREN_VERSION => Ok(d.gesperrt),
            _ => bail!("Die Gesprächssperren sind nicht lesbar."),
        }
    }

    fn schreiben(&self, gesperrt: BTreeSet<String>) -> Result<()> {
        match self {
            Self::Fluechtig(menge) => {
                *menge.lock().unwrap_or_else(|e| e.into_inner()) = gesperrt;
                Ok(())
            }
            Self::Datei(pfad) => {
                let inhalt = serde_json::to_vec(&Sperrdatei {
                    version: SPERREN_VERSION,
                    gesperrt,
                })?;
                crate::library_layout::schreibe_atomar(pfad, &inhalt)
                    .map_err(|_| anyhow!("Die Gesprächssperren ließen sich nicht sichern."))
            }
        }
    }
}

/// Entzieht die Freigabe; ein fehlender Vermerk ist schon keine. `false`: kein solches Gespräch.
fn app_bezug_in(conn: &Connection, id: &str) -> Result<bool> {
    let ext: Option<Option<String>> = conn
        .query_row(
            "SELECT ext FROM conversations WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(ext) = ext else { return Ok(false) };
    if versandstand(ext.as_deref()) == Versandstand::Frei {
        conn.execute(
            "UPDATE conversations SET ext = ?1 WHERE id = ?2",
            params![versandvermerk("app_bezug"), id],
        )?;
    }
    Ok(true)
}

fn opt_from_json<T: DeserializeOwned>(text: Option<String>) -> Result<Option<T>> {
    text.as_deref().map(from_json).transpose()
}

impl NewEntry {
    /// Bringt der Beitrag Text mit, den die Person nicht selbst eingegeben hat?
    pub(crate) fn entzieht_freigabe(&self) -> bool {
        !self.attachments.is_empty() || self.untrusted == Some(true)
    }
}

fn validate_entry(entry: &NewEntry) -> Result<()> {
    check_enum(&entry.role, ROLES, "role")?;
    check_enum(&entry.mode, MODES, "mode")?;
    check_enum(&entry.status, STATUSES, "status")?;
    if entry.text.chars().count() > MAX_TEXT_CHARS {
        bail!("Der Text darf höchstens {MAX_TEXT_CHARS} Zeichen lang sein.");
    }
    if let Some(id) = &entry.id {
        check_id(id)?;
    }
    if let Some(id) = &entry.reply_to {
        check_id(id)?;
    }
    for id in [&entry.author_id, &entry.triggered_by]
        .into_iter()
        .flatten()
    {
        check_ext_id(id)?;
    }
    if let Some(model) = &entry.model {
        let len = model.chars().count();
        if len == 0 || len > MAX_MODEL_CHARS {
            bail!("Ungültiger Modellname.");
        }
    }
    if entry.attachments.len() > MAX_ATTACHMENTS
        || entry.variants.len() > MAX_VARIANTS
        || entry.sources.len() > MAX_SOURCES
    {
        bail!("Zu viele Anhänge, Fassungen oder Quellen.");
    }
    if entry
        .sources
        .iter()
        .any(|s| s.chars().count() > MAX_SOURCE_CHARS)
    {
        bail!("Eine Quellenangabe ist zu lang.");
    }
    if let Some(ext) = &entry.ext {
        if to_json(ext)?.len() > MAX_EXT_BYTES {
            bail!("Die Zusatzdaten sind zu groß.");
        }
    }
    for a in &entry.attachments {
        if let Some(r) = &a.reference {
            if r.chars().count() > MAX_REFERENCE_CHARS {
                bail!("Ungültiger Anhang.");
            }
        }
        check_ext_id(&a.id)?;
        let name_len = a.name.chars().count();
        if name_len == 0 || name_len > 255 || a.mime.is_empty() || a.mime.chars().count() > 127 {
            bail!("Ungültiger Anhang.");
        }
    }
    for v in &entry.variants {
        check_ext_id(&v.id)?;
        check_enum(&v.status, STATUSES, "status")?;
        normalize_ts(&v.created_at)?;
        if v.text.chars().count() > MAX_TEXT_CHARS {
            bail!("Der Text darf höchstens {MAX_TEXT_CHARS} Zeichen lang sein.");
        }
    }
    if let Some(active) = entry.active_variant {
        if active as usize >= entry.variants.len() {
            bail!("Die aktive Fassung gibt es nicht.");
        }
    }
    Ok(())
}

/// Einzeilig und auf `MAX_LAST_TEXT_CHARS` Zeichen gekürzt.
fn one_line(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(MAX_LAST_TEXT_CHARS).collect()
}

struct RawConversation {
    id: String,
    schema_version: String,
    ts: String,
    trace_id: String,
    title: String,
    created_at: String,
    updated_at: String,
    kind: String,
    scope: String,
    participants: String,
    context: String,
    pinned: i64,
    archived: i64,
    ext: Option<String>,
}

/// Bedingung auf `conversations c`: der `scope` ist ein lesbares JSON-Objekt ohne `project_id`. Die
/// Gespräche außerhalb eines Projekts; alles andere (auch ein unlesbarer `scope`) fällt heraus.
const OHNE_PROJEKT: &str = "(CASE WHEN json_valid(c.scope) \
     THEN (json_type(c.scope) = 'object' AND json_extract(c.scope, '$.project_id') IS NULL) \
     ELSE 0 END)";

/// Spalte auf `conversations c`: `scope.project_id`, wenn der `scope` lesbar und die Kennung ein Text ist.
const PROJEKT_ID: &str = "(CASE WHEN json_valid(c.scope) AND json_type(c.scope) = 'object' \
     AND json_type(c.scope, '$.project_id') = 'text' \
     THEN json_extract(c.scope, '$.project_id') END)";

const CONVERSATION_COLUMNS: &str = "id, schema_version, ts, trace_id, title, created_at, \
     updated_at, kind, scope, participants, context, pinned, archived, ext";

fn raw_conversation(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawConversation> {
    Ok(RawConversation {
        id: r.get(0)?,
        schema_version: r.get(1)?,
        ts: r.get(2)?,
        trace_id: r.get(3)?,
        title: r.get(4)?,
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
        kind: r.get(7)?,
        scope: r.get(8)?,
        participants: r.get(9)?,
        context: r.get(10)?,
        pinned: r.get(11)?,
        archived: r.get(12)?,
        ext: r.get(13)?,
    })
}

fn conversation_from(raw: RawConversation) -> Result<Conversation> {
    Ok(Conversation {
        schema_version: raw.schema_version,
        id: raw.id,
        ts: raw.ts,
        trace_id: raw.trace_id,
        title: raw.title,
        created_at: raw.created_at,
        updated_at: raw.updated_at,
        kind: raw.kind,
        scope: from_json(&raw.scope)?,
        participants: from_json(&raw.participants)?,
        context: from_json(&raw.context)?,
        pinned: raw.pinned != 0,
        archived: raw.archived != 0,
        ext: opt_from_json(raw.ext)?,
    })
}

struct RawEntry {
    id: String,
    conversation_id: String,
    schema_version: String,
    ts: String,
    trace_id: String,
    role: String,
    mode: String,
    text: String,
    status: String,
    author_id: Option<String>,
    triggered_by: Option<String>,
    model: Option<String>,
    attachments: String,
    variants: String,
    active_variant: Option<i64>,
    sources: String,
    untrusted: Option<i64>,
    reply_to: Option<String>,
    created_at: String,
    ext: Option<String>,
}

const ENTRY_COLUMNS: &str = "id, conversation_id, schema_version, ts, trace_id, role, mode, \
     text, status, author_id, triggered_by, model, attachments, variants, active_variant, \
     sources, untrusted, reply_to, created_at, ext";

fn raw_entry(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawEntry> {
    Ok(RawEntry {
        id: r.get(0)?,
        conversation_id: r.get(1)?,
        schema_version: r.get(2)?,
        ts: r.get(3)?,
        trace_id: r.get(4)?,
        role: r.get(5)?,
        mode: r.get(6)?,
        text: r.get(7)?,
        status: r.get(8)?,
        author_id: r.get(9)?,
        triggered_by: r.get(10)?,
        model: r.get(11)?,
        attachments: r.get(12)?,
        variants: r.get(13)?,
        active_variant: r.get(14)?,
        sources: r.get(15)?,
        untrusted: r.get(16)?,
        reply_to: r.get(17)?,
        created_at: r.get(18)?,
        ext: r.get(19)?,
    })
}

fn entry_from(raw: RawEntry) -> Result<ConversationEntry> {
    Ok(ConversationEntry {
        schema_version: raw.schema_version,
        id: raw.id,
        ts: raw.ts,
        trace_id: raw.trace_id,
        conversation_id: raw.conversation_id,
        role: raw.role,
        mode: raw.mode,
        text: raw.text,
        status: raw.status,
        created_at: raw.created_at,
        author_id: raw.author_id,
        triggered_by: raw.triggered_by,
        model: raw.model,
        attachments: from_json(&raw.attachments)?,
        variants: from_json(&raw.variants)?,
        active_variant: raw.active_variant.map(|v| v as u32),
        sources: from_json(&raw.sources)?,
        untrusted: raw.untrusted.map(|v| v != 0),
        reply_to: raw.reply_to,
        ext: opt_from_json(raw.ext)?,
    })
}

// ---------------------------------------------------------------------------
// Speicher
// ---------------------------------------------------------------------------

pub struct ConversationStore {
    conn: Mutex<Connection>,
    sperren: Sperrablage,
}

impl ConversationStore {
    pub fn new(app_handle: &AppHandle) -> Result<Self> {
        let dir = crate::portable::app_data_dir(app_handle)?;
        std::fs::create_dir_all(&dir)?;
        Self::open(&dir.join("conversations.db"))
    }

    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        let store = Self::init(conn, Some(path))?;
        info!("Gesprächsverlauf geöffnet: {}", path.display());
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?, None)
    }

    /// Nur für Tests: legt zuerst das Schema der ersten Version an, lässt `seed`
    /// Altdaten schreiben und migriert dann auf den neuesten Stand.
    #[cfg(test)]
    pub fn open_upgrading(path: &Path, seed: impl FnOnce(&Connection)) -> Result<Self> {
        let mut conn = Connection::open(path)?;
        Migrations::new(MIGRATIONS[..1].to_vec()).to_latest(&mut conn)?;
        seed(&conn);
        Self::init(conn, Some(path))
    }

    fn init(mut conn: Connection, pfad: Option<&Path>) -> Result<Self> {
        // SQLite prüft Fremdschlüssel nur, wenn man es je Verbindung einschaltet;
        // ohne das kaskadiert das Löschen nicht.
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        let migrations = Migrations::new(MIGRATIONS.to_vec());
        #[cfg(debug_assertions)]
        migrations
            .validate()
            .expect("Invalid conversations migrations");
        migrations.to_latest(&mut conn)?;
        let sperren = match pfad {
            Some(p) => Sperrablage::Datei(p.with_extension("versandsperren.json")),
            None => Sperrablage::Fluechtig(Mutex::default()),
        };
        Ok(Self {
            conn: Mutex::new(conn),
            sperren,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Angeheftete zuerst (zuletzt angeheftet oben), dann nach letzter Änderung absteigend.
    pub fn list(&self, include_archived: bool) -> Result<Vec<ConversationSummary>> {
        self.list_filtered(include_archived, false)
    }

    /// Wie [`list`](Self::list), aber ohne Projektgespräche (`scope.project_id`) und ohne Gespräche, deren
    /// `scope` sich nicht sicher lesen lässt. Für alles, was Gespräche außerhalb des Projekts liest:
    /// Gesprächswerkzeuge und globaler App-Kontext (lva#365 P4c-2). Projektinhalte verlassen das Projekt
    /// nur über das Versandtor.
    pub fn list_ohne_projekt(&self, include_archived: bool) -> Result<Vec<ConversationSummary>> {
        self.list_filtered(include_archived, true)
    }

    fn list_filtered(
        &self,
        include_archived: bool,
        ohne_projekt: bool,
    ) -> Result<Vec<ConversationSummary>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT c.id, c.title, c.updated_at, c.pinned, c.archived,
                    (SELECT COUNT(*) FROM conversation_entries e
                      WHERE e.conversation_id = c.id),
                    (SELECT substr(e.text, 1, 240) FROM conversation_entries e
                      WHERE e.conversation_id = c.id
                      ORDER BY e.created_at DESC, e.rowid DESC LIMIT 1),
                    {PROJEKT_ID}
             FROM conversations c
             WHERE (?1 = 1 OR c.archived = 0) AND (?3 = 0 OR {OHNE_PROJEKT})
             ORDER BY c.pinned DESC, c.pinned_at DESC, c.updated_at DESC, c.rowid DESC
             LIMIT ?2"
        ))?;
        let rows = stmt.query_map(
            params![include_archived as i64, MAX_LIST_ROWS, ohne_projekt as i64],
            |r| {
                Ok(ConversationSummary {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    updated_at: r.get(2)?,
                    pinned: r.get::<_, i64>(3)? != 0,
                    archived: r.get::<_, i64>(4)? != 0,
                    entry_count: r.get::<_, i64>(5)? as u32,
                    last_text: r
                        .get::<_, Option<String>>(6)?
                        .map(|t| one_line(&t))
                        .unwrap_or_default(),
                    project_id: r.get(7)?,
                })
            },
        )?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Beitraege nicht archivierter Gespraeche ohne Projektgespraeche, neueste zuerst, hoechstens `limit`
    /// (Sprachgespraech: Suche in frueheren Gespraechen). Je Beitrag: Gespraech, Titel, Rolle, Zeitstempel,
    /// Text. Projektgespraeche und Gespraeche mit unlesbarem `scope` fehlen (lva#365 P4c-2).
    pub fn recent_entries(&self, limit: usize) -> Result<Vec<EntryHit>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT e.conversation_id, c.title, e.role, e.created_at, e.text
             FROM conversation_entries e JOIN conversations c ON c.id = e.conversation_id
             WHERE c.archived = 0 AND {OHNE_PROJEKT}
             ORDER BY e.created_at DESC, e.rowid DESC
             LIMIT ?1"
        ))?;
        let rows = stmt.query_map(params![limit.min(5_000) as i64], |r| {
            Ok(EntryHit {
                conversation_id: r.get(0)?,
                title: r.get(1)?,
                role: r.get(2)?,
                created_at: r.get(3)?,
                text: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn get(&self, id: &str) -> Result<ConversationDetail> {
        check_id(id)?;
        let conn = self.lock();
        let conversation = Self::conversation(&conn, id)?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {ENTRY_COLUMNS} FROM conversation_entries
             WHERE conversation_id = ?1 ORDER BY created_at ASC, rowid ASC"
        ))?;
        let raws = stmt
            .query_map(params![id], raw_entry)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let entries = raws
            .into_iter()
            .map(entry_from)
            .collect::<Result<Vec<_>>>()?;
        Ok(ConversationDetail {
            conversation,
            entries,
        })
    }

    pub fn create(&self, title: Option<String>) -> Result<Conversation> {
        self.create_in(title, None, DEFAULT_DATA_CLASS, false)
    }

    /// Legt ein Gespräch an, das an ein Suite-Projekt gebunden ist (`scope.project_id`, lva#365 P4c-2),
    /// mit der Datenklasse des Projekts statt der festen Klasse INTERNAL. Die Klasse ist eine
    /// Momentaufnahme zum Anlegen; das Versandtor liest sie bei jedem Versand frisch aus dem Projekt.
    /// Die Bindung wird nur hier gesetzt und von keinem Pfad geändert (`update`, `append_entry`).
    pub fn create_in_project_class(
        &self,
        title: Option<String>,
        project_id: &str,
        data_class: &str,
        special_category: bool,
    ) -> Result<Conversation> {
        if !PROJEKT_KLASSEN.contains(&data_class) {
            anyhow::bail!("Die Datenklasse des Projekts ist unbekannt.");
        }
        self.create_in(
            title,
            Some(project_id.to_string()),
            data_class,
            special_category,
        )
    }

    /// Wie [`Self::create_in_project_class`] mit der Klasse INTERNAL (Tests).
    #[cfg(test)]
    pub fn create_in_project(
        &self,
        title: Option<String>,
        project_id: &str,
    ) -> Result<Conversation> {
        self.create_in_project_class(title, project_id, DEFAULT_DATA_CLASS, false)
    }

    fn create_in(
        &self,
        title: Option<String>,
        project_id: Option<String>,
        data_class: &str,
        special_category: bool,
    ) -> Result<Conversation> {
        let title = match title.as_deref().map(str::trim) {
            None | Some("") => DEFAULT_TITLE.to_string(),
            Some(t) => clean_title(t)?,
        };
        let now = now_ts();
        // Nur hier entsteht eine Freigabe: beim Anlegen, ohne Projekt.
        let ext = project_id.is_none().then(|| versandvermerk("frei"));
        let conversation = Conversation {
            schema_version: SCHEMA_VERSION.to_string(),
            id: new_id("conv"),
            ts: now.clone(),
            trace_id: new_trace_id(),
            title,
            created_at: now.clone(),
            updated_at: now.clone(),
            kind: KIND_VOICE.to_string(),
            scope: ConversationScope {
                data_class: data_class.to_string(),
                special_category,
                project_id,
                knowledge_area: None,
                sovereignty: None,
            },
            participants: vec![
                ConversationParticipant {
                    id: OWNER_ID.to_string(),
                    kind: "person".to_string(),
                    role: "owner".to_string(),
                    added_by: OWNER_ID.to_string(),
                    since: now.clone(),
                    agent_version: None,
                    visible_from_entry_id: None,
                },
                ConversationParticipant {
                    id: VOICEBOT_ID.to_string(),
                    kind: "voicebot".to_string(),
                    role: "member".to_string(),
                    added_by: OWNER_ID.to_string(),
                    since: now,
                    agent_version: None,
                    visible_from_entry_id: None,
                },
            ],
            context: Vec::new(),
            pinned: false,
            archived: false,
            ext: opt_from_json(ext.clone())?,
        };
        let conn = self.lock();
        conn.execute(
            &format!(
                "INSERT INTO conversations ({CONVERSATION_COLUMNS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)"
            ),
            params![
                conversation.id,
                conversation.schema_version,
                conversation.ts,
                conversation.trace_id,
                conversation.title,
                conversation.created_at,
                conversation.updated_at,
                conversation.kind,
                to_json(&conversation.scope)?,
                to_json(&conversation.participants)?,
                to_json(&conversation.context)?,
                conversation.pinned as i64,
                conversation.archived as i64,
                ext,
            ],
        )?;
        Ok(conversation)
    }

    /// Ändert Titel, Anheften oder Archiv. `updated_at` bleibt unberührt: es
    /// zählt die letzte Aktivität im Gespräch, sonst springt ein umbenannter
    /// oder angehefteter Eintrag in der Liste nach oben.
    pub fn update(
        &self,
        id: &str,
        title: Option<String>,
        pinned: Option<bool>,
        archived: Option<bool>,
    ) -> Result<Conversation> {
        check_id(id)?;
        let title = title.as_deref().map(clean_title).transpose()?;
        let conn = self.lock();
        let current = Self::conversation(&conn, id)?;
        conn.execute(
            "UPDATE conversations SET title = ?1, pinned = ?2, archived = ?3,
                    pinned_at = CASE
                        WHEN ?2 = 0 THEN NULL
                        WHEN ?5 = 1 THEN COALESCE(pinned_at, ?6)
                        ELSE ?6 END
              WHERE id = ?4",
            params![
                title.unwrap_or(current.title),
                pinned.unwrap_or(current.pinned) as i64,
                archived.unwrap_or(current.archived) as i64,
                id,
                current.pinned as i64,
                Utc::now().timestamp_millis(),
            ],
        )?;
        Self::conversation(&conn, id)
    }

    /// Heftet ein Gespräch an oder löst es. Erneutes Anheften behält den
    /// ursprünglichen Zeitpunkt; `updated_at` bleibt unberührt.
    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<Conversation> {
        self.update(id, None, Some(pinned), None)
    }

    /// Löscht die Unterhaltung samt Beiträgen (Fremdschlüssel kaskadiert).
    pub fn delete(&self, id: &str) -> Result<()> {
        check_id(id)?;
        let conn = self.lock();
        let removed = conn.execute("DELETE FROM conversations WHERE id = ?1", params![id])?;
        if removed == 0 {
            bail!("Das Gespräch gibt es nicht (mehr).");
        }
        Ok(())
    }

    /// Projektbindung eines Gesprächs, aus dem Speicher gelesen (nie aus der Oberfläche). Ein Fehler
    /// beim Lesen ist ein `Err`: Wer die Bindung braucht, behandelt ihn als „nicht sicher“ und
    /// sendet nichts.
    pub(crate) fn versandbereiche(&self) -> Result<Vec<(String, ConversationScope)>> {
        let conn = self.lock();
        let mut stmt = conn.prepare("SELECT id, scope FROM conversations")?;
        let mut rows = stmt.query([])?;
        let mut bereiche = Vec::new();
        while let Some(row) = rows.next()? {
            let scope: String = row.get(1)?;
            bereiche.push((row.get(0)?, from_json(&scope)?));
        }
        Ok(bereiche)
    }

    /// Alle an ein Projekt gebundenen Gespräche mit ihrem Bereich, soweit er lesbar ist. Ist schon die
    /// Bindung unlesbar, zählt das Gespräch nicht.
    pub(crate) fn projektgespraeche(
        &self,
    ) -> Result<Vec<(String, String, Option<ConversationScope>)>> {
        let conn = self.lock();
        let mut stmt = conn.prepare("SELECT id, scope FROM conversations")?;
        let mut rows = stmt.query([])?;
        let mut gebunden = Vec::new();
        while let Some(row) = rows.next()? {
            let scope: String = row.get(1)?;
            if let Ok(NurBindung {
                project_id: Some(projekt),
            }) = from_json(&scope)
            {
                gebunden.push((row.get(0)?, projekt, from_json(&scope).ok()));
            }
        }
        Ok(gebunden)
    }

    /// Versandbereich und Freigabevermerk eines Gesprächs; `None`, wenn es das Gespräch nicht gibt.
    pub(crate) fn versandbereich(
        &self,
        id: &str,
    ) -> Result<Option<(ConversationScope, Versandstand)>> {
        let conn = self.lock();
        let roh: Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT scope, ext FROM conversations WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((scope, ext)) = roh else {
            return Ok(None);
        };
        let mut stand = versandstand(ext.as_deref());
        // Ist die Datei nicht lesbar, könnte jedes Gespräch darin stehen, das nicht nachweislich frei ist.
        // Den Vermerk „frei“ gibt es nur beim Anlegen, und nichts setzt ihn später wieder.
        let gesperrt = match self.sperren.lesen() {
            Ok(gesperrt) => gesperrt.contains(id),
            Err(_) => matches!(stand, Versandstand::AppBezug | Versandstand::Fehlt),
        };
        if gesperrt && !matches!(stand, Versandstand::Gesperrt { .. }) {
            stand = Versandstand::Gesperrt {
                app_bezug: stand == Versandstand::AppBezug,
            };
        }
        Ok(Some((from_json(&scope)?, stand)))
    }

    /// Sperrt alle vorhandenen Gespräche ohne Projekt dauerhaft, die nicht frei sind. Aufzurufen, solange
    /// es geschützten Bestand gibt und bevor er wegfallen kann. Zuerst am Gespräch, dann in der Datei:
    /// `Ok(false)` heißt, nur der Vermerk am Gespräch steht. Außer bei `Ok(true)` den Bestand nicht ändern.
    pub(crate) fn unfreie_sperren(&self) -> Result<bool> {
        let mut conn = self.lock();
        let (mut unfrei, mut vermerke) = (Vec::new(), Vec::new());
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare("SELECT id, scope, ext FROM conversations")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let (id, scope, ext): (String, String, Option<String>) =
                    (row.get(0)?, row.get(1)?, row.get(2)?);
                let im_projekt =
                    from_json::<NurBindung>(&scope).is_ok_and(|b| b.project_id.is_some());
                let stand = versandstand(ext.as_deref());
                if im_projekt || stand == Versandstand::Frei {
                    continue;
                }
                // Ein beschädigter Vermerk sperrt schon selbst und bleibt, wie er ist.
                if matches!(stand, Versandstand::AppBezug | Versandstand::Fehlt) {
                    let neu = sperrvermerk(ext.as_deref(), stand == Versandstand::AppBezug);
                    vermerke.push((id.clone(), neu));
                }
                unfrei.push(id);
            }
        }
        for (id, neu) in vermerke {
            tx.execute(
                "UPDATE conversations SET ext = ?1 WHERE id = ?2",
                params![neu, id],
            )?;
        }
        tx.commit()?;
        let Ok(mut gesperrt) = self.sperren.lesen() else {
            return Ok(false);
        };
        let vorher = gesperrt.len();
        gesperrt.extend(unfrei);
        Ok(gesperrt.len() == vorher || self.sperren.schreiben(gesperrt).is_ok())
    }

    /// Macht die Gespräche unlesbar oder wieder lesbar.
    #[cfg(test)]
    pub(crate) fn lesefehler_fuer_test(&self, an: bool) {
        let (von, nach) = if an {
            ("conversations", "weg")
        } else {
            ("weg", "conversations")
        };
        self.lock()
            .execute_batch(&format!("ALTER TABLE {von} RENAME TO {nach}"))
            .unwrap();
    }

    /// Macht die Beiträge eines Gesprächs unlesbar oder wieder lesbar.
    #[cfg(test)]
    pub(crate) fn beitraege_beschaedigen_fuer_test(&self, id: &str, an: bool) {
        self.lock()
            .execute(
                "UPDATE conversation_entries SET attachments = ?1 WHERE conversation_id = ?2",
                params![if an { "{" } else { "[]" }, id],
            )
            .unwrap();
    }

    #[cfg(test)]
    pub(crate) fn vermerk_fuer_test(&self, id: &str, ext: Option<&str>) {
        self.lock()
            .execute(
                "UPDATE conversations SET ext = ?1 WHERE id = ?2",
                params![ext, id],
            )
            .unwrap();
    }

    /// Dem Gespräch wurden App-Inhalte gegeben. Der Vermerk ist endgültig.
    pub(crate) fn app_bezug_setzen(&self, id: &str) -> Result<()> {
        let conn = self.lock();
        if app_bezug_in(&conn, id)? {
            Ok(())
        } else {
            bail!("Das Gespräch gibt es nicht (mehr).")
        }
    }

    pub fn project_binding(&self, id: &str) -> Result<ProjectBinding> {
        // Eine Kennung, die keine Gesprächskennung ist, steht nie im Speicher und gehört damit zu keinem
        // Projektgespräch (deren Kennungen erzeugt der Speicher selbst). Das ist kein Lesefehler.
        if !valid_id(id) {
            return Ok(ProjectBinding::Missing);
        }
        let conn = self.lock();
        let raw: Option<String> = conn
            .query_row(
                "SELECT scope FROM conversations WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(raw) = raw else {
            return Ok(ProjectBinding::Missing);
        };
        // Nur die Bindung wird gelesen: Ein Gespräch aus einer älteren Fassung, dessen `scope` die
        // übrigen Felder nicht kennt, ist ein gewöhnliches Gespräch. Kein gültiges JSON oder eine
        // `project_id` falschen Typs ist ein Fehler (fail-closed).
        let scope: NurBindung = from_json(&raw)?;
        Ok(match scope.project_id {
            Some(p) => ProjectBinding::Project(p),
            None => ProjectBinding::None,
        })
    }

    /// Darf das Gespräch außerhalb des Projekts gelesen werden (Gesprächswerkzeuge, App-Kontext)? Nur ein
    /// vorhandenes Gespräch ohne Projektbindung. Ein Projektgespräch, ein fehlendes Gespräch und ein
    /// `scope`, der sich nicht sicher lesen lässt, ergeben `false` (fail-closed); ein Lesefehler ebenso.
    pub fn ausserhalb_projekt_lesbar(&self, id: &str) -> bool {
        if !valid_id(id) {
            return false;
        }
        let conn = self.lock();
        let gefunden = conn
            .query_row(
                &format!("SELECT 1 FROM conversations c WHERE c.id = ?1 AND {OHNE_PROJEKT}"),
                params![id],
                |_| Ok(()),
            )
            .optional();
        match gefunden {
            Ok(g) => g.is_some(),
            Err(e) => {
                log::warn!("conversations: Projektbindung nicht lesbar: {e}");
                false
            }
        }
    }

    /// Für alte Vorlesezeilen nur die gespeicherte Antwort eines projektfreien Gesprächs lesen.
    /// Auch ein alter Scope ohne die übrigen Felder ist hier ausreichend.
    pub(crate) fn projektfreie_antwort(&self, gespraech: &str, eintrag: &str) -> Option<String> {
        if !valid_id(gespraech) || !valid_id(eintrag) {
            return None;
        }
        self.lock()
            .query_row(
                &format!(
                    "SELECT e.text FROM conversation_entries e
                JOIN conversations c ON c.id = e.conversation_id
                WHERE c.id = ?1 AND e.id = ?2 AND e.role = 'assistant' AND {OHNE_PROJEKT}"
                ),
                params![gespraech, eintrag],
                |r| r.get(0),
            )
            .ok()
    }

    pub fn append_entry(
        &self,
        conversation_id: &str,
        entry: NewEntry,
    ) -> Result<ConversationEntry> {
        check_id(conversation_id)?;
        validate_entry(&entry)?;
        let entzieht_freigabe = entry.entzieht_freigabe();
        let now = now_ts();
        let created_at = match &entry.created_at {
            Some(t) => capped_ts(t)?,
            None => now.clone(),
        };
        let stored = ConversationEntry {
            schema_version: SCHEMA_VERSION.to_string(),
            id: entry.id.unwrap_or_else(|| new_id("entry")),
            ts: now.clone(),
            trace_id: new_trace_id(),
            conversation_id: conversation_id.to_string(),
            role: entry.role,
            mode: entry.mode,
            text: entry.text,
            status: entry.status,
            created_at,
            author_id: entry.author_id,
            triggered_by: entry.triggered_by,
            model: entry.model,
            attachments: entry.attachments,
            variants: entry.variants,
            active_variant: entry.active_variant,
            sources: entry.sources,
            untrusted: entry.untrusted,
            reply_to: entry.reply_to,
            ext: entry.ext,
        };
        let conn = self.lock();
        let tx = conn.unchecked_transaction()?;
        let exists = tx
            .query_row(
                "SELECT 1 FROM conversations WHERE id = ?1",
                params![conversation_id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?;
        if exists.is_none() {
            bail!("Das Gespräch gibt es nicht (mehr).");
        }
        tx.execute(
            &format!(
                "INSERT INTO conversation_entries ({ENTRY_COLUMNS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                         ?17, ?18, ?19, ?20)"
            ),
            params![
                stored.id,
                stored.conversation_id,
                stored.schema_version,
                stored.ts,
                stored.trace_id,
                stored.role,
                stored.mode,
                stored.text,
                stored.status,
                stored.author_id,
                stored.triggered_by,
                stored.model,
                to_json(&stored.attachments)?,
                to_json(&stored.variants)?,
                stored.active_variant.map(i64::from),
                to_json(&stored.sources)?,
                stored.untrusted.map(|b| b as i64),
                stored.reply_to,
                stored.created_at,
                opt_to_json(&stored.ext)?,
            ],
        )
        .context("Der Beitrag konnte nicht gespeichert werden.")?;
        tx.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, conversation_id],
        )?;
        if entzieht_freigabe {
            app_bezug_in(&tx, conversation_id)?;
        }
        tx.commit()?;
        Ok(stored)
    }

    /// Ändert Text und Status eines Beitrags (eine als vollständig gespeicherte
    /// Antwort wurde beim Sprechen unterbrochen). Der Beitrag bleibt derselbe;
    /// `updated_at` der Unterhaltung ändert sich nicht.
    pub fn update_entry(
        &self,
        id: &str,
        text: String,
        status: String,
    ) -> Result<ConversationEntry> {
        check_id(id)?;
        check_enum(&status, STATUSES, "status")?;
        if text.chars().count() > MAX_TEXT_CHARS {
            bail!("Der Text darf höchstens {MAX_TEXT_CHARS} Zeichen lang sein.");
        }
        let conn = self.lock();
        let changed = conn.execute(
            "UPDATE conversation_entries SET text = ?1, status = ?2 WHERE id = ?3",
            params![text, status, id],
        )?;
        if changed == 0 {
            bail!("Den Beitrag gibt es nicht (mehr).");
        }
        let raw = conn.query_row(
            &format!("SELECT {ENTRY_COLUMNS} FROM conversation_entries WHERE id = ?1"),
            params![id],
            raw_entry,
        )?;
        entry_from(raw)
    }

    fn conversation(conn: &Connection, id: &str) -> Result<Conversation> {
        let raw = conn
            .query_row(
                &format!("SELECT {CONVERSATION_COLUMNS} FROM conversations WHERE id = ?1"),
                params![id],
                raw_conversation,
            )
            .optional()?
            .ok_or_else(|| anyhow!("Das Gespräch gibt es nicht (mehr)."))?;
        conversation_from(raw)
    }
}
