//! Bibliothek im Geräte-Sync (lva#210 P5, Spec
//! `docs/superpowers/specs/2026-11-02-bibliothek-sync.md`).
//!
//! Bibliotheks-Sammlungen:
//! - `reading_history`: je Buch Koordinatenstände und Sitzungen, getrennt von `progress`;
//! - `book`: `buch.json` ohne lokale Felder, dazu `files` (Verweise in die
//!   Dateiablage) und `updated` (ms);
//! - `progress`: ein Fortschritts-Datensatz (`progress.<schlüssel>` aus
//!   `fortschritt.json`), Kennung `p_` + 40 Hex von SHA-256(schlüssel);
//! - `bookmark`: Lesezeichen und Weiterlese-Stellen (`tts.bookmarks.*`,
//!   `tts.resume.*`) sowie die Stimmen je Buchsprache (`tts.voice.*`,
//!   lva#352), Kennung `b_` + 40 Hex von SHA-256(schlüssel).
//!
//! `updated` eines Buchs führt der Desktop in `<buch>/sync.json`: ändert sich
//! der Inhalt des Buchs, rückt der Zeitpunkt nach. Dort stehen auch die
//! Dateiverweise, die von einem anderen Gerät kamen und noch nicht geladen
//! sind (`pending`).

use super::blobs::{self, FileStamp, Source};
use super::collect::{self, LocalObject};
use super::crypto::KEY_LEN;
use crate::library::{self, LibraryBook};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use tauri::AppHandle;

pub const COLLECTION_BOOK: &str = "book";
pub const COLLECTION_PROGRESS: &str = "progress";
pub const COLLECTION_READING_HISTORY: &str = "reading_history";
pub const COLLECTION_BOOKMARK: &str = "bookmark";
/// Push-Grenze für Fortschritt und Historie, wie am iPhone (256 KiB).
pub const MAX_PROGRESS_PLAINTEXT: usize = 256 * 1024;

const SIDECAR: &str = "sync.json";
const PROGRESS_PREFIX: &str = "progress.";
const HISTORY_PREFIX: &str = "reading_history.";
const BOOKMARK_PREFIXES: [&str; 3] = ["tts.bookmarks.", "tts.resume.", VOICE_PREFIX];
/// Stimme je Buchsprache (lva#352): `tts.voice.lang.<sprache>`,
/// `tts.voice.book.<buch>.<sprache>`; Wert JSON mit `updated` (ms).
const VOICE_PREFIX: &str = "tts.voice.";
/// Ein Buchtext größer als das ist kein Buch, sondern ein Irrläufer.
pub const MAX_TEXT_BYTES: u64 = 64 * 1024 * 1024;
/// Gelöschte Bücher wandern hierhin statt ins Nichts (wie „Entfernen“).
const TRASH: &str = ".papierkorb";

// ---------------------------------------------------------------------------
// Datenformate
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct BlobRef {
    pub blob: String,
    pub size: u64,
    pub chunks: u64,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

impl BlobRef {
    pub(crate) fn new(key: &[u8; KEY_LEN], stamp: &FileStamp) -> Option<Self> {
        Some(Self {
            blob: blobs::blob_id_of(key, stamp)?,
            size: stamp.size,
            chunks: blobs::chunk_count(stamp.size),
            kind: None,
            file: None,
        })
    }

    pub(crate) fn valid(&self) -> bool {
        blobs::valid_blob_id(&self.blob)
            && (self.chunks == blobs::chunk_count(self.size)
                || (self.chunks == 1 && self.size <= blobs::LEGACY_ONE_CHUNK_MAX))
            && self.chunks <= blobs::MAX_CHUNKS
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct BookFiles {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<BlobRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<BlobRef>,
    #[serde(default)]
    pub audio: Vec<BlobRef>,
    /// Weitere Sprachfassungen (lva#344): Text und Hörbuch je Fassungskennung.
    /// Altgeräte ignorieren das Feld.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub editions: BTreeMap<String, EditionFiles>,
    /// Kurzbücher, je Sprache das neueste (`kurzbuch-<sprache>.md`). Andere Geräte lesen
    /// sie; erzeugt werden sie aus den KI-Dokumente eines PCs, geladen wird hier nichts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kurzbuecher: Vec<KurzbuchRef>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct EditionFiles {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<BlobRef>,
    /// Eigenes Cover der Fassung (`covers/<fassung>.*`; bei der Hauptfassung `cover.*`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<BlobRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio: Vec<BlobRef>,
}

/// Datei eines Kurzbuchs samt Herkunft für die Anzeige.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct KurzbuchRef {
    #[serde(flatten)]
    pub blob: BlobRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_ms: Option<f64>,
    /// Quellenumfang, z. B. „Ganzes Buch“.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Sprachcode wie `de` oder `pt-br`; er steht im Dateinamen und in Pfaden der Clients.
fn valid_language(code: &str) -> bool {
    let mut parts = code.split('-');
    let main = parts.next().unwrap_or("");
    let region = parts.next();
    (2..=3).contains(&main.len())
        && main.bytes().all(|b| b.is_ascii_lowercase())
        && region.is_none_or(|r| {
            (2..=8).contains(&r.len())
                && r.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
        && parts.next().is_none()
}

/// Je Sprache das zuletzt erstellte Kurzbuch, egal von welchem Gerät. Bei gleichem
/// Datum entscheiden Blob-Kennung, Modell und Quelle: Alle Geräte wählen dasselbe,
/// gleich in welcher Reihenfolge die Stände ankommen.
fn merge_kurzbuecher(own: &[KurzbuchRef], received: &[KurzbuchRef]) -> Vec<KurzbuchRef> {
    fn order(a: &KurzbuchRef, b: &KurzbuchRef) -> std::cmp::Ordering {
        // Ohne Datum gilt als älter als jedes Datum.
        let date = match (a.created_ms, b.created_ms) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            (x, y) => x.is_some().cmp(&y.is_some()),
        };
        date.then_with(|| a.blob.blob.cmp(&b.blob.blob))
            .then_with(|| a.blob.size.cmp(&b.blob.size))
            .then_with(|| a.blob.chunks.cmp(&b.blob.chunks))
            .then_with(|| a.blob.kind.cmp(&b.blob.kind))
            .then_with(|| a.model.cmp(&b.model))
            .then_with(|| a.source.cmp(&b.source))
    }
    let mut best: BTreeMap<String, KurzbuchRef> = BTreeMap::new();
    for k in own.iter().chain(received) {
        let Some(language) = kurzbuch_language(k.blob.file.as_deref()) else {
            continue;
        };
        let better = best
            .get(language)
            .is_none_or(|known| order(k, known).is_gt());
        if better {
            best.insert(language.to_string(), k.clone());
        }
    }
    best.into_values().collect()
}

fn received_kurzbuecher(files: &BookFiles) -> Vec<KurzbuchRef> {
    files
        .kurzbuecher
        .iter()
        .filter(|k| kurzbuch_language(k.blob.file.as_deref()).is_some())
        .cloned()
        .collect()
}

fn kurzbuch_language(file: Option<&str>) -> Option<&str> {
    file?
        .strip_prefix("kurzbuch-")?
        .strip_suffix(".md")
        .filter(|l| valid_language(l))
}

impl BookFiles {
    pub fn refs(&self) -> impl Iterator<Item = &BlobRef> {
        self.text
            .iter()
            .chain(self.cover.iter())
            .chain(self.audio.iter())
            .chain(
                self.editions
                    .values()
                    .flat_map(|e| e.text.iter().chain(e.cover.iter()).chain(e.audio.iter())),
            )
            .chain(self.kurzbuecher.iter().map(|k| &k.blob))
    }

    fn is_empty(&self) -> bool {
        self.text.is_none()
            && self.cover.is_none()
            && self.audio.is_empty()
            && self
                .editions
                .values()
                .all(|e| e.text.is_none() && e.cover.is_none() && e.audio.is_empty())
    }
}

/// `<buch>/sync.json`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Sidecar {
    /// Zuletzt geändert (Unix-ms), wie es im `book`-Objekt steht.
    #[serde(default)]
    pub updated: f64,
    /// Hash des Buchs ohne `updated`: weicht er ab, ist das Buch geändert.
    #[serde(default)]
    pub hash: String,
    /// Von einem anderen Gerät gemeldet, hier noch nicht vorhanden.
    #[serde(default)]
    pub pending: BookFiles,
}

/// Abgleichstand des Buchs. Fehlt `sync.json`, gilt der leere Stand. Ein
/// Lese- oder Formatfehler ist ein Fehler (lva#1282): Ein leerer Stand, der
/// danach geschrieben wird, verlöre die ausstehenden Downloads.
fn read_sidecar(dir: &Path) -> Result<Sidecar, String> {
    let raw = match std::fs::read_to_string(dir.join(SIDECAR)) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Sidecar::default()),
        Err(e) => return Err(format!("Abgleichstand nicht lesbar: {e}")),
    };
    serde_json::from_str(&raw).map_err(|e| format!("Abgleichstand nicht lesbar: {e}"))
}

fn write_sidecar(dir: &Path, s: &Sidecar) -> Result<(), String> {
    let raw = serde_json::to_vec(s).map_err(|e| e.to_string())?;
    crate::commands::pages::write_atomic(&dir.join(SIDECAR), &raw)
}

/// Werte, die zwischen Rust und Swift gleich aussehen sollen: ohne `null`,
/// ganzzahlige Gleitkommazahlen als Ganzzahl (Swift schreibt `1.0` als `1`).
pub fn normalize(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k.clone(), normalize(v)))
                .collect::<Map<_, _>>(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(normalize).collect()),
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 9.0e15 => json!(f as i64),
            _ => v.clone(),
        },
        other => other.clone(),
    }
}

fn hex40(key: &str) -> String {
    blobs::hex(&Sha256::digest(key.as_bytes()))[..40].to_string()
}

pub fn progress_object_id(key: &str) -> String {
    format!("p_{}", hex40(key))
}

pub fn bookmark_object_id(key: &str) -> String {
    format!("b_{}", hex40(key))
}

pub(super) fn is_bookmark_key(k: &str) -> bool {
    BOOKMARK_PREFIXES.iter().any(|p| k.starts_with(p))
}

/// Das Buch als Sync-Wert ohne `files`/`updated`: Anzeigefelder und
/// gerätelokale Transkriptions-Aufträge fallen weg.
/// Gerätelokale Aufträge aus einer Audiofassung entfernen.
fn strip_jobs(audio: &mut Map<String, Value>) {
    audio.remove("transcript_job");
    if let Some(Value::Array(tracks)) = audio.get_mut("tracks") {
        for t in tracks.iter_mut() {
            if let Value::Object(t) = t {
                t.remove("transcript_job");
                t.remove("transcript_jobs");
            }
        }
    }
}

pub fn book_core(book: &LibraryBook) -> Value {
    let mut v = serde_json::to_value(book).unwrap_or(Value::Null);
    if let Value::Object(m) = &mut v {
        for k in ["cover_path", "audio_path", "audio_paths"] {
            m.remove(k);
        }
        if let Some(Value::Object(audio)) = m.get_mut("audio") {
            strip_jobs(audio);
        }
        if let Some(Value::Array(eds)) = m.get_mut("editions") {
            for e in eds.iter_mut() {
                if let Value::Object(e) = e {
                    e.remove("audio_paths");
                    if let Some(Value::Object(audio)) = e.get_mut("audio") {
                        strip_jobs(audio);
                    }
                }
            }
        }
    }
    normalize(&v)
}

fn with_files(core: &Value, files: &BookFiles) -> Value {
    let mut v = core.clone();
    if let Value::Object(m) = &mut v {
        m.insert(
            "files".into(),
            normalize(&serde_json::to_value(files).unwrap_or(Value::Null)),
        );
    }
    v
}

fn with_updated(v: &Value, updated: f64) -> Value {
    let mut v = v.clone();
    if let Value::Object(m) = &mut v {
        m.insert("updated".into(), normalize(&json!(updated)));
    }
    v
}

// ---------------------------------------------------------------------------
// Fortschritt zusammenführen (wie `mergeRecordText` in progress.ts)
// ---------------------------------------------------------------------------

fn ranges(v: Option<&Value>) -> Vec<(f64, f64)> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    let r = r.as_array()?;
                    Some((r.first()?.as_f64()?, r.get(1)?.as_f64()?))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn merge_ranges(mut rs: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    rs.retain(|(a, b)| a.is_finite() && b.is_finite() && b > a);
    rs.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for r in rs {
        match out.last_mut() {
            Some(last) if r.0 <= last.1 => last.1 = last.1.max(r.1),
            _ => out.push(r),
        }
    }
    out
}

/// Zwei Fassungen eines Datensatzes: Stelle und Anker vom neueren `updated`
/// (bei Gleichstand gewinnt `local`), Bereiche vereinigt, Länge = Maximum,
/// „fertig“ bleibt. `None`, wenn eine Seite kein Datensatz ist.
pub fn merge_record(local: &Value, remote: &Value) -> Option<Value> {
    let coordinate = |v: &Value| v.get("source_hash").and_then(Value::as_str)
        .filter(|s| !s.is_empty()).map(|s| format!("hash:{s}")).unwrap_or_else(|| "raw".into());
    let mut coordinates: BTreeMap<String, Value> = BTreeMap::new();
    for value in [local, remote] {
        value.as_object()?.get("offset")?.as_f64()?;
        let history = value.get("coordinate_history").and_then(Value::as_object);
        for saved in history.into_iter().flat_map(|h| h.values()).chain(std::iter::once(value)) {
            let mut plain = saved.as_object()?.clone();
            plain.remove("coordinate_history");
            let plain = Value::Object(plain);
            let key = coordinate(&plain);
            let merged = coordinates.get(&key).and_then(|old| merge_current(old, &plain)).unwrap_or(plain);
            coordinates.insert(key, merged);
        }
    }
    let updated = |v: &Value| v.get("updated").and_then(Value::as_f64).unwrap_or(0.0);
    let active = if updated(local) >= updated(remote) { local } else { remote };
    let mut merged = coordinates.remove(&coordinate(active))?.as_object()?.clone();
    if !coordinates.is_empty() {
        merged.insert("coordinate_history".into(), serde_json::to_value(coordinates).ok()?);
    }
    if local.get("reading_log").is_some() || remote.get("reading_log").is_some() {
        merged.insert("reading_log".into(), merge_reading_log(local.get("reading_log"), remote.get("reading_log")));
    }
    Some(normalize(&Value::Object(merged)))
}

fn merge_current(local: &Value, remote: &Value) -> Option<Value> {
    let (x, y) = (local.as_object()?, remote.as_object()?);
    x.get("offset")?.as_f64()?;
    y.get("offset")?.as_f64()?;
    let upd = |m: &Map<String, Value>| m.get("updated").and_then(Value::as_f64).unwrap_or(0.0);
    let (older, newer) = if upd(x) >= upd(y) { (y, x) } else { (x, y) };
    let mut merged = older.clone();
    for (k, v) in newer {
        merged.insert(k.clone(), v.clone());
    }
    for field in ["heard", "read"] {
        let mut all = ranges(older.get(field));
        all.extend(ranges(newer.get(field)));
        let joined: Vec<Value> = merge_ranges(all)
            .into_iter()
            .map(|(a, b)| json!([a, b]))
            .collect();
        merged.insert(field.into(), Value::Array(joined));
    }
    let len = |m: &Map<String, Value>| m.get("length").and_then(Value::as_f64).unwrap_or(0.0);
    merged.insert("length".into(), json!(len(newer).max(len(older))));
    let fin = |m: &Map<String, Value>| m.get("finished").and_then(Value::as_bool) == Some(true);
    if fin(older) || fin(newer) {
        merged.insert("finished".into(), json!(true));
    }
    // Altstände ohne frontier zählen über Bereiche, sonst über offset (wie VoiceCore).
    let reach = |m: &Map<String, Value>| {
        let end = ["heard", "read"].iter().flat_map(|f| ranges(m.get(*f)))
            .map(|(_, b)| b).fold(0.0_f64, f64::max);
        if fin(m) && len(m) > 0.0 { return len(m).max(end); }
        m.get("frontier").and_then(Value::as_f64).map(|f| f.max(end))
            .unwrap_or_else(|| if end > 0.0 { end } else { m["offset"].as_f64().unwrap_or(0.0).max(0.0) })
    };
    let frontier = reach(older).max(reach(newer));
    if frontier > 0.0 || older.contains_key("frontier") || newer.contains_key("frontier") {
        merged.insert("frontier".into(), json!(frontier));
    }
    if older.contains_key("reading_log") || newer.contains_key("reading_log") {
        merged.insert("reading_log".into(), merge_reading_log(older.get("reading_log"), newer.get("reading_log")));
    }
    Some(normalize(&Value::Object(merged)))
}

/// Plattformgleicher oberer JSON-Etat: Zahlen 32 Bytes, Strings mit Slash-Escaping.
fn reading_log_budget(value: &Value) -> usize {
    match value {
        Value::Null => 4,
        Value::Bool(_) => 5,
        Value::Number(_) => 32,
        Value::String(s) => 2 + s.chars().map(|c| match c {
            '"' | '\\' | '/' => 2,
            '\u{0008}' | '\u{000c}' | '\n' | '\r' | '\t' => 2,
            c if c < '\u{0020}' => 6,
            c => c.len_utf8(),
        }).sum::<usize>(),
        Value::Array(a) => 2 + a.len().saturating_sub(1) + a.iter().map(reading_log_budget).sum::<usize>(),
        Value::Object(o) => 2 + o.len().saturating_sub(1) + o.iter()
            .map(|(k, v)| reading_log_budget(&Value::String(k.clone())) + 1 + reading_log_budget(v)).sum::<usize>(),
    }
}

/// Union nach Gerät und Beginn; neueste 256 mit 120 KiB Bytebudget.
fn merge_reading_log(a: Option<&Value>, b: Option<&Value>) -> Value {
    let mut entries: BTreeMap<(String, String), Value> = BTreeMap::new();
    let mut unknown = Vec::new();
    for entry in [a, b].into_iter().flatten().filter_map(Value::as_array).flatten() {
        let (Some(device), Some(start)) = (entry.get("device").and_then(Value::as_str),
                                           entry.get("start_ms").and_then(Value::as_f64)) else {
            if !unknown.contains(entry) { unknown.push(entry.clone()); }
            continue;
        };
        let key = (device.to_string(), start.to_string());
        if let Some(old) = entries.get_mut(&key) {
            let end = |v: &Value| v.get("end_ms").and_then(Value::as_f64).unwrap_or(0.0);
            let (older, newer) = if end(entry) > end(old) { (old.clone(), entry.clone()) }
                                else { (entry.clone(), old.clone()) };
            let mut merged = older.as_object().cloned().unwrap_or_default();
            merged.extend(newer.as_object().cloned().unwrap_or_default());
            for field in ["end_ms", "to"] {
                let max = [old.get(field), entry.get(field)].into_iter().flatten()
                    .filter_map(Value::as_f64).reduce(f64::max);
                if let Some(max) = max { merged.insert(field.into(), json!(max)); }
            }
            *old = Value::Object(merged);
        } else { entries.insert(key, entry.clone()); }
    }
    let mut out: Vec<Value> = entries.into_values().collect();
    out.sort_by(|a, b| a["start_ms"].as_f64().unwrap_or(0.0).total_cmp(&b["start_ms"].as_f64().unwrap_or(0.0))
        .then_with(|| a["device"].as_str().cmp(&b["device"].as_str())));
    out.extend(unknown);
    if out.len() > 256 { out.drain(..out.len() - 256); }
    while !out.is_empty() && reading_log_budget(&Value::Array(out.clone())) > 120 * 1024 {
        out.remove(0);
    }
    Value::Array(out)
}

// ---------------------------------------------------------------------------
// Sammeln
// ---------------------------------------------------------------------------

/// Eine Datei, die vor dem Push des Buchs in der Ablage sein muss.
#[derive(Clone, Debug)]
pub struct PendingUpload {
    pub blob: BlobRef,
    pub source: Source,
    /// Bei Dateien: Größe, Zeit und Prüfsumme, aus denen die Kennung stammt.
    /// Weicht die Datei beim Hochladen davon ab, wird nicht abgeschlossen.
    pub stamp: Option<FileStamp>,
}

#[derive(Default)]
pub struct LibraryLocal {
    pub objects: Vec<LocalObject>,
    /// Buch-Kennung → Dateien dieses Buchs, die lokal vorliegen.
    pub uploads: BTreeMap<String, Vec<PendingUpload>>,
    /// Bücher, die es gibt, die aber in diesem Lauf nicht gepusht werden
    /// (Prüfsummen noch nicht fertig, `buch.json` unlesbar). Sie gelten
    /// nicht als gelöscht.
    pub held: BTreeSet<String>,
    /// Einzelne Bücher, die nicht gesammelt werden konnten (für den Status).
    pub warnings: Vec<String>,
}

struct BookBuild {
    core_files: Value,
    uploads: Vec<PendingUpload>,
    ready: bool,
}

fn page_text(app: &AppHandle, page_id: &str) -> Option<String> {
    collect::read_page(app, page_id)
        .ok()
        .flatten()
        .and_then(|v| v.get("state")?.get("text")?.as_str().map(str::to_owned))
}

struct KurzbuchDoc {
    language: String,
    text: String,
    model: String,
    created_ms: f64,
    source: String,
}

/// Neuestes Kurzbuch je Sprache einer Vorlesen-Seite, nach Sprache sortiert.
fn kurzbuecher(app: &AppHandle, page_id: &str) -> Vec<KurzbuchDoc> {
    let Some(dir) = crate::commands::pages::page_path(app, page_id)
        .ok()
        .filter(|d| d.is_dir())
    else {
        return Vec::new();
    };
    let docs: Vec<_> = crate::book_ai::store::list(&dir)
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.template_id == crate::book_ai::kurzbuch::TEMPLATE_ID)
        .collect();
    let keys = docs
        .iter()
        .map(|d| (d.language.as_deref(), d.modified_ms, d.id.as_str()));
    newest_per_language(keys)
        .into_iter()
        .filter_map(|(language, id)| {
            let doc = docs.iter().find(|d| d.id == id)?;
            let text = crate::book_ai::store::read_text(&dir, &id).ok()?;
            (!text.trim().is_empty()).then(|| KurzbuchDoc {
                language,
                text,
                model: doc.model.clone(),
                created_ms: doc.created_ms,
                source: doc.source_label.clone(),
            })
        })
        .collect()
}

/// Sprache → Dokument. Ohne gültige Angabe gilt Deutsch wie bei älteren Kurzbüchern,
/// bei gleichem Zeitstempel entscheidet die Kennung, damit jeder Lauf gleich ausgeht.
fn newest_per_language<'a>(
    docs: impl Iterator<Item = (Option<&'a str>, f64, &'a str)>,
) -> Vec<(String, String)> {
    let mut newest: BTreeMap<String, (f64, &str)> = BTreeMap::new();
    for (language, modified, id) in docs {
        let language = language.filter(|l| valid_language(l)).unwrap_or("de");
        let better = newest
            .get(language)
            .is_none_or(|(ms, known)| modified > *ms || (modified == *ms && id > *known));
        if better {
            newest.insert(language.to_string(), (modified, id));
        }
    }
    newest
        .into_iter()
        .map(|(l, (_, id))| (l, id.to_string()))
        .collect()
}

fn build_book(
    host: &dyn Host,
    key: &[u8; KEY_LEN],
    dir: &Path,
    book: &LibraryBook,
    side: &Sidecar,
    cache: &mut BTreeMap<String, FileStamp>,
    budget: &mut u64,
) -> Result<BookBuild, String> {
    // Altbestand (flach) gehört mit Fassungen zu `ed_<buch>`, auch wenn
    // `wanted` noch nicht lief – sonst ginge er beim Versand verloren.
    let mut upgraded = side.clone();
    let side = if upgrade_pending(&mut upgraded.pending, book) {
        &upgraded
    } else {
        side
    };
    let mut files = BookFiles::default();
    let mut uploads = Vec::new();
    let mut ready = true;

    // Text: die Vorlesen-Seite ist die Quelle; fehlt sie, der gemeldete Verweis.
    let text = book
        .text
        .as_ref()
        .filter(|t| !t.page_id.is_empty())
        .and_then(|t| host.text(&t.page_id))
        .filter(|t| !t.is_empty());
    match text {
        Some(t) => {
            let bytes = t.into_bytes();
            if let Some(r) = BlobRef::new(key, &blobs::stamp_bytes(&bytes)) {
                uploads.push(PendingUpload {
                    blob: r.clone(),
                    source: Source::Bytes(bytes),
                    stamp: None,
                });
                files.text = Some(r);
            }
        }
        None => {
            files.text = side
                .pending
                .text
                .clone()
                .filter(|_| book.editions.is_empty())
                .or_else(|| {
                    // Mit Fassungen steht der ausstehende Text unter der Kennung.
                    library::editions::primary_id(book)
                        .and_then(|p| side.pending.editions.get(p))
                        .and_then(|ef| ef.text.clone())
                })
                .filter(|_| book.text.is_some())
        }
    }

    match library::sync_cover_file(dir) {
        Some(path) => match blobs::stamp(cache, &path, budget)? {
            Some(s) => {
                if let Some(mut r) = BlobRef::new(key, &s) {
                    r.kind = path.extension().map(|e| e.to_string_lossy().to_lowercase());
                    uploads.push(PendingUpload {
                        blob: r.clone(),
                        source: Source::File(path),
                        stamp: Some(s),
                    });
                    files.cover = Some(r);
                }
            }
            None => ready = false,
        },
        None => {
            // Mit Fassungen steht das ausstehende Cover unter der Kennung.
            files.cover = side
                .pending
                .cover
                .clone()
                .filter(|_| book.editions.is_empty())
                .or_else(|| {
                    library::editions::primary_id(book)
                        .and_then(|p| side.pending.editions.get(p))
                        .and_then(|ef| ef.cover.clone())
                })
        }
    }

    if let Some(audio) = &book.audio {
        for track in library::tracks_of(audio) {
            let path = dir.join("audio").join(&track.file);
            if path.is_file() {
                match blobs::stamp(cache, &path, budget)? {
                    Some(s) => {
                        if let Some(mut r) = BlobRef::new(key, &s) {
                            r.file = Some(track.file.clone());
                            uploads.push(PendingUpload {
                                blob: r.clone(),
                                source: Source::File(path),
                                stamp: Some(s),
                            });
                            files.audio.push(r);
                        }
                    }
                    None => ready = false,
                }
            } else if let Some(r) = side
                .pending
                .audio
                .iter()
                .find(|r| r.file.as_deref() == Some(track.file.as_str()))
            {
                files.audio.push(r.clone());
            }
        }
    }
    // Weitere Sprachfassungen: Text der eigenen Seite, Hörbuchteile flach.
    let primary = library::editions::primary_id(book).map(str::to_string);
    for e in book
        .editions
        .iter()
        .filter(|e| Some(&e.id) != primary.as_ref())
    {
        let mut ef = EditionFiles::default();
        let pending = side.pending.editions.get(&e.id);
        let text = e
            .text
            .as_ref()
            .filter(|t| !t.page_id.is_empty())
            .and_then(|t| host.text(&t.page_id))
            .filter(|t| !t.is_empty());
        match text {
            Some(t) => {
                let bytes = t.into_bytes();
                if let Some(r) = BlobRef::new(key, &blobs::stamp_bytes(&bytes)) {
                    uploads.push(PendingUpload {
                        blob: r.clone(),
                        source: Source::Bytes(bytes),
                        stamp: None,
                    });
                    ef.text = Some(r);
                }
            }
            None => {
                ef.text = pending
                    .and_then(|p| p.text.clone())
                    .filter(|_| e.text.is_some())
            }
        }
        if let Some(audio) = &e.audio {
            for track in library::tracks_of(audio) {
                let path = dir.join("audio").join(&track.file);
                if path.is_file() {
                    match blobs::stamp(cache, &path, budget)? {
                        Some(st) => {
                            if let Some(mut r) = BlobRef::new(key, &st) {
                                r.file = Some(track.file.clone());
                                uploads.push(PendingUpload {
                                    blob: r.clone(),
                                    source: Source::File(path),
                                    stamp: Some(st),
                                });
                                ef.audio.push(r);
                            }
                        }
                        None => ready = false,
                    }
                } else if let Some(r) = pending.and_then(|p| {
                    p.audio
                        .iter()
                        .find(|r| r.file.as_deref() == Some(track.file.as_str()))
                }) {
                    ef.audio.push(r.clone());
                }
            }
        }
        match library::editions::edition_cover(dir, &e.id) {
            Some(path) => match blobs::stamp(cache, &path, budget)? {
                Some(st) => {
                    if let Some(mut r) = BlobRef::new(key, &st) {
                        r.kind = path.extension().map(|x| x.to_string_lossy().to_lowercase());
                        uploads.push(PendingUpload {
                            blob: r.clone(),
                            source: Source::File(path),
                            stamp: Some(st),
                        });
                        ef.cover = Some(r);
                    }
                }
                None => ready = false,
            },
            None => ef.cover = pending.and_then(|p| p.cover.clone()),
        }
        if ef.text.is_some() || ef.cover.is_some() || !ef.audio.is_empty() {
            files.editions.insert(e.id.clone(), ef);
        }
    }
    for doc in book
        .text
        .as_ref()
        .map(|t| host.kurzbuecher(&t.page_id))
        .unwrap_or_default()
    {
        let bytes = doc.text.into_bytes();
        if let Some(mut r) = BlobRef::new(key, &blobs::stamp_bytes(&bytes)) {
            r.kind = Some("md".into());
            r.file = Some(format!("kurzbuch-{}.md", doc.language));
            uploads.push(PendingUpload {
                blob: r.clone(),
                source: Source::Bytes(bytes),
                stamp: None,
            });
            files.kurzbuecher.push(KurzbuchRef {
                blob: r,
                model: Some(doc.model),
                created_ms: Some(doc.created_ms),
                source: Some(doc.source),
            });
        }
    }
    // Ein PC ohne diese KI-Dokumente gibt empfangene Kurzbücher unverändert weiter.
    files.kurzbuecher = merge_kurzbuecher(&files.kurzbuecher, &side.pending.kurzbuecher);
    Ok(BookBuild {
        core_files: with_files(&book_core(book), &files),
        uploads,
        ready,
    })
}

/// Prüfsummen der Dateien eines Buchs vorab berechnen, OHNE die
/// Bibliotheks-Sperre: das Einlesen großer Hörbücher dauert, und die
/// Oberfläche sichert währenddessen Fortschritt über dieselbe Sperre. Unter
/// der Sperre reicht danach der Zwischenspeicher.
fn prewarm(
    dir: &Path,
    book: &LibraryBook,
    cache: &mut BTreeMap<String, FileStamp>,
    budget: &mut u64,
) {
    let mut paths: Vec<PathBuf> = library::sync_cover_file(dir).into_iter().collect();
    paths.extend(
        library::editions::all_tracks(book)
            .iter()
            .map(|t| dir.join("audio").join(&t.file))
            .filter(|p| p.is_file()),
    );
    for p in paths {
        if let Err(e) = blobs::stamp(cache, &p, budget) {
            log::warn!("Sync: Prüfsumme von {} nicht lesbar: {e}", p.display());
        }
    }
}

fn mtime_ms(path: &Path) -> f64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

fn now_ms() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64
}

/// Den Zeitpunkt eines Buchs fortschreiben: ändert sich sein Inhalt, gilt
/// „jetzt“; das erste Mal die Änderungszeit von `buch.json`.
fn stamp_updated(dir: &Path, side: &mut Sidecar, core_files: &Value) -> Result<f64, String> {
    let h = collect::hash(core_files);
    if side.hash != h {
        side.updated = if side.hash.is_empty() {
            mtime_ms(&dir.join("buch.json"))
        } else {
            now_ms()
        };
        side.hash = h;
        write_sidecar(dir, side)?;
    }
    Ok(side.updated)
}

/// Bücher mit gültiger Kennung, auch wenn `buch.json` gerade unlesbar ist.
/// Ein unlesbarer Eintrag bricht ab: Eine unvollständige Inventur darf kein Buch
/// als gelöscht melden, sonst schöbe der Grabstein es auf anderen Geräten in den
/// Papierkorb (Codex #1279).
pub(crate) fn book_dirs(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let entries = std::fs::read_dir(root).map_err(|e| format!("Bibliothek nicht lesbar: {e}"))?;
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("Bibliothek nicht vollständig lesbar: {e}"))?;
        // Nur Namen, die eine Buchkennung sein können, zählen zur Inventur.
        let id = entry.file_name().to_string_lossy().into_owned();
        let Ok(dir) = library::sync_book_dir(root, &id) else {
            continue;
        };
        let is_dir = std::fs::metadata(&dir)
            .map_err(|e| format!("Bibliothek nicht vollständig lesbar: {e}"))?
            .is_dir();
        if is_dir {
            out.push((id, dir));
        }
    }
    Ok(out)
}

/// Alle Bibliotheks-Objekte. `cache` sind die Prüfsummen der Dateien (im
/// Ledger), `budget` begrenzt, was ein Lauf neu einlesen darf.
pub fn collect_library(
    app: &AppHandle,
    key: &[u8; KEY_LEN],
    cache: &mut BTreeMap<String, FileStamp>,
    budget: &mut u64,
) -> Result<LibraryLocal, String> {
    let root = library::sync_root(app)?;
    for (_, dir) in book_dirs(&root)? {
        if let Some(book) = library::sync_read_book(&dir) {
            prewarm(&dir, &book, cache, budget);
        }
    }
    let _guard = library::sync_lock();
    let mut out = LibraryLocal::default();
    for (id, dir) in book_dirs(&root)? {
        let Some(book) = library::sync_read_book(&dir) else {
            out.held.insert(id);
            continue;
        };
        // Altbestand (flach) vor dem Versand den Fassungen zuordnen.
        let mut side = match read_sidecar_for(&dir, Some(&book)) {
            Ok(side) => side,
            Err(e) => {
                // Ohne gelesenen Abgleichstand nichts senden und nichts schreiben.
                log::warn!("Sync: Buch {id} zurückgehalten: {e}");
                out.warnings.push(format!("Buch „{}“: {e}", book.title));
                out.held.insert(id);
                continue;
            }
        };
        // Nur noch der Zwischenspeicher: wer jetzt ungeprüft ist, wartet.
        let mut no_budget = 0;
        let host = AppHost {
            app,
            device_name: "",
        };
        let built = match build_book(&host, key, &dir, &book, &side, cache, &mut no_budget) {
            Ok(b) => b,
            Err(e) => {
                // Ein Buch mit unlesbarer Datei hält den Abgleich nicht an.
                log::warn!("Sync: Buch {id} übersprungen: {e}");
                out.warnings.push(format!("Buch „{}“: {e}", book.title));
                out.held.insert(id);
                continue;
            }
        };
        if !built.ready {
            out.held.insert(id);
            continue;
        }
        let updated = match stamp_updated(&dir, &mut side, &built.core_files) {
            Ok(u) => u,
            Err(e) => {
                out.warnings.push(format!("Buch „{}“: {e}", book.title));
                out.held.insert(id);
                continue;
            }
        };
        let value = with_updated(&built.core_files, updated);
        if collect::canonical(&value).len() > collect::MAX_PLAINTEXT {
            // Vor dem Hochladen prüfen, sonst gehen Gigabytes für ein Buch
            // hinaus, das der Hub dann abweist.
            out.warnings.push(format!(
                "Buch „{}“ ist für den Abgleich zu groß",
                book.title
            ));
            out.held.insert(id);
            continue;
        }
        out.uploads.insert(id.clone(), built.uploads);
        out.objects.push(LocalObject {
            collection: COLLECTION_BOOK,
            id,
            value,
        });
    }
    // Prüfsummen verschwundener Dateien nicht ewig mitschleppen.
    cache.retain(|p, _| Path::new(p).is_file());

    let map = progress_for_sync(&root)?;
    out.objects.extend(library_progress_objects(&root, &map)?);
    Ok(out)
}

/// `fortschritt.json` für den Sync. Anders als der Befehl der Oberfläche
/// legt ein unlesbarer Stand hier nichts beiseite und gilt nicht als leer:
/// sonst schickte der Sync für jeden Eintrag einen Grabstein.
fn progress_for_sync(root: &Path) -> Result<BTreeMap<String, String>, String> {
    match std::fs::read_to_string(root.join("fortschritt.json")) {
        Ok(raw) => {
            serde_json::from_str(&raw).map_err(|e| format!("fortschritt.json unlesbar: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("fortschritt.json nicht lesbar: {e}")),
    }
}

/// So, wie das iPhone einen Datensatz liest: `offset` Pflicht, die übrigen
/// Felder vom erwarteten Typ, wenn vorhanden.
fn valid_record(r: &Value) -> bool {
    let Some(m) = r.as_object() else {
        return false;
    };
    let num = |k: &str| m.get(k).is_none_or(|v| v.is_number() || v.is_null());
    m.get("offset").is_some_and(Value::is_number)
        && num("length")
        && num("updated")
        && m.get("anchor").is_none_or(|v| v.is_string() || v.is_null())
        && m.get("finished")
            .is_none_or(|v| v.is_boolean() || v.is_null())
}

pub fn progress_objects(map: &BTreeMap<String, String>) -> Vec<LocalObject> {
    let mut out = Vec::new();
    for (k, raw) in map {
        if let Some(sub) = k.strip_prefix(PROGRESS_PREFIX) {
            let Ok(record) = serde_json::from_str::<Value>(raw) else {
                continue;
            };
            if !valid_record(&record) {
                continue;
            }
            out.push(LocalObject {
                collection: COLLECTION_PROGRESS,
                id: progress_object_id(sub),
                value: json!({ "key": sub, "record": progress_wire_record(&record) }),
            });
        } else if is_bookmark_key(k) {
            out.push(LocalObject {
                collection: COLLECTION_BOOKMARK,
                id: bookmark_object_id(k),
                value: json!({ "key": k, "value": raw }),
            });
        }
    }
    out
}

/// Lokale Historie bleibt für Wiedergabe und Koordinatenwechsel erhalten.
pub fn progress_wire_record(record: &Value) -> Value {
    let mut out = record.clone();
    if let Some(m) = out.as_object_mut() {
        m.remove("coordinate_history");
        m.remove("reading_log");
    }
    normalize(&out)
}

fn history_objects(map: &BTreeMap<String, String>, owners: &BTreeMap<String, String>) -> Vec<LocalObject> {
    let mut histories: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    let mut owners = owners.clone();
    for (key, raw) in map {
        let Some(book) = key.strip_prefix(HISTORY_PREFIX) else { continue };
        let Ok(value) = serde_json::from_str::<Value>(raw) else { continue };
        if let Some(records) = value.get("records").and_then(Value::as_object) {
            for (key, record) in records {
                let owner = owners.entry(key.clone()).or_insert_with(|| book.to_string()).clone();
                let records = histories.entry(owner).or_default();
                let merged = records.get(key).and_then(|old| merge_record(old, record)).unwrap_or_else(|| record.clone());
                records.insert(key.clone(), merged);
            }
        }
    }
    for (key, raw) in map {
        let Some(sub) = key.strip_prefix(PROGRESS_PREFIX) else { continue };
        let Ok(record) = serde_json::from_str::<Value>(raw) else { continue };
        if !valid_record(&record) { continue }
        let owner = owners.get(sub).cloned().or_else(|| sub.split(':').nth(1).map(str::to_owned));
        let Some(book) = owner else { continue };
        let known = histories.get(&book).and_then(|r| r.get(sub));
        if known.is_none() && record.get("coordinate_history").is_none() && record.get("reading_log").is_none() { continue }
        let merged = known.and_then(|old| merge_record(old, &record))
            .or_else(|| merge_record(&record, &record)).unwrap_or(record);
        histories.entry(book).or_default().insert(sub.to_string(), merged);
    }
    histories.into_iter().map(|(book, records)| LocalObject {
        collection: COLLECTION_READING_HISTORY,
        id: book.clone(),
        value: normalize(&json!({"book": book, "records": records})),
    }).collect()
}

fn library_progress_objects(root: &Path, map: &BTreeMap<String, String>) -> Result<Vec<LocalObject>, String> {
    let mut owners = BTreeMap::new();
    for (id, dir) in book_dirs(root)? {
        let Some(book) = library::sync_read_book(&dir) else { continue };
        owners.insert(format!("reading:{id}"), id.clone());
        owners.insert(format!("audio:{id}"), id.clone());
        for edition in &book.editions {
            owners.insert(edition.audio_key.clone(), id.clone());
        }
        // Einschließlich aller Reiter einer Fassungsseite.
        let pages = crate::library_layout::buch_seiten(root.parent().unwrap_or(root), &id);
        for key in map.keys().filter_map(|k| k.strip_prefix(PROGRESS_PREFIX)) {
            let unit = key.split(':').nth(1).unwrap_or_default();
            if pages.iter().any(|p| p == unit) || unit == id {
                owners.insert(key.to_string(), id.clone());
            }
        }
    }
    let mut out = progress_objects(map);
    out.extend(history_objects(map, &owners));
    Ok(out)
}

/// Hash des lokalen Stands eines Objekts (für das Ledger nach dem Anwenden),
/// `None`, wenn es lokal nicht existiert.
pub fn local_hash(
    app: &AppHandle,
    key: &[u8; KEY_LEN],
    collection: &str,
    id: &str,
    cache: &mut BTreeMap<String, FileStamp>,
) -> Result<Option<String>, String> {
    let root = library::sync_root(app)?;
    match collection {
        COLLECTION_BOOK => {
            let Ok(dir) = library::sync_book_dir(&root, id) else {
                return Ok(None);
            };
            if let Some(book) = library::sync_read_book(&dir) {
                prewarm(&dir, &book, cache, &mut u64::MAX);
            }
            let _guard = library::sync_lock();
            book_hash_locked(
                &AppHost {
                    app,
                    device_name: "",
                },
                key,
                &dir,
                cache,
            )
        }
        _ => {
            let map = {
                let _guard = library::sync_lock();
                progress_for_sync(&root)?
            };
            Ok(library_progress_objects(&root, &map)?
                .into_iter()
                .find(|o| o.collection == collection && o.id == id)
                .map(|o| collect::hash(&o.value)))
        }
    }
}

// ---------------------------------------------------------------------------
// Anwenden
// ---------------------------------------------------------------------------

/// Was das Anwenden eines Objekts bewirkt hat.
#[derive(Default, Debug)]
pub struct Applied {
    pub changed: bool,
    /// Blobs, die laut Absender in der Ablage liegen.
    pub remote_blobs: Vec<String>,
    /// Fortschritts-/Lesezeichen-Schlüssel, die ein Grabstein entfernt hat
    /// (die Oberfläche löscht genau diese aus ihrem Zwischenspeicher).
    pub removed_keys: Vec<String>,
}

/// Fehler beim Anwenden: ein unbrauchbares Objekt wird übersprungen, ein
/// Fehler der Ablage (Datei gesperrt, Platte voll) im nächsten Lauf erneut
/// versucht, ohne dass das Ledger die Revision als angewendet verbucht.
#[derive(Debug)]
pub enum ApplyError {
    Invalid(String),
    Retry(String),
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApplyError::Invalid(s) | ApplyError::Retry(s) => write!(f, "{s}"),
        }
    }
}

impl From<String> for ApplyError {
    fn from(s: String) -> Self {
        ApplyError::Retry(s)
    }
}

impl From<&str> for ApplyError {
    fn from(s: &str) -> Self {
        ApplyError::Retry(s.to_string())
    }
}

fn invalid(s: impl Into<String>) -> ApplyError {
    ApplyError::Invalid(s.into())
}

fn trash_target(root: &Path, name: &str) -> Result<PathBuf, String> {
    let trash = root.join(TRASH);
    std::fs::create_dir_all(&trash).map_err(|e| format!("Papierkorb: {e}"))?;
    let target = trash.join(name);
    // Im Zweifel einen neuen Namen nehmen: nie eine gesicherte Datei überschreiben.
    Ok(if !matches!(target.try_exists(), Ok(false)) {
        trash.join(format!("{name}-{}", now_ms() as i64))
    } else {
        target
    })
}

fn move_to_trash(root: &Path, dir: &Path, id: &str) -> Result<(), String> {
    let target = trash_target(root, id)?;
    std::fs::rename(dir, &target).map_err(|e| format!("Buch verschieben: {e}"))
}

/// Hash des Buchs wie beim Sammeln; der Aufrufer hält die Sperre und hat
/// die Prüfsummen vorher berechnet.
fn book_hash_locked(
    host: &dyn Host,
    key: &[u8; KEY_LEN],
    dir: &Path,
    cache: &mut BTreeMap<String, FileStamp>,
) -> Result<Option<String>, String> {
    let Some(book) = library::sync_read_book(dir) else {
        return Ok(None);
    };
    let mut side = read_sidecar_for(dir, Some(&book))?;
    let mut budget = u64::MAX;
    let built = build_book(host, key, dir, &book, &side, cache, &mut budget)?;
    let updated = stamp_updated(dir, &mut side, &built.core_files)?;
    Ok(Some(collect::hash(&with_updated(
        &built.core_files,
        updated,
    ))))
}

/// Ein `book`-Objekt anwenden. Neueres `updated` gewinnt; ist der lokale
/// Stand ungesichert und neuer, bleibt er (und wird gepusht).
pub fn apply_book(
    app: &AppHandle,
    key: &[u8; KEY_LEN],
    id: &str,
    value: Option<&Value>,
    synced_hash: Option<&str>,
    cache: &mut BTreeMap<String, FileStamp>,
) -> Result<Applied, ApplyError> {
    let host = AppHost {
        app,
        device_name: "",
    };
    apply_book_on(&host, key, id, value, synced_hash, cache)
}

fn apply_book_on(
    host: &dyn Host,
    key: &[u8; KEY_LEN],
    id: &str,
    value: Option<&Value>,
    synced_hash: Option<&str>,
    cache: &mut BTreeMap<String, FileStamp>,
) -> Result<Applied, ApplyError> {
    let root = host.root()?;
    let dir = library::sync_book_dir(&root, id).map_err(invalid)?;

    // Prüfen, bevor etwas geschrieben wird.
    let parsed = match value {
        None => None,
        Some(value) => {
            let remote_updated = value.get("updated").and_then(Value::as_f64).unwrap_or(0.0);
            let remote_files: BookFiles = value
                .get("files")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| invalid(format!("Dateiverweise unlesbar: {e}")))?
                .unwrap_or_default();
            if remote_files.refs().any(|r| !r.valid()) {
                return Err(invalid("Dateiverweis ungültig"));
            }
            let mut core = value.clone();
            if let Value::Object(m) = &mut core {
                m.remove("files");
                m.remove("updated");
                m.insert("id".into(), json!(id));
            }
            let mut incoming: LibraryBook =
                serde_json::from_value(core).map_err(|e| invalid(format!("Buch unlesbar: {e}")))?;
            if incoming.title.trim().is_empty() {
                return Err(invalid("Buch ohne Titel"));
            }
            if library::editions::all_tracks(&incoming)
                .iter()
                .any(|t| !library::sync_plain_name(&t.file))
            {
                return Err(invalid("Ungültiger Dateiname im Hörbuch"));
            }
            if incoming
                .editions
                .iter()
                .any(|e| !library::editions::valid_edition_id(&e.id))
                || remote_files
                    .editions
                    .keys()
                    .any(|k| !library::editions::valid_edition_id(k))
            {
                return Err(invalid("Ungültige Kennung einer Sprachfassung"));
            }
            for e in incoming.editions.iter_mut() {
                e.audio_paths = Vec::new();
            }
            incoming.cover_path = None;
            incoming.audio_path = None;
            incoming.audio_paths = Vec::new();
            Some((remote_updated, remote_files, incoming))
        }
    };

    if let Some(book) = library::sync_read_book(&dir) {
        prewarm(&dir, &book, cache, &mut u64::MAX);
    }
    let _guard = library::sync_lock();
    // Unter der Sperre und vor dem Hash streng lesen (lva#1252): Ein unlesbares Buch
    // gälte sonst als sauber, und ein Grabstein schöbe es in den Papierkorb.
    if dir.is_dir() {
        library::sync_read_book_strict(&dir)?;
    }
    let local_hash_now = if dir.is_dir() {
        book_hash_locked(host, key, &dir, cache)?
    } else {
        None
    };
    let local_clean = match (&local_hash_now, synced_hash) {
        (None, _) => true,
        (Some(h), Some(s)) => h == s,
        (Some(_), None) => false,
    };

    let Some((remote_updated, remote_files, mut incoming)) = parsed else {
        // Grabstein: nur ein gesicherter lokaler Stand geht in den Papierkorb.
        if dir.is_dir() && local_clean {
            move_to_trash(&root, &dir, id)?;
            return Ok(Applied {
                changed: true,
                ..Default::default()
            });
        }
        return Ok(Applied::default());
    };

    // Löschkaskade (lva#365 P2b-2): Liegt das Buch hier im Papierkorb und kommt vom
    // Server wieder (anderes Gerät hat es wiederhergestellt), kehrt der Papierkorb-Ordner
    // samt Fassungen zurück, statt daneben einen leeren Ordner anzulegen; die Seiten
    // des Buchs sind damit wieder auffindbar. Danach wird wie gewohnt angeglichen.
    if !dir.exists() {
        let korb = root.join(TRASH).join(id);
        if crate::library_layout::loeschung_offen(&korb)? {
            // Endgültige Löschung war unterbrochen: erst abschließen, nichts
            // Halbgelöschtes zurückholen. Danach entsteht das Buch neu vom Server.
            let _pages = crate::commands::pages::lock();
            if let Some(data) = root.parent() {
                let r = crate::library_layout::buch_endgueltig_loeschen(data, &korb);
                crate::commands::library_layout::fundortkarte_neu(data);
                r.map_err(|e| format!("Unterbrochenes Löschen nicht abschließbar: {e}"))?;
            }
        } else if korb.join("buch.json").is_file() {
            // Umbenennen und Fundortkarte gemeinsam unter Bibliotheks- (oben genommen)
            // und Seitensperre: kein Leser sieht die Fassungen
            // zurück, aber die Karte noch alt. Die Karte wird auch nach einem Fehler neu.
            let _pages = crate::commands::pages::lock();
            let zurueck = std::fs::rename(&korb, &dir);
            if zurueck.is_ok() {
                let _ = std::fs::remove_file(dir.join(".entfernt"));
            }
            if let Some(data) = root.parent() {
                crate::commands::library_layout::fundortkarte_neu(data);
            }
            zurueck.map_err(|e| format!("Buch aus dem Papierkorb zurückholen: {e}"))?;
        }
    }

    // Unlesbare Buchdaten nie wie fehlende behandeln (lva#1252): nichts schreiben.
    let existing = library::sync_read_book_strict(&dir)?;
    let mut side = read_sidecar_for(&dir, existing.as_ref())?;
    // Die flachen Dateiverweise (`files.text/audio/cover`) gehören zur
    // Hauptfassung des Senders, nicht zwingend zur Hauptfassung nach dem Merge.
    let sender_primary = library::editions::sender_primary(existing.as_ref(), &incoming);
    let local_primary = existing
        .as_ref()
        .and_then(|b| library::editions::primary_id(b).map(str::to_string));
    if let (Some(local), false, true) = (&existing, local_clean, side.updated > remote_updated) {
        // Lokaler Stand ist neuer und ungesichert: Metadaten bleiben lokal,
        // der Fassungsteil wird trotzdem zusammengeführt (§5.1) und mit dem
        // nächsten Push verteilt. Empfangene Kurzbücher gelten trotzdem.
        side.pending.kurzbuecher = merge_kurzbuecher(
            &side.pending.kurzbuecher,
            &received_kurzbuecher(&remote_files),
        );
        if incoming.editions.is_empty() {
            write_sidecar(&dir, &side)?;
            return Ok(Applied::default());
        }
        let mut merged = local.clone();
        let mut theirs = incoming.clone();
        let lift = library::editions::merge_incoming(Some(local), &mut theirs);
        library::editions::apply_state(&mut merged, library::editions::state_of(&theirs));
        carry_jobs(Some(local), &mut merged);
        if &merged == local && lift.is_none() {
            write_sidecar(&dir, &side)?;
            return Ok(Applied::default());
        }
        let moved = follow_primary_cover(&dir, local_primary.as_deref(), &merged)?;
        write_with_covers(&dir, &merged, moved)?;
        lift_progress_locked(&root, lift)?;
        // Dateien neuer Fassungen trotzdem holen; `updated` bleibt lokal.
        let kurzbuecher = std::mem::take(&mut side.pending.kurzbuecher);
        side.pending = pending_files(
            &|id| host.text(id).is_some(),
            key,
            &dir,
            cache,
            &merged,
            &remote_files,
            sender_primary.as_deref(),
        );
        side.pending.kurzbuecher = kurzbuecher;
        write_sidecar(&dir, &side)?;
        return Ok(Applied {
            changed: true,
            remote_blobs: remote_files.refs().map(|r| r.blob.clone()).collect(),
            ..Default::default()
        });
    }
    let lift = library::editions::merge_incoming(existing.as_ref(), &mut incoming);
    // Gerätelokale Aufträge erst nach dem Merge zurück (Fassung und
    // Arbeitskopie gleich), sonst sähe der Merge eine Änderung.
    carry_jobs(existing.as_ref(), &mut incoming);
    let moved = follow_primary_cover(&dir, local_primary.as_deref(), &incoming)?;
    write_with_covers(&dir, &incoming, moved)?;
    lift_progress_locked(&root, lift)?;
    let mut pending = pending_files(
        &|id| host.text(id).is_some(),
        key,
        &dir,
        cache,
        &incoming,
        &remote_files,
        sender_primary.as_deref(),
    );
    // Nur gültige Verweise weitergeben; sie stehen in Pfaden der anderen Geräte.
    pending.kurzbuecher = merge_kurzbuecher(
        &side.pending.kurzbuecher,
        &received_kurzbuecher(&remote_files),
    );
    side.pending = pending;
    side.updated = remote_updated;
    let book = library::sync_read_book(&dir).ok_or("Buch nach dem Schreiben unlesbar")?;
    let mut budget = u64::MAX;
    let built = build_book(host, key, &dir, &book, &side, cache, &mut budget)?;
    side.hash = collect::hash(&built.core_files);
    write_sidecar(&dir, &side)?;
    Ok(Applied {
        changed: true,
        remote_blobs: remote_files.refs().map(|r| r.blob.clone()).collect(),
        ..Default::default()
    })
}

/// Gerätelokale Transkriptionsaufträge aus `old` übernehmen, in jeder Fassung
/// und in der Arbeitskopie gleich (sie reisen nicht mit dem Sync).
fn carry_jobs(old: Option<&LibraryBook>, book: &mut LibraryBook) {
    let Some(old) = old else {
        return;
    };
    fn carry(from: Option<&library::AudioVersion>, to: Option<&mut library::AudioVersion>) {
        let (Some(o), Some(n)) = (from, to) else {
            return;
        };
        if o.file == n.file {
            n.transcript_job = o.transcript_job.clone();
        }
        for t in n.tracks.iter_mut() {
            if let Some(x) = o.tracks.iter().find(|x| x.file == t.file) {
                t.transcript_job = x.transcript_job.clone();
                t.transcript_jobs = x.transcript_jobs.clone();
            }
        }
    }
    for e in book.editions.iter_mut() {
        let prev = old.editions.iter().find(|o| o.id == e.id);
        carry(prev.and_then(|p| p.audio.as_ref()), e.audio.as_mut());
    }
    if old.editions.is_empty() {
        // Schema 1 lokal: die Arbeitskopie ist die einzige Fassung.
        let pid = library::editions::primary_id(book).map(str::to_string);
        if let Some(e) = book
            .editions
            .iter_mut()
            .find(|e| Some(&e.id) == pid.as_ref())
        {
            carry(old.audio.as_ref(), e.audio.as_mut());
        }
    }
    let pid = library::editions::primary_id(book).map(str::to_string);
    if let Some(e) = book.editions.iter().find(|e| Some(&e.id) == pid.as_ref()) {
        book.audio = e.audio.clone();
    } else {
        carry(old.audio.as_ref(), book.audio.as_mut());
    }
}

/// Wechselt die Hauptfassung durch den Empfang, wandert das Cover mit
/// (`cover.*` ↔ `covers/<fassung>.*`), wie beim Wechsel am Gerät.
fn follow_primary_cover(
    dir: &Path,
    before: Option<&str>,
    after: &LibraryBook,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut moved = Vec::new();
    if let (Some(old), Some(new)) = (before, library::editions::primary_id(after)) {
        library::editions::swap_covers(dir, old, new, &mut moved)?;
    }
    Ok(moved)
}

/// Buch schreiben; scheitert es, geht der Cover-Tausch zurück (Dateien und
/// Register der Hauptfassung bleiben sich einig).
fn write_with_covers(
    dir: &Path,
    book: &LibraryBook,
    moved: Vec<(PathBuf, PathBuf)>,
) -> Result<(), String> {
    library::sync_write_book(dir, book).inspect_err(|_| library::editions::undo_moves(&moved))
}

/// Was fehlt hier noch? Nur das kommt nach `pending`.
fn pending_files(
    page_exists: &dyn Fn(&str) -> bool,
    key: &[u8; KEY_LEN],
    dir: &Path,
    cache: &mut BTreeMap<String, FileStamp>,
    book: &LibraryBook,
    remote_files: &BookFiles,
    sender_primary: Option<&str>,
) -> BookFiles {
    fn stale(
        key: &[u8; KEY_LEN],
        dir: &Path,
        cache: &mut BTreeMap<String, FileStamp>,
        r: &BlobRef,
    ) -> bool {
        let Some(name) = r.file.as_deref().filter(|n| library::sync_plain_name(n)) else {
            return false;
        };
        let path = dir.join("audio").join(name);
        let mut b = u64::MAX;
        let local = path
            .is_file()
            .then(|| blobs::stamp(cache, &path, &mut b).ok().flatten())
            .flatten()
            .and_then(|s| blobs::blob_id_of(key, &s));
        local.as_deref() != Some(r.blob.as_str())
    }
    let has_page = |t: Option<&library::TextVersion>| t.is_some_and(|t| page_exists(&t.page_id));
    let mut pending = BookFiles::default();
    let primary_now = library::editions::primary_id(book);
    let same_primary =
        book.editions.is_empty() || sender_primary.is_none() || primary_now == sender_primary;
    if same_primary && !has_page(book.text.as_ref()) {
        pending.text = remote_files.text.clone();
    }
    if !same_primary {
        // Text der Sender-Hauptfassung gehört zu dieser Fassung, nicht in die
        // hiesige Arbeitskopie.
        if let Some(sp) = sender_primary {
            if let Some(e) = book.editions.iter().find(|e| e.id == sp) {
                if !has_page(e.text.as_ref()) && remote_files.text.is_some() {
                    pending.editions.entry(sp.to_string()).or_default().text =
                        remote_files.text.clone();
                }
            }
        }
    }
    let wants = cover_wants(key, dir, cache, book, remote_files, sender_primary);
    for r in &remote_files.audio {
        if stale(key, dir, cache, r) {
            pending.audio.push(r.clone());
        }
    }
    for (eid, ef) in &remote_files.editions {
        let Some(e) = book.editions.iter().find(|e| &e.id == eid) else {
            continue;
        };
        let mut pe = pending.editions.remove(eid).unwrap_or_default();
        if pe.text.is_none() && !has_page(e.text.as_ref()) {
            pe.text = ef.text.clone();
        }
        for r in &ef.audio {
            if stale(key, dir, cache, r) {
                pe.audio.push(r.clone());
            }
        }
        if pe.text.is_some() || pe.cover.is_some() || !pe.audio.is_empty() {
            pending.editions.insert(eid.clone(), pe);
        }
    }
    add_cover_wants(&mut pending, book, wants);
    // Mit Fassungen steht auch der Text der Hauptfassung unter ihrer
    // Kennung: welche Seite er füllt, entscheidet erst der Abschluss.
    if let (Some(t), Some(pid)) = (
        pending.text.take_if(|_| !book.editions.is_empty()),
        library::editions::primary_id(book),
    ) {
        let ef = pending.editions.entry(pid.to_string()).or_default();
        if ef.text.is_none() {
            ef.text = Some(t);
        }
    }
    pending
}

/// Altbestand (lva#344): flache `pending.text/cover` stammen aus der Zeit vor
/// den Fassungen bzw. von einem Schema-1-Stand. Sie gehören zur Arbeitskopie
/// von damals, und die wird deterministisch zur Fassung `ed_<buch>`. Hat das
/// Buch Fassungen, kommen sie dorthin (oder entfallen, wenn es sie nicht mehr
/// gibt) – nie in die gerade gültige Hauptfassung. Liefert, ob sich etwas
/// geändert hat.
fn upgrade_pending(pending: &mut BookFiles, book: &LibraryBook) -> bool {
    if book.editions.is_empty() || (pending.text.is_none() && pending.cover.is_none()) {
        return false;
    }
    let mid = library::editions::migrated_id(&book.id);
    let (text, cover) = (pending.text.take(), pending.cover.take());
    if book.editions.iter().any(|e| e.id == mid) {
        let ef = pending.editions.entry(mid).or_default();
        if ef.text.is_none() {
            ef.text = text;
        }
        if ef.cover.is_none() {
            ef.cover = cover;
        }
    }
    true
}

/// `sync.json` lesen, Altbestand nach [`upgrade_pending`] zugeordnet.
fn read_sidecar_for(dir: &Path, book: Option<&LibraryBook>) -> Result<Sidecar, String> {
    let mut side = read_sidecar(dir)?;
    if let Some(b) = book {
        upgrade_pending(&mut side.pending, b);
    }
    Ok(side)
}

/// Ausstehende Cover eintragen. Mit Fassungen immer mit Kennung: welche Datei
/// (`cover.*` oder `covers/<ed>.*`) es wird, entscheidet erst der Abschluss
/// des Downloads nach der dann gültigen Hauptfassung.
fn add_cover_wants(
    pending: &mut BookFiles,
    book: &LibraryBook,
    (primary, others): (Option<BlobRef>, BTreeMap<String, BlobRef>),
) {
    match library::editions::primary_id(book) {
        Some(pid) if !book.editions.is_empty() => {
            if let Some(r) = primary {
                pending.editions.entry(pid.to_string()).or_default().cover = Some(r);
            }
        }
        _ => pending.cover = primary,
    }
    for (eid, r) in others {
        pending.editions.entry(eid).or_default().cover = Some(r);
    }
}

/// Welche Cover fehlen hier? Das flache `files.cover` gehört zur Hauptfassung
/// des Senders, `files.editions[ed].cover` zur Fassung `ed`. Abgelegt wird je
/// nach hiesiger Hauptfassung: sie nach `cover.*`, alle anderen nach
/// `covers/<ed>.*`. Liefert (Cover der Hauptfassung, Cover weiterer Fassungen).
fn cover_wants(
    key: &[u8; KEY_LEN],
    dir: &Path,
    cache: &mut BTreeMap<String, FileStamp>,
    book: &LibraryBook,
    remote_files: &BookFiles,
    sender_primary: Option<&str>,
) -> (Option<BlobRef>, BTreeMap<String, BlobRef>) {
    let primary_now = library::editions::primary_id(book);
    let mut received: Vec<(Option<&str>, &BlobRef)> = Vec::new();
    if let Some(r) = &remote_files.cover {
        received.push((sender_primary, r));
    }
    for (eid, ef) in &remote_files.editions {
        if let Some(r) = &ef.cover {
            received.push((Some(eid.as_str()), r));
        }
    }
    let mut same = |path: Option<PathBuf>, r: &BlobRef| -> bool {
        let mut b = u64::MAX;
        path.and_then(|p| blobs::stamp(cache, &p, &mut b).ok().flatten())
            .and_then(|st| blobs::blob_id_of(key, &st))
            .as_deref()
            == Some(r.blob.as_str())
    };
    let mut primary = None;
    let mut others = BTreeMap::new();
    for (eid, r) in received {
        let is_primary = book.editions.is_empty() || eid.is_none() || eid == primary_now;
        if is_primary {
            if !same(library::sync_cover_file(dir), r) {
                primary = Some(r.clone());
            }
        } else if let Some(eid) = eid.filter(|e| book.editions.iter().any(|x| x.id == *e)) {
            if !same(library::editions::edition_cover(dir, eid), r) {
                others.insert(eid.to_string(), r.clone());
            }
        }
    }
    (primary, others)
}

/// Geladenes Cover der Fassung `eid` ablegen: als `cover.*`, wenn sie jetzt
/// Hauptfassung ist, sonst als `covers/<eid>.*`. Erst ablegen, dann die
/// anderen Endungen entfernen. Gibt es die Fassung nicht mehr, entfällt es.
fn place_edition_cover(
    dir: &Path,
    book: &LibraryBook,
    eid: &str,
    tmp: &Path,
    ext: &str,
) -> Result<Option<PathBuf>, String> {
    let (folder, stem) = if library::editions::primary_id(book) == Some(eid) {
        (dir.to_path_buf(), "cover".to_string())
    } else if book.editions.iter().any(|e| e.id == eid) {
        let covers = dir.join("covers");
        std::fs::create_dir_all(&covers).map_err(|e| e.to_string())?;
        (covers, eid.to_string())
    } else {
        let _ = std::fs::remove_file(tmp);
        return Ok(None);
    };
    let target = folder.join(format!("{stem}.{ext}"));
    std::fs::rename(tmp, &target).map_err(|e| format!("Cover ablegen: {e}"))?;
    for other in ["jpg", "png", "webp"] {
        if other != ext {
            let _ = std::fs::remove_file(folder.join(format!("{stem}.{other}")));
        }
    }
    Ok(Some(target))
}

/// Gewonnene Auswahl (§5.2): Fortschritt der Zielfassung auf die Stelle heben.
fn lift_progress_locked(
    root: &Path,
    lift: Option<(library::ReadingPosition, f64)>,
) -> Result<(), String> {
    let Some((pos, at)) = lift else {
        return Ok(());
    };
    let mut map = library::sync_progress_load(root)?;
    let before = map.clone();
    library::editions::lift_progress(&mut map, &pos, at);
    if map != before {
        library::sync_progress_store(root, &map)?;
    }
    Ok(())
}

/// Zwei Lesezeichen-Listen vereinigen (nach `id`, lokale zuerst). `None`,
/// wenn eine Seite keine Liste ist.
pub fn merge_bookmarks(local: &str, remote: &str) -> Option<String> {
    let mut mine: Vec<Value> = serde_json::from_str(local).ok()?;
    let theirs: Vec<Value> = serde_json::from_str(remote).ok()?;
    let ids: BTreeSet<String> = mine
        .iter()
        .filter_map(|b| b.get("id")?.as_str().map(str::to_owned))
        .collect();
    for b in theirs {
        let new = b
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| !ids.contains(id));
        if new {
            mine.push(b);
        }
    }
    serde_json::to_string(&mine).ok()
}

/// `updated` einer Stimmwahl (`tts.voice.*`); unlesbar zählt als 0.
fn voice_updated(raw: &str) -> f64 {
    serde_json::from_str::<Value>(raw)
        .ok()
        .and_then(|v| v.get("updated").and_then(Value::as_f64))
        .unwrap_or(0.0)
}

/// Gewinnt die eingehende Stimmwahl gegen die lokale? Nur wenn sie neuer ist.
fn voice_remote_wins(local: &str, remote: &str) -> bool {
    voice_updated(remote) > voice_updated(local)
}

/// Ein `progress`- oder `bookmark`-Objekt anwenden (`None` = Grabstein).
pub fn apply_progress(
    app: &AppHandle,
    collection: &str,
    id: &str,
    value: Option<&Value>,
    synced_hash: Option<&str>,
) -> Result<Applied, ApplyError> {
    let root = library::sync_root(app)?;
    let _guard = library::sync_lock();
    let mut map = progress_for_sync(&root)?;
    let current = library_progress_objects(&root, &map)?
        .into_iter()
        .find(|o| o.collection == collection && o.id == id);
    let local_clean = match (&current, synced_hash) {
        (None, _) => true,
        (Some(o), Some(s)) => collect::hash(&o.value) == s,
        (Some(_), None) => false,
    };

    // Historien werden nur mit explizitem Inhalt vereinigt, nie durch einen
    // fehlenden Positionsdatensatz oder einen Altclient-Grabstein gelöscht.
    if collection == COLLECTION_READING_HISTORY {
        let Some(value) = value else { return Ok(Applied::default()) };
        let changed = apply_history_map(&mut map, id, value)?;
        if changed { library::sync_progress_store(&root, &map)?; }
        return Ok(Applied { changed, ..Default::default() });
    }
    let Some(value) = value else {
        if let Some(o) = current.filter(|_| local_clean) {
            let key = o
                .value
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let k = match collection {
                COLLECTION_PROGRESS => format!("{PROGRESS_PREFIX}{key}"),
                _ => key.to_string(),
            };
            map.remove(&k);
            library::sync_progress_store(&root, &map)?;
            return Ok(Applied {
                changed: true,
                removed_keys: vec![k],
                ..Default::default()
            });
        }
        return Ok(Applied::default());
    };

    let sub = value
        .get("key")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("Fortschritt ohne Schlüssel"))?;
    let (map_key, stored) = match collection {
        COLLECTION_PROGRESS => {
            if progress_object_id(sub) != id {
                return Err(invalid("Fortschritt: Schlüssel passt nicht zur Kennung"));
            }
            let record = value
                .get("record")
                .filter(|r| valid_record(r))
                .ok_or_else(|| invalid("Fortschritt ohne gültigen Datensatz"))?;
            let map_key = format!("{PROGRESS_PREFIX}{sub}");
            let merged = match map
                .get(&map_key)
                .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            {
                Some(local) => merge_record(&local, record).unwrap_or_else(|| record.clone()),
                None => record.clone(),
            };
            (
                map_key,
                serde_json::to_string(&merged).map_err(|e| e.to_string())?,
            )
        }
        _ => {
            if !is_bookmark_key(sub) || bookmark_object_id(sub) != id {
                return Err(invalid("Lesezeichen: Schlüssel passt nicht zur Kennung"));
            }
            let raw = value
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("Lesezeichen ohne Wert"))?;
            let stored = match map.get(sub) {
                // Ungesichert lokal geändert: Lesezeichen beider Seiten
                // bleiben; eine Weiterlese-Stelle bleibt die lokale.
                // Stimmen: immer der neuere Stand, auch bei sauberem lokalem
                // Stand (eine spät eintreffende ältere Wahl gewinnt nie).
                Some(mine) if sub.starts_with(VOICE_PREFIX) => {
                    if voice_remote_wins(mine, raw) {
                        raw.to_string()
                    } else {
                        return Ok(Applied::default());
                    }
                }
                Some(mine) if !local_clean => match merge_bookmarks(mine, raw) {
                    Some(m) => m,
                    None => return Ok(Applied::default()),
                },
                _ => raw.to_string(),
            };
            (sub.to_string(), stored)
        }
    };
    if map_key.len() > library::SYNC_MAX_PROGRESS_KEY
        || stored.len() > library::SYNC_MAX_PROGRESS_VALUE
    {
        return Err(invalid("Fortschritt zu groß"));
    }
    if map.get(&map_key) == Some(&stored) {
        return Ok(Applied::default());
    }
    map.insert(map_key, stored);
    library::sync_progress_store(&root, &map)?;
    Ok(Applied {
        changed: true,
        ..Default::default()
    })
}

fn apply_history_map(map: &mut BTreeMap<String, String>, id: &str, value: &Value) -> Result<bool, ApplyError> {
    if value.get("book").and_then(Value::as_str) != Some(id) {
        return Err(invalid("Lesehistorie: Buch passt nicht zur Kennung"));
    }
    let records = value.get("records").and_then(Value::as_object)
        .ok_or_else(|| invalid("Lesehistorie ohne Datensätze"))?;
    let mut next = map.clone();
    for (key, record) in records {
        if !valid_record(record) { return Err(invalid("Lesehistorie ohne gültigen Datensatz")); }
        let k = format!("{PROGRESS_PREFIX}{key}");
        let old = next.get(&k).and_then(|raw| serde_json::from_str::<Value>(raw).ok());
        let merged = old.as_ref().and_then(|old| merge_record(old, record))
            .or_else(|| merge_record(record, record)).unwrap_or_else(|| record.clone());
        // Auch neue Koordinaten vor dem Speichern wie beim Transport
        // normalisieren, damit der eigene Rück-Pull nichts mehr ergänzt.
        let merged = merge_record(&merged, &merged).unwrap_or(merged);
        let raw = serde_json::to_string(&merged).map_err(|e| e.to_string())?;
        // Die lokale Union bleibt vollständig; Übergröße hält erst beim Push
        // nur dieses Objekt zurück, niemals den Vorab-Pull aller Historien.
        next.insert(k, raw);
    }
    // Der Spiegel hält die Zuordnung auch vor Ankunft des Buchs fest. Der
    // aktuelle lokale Stand wird beim Sammeln wieder verlustfrei vereinigt.
    let cache_key = format!("{HISTORY_PREFIX}{id}");
    let mut cached = next.get(&cache_key).and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| v.get("records").and_then(Value::as_object).cloned()).unwrap_or_default();
    for (key, record) in records {
        let merged = cached.get(key).and_then(|old| merge_record(old, record))
            .or_else(|| merge_record(record, record)).unwrap_or_else(|| record.clone());
        let merged = merge_record(&merged, &merged).unwrap_or(merged);
        cached.insert(key.clone(), merged);
    }
    let raw = serde_json::to_string(&json!({"book": id, "records": cached})).map_err(|e| e.to_string())?;
    next.insert(cache_key, raw);
    let changed = *map != next;
    *map = next;
    Ok(changed)
}

// ---------------------------------------------------------------------------
// Herunterladen
// ---------------------------------------------------------------------------

/// Eine noch fehlende Datei eines Buchs.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub book_id: String,
    pub dir: PathBuf,
    pub blob: BlobRef,
    pub what: WantedKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WantedKind {
    Text,
    Cover,
    Audio(String),
    /// Text einer weiteren Sprachfassung (Kennung).
    EditionText(String),
    /// Cover einer Sprachfassung (Kennung); abgelegt je nach Hauptfassung.
    EditionCover(String),
}

/// Alles, was andere Geräte gemeldet haben und hier fehlt. Kleines zuerst:
/// Text und Cover vor Hörbuchteilen.
pub fn wanted(app: &AppHandle) -> Result<Vec<Wanted>, String> {
    let _guard = library::sync_lock();
    let root = library::sync_root(app)?;
    wanted_in(&root)
}

fn wanted_in(root: &Path) -> Result<Vec<Wanted>, String> {
    let root = root.to_path_buf();
    let mut out = Vec::new();
    for (id, dir) in book_dirs(&root)? {
        let mut side = match read_sidecar(&dir) {
            Ok(side) => side,
            Err(e) => {
                // Dieses Buch wartet, die anderen laden weiter.
                log::warn!("Sync: Downloads für Buch {id} zurückgehalten: {e}");
                continue;
            }
        };
        if side.pending.is_empty() {
            continue;
        }
        if let Some(book) = library::sync_read_book(&dir) {
            if upgrade_pending(&mut side.pending, &book) {
                write_sidecar(&dir, &side)?;
            }
        }
        let mut push = |blob: &BlobRef, what: WantedKind| {
            out.push(Wanted {
                book_id: id.clone(),
                dir: dir.clone(),
                blob: blob.clone(),
                what,
            })
        };
        if let Some(t) = &side.pending.text {
            if t.size <= MAX_TEXT_BYTES {
                push(t, WantedKind::Text);
            }
        }
        if let Some(c) = &side.pending.cover {
            push(c, WantedKind::Cover);
        }
        for a in &side.pending.audio {
            if let Some(f) = a.file.as_deref().filter(|f| library::sync_plain_name(f)) {
                push(a, WantedKind::Audio(f.to_string()));
            }
        }
        for (eid, ef) in &side.pending.editions {
            if let Some(t) = ef.text.as_ref().filter(|t| t.size <= MAX_TEXT_BYTES) {
                push(t, WantedKind::EditionText(eid.clone()));
            }
            if let Some(c) = &ef.cover {
                push(c, WantedKind::EditionCover(eid.clone()));
            }
            for a in &ef.audio {
                if let Some(f) = a.file.as_deref().filter(|f| library::sync_plain_name(f)) {
                    push(a, WantedKind::Audio(f.to_string()));
                }
            }
        }
    }
    out.sort_by_key(|w| (matches!(w.what, WantedKind::Audio(_)), w.blob.size));
    Ok(out)
}

fn cover_ext(kind: Option<&str>) -> &'static str {
    match kind.map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "png",
        Some("webp") => "webp",
        _ => "jpg",
    }
}

/// Temporäres Ziel des Downloads; erst [`finish_download`] legt die Datei ab.
pub fn download_target(w: &Wanted) -> PathBuf {
    match &w.what {
        WantedKind::Text => w.dir.join("sync-text.download"),
        WantedKind::EditionText(e) => w.dir.join(format!("sync-text-{e}.download")),
        WantedKind::EditionCover(e) => w.dir.join(format!("cover-{e}.download")),
        WantedKind::Cover => w.dir.join("cover.download"),
        WantedKind::Audio(f) => w.dir.join("audio").join(format!("{f}.download")),
    }
}

/// Die geladene Datei an ihren Platz bringen und den Verweis aus `pending`
/// nehmen. Ein Text wird zur Vorlesen-Seite des Buchs. Liefert den Pfad der
/// abgelegten Datei (für den Prüfsummen-Zwischenspeicher).
pub fn finish_download(
    app: &AppHandle,
    w: &Wanted,
    device_name: &str,
) -> Result<Option<PathBuf>, String> {
    finish_download_on(&mut AppHost { app, device_name }, w)
}

fn finish_download_on(host: &mut dyn Host, w: &Wanted) -> Result<Option<PathBuf>, String> {
    let tmp = download_target(w);
    let _guard = library::sync_lock();
    // Nur ein bestätigt fehlendes Buch verwirft den Download. Ein Lesefehler
    // (Rechte, gesperrter Datenträger, kaputte Datei) behält ihn für später.
    let book = match library::sync_read_book_strict(&w.dir) {
        Ok(Some(book)) => book,
        Ok(None) => {
            let _ = std::fs::remove_file(&tmp);
            return Err("Buch verschwunden".into());
        }
        Err(e) => return Err(format!("Buch gerade nicht lesbar: {e}")),
    };
    // Ein laufender Altbestand-Download (ohne Kennung) auf einem Buch mit
    // Fassungen gehört zu `ed_<buch>` (siehe upgrade_pending).
    if matches!(w.what, WantedKind::Text | WantedKind::Cover) && !book.editions.is_empty() {
        let mid = library::editions::migrated_id(&book.id);
        let (done, kind) = if w.what == WantedKind::Text {
            (
                finish_edition_text(w, &mid, &tmp, host),
                WantedKind::EditionText(mid),
            )
        } else {
            (
                finish_edition_cover(w, &mid, &tmp),
                WantedKind::EditionCover(mid),
            )
        };
        if done.is_ok() {
            clear_pending(&w.dir, &kind)?;
        }
        return done;
    }
    match &w.what {
        WantedKind::Text => {
            let bytes = std::fs::read(&tmp).map_err(|e| format!("Buchtext: {e}"))?;
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let mut book = book;
            let page_id = book
                .text
                .as_ref()
                .map(|t| t.page_id.clone())
                .filter(|p| host.valid(p))
                .unwrap_or_else(crate::commands::pages::fresh_id);
            if !host.exists(&page_id)? {
                host.create(
                    &page_id,
                    &json!({ "title": book.title, "state": { "text": text, "tab": "original" } }),
                )?;
            }
            if let Some(t) = book.text.as_mut() {
                if t.page_id != page_id {
                    t.page_id = page_id;
                    library::sync_write_book(&w.dir, &book)?;
                }
            }
            clear_pending(&w.dir, &w.what)?;
            // Erst nach der Übernahme: ein Fehler davor behält den Download.
            let _ = std::fs::remove_file(&tmp);
            // Neue Textseite direkt in den Buch-Ordner (lva#365 P2b-2).
            if let Some(root) = w.dir.parent() {
                library::seiten_einlagern(root, &book.id);
            }
            Ok(None)
        }
        WantedKind::EditionText(eid) => finish_edition_text(w, eid, &tmp, host),
        WantedKind::Cover => {
            // Erst das neue Cover ablegen, dann die alten entfernen: scheitert
            // das Umbenennen, bleibt das bisherige Cover.
            let name = format!("cover.{}", cover_ext(w.blob.kind.as_deref()));
            let target = w.dir.join(&name);
            std::fs::rename(&tmp, &target).map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                format!("Cover ablegen: {e}")
            })?;
            for old in ["cover.jpg", "cover.png", "cover.webp"] {
                if old != name {
                    let _ = std::fs::remove_file(w.dir.join(old));
                }
            }
            clear_pending(&w.dir, &w.what)?;
            Ok(Some(target))
        }
        WantedKind::EditionCover(eid) => finish_edition_cover(w, eid, &tmp),
        WantedKind::Audio(f) => {
            let target = w.dir.join("audio").join(f);
            // Eine abweichende Datei gleichen Namens geht in den Papierkorb. Ist
            // unklar, ob dort eine liegt, bleibt alles, wie es ist, und der
            // Download wird später erneut versucht.
            let present = target
                .try_exists()
                .map_err(|e| format!("Hörbuchteil prüfen: {e}"))?;
            let aside = if present {
                let root = host.root()?;
                Some(set_aside(&root, &format!("{}-{f}", w.book_id), &target)?)
            } else {
                None
            };
            if let Err(e) = place_new(&tmp, &target) {
                // Die gesicherte Aufnahme zurück, ebenfalls ohne Ersetzen; gelingt
                // das nicht, bleibt sie im Papierkorb und der Download liegen.
                if let Some(aside) = &aside {
                    let _ = place_new(aside, &target);
                }
                return Err(format!("Hörbuchteil ablegen: {e}"));
            }
            clear_pending(&w.dir, &w.what)?;
            Ok(Some(target))
        }
    }
}

/// Buch streng gelesen: fehlt es, „verschwunden“; ein Lesefehler ist ein Fehler.
fn strict_book(dir: &Path) -> Result<library::LibraryBook, String> {
    library::sync_read_book_strict(dir)?.ok_or_else(|| "Buch verschwunden".into())
}

/// `from` unter `to` ablegen, ohne dort etwas zu ersetzen: ein harter Link oder,
/// wo das Dateisystem keine kennt, eine neu angelegte Kopie scheitern beide an
/// einem vorhandenen Ziel (`AlreadyExists`). Danach verschwindet nur der alte
/// Name; scheitert ein Schritt, bleibt `from` liegen. Eine abgebrochene Kopie
/// bleibt unter `to` liegen (der Name kann inzwischen fremd sein, #1276); das
/// Zurücklegen der Sicherung scheitert dann, sie bleibt im Papierkorb.
fn place_new(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(from, to) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
            library::copy_exclusive(from, to)?
        }
        other => other?,
    }
    std::fs::remove_file(from)
}

/// Eine vorhandene Aufnahme in den Papierkorb sichern, ohne dort etwas zu
/// ersetzen: erst wenn die Sicherung angelegt ist, verschwindet das Original.
fn set_aside(root: &Path, name: &str, target: &Path) -> Result<PathBuf, String> {
    let trash = root.join(TRASH);
    std::fs::create_dir_all(&trash).map_err(|e| format!("Papierkorb: {e}"))?;
    for n in 0..1000 {
        let aside = if n == 0 {
            trash.join(name)
        } else {
            trash.join(format!("{name}-{}-{n}", now_ms() as i64))
        };
        match place_new(target, &aside) {
            Ok(()) => return Ok(aside),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Teil beiseitelegen: {e}")),
        }
    }
    Err("Teil beiseitelegen: kein freier Name im Papierkorb".into())
}

/// Umgebung des Abgleichs (Bibliotheksordner, Seitenablage); im Test
/// ersetzbar, damit `apply_book`/`finish_download` echt laufen.
trait Host {
    fn root(&self) -> Result<PathBuf, String>;
    fn text(&self, page_id: &str) -> Option<String>;
    fn kurzbuecher(&self, _page_id: &str) -> Vec<KurzbuchDoc> {
        Vec::new()
    }
    fn valid(&self, page_id: &str) -> bool;
    fn exists(&self, page_id: &str) -> Result<bool, String>;
    fn create(&mut self, page_id: &str, page: &Value) -> Result<(), String>;
}

struct AppHost<'a> {
    app: &'a AppHandle,
    device_name: &'a str,
}

impl Host for AppHost<'_> {
    fn root(&self) -> Result<PathBuf, String> {
        library::sync_root(self.app)
    }
    fn text(&self, page_id: &str) -> Option<String> {
        page_text(self.app, page_id)
    }
    fn kurzbuecher(&self, page_id: &str) -> Vec<KurzbuchDoc> {
        kurzbuecher(self.app, page_id)
    }
    fn valid(&self, page_id: &str) -> bool {
        // Nur die Form der Kennung: eine Seite, die hier noch nicht existiert,
        // entsteht gleich unter genau dieser Kennung (lva#365: `page_path`
        // meldet seither „Seite nicht gefunden“).
        crate::commands::pages::valid_id(page_id)
    }
    fn exists(&self, page_id: &str) -> Result<bool, String> {
        Ok(collect::read_page(self.app, page_id)?.is_some())
    }
    fn create(&mut self, page_id: &str, page: &Value) -> Result<(), String> {
        collect::apply_page(self.app, page_id, page, None, self.device_name).map(|_| ())
    }
}

/// Abschluss eines Fassungstexts (Sperre hält der Aufrufer). Der Text gehört
/// zur Fassung `eid`, gleich welche gerade Hauptfassung ist; ist sie es,
/// führt die Arbeitskopie dieselbe Seite.
fn finish_edition_text(
    w: &Wanted,
    eid: &str,
    tmp: &Path,
    pages: &mut dyn Host,
) -> Result<Option<PathBuf>, String> {
    let bytes = std::fs::read(tmp).map_err(|e| format!("Buchtext: {e}"))?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let mut book = strict_book(&w.dir)?;
    let is_primary = library::editions::primary_id(&book) == Some(eid);
    let Some(e) = book.editions.iter_mut().find(|e| e.id == eid) else {
        clear_pending(&w.dir, &w.what)?;
        let _ = std::fs::remove_file(tmp);
        return Ok(None);
    };
    let page_id = e
        .text
        .as_ref()
        .map(|t| t.page_id.clone())
        .filter(|p| pages.valid(p))
        .unwrap_or_else(crate::commands::pages::fresh_id);
    if !pages.exists(&page_id)? {
        pages.create(
            &page_id,
            &json!({ "title": e.title, "state": { "text": text, "tab": "original", "lang": e.lang } }),
        )?;
    }
    let mut changed = false;
    if let Some(t) = e.text.as_mut() {
        if t.page_id != page_id {
            t.page_id = page_id;
            changed = true;
        }
    }
    if changed {
        if is_primary {
            book.text = e.text.clone();
        }
        library::sync_write_book(&w.dir, &book)?;
    }
    clear_pending(&w.dir, &w.what)?;
    let _ = std::fs::remove_file(tmp);
    // Neue Fassungsseite direkt in den Buch-Ordner (lva#365 P2b-2).
    if let Some(root) = w.dir.parent() {
        library::seiten_einlagern(root, &book.id);
    }
    Ok(None)
}

/// Abschluss eines Fassungs-Covers (Sperre hält der Aufrufer): erst jetzt
/// entscheidet die gültige Hauptfassung über den Ablageort.
fn finish_edition_cover(w: &Wanted, eid: &str, tmp: &Path) -> Result<Option<PathBuf>, String> {
    let book = strict_book(&w.dir)?;
    let ext = cover_ext(w.blob.kind.as_deref());
    // Scheitert das Ablegen, bleibt der Download für einen späteren Versuch.
    let target = place_edition_cover(&w.dir, &book, eid, tmp, ext)?;
    clear_pending(&w.dir, &w.what)?;
    Ok(target)
}

fn clear_pending(dir: &Path, what: &WantedKind) -> Result<(), String> {
    let mut side = read_sidecar(dir)?;
    match what {
        WantedKind::Text => side.pending.text = None,
        WantedKind::Cover => side.pending.cover = None,
        WantedKind::Audio(f) => {
            side.pending
                .audio
                .retain(|r| r.file.as_deref() != Some(f.as_str()));
            for ef in side.pending.editions.values_mut() {
                ef.audio.retain(|r| r.file.as_deref() != Some(f.as_str()));
            }
        }
        WantedKind::EditionText(e) => {
            if let Some(ef) = side.pending.editions.get_mut(e) {
                ef.text = None;
            }
        }
        WantedKind::EditionCover(e) => {
            if let Some(ef) = side.pending.editions.get_mut(e) {
                ef.cover = None;
            }
        }
    }
    side.pending
        .editions
        .retain(|_, ef| ef.text.is_some() || ef.cover.is_some() || !ef.audio.is_empty());
    write_sidecar(dir, &side)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reading_log_is_bounded_after_union() {
        let entries: Vec<Value> = (0..1000).map(|i| json!({
            "device": "synthetic", "start_ms": i, "end_ms": i + 30000,
            "edition": "de", "medium": "text", "from": 0, "to": i, "unit": "chars"
        })).collect();
        let all = Value::Array(entries);
        let bounded = merge_reading_log(Some(&all), Some(&all));
        assert_eq!(bounded.as_array().unwrap().len(), 256);
        assert_eq!(bounded[0]["start_ms"], 744);
        assert_eq!(merge_reading_log(Some(&bounded), Some(&all)), bounded);
        let large = Value::Array(all.as_array().unwrap().iter().map(|e| {
            let mut e = e.clone(); e["future"] = json!("ä".repeat(1000)); e
        }).collect());
        let bounded = merge_reading_log(Some(&large), Some(&large));
        assert!(serde_json::to_vec(&bounded).unwrap().len() <= 120 * 1024);
    }

    #[test]
    fn neuestes_kurzbuch_je_sprache() {
        let docs = [
            (Some("de"), 1.0, "a"),
            (Some("de"), 2.0, "b"),
            (Some("en"), 5.0, "c"),
            (None, 2.0, "d"),
            (Some("../x"), 1.0, "e"),
        ];
        assert_eq!(
            newest_per_language(docs.into_iter()),
            vec![
                ("de".to_string(), "d".to_string()),
                ("en".to_string(), "c".to_string())
            ],
            "gleiche Zeit: die Kennung entscheidet; ungültige Sprache gilt als Deutsch"
        );
    }

    #[test]
    fn kurzbuecher_zusammenfuehren_nach_datum() {
        let k = |blob: &str, file: &str, created: f64| KurzbuchRef {
            blob: BlobRef {
                blob: blob.into(),
                file: Some(file.into()),
                ..Default::default()
            },
            created_ms: Some(created),
            ..Default::default()
        };
        let own = [k("alt", "kurzbuch-de.md", 1.0)];
        let received = [
            k("neu", "kurzbuch-de.md", 2.0),
            k("en", "kurzbuch-en.md", 1.0),
            k("x", "../x", 9.0),
        ];
        let merged = merge_kurzbuecher(&own, &received);
        assert_eq!(
            merged
                .iter()
                .map(|m| m.blob.blob.as_str())
                .collect::<Vec<_>>(),
            ["neu", "en"],
            "neuere Fassung gewinnt, andere Sprachen bleiben, ungültige fallen weg"
        );
        // Gleiches Datum: Beide Seiten wählen dieselbe Fassung.
        let a = [k("a", "kurzbuch-de.md", 1.0)];
        let b = [k("b", "kurzbuch-de.md", 1.0)];
        assert_eq!(merge_kurzbuecher(&a, &b), merge_kurzbuecher(&b, &a));
        // Unterscheidet sich nur ein Feld, wählen beide Reihenfolgen dieselbe Fassung.
        let base = k("c", "kurzbuch-de.md", 1.0);
        let variants: [fn(&mut KurzbuchRef); 7] = [
            |r| r.created_ms = None,
            |r| r.blob.blob = "d".into(),
            |r| r.blob.size = 9,
            |r| r.blob.chunks = 9,
            |r| r.blob.kind = Some("md".into()),
            |r| r.model = Some("m".into()),
            |r| r.source = Some("Kapitel 1".into()),
        ];
        for change in variants {
            let mut other = base.clone();
            change(&mut other);
            assert_ne!(base, other);
            let one = merge_kurzbuecher(std::slice::from_ref(&base), std::slice::from_ref(&other));
            let two = merge_kurzbuecher(std::slice::from_ref(&other), std::slice::from_ref(&base));
            assert_eq!(one, two);
        }
        // Ohne Datum verliert gegen jedes Datum, auch gegen 0.
        let mut none = k("z", "kurzbuch-de.md", 0.0);
        none.created_ms = None;
        let zero = k("a", "kurzbuch-de.md", 0.0);
        assert_eq!(
            merge_kurzbuecher(&[none], std::slice::from_ref(&zero)),
            vec![zero]
        );
    }

    #[test]
    fn sprachcode_nur_streng() {
        for good in ["de", "pt-br", "zh-hans"] {
            assert!(valid_language(good), "{good}");
        }
        for bad in ["", "d", "DE", "de/x", "../de", "de-", "de-x", "de-br-x"] {
            assert!(!valid_language(bad), "{bad}");
        }
        assert_eq!(kurzbuch_language(Some("kurzbuch-de.md")), Some("de"));
        assert_eq!(kurzbuch_language(Some("kurzbuch-../x.md")), None);
    }

    #[test]
    fn leere_kurzbuch_liste_fehlt_im_format() {
        let json = serde_json::to_value(BookFiles::default()).unwrap();
        assert!(json.get("kurzbuecher").is_none());
        let k: KurzbuchRef = serde_json::from_value(serde_json::json!({
            "blob": "a", "size": 3, "chunks": 1, "file": "kurzbuch-de.md", "model": "m"
        }))
        .unwrap();
        assert_eq!(k.blob.size, 3);
        assert_eq!(k.model.as_deref(), Some("m"));
    }

    use super::*;

    /// Ein Pfad, dessen Abfrage scheitert (Link auf sich selbst): so sieht ein
    /// Zugriffsfehler für `try_exists` aus, ohne Rechte entziehen zu müssen.
    #[cfg(unix)]
    fn unreadable(path: &Path) {
        std::os::unix::fs::symlink(path, path).unwrap();
        assert!(path.try_exists().is_err());
    }

    #[cfg(unix)]
    fn audio_wanted(tag: &str) -> (PathBuf, MemPages, Wanted) {
        let root = cover_tmp().join(tag);
        let dir = root.join("book_1");
        std::fs::create_dir_all(dir.join("audio")).unwrap();
        let host = MemPages(BTreeMap::new(), root.clone());
        let w = Wanted {
            book_id: "book_1".into(),
            dir,
            blob: BlobRef::default(),
            what: WantedKind::Audio("teil_001.mp3".into()),
        };
        std::fs::write(download_target(&w), b"neu").unwrap();
        (root, host, w)
    }

    #[cfg(unix)]
    fn write_minimal_book(dir: &Path) {
        let book = library::LibraryBook {
            id: "book_1".into(),
            title: "Synthetisch".into(),
            ..Default::default()
        };
        library::sync_write_book(dir, &book).unwrap();
    }

    /// Codex #1279: Ein unlesbarer Bucheintrag macht die Inventur unvollständig;
    /// dann wird kein Buch als gelöscht gemeldet, der Lauf bricht ab.
    #[cfg(unix)]
    #[test]
    fn inventur_bricht_bei_unlesbarem_bucheintrag_ab() {
        let root = cover_tmp();
        std::fs::create_dir_all(root.join("book_1")).unwrap();
        std::fs::write(root.join("notiz.txt"), b"kein Buch").unwrap();
        assert_eq!(book_dirs(&root).unwrap().len(), 1);
        unreadable(&root.join("book_2"));
        assert!(book_dirs(&root).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// lva#1282: Eine unlesbare oder kaputte `sync.json` ist kein leerer Stand.
    /// Nichts wird darüber geschrieben, die Downloads bleiben ausstehend.
    #[cfg(unix)]
    #[test]
    fn unlesbarer_abgleichstand_wird_nie_ueberschrieben() {
        let root = cover_tmp();
        let dir = root.join("book_1");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(
            read_sidecar(&dir).unwrap(),
            Sidecar::default(),
            "fehlt = leer"
        );
        std::fs::write(dir.join(SIDECAR), b"{kaputt").unwrap();
        assert!(read_sidecar(&dir).is_err());
        assert!(clear_pending(&dir, &WantedKind::Text).is_err());
        assert_eq!(std::fs::read(dir.join(SIDECAR)).unwrap(), b"{kaputt");
        std::fs::remove_file(dir.join(SIDECAR)).unwrap();
        unreadable(&dir.join(SIDECAR));
        assert!(read_sidecar(&dir).is_err());
        assert!(clear_pending(&dir, &WantedKind::Text).is_err());
        assert!(dir.join(SIDECAR).is_symlink(), "nichts darübergeschrieben");
        assert!(
            wanted_in(&root).unwrap().is_empty(),
            "Buch wartet, Lauf geht weiter"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Codex #1279: Auch der Textweg liest das Buch streng, bevor er den
    /// Download entfernt.
    #[cfg(unix)]
    #[test]
    fn textdownload_bleibt_bei_unlesbarem_buch() {
        let root = cover_tmp();
        let dir = root.join("book_1");
        std::fs::create_dir_all(&dir).unwrap();
        let mut host = MemPages(BTreeMap::new(), root.clone());
        for what in [WantedKind::Text, WantedKind::EditionText("ed_x".into())] {
            let w = Wanted {
                book_id: "book_1".into(),
                dir: dir.clone(),
                blob: BlobRef::default(),
                what,
            };
            std::fs::write(download_target(&w), b"Text").unwrap();
            let _ = std::fs::remove_file(dir.join("buch.json"));
            unreadable(&dir.join("buch.json"));
            assert!(finish_download_on(&mut host, &w).is_err());
            assert!(download_target(&w).is_file(), "{:?}", w.what);
        }
        assert!(host.0.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Sichern in den Papierkorb ersetzt dort nie eine frühere Sicherung.
    #[test]
    fn papierkorb_ersetzt_keine_fruehere_sicherung() {
        let root = cover_tmp();
        let old = root.join("alt.mp3");
        std::fs::write(&old, b"neu gesichert").unwrap();
        std::fs::create_dir_all(root.join(TRASH)).unwrap();
        std::fs::write(root.join(TRASH).join("book_1-teil.mp3"), b"frueher").unwrap();
        let aside = set_aside(&root, "book_1-teil.mp3", &old).unwrap();
        assert_ne!(aside, root.join(TRASH).join("book_1-teil.mp3"));
        assert_eq!(
            std::fs::read(root.join(TRASH).join("book_1-teil.mp3")).unwrap(),
            b"frueher"
        );
        assert_eq!(std::fs::read(&aside).unwrap(), b"neu gesichert");
        assert!(!old.exists(), "Original erst nach der Sicherung weg");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// lva#1277: Ein Zugriffsfehler auf buch.json heißt nicht „Buch weg“.
    #[cfg(unix)]
    #[test]
    fn download_bleibt_bei_unlesbarem_buch() {
        let (root, mut host, w) = audio_wanted("buch");
        unreadable(&w.dir.join("buch.json"));
        let err = finish_download_on(&mut host, &w).unwrap_err();
        assert!(!err.contains("verschwunden"), "{err}");
        assert!(download_target(&w).is_file(), "Download bleibt für später");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// lva#1277: Ist unklar, ob unter dem Namen schon eine Aufnahme liegt,
    /// wird nichts ersetzt.
    #[cfg(unix)]
    #[test]
    fn download_ersetzt_nichts_bei_unklarem_ziel() {
        let (root, mut host, w) = audio_wanted("ziel");
        write_minimal_book(&w.dir);
        let target = w.dir.join("audio").join("teil_001.mp3");
        unreadable(&target);
        assert!(finish_download_on(&mut host, &w).is_err());
        assert!(std::fs::symlink_metadata(&target)
            .unwrap()
            .file_type()
            .is_symlink());
        assert!(download_target(&w).is_file(), "Download bleibt für später");
        assert!(!root.join(TRASH).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Eine vorhandene Aufnahme geht in den Papierkorb, bevor die neue kommt.
    #[cfg(unix)]
    #[test]
    fn download_sichert_vorhandene_aufnahme() {
        let (root, mut host, w) = audio_wanted("sichern");
        write_minimal_book(&w.dir);
        let target = w.dir.join("audio").join("teil_001.mp3");
        std::fs::write(&target, b"alt").unwrap();
        finish_download_on(&mut host, &w).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"neu");
        let aside = root.join(TRASH).join("book_1-teil_001.mp3");
        assert_eq!(std::fs::read(aside).unwrap(), b"alt");
        assert!(!download_target(&w).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ablegen_ersetzt_nie_ein_vorhandenes_ziel() {
        let root = cover_tmp();
        let (tmp, target) = (root.join("a.download"), root.join("a.mp3"));
        std::fs::write(&tmp, b"neu").unwrap();
        std::fs::write(&target, b"alt").unwrap();
        assert!(place_new(&tmp, &target).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"alt");
        assert!(tmp.is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn cover_tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "lv-cover-{}-{}",
            std::process::id(),
            blobs::sha256_hex(format!("{:?}", std::time::Instant::now()).as_bytes())
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn two_editions(primary: &str) -> LibraryBook {
        let ed = |id: &str, lang: &str| library::Edition {
            id: id.into(),
            lang: lang.into(),
            title: id.into(),
            audio_key: format!("audio:b:{id}"),
            ..Default::default()
        };
        LibraryBook {
            id: "b".into(),
            title: "Buch".into(),
            schema: 2,
            editions: vec![ed("ed_de", "de"), ed("ed_en", "en")],
            primary: Some(library::Stamp {
                edition: primary.into(),
                updated: 1.0,
                device: String::new(),
            }),
            ..Default::default()
        }
    }

    fn cref(key: &[u8; KEY_LEN], bytes: &[u8], kind: &str) -> BlobRef {
        let mut r = BlobRef::new(key, &blobs::stamp_bytes(bytes)).unwrap();
        r.kind = Some(kind.into());
        r
    }

    /// Codex R5/1: Zwei Geräte mit verschiedener Hauptfassung. A (DE vorne)
    /// sendet DE flach und EN je Fassung; B (EN vorne) legt EN nach cover.*
    /// und DE nach covers/ed_de.* – kein Cover geht verloren.
    #[test]
    fn cover_je_fassung_zwischen_zwei_geraeten() {
        let key = [7u8; KEY_LEN];
        // Gerät A: was es sendet (wie build_book).
        let mut files = BookFiles {
            cover: Some(cref(&key, b"DE", "jpg")),
            ..Default::default()
        };
        files.editions.insert(
            "ed_en".into(),
            EditionFiles {
                cover: Some(cref(&key, b"EN", "png")),
                ..Default::default()
            },
        );
        // Gerät B: EN ist Hauptfassung, noch kein Cover.
        let dir = cover_tmp();
        let book = two_editions("ed_en");
        let mut cache = BTreeMap::new();
        let (primary, others) = cover_wants(&key, &dir, &mut cache, &book, &files, Some("ed_de"));
        assert_eq!(
            primary.as_ref().map(|r| r.blob.clone()),
            Some(cref(&key, b"EN", "png").blob)
        );
        assert_eq!(
            others.get("ed_de").map(|r| r.blob.clone()),
            Some(cref(&key, b"DE", "jpg").blob)
        );
        // Laden und ablegen (wie finish_download).
        std::fs::write(dir.join("t1"), b"EN").unwrap();
        place_edition_cover(&dir, &book, "ed_en", &dir.join("t1"), "png").unwrap();
        std::fs::write(dir.join("t2"), b"DE").unwrap();
        place_edition_cover(&dir, &book, "ed_de", &dir.join("t2"), "jpg").unwrap();
        assert_eq!(std::fs::read(dir.join("cover.png")).unwrap(), b"EN");
        assert_eq!(std::fs::read(dir.join("covers/ed_de.jpg")).unwrap(), b"DE");
        // Danach fehlt nichts mehr.
        let mut cache = BTreeMap::new();
        let (p2, o2) = cover_wants(&key, &dir, &mut cache, &book, &files, Some("ed_de"));
        assert!(p2.is_none() && o2.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Codex R6: über pending_files, wanted und den Abschluss des Downloads.
    /// Ein Eintrag nur mit Cover geht nicht verloren, und wechselt die
    /// Hauptfassung während des Downloads, landet jedes Cover bei seiner Fassung.
    #[test]
    fn cover_download_ueberlebt_wechsel_der_hauptfassung() {
        let key = [9u8; KEY_LEN];
        let root = cover_tmp();
        let dir = root.join("book_1");
        std::fs::create_dir_all(&dir).unwrap();
        let mut book = two_editions("ed_de");
        book.id = "book_1".into();
        library::sync_write_book(&dir, &book).unwrap();
        let mut files = BookFiles {
            cover: Some(cref(&key, b"DE", "jpg")),
            ..Default::default()
        };
        files.editions.insert(
            "ed_en".into(),
            EditionFiles {
                cover: Some(cref(&key, b"EN", "png")),
                ..Default::default()
            },
        );
        let mut cache = BTreeMap::new();
        let pending = pending_files(
            &|_| false,
            &key,
            &dir,
            &mut cache,
            &book,
            &files,
            Some("ed_de"),
        );
        assert!(pending.cover.is_none(), "mit Fassungen immer mit Kennung");
        assert!(pending.editions["ed_de"].cover.is_some());
        assert!(
            pending.editions["ed_en"].cover.is_some(),
            "reiner Cover-Eintrag bleibt"
        );
        write_sidecar(
            &dir,
            &Sidecar {
                pending,
                ..Default::default()
            },
        )
        .unwrap();
        let wanted = wanted_in(&root).unwrap();
        assert_eq!(wanted.len(), 2);
        // Während des Downloads wird EN Hauptfassung.
        book.primary = Some(library::Stamp {
            edition: "ed_en".into(),
            updated: 2.0,
            device: "pc".into(),
        });
        library::sync_write_book(&dir, &book).unwrap();
        for w in &wanted {
            let WantedKind::EditionCover(eid) = &w.what else {
                panic!("nur Cover erwartet");
            };
            let bytes: &[u8] = if eid == "ed_de" { b"DE" } else { b"EN" };
            std::fs::write(download_target(w), bytes).unwrap();
            finish_edition_cover(w, eid, &download_target(w)).unwrap();
        }
        let cover = library::sync_cover_file(&dir).unwrap();
        assert_eq!(std::fs::read(cover).unwrap(), b"EN");
        assert_eq!(std::fs::read(dir.join("covers/ed_de.jpg")).unwrap(), b"DE");
        assert!(read_sidecar(&dir).unwrap().pending.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Seiten im Speicher; `.1` ist der Bibliotheksordner.
    #[derive(Default)]
    struct MemPages(BTreeMap<String, Value>, PathBuf);
    impl Host for MemPages {
        fn root(&self) -> Result<PathBuf, String> {
            Ok(self.1.clone())
        }
        fn text(&self, page_id: &str) -> Option<String> {
            self.0.get(page_id)?["state"]["text"]
                .as_str()
                .map(str::to_owned)
        }
        fn valid(&self, page_id: &str) -> bool {
            !page_id.is_empty()
        }
        fn exists(&self, page_id: &str) -> Result<bool, String> {
            Ok(self.0.contains_key(page_id))
        }
        fn create(&mut self, page_id: &str, page: &Value) -> Result<(), String> {
            self.0.insert(page_id.into(), page.clone());
            Ok(())
        }
    }

    /// Codex R7: Text wie Cover – DE (flach, Sender-Hauptfassung) und EN
    /// stehen mit Kennung aus; wechselt die Hauptfassung während des
    /// Downloads, landet jeder Text auf der Seite seiner Fassung.
    #[test]
    fn text_download_ueberlebt_wechsel_der_hauptfassung() {
        let key = [5u8; KEY_LEN];
        let root = cover_tmp();
        let dir = root.join("book_1");
        std::fs::create_dir_all(&dir).unwrap();
        let mut book = two_editions("ed_de");
        book.id = "book_1".into();
        for e in book.editions.iter_mut() {
            e.text = Some(library::TextVersion {
                page_id: format!("p_{}", e.lang),
                origin: "document".into(),
                source_name: None,
            });
        }
        book.text = book.editions[0].text.clone();
        library::sync_write_book(&dir, &book).unwrap();
        let tref = |b: &[u8]| BlobRef::new(&key, &blobs::stamp_bytes(b)).unwrap();
        let mut files = BookFiles {
            text: Some(tref(b"Deutsch")),
            ..Default::default()
        };
        files.editions.insert(
            "ed_en".into(),
            EditionFiles {
                text: Some(tref(b"English")),
                ..Default::default()
            },
        );
        let mut cache = BTreeMap::new();
        let pending = pending_files(
            &|_| false,
            &key,
            &dir,
            &mut cache,
            &book,
            &files,
            Some("ed_de"),
        );
        assert!(pending.text.is_none(), "mit Fassungen immer mit Kennung");
        assert!(pending.editions["ed_de"].text.is_some());
        assert!(pending.editions["ed_en"].text.is_some());
        write_sidecar(
            &dir,
            &Sidecar {
                pending,
                ..Default::default()
            },
        )
        .unwrap();
        let wanted = wanted_in(&root).unwrap();
        assert_eq!(wanted.len(), 2);
        book.primary = Some(library::Stamp {
            edition: "ed_en".into(),
            updated: 2.0,
            device: "pc".into(),
        });
        book.text = book.editions[1].text.clone();
        library::sync_write_book(&dir, &book).unwrap();
        let mut pages = MemPages::default();
        for w in &wanted {
            let WantedKind::EditionText(eid) = &w.what else {
                panic!("nur Texte erwartet");
            };
            let bytes: &[u8] = if eid == "ed_de" {
                b"Deutsch"
            } else {
                b"English"
            };
            std::fs::write(download_target(w), bytes).unwrap();
            finish_edition_text(w, eid, &download_target(w), &mut pages).unwrap();
        }
        let text = |p: &str| pages.0[p]["state"]["text"].as_str().unwrap().to_string();
        assert_eq!(text("p_de"), "Deutsch");
        assert_eq!(text("p_en"), "English");
        assert!(read_sidecar(&dir).unwrap().pending.is_empty());
        let after = library::sync_read_book(&dir).unwrap();
        assert_eq!(after.text.unwrap().page_id, "p_en");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Codex R8/2: Upgrade, dann Wechsel, dann Abschluss. Flacher Altbestand
    /// (vor den Fassungen gespeichert) gehört zu ed_<buch>, nicht zur gerade
    /// gültigen Hauptfassung.
    #[test]
    fn altbestand_pending_nach_upgrade_und_wechsel() {
        let key = [3u8; KEY_LEN];
        let root = cover_tmp();
        let dir = root.join("book_1");
        std::fs::create_dir_all(&dir).unwrap();
        // Schema 1 auf der Platte, Altbestand im sync.json.
        std::fs::write(
            dir.join("buch.json"),
            r#"{"id":"book_1","title":"Der Weg","authors":[],"language":"de","cover_source":"generated",
               "text":{"page_id":"p_1","origin":"document"},"added_ms":1,"finished":false}"#,
        )
        .unwrap();
        let tref = |b: &[u8], kind: Option<&str>| {
            let mut r = BlobRef::new(&key, &blobs::stamp_bytes(b)).unwrap();
            r.kind = kind.map(str::to_string);
            r
        };
        let legacy = BookFiles {
            text: Some(tref(b"Deutsch", None)),
            cover: Some(tref(b"DE", Some("jpg"))),
            ..Default::default()
        };
        write_sidecar(
            &dir,
            &Sidecar {
                pending: legacy,
                ..Default::default()
            },
        )
        .unwrap();
        // Upgrade (Lesen migriert), dann EN dazu und Hauptfassung wechseln.
        let mut book = library::sync_read_book(&dir).unwrap();
        assert_eq!(library::editions::primary_id(&book), Some("ed_book_1"));
        book.editions.push(library::Edition {
            id: "ed_en".into(),
            lang: "en".into(),
            title: "The Way".into(),
            text: Some(library::TextVersion {
                page_id: "p_en".into(),
                origin: "document".into(),
                source_name: None,
            }),
            added_ms: 2.0,
            ..Default::default()
        });
        library::editions::set_primary(&mut book, "ed_en", "pc").unwrap();
        library::sync_write_book(&dir, &book).unwrap();
        std::fs::write(dir.join("cover.png"), b"EN").unwrap();
        // Abschluss.
        let wanted = wanted_in(&root).unwrap();
        let kinds: Vec<_> = wanted.iter().map(|w| w.what.clone()).collect();
        assert!(kinds.contains(&WantedKind::EditionText("ed_book_1".into())));
        assert!(kinds.contains(&WantedKind::EditionCover("ed_book_1".into())));
        assert!(!kinds.contains(&WantedKind::Text) && !kinds.contains(&WantedKind::Cover));
        let mut pages = MemPages::default();
        for w in &wanted {
            match &w.what {
                WantedKind::EditionText(eid) => {
                    std::fs::write(download_target(w), b"Deutsch").unwrap();
                    finish_edition_text(w, eid, &download_target(w), &mut pages).unwrap();
                }
                WantedKind::EditionCover(eid) => {
                    std::fs::write(download_target(w), b"DE").unwrap();
                    finish_edition_cover(w, eid, &download_target(w)).unwrap();
                }
                other => panic!("unerwartet: {other:?}"),
            }
        }
        assert_eq!(pages.0["p_1"]["state"]["text"], "Deutsch");
        assert!(!pages.0.contains_key("p_en"));
        assert_eq!(
            std::fs::read(dir.join("cover.png")).unwrap(),
            b"EN",
            "Hauptfassung unberührt"
        );
        assert_eq!(
            std::fs::read(dir.join("covers/ed_book_1.jpg")).unwrap(),
            b"DE"
        );
        assert!(read_sidecar(&dir).unwrap().pending.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// lva#1252: Beschädigte lokale Buchdaten gelten nicht als fehlend; ein
    /// empfangenes Buch ersetzt sie nicht, die Datei bleibt unverändert.
    #[test]
    fn unlesbare_buchdaten_werden_beim_abgleich_nicht_ersetzt() {
        let key = [7u8; KEY_LEN];
        let root = cover_tmp();
        let dir = root.join("book_1");
        std::fs::create_dir_all(&dir).unwrap();
        let kaputt = br#"{"id":"book_1","title":"Der We"#;
        std::fs::write(dir.join("buch.json"), kaputt).unwrap();
        let host = MemPages(BTreeMap::new(), root.clone());
        let fremd = json!({
            "id": "book_1", "title": "Fremder Stand", "authors": [], "language": "de",
            "cover_source": "generated", "added_ms": 1, "finished": false,
            "updated": f64::MAX / 2.0,
        });
        let mut cache = BTreeMap::new();
        let applied = apply_book_on(&host, &key, "book_1", Some(&fremd), None, &mut cache);
        assert!(
            matches!(&applied, Err(ApplyError::Retry(m)) if m == library::BUCH_UNLESBAR),
            "{applied:?}"
        );
        assert_eq!(std::fs::read(dir.join("buch.json")).unwrap(), kaputt);
        // Gegenprobe: fehlt buch.json, übernimmt der Abgleich den Stand wie bisher.
        std::fs::remove_file(dir.join("buch.json")).unwrap();
        apply_book_on(&host, &key, "book_1", Some(&fremd), None, &mut cache)
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            library::sync_read_book(&dir).map(|b| b.title),
            Some("Fremder Stand".to_string())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// lva#1252 (Codex Runde 1): Eine Löschmeldung schiebt ein Buch mit unlesbaren
    /// Buchdaten nicht in den Papierkorb, es bleibt unverändert liegen.
    #[test]
    fn unlesbares_buch_geht_bei_loeschmeldung_nicht_in_den_papierkorb() {
        let key = [7u8; KEY_LEN];
        let root = cover_tmp();
        let dir = root.join("book_1");
        std::fs::create_dir_all(&dir).unwrap();
        let kaputt = br#"{"id":"book_1","title":"Der We"#;
        std::fs::write(dir.join("buch.json"), kaputt).unwrap();
        let host = MemPages(BTreeMap::new(), root.clone());
        let mut cache = BTreeMap::new();
        let applied = apply_book_on(&host, &key, "book_1", None, None, &mut cache);
        assert!(
            matches!(&applied, Err(ApplyError::Retry(m)) if m == library::BUCH_UNLESBAR),
            "{applied:?}"
        );
        assert_eq!(std::fs::read(dir.join("buch.json")).unwrap(), kaputt);
        assert!(!root.join(TRASH).join("book_1").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Codex-Auflage R9 (PR 2): Altbestand → Upgrade → Hauptfassungswechsel →
    /// Versand, bevor `wanted` lief. Der ausstehende Text und das Cover der
    /// alten Hauptfassung gehen unter ihrer Kennung hinaus, überstehen einen
    /// Empfang (`apply_book`) und landen über `finish_download` dort.
    #[test]
    fn altbestand_versand_vor_wanted_ueber_echte_einstiege() {
        let key = [6u8; KEY_LEN];
        let root = cover_tmp();
        let dir = root.join("book_1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("buch.json"),
            r#"{"id":"book_1","title":"Der Weg","authors":[],"language":"de","cover_source":"generated",
               "text":{"page_id":"p_1","origin":"document"},"added_ms":1,"finished":false}"#,
        )
        .unwrap();
        let tref = |b: &[u8], kind: Option<&str>| {
            let mut r = BlobRef::new(&key, &blobs::stamp_bytes(b)).unwrap();
            r.kind = kind.map(str::to_string);
            r
        };
        let (de_text, de_cover) = (tref(b"Deutsch", None), tref(b"DE", Some("jpg")));
        write_sidecar(
            &dir,
            &Sidecar {
                pending: BookFiles {
                    text: Some(de_text.clone()),
                    cover: Some(de_cover.clone()),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
        let mut book = library::sync_read_book(&dir).unwrap();
        book.editions.push(library::Edition {
            id: "ed_en".into(),
            lang: "en".into(),
            title: "The Way".into(),
            text: Some(library::TextVersion {
                page_id: "p_en".into(),
                origin: "document".into(),
                source_name: None,
            }),
            added_ms: 2.0,
            ..Default::default()
        });
        library::editions::set_primary(&mut book, "ed_en", "pc").unwrap();
        library::sync_write_book(&dir, &book).unwrap();
        std::fs::write(dir.join("cover.png"), b"EN").unwrap();
        let mut host = MemPages(BTreeMap::new(), root.clone());
        host.0.insert(
            "p_en".into(),
            json!({ "title": "The Way", "state": { "text": "English" } }),
        );
        // Versand vor `wanted`: sync.json ist noch flach.
        assert!(read_sidecar(&dir).unwrap().pending.text.is_some());
        let book = library::sync_read_book(&dir).unwrap();
        let side = read_sidecar(&dir).unwrap();
        let mut cache = BTreeMap::new();
        let built = build_book(&host, &key, &dir, &book, &side, &mut cache, &mut u64::MAX).unwrap();
        let files: BookFiles = serde_json::from_value(built.core_files["files"].clone()).unwrap();
        let de = &files.editions["ed_book_1"];
        assert_eq!(de.text.as_ref().map(|r| &r.blob), Some(&de_text.blob));
        assert_eq!(de.cover.as_ref().map(|r| &r.blob), Some(&de_cover.blob));
        let en_text = BlobRef::new(&key, &blobs::stamp_bytes(b"English")).unwrap();
        assert_eq!(files.text.as_ref().map(|r| &r.blob), Some(&en_text.blob));
        assert!(book_hash_locked(&host, &key, &dir, &mut cache)
            .unwrap()
            .is_some());
        // Ein Gerät mit Schema 2 schickt diesen Stand neuer zurück (als Favorit).
        let mut echo = built.core_files.clone();
        echo["favorite"] = json!(true);
        echo["updated"] = json!(f64::MAX / 2.0);
        let applied = apply_book_on(&host, &key, "book_1", Some(&echo), None, &mut cache)
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert!(
            applied.remote_blobs.contains(&de_text.blob),
            "{:?} / {}",
            applied.remote_blobs,
            built.core_files["files"]
        );
        // Abschluss über den echten Einstieg.
        let wanted = wanted_in(&root).unwrap();
        let kinds: Vec<_> = wanted.iter().map(|w| w.what.clone()).collect();
        assert!(kinds.contains(&WantedKind::EditionText("ed_book_1".into())));
        assert!(kinds.contains(&WantedKind::EditionCover("ed_book_1".into())));
        for w in &wanted {
            let bytes: &[u8] = match &w.what {
                WantedKind::EditionText(_) => b"Deutsch",
                WantedKind::EditionCover(_) => b"DE",
                other => panic!("unerwartet: {other:?}"),
            };
            std::fs::write(download_target(w), bytes).unwrap();
            finish_download_on(&mut host, w).unwrap();
        }
        assert!(library::sync_read_book(&dir).unwrap().favorite);
        assert_eq!(host.0["p_1"]["state"]["text"], "Deutsch");
        assert_eq!(host.0["p_en"]["state"]["text"], "English");
        assert_eq!(std::fs::read(dir.join("cover.png")).unwrap(), b"EN");
        assert_eq!(
            std::fs::read(dir.join("covers/ed_book_1.jpg")).unwrap(),
            b"DE"
        );
        assert!(read_sidecar(&dir).unwrap().pending.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Codex R8/1: Ein Altgerät (Schema 1) sendet seine Arbeitskopie; sie
    /// gehört wie im Merge zur hiesigen Hauptfassung – auch ihre Dateien.
    #[test]
    fn altgeraet_dateien_gehoeren_zur_hiesigen_hauptfassung() {
        let key = [4u8; KEY_LEN];
        let dir = cover_tmp();
        let mut local = two_editions("ed_en");
        local.id = "book_1".into();
        let incoming = LibraryBook {
            id: "book_1".into(),
            title: "Buch".into(),
            text: Some(library::TextVersion {
                page_id: "p_alt".into(),
                origin: "document".into(),
                source_name: None,
            }),
            ..Default::default()
        };
        let sender = library::editions::sender_primary(Some(&local), &incoming);
        assert_eq!(sender.as_deref(), Some("ed_en"));
        let mut merged = incoming.clone();
        library::editions::merge_incoming(Some(&local), &mut merged);
        assert_eq!(library::editions::primary_id(&merged), Some("ed_en"));
        let files = BookFiles {
            text: Some(BlobRef::new(&key, &blobs::stamp_bytes(b"alt")).unwrap()),
            cover: Some(cref(&key, b"ALT", "jpg")),
            ..Default::default()
        };
        let mut cache = BTreeMap::new();
        let pending = pending_files(
            &|_| false,
            &key,
            &dir,
            &mut cache,
            &merged,
            &files,
            sender.as_deref(),
        );
        assert!(pending.text.is_none() && pending.cover.is_none());
        assert!(pending.editions["ed_en"].text.is_some());
        assert!(pending.editions["ed_en"].cover.is_some());
        assert!(!pending.editions.contains_key("ed_de"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Codex R5/3: scheitert das Schreiben nach dem Cover-Tausch im Empfang,
    /// gehen die Cover zurück.
    #[test]
    fn empfang_schreibfehler_nimmt_cover_tausch_zurueck() {
        let dir = cover_tmp();
        std::fs::write(dir.join("cover.jpg"), b"DE").unwrap();
        std::fs::create_dir_all(dir.join("covers")).unwrap();
        std::fs::write(dir.join("covers/ed_en.jpg"), b"EN").unwrap();
        std::fs::create_dir_all(dir.join("buch.json/blockiert")).unwrap();
        let after = two_editions("ed_en");
        let moved = follow_primary_cover(&dir, Some("ed_de"), &after).unwrap();
        assert_eq!(std::fs::read(dir.join("cover.jpg")).unwrap(), b"EN");
        assert!(write_with_covers(&dir, &after, moved).is_err());
        assert_eq!(std::fs::read(dir.join("cover.jpg")).unwrap(), b"DE");
        assert_eq!(std::fs::read(dir.join("covers/ed_en.jpg")).unwrap(), b"EN");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kennungen_wie_swift() {
        // SHA-256("audio:book_1") beginnt mit diesen 40 Hex (gegen sha256sum geprüft).
        let id = progress_object_id("audio:book_1");
        assert!(id.starts_with("p_"));
        assert_eq!(id.len(), 42);
        assert_eq!(&id[2..], &blobs::sha256_hex(b"audio:book_1")[..40]);
        assert_eq!(
            bookmark_object_id("tts.bookmarks.page_1"),
            format!("b_{}", &blobs::sha256_hex(b"tts.bookmarks.page_1")[..40])
        );
    }

    #[test]
    fn normalisieren_wie_swift() {
        let v = json!({"a": 1.0, "b": null, "c": [2.5, {"d": null, "e": 3.0}], "f": "x"});
        assert_eq!(
            normalize(&v),
            json!({"a": 1, "c": [2.5, {"e": 3}], "f": "x"})
        );
        assert_eq!(
            collect::hash(&normalize(&json!({"t": 1730000000000.0}))),
            collect::hash(&json!({"t": 1730000000000_i64}))
        );
    }

    #[test]
    fn buch_ohne_lokale_felder() {
        let book = LibraryBook {
            id: "book_1".into(),
            title: "Effi Briest".into(),
            cover_source: "epub".into(),
            cover_path: Some("C:/x/cover.jpg?v=1".into()),
            audio_path: Some("C:/x/audio/teil_001.mp3".into()),
            audio_paths: vec!["C:/x".into()],
            audio: Some(library::AudioVersion {
                file: "teil_001.mp3".into(),
                transcript_job: Some("job".into()),
                tracks: vec![library::AudioTrack {
                    file: "teil_001.mp3".into(),
                    title: "Teil 1".into(),
                    transcript_job: Some("job".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            added_ms: 1730000000000.0,
            ..Default::default()
        };
        let v = book_core(&book);
        let m = v.as_object().unwrap();
        for k in ["cover_path", "audio_path", "audio_paths", "subtitle"] {
            assert!(!m.contains_key(k), "{k}");
        }
        assert_eq!(m["added_ms"], json!(1730000000000_i64));
        assert!(m["audio"].get("transcript_job").is_none());
        assert!(m["audio"]["tracks"][0].get("transcript_job").is_none());
        assert!(m["audio"]["tracks"][0].get("transcript_jobs").is_none());
        // Ein so geschriebenes Objekt liest der Desktop wieder ein.
        let back: LibraryBook = serde_json::from_value(v).unwrap();
        assert_eq!(back.title, "Effi Briest");
    }

    #[test]
    fn buch_von_swift_ist_lesbar() {
        // So schreibt SyncedBook.json() (sortiert, ohne nil-Felder).
        let raw = json!({
            "added_ms": 1730000000000_i64, "authors": ["Theodor Fontane"],
            "audio": {"file": "teil_001.m4b", "sync": [{"chars": 0, "ms": 0}], "tracks": []},
            "cover_source": "generated", "files": {"audio": [{"blob": "a".repeat(64), "chunks": 1, "file": "teil_001.m4b", "size": 10}]},
            "finished": false, "id": "book_1", "title": "Effi", "updated": 1730000000500_i64
        });
        let files: BookFiles = serde_json::from_value(raw["files"].clone()).unwrap();
        assert!(files.audio[0].valid());
        let mut core = raw.clone();
        core.as_object_mut().unwrap().remove("files");
        let book: LibraryBook = serde_json::from_value(core).unwrap();
        assert_eq!(book.audio.unwrap().file, "teil_001.m4b");
    }

    #[test]
    fn alt_blob_als_ein_stueck_bleibt_gueltig() {
        let alt = BlobRef {
            blob: "0".repeat(64),
            size: blobs::LEGACY_ONE_CHUNK_MAX,
            chunks: 1,
            kind: None,
            file: None,
        };
        assert!(alt.valid());
        assert!(BlobRef {
            size: blobs::ONE_CHUNK_MAX + 1,
            ..alt.clone()
        }
        .valid());
        assert!(!BlobRef {
            size: blobs::LEGACY_ONE_CHUNK_MAX + 1,
            ..alt
        }
        .valid());
    }

    #[test]
    fn verweise_pruefen() {
        let ok = BlobRef {
            blob: "0".repeat(64),
            size: 5,
            chunks: 1,
            kind: None,
            file: None,
        };
        assert!(ok.valid());
        assert!(
            !BlobRef {
                chunks: 2,
                ..ok.clone()
            }
            .valid(),
            "Stückzahl passt nicht"
        );
        assert!(!BlobRef {
            blob: "../x".into(),
            ..ok.clone()
        }
        .valid());
        assert!(
            !BlobRef {
                blob: "A".repeat(64),
                ..ok
            }
            .valid(),
            "nur Kleinbuchstaben"
        );
    }

    #[test]
    fn history_groups_editions_and_rehomes_late_book() {
        let a = "text:page_de:original";
        let b = "audio:book_old:ed_en";
        let record = json!({"offset":1,"updated":1,"reading_log":[]});
        let mut map = BTreeMap::from([
            (format!("progress.{a}"), record.to_string()),
            (format!("progress.{b}"), record.to_string()),
        ]);
        let owners = BTreeMap::from([(a.into(), "book_test".into()), (b.into(), "book_test".into())]);
        assert_eq!(history_objects(&map, &owners).len(), 1);
        assert_eq!(history_objects(&map, &BTreeMap::new()).len(), 2, "Gegenprobe ohne Buchzuordnung");
        let orphan = history_objects(&map, &BTreeMap::new()).remove(1);
        apply_history_map(&mut map, &orphan.id, &orphan.value).unwrap();
        let grouped = history_objects(&map, &owners);
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0].id, "book_test");
        assert_eq!(grouped[0].value["records"].as_object().unwrap().len(), 2);
    }

    #[test]
    fn upgrade_pulls_revision_three_before_replacing_history() {
        use super::super::ledger::{Entry, Ledger};
        let key = "text:page_test:original";
        let local = json!({"offset":1,"updated":2,
            "reading_log":[{"device":"local","start_ms":2,"end_ms":31002,"to":1}]});
        let h1 = json!({"book":"book_test","records":{key:{"offset":80,"updated":1,
            "coordinate_history":{"raw":{"offset":20,"updated":0,"read":[[0,20]]},
                "hash:de":{"source_hash":"de","offset":30,"updated":0,"read":[[0,30]]}},
            "reading_log":[{"device":"hub","start_ms":1,"end_ms":31001,"to":80}]}}});
        let old = json!({"cursor":99,"rescan":2,"objects":{
            "reading_history/book_test":{"revision":3,"hash":"old","deleted":false},
            "book/book_test":{"revision":2,"hash":"book","deleted":false}}});
        let mut led: Ledger = serde_json::from_value(old).unwrap();
        let mut map = BTreeMap::from([(format!("progress.{key}"), local.to_string())]);
        let owners = BTreeMap::from([(key.to_string(), "book_test".to_string())]);
        let incomplete = history_objects(&map, &owners).pop().unwrap().value;
        // Gegenprobe: Basis 3 lässt den unvollständigen Ersatz ohne Konflikt zu.
        assert_eq!(led.get(COLLECTION_READING_HISTORY, "book_test").unwrap().revision, 3);
        assert_ne!(incomplete["records"][key]["reading_log"], h1["records"][key]["reading_log"]);
        assert!(led.prepare_reading_history_pull());
        assert!(led.get(COLLECTION_READING_HISTORY, "book_test").is_none());
        assert!(led.get(COLLECTION_BOOK, "book_test").is_some());
        // Abbruch vor dem Abschluss bleibt über einen Neustart hinweg offen.
        led = serde_json::from_str(&serde_json::to_string(&led).unwrap()).unwrap();
        assert!(led.prepare_reading_history_pull());
        apply_history_map(&mut map, "book_test", &h1).unwrap();
        led.set(COLLECTION_READING_HISTORY, "book_test", Entry {
            revision: 3, hash: collect::hash(&h1), deleted: false,
        });
        led.reading_history_pulled = true;
        let pushed = history_objects(&map, &owners).pop().unwrap().value;
        assert!(led.is_dirty(COLLECTION_READING_HISTORY, "book_test", &collect::hash(&pushed)));
        assert_eq!(pushed["records"][key]["reading_log"].as_array().unwrap().len(), 2);
        // Rohkoordinaten sind aktiv: Stelle vom neueren Stand, Bereiche aus H1.
        let record = &pushed["records"][key];
        assert_eq!(record["offset"], json!(1));
        assert_eq!(record["frontier"], json!(80));
        assert_eq!(record["read"], json!([[0,20]]));
        assert!(record["coordinate_history"].get("raw").is_none());
        assert_eq!(record["coordinate_history"]["hash:de"]["source_hash"], json!("de"));
        assert_eq!(record["coordinate_history"]["hash:de"]["offset"], json!(30));
        assert_eq!(record["coordinate_history"]["hash:de"]["read"], json!([[0,30]]));
        assert_ne!(incomplete["records"][key]["read"], record["read"], "ohne Pull fehlen die Rohbereiche aus H1");
        assert_ne!(incomplete["records"][key]["coordinate_history"], record["coordinate_history"], "ohne Pull fehlt die andere Textkoordinate");
        assert_ne!(pushed, incomplete, "ohne vorherigen Pull fehlt der Hub-Anteil");
        led = serde_json::from_str(&serde_json::to_string(&led).unwrap()).unwrap();
        assert!(!led.prepare_reading_history_pull());
        assert_eq!(led.get(COLLECTION_READING_HISTORY, "book_test").unwrap().revision, 3);
    }

    #[test]
    fn history_union_keeps_local_book_above_wire_limit() {
        let mut map = BTreeMap::new();
        for key in ["text:page_de:original", "text:page_en:original"] {
            let mut incoming = json!({"book":"book_test", "records": {}});
            incoming["records"][key] = json!({"offset":1,"updated":1,"future":"x".repeat(140 * 1024)});
            assert!(collect::canonical(&incoming).len() < MAX_PROGRESS_PLAINTEXT);
            apply_history_map(&mut map, "book_test", &incoming).unwrap();
        }
        let history = history_objects(&map, &BTreeMap::new()).pop().unwrap();
        assert_eq!(history.value["records"].as_object().unwrap().len(), 2);
        assert!(collect::canonical(&history.value).len() > MAX_PROGRESS_PLAINTEXT);
        assert!(collect::canonical(&history.value).len() < collect::MAX_PLAINTEXT,
            "Gegenprobe: die Ablage-Grenze würde die übergroße Historie zulassen");
        for key in ["text:page_de:original", "text:page_en:original"] {
            assert_eq!(history.value["records"][key]["future"], json!("x".repeat(140 * 1024)));
        }
        // Die Hub-Grenze begrenzt den Push, niemals die lokale Union.
    }

    #[test]
    fn history_raw_and_normalized_reapply_are_noops() {
        let key = "text:page_test:original";
        for first_hash in [None, Some("de")] {
            let mut map = BTreeMap::new();
            let mut first = json!({"offset":3,"updated":1,"future":"synthetic"});
            if let Some(hash) = first_hash { first["source_hash"] = json!(hash); }
            let second = json!({"offset":7,"updated":2,"source_hash":"en","future":"synthetic"});
            for record in [&first, &second] {
                let incoming = json!({"book":"book_test","records":{key:record}});
                assert!(apply_history_map(&mut map, "book_test", &incoming).unwrap());
            }
            let history = history_objects(&map, &BTreeMap::new()).pop().unwrap();
            assert!(collect::canonical(&history.value).len() < MAX_PROGRESS_PLAINTEXT);
            let hash = collect::hash(&history.value);
            let progress = progress_objects(&map).pop().unwrap().value;
            let progress_hash = collect::hash(&progress);
            let before = map.clone();
            let raw = json!({"book":"book_test","records":{key:second}});
            for incoming in [&history.value, &raw, &history.value] {
                // Gegenprobe ohne Speichernormalisierung: schon der erste
                // Rück-Pull ergänzt Standardfelder und meldet eine Änderung.
                let mut restored = serde_json::from_str(&serde_json::to_string(&map).unwrap()).unwrap();
                assert!(!apply_history_map(&mut restored, "book_test", incoming).unwrap());
                assert_eq!(restored, before);
                assert_eq!(collect::hash(&history_objects(&restored, &BTreeMap::new()).pop().unwrap().value), hash);
                assert_eq!(collect::hash(&progress_objects(&restored).pop().unwrap().value), progress_hash);
                map = restored;
            }
            let stored: Value = serde_json::from_str(&map[&format!("progress.{key}")]).unwrap();
            assert_eq!(stored["offset"], json!(7));
            assert_eq!(stored["frontier"], json!(7));
            assert_eq!(stored["heard"], json!([]));
            assert_eq!(stored["read"], json!([]));
            assert_eq!(stored["length"], json!(0));
            assert_eq!(stored["future"], json!("synthetic"));
            let coordinate = first_hash.map(|h| format!("hash:{h}")).unwrap_or_else(|| "raw".into());
            let saved = &stored["coordinate_history"][&coordinate];
            assert_eq!(saved["offset"], json!(3));
            assert_eq!(saved["frontier"], json!(3));
            assert_eq!(saved["future"], json!("synthetic"));
        }
    }

    #[test]
    fn history_union_keeps_same_key_coordinates_above_wire_limit() {
        let key = "text:page_test:original";
        let mut map = BTreeMap::new();
        for (hash, updated) in [("de", 1), ("en", 2)] {
            let record = json!({"offset":1,"updated":updated,"source_hash":hash,
                "future":"x".repeat(140 * 1024)});
            let incoming = json!({"book":"book_test","records":{key:record}});
            assert!(collect::canonical(&incoming).len() < MAX_PROGRESS_PLAINTEXT);
            assert!(record.to_string().len() < library::SYNC_MAX_PROGRESS_VALUE);
            apply_history_map(&mut map, "book_test", &incoming).unwrap();
        }
        let stored = &map[&format!("progress.{key}")];
        assert!(stored.len() > library::SYNC_MAX_PROGRESS_VALUE,
            "Gegenprobe: die alte lokale Grenze verwirft diese zulässige Union");
        let merged: Value = serde_json::from_str(stored).unwrap();
        assert_eq!(merged["source_hash"], json!("en"));
        assert_eq!(merged["future"], json!("x".repeat(140 * 1024)));
        assert_eq!(merged["coordinate_history"]["hash:de"]["source_hash"], json!("de"));
        assert_eq!(merged["coordinate_history"]["hash:de"]["future"], json!("x".repeat(140 * 1024)));
        let history = history_objects(&map, &BTreeMap::new()).pop().unwrap();
        assert_eq!(history.value["records"].as_object().unwrap().len(), 1);
        // Speicher- und Transportwert haben dieselbe Normalform.
        assert_eq!(history.value["records"][key], merged);
        assert!(collect::canonical(&history.value).len() > MAX_PROGRESS_PLAINTEXT);
        // Auch ein Neustart und erneuter Pull dürfen die Union nicht verwerfen.
        let mut restored = serde_json::from_str(&serde_json::to_string(&map).unwrap()).unwrap();
        assert!(!apply_history_map(&mut restored, "book_test", &history.value).unwrap());
        assert_eq!(restored, map);
    }

    #[test]
    fn separate_history_survives_old_progress_writer_and_merges_both_orders() {
        let key = "text:page_test:original";
        let original = json!({"offset":80,"updated":1,"source_hash":"de","frontier":90,
            "heard":[[0,50]],"read":[[50,80]],
            "coordinate_history":{"raw":{"offset":20,"updated":0,"read":[[0,20]]}},
            "reading_log":[{"device":"synthetic","start_ms":1,"end_ms":31001,"to":80}]});
        let mut map = BTreeMap::new();
        map.insert(format!("progress.{key}"), original.to_string());
        let owners = BTreeMap::from([(key.to_string(), "book_test".to_string())]);
        let history = history_objects(&map, &owners).pop().unwrap();
        assert_eq!(history.id, "book_test");
        let wire = progress_objects(&map).pop().unwrap().value;
        assert!(wire["record"].get("coordinate_history").is_none());
        assert!(wire["record"].get("reading_log").is_none());
        // Gegenprobe: die ursprüngliche progress-Nutzlast verliert beim alten
        // iPhone-Schreiber ihre Historie (unbekannte Codable-Felder).
        assert_ne!(progress_wire_record(&original), original);
        let mut old_write = wire["record"].clone();
        old_write["offset"] = json!(2);
        old_write["updated"] = json!(9);
        for history_first in [false, true] {
            let mut next = BTreeMap::new();
            if history_first { apply_history_map(&mut next, "book_test", &history.value).unwrap(); }
            let k = format!("progress.{key}");
            let merged = next.get(&k).and_then(|s| serde_json::from_str::<Value>(s).ok())
                .and_then(|r| merge_record(&r, &old_write)).unwrap_or_else(|| old_write.clone());
            next.insert(k.clone(), merged.to_string());
            apply_history_map(&mut next, "book_test", &history.value).unwrap();
            let merged: Value = serde_json::from_str(&next[&k]).unwrap();
            assert_eq!(merged["offset"], json!(2));
            assert_eq!(merged["frontier"], json!(90));
            assert_eq!(merged["reading_log"], original["reading_log"]);
            assert_eq!(merged["coordinate_history"]["raw"]["read"], json!([[0,20]]));
            let emitted = history_objects(&next, &owners).pop().unwrap();
            assert_eq!(emitted.value["records"][key]["reading_log"], original["reading_log"]);
            assert!(!apply_history_map(&mut next, "book_test", &history.value).unwrap());
        }
        let mut invalid = history.value.clone();
        invalid["book"] = json!("book_other");
        let before = map.clone();
        assert!(apply_history_map(&mut map, "book_test", &invalid).is_err());
        assert_eq!(map, before);
    }

    #[test]
    fn fortschritt_zusammenfuehren() {
        let local = json!({"offset": 100, "length": 1000, "heard": [[0, 100]], "read": [], "updated": 5, "unit": "ms"});
        let remote = json!({"offset": 400, "length": 1200, "heard": [[50, 400]], "read": [[600, 700]], "updated": 9, "finished": true});
        let m = merge_record(&local, &remote).unwrap();
        assert_eq!(m["offset"], json!(400), "Stelle vom neueren");
        assert_eq!(m["heard"], json!([[0, 400]]));
        assert_eq!(m["read"], json!([[600, 700]]));
        assert_eq!(m["length"], json!(1200));
        assert_eq!(m["finished"], json!(true));
        assert_eq!(m["unit"], json!("ms"), "Felder des älteren bleiben");
        // Gleichstand: lokal gewinnt.
        let tie = merge_record(
            &json!({"offset": 1, "updated": 3}),
            &json!({"offset": 2, "updated": 3}),
        )
        .unwrap();
        assert_eq!(tie["offset"], json!(1));
        assert!(merge_record(&json!({"x": 1}), &remote).is_none());
    }

    #[test]
    fn reading_progress_never_regresses() {
        for key in ["edition-de", "edition-en", "kurzbuch", "live"] {
            let old = json!({"offset":800,"length":1000,"updated":1,"frontier":900,
                "heard":[[0,400]],"read":[[600,700]],"future":{"key":key},
                "reading_log":[{"device":"a","start_ms":1,"end_ms":31000,"to":10,"future":true}]});
            let stale = json!({"offset":20,"updated":2,"frontier":20,
                "reading_log":[{"device":"a","start_ms":1,"end_ms":41000,"to":8},
                               {"device":"b","start_ms":1,"end_ms":31000,"to":5}]});
            let merged = merge_record(&old, &stale).unwrap();
            assert_eq!(merged["frontier"], json!(900));
            assert_eq!(merged["heard"], old["heard"]);
            assert_eq!(merged["read"], old["read"]);
            assert_eq!(merged["future"], old["future"]);
            assert_eq!(merged["reading_log"].as_array().unwrap().len(), 2);
            assert_eq!(merged["reading_log"][0]["to"], json!(10));
            assert_eq!(merged["reading_log"][0]["end_ms"], json!(41000));
            assert_eq!(merged["reading_log"][0]["future"], json!(true));
            assert_eq!(merge_record(&merged, &merged).unwrap(), merged);
            assert_eq!(merge_record(&stale, &old).unwrap(), merged);
        }
        let legacy = merge_record(&json!({"offset":800,"updated":1}),
                                  &json!({"offset":20,"updated":2})).unwrap();
        assert_eq!(legacy["frontier"], json!(800));
    }

    #[test]
    fn shared_reading_log_budget_fixture() {
        let fixture: Value = serde_json::from_str(include_str!("../../../scripts/fixtures/reading-log-budget.json")).unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let entries: Vec<Value> = (1..=4).map(|start| {
                let mut entry = fixture["entry"].clone();
                entry["start_ms"] = json!(start);
                entry["future"] = json!(case["padding"].as_str().unwrap().repeat(case["repeat"].as_u64().unwrap() as usize));
                entry
            }).collect();
            let input = Value::Array(entries);
            let out = merge_reading_log(Some(&input), Some(&input));
            let starts: Vec<Value> = out.as_array().unwrap().iter().map(|e| e["start_ms"].clone()).collect();
            assert_eq!(json!(starts), case["retained"]);
            assert_eq!(merge_reading_log(Some(&out), Some(&input)), out);
        }
    }

    #[test]
    fn coordinate_changes_archive_and_restore_progress() {
        let a = json!({"offset":800,"updated":1,"source_hash":"de","frontier":800,
                       "heard":[[0,600]],"read":[[600,800]]});
        let b = json!({"offset":30,"updated":2,"source_hash":"en","heard":[[0,30]]});
        let switched = merge_record(&a, &b).unwrap();
        assert_eq!(switched["heard"], b["heard"]);
        assert_eq!(switched["coordinate_history"]["hash:de"]["read"], a["read"]);
        let restored = merge_record(&switched, &json!({"offset":20,"updated":3,"source_hash":"de"})).unwrap();
        assert_eq!(restored["frontier"], json!(800));
        assert_eq!(restored["read"], a["read"]);
        assert_eq!(restored["coordinate_history"]["hash:en"]["heard"], b["heard"]);
    }

    #[test]
    fn book_sync_keeps_description() {
        let book = LibraryBook { id: "book_test".into(), title: "Test".into(),
            description: Some("A & B ä ©".into()), ..Default::default() };
        let core = book_core(&book);
        assert_eq!(core["description"], json!("A & B ä ©"));
        let back: LibraryBook = serde_json::from_value(core).unwrap();
        assert_eq!(back.description, book.description);
    }

    #[test]
    fn lesezeichen_vereinigen() {
        let mine = r#"[{"id":"a","offset":1},{"id":"b","offset":2}]"#;
        let theirs = r#"[{"id":"b","offset":9},{"id":"c","offset":3}]"#;
        let m: Vec<Value> = serde_json::from_str(&merge_bookmarks(mine, theirs).unwrap()).unwrap();
        let ids: Vec<&str> = m.iter().map(|b| b["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert_eq!(m[1]["offset"], json!(2), "lokale Fassung bleibt");
        assert!(
            merge_bookmarks("42", theirs).is_none(),
            "Weiterlese-Stelle ist keine Liste"
        );
    }

    #[test]
    fn datensatz_wie_das_iphone_ihn_liest() {
        assert!(valid_record(&json!({"offset": 1})));
        assert!(valid_record(
            &json!({"offset": 1.5, "length": 2, "anchor": "x", "finished": true})
        ));
        assert!(!valid_record(&json!({"length": 2})), "offset fehlt");
        assert!(!valid_record(&json!({"offset": "1"})));
        assert!(!valid_record(&json!({"offset": 1, "anchor": 3})));
        assert!(!valid_record(&json!([1])));
    }

    #[test]
    fn bereiche() {
        assert_eq!(
            merge_ranges(vec![
                (5.0, 7.0),
                (0.0, 2.0),
                (2.0, 3.0),
                (6.0, 9.0),
                (4.0, 4.0)
            ]),
            vec![(0.0, 3.0), (5.0, 9.0)]
        );
    }

    #[test]
    fn fortschritt_und_lesezeichen_sammeln() {
        let mut map = BTreeMap::new();
        map.insert(
            "progress.audio:book_1".into(),
            r#"{"offset":5,"length":0,"heard":[],"read":[],"updated":1}"#.into(),
        );
        map.insert(
            "tts.bookmarks.page_1".into(),
            r#"[{"id":"a","offset":3,"anchor":"x","created":1}]"#.into(),
        );
        map.insert("tts.resume.page_1".into(), "42".into());
        map.insert(
            "tts.voice.lang.de".into(),
            r#"{"phonon":"de:Anton","updated":7}"#.into(),
        );
        map.insert("anderes".into(), "1".into());
        map.insert("progress.kaputt".into(), "{".into());
        let objs = progress_objects(&map);
        assert_eq!(objs.len(), 4);
        assert!(objs
            .iter()
            .any(|o| o.id == bookmark_object_id("tts.voice.lang.de")));
        let p = objs
            .iter()
            .find(|o| o.collection == COLLECTION_PROGRESS)
            .unwrap();
        assert_eq!(p.id, progress_object_id("audio:book_1"));
        assert_eq!(p.value["key"], json!("audio:book_1"));
        assert_eq!(p.value["record"]["offset"], json!(5));
        let b = objs
            .iter()
            .find(|o| o.id == bookmark_object_id("tts.bookmarks.page_1"))
            .unwrap();
        assert_eq!(b.value["key"], json!("tts.bookmarks.page_1"));
        assert!(b.value["value"].as_str().unwrap().starts_with("[{"));
    }

    #[test]
    fn stimmwahl_neuerer_stand_gewinnt() {
        assert_eq!(voice_updated(r#"{"updated":12}"#), 12.0);
        assert_eq!(voice_updated("kaputt"), 0.0);
        assert!(is_bookmark_key("tts.voice.book.book_1.en"));
        // Lokal neuer (auch sauber): eine ältere Wahl oder Aufhebung bleibt draußen.
        let local = r#"{"phonon":"en:Zoey","updated":20}"#;
        assert!(!voice_remote_wins(
            local,
            r#"{"phonon":"en:Mark","updated":10}"#
        ));
        assert!(!voice_remote_wins(local, r#"{"updated":15}"#));
        assert!(voice_remote_wins(local, r#"{"updated":30}"#));
    }

    /// Seiten auf der Platte, aufgelöst wie `page_path` (Index, Fundortkarte, Journal).
    struct DiskPages(PathBuf);
    impl DiskPages {
        fn data(&self) -> PathBuf {
            self.0.parent().unwrap().to_path_buf()
        }
        fn ort(&self, page_id: &str) -> Option<PathBuf> {
            let data = self.data();
            let index_buch = crate::library_layout::index_buch(&data, page_id).ok()?;
            let karte = crate::library_layout::Fundortkarte::aufbauen(&data);
            match crate::library_layout::aufloesen(&data, page_id, index_buch.as_deref(), &karte) {
                Ok(crate::library_layout::Aufloesung::Gefunden(p)) => Some(p),
                _ => None,
            }
        }
    }
    impl Host for DiskPages {
        fn root(&self) -> Result<PathBuf, String> {
            Ok(self.0.clone())
        }
        fn text(&self, page_id: &str) -> Option<String> {
            let raw = std::fs::read(self.ort(page_id)?.join("state.json")).ok()?;
            let v: Value = serde_json::from_slice(&raw).ok()?;
            v["text"].as_str().map(str::to_owned)
        }
        fn valid(&self, page_id: &str) -> bool {
            crate::library_layout::gueltige_seite(page_id)
        }
        fn exists(&self, page_id: &str) -> Result<bool, String> {
            Ok(self.ort(page_id).is_some())
        }
        fn create(&mut self, page_id: &str, _page: &Value) -> Result<(), String> {
            Err(format!("unerwartet angelegt: {page_id}"))
        }
    }

    /// lva#365 Spez. 6.1: Der Buch-Datensatz für den Sync ist vor und nach der
    /// Migration in Buch-Ordner gleich (bis auf `updated`). Die Texte kommen nach
    /// der Migration über den neuen Seitenort, die Fassungsordner erscheinen nicht
    /// als Buchdateien.
    #[test]
    fn buch_datensatz_ueberlebt_migration_in_buch_ordner() {
        let key = [6u8; KEY_LEN];
        let data = cover_tmp();
        let root = data.join("library");
        let dir = root.join("book_1");
        std::fs::create_dir_all(&dir).unwrap();
        let mut book = two_editions("ed_de");
        book.id = "book_1".into();
        for (e, page) in book.editions.iter_mut().zip(["page_1", "page_2"]) {
            e.text = Some(library::TextVersion {
                page_id: page.into(),
                origin: "document".into(),
                source_name: None,
            });
        }
        // Die Arbeitskopie spiegelt die Hauptfassung (sonst setzt `normalize` deren
        // Text beim Schreiben auf die leere Arbeitskopie zurück).
        book.text = book.editions[0].text.clone();
        library::sync_write_book(&dir, &book).unwrap();
        assert_eq!(
            crate::library_layout::buch_seiten(&data, "book_1"),
            vec!["page_1", "page_2"]
        );
        std::fs::write(dir.join("cover.png"), b"DE").unwrap();
        let projects = data.join("projects");
        for (page, text) in [
            ("page_1", "Deutsch"),
            ("page_2", "English"),
            ("page_9", "lose"),
        ] {
            std::fs::create_dir_all(projects.join(page)).unwrap();
            std::fs::write(
                projects.join(page).join("state.json"),
                json!({ "text": text }).to_string(),
            )
            .unwrap();
        }
        std::fs::write(
            projects.join("index.json"),
            json!({ "pages": [
                { "id": "page_1", "title": "Deutsch" },
                { "id": "page_2", "title": "English" },
                { "id": "page_9", "title": "lose" },
            ] })
            .to_string(),
        )
        .unwrap();

        let host = DiskPages(root.clone());
        let datensatz = |host: &DiskPages| {
            let book = library::sync_read_book(&dir).unwrap();
            let side = read_sidecar(&dir).unwrap();
            let mut cache = BTreeMap::new();
            let built =
                build_book(host, &key, &dir, &book, &side, &mut cache, &mut u64::MAX).unwrap();
            let mut core = built.core_files;
            core.as_object_mut().unwrap().remove("updated");
            core
        };
        let vorher = datensatz(&host);
        assert_eq!(host.text("page_2").as_deref(), Some("English"));

        fn frei(_: &Path) -> Option<u64> {
            None
        }
        let optionen = crate::library_layout::Optionen {
            platz_frei: &frei,
            nach_sicherung: None,
        };
        let bericht = crate::library_layout::migrieren(&data, &optionen).unwrap();
        assert!(!bericht.angehalten, "{:?}", bericht.probleme);
        assert!(dir.join("fassungen/page_1/state.json").is_file());
        assert!(!projects.join("page_1").exists());
        assert!(!projects.join("page_2").exists());
        assert_eq!(host.text("page_1").as_deref(), Some("Deutsch"));
        assert_eq!(host.text("page_2").as_deref(), Some("English"));

        let nachher = datensatz(&host);
        assert_eq!(vorher, nachher);
        let _ = std::fs::remove_dir_all(&data);
    }
}
