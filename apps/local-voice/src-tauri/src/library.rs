//! Bibliothek (lva#152): Bücher und Hörbücher als **ein** Eintrag je Werk.
//!
//! Ein Buch hat eine Textfassung (eine Vorlesen-Seite, vertonbar), eine
//! Audiofassung (ein importiertes Hörbuch, transkribierbar) oder beide. Kommt
//! eine zweite Fassung desselben Werks dazu, wird sie an das vorhandene Buch
//! gehängt ([`same_work`]); es entsteht nie ein zweiter Eintrag.
//!
//! Ablage unter `<appdata>/library/`:
//! - `<id>/buch.json` – Metadaten und Fassungen,
//! - `<id>/cover.jpg|png` – Cover aus Open Library, der EPUB oder einer Datei,
//! - `<id>/audio/` – das importierte Hörbuch,
//! - `fortschritt.json` – Fortschritt aller Bücher, Seiten und abgeleiteten
//!   Dokumente (Schlüssel → JSON-Text, Schema gehört der Oberfläche).
//!
//! Netz nur auf Knopfdruck: Metadaten und Cover kommen aus Open Library, dabei
//! gehen allein ISBN oder Titel und Autor hinaus, nie Buchtext. Ohne Netz
//! zeichnet die Oberfläche ein Cover aus Titel und Autor.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use tauri::AppHandle;

use crate::commands::pages::write_atomic;

pub mod editions;
pub(crate) mod timeline;
pub use editions::{
    Alignment, Edition, EditionTombstone, LanguagePair, ReadingPosition, ReadingState, Stamp,
};

static LIBRARY_LOCK: Mutex<()> = Mutex::new(());
pub(crate) fn lock() -> MutexGuard<'static, ()> {
    LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

const OPEN_LIBRARY_SEARCH: &str = "https://openlibrary.org/search.json";
const OPEN_LIBRARY_COVERS: &str = "https://covers.openlibrary.org/b";
const OFFLINE: &str =
    "Open Library ist gerade nicht erreichbar. Prüfe die Internetverbindung und versuche es noch einmal.";
/// Größer ist kein Cover, sondern ein Irrläufer.
const MAX_COVER_BYTES: usize = 8 * 1024 * 1024;
const MAX_PROGRESS_KEY: usize = 200;
const MAX_PROGRESS_VALUE: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Default, PartialEq)]
pub struct TextVersion {
    /// Vorlesen-Seite mit dem Text. Sie bleibt die Quelle, damit Leseposition,
    /// Lesezeichen und Seitenmarken erhalten bleiben.
    pub page_id: String,
    /// `document` (EPUB, PDF, DOCX, TXT, MD) oder `transcript` (aus dem Hörbuch).
    pub origin: String,
    /// Dateiname der Quelle, nur zur Anzeige.
    pub source_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Default, PartialEq)]
pub struct AudioVersion {
    /// Dateiname unter `<id>/audio/`. Bei mehreren Teilen der erste Teil.
    pub file: String,
    pub duration_ms: Option<f64>,
    pub narrator: Option<String>,
    /// Laufende Transkription (Import-Warteschlange), bis der Text übernommen
    /// ist. Gilt für Altbestand mit einer Datei; mehrteilige Hörbücher führen
    /// den Auftrag je Teil in [`AudioTrack::transcript_job`].
    pub transcript_job: Option<String>,
    /// Bleibt dem Hörbuch zugeordnet, auch wenn ein EPUB die Leseseite wird.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_page_id: Option<String>,
    /// Teile eines mehrteiligen Hörbuchs in Hörreihenfolge. Leer bedeutet:
    /// ein Teil, nämlich `file` ([`tracks_of`]).
    #[serde(default)]
    pub tracks: Vec<AudioTrack>,
    /// Zeitachse Text ↔ Audio aus dem Transkript (Absatzbeginn → Gesamt-ms).
    #[serde(default)]
    pub sync: Vec<SyncPoint>,
}

/// Ein Teil (Datei) eines Hörbuchs.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Default, PartialEq)]
pub struct AudioTrack {
    /// Dateiname unter `<id>/audio/` (`teil_001.mp3`, …).
    pub file: String,
    /// Anzeigename, beim Import der Dateiname ohne Endung.
    pub title: String,
    pub duration_ms: Option<f64>,
    /// Laufende Transkription dieses Teils (Import-Warteschlange).
    pub transcript_job: Option<String>,
    /// Lange Einzeldatei in Abschnitten (lva#208): ein Auftrag je Zeitabschnitt.
    /// Nicht leer: ersetzt `transcript_job`. Leer: wie bisher ein Auftrag je Teil.
    #[serde(default)]
    pub transcript_jobs: Vec<TranscriptPart>,
    /// SHA-256 der Datei, als ihre Aufträge eingetragen wurden (lva#1274 B3). Nur
    /// mit dieser Basis wird ein Transkript übernommen; Aufträge ohne Basis
    /// (Altbestand) werden nicht automatisch übernommen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basis: Option<String>,
}

/// Eine Datei der Audiofassung mit ihrem frisch berechneten SHA-256.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub struct AudioPartBasis {
    pub file: String,
    pub sha256: String,
}

/// Ton eines Buchs (lva#1274 B3): Hauptfassung, Teile in Hörreihenfolge und je
/// Datei der frisch berechnete Hash. Vorgänge mit Ton verlangen die beim Start
/// gelesene Basis und vergleichen sie vor jeder Änderung neu.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub struct AudioBasis {
    pub edition_id: String,
    pub parts: Vec<AudioPartBasis>,
}

/// Buchstand und Basis, unter derselben Sperre gelesen.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct AudioSnapshot {
    pub book: LibraryBook,
    pub basis: AudioBasis,
}

/// Ein Zeitabschnitt eines Teils mit eigenem Transkriptions-Auftrag (lva#208).
/// Der Auftrag liest nur `start_ms` bis `end_ms` der Datei; seine Segmentzeiten
/// sind relativ zu `start_ms`. Die Abschnitte überlappen an den Rändern, damit
/// kein Wort zerschnitten wird; beim Zusammenführen gehört jedes Segment dem
/// Abschnitt, in dessen Bereich `from_ms`…`to_ms` seine Mitte liegt.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Default, PartialEq)]
pub struct TranscriptPart {
    /// Hilfs-Besprechung der Import-Warteschlange.
    pub job: String,
    /// Beginn des dekodierten Bereichs in der Datei (ms); Versatz der Segmente.
    pub start_ms: f64,
    /// Ende des dekodierten Bereichs (ms); `None` = bis zum Dateiende.
    pub end_ms: Option<f64>,
    /// Ab hier gehören die Segmente diesem Abschnitt (ms in der Datei).
    pub from_ms: f64,
    /// Bis hier (ausschließlich); `None` beim letzten Abschnitt.
    pub to_ms: Option<f64>,
}

/// Stützpunkt der Zeitachse: ab dieser Zeichenstelle des Textes ist das
/// Hörbuch bei `ms` (Millisekunden ab Beginn des ersten Teils).
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Default, PartialEq)]
pub struct SyncPoint {
    pub chars: u32,
    pub ms: f64,
}

/// Die Teile einer Audiofassung. Altbestand ohne `tracks` hat genau einen
/// Teil: die Datei `file` mit Dauer und Auftrag der Fassung.
pub fn tracks_of(audio: &AudioVersion) -> Vec<AudioTrack> {
    if !audio.tracks.is_empty() {
        return audio.tracks.clone();
    }
    if audio.file.is_empty() {
        return Vec::new();
    }
    vec![AudioTrack {
        file: audio.file.clone(),
        title: Path::new(&audio.file)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        duration_ms: audio.duration_ms,
        transcript_job: audio.transcript_job.clone(),
        transcript_jobs: Vec::new(),
        basis: None,
    }]
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Default, PartialEq)]
pub struct LibraryBook {
    /// Aussprache-Regeln des Buchs (lva#943), vor dem globalen Lexikon.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aussprache_lexikon: Vec<crate::managers::tts::lexikon::LexikonEintrag>,
    /// Leer beim Anlegen; das Backend vergibt `book_<ms>`.
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub authors: Vec<String>,
    pub language: Option<String>,
    pub isbn: Option<String>,
    pub publisher: Option<String>,
    pub publish_date: Option<String>,
    pub pages: Option<u32>,
    pub description: Option<String>,
    /// Woher die Metadaten stammen: `openlibrary`, `epub`, `manual`.
    pub metadata_source: Option<String>,
    /// Woher das Cover stammt: `openlibrary`, `epub`, `audio`, `file` oder
    /// `generated`.
    pub cover_source: String,
    pub text: Option<TextVersion>,
    pub audio: Option<AudioVersion>,
    pub added_ms: f64,
    pub finished: bool,
    /// Favorit: steht in der Bibliothek vor den übrigen Büchern. Gehört zum
    /// Buch (nicht zur Anzeige) und reist deshalb in der Sync-Sammlung `book` mit.
    #[serde(default)]
    pub favorite: bool,
    /// Schema der Datei: fehlt = 1, ab lva#344 = 2 (Sprachfassungen).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub schema: u32,
    /// Open-Library-Werk der Hauptfassung (`/works/OL…W`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_key: Option<String>,
    /// Sprachfassungen (lva#344), gleichwertig. `text`, `audio` und
    /// `language` oben sind die Arbeitskopie der Hauptfassung.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub editions: Vec<Edition>,
    /// Hauptfassung als zeitgestempeltes Register.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<Stamp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edition_tombstones: Vec<EditionTombstone>,
    /// Zuletzt gewählte Sprachfassung samt Stelle (geräteübergreifend).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<ReadingState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alignments: Vec<Alignment>,
    /// Nur zur Anzeige, wird beim Auflisten gesetzt: absoluter Pfad des Covers
    /// samt Änderungszeit (`?v=`), damit ein neues Cover sofort erscheint.
    pub cover_path: Option<String>,
    /// Nur zur Anzeige: absoluter Pfad des importierten Hörbuchs (erster Teil).
    pub audio_path: Option<String>,
    /// Nur zur Anzeige: absolute Pfade aller Teile in Hörreihenfolge. Ein
    /// fehlender Teil steht als leerer Text an seiner Stelle; ist keiner da,
    /// ist die Liste leer.
    #[serde(default)]
    pub audio_paths: Vec<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn generated() -> String {
    "generated".to_string()
}

/// Ein Treffer aus Open Library, als Vorschlag für den Dialog.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Default, PartialEq)]
pub struct MetadataCandidate {
    pub title: String,
    pub subtitle: Option<String>,
    pub authors: Vec<String>,
    pub first_publish_year: Option<u32>,
    pub publisher: Option<String>,
    pub isbn: Option<String>,
    pub language: Option<String>,
    pub pages: Option<u32>,
    /// Open-Library-Cover-Kennung (`cover_i`).
    pub cover_id: Option<i64>,
    /// Werk-Schlüssel (`/works/OL…W`) für den Klappentext.
    pub work_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ProgressEntry {
    pub key: String,
    /// `None` löscht den Eintrag.
    pub value: Option<String>,
}

// ---------------------------------------------------------------------------
// Pfade
// ---------------------------------------------------------------------------

fn library_root(app: &AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let base = crate::portable::data_dir()
        .cloned()
        .or_else(|| app.path().app_local_data_dir().ok())
        .ok_or("Kein Datenverzeichnis verfügbar")?;
    let root = base.join("library");
    std::fs::create_dir_all(&root).map_err(|e| format!("could not create library dir: {e}"))?;
    Ok(root)
}

/// Kennungen entstehen nur hier; alles andere ist ein manipulierter Aufruf.
fn checked_id(id: &str) -> Result<&str, String> {
    let valid = id.strip_prefix("book_").is_some_and(|rest| {
        // iPhone vergibt `book_<ms>_<6 hex>`: Unterstrich zulassen, sonst
        // erreicht kein iPhone-Buch PC oder Mac. Bleibt ein sicherer Ordnername.
        !rest.is_empty()
            && rest.len() <= 64
            && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    });
    if valid {
        Ok(id)
    } else {
        Err(format!("Ungültige Buch-Kennung: {id}"))
    }
}

fn book_dir(root: &Path, id: &str) -> Result<PathBuf, String> {
    Ok(root.join(checked_id(id)?))
}

fn fresh_id(root: &Path) -> String {
    let mut ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    // Zwei Importe in derselben Millisekunde dürfen sich nicht überschreiben.
    while root.join(format!("book_{ms}")).exists() {
        ms += 1;
    }
    format!("book_{ms}")
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or_default()
}

fn cover_file(dir: &Path) -> Option<PathBuf> {
    ["cover.jpg", "cover.png", "cover.webp"]
        .iter()
        .map(|n| dir.join(n))
        .find(|p| p.is_file())
}

/// Das Buch, in das ein Hörbuch übernommen wird. Ist es nicht lesbar, wird nie
/// etwas gelöscht (Hotfix 0.31, lva#1274): Ein nur kurz gesperrtes `buch.json`
/// galt früher als „gelöscht“, und der ganze Buchordner verschwand. Ein verwaister
/// Ordner nach echtem Löschen ist das kleinere Übel.
fn import_target_book(dir: &Path) -> Result<LibraryBook, String> {
    if let Some(book) = read_book(dir) {
        return Ok(book);
    }
    match dir.join("buch.json").try_exists() {
        Ok(false) => Err(
            "Neue Audiodatei abgelegt, Bucheintrag fehlgeschlagen: Buch nicht gefunden.".into(),
        ),
        _ => Err("Neue Audiodatei abgelegt, Bucheintrag fehlgeschlagen: Die Buchdaten sind \
                  gerade nicht lesbar. Bitte später erneut importieren."
            .into()),
    }
}

/// Buch vor einem Import streng lesen: fehlt `buch.json` oder ist sie unlesbar,
/// geschieht nichts (lva#1274, lokale Importe).
fn import_source_book(dir: &Path) -> Result<LibraryBook, String> {
    if let Some(book) = read_book(dir) {
        return Ok(book);
    }
    match dir.join("buch.json").try_exists() {
        Ok(false) => Err("Buch nicht gefunden.".into()),
        _ => Err("Die Buchdaten sind gerade nicht lesbar; das Hörbuch wurde nicht übernommen. \
                  Bitte später erneut importieren."
            .into()),
    }
}

/// Die registrierten Teile `previous` der ersetzten Arbeitskopie, auf die keine
/// andere Fassung von `book` verweist (lva#1292): nur sie dürfen weichen.
fn replaced_files(previous: &[String], book: &LibraryBook) -> Vec<String> {
    let primary = editions::primary_id(book);
    let others: std::collections::BTreeSet<String> = book
        .editions
        .iter()
        .filter(|e| Some(e.id.as_str()) != primary)
        .filter_map(|e| e.audio.as_ref())
        .flat_map(tracks_of)
        .map(|t| t.file)
        .collect();
    previous
        .iter()
        .filter(|f| !others.contains(*f))
        .cloned()
        .collect()
}

/// Buch streng lesen (lva#1274): `book_not_found` nur, wenn `buch.json` sicher
/// fehlt; jeder andere Fehler ist `book_unreadable`.
pub(crate) fn read_book_strict(dir: &Path) -> Result<LibraryBook, String> {
    if let Some(book) = read_book(dir) {
        return Ok(book);
    }
    match dir.join("buch.json").try_exists() {
        Ok(false) => Err("book_not_found".into()),
        _ => Err("book_unreadable".into()),
    }
}

/// SHA-256 einer Datei unter `<buch>/audio/`; nur reguläre Dateien, kein Link.
fn audio_file_hash(dir: &Path, file: &str) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    if !plain_name(file) {
        return Err("audio_invalid".into());
    }
    let path = dir.join("audio").join(file);
    let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("audio_unreadable: {e}"))?;
    if !meta.is_file() {
        return Err("audio_invalid".into());
    }
    let mut f = std::fs::File::open(&path).map_err(|e| format!("audio_unreadable: {e}"))?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut f, &mut hasher).map_err(|e| format!("audio_unreadable: {e}"))?;
    Ok(format!("{:x}", hasher.finalize()))
}

/// Basis der Arbeitskopie von `book` frisch berechnen (Aufrufer hält die Sperre).
pub(crate) fn audio_basis_locked(dir: &Path, book: &LibraryBook) -> Result<AudioBasis, String> {
    let audio = book.audio.as_ref().ok_or("audio_missing")?;
    let parts = tracks_of(audio)
        .into_iter()
        .map(|t| {
            let sha256 = audio_file_hash(dir, &t.file)?;
            Ok(AudioPartBasis { file: t.file, sha256 })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(AudioBasis {
        edition_id: editions::primary_id(book).unwrap_or_default().to_string(),
        parts,
    })
}

fn read_book(dir: &Path) -> Option<LibraryBook> {
    let raw = std::fs::read_to_string(dir.join("buch.json")).ok()?;
    let mut book: LibraryBook = serde_json::from_str(&raw)
        .map_err(|_| log::warn!("Bibliothek: Buch-Metadaten unlesbar"))
        .ok()?;
    if let Some(cover) = cover_file(dir) {
        let stamp = std::fs::metadata(&cover)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or_default();
        book.cover_path = Some(format!("{}?v={stamp}", cover.to_string_lossy()));
    } else {
        book.cover_source = generated();
    }
    if let Some(audio) = &book.audio {
        let paths: Vec<String> = tracks_of(audio)
            .iter()
            .map(|t| {
                let path = dir.join("audio").join(&t.file);
                if path.is_file() {
                    path.to_string_lossy().into_owned()
                } else {
                    String::new()
                }
            })
            .collect();
        book.audio_path = paths.iter().find(|p| !p.is_empty()).cloned();
        book.audio_paths = if book.audio_path.is_some() {
            paths
        } else {
            Vec::new()
        };
    }
    editions::normalize(&mut book);
    editions::fill_paths(dir, &mut book);
    Some(book)
}

fn write_book(dir: &Path, book: &LibraryBook) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create book dir: {e}"))?;
    let mut stored = book.clone();
    stored.cover_path = None;
    stored.audio_path = None;
    stored.audio_paths = Vec::new();
    editions::normalize(&mut stored);
    editions::strip_paths(&mut stored);
    let json = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
    write_atomic(&dir.join("buch.json"), &json)
}

fn list_books(root: &Path) -> Vec<LibraryBook> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut books: Vec<LibraryBook> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter(|e| checked_id(&e.file_name().to_string_lossy()).is_ok())
        .filter_map(|e| read_book(&e.path()))
        .collect();
    books.sort_by(|a, b| b.added_ms.total_cmp(&a.added_ms));
    books
}

/// Nur ein Dateiname im eigenen audio-Ordner, kein Pfad.
fn plain_name(name: &str) -> bool {
    let plain = Path::new(name)
        .file_name()
        .is_some_and(|n| n == std::ffi::OsStr::new(name));
    plain && !name.contains(['/', '\\', ':']) && !name.starts_with('.')
}

/// Prüft die Datei der Fassung und jeden Teil wie bisher `file`.
fn validate_book(book: &LibraryBook) -> Result<(), String> {
    crate::managers::tts::lexikon::validieren(&book.aussprache_lexikon)?;
    if let Some(audio) = &book.audio {
        validate_audio_names(audio)?;
    }
    editions::validate(book)
}

fn validate_audio_names(audio: &AudioVersion) -> Result<(), String> {
    if !plain_name(&audio.file) {
        return Err("Ungültiger Dateiname der Audiofassung.".into());
    }
    if audio.tracks.iter().any(|t| !plain_name(&t.file)) {
        return Err("Ungültiger Dateiname eines Hörbuch-Teils.".into());
    }
    Ok(())
}

/// Hörbuch-Formate, die der Import kopiert und die Hörleiste abspielen kann.
const AUDIO_EXTENSIONS: [&str; 9] = [
    "mp3", "m4b", "m4a", "aac", "wav", "flac", "ogg", "opus", "wma",
];
/// Audible-Formate: DRM-geschützt, wird nicht umgangen.
const DRM_EXTENSIONS: [&str; 3] = ["aax", "aa", "aaxc"];

/// Endung einer Hördatei (klein). Audible-Dateien werden mit klarer Meldung
/// abgewiesen; der Kern entschlüsselt oder umgeht kein DRM.
fn audio_ext(source: &Path) -> Result<String, String> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
        .unwrap_or_default();
    if DRM_EXTENSIONS.contains(&ext.as_str()) {
        let name = source
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Err(format!(
            "\u{201e}{name}\u{201c} ist mit Audible-DRM geschützt und kann nicht importiert werden. Verwende eine DRM-freie Fassung (MP3, M4B)."
        ));
    }
    if !AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        return Err(format!(
            "Kein Hörbuch-Format: .{ext} (unterstützt: {}).",
            AUDIO_EXTENSIONS.join(", ")
        ));
    }
    Ok(ext)
}

/// Nummer im Dateinamen `teil_007.mp3` → 7.
fn part_number(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("teil_")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn part_name(number: u32, ext: &str) -> String {
    format!("teil_{number:03}.{ext}")
}

/// Nächste freie Teilnummer: nach der größten Nummer, die Teile oder Dateien
/// im Ordner schon tragen.
fn next_part_number(audio_dir: &Path, tracks: &[AudioTrack]) -> u32 {
    let on_disk = std::fs::read_dir(audio_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| part_number(&e.file_name().to_string_lossy()));
    tracks
        .iter()
        .filter_map(|t| part_number(&t.file))
        .chain(on_disk)
        .max()
        .unwrap_or(0)
        + 1
}

/// Erste Teilnummer hinter allen `teil_*` im Ordner, die nicht in `registered`
/// stehen (lva#1292): unregistrierte Dateien bleiben liegen und werden nie ersetzt.
fn first_part_beside(audio_dir: &Path, registered: &std::collections::BTreeSet<String>) -> u32 {
    std::fs::read_dir(audio_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !registered.contains(n))
        .filter_map(|n| part_number(&n))
        .max()
        .unwrap_or(0)
        + 1
}

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Sperre je Buch: hält die ganze Dateiphase eines Imports oder Zusammenführens
/// (Nummern vergeben, kopieren, verschieben, buch.json schreiben), damit zwei
/// Läufe auf dasselbe Buch sich nicht überholen. Immer vor der globalen Sperre
/// nehmen, bei mehreren Büchern in sortierter Reihenfolge.
fn book_locks(ids: &[&str]) -> Vec<std::sync::Arc<Mutex<()>>> {
    static LOCKS: Mutex<BTreeMap<String, std::sync::Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());
    let mut sorted: Vec<&str> = ids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut map = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    sorted
        .into_iter()
        .map(|id| map.entry(id.to_string()).or_default().clone())
        .collect()
}

/// Zwischenordner `<prefix><stamp>` exklusiv anlegen (lva#1284): ein schon
/// vorhandener Ordner gleichen Namens wird nie mitbenutzt, sondern der nächste
/// freie (`<prefix><stamp>-<n>`) gewählt. Nur so angelegte Ordner räumt der
/// Aufrufer später auf.
fn fresh_work_dir(parent: &Path, prefix: &str, stamp: i64) -> Result<PathBuf, String> {
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    for n in 0..100u32 {
        let dir = parent.join(if n == 0 {
            format!("{prefix}{stamp}")
        } else {
            format!("{prefix}{stamp}-{n}")
        });
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Kein freier Zwischenordner".into())
}

/// Kopiert die Quellen der Reihe nach als `teil_<start>.<ext>` … in den
/// Zwischenordner `stage` (jede Datei als `.part`, dann umbenannt). Der Bestand
/// bleibt unberührt.
fn stage_tracks(stage: &Path, sources: &[PathBuf], start: u32) -> Result<Vec<AudioTrack>, String> {
    let mut tracks = Vec::with_capacity(sources.len());
    for (i, source) in sources.iter().enumerate() {
        let ext = audio_ext(source)?;
        let file = part_name(start + i as u32, &ext);
        // Nur neu anlegen, nie überschreiben (lva#1284); eine halbe Kopie bleibt im
        // eigenen Zwischenordner liegen, der Bestand ist unberührt.
        let copy = || -> std::io::Result<()> {
            let mut out = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(stage.join(&file))?;
            std::io::copy(&mut std::fs::File::open(source)?, &mut out)?;
            Ok(())
        };
        copy().map_err(|e| format!("Kopieren fehlgeschlagen ({}): {e}", stem_of(source)))?;
        tracks.push(AudioTrack {
            file,
            title: stem_of(source),
            ..Default::default()
        });
    }
    Ok(tracks)
}

/// Legt die gestagten Dateien in `audio_dir` und schreibt dann (`write`) die
/// buch.json. Mit `park` werden genau diese registrierten alten Teile vorher nur
/// beiseite gelegt (`.alt-…`) und erst nach erfolgreichem Schreiben gelöscht;
/// andere Dateien im Ordner bleiben unberührt (lva#1292). Jeder
/// Fehler rollt zurück: neue Dateien gehen zurück in `stage`, alte an ihren
/// Platz. Ein vorhandenes Ziel wird nie überschrieben. Gibt Meldungen über
/// Aufräumfehler zurück (das Ergebnis selbst steht dann).
fn commit_staged(
    audio_dir: &Path,
    stage: &Path,
    files: &[String],
    park: Option<&[String]>,
    write: impl FnOnce() -> Result<(), String>,
) -> Result<Vec<String>, String> {
    let replace = park.is_some();
    let alt = if replace {
        fresh_work_dir(audio_dir, ".alt-", now_ms() as i64)?
    } else {
        PathBuf::new()
    };
    let mut parked: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut placed: Vec<(PathBuf, PathBuf)> = Vec::new();
    let undo = |parked: &[(PathBuf, PathBuf)], placed: &[(PathBuf, PathBuf)], err: String| {
        let mut failed = Vec::new();
        for (from, to) in placed.iter().rev() {
            if let Err(e) = std::fs::rename(to, from) {
                failed.push(format!("{}: {e}", to.display()));
            }
        }
        for (orig, in_alt) in parked.iter().rev() {
            if let Err(e) = std::fs::rename(in_alt, orig) {
                failed.push(format!("{}: {e}", orig.display()));
            }
        }
        // Nach einem Fehler bleibt der eigene `.alt-`-Ordner liegen (lva#1284).
        if failed.is_empty() {
            err
        } else {
            format!("{err} (Zurückrollen unvollständig: {})", failed.join("; "))
        }
    };
    for name in park.unwrap_or_default() {
        if !plain_name(name) {
            continue;
        }
        let path = audio_dir.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() => {}
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(undo(&parked, &placed, e.to_string())),
        }
        let to = alt.join(name);
        if let Err(e) = std::fs::rename(&path, &to) {
            return Err(undo(&parked, &placed, e.to_string()));
        }
        parked.push((path, to));
    }
    for file in files {
        let from = stage.join(file);
        let to = audio_dir.join(file);
        if to.exists() {
            return Err(undo(
                &parked,
                &placed,
                format!("Die Datei \u{201e}{file}\u{201c} gibt es im Hörbuch schon."),
            ));
        }
        if let Err(e) = std::fs::rename(&from, &to) {
            return Err(undo(&parked, &placed, e.to_string()));
        }
        placed.push((from, to));
    }
    if let Err(e) = write() {
        return Err(undo(&parked, &placed, e));
    }
    let mut warnings = Vec::new();
    if replace {
        // Nur die selbst beiseitegelegten Dateien, dann den eigenen Ordner.
        for (_, in_alt) in &parked {
            if let Err(e) = std::fs::remove_file(in_alt) {
                warnings.push(format!("Alte Hörbuch-Datei nicht gelöscht: {e}"));
            }
        }
        if let Err(e) = std::fs::remove_dir(&alt) {
            warnings.push(format!("Zwischenordner nicht gelöscht: {e}"));
        }
    }
    Ok(warnings)
}

/// Importiert Dateien als Teile eines Buchs (Kern von
/// `library_audio_import_tracks`): Buchsperre über die ganze Dateiphase,
/// Nummern erst unter der Sperre, alte Dateien erst nach erfolgreichem
/// Schreiben der buch.json weg. Ein Text aus Transkript fällt beim Ersetzen weg
/// (er passt nicht mehr zum neuen Hörbuch).
fn import_tracks_core(
    root: &Path,
    id: &str,
    sources: &[PathBuf],
    append: bool,
) -> Result<LibraryBook, String> {
    let dir = book_dir(root, id)?;
    let locks = book_locks(&[id]);
    let _book_guards: Vec<_> = locks
        .iter()
        .map(|l| l.lock().unwrap_or_else(|e| e.into_inner()))
        .collect();
    let existing = {
        let _guard = lock();
        import_source_book(&dir)?
    };
    let audio_dir = dir.join("audio");
    std::fs::create_dir_all(&audio_dir).map_err(|e| e.to_string())?;
    let start = if append {
        next_part_number(
            &audio_dir,
            &existing.audio.as_ref().map(tracks_of).unwrap_or_default(),
        )
    } else {
        // Ersetzen: nur registrierte Teile weichen (lva#1292). Liegen unregistrierte
        // `teil_*` im Ordner, beginnen die neuen dahinter, statt mit ihnen zu kollidieren.
        let registered: std::collections::BTreeSet<String> = existing
            .audio
            .as_ref()
            .map(tracks_of)
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.file)
            .collect();
        first_part_beside(&audio_dir, &registered)
    };
    let stage = fresh_work_dir(&audio_dir, ".neu-", now_ms() as i64)?;
    let outcome = (|| -> Result<(LibraryBook, Vec<String>), String> {
        let tracks = stage_tracks(&stage, sources, start)?;
        let files: Vec<String> = tracks.iter().map(|t| t.file.clone()).collect();
        let _guard = lock();
        let mut book = import_source_book(&dir)?;
        let previous: Vec<String> = book
            .audio
            .as_ref()
            .map(tracks_of)
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.file)
            .collect();
        book.audio = Some(with_tracks(book.audio.take(), tracks, append));
        if !append && book.text.as_ref().is_some_and(|t| t.origin == "transcript") {
            book.text = None;
        }
        let park = (!append).then(|| replaced_files(&previous, &book));
        let warnings = commit_staged(&audio_dir, &stage, &files, park.as_deref(), || {
            write_book(&dir, &book)
        })?;
        let fresh = read_book(&dir).ok_or_else(|| "Buch unlesbar.".to_string())?;
        Ok((fresh, warnings))
    })();
    // Nach Erfolg ist der eigene Zwischenordner leer; `remove_dir` entfernt nur
    // einen leeren Ordner. Nach einem Fehler bleibt er samt Inhalt liegen.
    if outcome.is_ok() {
        let _ = std::fs::remove_dir(&stage);
    }
    let (book, warnings) = outcome?;
    for w in warnings {
        log::warn!("{w}");
    }
    Ok(book)
}

/// Audiofassung nach einem Import: bei `append` kommen die neuen Teile hinter
/// die vorhandenen (Altbestand mit einer Datei wird dabei Teil 1), sonst
/// ersetzen sie alles.
fn with_tracks(previous: Option<AudioVersion>, new: Vec<AudioTrack>, append: bool) -> AudioVersion {
    let previous = previous.unwrap_or_default();
    let mut tracks = if append {
        tracks_of(&previous)
    } else {
        Vec::new()
    };
    tracks.extend(new);
    AudioVersion {
        file: tracks.first().map(|t| t.file.clone()).unwrap_or_default(),
        duration_ms: None,
        narrator: previous.narrator,
        transcript_job: None,
        // Angehängte Teile ändern die Zeitachse der vorderen nicht.
        sync: if append { previous.sync } else { Vec::new() },
        transcript_page_id: if append {
            previous.transcript_page_id
        } else {
            None
        },
        tracks,
    }
}

// ---------------------------------------------------------------------------
// Dubletten
// ---------------------------------------------------------------------------

/// Nur Buchstaben und Ziffern, klein, Umlaute gefaltet: „Faust. Der
/// Tragödie erster Teil“ und „faust der tragoedie erster teil“ sind gleich.
fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            'à' | 'á' | 'â' => out.push('a'),
            'è' | 'é' | 'ê' => out.push('e'),
            'ì' | 'í' | 'î' => out.push('i'),
            'ò' | 'ó' | 'ô' => out.push('o'),
            'ù' | 'ú' | 'û' => out.push('u'),
            c if c.is_alphanumeric() => out.push(c),
            _ => {}
        }
    }
    out
}

/// Titel ohne Untertitel (vor „:“, „ – “ oder „. “) und ohne führenden Artikel.
fn core_title(title: &str) -> String {
    let head = title
        .split([':', '|', '(', '['])
        .next()
        .unwrap_or(title)
        .split(" – ")
        .next()
        .unwrap_or(title)
        .split(" - ")
        .next()
        .unwrap_or(title);
    let folded = fold(head);
    for article in ["der", "die", "das", "the", "a", "an", "le", "la", "les"] {
        if let Some(rest) = folded.strip_prefix(article) {
            // Nur echte Artikel: „Dieb“ beginnt nicht mit „die“ + Wort.
            let words: Vec<&str> = head.split_whitespace().collect();
            if words.len() > 1 && fold(words[0]) == article && !rest.is_empty() {
                return rest.to_string();
            }
        }
    }
    folded
}

/// Nachnamen der Autoren (letztes Wort, gefaltet).
fn surnames(authors: &[String]) -> Vec<String> {
    authors
        .iter()
        .flat_map(|a| a.split([',', '&', ';']))
        .flat_map(|a| a.split(" und ").map(str::to_string).collect::<Vec<_>>())
        .filter_map(|a| a.split_whitespace().last().map(fold))
        .filter(|s| s.len() > 1)
        .collect()
}

fn digits(isbn: &str) -> String {
    isbn.chars()
        .filter(|c| c.is_ascii_digit() || *c == 'X' || *c == 'x')
        .collect::<String>()
        .to_uppercase()
}

/// Gleiches Werk? Bei passender ISBN sicher; sonst gleicher Kerntitel und,
/// wenn beide Autoren kennen, mindestens ein gemeinsamer Nachname.
pub fn same_work(
    a_title: &str,
    a_authors: &[String],
    a_isbn: Option<&str>,
    b: &LibraryBook,
) -> bool {
    if let (Some(x), Some(y)) = (a_isbn, b.isbn.as_deref()) {
        let (x, y) = (digits(x), digits(y));
        if !x.is_empty() && x == y {
            return true;
        }
    }
    let (ta, tb) = (core_title(a_title), core_title(&b.title));
    if ta.is_empty() || ta != tb {
        return false;
    }
    let (sa, sb) = (surnames(a_authors), surnames(&b.authors));
    sa.is_empty() || sb.is_empty() || sa.iter().any(|s| sb.contains(s))
}

// ---------------------------------------------------------------------------
// Open Library
// ---------------------------------------------------------------------------

async fn http(url: &str) -> Result<reqwest::Client, String> {
    crate::netz::proxy::client_fuer(url)
        .await
        .user_agent("LocalVoiceAI (Bibliothek; Metadaten und Cover)")
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())
}

/// Treffer aus `search.json` lesen. Höchstens `limit`, ohne leere Titel.
pub fn parse_search(body: &str, limit: usize) -> Result<Vec<MetadataCandidate>, String> {
    let value: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| format!("Open Library: unerwartete Antwort ({e})"))?;
    let docs = value["docs"].as_array().cloned().unwrap_or_default();
    let strings = |v: &serde_json::Value| -> Vec<String> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::trim).map(str::to_string))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    };
    Ok(docs
        .iter()
        .filter_map(|d| {
            let title = d["title"].as_str()?.trim().to_string();
            if title.is_empty() {
                return None;
            }
            let isbns = strings(&d["isbn"]);
            Some(MetadataCandidate {
                title,
                subtitle: d["subtitle"].as_str().map(str::to_string),
                authors: strings(&d["author_name"]),
                first_publish_year: d["first_publish_year"].as_u64().map(|y| y as u32),
                publisher: strings(&d["publisher"]).into_iter().next(),
                // ISBN-13 bevorzugt, sie ist auf heutigen Ausgaben gedruckt.
                isbn: isbns
                    .iter()
                    .find(|i| i.len() == 13)
                    .or_else(|| isbns.first())
                    .cloned(),
                language: strings(&d["language"]).into_iter().next(),
                pages: d["number_of_pages_median"].as_u64().map(|p| p as u32),
                cover_id: d["cover_i"].as_i64().filter(|i| *i > 0),
                work_key: d["key"]
                    .as_str()
                    .filter(|k| k.starts_with("/works/"))
                    .map(str::to_string),
            })
        })
        .take(limit)
        .collect())
}

/// Klappentext aus einem Werk-Datensatz (`description` als Text oder Objekt).
pub fn parse_description(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let d = &value["description"];
    let text = d.as_str().or_else(|| d["value"].as_str())?.trim();
    // Open Library hängt gern Quellenblöcke an („----------“ und Links).
    let text = text.split("\n----------").next().unwrap_or(text).trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Bildformat aus den ersten Bytes. Nur echte Bilder werden Cover.
fn image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

fn store_cover(dir: &Path, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_COVER_BYTES {
        return Err("Das Bild ist zu groß für ein Cover (höchstens 8 MB).".into());
    }
    // Open Library liefert für fehlende Cover ein 1×1-GIF bzw. 43 Byte.
    if bytes.len() < 512 {
        return Err("Für diese Ausgabe gibt es kein Cover.".into());
    }
    let ext = image_ext(bytes).ok_or("Die Datei ist kein JPEG-, PNG- oder WebP-Bild.")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for old in ["cover.jpg", "cover.png", "cover.webp"] {
        let _ = std::fs::remove_file(dir.join(old));
    }
    write_atomic(&dir.join(format!("cover.{ext}")), bytes)
}

// ---------------------------------------------------------------------------
// EPUB-Cover
// ---------------------------------------------------------------------------

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=");
    let start = tag.find(&needle)? + needle.len();
    let quote = tag[start..].chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &tag[start + 1..];
    rest.find(quote).map(|end| &rest[..end])
}

/// Pfad des Coverbilds im Archiv aus dem OPF: EPUB 3 `properties="cover-image"`,
/// sonst EPUB 2 `<meta name="cover" content="id">`.
pub fn epub_cover_href(opf: &str) -> Option<String> {
    let items: Vec<&str> = opf
        .split('<')
        .filter(|t| t.starts_with("item ") || t.starts_with("opf:item "))
        .collect();
    if let Some(item) = items.iter().find(|t| {
        attr(t, "properties").is_some_and(|p| p.split_whitespace().any(|p| p == "cover-image"))
    }) {
        return attr(item, "href").map(str::to_string);
    }
    let cover_id = opf
        .split('<')
        .filter(|t| t.starts_with("meta ") || t.starts_with("opf:meta "))
        .find(|t| attr(t, "name") == Some("cover"))
        .and_then(|t| attr(t, "content"))?;
    items
        .iter()
        .find(|t| attr(t, "id") == Some(cover_id))
        .and_then(|t| attr(t, "href"))
        .map(str::to_string)
}

fn read_zip_entry<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
    max: usize,
) -> Option<Vec<u8>> {
    let entry = archive.by_name(name).ok()?;
    if entry.size() as usize > max {
        return None;
    }
    let mut buf = Vec::new();
    entry.take(max as u64).read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn epub_cover(path: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("kein EPUB (zip): {e}"))?;
    let container = read_zip_entry(&mut archive, "META-INF/container.xml", 64 * 1024)
        .ok_or("EPUB ohne container.xml")?;
    let container = String::from_utf8_lossy(&container);
    let opf_path = container
        .split('<')
        .find(|t| t.starts_with("rootfile "))
        .and_then(|t| attr(t, "full-path"))
        .ok_or("EPUB ohne OPF")?
        .to_string();
    let opf = read_zip_entry(&mut archive, &opf_path, 2 * 1024 * 1024).ok_or("OPF unlesbar")?;
    let href =
        epub_cover_href(&String::from_utf8_lossy(&opf)).ok_or("Die EPUB nennt kein Cover.")?;
    let base = opf_path.rsplit_once('/').map(|(b, _)| b).unwrap_or("");
    let joined = if base.is_empty() {
        href.clone()
    } else {
        format!("{base}/{href}")
    };
    // `../` im href auflösen, ohne das Archiv zu verlassen.
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            p => parts.push(p),
        }
    }
    let name = parts.join("/");
    let name = percent_decode(&name);
    read_zip_entry(&mut archive, &name, MAX_COVER_BYTES)
        .ok_or_else(|| "Coverbild fehlt in der EPUB.".into())
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------
// Fortschritt
// ---------------------------------------------------------------------------

fn progress_path(root: &Path) -> PathBuf {
    root.join("fortschritt.json")
}

/// Gespeicherten Fortschritt lesen. Fehlt die Datei, ist er leer. Ist sie
/// unlesbar, wird sie als `fortschritt.json.defekt-<ms>` beiseitegelegt statt
/// beim nächsten Sichern überschrieben – so bleibt der alte Stand rettbar.
fn load_progress(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let path = progress_path(root);
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(format!("Fortschritt nicht lesbar: {e}")),
    };
    match serde_json::from_str(&raw) {
        Ok(map) => Ok(map),
        Err(e) => {
            let aside = root.join(format!("fortschritt.json.defekt-{}", now_ms() as i64));
            std::fs::rename(&path, &aside).map_err(|r| {
                format!("Fortschritt beschädigt ({e}), Sichern fehlgeschlagen: {r}")
            })?;
            log::warn!("fortschritt.json beschädigt ({e}), beiseitegelegt");
            Ok(BTreeMap::new())
        }
    }
}

/// Lesegrenze des Buch-Gesprächs (lva#309): `frontier` in einem Fortschritts-
/// Datensatz (`progress.*`) steigt nur. Hat der gespeicherte Datensatz eine
/// höhere Grenze als der neue (oder der neue keine), bleibt die höhere. Alles
/// andere (kein Datensatz, kein JSON-Objekt, keine Grenze) bleibt unverändert,
/// der Text wird dann nicht neu serialisiert.
fn keep_frontier(key: &str, old: Option<&String>, new: String) -> String {
    if !key.starts_with("progress.") {
        return new;
    }
    let frontier = |v: &serde_json::Value| v.get("frontier").and_then(serde_json::Value::as_f64);
    let (Some(old), Ok(mut next)) = (
        old.and_then(|o| serde_json::from_str::<serde_json::Value>(o).ok()),
        serde_json::from_str::<serde_json::Value>(&new),
    ) else {
        return new;
    };
    let Some(old_frontier) = frontier(&old) else {
        return new;
    };
    if frontier(&next).is_some_and(|f| f >= old_frontier) {
        return new;
    }
    let Some(object) = next.as_object_mut() else {
        return new;
    };
    object.insert("frontier".into(), old["frontier"].clone());
    serde_json::to_string(&next).unwrap_or(new)
}

/// Einträge einpflegen (`None` löscht). Ungültige Schlüssel oder übergroße
/// Werte werden verworfen statt die ganze Datei zu gefährden.
pub fn merge_progress(map: &mut BTreeMap<String, String>, entries: Vec<ProgressEntry>) {
    for entry in entries {
        if entry.key.is_empty() || entry.key.len() > MAX_PROGRESS_KEY {
            log::warn!("Fortschritts-Schlüssel ungültig, verworfen");
            continue;
        }
        match entry.value {
            Some(v) if v.len() <= MAX_PROGRESS_VALUE => {
                let v = keep_frontier(&entry.key, map.get(&entry.key), v);
                map.insert(entry.key, v);
            }
            Some(_) => log::warn!(
                "Fortschritt zu groß, verworfen ({} Zeichen Schlüssel)",
                entry.key.len()
            ),
            None => {
                map.remove(&entry.key);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Befehle
// ---------------------------------------------------------------------------

#[tauri::command]
#[specta::specta]
pub fn library_list(app: AppHandle) -> Result<Vec<LibraryBook>, String> {
    let root = library_root(&app)?;
    Ok(list_books(&root))
}

/// Anlegen (leere Kennung) oder ändern. Gibt das gespeicherte Buch zurück.
#[tauri::command]
#[specta::specta]
pub fn library_save(app: AppHandle, book: LibraryBook) -> Result<LibraryBook, String> {
    let _guard = lock();
    let mut book = book;
    if !book.id.is_empty() {
        // Speichern ändert den Ton nie (lva#1274 B3): Angaben werden auf den
        // aktuellen, streng gelesenen Stand angewendet; Dateien, Reihenfolge,
        // Aufträge und Basis kommen aus dem gespeicherten Buch.
        let root = library_root(&app)?;
        let dir = book_dir(&root, &book.id)?;
        match read_book_strict(&dir) {
            Ok(stored) => keep_stored_audio(&stored, &mut book),
            Err(e) if e == "book_not_found" => {}
            Err(_) => {
                return Err("Die Buchdaten sind gerade nicht lesbar; nichts gespeichert.".into())
            }
        }
    }
    save_locked(app, book)
}

/// Ton von `stored` in `incoming` übernehmen; aus `incoming` bleiben nur Angaben
/// (Erzähler, Zeitachse, Transkriptseite, Teiltitel und Dauern je Datei).
fn keep_stored_audio(stored: &LibraryBook, incoming: &mut LibraryBook) {
    incoming.audio = keep_audio(stored.audio.as_ref(), incoming.audio.take());
    for e in incoming.editions.iter_mut() {
        let kept = stored.editions.iter().find(|s| s.id == e.id);
        e.audio = keep_audio(kept.and_then(|s| s.audio.as_ref()), e.audio.take());
    }
}

fn keep_audio(stored: Option<&AudioVersion>, incoming: Option<AudioVersion>) -> Option<AudioVersion> {
    let mut out = stored?.clone();
    let Some(inc) = incoming else {
        return Some(out);
    };
    out.narrator = inc.narrator;
    out.sync = inc.sync;
    out.transcript_page_id = inc.transcript_page_id;
    if out.file == inc.file {
        out.duration_ms = inc.duration_ms.or(out.duration_ms);
    }
    for t in out.tracks.iter_mut() {
        if let Some(i) = inc.tracks.iter().find(|i| i.file == t.file) {
            t.title = i.title.clone();
            t.duration_ms = i.duration_ms.or(t.duration_ms);
        }
    }
    Some(out)
}

/// Der Aufrufer haelt die Bibliothekssperre (auch bei Hoerbuch-Uebernahme).
pub(crate) fn save_locked(app: AppHandle, book: LibraryBook) -> Result<LibraryBook, String> {
    let root = library_root(&app)?;
    let mut book = book;
    book.title = book.title.trim().to_string();
    if book.title.is_empty() {
        return Err("Ein Buch braucht einen Titel.".into());
    }
    let created = book.id.is_empty();
    if book.id.is_empty() {
        book.id = fresh_id(&root);
        if book.added_ms <= 0.0 {
            book.added_ms = now_ms();
        }
    }
    let dir = book_dir(&root, &book.id)?;
    // Ein bekanntes Buch, dessen Ordner fehlt (Papierkorb, gelöscht), entsteht
    // nicht als leerer Geist neu: sonst scheitert „Rückgängig“.
    if !dir.join("buch.json").is_file() && !created {
        return Err("Das Buch ist nicht mehr in der Bibliothek.".into());
    }
    validate_book(&book)?;
    write_book(&dir, &book)?;
    seiten_einlagern(&root, &book.id);
    read_book(&dir).ok_or_else(|| "Buch nach dem Speichern unlesbar.".into())
}

/// Neue Seiten des Buchs (Import, Transkript, Zusammenführen, Übersetzung) direkt in
/// seinen Buch-Ordner holen (lva#365 P2b-2). Best effort: scheitert es, bleibt die Seite
/// unter `projects/` und wird dort gefunden. Der Aufrufer hält die Bibliothekssperre.
pub(crate) fn seiten_einlagern(root: &Path, id: &str) {
    let Some(data) = root.parent() else {
        return;
    };
    let _pages = crate::commands::pages::lock();
    match crate::library_layout::seiten_einlagern(data, id) {
        Ok(bewegt) if !bewegt.is_empty() => {
            crate::commands::library_layout::fundortkarte_neu(data);
        }
        Ok(_) => {}
        Err(e) => {
            crate::commands::library_layout::fundortkarte_neu(data);
            log::warn!("Buch-Ordner: neue Seiten nicht eingelagert ({e})");
        }
    }
}

/// Buch aus der Bibliothek entfernen, samt Cover und importiertem Hörbuch.
/// Die Vorlesen-Seite der Textfassung bleibt (sie löscht die Oberfläche auf
/// Wunsch selbst), ebenso der Fortschritt bis zum nächsten Aufräumen.
#[tauri::command]
#[specta::specta]
pub fn library_delete(app: AppHandle, id: String) -> Result<(), String> {
    let _guard = lock();
    let root = library_root(&app)?;
    let dir = book_dir(&root, &id)?;
    if dir.exists() {
        seiten_retten(&root, &dir)?;
        // Notizen, Anhänge und Transkripte (lva#365 P3) nie endgültig löschen.
        crate::buch_dateien::ordner_retten(&dir, &id)?;
        std::fs::remove_dir_all(&dir).map_err(|e| format!("could not delete book: {e}"))?;
    }
    Ok(())
}

/// Bevor ein Buch-Ordner gelöscht, zusammengeführt oder in den Papierkorb gelegt
/// wird: seine Fassungen (Vorlesen-Seiten unter `fassungen/`, lva#365) nach
/// `projects/` zurücklegen, damit keine Bibliotheksaktion eine Seite mitnimmt.
/// Der Aufrufer hält die Bibliothekssperre; die Seitensperre kommt danach
/// (Reihenfolge wie im Geräte-Sync).
fn seiten_retten(root: &Path, dir: &Path) -> Result<(), String> {
    let Some(data) = root.parent() else {
        return Ok(());
    };
    let _pages = crate::commands::pages::lock();
    if crate::library_layout::fassungen_auslagern(data, dir)? > 0 {
        crate::commands::library_layout::fundortkarte_neu(data);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Papierkorb: Entfernen mit Rückgängig
// ---------------------------------------------------------------------------

const TRASH: &str = ".papierkorb";
const TRASH_STAMP: &str = ".entfernt";
/// So lange bleibt ein Eintrag im Papierkorb wiederherstellbar.
const TRASH_KEEP_MS: f64 = 30.0 * 24.0 * 3600.0 * 1000.0;

/// Ein Eintrag im Papierkorb.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq)]
pub struct TrashEntry {
    pub book: LibraryBook,
    /// Entfernt am (Unix-ms).
    pub removed_ms: f64,
    /// Belegter Platz des Buchordners (Bytes).
    pub bytes: f64,
}

fn dir_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_bytes(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

fn removed_ms(dir: &Path) -> Option<f64> {
    std::fs::read_to_string(dir.join(TRASH_STAMP))
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .or_else(|| {
            std::fs::metadata(dir)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as f64)
        })
}

fn trash_list_in(root: &Path) -> Vec<TrashEntry> {
    let Ok(entries) = std::fs::read_dir(root.join(TRASH)) else {
        return Vec::new();
    };
    let mut list: Vec<TrashEntry> = entries
        .flatten()
        .filter(|e| checked_id(&e.file_name().to_string_lossy()).is_ok())
        .filter_map(|e| {
            let dir = e.path();
            let book = read_book(&dir)?;
            Some(TrashEntry {
                removed_ms: removed_ms(&dir).unwrap_or(0.0),
                bytes: dir_bytes(&dir) as f64,
                book,
            })
        })
        .collect();
    list.sort_by(|a, b| b.removed_ms.total_cmp(&a.removed_ms));
    list
}

fn trash_dir(root: &Path, id: &str) -> Result<PathBuf, String> {
    Ok(root.join(TRASH).join(checked_id(id)?))
}

/// Bücher in den Papierkorb legen (ganzer Ordner, samt Hörbuch und Cover).
/// Alles oder nichts: scheitert eines, kommen die schon verschobenen zurück.
fn trash_in(root: &Path, ids: &[String]) -> Result<(), String> {
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let locks = book_locks(&refs);
    let _book_guards: Vec<_> = locks
        .iter()
        .map(|l| l.lock().unwrap_or_else(|e| e.into_inner()))
        .collect();
    let _guard = lock();
    trash_locked(root, ids, true)
}

/// Löschkaskade (lva#365 P2b-2): mit `kaskade` gehen die Fassungen des Buchs (Seiten
/// unter `fassungen/`) mit dem Buch in den Papierkorb; Seitenliste und Sync behandeln sie
/// als „mit dem Buch entfernt“, Wiederherstellen bringt sie zurück, endgültiges Löschen
/// trägt sie aus. Ohne Kaskade (Zusammenlegen: die Seiten werden Fassungen des Ziels)
/// kommen sie vorher nach `projects/` zurück.
fn kaskade_vorbereiten(root: &Path, dir: &Path, kaskade: bool) -> Result<(), String> {
    let Some(data) = root.parent() else {
        return Ok(());
    };
    if !kaskade {
        return seiten_retten(root, dir);
    }
    crate::library_layout::buch_ordner_bewegbar(data)
}

/// Nach jeder Bewegung von Buch-Ordnern samt Fassungen: Fundortkarte neu.
fn karte_neu(root: &Path) {
    let _pages = crate::commands::pages::lock();
    if let Some(data) = root.parent() {
        crate::commands::library_layout::fundortkarte_neu(data);
    }
}

/// Wie [`trash_in`], die Sperren hält der Aufrufer (Zusammenlegen: ohne Kaskade).
fn trash_locked(root: &Path, ids: &[String], kaskade: bool) -> Result<(), String> {
    // Mit Kaskade wandern Seiten: Leser sollen keinen halben Stand sehen
    // (Sperrreihenfolge: Bibliothek vor Seiten).
    let _pages = kaskade.then(crate::commands::pages::lock);
    std::fs::create_dir_all(root.join(TRASH)).map_err(|e| e.to_string())?;
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let undo = |moved: &[(PathBuf, PathBuf)]| {
        for (from, to) in moved.iter().rev() {
            let _ = std::fs::rename(to, from);
        }
    };
    for id in ids {
        let dir = book_dir(root, id)?;
        if !dir.is_dir() {
            continue;
        }
        let to = trash_dir(root, id)?;
        // Ein älterer Papierkorb-Eintrag desselben Buchs wird nie ersetzt: er bliebe
        // sonst auch für „Rückgängig“ verloren. Erst wiederherstellen oder löschen.
        if to.exists() {
            undo(&moved);
            karte_neu(root);
            return Err(format!(
                "Im Papierkorb liegt schon ein älterer Eintrag von „{id}“. Bitte ihn erst \
                 wiederherstellen oder endgültig löschen; nichts entfernt."
            ));
        }
        if let Err(e) = kaskade_vorbereiten(root, &dir, kaskade) {
            undo(&moved);
            karte_neu(root);
            return Err(e);
        }
        if let Err(e) = std::fs::rename(&dir, &to) {
            undo(&moved);
            karte_neu(root);
            return Err(format!("Entfernen fehlgeschlagen: {e}"));
        }
        let _ = std::fs::write(to.join(TRASH_STAMP), format!("{}", now_ms() as i64));
        moved.push((dir, to));
    }
    if kaskade {
        karte_neu(root);
    }
    Ok(())
}

/// Bücher aus dem Papierkorb zurückholen. Ein Buch, dessen Kennung inzwischen
/// wieder belegt ist, bleibt im Papierkorb (Fehlermeldung nennt es).
fn restore_in(root: &Path, ids: &[String]) -> Result<Vec<LibraryBook>, String> {
    let _guard = lock();
    let _pages = crate::commands::pages::lock();
    let mut restored = Vec::new();
    let mut blocked = Vec::new();
    let mut failed = None;
    let mut gone = Vec::new();
    for id in ids {
        let Ok(from) = trash_dir(root, id) else {
            failed = Some(format!("Ungültige Kennung: {id}"));
            break;
        };
        if !from.is_dir() {
            continue;
        }
        let to = book_dir(root, id)?;
        // Belegtes Ziel: nur ein echter Ordner ohne Buchdaten (Rest eines gescheiterten
        // Imports) wird unmittelbar vor dem Zurückholen beiseitegelegt (lva#1274 B1);
        // alles andere blockiert, nichts wird verändert.
        let occupied = !matches!(
            std::fs::symlink_metadata(&to).map(|_| ()).map_err(|e| e.kind()),
            Err(std::io::ErrorKind::NotFound)
        );
        if occupied && !is_orphan_folder(&to) {
            blocked.push(id.clone());
            continue;
        }
        // Unlesbare Buchdaten im Papierkorb: nicht zurückholen, nichts verändern (lva#1284).
        if read_book(&from).is_none() {
            failed = Some(format!(
                "Die Buchdaten von {id} im Papierkorb sind nicht lesbar; nichts zurückgeholt."
            ));
            break;
        }
        // Unterbrochene endgültige Löschung: erst abschließen, nie ein halb
        // gelöschtes Buch zurückholen.
        let offen = match crate::library_layout::loeschung_offen(&from) {
            Ok(o) => o,
            Err(e) => {
                failed = Some(e);
                break;
            }
        };
        if offen {
            if let Some(data) = root.parent() {
                if let Err(e) = crate::library_layout::buch_endgueltig_loeschen(data, &from) {
                    failed = Some(format!("Löschen von {id} nicht abschließbar: {e}"));
                    break;
                }
            }
            gone.push(id.clone());
            continue;
        }
        let aside = if occupied {
            match orphan_aside(root, &to, id) {
                Ok(a) => Some(a),
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        } else {
            None
        };
        // Nie ersetzen: taucht das Ziel inzwischen wieder auf, bricht es ab.
        if let Err(e) = crate::buch_dateien::verschieben_atomar(&from, &to) {
            let mut msg = format!("Zurückholen fehlgeschlagen: {e}");
            if let Some(a) = &aside {
                // Den beiseitegelegten Ordner zurücklegen; klappt das nicht, bleibt er
                // unter seinem Namen liegen.
                if let Err(back) = crate::buch_dateien::verschieben_atomar(a, &to) {
                    msg.push_str(&format!(
                        " (der Ordner ohne Buchdaten liegt unter {}: {back})",
                        a.display()
                    ));
                }
            }
            failed = Some(msg);
            break;
        }
        if let Some(a) = &aside {
            log::warn!("Ordner ohne Buchdaten beiseitegelegt: {}", a.display());
        }
        let _ = std::fs::remove_file(to.join(TRASH_STAMP));
        if let Some(book) = read_book(&to) {
            restored.push(book);
        }
    }
    // Die Fassungen kamen mit dem Buch zurück (Löschkaskade); auch nach einem Fehler
    // sind schon zurückgeholte Bücher wieder da.
    karte_neu(root);
    if let Some(e) = failed {
        return Err(e);
    }
    if !blocked.is_empty() {
        return Err(format!("Schon wieder vorhanden: {}", blocked.join(", ")));
    }
    if !gone.is_empty() {
        return Err(format!(
            "Endgültiges Löschen war unterbrochen und ist jetzt abgeschlossen; nicht \
             wiederherstellbar: {}",
            gone.join(", ")
        ));
    }
    Ok(restored)
}

/// Ein echter Ordner (kein Link), in dem es sicher keine `buch.json` gibt; ein
/// Prüffehler zählt nicht als „fehlt“.
fn is_orphan_folder(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_dir())
        && matches!(dir.join("buch.json").try_exists(), Ok(false))
}

/// Den verwaisten Ordner `dir` als `.verwaist-<id>-<ms>[-n]` neben die Bücher legen,
/// ohne je zu ersetzen (lva#1274 B1). Liefert den neuen Pfad.
fn orphan_aside(root: &Path, dir: &Path, id: &str) -> Result<PathBuf, String> {
    let stamp = now_ms() as i64;
    for n in 0..50u32 {
        let name = if n == 0 {
            format!(".verwaist-{id}-{stamp}")
        } else {
            format!(".verwaist-{id}-{stamp}-{n}")
        };
        let aside = root.join(name);
        match crate::buch_dateien::verschieben_atomar(dir, &aside) {
            Ok(()) => return Ok(aside),
            Err(crate::buch_dateien::AtomarFehler::Belegt) => continue,
            Err(e) => return Err(format!("Ordner ohne Buchdaten nicht beiseitelegbar: {e}")),
        }
    }
    Err("Ordner ohne Buchdaten nicht beiseitelegbar: kein freier Name".into())
}

/// Endgültig löschen: die genannten Bücher, ohne Angabe alles, was länger
/// als [`TRASH_KEEP_MS`] im Papierkorb liegt.
fn purge_in(root: &Path, ids: Option<&[String]>) -> Result<(), String> {
    let _guard = lock();
    let trash = root.join(TRASH);
    // Löschkaskade: die Fassungen gehen mit, ihre Seiten verlassen den Index; der Sync
    // meldet sie danach als gelöscht.
    let endgueltig = |dir: &Path| -> Result<(), String> {
        let Some(data) = root.parent() else {
            return std::fs::remove_dir_all(dir).map_err(|e| format!("could not delete book: {e}"));
        };
        let _pages = crate::commands::pages::lock();
        crate::library_layout::buch_endgueltig_loeschen(data, dir)
            .map(|_| ())
            .map_err(|e| format!("could not delete book: {e}"))
    };
    match ids {
        Some(ids) => {
            for id in ids {
                // Auch ohne Ordner: eine unterbrochene Löschung (Absicht) abschließen.
                endgueltig(&trash_dir(root, id)?)?;
            }
        }
        None => {
            let Ok(entries) = std::fs::read_dir(&trash) else {
                return Ok(());
            };
            let now = now_ms();
            // Nur Buch-Einträge; Löschabsichten u. ä. gehören nicht dazu.
            for entry in entries
                .flatten()
                .filter(|e| checked_id(&e.file_name().to_string_lossy()).is_ok())
            {
                // Ohne Stempel zählt die Änderungszeit des Ordners (das
                // Verschieben setzt sie), nie „uralt“.
                let stamp = removed_ms(&entry.path()).unwrap_or(now);
                if now - stamp > TRASH_KEEP_MS {
                    if let Err(e) = endgueltig(&entry.path()) {
                        log::warn!("Papierkorb: alter Eintrag nicht gelöscht ({e})");
                    }
                }
            }
        }
    }
    Ok(())
}

/// Bücher in den Papierkorb legen; die Oberfläche bietet „Rückgängig“ an und
/// löscht danach mit [`library_purge`] endgültig.
#[tauri::command]
#[specta::specta]
pub fn library_trash(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    let root = library_root(&app)?;
    trash_in(&root, &ids)
}

/// Inhalt des Papierkorbs, zuletzt entfernte zuerst.
#[tauri::command]
#[specta::specta]
pub fn library_trash_list(app: AppHandle) -> Result<Vec<TrashEntry>, String> {
    let root = library_root(&app)?;
    Ok(trash_list_in(&root))
}

/// Belegter Platz je Buch (Bytes), für die Rückfrage vor dem Löschen.
#[tauri::command]
#[specta::specta]
pub fn library_sizes(app: AppHandle, ids: Vec<String>) -> Result<Vec<f64>, String> {
    let root = library_root(&app)?;
    ids.iter()
        .map(|id| Ok(dir_bytes(&book_dir(&root, id)?) as f64))
        .collect()
}

#[tauri::command]
#[specta::specta]
pub fn library_restore(app: AppHandle, ids: Vec<String>) -> Result<Vec<LibraryBook>, String> {
    let root = library_root(&app)?;
    restore_in(&root, &ids)
}

/// Endgültig löschen (`ids`), ohne Angabe nur, was länger als 30 Tage im
/// Papierkorb liegt.
#[tauri::command]
#[specta::specta]
pub fn library_purge(app: AppHandle, ids: Option<Vec<String>>) -> Result<(), String> {
    let root = library_root(&app)?;
    purge_in(&root, ids.as_deref())
}

// ---------------------------------------------------------------------------
// Sprachfassungen (lva#344)
// ---------------------------------------------------------------------------

/// Bücher als Sprachfassungen in `target_id` übernehmen (Quellen → Papierkorb).
#[tauri::command]
#[specta::specta]
pub fn library_join_editions(
    app: AppHandle,
    target_id: String,
    source_ids: Vec<String>,
) -> Result<LibraryBook, String> {
    let root = library_root(&app)?;
    editions::join_in(&root, &target_id, &source_ids)
}

/// Sprachfassung als eigenes Buch abtrennen. Liefert [verbleibend, neu].
#[tauri::command]
#[specta::specta]
pub fn library_split_edition(
    app: AppHandle,
    id: String,
    edition_id: String,
    new_primary: Option<String>,
) -> Result<Vec<LibraryBook>, String> {
    let root = library_root(&app)?;
    let (kept, fresh) = editions::split_in(&root, &id, &edition_id, new_primary.as_deref())?;
    Ok(vec![kept, fresh])
}

/// Sprachfassung löschen (Grabstein, Dateien 30 Tage im Papierkorb).
#[tauri::command]
#[specta::specta]
pub fn library_remove_edition(
    app: AppHandle,
    id: String,
    edition_id: String,
    new_primary: Option<String>,
) -> Result<LibraryBook, String> {
    let root = library_root(&app)?;
    editions::remove_in(&root, &id, &edition_id, new_primary.as_deref())
}

/// Gelöschte Sprachfassung zurückholen (neue Kennung `<alt>_r`).
#[tauri::command]
#[specta::specta]
pub fn library_restore_edition(
    app: AppHandle,
    id: String,
    edition_id: String,
    device: String,
) -> Result<LibraryBook, String> {
    let root = library_root(&app)?;
    editions::restore_in(&root, &id, &edition_id, &device)
}

#[tauri::command]
#[specta::specta]
pub fn library_set_primary_edition(
    app: AppHandle,
    id: String,
    edition_id: String,
    device: String,
) -> Result<LibraryBook, String> {
    let root = library_root(&app)?;
    editions::set_primary_in(&root, &id, &edition_id, &device)
}

/// Auswahl setzen (Sprachwechsel). Die Oberfläche schreibt vorher die
/// Zielstelle in den Fortschritt der Zielfassung, mit demselben Zeitstempel.
#[tauri::command]
#[specta::specta]
pub fn library_set_reading(
    app: AppHandle,
    id: String,
    reading: ReadingState,
) -> Result<LibraryBook, String> {
    let root = library_root(&app)?;
    editions::update_in(&root, &id, |b| editions::set_reading(b, reading))
}

/// Kapitelzuordnung zweier Fassungen setzen (ganze Gruppenliste).
#[tauri::command]
#[specta::specta]
pub fn library_set_alignment(
    app: AppHandle,
    id: String,
    alignment: Alignment,
) -> Result<LibraryBook, String> {
    let root = library_root(&app)?;
    editions::update_in(&root, &id, |b| editions::set_alignment(b, alignment))
}

/// Vermutliche Sprachfassungen in der Bibliothek (nie automatisch zusammenlegen).
#[tauri::command]
#[specta::specta]
pub fn library_language_pairs(app: AppHandle) -> Result<Vec<LanguagePair>, String> {
    let root = library_root(&app)?;
    Ok(editions::language_pairs(&list_books(&root)))
}

/// Gibt es das Werk schon? Dann soll die neue Fassung angehängt werden.
#[tauri::command]
#[specta::specta]
pub fn library_find_duplicate(
    app: AppHandle,
    title: String,
    authors: Vec<String>,
    isbn: Option<String>,
) -> Result<Option<LibraryBook>, String> {
    let root = library_root(&app)?;
    Ok(list_books(&root)
        .into_iter()
        .find(|b| same_work(&title, &authors, isbn.as_deref(), b)))
}

/// Ausgaben bei Open Library suchen: per ISBN oder per Titel und Autor.
#[tauri::command]
#[specta::specta]
pub async fn library_metadata_search(
    title: String,
    author: String,
    isbn: Option<String>,
) -> Result<Vec<MetadataCandidate>, String> {
    open_library_search(&title, &author, isbn.as_deref(), 8, 6).await
}

/// `search.json` abfragen: `fetch` Treffer holen, höchstens `keep` behalten.
async fn open_library_search(
    title: &str,
    author: &str,
    isbn: Option<&str>,
    fetch: usize,
    keep: usize,
) -> Result<Vec<MetadataCandidate>, String> {
    const FIELDS: &str = "key,title,subtitle,author_name,first_publish_year,publisher,isbn,cover_i,language,number_of_pages_median";
    let mut query: Vec<(&str, String)> =
        vec![("fields", FIELDS.into()), ("limit", fetch.to_string())];
    match isbn.and_then(crate::isbn::normalize_isbn) {
        Some(isbn) => query.push(("isbn", isbn)),
        None => {
            let title = title.trim();
            if title.is_empty() {
                return Ok(Vec::new());
            }
            query.push(("title", title.chars().take(200).collect()));
            let author = author.trim();
            if !author.is_empty() {
                query.push(("author", author.chars().take(120).collect()));
            }
        }
    }
    let response = http(OPEN_LIBRARY_SEARCH)
        .await?
        .get(OPEN_LIBRARY_SEARCH)
        .query(&query)
        .send()
        .await
        .map_err(|e| {
            log::warn!("Bibliothek: Open Library nicht erreichbar: {e}");
            OFFLINE.to_string()
        })?;
    if !response.status().is_success() {
        return Err(format!("Open Library antwortete mit {}", response.status()));
    }
    parse_search(&response.text().await.map_err(|e| e.to_string())?, keep)
}

/// Klappentext eines Werks (`/works/OL…W`).
#[tauri::command]
#[specta::specta]
pub async fn library_description(work_key: String) -> Result<Option<String>, String> {
    let valid = work_key
        .strip_prefix("/works/OL")
        .and_then(|r| r.strip_suffix('W'))
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    if !valid {
        return Err("Ungültiger Werk-Schlüssel.".into());
    }
    let work_url = format!("https://openlibrary.org{work_key}.json");
    let response = http(&work_url)
        .await?
        .get(&work_url)
        .send()
        .await
        .map_err(|_| OFFLINE.to_string())?;
    if !response.status().is_success() {
        return Ok(None);
    }
    Ok(parse_description(
        &response.text().await.map_err(|e| e.to_string())?,
    ))
}

/// Cover aus Open Library laden (per Cover-Kennung oder ISBN) und ablegen.
#[tauri::command]
#[specta::specta]
pub async fn library_cover_fetch(
    app: AppHandle,
    id: String,
    cover_id: Option<i64>,
    isbn: Option<String>,
) -> Result<LibraryBook, String> {
    let root = library_root(&app)?;
    let dir = book_dir(&root, &id)?;
    let url = match (
        cover_id.filter(|c| *c > 0),
        isbn.as_deref().and_then(crate::isbn::normalize_isbn),
    ) {
        (Some(c), _) => format!("{OPEN_LIBRARY_COVERS}/id/{c}-L.jpg"),
        (None, Some(i)) => format!("{OPEN_LIBRARY_COVERS}/isbn/{i}-L.jpg?default=false"),
        _ => return Err("Ohne Cover-Kennung oder ISBN lässt sich kein Cover laden.".into()),
    };
    let response = http(&url)
        .await?
        .get(&url)
        .send()
        .await
        .map_err(|_| OFFLINE.to_string())?;
    if !response.status().is_success() {
        return Err("Für diese Ausgabe gibt es kein Cover.".into());
    }
    if response
        .content_length()
        .is_some_and(|n| n > MAX_COVER_BYTES as u64)
    {
        return Err("Das Cover ist zu groß.".into());
    }
    let mut response = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len() + chunk.len() > MAX_COVER_BYTES {
            return Err("Das Cover ist zu groß.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let _guard = lock();
    let mut book = read_book(&dir).ok_or("Buch nicht gefunden.")?;
    store_cover(&dir, &bytes)?;
    book.cover_source = "openlibrary".into();
    write_book(&dir, &book)?;
    read_book(&dir).ok_or_else(|| "Buch unlesbar.".into())
}

/// Cover aus einer Bilddatei oder dem Coverbild einer EPUB übernehmen.
#[tauri::command]
#[specta::specta]
pub async fn library_cover_from_file(
    app: AppHandle,
    id: String,
    path: String,
) -> Result<LibraryBook, String> {
    let root = library_root(&app)?;
    let dir = book_dir(&root, &id)?;
    let source = PathBuf::from(&path);
    let is_epub = source
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("epub"));
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        if is_epub {
            epub_cover(&source)
        } else {
            let meta = std::fs::metadata(&source).map_err(|e| e.to_string())?;
            if meta.len() as usize > MAX_COVER_BYTES {
                return Err("Das Bild ist zu groß für ein Cover (höchstens 8 MB).".into());
            }
            std::fs::read(&source).map_err(|e| e.to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())??;
    let _guard = lock();
    let mut book = read_book(&dir).ok_or("Buch nicht gefunden.")?;
    store_cover(&dir, &bytes)?;
    book.cover_source = if is_epub { "epub" } else { "file" }.into();
    write_book(&dir, &book)?;
    read_book(&dir).ok_or_else(|| "Buch unlesbar.".into())
}

/// Eigenes Cover entfernen: die Oberfläche zeichnet wieder das generierte.
#[tauri::command]
#[specta::specta]
pub fn library_cover_clear(app: AppHandle, id: String) -> Result<LibraryBook, String> {
    let _guard = lock();
    let root = library_root(&app)?;
    let dir = book_dir(&root, &id)?;
    let mut book = read_book(&dir).ok_or("Buch nicht gefunden.")?;
    for old in ["cover.jpg", "cover.png", "cover.webp"] {
        let _ = std::fs::remove_file(dir.join(old));
    }
    book.cover_source = generated();
    write_book(&dir, &book)?;
    read_book(&dir).ok_or_else(|| "Buch unlesbar.".into())
}

/// Ein Cover-Vorschlag für die Auswahl „Cover ändern“.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq)]
pub struct CoverCandidate {
    /// `audio` (in der Hördatei eingebettet) oder `openlibrary`.
    pub source: String,
    /// Open-Library-Cover-Kennung.
    pub cover_id: Option<i64>,
    pub isbn: Option<String>,
    /// Vorschau: Web-Adresse (Open Library) oder lokaler Pfad.
    pub preview: String,
    /// Kurz: Titel, Jahr, Verlag der Ausgabe.
    pub label: String,
}

/// Höchstens so viele Open-Library-Vorschläge.
const MAX_COVER_CANDIDATES: usize = 16;
/// Name der zwischengelegten Vorschau des eingebetteten Covers.
const AUDIO_PREVIEW: &str = "vorschau-hoerbuch";

/// Eingebettetes Cover aus den ersten Teilen des Hörbuchs (MP3, M4B, FLAC).
fn audio_cover_of(book: &LibraryBook) -> Option<Vec<u8>> {
    book.audio_paths
        .iter()
        .filter(|p| !p.is_empty())
        .take(3)
        .filter_map(|p| crate::cover_art::embedded_cover(Path::new(p)))
        // Was `store_cover` ablehnen würde, gar nicht erst anbieten.
        .find(|b| b.len() <= MAX_COVER_BYTES)
}

/// Vorschauen des eingebetteten Covers im Buchordner entfernen.
fn clear_audio_previews(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(AUDIO_PREVIEW)
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Ausgaben eines Werks (`/works/OL…W/editions.json`) als Cover-Vorschläge.
pub fn parse_edition_covers(body: &str) -> Vec<CoverCandidate> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let entries = value["entries"].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .filter_map(|e| {
            let cover = e["covers"]
                .as_array()?
                .iter()
                .filter_map(serde_json::Value::as_i64)
                .find(|c| *c > 0)?;
            let label = [
                e["title"].as_str().map(str::to_string),
                e["publish_date"].as_str().map(str::to_string),
                e["publishers"][0].as_str().map(str::to_string),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let isbn = e["isbn_13"][0]
                .as_str()
                .or_else(|| e["isbn_10"][0].as_str())
                .map(str::to_string);
            Some(CoverCandidate {
                source: "openlibrary".into(),
                cover_id: Some(cover),
                isbn,
                preview: format!("{OPEN_LIBRARY_COVERS}/id/{cover}-M.jpg"),
                label,
            })
        })
        .collect()
}

/// Gleiche Cover-Kennung nur einmal, höchstens [`MAX_COVER_CANDIDATES`].
pub fn dedupe_covers(list: Vec<CoverCandidate>) -> Vec<CoverCandidate> {
    let mut seen = std::collections::HashSet::new();
    list.into_iter()
        .filter(|c| c.source != "openlibrary" || c.cover_id.is_some_and(|id| seen.insert(id)))
        .take(MAX_COVER_CANDIDATES + 1)
        .collect()
}

/// Cover-Vorschläge: lokal das in die Hördatei eingebettete Bild; mit
/// `online` zusätzlich die Cover passender Ausgaben aus Open Library
/// (hinaus gehen nur ISBN bzw. Titel und Autor).
#[tauri::command]
#[specta::specta]
pub async fn library_cover_candidates(
    app: AppHandle,
    id: String,
    online: bool,
) -> Result<Vec<CoverCandidate>, String> {
    let root = library_root(&app)?;
    let dir = book_dir(&root, &id)?;
    let book = read_book(&dir).ok_or("Buch nicht gefunden.")?;
    let mut out = Vec::new();
    let probe = book.clone();
    let audio = tauri::async_runtime::spawn_blocking(move || audio_cover_of(&probe))
        .await
        .map_err(|e| e.to_string())?;
    if let Some(bytes) = audio {
        if let Some(ext) = image_ext(&bytes) {
            // Eigener Name je Aufruf: eine noch angezeigte ältere Vorschau
            // (unter Windows evtl. gesperrt) steht dem Schreiben nicht im Weg.
            let _guard = lock();
            clear_audio_previews(&dir);
            let path = dir.join(format!("{AUDIO_PREVIEW}-{}.{ext}", now_ms() as i64));
            if write_atomic(&path, &bytes).is_ok() {
                out.push(CoverCandidate {
                    source: "audio".into(),
                    cover_id: None,
                    isbn: None,
                    preview: path.to_string_lossy().into_owned(),
                    label: String::new(),
                });
            }
        }
    }
    if !online {
        return Ok(out);
    }
    let author = book.authors.join(" ");
    let mut hits = Vec::new();
    if let Some(isbn) = book.isbn.as_deref().and_then(crate::isbn::normalize_isbn) {
        // Scheitert die ISBN-Suche, hilft die Titelsuche trotzdem weiter.
        hits.extend(
            open_library_search(&book.title, &author, Some(&isbn), 8, 8)
                .await
                .unwrap_or_default(),
        );
    }
    hits.extend(open_library_search(&book.title, &author, None, 20, 20).await?);
    let label_of = |c: &MetadataCandidate| {
        [
            Some(c.title.clone()),
            c.first_publish_year.map(|y| y.to_string()),
            c.publisher.clone(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    };
    out.extend(hits.iter().filter_map(|c| {
        let cover = c.cover_id?;
        Some(CoverCandidate {
            source: "openlibrary".into(),
            cover_id: Some(cover),
            isbn: c.isbn.clone(),
            preview: format!("{OPEN_LIBRARY_COVERS}/id/{cover}-M.jpg"),
            label: label_of(c),
        })
    }));
    // Weitere Ausgaben des besten Treffers: dort liegen die meisten Cover.
    if let Some(work) = hits.iter().find_map(|c| c.work_key.clone()) {
        let url = format!("https://openlibrary.org{work}/editions.json");
        if let Ok(response) = http(&url)
            .await?
            .get(&url)
            .query(&[("limit", "40")])
            .send()
            .await
        {
            if response.status().is_success() {
                if let Ok(body) = response.text().await {
                    out.extend(parse_edition_covers(&body));
                }
            }
        }
    }
    Ok(dedupe_covers(out))
}

/// Das in die Hördatei eingebettete Cover übernehmen.
#[tauri::command]
#[specta::specta]
pub async fn library_cover_from_audio(app: AppHandle, id: String) -> Result<LibraryBook, String> {
    let root = library_root(&app)?;
    let dir = book_dir(&root, &id)?;
    let book = read_book(&dir).ok_or("Buch nicht gefunden.")?;
    let bytes = tauri::async_runtime::spawn_blocking(move || audio_cover_of(&book))
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Das Hörbuch bringt kein Cover mit.")?;
    let _guard = lock();
    let mut book = read_book(&dir).ok_or("Buch nicht gefunden.")?;
    store_cover(&dir, &bytes)?;
    clear_audio_previews(&dir);
    book.cover_source = "audio".into();
    write_book(&dir, &book)?;
    read_book(&dir).ok_or_else(|| "Buch unlesbar.".into())
}

/// Dialog „Cover ändern“ geschlossen: zwischengelegte Vorschau wegräumen.
#[tauri::command]
#[specta::specta]
pub fn library_cover_preview_clear(app: AppHandle, id: String) -> Result<(), String> {
    let root = library_root(&app)?;
    let dir = book_dir(&root, &id)?;
    let _guard = lock();
    clear_audio_previews(&dir);
    Ok(())
}

/// Hörbuch in die Bibliothek kopieren und als Audiofassung eintragen. Die
/// Kopie macht das Buch unabhängig davon, ob die Quelldatei liegen bleibt.
#[tauri::command]
#[specta::specta]
pub async fn library_audio_import(
    app: AppHandle,
    id: String,
    path: String,
) -> Result<LibraryBook, String> {
    let source = PathBuf::from(&path);
    let ext = audio_ext(&source)?;
    let root = library_root(&app)?;
    tauri::async_runtime::spawn_blocking(move || import_single_core(&root, &id, &source, &ext))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
thread_local! {
    /// Test: läuft zwischen Ablage der Audiodatei und Bucheintrag.
    static AFTER_PLACE: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
}

/// Kern von [`library_audio_import`]: Buchsperre über den ganzen Import, damit
/// gleichzeitige Importe sich nicht überholen (lva#1292). Das Buch wird vor dem
/// Kopieren streng gelesen; die neue Datei liegt unter freiem Namen, und erst nach
/// dem Schreiben weichen die registrierten Teile der ersetzten Arbeitskopie.
fn import_single_core(root: &Path, id: &str, source: &Path, ext: &str) -> Result<LibraryBook, String> {
    let dir = book_dir(root, id)?;
    let locks = book_locks(&[id]);
    let _book_guards: Vec<_> = locks
        .iter()
        .map(|l| l.lock().unwrap_or_else(|e| e.into_inner()))
        .collect();
    {
        let _guard = lock();
        import_source_book(&dir)?;
    }
    let file = import_publish(source, &dir.join("audio"), ext)?;
    #[cfg(test)]
    AFTER_PLACE.with(|h| {
        if let Some(hook) = h.take() {
            hook(&dir)
        }
    });
    let _guard = lock();
    let mut book = import_target_book(&dir)?;
    let previous = book.audio.take().unwrap_or_default();
    let previous_files: Vec<String> = tracks_of(&previous).into_iter().map(|t| t.file).collect();
    // Ein Text aus dem alten Hörbuch passt nicht zum neuen.
    if book.text.as_ref().is_some_and(|t| t.origin == "transcript") {
        book.text = None;
    }
    // Eine einzelne Datei ersetzt alle Teile; die Zeitachse passt nicht mehr.
    book.audio = Some(AudioVersion {
        file: file.clone(),
        narrator: previous.narrator,
        ..Default::default()
    });
    write_book(&dir, &book)?;
    let saved = read_book(&dir).ok_or("Buch unlesbar.")?;
    import_clear_previous(&dir.join("audio"), &previous_files, &saved);
    Ok(saved)
}

/// Quelle vollständig unter einen eigenen Zwischennamen kopieren und dann unter
/// einem freien Namen `hoerbuch[_N].<ext>` ablegen, ohne je zu ersetzen (lva#1274):
/// das bisherige Hörbuch bleibt unberührt, bis das Buch auf das neue zeigt. Nach
/// einem Fehler bleibt alles liegen, auch die Zwischendatei; nichts wird nach Namen
/// gelöscht.
fn import_publish(source: &Path, audio_dir: &Path, ext: &str) -> Result<String, String> {
    use std::io::Write;
    std::fs::create_dir_all(audio_dir).map_err(|e| e.to_string())?;
    let tmp = audio_dir.join(format!(".hoerbuch-{}.part", now_ms() as i64));
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("Kopieren fehlgeschlagen: {e}"))?;
    let mut input = std::fs::File::open(source).map_err(|e| format!("Kopieren fehlgeschlagen: {e}"))?;
    std::io::copy(&mut input, &mut out)
        .and_then(|_| out.flush())
        .and_then(|()| out.sync_all())
        .map_err(|e| format!("Kopieren fehlgeschlagen: {e}"))?;
    drop(out);
    for n in 1..=50u32 {
        let name = if n == 1 {
            format!("hoerbuch.{ext}")
        } else {
            format!("hoerbuch_{n}.{ext}")
        };
        match crate::buch_dateien::verschieben_atomar(&tmp, &audio_dir.join(&name)) {
            Ok(()) => return Ok(name),
            Err(crate::buch_dateien::AtomarFehler::Belegt) => continue,
            Err(e) => return Err(format!("Hörbuch nicht ablegbar: {e}")),
        }
    }
    Err("Hörbuch nicht ablegbar: kein freier Name".into())
}

/// Die registrierten Teile `previous` der ersetzten Arbeitskopie entfernen, auf die
/// keine Fassung von `book` mehr verweist (lva#1292); nichts nach Namensmuster.
fn import_clear_previous(audio_dir: &Path, previous: &[String], book: &LibraryBook) {
    let referenced: std::collections::BTreeSet<String> = editions::all_tracks(book)
        .into_iter()
        .map(|t| t.file)
        .collect();
    for name in previous {
        let path = audio_dir.join(name);
        // Nur Audio; `hoerbuch.pdf` und Unbekanntes bleiben (lva#1284).
        if referenced.contains(name) || !plain_name(name) || audio_ext(&path).is_err() {
            continue;
        }
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Mehrere Dateien als Teile **einer** Audiofassung importieren, in der
/// gegebenen Reihenfolge (`teil_001.<ext>` …). `append` hängt hinter die
/// vorhandenen Teile, sonst ersetzen die neuen alle alten.
#[tauri::command]
#[specta::specta]
pub async fn library_audio_import_tracks(
    app: AppHandle,
    id: String,
    paths: Vec<String>,
    append: bool,
) -> Result<LibraryBook, String> {
    if paths.is_empty() {
        return Err("Keine Dateien zum Importieren.".into());
    }
    let sources: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    for source in &sources {
        audio_ext(source)?;
    }
    let root = library_root(&app)?;
    tauri::async_runtime::spawn_blocking(move || import_tracks_core(&root, &id, &sources, append))
        .await
        .map_err(|e| e.to_string())?
}

/// Bücher mit je einem Teil zu **einem** Hörbuch zusammenführen: die Teile der
/// Quellen wandern in der gegebenen Reihenfolge hinter die des Ziels, samt
/// Dauer und Transkriptions-Auftrag. Die Quellbücher verschwinden. Mit
/// `replace` ersetzen sie das vorhandene Hörbuch des Ziels (dessen Dateien
/// gehen erst nach erfolgreichem Schreiben weg, Fehler rollen alles zurück).
#[tauri::command]
#[specta::specta]
pub fn library_merge_audio(
    app: AppHandle,
    target_id: String,
    source_ids: Vec<String>,
    replace: bool,
) -> Result<LibraryBook, String> {
    let root = library_root(&app)?;
    merge_audio_in(&root, &target_id, &source_ids, replace)
}

/// Verschiebt eine Datei; über Laufwerksgrenzen kopieren (nur neu anlegen) und
/// löschen. Klappt das Löschen nach dem Kopieren nicht, bleiben beide liegen.
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Nur neu anlegen, nie ein vorhandenes Ziel überschreiben; nach einem Fehler
    // bleibt die Kopie liegen (lva#1284).
    let copy = || -> std::io::Result<()> {
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(to)?;
        std::io::copy(&mut std::fs::File::open(from)?, &mut out)?;
        Ok(())
    };
    copy().map_err(|e| format!("Verschieben fehlgeschlagen: {e}"))?;
    std::fs::remove_file(from).map_err(|e| format!("Verschieben fehlgeschlagen: {e}"))
}

fn merge_audio_in(
    root: &Path,
    target_id: &str,
    source_ids: &[String],
    replace: bool,
) -> Result<LibraryBook, String> {
    let ids: Vec<&str> = std::iter::once(target_id)
        .chain(source_ids.iter().map(String::as_str))
        .collect();
    let locks = book_locks(&ids);
    let _book_guards: Vec<_> = locks
        .iter()
        .map(|l| l.lock().unwrap_or_else(|e| e.into_inner()))
        .collect();
    let _guard = lock();
    let target_dir = book_dir(root, target_id)?;
    let mut target = read_book(&target_dir).ok_or("Zielbuch nicht gefunden.")?;
    if source_ids.is_empty() {
        return Err("Keine Quellbücher zum Zusammenführen.".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut sources = Vec::with_capacity(source_ids.len());
    for id in source_ids {
        let dir = book_dir(root, id)?;
        if id == target_id || !seen.insert(id.clone()) {
            return Err(format!("Buch doppelt oder gleich dem Ziel: {id}"));
        }
        let book = read_book(&dir).ok_or_else(|| format!("Quellbuch nicht gefunden: {id}"))?;
        if book.audio.is_none() {
            return Err(format!("\u{201e}{}\u{201c} hat kein Hörbuch.", book.title));
        }
        // Ein Transkript gehört nur zu diesem Teil; die Oberfläche fügt die
        // Transkripte vorher zu einem Text zusammen. Ein Dokument (EPUB …)
        // dagegen ginge verloren: so ein Buch ist das Ziel, nie eine Quelle.
        if book.text.as_ref().is_some_and(|t| t.origin != "transcript") {
            return Err(format!(
                "\u{201e}{}\u{201c} hat eine Textfassung und lässt sich nicht einfügen.",
                book.title
            ));
        }
        sources.push((dir, book));
    }

    // Ohne Audiofassung ist alles, was im Ordner liegt, Rest einer früheren.
    let replace = replace || target.audio.is_none();
    let target_previous: Vec<String> = target
        .audio
        .as_ref()
        .map(tracks_of)
        .unwrap_or_default()
        .into_iter()
        .map(|t| t.file)
        .collect();
    let target_audio = if replace { None } else { target.audio.take() };
    let previous_narrator = target.audio.take().and_then(|a| a.narrator);
    let target_audio_dir = target_dir.join("audio");
    std::fs::create_dir_all(&target_audio_dir).map_err(|e| e.to_string())?;
    let mut tracks = target_audio.as_ref().map(tracks_of).unwrap_or_default();
    let mut number = if replace {
        first_part_beside(&target_audio_dir, &target_previous.iter().cloned().collect())
    } else {
        next_part_number(&target_audio_dir, &tracks)
    };
    let stage = fresh_work_dir(&target_audio_dir, ".neu-", now_ms() as i64)?;
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let rollback = |moved: &[(PathBuf, PathBuf)]| {
        for (from, to) in moved.iter().rev() {
            if let Err(e) = move_file(to, from) {
                log::warn!("Zurückrollen von {} fehlgeschlagen: {e}", from.display());
            }
        }
        // Der eigene `.neu-`-Ordner bleibt nach einem Fehler liegen (lva#1284).
    };
    let mut added: Vec<AudioTrack> = Vec::new();
    for (dir, book) in &sources {
        let audio = book.audio.as_ref().expect("oben geprüft");
        for track in tracks_of(audio) {
            let from = dir.join("audio").join(&track.file);
            if !from.is_file() {
                rollback(&moved);
                return Err(format!(
                    "Die Datei \u{201e}{}\u{201c} von \u{201e}{}\u{201c} fehlt.",
                    track.file, book.title
                ));
            }
            let ext = Path::new(&track.file)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("mp3")
                .to_lowercase();
            let file = part_name(number, &ext);
            number += 1;
            let to = stage.join(&file);
            if let Err(e) = move_file(&from, &to) {
                rollback(&moved);
                return Err(e);
            }
            moved.push((from, to));
            added.push(AudioTrack {
                file,
                // Altbestand kennt den Dateinamen nicht mehr: der Buchtitel
                // (aus dem Dateinamen entstanden) ist der Teiltitel.
                title: if audio.tracks.is_empty() {
                    book.title.clone()
                } else {
                    track.title
                },
                duration_ms: track.duration_ms,
                transcript_job: track.transcript_job,
                transcript_jobs: track.transcript_jobs,
                // Gleicher Inhalt: der Fingerabdruck gilt weiter.
                basis: track.basis,
            });
        }
    }
    let files: Vec<String> = added.iter().map(|t| t.file.clone()).collect();
    tracks.extend(added);
    let previous = target_audio.unwrap_or_default();
    target.audio = Some(AudioVersion {
        file: tracks.first().map(|t| t.file.clone()).unwrap_or_default(),
        duration_ms: None,
        narrator: previous.narrator.or(previous_narrator).or_else(|| {
            sources
                .iter()
                .find_map(|(_, b)| b.audio.as_ref().and_then(|a| a.narrator.clone()))
        }),
        transcript_job: None,
        sync: previous.sync,
        transcript_page_id: previous.transcript_page_id,
        tracks,
    });
    // Ein Favorit unter den Quellen macht das zusammengeführte Buch zum Favoriten.
    target.favorite |= sources.iter().any(|(_, b)| b.favorite);
    // Ein Text aus Transkript gehört zum ersetzten Hörbuch und fällt weg.
    if replace
        && target
            .text
            .as_ref()
            .is_some_and(|t| t.origin == "transcript")
    {
        target.text = None;
    }
    let park = replace.then(|| replaced_files(&target_previous, &target));
    let warnings = match commit_staged(&target_audio_dir, &stage, &files, park.as_deref(), || {
        write_book(&target_dir, &target)
    }) {
        Ok(w) => w,
        Err(e) => {
            rollback(&moved);
            return Err(e);
        }
    };
    let _ = std::fs::remove_dir(&stage);
    for w in &warnings {
        log::warn!("{w}");
    }
    let mut leftovers = Vec::new();
    for (dir, book) in &sources {
        let entfernt = seiten_retten(root, dir)
            .and_then(|()| crate::buch_dateien::ordner_retten(dir, &book.id))
            .and_then(|()| std::fs::remove_dir_all(dir).map_err(|e| e.to_string()));
        if let Err(e) = entfernt {
            leftovers.push(format!("\u{201e}{}\u{201c}: {e}", book.title));
        }
    }
    if !leftovers.is_empty() {
        return Err(format!(
            "Zusammengeführt, aber diese Quellbücher ließen sich nicht entfernen: {}",
            leftovers.join("; ")
        ));
    }
    read_book(&target_dir).ok_or_else(|| "Buch unlesbar.".into())
}

/// Gesamter gespeicherter Fortschritt (Schlüssel → JSON-Text).
#[tauri::command]
#[specta::specta]
pub fn library_progress_load(app: AppHandle) -> Result<BTreeMap<String, String>, String> {
    let root = library_root(&app)?;
    let _guard = lock();
    load_progress(&root)
}

/// Fortschritt sichern: Einträge einpflegen und die Datei atomar ersetzen.
#[tauri::command]
#[specta::specta]
pub fn library_progress_put(app: AppHandle, entries: Vec<ProgressEntry>) -> Result<(), String> {
    if entries.is_empty() {
        return Ok(());
    }
    let _guard = lock();
    let root = library_root(&app)?;
    let mut map = load_progress(&root)?;
    merge_progress(&mut map, entries);
    let json = serde_json::to_vec(&map).map_err(|e| e.to_string())?;
    write_atomic(&progress_path(&root), &json)
}

// ---------------------------------------------------------------------------
// Zugang für den Geräte-Sync (lva#210 P5, `sync/books.rs`)
// ---------------------------------------------------------------------------

/// Bibliotheks-Sperre für Lese-Ändern-Schreib-Zyklen des Syncs.
pub(crate) fn sync_lock() -> MutexGuard<'static, ()> {
    lock()
}

pub(crate) fn sync_root(app: &AppHandle) -> Result<PathBuf, String> {
    library_root(app)
}

pub(crate) fn sync_book_dir(root: &Path, id: &str) -> Result<PathBuf, String> {
    book_dir(root, id)
}

pub(crate) fn sync_read_book(dir: &Path) -> Option<LibraryBook> {
    read_book(dir)
}

pub(crate) fn sync_write_book(dir: &Path, book: &LibraryBook) -> Result<(), String> {
    validate_book(book)?;
    write_book(dir, book)
}

pub(crate) fn sync_cover_file(dir: &Path) -> Option<PathBuf> {
    cover_file(dir)
}

/// Ein Name, der im eigenen `audio/`-Ordner bleibt (kein Pfad).
pub(crate) fn sync_plain_name(name: &str) -> bool {
    plain_name(name)
}

pub(crate) fn sync_progress_load(root: &Path) -> Result<BTreeMap<String, String>, String> {
    load_progress(root)
}

pub(crate) fn sync_progress_store(
    root: &Path,
    map: &BTreeMap<String, String>,
) -> Result<(), String> {
    let json = serde_json::to_vec(map).map_err(|e| e.to_string())?;
    write_atomic(&progress_path(root), &json)
}

pub(crate) const SYNC_MAX_PROGRESS_KEY: usize = MAX_PROGRESS_KEY;
pub(crate) const SYNC_MAX_PROGRESS_VALUE: usize = MAX_PROGRESS_VALUE;

#[cfg(test)]
mod tests {
    use super::*;

    fn import_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lva-hotfix-import-{tag}-{}-{}",
            std::process::id(),
            now_ms() as u64
        ));
        std::fs::create_dir_all(dir.join("audio")).unwrap();
        std::fs::write(dir.join("audio").join("hoerbuch.mp3"), b"synthetisch").unwrap();
        dir
    }

    #[test]
    fn import_never_deletes_a_book_whose_data_is_missing() {
        let dir = import_dir("fehlt");
        let err = import_target_book(&dir).unwrap_err();
        assert!(err.contains("Bucheintrag fehlgeschlagen"), "{err}");
        assert!(err.contains("nicht gefunden"), "{err}");
        assert!(
            dir.join("audio").join("hoerbuch.mp3").is_file(),
            "Ordner bleibt"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_never_deletes_a_book_whose_data_is_unreadable() {
        let dir = import_dir("kaputt");
        std::fs::write(dir.join("buch.json"), b"{kaputt").unwrap();
        let err = import_target_book(&dir).unwrap_err();
        assert!(err.contains("nicht lesbar"), "{err}");
        assert_eq!(std::fs::read(dir.join("buch.json")).unwrap(), b"{kaputt");
        assert!(dir.join("audio").join("hoerbuch.mp3").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn import_never_deletes_a_book_on_an_access_error() {
        let dir = import_dir("zugriff");
        // Ein Link auf sich selbst: Lesen und Prüfen scheitern (ELOOP).
        std::os::unix::fs::symlink(dir.join("buch.json"), dir.join("buch.json")).unwrap();
        let err = import_target_book(&dir).unwrap_err();
        assert!(err.contains("nicht lesbar"), "{err}");
        assert!(dir.join("audio").join("hoerbuch.mp3").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_publish_never_replaces_the_previous_audiobook() {
        let dir = import_dir("ablegen");
        let audio = dir.join("audio");
        let source = dir.join("quelle.mp3");
        std::fs::write(&source, b"neu").unwrap();
        let name = import_publish(&source, &audio, "mp3").unwrap();
        assert_eq!(name, "hoerbuch_2.mp3");
        assert_eq!(std::fs::read(audio.join("hoerbuch.mp3")).unwrap(), b"synthetisch");
        assert_eq!(std::fs::read(audio.join(&name)).unwrap(), b"neu");
        let left: Vec<_> = std::fs::read_dir(&audio)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".part"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn single_import_replaces_only_registered_parts() {
        let root = import_dir("einzeln");
        let id = "book_4";
        let dir = root.join(id);
        let audio = dir.join("audio");
        std::fs::create_dir_all(&audio).unwrap();
        for name in ["teil_001.mp3", "teil_002.mp3", "teil_009.mp3", "en_001.mp3"] {
            std::fs::write(audio.join(name), name.as_bytes()).unwrap();
        }
        let mut book = LibraryBook {
            id: id.into(),
            title: "Buch".into(),
            audio: Some(AudioVersion {
                file: "teil_001.mp3".into(),
                tracks: vec![
                    AudioTrack { file: "teil_001.mp3".into(), ..Default::default() },
                    AudioTrack { file: "teil_002.mp3".into(), ..Default::default() },
                ],
                ..Default::default()
            }),
            ..Default::default()
        };
        book.editions.push(Edition {
            id: "ed_en".into(),
            lang: "en".into(),
            audio: Some(AudioVersion {
                file: "en_001.mp3".into(),
                ..Default::default()
            }),
            added_ms: 9e12,
            ..Default::default()
        });
        write_book(&dir, &book).unwrap();
        let src = root.join("neu.mp3");
        std::fs::write(&src, b"neu").unwrap();
        let saved = import_single_core(&root, id, &src, "mp3").unwrap();
        let file = saved.audio.as_ref().unwrap().file.clone();
        assert_eq!(std::fs::read(audio.join(&file)).unwrap(), b"neu");
        assert!(!audio.join("teil_001.mp3").exists());
        assert!(!audio.join("teil_002.mp3").exists());
        assert!(audio.join("teil_009.mp3").is_file(), "nicht registriert: bleibt");
        assert!(audio.join("en_001.mp3").is_file(), "andere Fassung: bleibt");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn single_import_reads_strictly_before_copying() {
        let root = import_dir("einzeln-streng");
        let id = "book_5";
        let dir = root.join(id);
        std::fs::create_dir_all(dir.join("audio")).unwrap();
        std::fs::write(dir.join("buch.json"), b"{kaputt").unwrap();
        let src = root.join("neu.mp3");
        std::fs::write(&src, b"neu").unwrap();
        let err = import_single_core(&root, id, &src, "mp3").unwrap_err();
        assert!(err.contains("nicht übernommen"), "{err}");
        assert_eq!(std::fs::read_dir(dir.join("audio")).unwrap().count(), 0);
        assert_eq!(std::fs::read(dir.join("buch.json")).unwrap(), b"{kaputt");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn import_clear_previous_keeps_referenced_and_foreign_files() {
        let dir = import_dir("aufraeumen");
        let audio = dir.join("audio");
        for name in ["hoerbuch_2.mp3", "hoerbuch_3.m4a", "teil_001.mp3", "hoerbuch_x.mp3", ".hoerbuch-1.part"] {
            std::fs::write(audio.join(name), b"x").unwrap();
        }
        let book = LibraryBook {
            id: "b".into(),
            audio: Some(AudioVersion {
                file: "hoerbuch_2.mp3".into(),
                tracks: vec![AudioTrack {
                    file: "hoerbuch_3.m4a".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        let previous = ["hoerbuch.mp3".to_string(), "hoerbuch_3.m4a".into(), "teil_001.mp3".into()];
        import_clear_previous(&audio, &previous, &book);
        assert!(!audio.join("hoerbuch.mp3").exists(), "registrierter alter Teil weicht");
        assert!(!audio.join("teil_001.mp3").exists(), "registrierter alter Teil weicht");
        for keep in ["hoerbuch_2.mp3", "hoerbuch_3.m4a", "hoerbuch_x.mp3", ".hoerbuch-1.part"] {
            assert!(audio.join(keep).exists(), "{keep} bleibt");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fresh_work_dir_never_reuses_a_foreign_folder() {
        let dir = import_dir("zwischen");
        let audio = dir.join("audio");
        std::fs::create_dir(audio.join(".neu-7")).unwrap();
        std::fs::write(audio.join(".neu-7").join("fremd.mp3"), b"fremd").unwrap();
        let own = fresh_work_dir(&audio, ".neu-", 7).unwrap();
        assert_eq!(own, audio.join(".neu-7-1"));
        assert_eq!(std::fs::read(audio.join(".neu-7").join("fremd.mp3")).unwrap(), b"fremd");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Gegenprobe: eine vorhandene Datei im Zwischenordner wird nie überschrieben.
    #[test]
    fn stage_tracks_never_overwrites_a_file_in_the_stage() {
        let dir = import_dir("zwischen-datei");
        let stage = dir.join("audio").join(".neu-1");
        std::fs::create_dir(&stage).unwrap();
        std::fs::write(stage.join("teil_001.mp3"), b"fremd").unwrap();
        let src = dir.join("quelle.mp3");
        std::fs::write(&src, b"neu").unwrap();
        let err = stage_tracks(&stage, &[src], 1).unwrap_err();
        assert!(err.contains("Kopieren fehlgeschlagen"), "{err}");
        assert_eq!(std::fs::read(stage.join("teil_001.mp3")).unwrap(), b"fremd");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_tracks_leaves_foreign_staging_and_replaces_only_its_own() {
        let root = import_dir("mehrteil");
        let id = "book_1";
        let dir = root.join(id);
        std::fs::create_dir_all(dir.join("audio")).unwrap();
        write_book(
            &dir,
            &LibraryBook {
                id: id.into(),
                title: "Buch".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let src = root.join("quelle.mp3");
        std::fs::write(&src, b"neu").unwrap();
        let book = import_tracks_core(&root, id, &[src.clone()], false).unwrap();
        let file = book.audio.as_ref().unwrap().tracks[0].file.clone();
        assert_eq!(std::fs::read(dir.join("audio").join(&file)).unwrap(), b"neu");
        let leftovers: Vec<_> = std::fs::read_dir(dir.join("audio"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with('.'))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// B1: ein Ordner ohne Buchdaten wird beiseitegelegt, das Buch kommt zurück;
    /// eine Datei unter dem Namen blockiert, nichts ändert sich.
    #[test]
    fn restore_sets_an_orphan_folder_aside_and_blocks_on_anything_else() {
        let root = import_dir("rueckholen");
        let id = "book_2";
        let trash = root.join(TRASH).join(id);
        std::fs::create_dir_all(&trash).unwrap();
        write_book(&trash, &LibraryBook { id: id.into(), title: "Zurück".into(), ..Default::default() })
            .unwrap();
        std::fs::write(root.join(id), b"datei").unwrap();
        let err = restore_in(&root, &[id.to_string()]).unwrap_err();
        assert!(err.contains(id), "{err}");
        assert_eq!(std::fs::read(root.join(id)).unwrap(), b"datei");
        assert!(trash.join("buch.json").is_file());
        std::fs::remove_file(root.join(id)).unwrap();
        std::fs::create_dir_all(root.join(id).join("audio")).unwrap();
        std::fs::write(root.join(id).join("audio").join("hoerbuch.mp3"), b"rest").unwrap();
        let restored = restore_in(&root, &[id.to_string()]).unwrap();
        assert_eq!(restored.len(), 1);
        assert_eq!(read_book(&root.join(id)).unwrap().title, "Zurück");
        let aside: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".verwaist-book_2-"))
            .collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(std::fs::read(aside[0].path().join("audio").join("hoerbuch.mp3")).unwrap(), b"rest");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Gegenprobe: unlesbare Buchdaten im Papierkorb bei freiem Ziel: abbrechen.
    #[test]
    fn restore_refuses_unreadable_trash_data_with_a_free_target() {
        let root = import_dir("rueckholen-korb-kaputt");
        let id = "book_4";
        let trash = root.join(TRASH).join(id);
        std::fs::create_dir_all(&trash).unwrap();
        std::fs::write(trash.join("buch.json"), b"{kaputt").unwrap();
        let err = restore_in(&root, &[id.to_string()]).unwrap_err();
        assert!(err.contains("nicht lesbar"), "{err}");
        assert_eq!(std::fs::read(trash.join("buch.json")).unwrap(), b"{kaputt");
        assert!(!root.join(id).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Nach erfolgreichem Einzelimport weichen nur `hoerbuch.*`, die im alten Eintrag
    /// standen; `hoerbuch.pdf`, unregistrierte und noch verwiesene bleiben.
    #[test]
    fn single_import_clears_only_previously_registered_audio() {
        let base = import_dir("einzel-alt");
        let dir = base.join("book_8");
        let audio = dir.join("audio");
        std::fs::create_dir_all(&audio).unwrap();
        std::fs::write(audio.join("hoerbuch.mp3"), b"synthetisch").unwrap();
        for name in ["hoerbuch.m4b", "hoerbuch.pdf", "hoerbuch.wav", "teil_001.mp3"] {
            std::fs::write(audio.join(name), b"x").unwrap();
        }
        write_book(
            &dir,
            &LibraryBook {
                id: "book_8".into(),
                title: "Buch".into(),
                audio: Some(AudioVersion { file: "hoerbuch.m4b".into(), ..Default::default() }),
                ..Default::default()
            },
        )
        .unwrap();
        let src = dir.join("quelle.mp3");
        std::fs::write(&src, b"neu").unwrap();
        let book = import_single_core(&base, "book_8", &src, "mp3").unwrap();
        // hoerbuch.mp3 liegt schon (unregistriert): die neue Datei kommt daneben.
        assert_eq!(book.audio.unwrap().file, "hoerbuch_2.mp3");
        assert!(!audio.join("hoerbuch.m4b").exists(), "registriert: weg");
        for kept in ["hoerbuch.pdf", "hoerbuch.wav", "teil_001.mp3"] {
            assert!(audio.join(kept).is_file(), "{kept} bleibt");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn restore_still_blocks_on_unreadable_book_data() {
        let root = import_dir("rueckholen-kaputt");
        let id = "book_3";
        let trash = root.join(TRASH).join(id);
        std::fs::create_dir_all(&trash).unwrap();
        write_book(&trash, &LibraryBook { id: id.into(), ..Default::default() }).unwrap();
        std::fs::create_dir_all(root.join(id)).unwrap();
        std::fs::write(root.join(id).join("buch.json"), b"{kaputt").unwrap();
        let err = restore_in(&root, &[id.to_string()]).unwrap_err();
        assert!(err.contains(id), "{err}");
        assert_eq!(std::fs::read(root.join(id).join("buch.json")).unwrap(), b"{kaputt");
        assert!(trash.join("buch.json").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Durchgängig über den echten Einzelimport: fehlende oder unlesbare Buchdaten
    /// nach dem Kopieren lassen Ordner, Buchdaten und Fremddateien stehen.
    #[test]
    fn single_import_end_to_end_never_deletes_on_missing_or_unreadable_data() {
        fn vanish(dir: &Path) {
            std::fs::remove_file(dir.join("buch.json")).unwrap();
        }
        fn break_it(dir: &Path) {
            std::fs::write(dir.join("buch.json"), b"{kaputt").unwrap();
        }
        for (tag, hook, expect) in [
            ("e2e-fehlt", vanish as fn(&Path), "nicht gefunden"),
            ("e2e-kaputt", break_it as fn(&Path), "nicht lesbar"),
        ] {
            let root = import_dir(tag);
            let dir = root.join("book_7");
            std::fs::create_dir_all(dir.join("audio")).unwrap();
            std::fs::write(dir.join("audio").join("hoerbuch.mp3"), b"alt").unwrap();
            write_book(&dir, &LibraryBook { id: "book_7".into(), title: "Buch".into(), ..Default::default() })
                .unwrap();
            std::fs::write(dir.join("fremd.txt"), b"fremd").unwrap();
            let src = root.join("quelle.mp3");
            std::fs::write(&src, b"neu").unwrap();
            AFTER_PLACE.with(|h| h.set(Some(hook)));
            let err = import_single_core(&root, "book_7", &src, "mp3").unwrap_err();
            assert!(err.starts_with("Neue Audiodatei abgelegt"), "{err}");
            assert!(err.contains(expect), "{err}");
            assert!(dir.join("fremd.txt").is_file(), "{tag}");
            // Das Vorhandene bleibt, die neue Datei liegt unter freiem Namen daneben.
            assert_eq!(std::fs::read(dir.join("audio").join("hoerbuch.mp3")).unwrap(), b"alt");
            assert_eq!(std::fs::read(dir.join("audio").join("hoerbuch_2.mp3")).unwrap(), b"neu");
            if tag == "e2e-kaputt" {
                assert_eq!(std::fs::read(dir.join("buch.json")).unwrap(), b"{kaputt");
            }
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// Durchgängig über den echten Mehrteilimport: scheitert eine Kopie, bleibt der
    /// Zwischenordner samt Inhalt liegen; Fremddateien und Buchdaten bleiben.
    #[test]
    fn tracks_import_end_to_end_leaves_everything_on_a_copy_error() {
        let root = import_dir("e2e-teile");
        let id = "book_6";
        let dir = root.join(id);
        std::fs::create_dir_all(dir.join("audio")).unwrap();
        write_book(&dir, &LibraryBook { id: id.into(), title: "Buch".into(), ..Default::default() }).unwrap();
        let before = std::fs::read(dir.join("buch.json")).unwrap();
        std::fs::write(dir.join("audio").join("teil_002.mp3"), b"fremd").unwrap();
        let ok = root.join("a.mp3");
        std::fs::write(&ok, b"a").unwrap();
        let missing = root.join("fehlt.mp3");
        let err = import_tracks_core(&root, id, &[ok, missing], false).unwrap_err();
        assert!(err.contains("Kopieren fehlgeschlagen"), "{err}");
        assert_eq!(std::fs::read(dir.join("audio").join("teil_002.mp3")).unwrap(), b"fremd");
        assert_eq!(std::fs::read(dir.join("buch.json")).unwrap(), before);
        let stages: Vec<_> = std::fs::read_dir(dir.join("audio"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".neu-"))
            .collect();
        assert_eq!(stages.len(), 1, "Zwischenordner bleibt liegen");
        // Der fremde teil_002 bleibt; die neuen Teile beginnen dahinter (lva#1292).
        assert_eq!(std::fs::read(stages[0].path().join("teil_003.mp3")).unwrap(), b"a");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn book(title: &str, authors: &[&str], isbn: Option<&str>) -> LibraryBook {
        LibraryBook {
            id: "book_1".into(),
            title: title.into(),
            authors: authors.iter().map(|a| a.to_string()).collect(),
            isbn: isbn.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn same_work_by_isbn_title_and_author() {
        let effi = book(
            "Effi Briest",
            &["Theodor Fontane"],
            Some("978-3-15-006961-6"),
        );
        assert!(same_work("Irgendwas", &[], Some("9783150069616"), &effi));
        assert!(same_work(
            "effi briest",
            &["Fontane, Theodor".into()],
            None,
            &effi
        ));
        assert!(same_work(
            "Effi Briest: Roman",
            &["T. Fontane".into()],
            None,
            &effi
        ));
        assert!(
            same_work("Effi Briest", &[], None, &effi),
            "ohne Autor zählt der Titel"
        );
        assert!(!same_work(
            "Effi Briest",
            &["Thomas Mann".into()],
            None,
            &effi
        ));
        assert!(!same_work(
            "Frau Jenny Treibel",
            &["Theodor Fontane".into()],
            None,
            &effi
        ));
    }

    #[test]
    fn aussprache_metadaten_ueberleben_speichern_und_altbestand_bleibt_lesbar() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = book("Synthetisches Buch", &[], None);
        assert!(b.aussprache_lexikon.is_empty());
        b.aussprache_lexikon.push(crate::managers::tts::lexikon::LexikonEintrag {
            wort: "SAP".into(), aussprache: "Es-A-Pe".into(), gross_klein: true,
        });
        write_book(dir.path(), &b).unwrap();
        assert_eq!(read_book(dir.path()).unwrap().aussprache_lexikon, b.aussprache_lexikon);
        let mut alt = serde_json::to_value(&b).unwrap();
        alt.as_object_mut().unwrap().remove("aussprache_lexikon");
        assert!(serde_json::from_value::<LibraryBook>(alt).unwrap().aussprache_lexikon.is_empty());
        b.aussprache_lexikon[0].aussprache = "<system>".into();
        assert!(validate_book(&b).is_err());
    }

    #[test]
    fn titles_fold_umlauts_articles_and_subtitles() {
        let faust = book("Faust. Der Tragödie erster Teil", &["Goethe"], None);
        assert!(same_work(
            "FAUST. DER TRAGOEDIE ERSTER TEIL",
            &[],
            None,
            &faust
        ));
        let verw = book("Die Verwandlung", &["Franz Kafka"], None);
        assert!(same_work("Verwandlung", &["Kafka".into()], None, &verw));
        assert!(same_work(
            "Die Verwandlung – Erzählung",
            &["Franz Kafka".into()],
            None,
            &verw
        ));
        let dieb = book("Diebe im Haus", &[], None);
        assert!(
            !same_work("Be im Haus", &[], None, &dieb),
            "„Diebe“ ist kein Artikel"
        );
    }

    #[test]
    fn parses_search_results() {
        let body = r#"{"numFound":2,"docs":[
          {"key":"/works/OL123W","title":"Effi Briest","author_name":["Theodor Fontane"],
           "first_publish_year":1895,"publisher":["Reclam"],"isbn":["3150069618","9783150069616"],
           "cover_i":8231856,"language":["ger"],"number_of_pages_median":336},
          {"key":"/works/OL9W","title":"  ","cover_i":-1},
          {"key":"/books/OL1M","title":"Effi","cover_i":-1}]}"#;
        let hits = parse_search(body, 6).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].isbn.as_deref(), Some("9783150069616"));
        assert_eq!(hits[0].cover_id, Some(8231856));
        assert_eq!(hits[0].work_key.as_deref(), Some("/works/OL123W"));
        assert_eq!(hits[0].pages, Some(336));
        assert_eq!(hits[1].cover_id, None);
        assert_eq!(hits[1].work_key, None);
        assert!(parse_search("kein json", 6).is_err());
    }

    #[test]
    fn parses_descriptions() {
        assert_eq!(
            parse_description(r#"{"description":"Ein Roman."}"#).as_deref(),
            Some("Ein Roman.")
        );
        assert_eq!(
            parse_description(
                r#"{"description":{"type":"/type/text","value":"Text.\n----------\nSiehe auch"}}"#
            )
            .as_deref(),
            Some("Text.")
        );
        assert_eq!(parse_description(r#"{"title":"x"}"#), None);
    }

    #[test]
    fn edition_covers_become_candidates_once() {
        let body = r#"{"entries":[
          {"title":"Rich Dad Poor Dad","publish_date":"2017","publishers":["Plata"],"covers":[-1,8231856],"isbn_13":["9781612680194"]},
          {"title":"Ohne Bild","covers":[]},
          {"title":"Gleich","covers":[8231856]},
          {"title":"Andere","covers":[123]}]}"#;
        let list = parse_edition_covers(body);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].cover_id, Some(8231856));
        assert_eq!(list[0].label, "Rich Dad Poor Dad · 2017 · Plata");
        assert_eq!(list[0].isbn.as_deref(), Some("9781612680194"));
        assert!(list[0].preview.ends_with("/id/8231856-M.jpg"));
        let mut all = vec![CoverCandidate {
            source: "audio".into(),
            cover_id: None,
            isbn: None,
            preview: "/x".into(),
            label: String::new(),
        }];
        all.extend(list);
        let unique = dedupe_covers(all);
        assert_eq!(unique.len(), 3, "Audio bleibt, doppelte Kennung fällt weg");
        assert!(parse_edition_covers("kein json").is_empty());
    }

    #[test]
    fn finds_epub_cover_in_opf() {
        let epub3 = r#"<manifest><item id="c" href="images/cover.jpg" media-type="image/jpeg" properties="cover-image"/></manifest>"#;
        assert_eq!(epub_cover_href(epub3).as_deref(), Some("images/cover.jpg"));
        let epub2 = r#"<metadata><meta name="cover" content="img1"/></metadata><manifest><item id="x" href="a.html"/><item id="img1" href="Cover%20Bild.png" media-type="image/png"/></manifest>"#;
        assert_eq!(epub_cover_href(epub2).as_deref(), Some("Cover%20Bild.png"));
        assert_eq!(percent_decode("Cover%20Bild.png"), "Cover Bild.png");
        assert_eq!(epub_cover_href("<manifest/>"), None);
    }

    #[test]
    fn covers_must_be_images() {
        let dir = std::env::temp_dir().join(format!("lv-lib-test-{}", std::process::id()));
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0];
        jpg.resize(2048, 0);
        assert!(store_cover(&dir, &jpg).is_ok());
        assert!(dir.join("cover.jpg").is_file());
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.resize(2048, 0);
        assert!(store_cover(&dir, &png).is_ok());
        assert!(!dir.join("cover.jpg").exists(), "altes Cover ersetzt");
        assert!(store_cover(&dir, &[0u8; 2048]).is_err());
        assert!(
            store_cover(&dir, &[0xFF, 0xD8, 0xFF]).is_err(),
            "Platzhalter-Bild"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_foreign_ids() {
        assert!(checked_id("book_123").is_ok());
        assert!(
            checked_id("book_1793658524370_f1cf5d").is_ok(),
            "iPhone-Kennung"
        );
        assert!(checked_id("book_1_a/b").is_err());
        assert!(checked_id("book_../x").is_err());
        assert!(checked_id("page_1").is_err());
        assert!(checked_id("book_").is_err());
    }

    #[test]
    fn progress_merge_inserts_replaces_and_deletes() {
        let mut map = BTreeMap::new();
        merge_progress(
            &mut map,
            vec![
                ProgressEntry {
                    key: "a".into(),
                    value: Some("1".into()),
                },
                ProgressEntry {
                    key: "b".into(),
                    value: Some("2".into()),
                },
                ProgressEntry {
                    key: String::new(),
                    value: Some("x".into()),
                },
                ProgressEntry {
                    key: "big".into(),
                    value: Some("x".repeat(MAX_PROGRESS_VALUE + 1)),
                },
            ],
        );
        merge_progress(
            &mut map,
            vec![
                ProgressEntry {
                    key: "a".into(),
                    value: Some("3".into()),
                },
                ProgressEntry {
                    key: "b".into(),
                    value: None,
                },
            ],
        );
        assert_eq!(map.len(), 1);
        assert_eq!(map["a"], "3");
    }

    #[test]
    fn progress_frontier_only_rises() {
        let put = |map: &mut BTreeMap<String, String>, key: &str, value: &str| {
            merge_progress(
                map,
                vec![ProgressEntry {
                    key: key.into(),
                    value: Some(value.into()),
                }],
            );
        };
        let frontier = |map: &BTreeMap<String, String>, key: &str| {
            serde_json::from_str::<serde_json::Value>(&map[key]).unwrap()["frontier"].as_f64()
        };
        let key = "progress.text:page_1:original";
        let mut map = BTreeMap::new();
        put(&mut map, key, r#"{"offset":10,"frontier":500,"updated":1}"#);
        // Zurückblättern (kleinerer Offset, kleinere Grenze) senkt die Grenze nicht.
        put(&mut map, key, r#"{"offset":2,"frontier":120,"updated":2}"#);
        assert_eq!(frontier(&map, key), Some(500.0));
        // Ein älterer Stand ohne Feld (anderes Gerät) verliert sie ebenso wenig.
        put(&mut map, key, r#"{"offset":3,"updated":3}"#);
        assert_eq!(frontier(&map, key), Some(500.0));
        // Der Rest des neuen Datensatzes gilt trotzdem.
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&map[key]).unwrap()["offset"],
            3
        );
        // Eine höhere Grenze setzt sich durch und der Text bleibt unangetastet.
        let raw = r#"{"offset":9,"frontier":900,"updated":4}"#;
        put(&mut map, key, raw);
        assert_eq!(map[key], raw);
        // Ohne alte Grenze, andere Schlüssel und Nicht-JSON bleiben wie geliefert.
        put(&mut map, "progress.text:page_2:original", r#"{"offset":1}"#);
        assert_eq!(map["progress.text:page_2:original"], r#"{"offset":1}"#);
        put(&mut map, "tts.resume.x", r#"{"frontier":5}"#);
        put(&mut map, "tts.resume.x", r#"{"frontier":1}"#);
        assert_eq!(map["tts.resume.x"], r#"{"frontier":1}"#);
        put(&mut map, key, "kein json");
        assert_eq!(map[key], "kein json");
    }

    #[test]
    fn books_roundtrip_without_display_paths() {
        let root = std::env::temp_dir().join(format!("lv-lib-rt-{}", std::process::id()));
        let dir = root.join("book_42");
        let mut b = book("Woyzeck", &["Georg Büchner"], None);
        b.id = "book_42".into();
        b.cover_path = Some("/x".into());
        b.favorite = true;
        b.audio = Some(AudioVersion {
            file: "hoerbuch.mp3".into(),
            ..Default::default()
        });
        write_book(&dir, &b).unwrap();
        let raw = std::fs::read_to_string(dir.join("buch.json")).unwrap();
        assert!(!raw.contains("cover_path\": \"/x"));
        let listed = list_books(&root);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].cover_source, "generated");
        assert_eq!(listed[0].audio_path, None, "Hörbuchdatei fehlt");
        assert!(
            raw.contains("\"favorite\": true"),
            "Favorit steht in buch.json"
        );
        assert!(listed[0].favorite);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn broken_progress_file_is_kept_aside_not_overwritten() {
        let root = std::env::temp_dir().join(format!("lv-lib-pr-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        assert!(
            load_progress(&root).unwrap().is_empty(),
            "fehlende Datei = leer"
        );
        std::fs::write(progress_path(&root), "{ kaputt").unwrap();
        assert!(load_progress(&root).unwrap().is_empty());
        let aside: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("fortschritt.json.defekt-")
            })
            .collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(
            std::fs::read_to_string(aside[0].path()).unwrap(),
            "{ kaputt"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn percent_decode_survives_multibyte_after_percent() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("x%é.jpg"), "x%é.jpg");
        assert_eq!(percent_decode("Cover%C3%A4.png"), "Coverä.png");
    }

    fn scratch(name: &str) -> PathBuf {
        // Wie in der App: `<Datenordner>/library`, je Test ein eigener Datenordner
        // (die Löschkaskade verlangt genau `<data>/library/.papierkorb/<buch>`).
        let data = std::env::temp_dir().join(format!("lv-lib-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let dir = data.join("library");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path, content: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    fn audio_book(root: &Path, id: &str, title: &str, audio: AudioVersion) -> LibraryBook {
        let mut b = book(title, &["Robert Kiyosaki"], None);
        b.id = id.into();
        b.audio = Some(audio);
        write_book(&root.join(id), &b).unwrap();
        b
    }

    fn legacy(file: &str, job: Option<&str>, ms: Option<f64>) -> AudioVersion {
        AudioVersion {
            file: file.into(),
            duration_ms: ms,
            transcript_job: job.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn legacy_audio_is_one_track() {
        let old =
            r#"{"file":"hoerbuch.m4b","duration_ms":1000.0,"narrator":null,"transcript_job":"m7"}"#;
        let audio: AudioVersion = serde_json::from_str(old).unwrap();
        assert!(audio.tracks.is_empty() && audio.sync.is_empty());
        let tracks = tracks_of(&audio);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].file, "hoerbuch.m4b");
        assert_eq!(tracks[0].title, "hoerbuch");
        assert_eq!(tracks[0].duration_ms, Some(1000.0));
        assert_eq!(tracks[0].transcript_job.as_deref(), Some("m7"));
        assert!(tracks_of(&AudioVersion::default()).is_empty());
        let multi = AudioVersion {
            file: "teil_001.mp3".into(),
            tracks: vec![AudioTrack {
                file: "teil_001.mp3".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(tracks_of(&multi), multi.tracks);
    }

    #[test]
    fn old_book_json_without_new_fields_still_reads() {
        let root = scratch("compat");
        let dir = root.join("book_9");
        touch(
            &dir.join("buch.json"),
            r#"{"id":"book_9","title":"Alt","subtitle":null,"authors":[],"language":null,"isbn":null,"publisher":null,"publish_date":null,"pages":null,"description":null,"metadata_source":null,"cover_source":"generated","text":null,"audio":{"file":"hoerbuch.mp3","duration_ms":null,"narrator":null,"transcript_job":null},"added_ms":1.0,"finished":false,"cover_path":null,"audio_path":null}"#,
        );
        touch(&dir.join("audio/hoerbuch.mp3"), "x");
        let b = read_book(&dir).unwrap();
        assert!(!b.favorite, "ohne Feld kein Favorit");
        assert_eq!(b.audio_paths.len(), 1);
        assert_eq!(
            b.audio_path.as_deref(),
            b.audio_paths.first().map(String::as_str)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_track_without_section_jobs_still_reads_and_sections_round_trip() {
        // Altbestand (lva#204) kennt `transcript_jobs` nicht.
        let old: AudioTrack = serde_json::from_str(
            r#"{"file":"teil_001.mp3","title":"T","duration_ms":null,"transcript_job":"m1"}"#,
        )
        .unwrap();
        assert!(old.transcript_jobs.is_empty());
        let sectioned = AudioTrack {
            file: "teil_001.mp3".into(),
            transcript_jobs: vec![
                TranscriptPart {
                    job: "a".into(),
                    start_ms: 0.0,
                    end_ms: Some(1_202_000.0),
                    from_ms: 0.0,
                    to_ms: Some(1_200_000.0),
                },
                TranscriptPart {
                    job: "b".into(),
                    start_ms: 1_198_000.0,
                    end_ms: None,
                    from_ms: 1_200_000.0,
                    to_ms: None,
                },
            ],
            ..Default::default()
        };
        let json = serde_json::to_string(&sectioned).unwrap();
        assert_eq!(
            serde_json::from_str::<AudioTrack>(&json).unwrap(),
            sectioned
        );
    }

    #[test]
    fn audio_names_are_checked_for_every_track() {
        let mut audio = legacy("teil_001.mp3", None, None);
        audio.tracks = vec![
            AudioTrack {
                file: "teil_001.mp3".into(),
                ..Default::default()
            },
            AudioTrack {
                file: "../x.mp3".into(),
                ..Default::default()
            },
        ];
        assert!(validate_audio_names(&audio).is_err());
        audio.tracks[1].file = "C:evil.mp3".into();
        assert!(validate_audio_names(&audio).is_err());
        audio.tracks[1].file = ".versteckt".into();
        assert!(validate_audio_names(&audio).is_err());
        audio.tracks[1].file = "teil_002.mp3".into();
        assert!(validate_audio_names(&audio).is_ok());
        assert!(validate_audio_names(&legacy("a/b.mp3", None, None)).is_err());
    }

    #[test]
    fn audible_files_are_refused_with_a_clear_message() {
        for name in ["Buch.aax", "Buch.AA", "Buch.aaxc"] {
            let err = audio_ext(Path::new(name)).unwrap_err();
            assert!(err.contains("Audible-DRM"), "{err}");
            assert!(err.contains("DRM-freie Fassung (MP3, M4B)"), "{err}");
            assert!(err.contains(name), "{err}");
        }
        assert_eq!(audio_ext(Path::new("a/B.MP3")).unwrap(), "mp3");
        assert!(audio_ext(Path::new("a.pdf"))
            .unwrap_err()
            .contains("Kein Hörbuch-Format"));
    }

    #[test]
    fn imports_numbered_parts_replaces_and_appends() {
        let root = scratch("import");
        let src = root.join("quelle");
        for n in ["b - 02", "a - 01", "c - 03"] {
            touch(&src.join(format!("{n}.mp3")), n);
        }
        let mut b = book("Ziel", &["A B"], None);
        b.id = "book_1".into();
        write_book(&root.join("book_1"), &b).unwrap();
        let audio_dir = root.join("book_1/audio");
        touch(&audio_dir.join("hoerbuch.m4b"), "alt");
        let sources = vec![
            src.join("a - 01.mp3"),
            src.join("b - 02.mp3"),
            src.join("c - 03.mp3"),
        ];
        let done = import_tracks_core(&root, "book_1", &sources, false).unwrap();
        let tracks = done.audio.unwrap().tracks;
        let files: Vec<_> = tracks.iter().map(|t| t.file.as_str()).collect();
        assert_eq!(files, ["teil_001.mp3", "teil_002.mp3", "teil_003.mp3"]);
        assert_eq!(tracks[0].title, "a - 01");
        assert_eq!(
            std::fs::read_to_string(audio_dir.join("teil_002.mp3")).unwrap(),
            "b - 02"
        );
        // Nicht registriert (das Buch hatte keine Audiofassung): bleibt liegen (lva#1292).
        assert!(audio_dir.join("hoerbuch.m4b").exists(), "unregistrierte Datei bleibt");
        let leftovers: Vec<_> = std::fs::read_dir(&audio_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
            .collect();
        assert!(leftovers.is_empty(), "Zwischenordner aufgeräumt");

        let more = import_tracks_core(&root, "book_1", &[src.join("a - 01.mp3")], true).unwrap();
        let files: Vec<_> = more
            .audio
            .unwrap()
            .tracks
            .iter()
            .map(|t| t.file.clone())
            .collect();
        assert_eq!(files.last().unwrap(), "teil_004.mp3");
        assert!(
            audio_dir.join("teil_001.mp3").is_file(),
            "Anhängen behält alles"
        );

        // Ersetzen: ein Fehler (fehlende Quelle, DRM) lässt Bestand und buch.json unberührt.
        assert!(
            import_tracks_core(&root, "book_1", &[src.join("gibt-es-nicht.mp3")], false).is_err()
        );
        assert!(audio_dir.join("teil_001.mp3").is_file());
        assert!(import_tracks_core(&root, "book_1", &[src.join("x.aax")], false).is_err());
        assert!(audio_dir.join("teil_004.mp3").is_file());
        assert_eq!(
            read_book(&root.join("book_1"))
                .unwrap()
                .audio
                .unwrap()
                .tracks
                .len(),
            4
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn replacing_keeps_old_files_when_writing_fails_and_drops_transcript_text() {
        let root = scratch("replace-fail");
        let dir = root.join("book_1/audio");
        touch(&dir.join("teil_001.mp3"), "alt1");
        touch(&dir.join("teil_002.mp3"), "alt2");
        let stage = dir.join(".neu-1");
        touch(&stage.join("teil_001.mp3"), "neu1");
        let old = ["teil_001.mp3".to_string(), "teil_002.mp3".to_string()];
        let err = commit_staged(&dir, &stage, &["teil_001.mp3".to_string()], Some(&old), || {
            Err("Schreiben kaputt".into())
        })
        .unwrap_err();
        assert!(err.contains("Schreiben kaputt"));
        assert_eq!(
            std::fs::read_to_string(dir.join("teil_001.mp3")).unwrap(),
            "alt1"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("teil_002.mp3")).unwrap(),
            "alt2"
        );
        assert_eq!(
            std::fs::read_to_string(stage.join("teil_001.mp3")).unwrap(),
            "neu1"
        );
        // Erfolg: Alte Dateien erst danach weg.
        let ok = commit_staged(&dir, &stage, &["teil_001.mp3".to_string()], Some(&old), || {
            assert!(dir.join("teil_001.mp3").is_file(), "Neue Datei liegt schon");
            Ok(())
        })
        .unwrap();
        assert!(ok.is_empty());
        assert_eq!(
            std::fs::read_to_string(dir.join("teil_001.mp3")).unwrap(),
            "neu1"
        );
        assert!(!dir.join("teil_002.mp3").exists());
        // Ohne Ersetzen wird nie überschrieben.
        touch(&stage.join("teil_001.mp3"), "dritte");
        assert!(commit_staged(
            &dir,
            &stage,
            &["teil_001.mp3".to_string()],
            None,
            || Ok(())
        )
        .is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join("teil_001.mp3")).unwrap(),
            "neu1"
        );

        // Ersetzen verwirft einen Transkript-Text, behält aber einen Dokumenttext.
        let src = root.join("q");
        touch(&src.join("n.mp3"), "n");
        for (origin, kept, id) in [("transcript", false, "book_9"), ("document", true, "book_8")] {
            let mut b = book("T", &["A B"], None);
            b.id = id.into();
            b.text = Some(TextVersion {
                page_id: "p".into(),
                origin: origin.into(),
                source_name: None,
            });
            b.audio = Some(legacy("hoerbuch.mp3", None, None));
            write_book(&root.join(id), &b).unwrap();
            touch(&root.join(id).join("audio/hoerbuch.mp3"), "x");
            let r = import_tracks_core(&root, id, &[src.join("n.mp3")], false).unwrap();
            assert_eq!(r.text.is_some(), kept, "{origin}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn merge_replace_swaps_target_audio_only_after_success() {
        let root = scratch("merge-replace");
        audio_book(
            &root,
            "book_1",
            "Ziel",
            legacy("hoerbuch.mp3", Some("m1"), None),
        );
        touch(&root.join("book_1/audio/hoerbuch.mp3"), "alt");
        audio_book(
            &root,
            "book_2",
            "Q1",
            legacy("hoerbuch.mp3", None, Some(5.0)),
        );
        touch(&root.join("book_2/audio/hoerbuch.mp3"), "q1");
        audio_book(&root, "book_3", "Q2", legacy("hoerbuch.mp3", None, None));
        // book_3: Datei fehlt -> Fehler, nichts verändert (auch Quelle 1 zurück).
        let err = merge_audio_in(&root, "book_1", &["book_2".into(), "book_3".into()], true);
        assert!(err.is_err());
        assert!(root.join("book_1/audio/hoerbuch.mp3").is_file());
        assert!(root.join("book_2/audio/hoerbuch.mp3").is_file());
        assert_eq!(
            tracks_of(&read_book(&root.join("book_1")).unwrap().audio.unwrap())[0].file,
            "hoerbuch.mp3"
        );
        touch(&root.join("book_3/audio/hoerbuch.mp3"), "q2");
        let merged =
            merge_audio_in(&root, "book_1", &["book_2".into(), "book_3".into()], true).unwrap();
        let audio = merged.audio.unwrap();
        let files: Vec<_> = audio.tracks.iter().map(|t| t.file.as_str()).collect();
        assert_eq!(files, ["teil_001.mp3", "teil_002.mp3"]);
        assert!(!root.join("book_1/audio/hoerbuch.mp3").exists());
        assert_eq!(
            audio.tracks[0].transcript_job, None,
            "Auftrag des alten Hörbuchs weg"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("book_1/audio/teil_001.mp3")).unwrap(),
            "q1"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn with_tracks_appends_after_a_legacy_file() {
        let previous = legacy("hoerbuch.mp3", Some("m1"), Some(5.0));
        let new = vec![AudioTrack {
            file: "teil_001.mp3".into(),
            ..Default::default()
        }];
        let appended = with_tracks(Some(previous.clone()), new.clone(), true);
        assert_eq!(appended.tracks.len(), 2);
        assert_eq!(appended.tracks[0].file, "hoerbuch.mp3");
        assert_eq!(appended.tracks[0].transcript_job.as_deref(), Some("m1"));
        assert_eq!(appended.file, "hoerbuch.mp3");
        let replaced = with_tracks(Some(previous), new, false);
        assert_eq!(replaced.tracks.len(), 1);
        assert_eq!(replaced.file, "teil_001.mp3");
        assert_eq!(replaced.transcript_job, None);
    }

    #[test]
    fn merge_moves_parts_in_order_and_removes_sources() {
        let root = scratch("merge");
        // Ziel: Buch mit einem Teil; Quellen: Altbestand (hoerbuch.mp3) und ein
        // Buch mit zwei Teilen und Auftrag.
        audio_book(
            &root,
            "book_1",
            "Rich Dad",
            legacy("hoerbuch.mp3", Some("m1"), Some(10.0)),
        );
        touch(&root.join("book_1/audio/hoerbuch.mp3"), "t1");
        audio_book(
            &root,
            "book_2",
            "Rich Dad Track 02",
            legacy("hoerbuch.mp3", Some("m2"), Some(20.0)),
        );
        touch(&root.join("book_2/audio/hoerbuch.mp3"), "t2");
        let multi = AudioVersion {
            file: "teil_001.mp3".into(),
            tracks: vec![
                AudioTrack {
                    file: "teil_001.mp3".into(),
                    title: "Track 03".into(),
                    duration_ms: Some(30.0),
                    transcript_job: Some("m3".into()),
                    ..Default::default()
                },
                AudioTrack {
                    file: "teil_002.m4a".into(),
                    title: "Track 04".into(),
                    duration_ms: None,
                    transcript_job: None,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        audio_book(&root, "book_3", "Rich Dad Track 03", multi);
        touch(&root.join("book_3/audio/teil_001.mp3"), "t3");
        touch(&root.join("book_3/audio/teil_002.m4a"), "t4");

        let merged = merge_audio_in(
            &root,
            "book_1",
            &["book_2".to_string(), "book_3".to_string()],
            false,
        )
        .unwrap();
        let audio = merged.audio.unwrap();
        let files: Vec<_> = audio.tracks.iter().map(|t| t.file.as_str()).collect();
        assert_eq!(
            files,
            [
                "hoerbuch.mp3",
                "teil_001.mp3",
                "teil_002.mp3",
                "teil_003.m4a"
            ]
        );
        assert_eq!(audio.file, "hoerbuch.mp3");
        let jobs: Vec<_> = audio
            .tracks
            .iter()
            .map(|t| t.transcript_job.as_deref())
            .collect();
        assert_eq!(jobs, [Some("m1"), Some("m2"), Some("m3"), None]);
        let durations: Vec<_> = audio.tracks.iter().map(|t| t.duration_ms).collect();
        assert_eq!(durations, [Some(10.0), Some(20.0), Some(30.0), None]);
        assert_eq!(
            audio.tracks[1].title, "Rich Dad Track 02",
            "Altbestand: Buchtitel"
        );
        assert_eq!(audio.tracks[3].title, "Track 04");
        assert_eq!(merged.audio_paths.len(), 4);
        assert!(merged.audio_paths.iter().all(|p| Path::new(p).is_file()));
        assert_eq!(
            std::fs::read_to_string(root.join("book_1/audio/teil_003.m4a")).unwrap(),
            "t4"
        );
        assert!(!root.join("book_2").exists() && !root.join("book_3").exists());

        // Fehlerfälle: Ziel als Quelle, doppelt, ohne Audio, fehlende Datei.
        audio_book(&root, "book_5", "X", legacy("hoerbuch.mp3", None, None));
        assert!(merge_audio_in(&root, "book_1", &["book_1".into()], false).is_err());
        assert!(
            merge_audio_in(&root, "book_1", &["book_5".into(), "book_5".into()], false).is_err()
        );
        assert!(merge_audio_in(&root, "book_1", &[], false).is_err());
        assert!(
            merge_audio_in(&root, "book_1", &["book_5".into()], false).is_err(),
            "Datei fehlt"
        );
        assert!(root.join("book_5").exists(), "Quelle bleibt bei Fehler");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn trash_restore_and_purge() {
        let root = scratch("trash");
        audio_book(&root, "book_1", "A", legacy("hoerbuch.mp3", None, None));
        touch(&root.join("book_1/audio/hoerbuch.mp3"), "a");
        audio_book(&root, "book_2", "B", legacy("hoerbuch.mp3", None, None));
        trash_in(&root, &["book_1".into(), "book_2".into()]).unwrap();
        assert!(list_books(&root).is_empty(), "Papierkorb zählt nicht mit");
        assert!(root.join(".papierkorb/book_1/audio/hoerbuch.mp3").is_file());

        let listed = trash_list_in(&root);
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().all(|e| e.removed_ms > 0.0));
        assert!(listed
            .iter()
            .any(|e| e.book.id == "book_1" && e.bytes >= 1.0));
        let back = restore_in(&root, &["book_1".into()]).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(list_books(&root).len(), 1);
        assert!(!root.join("book_1/.entfernt").exists());

        // Ohne Angabe bleiben frische Einträge liegen, alte fallen weg.
        purge_in(&root, None).unwrap();
        assert!(root.join(".papierkorb/book_2").exists());
        std::fs::write(root.join(".papierkorb/book_2/.entfernt"), "0").unwrap();
        purge_in(&root, None).unwrap();
        assert!(!root.join(".papierkorb/book_2").exists());

        trash_in(&root, &["book_1".into()]).unwrap();
        // Gleiche Kennung schon im Papierkorb: abgelehnt, der ältere Eintrag bleibt.
        audio_book(&root, "book_1", "A2", legacy("hoerbuch.mp3", None, None));
        assert!(trash_in(&root, &["book_1".into()]).is_err());
        assert!(root.join("book_1").is_dir());
        assert!(root.join(".papierkorb/book_1/audio/hoerbuch.mp3").is_file());
        std::fs::remove_dir_all(root.join("book_1")).unwrap();
        purge_in(&root, Some(&["book_1".into()])).unwrap();
        assert!(!root.join(".papierkorb/book_1").exists());
        assert!(trash_in(&root, &["../x".into()]).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unterbrochenes_loeschen_wird_abgeschlossen_statt_wiederhergestellt() {
        let root = scratch("trash-absicht");
        audio_book(&root, "book_1", "A", legacy("hoerbuch.mp3", None, None));
        trash_in(&root, &["book_1".into()]).unwrap();
        let absicht = root.join(".papierkorb/.loeschabsicht-book_1.json");
        let roh = r#"{"buch":"book_1","seiten":[]}"#;
        std::fs::write(&absicht, roh).unwrap();
        // Wiederherstellen holt kein halb gelöschtes Buch zurück, sondern schließt ab.
        assert!(restore_in(&root, &["book_1".into()]).is_err());
        assert!(!root.join("book_1").exists());
        assert!(!root.join(".papierkorb/book_1").exists());
        assert!(!absicht.exists());
        // Ein wiederholter Purge ohne Ordner schließt eine liegengebliebene Absicht ab.
        std::fs::write(&absicht, roh).unwrap();
        purge_in(&root, Some(&["book_1".into()])).unwrap();
        assert!(!absicht.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn merge_takes_transcript_sources_but_never_documents() {
        let root = scratch("merge-transcript");
        audio_book(
            &root,
            "book_1",
            "Teil 1",
            legacy("hoerbuch.mp3", None, Some(5.0)),
        );
        touch(&root.join("book_1/audio/hoerbuch.mp3"), "1");
        let mut two = audio_book(
            &root,
            "book_2",
            "Teil 2",
            legacy("hoerbuch.mp3", None, None),
        );
        two.text = Some(TextVersion {
            page_id: "p2".into(),
            origin: "transcript".into(),
            source_name: None,
        });
        write_book(&root.join("book_2"), &two).unwrap();
        touch(&root.join("book_2/audio/hoerbuch.mp3"), "2");
        let mut doc = audio_book(&root, "book_3", "Buch", legacy("hoerbuch.mp3", None, None));
        doc.text = Some(TextVersion {
            page_id: "p3".into(),
            origin: "document".into(),
            source_name: None,
        });
        write_book(&root.join("book_3"), &doc).unwrap();
        touch(&root.join("book_3/audio/hoerbuch.mp3"), "3");
        assert!(merge_audio_in(&root, "book_1", &["book_3".into()], false).is_err());
        let merged = merge_audio_in(&root, "book_1", &["book_2".into()], false).unwrap();
        assert_eq!(merged.audio.unwrap().tracks.len(), 2);
        assert!(!root.join("book_2").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn merge_into_a_target_without_audio_keeps_unregistered_files() {
        let root = scratch("merge-stale");
        let mut target = book("Ziel", &["A B"], None);
        target.id = "book_1".into();
        write_book(&root.join("book_1"), &target).unwrap();
        touch(&root.join("book_1/audio/hoerbuch.mp3"), "alt");
        audio_book(&root, "book_2", "Q", legacy("hoerbuch.mp3", None, None));
        touch(&root.join("book_2/audio/hoerbuch.mp3"), "neu");
        let merged = merge_audio_in(&root, "book_1", &["book_2".into()], false).unwrap();
        let files: Vec<_> = merged
            .audio
            .unwrap()
            .tracks
            .iter()
            .map(|t| t.file.clone())
            .collect();
        assert_eq!(files, ["teil_001.mp3"]);
        // Nicht registriert: bleibt liegen, nichts wird pauschal gelöscht (lva#1292).
        assert_eq!(
            std::fs::read_to_string(root.join("book_1/audio/hoerbuch.mp3")).unwrap(),
            "alt"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
