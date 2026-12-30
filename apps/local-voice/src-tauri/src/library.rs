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
use tauri::{AppHandle, Manager};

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
            "Audiodatei geändert, Bucheintrag fehlgeschlagen: Buch nicht gefunden.".into(),
        ),
        _ => Err("Audiodatei geändert, Bucheintrag fehlgeschlagen: Die Buchdaten sind gerade \
                  nicht lesbar. Bitte später erneut importieren."
            .into()),
    }
}

/// Unter der Bibliothekssperre: das Buch ist noch da, und sein Ordner `audio` ist
/// ein echter Ordner (nur dieser wird bei Bedarf mit `create_dir` angelegt, nie der
/// Buchordner). Verschiebt der Abgleich das Buch danach in den Papierkorb, scheitert
/// jede weitere Ablage, statt den Buchordner wieder anzulegen (lva#1284).
fn present_audio_dir(dir: &Path) -> Result<(LibraryBook, PathBuf), String> {
    let _guard = lock();
    present_audio_dir_locked(dir)
}

/// Wie `present_audio_dir`, die Bibliothekssperre hält der Aufrufer.
fn present_audio_dir_locked(dir: &Path) -> Result<(LibraryBook, PathBuf), String> {
    let book = import_source_book(dir)?;
    Ok((book, ensure_audio_dir(dir)?))
}

/// Legt nur `audio` an (`create_dir`, nie den Buchordner) und prüft, dass es ein
/// echter Ordner ist.
fn ensure_audio_dir(dir: &Path) -> Result<PathBuf, String> {
    let audio = dir.join("audio");
    match std::fs::create_dir(&audio) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.to_string()),
    }
    if !std::fs::symlink_metadata(&audio).is_ok_and(|m| m.is_dir()) {
        return Err("Der Hörbuchordner des Buchs ist kein Ordner; nichts geändert.".into());
    }
    Ok(audio)
}

/// Dateien, auf die andere Sprachfassungen als die Hauptfassung zeigen.
fn other_edition_files(book: &LibraryBook) -> Vec<String> {
    let primary = editions::primary_id(book);
    book.editions
        .iter()
        .filter(|e| Some(e.id.as_str()) != primary)
        .filter_map(|e| e.audio.as_ref())
        .flat_map(tracks_of)
        .map(|t| t.file)
        .collect()
}

#[cfg(test)]
thread_local! {
    /// Prüfhaken nach der ersten Leseprobe eines Imports (Abgleich dazwischen).
    static AFTER_FIRST_READ: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
    /// Prüfhaken des Zurückholens, nachdem ein Ordner ohne Buchdaten beiseitegelegt ist
    /// (Papierkorbeintrag, Ziel).
    static AFTER_ASIDE: std::cell::Cell<Option<fn(&Path, &Path)>> = const { std::cell::Cell::new(None) };
    /// Testnaht: läuft unmittelbar vor dem Beiseitelegen (Ordner austauschen).
    static BEFORE_ASIDE: std::cell::Cell<Option<fn(&Path, &Path)>> = const { std::cell::Cell::new(None) };
    /// Testnaht: läuft unmittelbar vor dem Zurückholen aus dem Papierkorb.
    static BEFORE_MOVE: std::cell::Cell<Option<fn(&Path, &Path)>> = const { std::cell::Cell::new(None) };
    /// Testnaht: läuft unmittelbar vor dem Rücklauf des Zusammenführens (verschobene Paare).
    static VOR_RUECKLAUF: std::cell::Cell<Option<fn(&[(PathBuf, PathBuf)])>> = const { std::cell::Cell::new(None) };
    /// Prüfprotokoll: Namen, die `commit_staged` beiseitegelegt hat.
    static PARKED_NAMES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Buch für einen Import lesen, bevor etwas abgelegt ist: unterscheidet „fehlt“ von
/// „gerade nicht lesbar“ wie [`import_target_book`].
fn import_source_book(dir: &Path) -> Result<LibraryBook, String> {
    if let Some(book) = read_book(dir) {
        return Ok(book);
    }
    match dir.join("buch.json").try_exists() {
        Ok(false) => Err("Buch nicht gefunden.".into()),
        _ => Err("Die Buchdaten sind gerade nicht lesbar. Bitte später erneut importieren.".into()),
    }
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

/// Wie `part_number`, aber ohne Rücksicht auf Groß-/Kleinschreibung
/// (`TEIL_100.mp3` ist auf NTFS derselbe Name wie `teil_100.mp3`). Nur für die
/// Startnummer des Mehrteilimports (lva#1284).
fn import_part_number(name: &str) -> Option<u32> {
    let rest = name
        .get(..5)
        .filter(|p| p.eq_ignore_ascii_case("teil_"))
        .and_then(|_| name.get(5..))?;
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

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Gehört die Datei zu einer Audiofassung (`hoerbuch.*`, `teil_*`)?
fn is_audio_part(path: &Path) -> bool {
    path.is_file()
        && path.file_name().is_some_and(|n| {
            let n = n.to_string_lossy();
            n.starts_with("teil_") || n.starts_with("hoerbuch.")
        })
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
    // Der Elternordner muss schon da sein: ein inzwischen entferntes Buch wird nie
    // neu angelegt (lva#1284).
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

/// `source` nach `to` kopieren; `to` wird nur neu angelegt. Scheitert das Kopieren
/// danach, entfernt es die eigene Teilkopie wieder; ein vorhandenes `to` bleibt.
fn copy_new(source: &Path, to: &Path) -> std::io::Result<()> {
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)?;
    let copied = std::fs::File::open(source).and_then(|mut input| std::io::copy(&mut input, &mut out));
    drop(out);
    if let Err(e) = copied {
        let _ = std::fs::remove_file(to);
        return Err(e);
    }
    Ok(())
}

/// Kopiert die Quellen der Reihe nach als `teil_<start>.<ext>` … in den
/// Zwischenordner `stage` (jede Datei als `.part`, dann umbenannt). Der Bestand
/// bleibt unberührt.
fn stage_tracks(stage: &Path, sources: &[PathBuf], start: u32) -> Result<Vec<AudioTrack>, String> {
    let mut tracks: Vec<AudioTrack> = Vec::with_capacity(sources.len());
    for (i, source) in sources.iter().enumerate() {
        let ext = audio_ext(source)?;
        let file = part_name(start + i as u32, &ext);
        // Nur neu anlegen, nie überschreiben (lva#1284). Scheitert eine Kopie,
        // entfernt der Lauf genau die Dateien, die er selbst angelegt hat.
        if let Err(e) = copy_new(source, &stage.join(&file)) {
            for t in &tracks {
                let _ = std::fs::remove_file(stage.join(&t.file));
            }
            return Err(format!("Kopieren fehlgeschlagen ({}): {e}", stem_of(source)));
        }
        tracks.push(AudioTrack {
            file,
            title: stem_of(source),
            ..Default::default()
        });
    }
    Ok(tracks)
}

/// Fehler aus [`commit_staged`]: `undone` sagt, ob alles zurückgerollt ist (neue
/// Dateien wieder in `stage`, alte an ihrem Platz). Ohne Rücklauf (Buch geschrieben,
/// aber nicht wieder lesbar) bleibt alles, wie es liegt.
struct CommitError {
    msg: String,
    undone: bool,
}

/// Name aus `names`, ohne Groß-/Kleinschreibung (NTFS, APFS).
fn names_contain(names: &[String], name: &str) -> bool {
    names.iter().any(|n| n.eq_ignore_ascii_case(name))
}

/// Legt die gestagten Dateien in `audio_dir`, schreibt dann (`write`) die buch.json
/// und liest sie wieder (`read`). Ersetzen betrifft nur die eingetragenen alten
/// Teile `park` (lva#1284): sie werden vorher in einen eigenen `.alt-…` gelegt und erst
/// gelöscht, wenn der neue Eintrag geschrieben und wieder gelesen ist und keine
/// Fassung mehr auf sie zeigt. `hoerbuch.pdf`, Unbekanntes und Nicht-Eingetragenes
/// bleiben im Ordner. Scheitert etwas vor dem Schreiben, rollt alles zurück. Ein
/// vorhandenes Ziel wird nie überschrieben. Gibt Meldungen über Aufräumfehler zurück.
fn commit_staged(
    audio_dir: &Path,
    stage: &Path,
    files: &[String],
    park: &[String],
    write: impl FnOnce() -> Result<(), String>,
    read: impl FnOnce() -> Option<LibraryBook>,
) -> Result<(LibraryBook, Vec<String>), CommitError> {
    let fail = |msg: String| CommitError { msg, undone: true };
    let parkable: Vec<String> = park
        .iter()
        .filter(|n| plain_name(n) && audio_ext(&audio_dir.join(n.as_str())).is_ok())
        .filter(|n| std::fs::symlink_metadata(audio_dir.join(n.as_str())).is_ok_and(|m| m.is_file()))
        .cloned()
        .collect();
    let alt = if parkable.is_empty() {
        None
    } else {
        Some(fresh_work_dir(audio_dir, ".alt-", now_ms() as i64).map_err(fail)?)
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
            // Belegter Platz (etwa eine gleichnamige neue Datei, deren Rückweg
            // scheiterte): nie überschreiben, die alte bleibt im `.alt-`.
            let result = if std::fs::symlink_metadata(orig).is_ok() {
                Err(std::io::ErrorKind::AlreadyExists.into())
            } else {
                std::fs::rename(in_alt, orig)
            };
            if let Err(e) = result {
                failed.push(format!("{}: {e}", orig.display()));
            }
        }
        // Der eigene `.alt-` geht nur, wenn er leer ist.
        if let Some(alt) = &alt {
            let _ = std::fs::remove_dir(alt);
        }
        if failed.is_empty() {
            CommitError { msg: err, undone: true }
        } else {
            CommitError {
                msg: format!("{err} (Zurückrollen unvollständig: {})", failed.join("; ")),
                undone: false,
            }
        }
    };
    if let Some(alt) = &alt {
        for name in &parkable {
            let path = audio_dir.join(name);
            let to = alt.join(name);
            if let Err(e) = std::fs::rename(&path, &to) {
                return Err(undo(&parked, &placed, e.to_string()));
            }
            #[cfg(test)]
            PARKED_NAMES.with(|p| p.borrow_mut().push(name.clone()));
            parked.push((path, to));
        }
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
    // Geschrieben: ab hier kein Rücklauf mehr. Ohne Leseprobe bleibt alles liegen.
    let Some(saved) = read() else {
        let wo = alt
            .as_ref()
            .map(|a| format!(" Ersetzte Dateien liegen unverändert in {}.", a.display()))
            .unwrap_or_default();
        return Err(CommitError {
            msg: format!("Buch gespeichert, aber gerade nicht lesbar; nichts gelöscht.{wo}"),
            undone: false,
        });
    };
    let referenced: Vec<String> = editions::all_tracks(&saved).into_iter().map(|t| t.file).collect();
    let mut warnings = Vec::new();
    for (orig, in_alt) in &parked {
        let name = in_alt.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Gleichnamig ersetzt: weg. Zeigt eine Fassung noch darauf: zurück an den
        // freien Platz, sonst im `.alt-` lassen. Sonst weg.
        let result = if names_contain(files, &name) || !names_contain(&referenced, &name) {
            std::fs::remove_file(in_alt)
        } else if std::fs::symlink_metadata(orig).is_ok() {
            Err(std::io::ErrorKind::AlreadyExists.into())
        } else {
            std::fs::rename(in_alt, orig)
        };
        if let Err(e) = result {
            warnings.push(format!("Alte Hörbuch-Datei nicht entfernt: {e}"));
        }
    }
    if let Some(alt) = &alt {
        if let Err(e) = std::fs::remove_dir(alt) {
            warnings.push(format!("Zwischenordner nicht gelöscht: {e}"));
        }
    }
    Ok((saved, warnings))
}

/// Eigene Teile, die beim Ersetzen weichen: die eingetragenen Teile der
/// Hauptfassung, außer denen, die auch eine andere Fassung nutzt (die gelten als
/// belegt). Beim Anhängen weicht nichts (lva#1284).
fn import_leaving(book: &LibraryBook, append: bool) -> Vec<String> {
    if append {
        return Vec::new();
    }
    let shared = other_edition_files(book);
    book.audio
        .as_ref()
        .map(tracks_of)
        .unwrap_or_default()
        .into_iter()
        .map(|t| t.file)
        .filter(|f| !names_contain(&shared, f))
        .collect()
}

/// Namen, die ein neuer Teil nicht bekommen darf: alles, was in irgendeiner
/// Fassung eingetragen ist (auch ohne Datei), außer den weichenden Teilen.
fn import_reserved(book: &LibraryBook, leaving: &[String]) -> Vec<String> {
    editions::all_tracks(book)
        .into_iter()
        .map(|t| t.file)
        .filter(|f| !names_contain(leaving, f))
        .collect()
}

/// Erste Nummer des Mehrteilimports, für Ersetzen und Anhängen gleich: hinter
/// allem, was im Ordner liegt oder eingetragen ist, ohne Rücksicht auf
/// Groß-/Kleinschreibung. Nur die weichenden eigenen Teile zählen nicht mit.
fn import_start_number(audio_dir: &Path, reserved: &[String], leaving: &[String]) -> u32 {
    std::fs::read_dir(audio_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !names_contain(leaving, n))
        .chain(reserved.iter().cloned())
        .filter_map(|n| import_part_number(&n))
        .max()
        .unwrap_or(0)
        + 1
}

/// Test: Import wie im Befehl mit angehaltenem Abgleich.
#[cfg(test)]
fn import_tracks_core(
    root: &Path,
    id: &str,
    sources: &[PathBuf],
    append: bool,
) -> Result<LibraryBook, String> {
    import_tracks_with(root, id, sources, append, true)
}

/// Importiert Dateien als Teile eines Buchs (Kern von
/// `library_audio_import_tracks`): Buchsperre über die ganze Dateiphase,
/// Nummern erst unter der Sperre, alte Dateien erst nach erfolgreichem
/// Schreiben der buch.json weg. Ein Text aus Transkript fällt beim Ersetzen weg
/// (er passt nicht mehr zum neuen Hörbuch).
///
/// Ohne angehaltenen Abgleich (`sync_paused`) nur, wenn die Teile bei 1 beginnen wie
/// in 0.31.27: Höhere Nummern könnten einen Namen treffen, den ein laufender Abgleich
/// noch aus einer früheren Auftragsliste ablegt (lva#1284).
fn import_tracks_with(
    root: &Path,
    id: &str,
    sources: &[PathBuf],
    append: bool,
    sync_paused: bool,
) -> Result<LibraryBook, String> {
    let dir = book_dir(root, id)?;
    let locks = book_locks(&[id]);
    let _book_guards: Vec<_> = locks
        .iter()
        .map(|l| l.lock().unwrap_or_else(|e| e.into_inner()))
        .collect();
    // Buch und Vormerkungen des Abgleichs gemeinsam unter der Bibliothekssperre.
    let (existing, audio_dir, pending, new_audio_dir) = {
        let _guard = lock();
        // Vormerkungen vor dem Anlegen von `audio`: bricht das Lesen ab, bleibt nichts zurück.
        let book = import_source_book(&dir)?;
        let pending = crate::sync::books::pending_audio_names(&dir)?;
        let audio = dir.join("audio");
        let missing = std::fs::symlink_metadata(&audio)
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        // `audio` wird erst nach der Prüfung der Startnummer angelegt (lva#1284).
        if !missing && !std::fs::symlink_metadata(&audio).is_ok_and(|m| m.is_dir()) {
            return Err("Der Hörbuchordner des Buchs ist kein Ordner; nichts geändert.".into());
        }
        (book, audio, pending, missing)
    };
    #[cfg(test)]
    AFTER_FIRST_READ.with(|h| {
        if let Some(hook) = h.take() {
            hook(&dir)
        }
    });
    // Eine Regel für Ersetzen und Anhängen: die neuen Teile beginnen hinter allem,
    // was im Ordner liegt oder in irgendeiner Fassung eingetragen ist.
    let leaving = import_leaving(&existing, append);
    // Vom Abgleich vorgemerkte Namen gelten wie eingetragene, auch für weichende
    // Teile: ein späterer Download würde die neue Aufnahme sonst ersetzen.
    let mut reserved = import_reserved(&existing, &leaving);
    reserved.extend(pending);
    let start = import_start_number(&audio_dir, &reserved, &leaving);
    // Selbst angelegt und noch leer: `remove_dir` löscht nur leere Ordner.
    let drop_new_audio_dir = || {
        if new_audio_dir {
            let _ = std::fs::remove_dir(&audio_dir);
        }
    };
    if !sync_paused && start != 1 {
        return Err("Der Abgleich hat das Buch gerade ergänzt. Das Hörbuch wurde nicht geändert; bitte erneut importieren.".into());
    }
    if new_audio_dir {
        let _guard = lock();
        ensure_audio_dir(&dir)?;
    }
    let stage = fresh_work_dir(&audio_dir, ".neu-", now_ms() as i64).inspect_err(|_| drop_new_audio_dir())?;
    let mut staged: Vec<String> = Vec::new();
    let outcome = (|| -> Result<(LibraryBook, Vec<String>), CommitError> {
        let fail = |msg: String| CommitError { msg, undone: true };
        let tracks = stage_tracks(&stage, sources, start).map_err(fail)?;
        let files: Vec<String> = tracks.iter().map(|t| t.file.clone()).collect();
        staged.clone_from(&files);
        let _guard = lock();
        let mut book = import_source_book(&dir).map_err(fail)?;
        // Unter der Sperre neu bestimmt: weichen dürfen nur die eigenen Teile, die
        // jetzt eingetragen sind und keine andere Fassung nutzt. Ist einer der neuen
        // Namen inzwischen sonst irgendwo eingetragen (etwa eine noch fehlende
        // Datei, die ein Download später nachliefert): abbrechen, bevor etwas
        // beiseitegelegt wird. Ein belegter Name im Ordner rollt `commit_staged` zurück.
        let park = import_leaving(&book, append);
        let mut reserved_now = import_reserved(&book, &park);
        reserved_now.extend(crate::sync::books::pending_audio_names(&dir).map_err(fail)?);
        if let Some(taken) = files.iter().find(|f| names_contain(&reserved_now, f)) {
            return Err(fail(format!(
                "Die Datei \u{201e}{taken}\u{201c} ist inzwischen im Buch eingetragen oder zum Abgleich vorgemerkt; nichts geändert. Bitte erneut importieren."
            )));
        }
        book.audio = Some(with_tracks(book.audio.take(), tracks, append));
        if !append && book.text.as_ref().is_some_and(|t| t.origin == "transcript") {
            book.text = None;
        }
        commit_staged(&audio_dir, &stage, &files, &park, || write_book(&dir, &book), || read_book(&dir))
    })();
    match &outcome {
        Ok(_) => {
            let _ = std::fs::remove_dir(&stage);
        }
        // Zurückgerollt: die eigenen Kopien liegen wieder im eigenen Zwischenordner
        // und werden entfernt, dann der (leere) Ordner. Sonst bleibt alles liegen.
        Err(e) if e.undone => {
            for file in &staged {
                let path = stage.join(file);
                if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
                    let _ = std::fs::remove_file(path);
                }
            }
            let _ = std::fs::remove_dir(&stage);
            drop_new_audio_dir();
        }
        Err(_) => {}
    }
    let (book, warnings) = outcome.map_err(|e| e.msg)?;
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

use crate::projekte::versandschutz::{profilstand, Nachweis};

const LOCAL_ONLY: &str = "library_online_blocked_local_only";
const PROJECT: &str = "library_online_blocked_project";

// Freie Metadatentreffer werden erst bei der Übernahme ins Buch gebunden.
// Der Abdruck enthält keine lesbaren Suchwerte. Die Übernahme ist einmalig.
struct CoverTreffer {
    buch: Option<String>,
    cover: i64,
    uebernahme: Option<[u8; 32]>,
}

static TREFFER: Mutex<std::collections::VecDeque<CoverTreffer>> =
    Mutex::new(std::collections::VecDeque::new());

fn cover_merken(buch: Option<&str>, cover: i64, uebernahme: Option<[u8; 32]>) {
    let mut treffer = TREFFER.lock().unwrap_or_else(|e| e.into_inner());
    eintragen(&mut treffer, buch, cover, uebernahme);
}

fn eintragen(
    treffer: &mut std::collections::VecDeque<CoverTreffer>,
    buch: Option<&str>,
    cover: i64,
    uebernahme: Option<[u8; 32]>,
) {
    treffer.retain(|t| t.buch.as_deref() != buch || t.cover != cover || t.uebernahme != uebernahme);
    if treffer.len() == 512 {
        treffer.pop_front();
    }
    treffer.push_back(CoverTreffer {
        buch: buch.map(str::to_owned),
        cover,
        uebernahme,
    });
}

fn abdruck(titel: &str, autoren: &[String], isbn: Option<&str>) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(titel.len().to_le_bytes());
    hash.update(titel.as_bytes());
    hash.update(autoren.len().to_le_bytes());
    for autor in autoren {
        hash.update(autor.len().to_le_bytes());
        hash.update(autor.as_bytes());
    }
    hash.update(isbn.unwrap_or_default().as_bytes());
    hash.finalize().into()
}

fn trefferabdruck(hit: &MetadataCandidate) -> [u8; 32] {
    abdruck(&hit.title, &hit.authors, hit.isbn.as_deref())
}

fn cover_uebernehmen(buch: &LibraryBook) {
    if buch.metadata_source.as_deref() != Some("openlibrary") {
        return;
    }
    // Der Metadaten-Dialog behält vorhandene Autoren und ISBN bei fehlenden Angaben.
    let mut abdruecke = Vec::new();
    for autoren in [buch.authors.as_slice(), &[]] {
        for isbn in [buch.isbn.as_deref(), None] {
            abdruecke.push(abdruck(&buch.title, autoren, isbn));
        }
    }
    let mut treffer = TREFFER.lock().unwrap_or_else(|e| e.into_inner());
    let mut uebernommen = Vec::new();
    for t in treffer.iter_mut() {
        if t.uebernahme.is_some_and(|a| abdruecke.contains(&a)) {
            t.uebernahme = None;
            uebernommen.push(t.cover);
        }
    }
    for cover in uebernommen {
        eintragen(&mut treffer, Some(&buch.id), cover, None);
    }
}

fn cover_erlaubt(buch: Option<(&Path, &str)>, cover: i64) -> bool {
    let id = buch.map(|(_, id)| id);
    let bekannt = TREFFER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|t| t.buch.as_deref() == id && t.cover == cover);
    let Some((dir, id)) = buch else {
        return bekannt;
    };
    #[derive(Deserialize)]
    struct Eintrag {
        #[serde(flatten)]
        buch: LibraryBook,
        cover_id: Option<i64>,
    }
    let Some(eintrag) = std::fs::read(dir.join("buch.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<Eintrag>(&raw).ok())
    else {
        return false;
    };
    eintrag.buch.id == id && (bekannt || eintrag.cover_id == Some(cover))
}

#[derive(Clone, Copy)]
enum Herkunft<'a> {
    Frei,
    Cover(Option<(&'a Path, &'a str)>, i64),
    Suche(&'a Path, &'a LibraryBook),
    Isbn(&'a Path, &'a str, &'a str),
}

fn isbn_passt(dir: &Path, id: &str, isbn: &str) -> bool {
    read_book(dir).is_some_and(|b| {
        b.id == id
            && b.isbn
                .as_deref()
                .and_then(crate::isbn::normalize_isbn)
                .as_deref()
                == Some(isbn)
    })
}

impl Herkunft<'_> {
    async fn pruefen(self) -> Result<crate::projekte::versandschutz::Versandschutz, String> {
        profilstand().ok_or(LOCAL_ONLY)?;
        let mut gebundene_isbn = false;
        let nachweis = match self {
            Self::Frei | Self::Cover(None, _) => Nachweis::ohne(),
            Self::Cover(Some((_, id)), _) => Nachweis::buch(id),
            Self::Isbn(dir, id, isbn) => {
                let nachweis = Nachweis::buch(id);
                gebundene_isbn = isbn_passt(dir, id, isbn);
                if gebundene_isbn {
                    nachweis
                } else {
                    nachweis.mit_freitext()
                }
            }
            Self::Suche(_, buch) => Nachweis::buch(&buch.id),
        };
        #[cfg(test)]
        if TESTDIENSTE.try_with(|_| ()).is_ok() {
            std::future::pending::<()>().await;
        }
        let ergebnis = nachweis.pruefen().await;
        profilstand().ok_or(LOCAL_ONLY)?;
        let guard = ergebnis.map_err(|_| PROJECT)?;
        // Die Anfrage muss noch zu genau den gespeicherten Suchwerten gehören.
        let gueltig = match self {
            Self::Frei => true,
            Self::Cover(buch, cover) => cover_erlaubt(buch, cover),
            Self::Isbn(dir, id, isbn) if gebundene_isbn => isbn_passt(dir, id, isbn),
            Self::Isbn(dir, id, _) => read_book(dir).is_some_and(|b| b.id == id),
            Self::Suche(dir, buch) => read_book(dir).is_some_and(|b| {
                b.id == buch.id
                    && b.title == buch.title
                    && b.authors == buch.authors
                    && b.isbn == buch.isbn
            }),
        };
        if !gueltig {
            return Err(PROJECT.into());
        }
        Ok(guard)
    }
}

fn ziel_erlaubt(url: &url::Url, cover: bool) -> bool {
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    match (cover, url.host_str()) {
        (false, Some("openlibrary.org")) => true,
        (true, Some("covers.openlibrary.org")) => url.path().starts_with("/b/"),
        (true, Some("archive.org")) => url
            .path()
            .strip_prefix("/download/")
            .is_some_and(|pfad| !pfad.is_empty()),
        // Dorthin reicht archive.org weiter, der Rechnername wechselt (geprüft 30.12.2026).
        (true, Some(host)) => archivrechner(host) && url.path() != "/",
        _ => false,
    }
}

fn archivrechner(host: &str) -> bool {
    host.strip_prefix("ia")
        .and_then(|s| s.strip_suffix(".us.archive.org"))
        .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

struct Zieldns;

fn oeffentlich(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            a != 0
                && a < 224
                && !(a == 100 && (64..=127).contains(&b))
                && !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
        }
        std::net::IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4() {
                return oeffentlich(v4.into());
            }
            // Nur globales Unicast, ohne 6to4 und Teredo.
            let [a, b, ..] = ip.segments();
            a & 0xe000 == 0x2000 && a != 0x2002 && (a, b) != (0x2001, 0)
        }
    }
}

fn gepruefte_adressen(
    adressen: impl Iterator<Item = std::net::SocketAddr>,
) -> std::io::Result<reqwest::dns::Addrs> {
    let adressen: Vec<_> = adressen.collect();
    if adressen.is_empty() || adressen.iter().any(|a| !oeffentlich(a.ip())) {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    Ok(Box::new(adressen.into_iter()))
}

/// Ein anderer Name als unsere Ziele kann hier nur der eingestellte Proxy sein (`ziel_erlaubt` lässt sonst
/// nichts bis zum Client). Er steht meist im Firmennetz und darf eine private Adresse haben.
fn dns_filtern(
    name: &str,
    adressen: impl Iterator<Item = std::net::SocketAddr>,
) -> std::io::Result<reqwest::dns::Addrs> {
    let ziel = matches!(
        name,
        "openlibrary.org" | "covers.openlibrary.org" | "archive.org"
    ) || archivrechner(name);
    if ziel {
        return gepruefte_adressen(adressen);
    }
    Ok(Box::new(adressen.collect::<Vec<_>>().into_iter()))
}

impl reqwest::dns::Resolve for Zieldns {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let adressen = tokio::net::lookup_host((name.as_str(), 0)).await?;
            Ok(dns_filtern(name.as_str(), adressen)?)
        })
    }
}

/// Mit dem Systemproxy, sonst fiele die Suche in Firmennetzen aus. Über einen Proxy löst dieser das Ziel auf;
/// Name und Weiterleitungen prüft weiterhin `ziel_erlaubt`, die Echtheit das Zertifikat.
fn online_client() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .dns_resolver(std::sync::Arc::new(Zieldns))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("LocalVoiceAI (Bibliothek; Metadaten und Cover)")
}

fn profil_pruefen(stand: u64) -> Result<(), String> {
    if profilstand() == Some(stand) {
        Ok(())
    } else {
        Err(LOCAL_ONLY.into())
    }
}

async fn online<T>(
    stand: u64,
    auftrag: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let mut timer = tokio::time::interval(std::time::Duration::from_millis(100));
    tokio::pin!(auftrag);
    loop {
        tokio::select! {
            biased;
            _ = timer.tick() => profil_pruefen(stand)?,
            result = &mut auftrag => {
                profil_pruefen(stand)?;
                return result;
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct Antwort {
    response: reqwest::Response,
    stand: u64,
}

impl Antwort {
    pub(crate) fn status(&self) -> reqwest::StatusCode {
        self.response.status()
    }

    pub(crate) async fn text(self) -> Result<String, String> {
        online(self.stand, async {
            self.response.text().await.map_err(|_| OFFLINE.into())
        })
        .await
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(crate) static TESTZIEL: url::Url;
    static TESTDIENSTE: ();
}

pub(crate) async fn open_library_get(
    adresse: &str,
    query: &[(&str, String)],
) -> Result<Antwort, String> {
    abruf(adresse, query, Herkunft::Frei).await
}

async fn abruf(
    adresse: &str,
    query: &[(&str, String)],
    herkunft: Herkunft<'_>,
) -> Result<Antwort, String> {
    let stand = profilstand().ok_or(LOCAL_ONLY)?;
    online(stand, abruf_mit_profil(adresse, query, herkunft, stand)).await
}

async fn abruf_mit_profil(
    adresse: &str,
    query: &[(&str, String)],
    herkunft: Herkunft<'_>,
    stand: u64,
) -> Result<Antwort, String> {
    let mut url = url::Url::parse(adresse).map_err(|_| OFFLINE)?;
    let cover = url.host_str() == Some("covers.openlibrary.org");
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    let frist = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    for hop in 0..=4 {
        if !ziel_erlaubt(&url, cover) {
            return Err(OFFLINE.into());
        }
        profil_pruefen(stand)?;
        #[cfg(test)]
        let ziel = TESTZIEL
            .try_with(|base| {
                let mut ziel = base.clone();
                ziel.set_path(url.path());
                ziel.set_query(url.query());
                ziel
            })
            .unwrap_or_else(|_| url.clone());
        #[cfg(not(test))]
        let ziel = url.clone();
        let builder = online_client();
        // Der Testserver steht auf Loopback und darf keinen Proxy des Rechners treffen.
        #[cfg(test)]
        let builder = builder.no_proxy();
        let client = builder.build().map_err(|_| OFFLINE)?;
        let (leser, abbruch) = crate::projekte::versandschutz::online_leser();
        tokio::pin!(abbruch);
        let guard = tokio::select! {
            biased;
            _ = &mut abbruch => return Err(PROJECT.into()),
            ergebnis = herkunft.pruefen() => ergebnis?,
        };
        let rest = frist
            .checked_duration_since(tokio::time::Instant::now())
            .ok_or(OFFLINE)?;
        let anfrage = client.get(ziel).timeout(rest);
        profil_pruefen(stand)?;
        let response = tokio::select! {
            biased;
            _ = &mut abbruch => return Err(PROJECT.into()),
            ergebnis = tokio::time::timeout(std::time::Duration::from_secs(5), anfrage.send()) => {
                ergebnis.map_err(|_| OFFLINE)?.map_err(|_| OFFLINE)?
            }
        };
        drop(guard);
        drop(leser);
        if !response.status().is_redirection() {
            return Ok(Antwort { response, stand });
        }
        if hop == 4 {
            break;
        }
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or(OFFLINE)?;
        let roh = location.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let autoritaet = roh
            .split_once("://")
            .map(|(_, rest)| rest)
            .or_else(|| roh.strip_prefix("//"));
        if autoritaet.is_some_and(|s| {
            s.split(['/', '?', '#'])
                .next()
                .is_some_and(|a| a.contains('@'))
        }) {
            return Err(OFFLINE.into());
        }
        url = url.join(location).map_err(|_| OFFLINE)?;
    }
    Err(OFFLINE.into())
}

/// Treffer aus `search.json` lesen. Höchstens `limit`, ohne leere Titel.
pub fn parse_search(body: &str, limit: usize) -> Result<Vec<MetadataCandidate>, String> {
    let value: serde_json::Value = serde_json::from_str(body).map_err(|_| OFFLINE.to_string())?;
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
                    .filter(|k| valid_work_key(k))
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
pub async fn library_save(app: AppHandle, book: LibraryBook) -> Result<LibraryBook, String> {
    let _schutz = crate::projekte::versandschutz::bibliothek_schreiben().await;
    let _guard = lock();
    save_locked(app, book)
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
    // Eigener Code: geschrieben, aber nicht wieder lesbar. Die Oberfläche räumt dann
    // nichts auf, was das Buch schon verweisen kann (lva#1284).
    let saved = read_book(&dir).ok_or(SAVED_UNREADABLE)?;
    cover_uebernehmen(&saved);
    Ok(saved)
}

/// Fehlercode von `library_save`: geschrieben, aber gerade nicht wieder lesbar.
pub(crate) const SAVED_UNREADABLE: &str = "book_saved_unreadable";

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
pub async fn library_delete(app: AppHandle, id: String) -> Result<(), String> {
    let _schutz = crate::projekte::versandschutz::bibliothek_schreiben().await;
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

/// Ein Eintrag im Papierkorb.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq)]
pub struct TrashEntry {
    pub book: LibraryBook,
    /// Entfernt am (Unix-ms).
    pub removed_ms: f64,
    /// Belegter Platz des Buchordners (Bytes).
    pub bytes: f64,
    /// Endgültiges Löschen war unterbrochen: nur erneutes Löschen hilft, kein
    /// Wiederherstellen (lva#1312). Ohne lesbares `buch.json` trägt `book` nur die Kennung.
    pub interrupted: bool,
    /// Kennung des Papierkorbordners, wie die Person ihn sieht; das endgültige Löschen
    /// gilt nur für genau diesen Ordner (lva#1312). `None`: kein Ordner am Namen.
    pub folder: Option<String>,
    /// Endgültig löschbar? Nein, wenn der Datenträger keine Ordnerkennung liefert
    /// (FAT, exFAT, manche Netzlaufwerke) oder der Ordner nicht prüfbar ist.
    pub deletable: bool,
}

/// Auswahl für das endgültige Löschen: Buch und die Ordnerkennung aus der Liste.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct PurgeChoice {
    pub id: String,
    pub folder: Option<String>,
}

/// Ordnerkennung als Text (Datenträger und Datei-Kennung), ohne Linkfolge.
/// `Ok(None)`: der Name fehlt sicher. Link, Datenträger ohne Kennung oder Prüffehler
/// sind Fehler (lva#1312).
pub(crate) fn folder_token(path: &Path) -> Result<Option<String>, String> {
    match dir_check(path) {
        Ok(None) => Ok(None),
        Ok(Some(i)) => Ok(Some(format!("{:x}-{:x}", i.volume, i.id))),
        Err(DirFault::NotPlain) => Err(format!(
            "{} ist kein gewöhnlicher Ordner; nichts gelöscht.",
            path.display()
        )),
        Err(DirFault::NoId) => Err(format!(
            "Der Datenträger liefert keine Ordnerkennung (etwa FAT, exFAT oder manche \
             Netzlaufwerke); dort wird nichts endgültig gelöscht: {}.",
            path.display()
        )),
        Err(DirFault::Io(e)) => Err(format!(
            "{} nicht prüfbar ({e}); nichts gelöscht.",
            path.display()
        )),
    }
}

/// Endgültiges Löschen auf diesem Datenträger möglich (Ordnerkennung vorhanden)?
fn purge_supported(root: &Path) -> bool {
    dir_identity(root).is_some()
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
    let offen: std::collections::BTreeSet<String> =
        crate::library_layout::offene_loeschungen(&root.join(TRASH))
            .into_iter()
            .collect();
    let mut list: Vec<TrashEntry> = entries
        .flatten()
        .filter(|e| checked_id(&e.file_name().to_string_lossy()).is_ok())
        .filter_map(|e| {
            let dir = e.path();
            let book = read_book(&dir)?;
            let folder = folder_token(&dir);
            Some(TrashEntry {
                removed_ms: removed_ms(&dir).unwrap_or(0.0),
                bytes: dir_bytes(&dir) as f64,
                interrupted: offen.contains(&book.id),
                deletable: matches!(folder, Ok(Some(_))),
                folder: folder.ok().flatten(),
                book,
            })
        })
        .collect();
    // Unterbrochene Löschungen, deren `buch.json` schon fehlt, bleiben sichtbar, damit
    // die Person sie erneut bestätigen kann.
    for id in &offen {
        if list.iter().any(|e| &e.book.id == id) {
            continue;
        }
        let dir = root.join(TRASH).join(id);
        // Nach einem Abbruch liegt der Ordner womöglich schon am Löschort; dann gilt
        // dessen Kennung (die Person bestätigt genau ihn).
        let folder = match folder_token(&dir) {
            Ok(None) => folder_token(&crate::library_layout::loeschort(&root.join(TRASH), id)),
            other => other,
        };
        // Kein Ordner mehr: die Kennung der Absicht (lva#1312 A3).
        let folder = match folder {
            Ok(None) => Ok(crate::library_layout::absicht_kennung(
                &root.join(TRASH),
                id,
            )),
            other => other,
        };
        list.push(TrashEntry {
            removed_ms: removed_ms(&dir).unwrap_or(0.0),
            bytes: dir_bytes(&dir) as f64,
            interrupted: true,
            // Ohne Ordner am Namen bleibt nur die Absicht abzuschließen.
            deletable: matches!(folder, Ok(_)),
            folder: folder.ok().flatten(),
            book: LibraryBook {
                id: id.clone(),
                title: id.clone(),
                ..Default::default()
            },
        });
    }
    list.sort_by(|a, b| b.removed_ms.total_cmp(&a.removed_ms));
    list
}

/// Entfernt-Stempel (neu) setzen, nie durch einen Link oder Reparse-Punkt hindurch:
/// ein Stempel, der keine gewöhnliche Datei ist, bleibt unangetastet. Der neue wird
/// exklusiv und ohne Linkfolge angelegt und über den alten Namen gelegt (das
/// Umbenennen ersetzt nur den Eintrag, nie ein Linkziel). Nur zur Anzeige.
fn write_stamp(dir: &Path) {
    use std::io::Write;
    let stamp = dir.join(TRASH_STAMP);
    match std::fs::symlink_metadata(&stamp) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Ok(m) if m.file_type().is_file() => {}
        _ => {
            log::warn!("Papierkorb: {TRASH_STAMP} ist keine gewöhnliche Datei und bleibt.");
            return;
        }
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    // Einmaliger Name je Versuch (Prozess, Zeit, Zähler): eine wiederverwendete
    // Prozessnummer oder ein Rest nach Absturz blockiert den neuen Stempel nicht.
    static FOLGE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut opened = None;
    for _ in 0..8 {
        let tmp = dir.join(format!(
            "{TRASH_STAMP}.neu-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
            FOLGE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        match options.open(&tmp) {
            Ok(f) => {
                opened = Some((f, tmp));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                log::warn!("Papierkorb: Stempel nicht angelegt ({e})");
                return;
            }
        }
    }
    let Some((mut file, tmp)) = opened else {
        log::warn!("Papierkorb: Stempel nicht angelegt (kein freier Name)");
        return;
    };
    // Die Zwischendatei ist exklusiv selbst angelegt; nur sie weicht nach einem Fehler.
    let written = file.write_all(format!("{}", now_ms() as i64).as_bytes());
    drop(file);
    if let Err(e) = written.and_then(|()| std::fs::rename(&tmp, &stamp)) {
        log::warn!("Papierkorb: Stempel nicht gesetzt ({e})");
        let _ = std::fs::remove_file(&tmp);
    }
}

fn trash_dir(root: &Path, id: &str) -> Result<PathBuf, String> {
    Ok(root.join(TRASH).join(checked_id(id)?))
}

/// Bücher in den Papierkorb legen (ganzer Ordner, samt Hörbuch und Cover).
/// Alles oder nichts: scheitert eines, kommen die schon verschobenen zurück.
fn trash_in(root: &Path, ids: &[String]) -> Result<Vec<PurgeChoice>, String> {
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
///
/// Jede Bewegung (auch der Rücklauf nach einem Fehler) ist ein exklusives Umbenennen;
/// Bibliothek, Papierkorb und Buchordner werden unmittelbar davor und danach an ihrer
/// Kennung geprüft ([`checked_move`], lva#1312). Weicht eine Prüfung nach einer
/// Bewegung ab, wird sofort angehalten: kein Rücklauf, kein Stempel, keine weitere
/// Schreiboperation; die Meldung nennt alle Orte. Liefert der Datenträger keine
/// Kennung (FAT, exFAT, manche Netzlaufwerke), wird weiterhin exklusiv und ohne
/// Linkfolge eingelegt, aber ohne selbsttätigen Rücklauf.
/// Liefert je eingelegtem Buch die Ordnerkennung des Ordners, der in den Papierkorb
/// ging (ohne Kennung `None`): an sie bindet „sofort endgültig löschen“ (lva#1312).
fn trash_locked(root: &Path, ids: &[String], kaskade: bool) -> Result<Vec<PurgeChoice>, String> {
    trash_locked_halt(root, ids, kaskade, &std::cell::Cell::new(false))
}

/// Wie [`trash_locked`]; `halt` wird gesetzt, wenn danach nichts mehr geschrieben
/// werden darf (lva#1312 C9): eine Bewegung ist unklar ausgegangen oder der Rücklauf
/// hat nicht alles zurückgelegt. Ein Aufrufer nimmt dann auch eigene Schritte nicht
/// zurück.
pub(super) fn trash_locked_halt(
    root: &Path,
    ids: &[String],
    kaskade: bool,
    halt: &std::cell::Cell<bool>,
) -> Result<Vec<PurgeChoice>, String> {
    // Mit Kaskade wandern Seiten: Leser sollen keinen halben Stand sehen
    // (Sperrreihenfolge: Bibliothek vor Seiten).
    let _pages = kaskade.then(crate::commands::pages::lock);
    std::fs::create_dir_all(root.join(TRASH)).map_err(|e| e.to_string())?;
    let no_id = |p: &Path| matches!(dir_check(p), Err(DirFault::NoId));
    let chain = if no_id(root) || no_id(&root.join(TRASH)) {
        None
    } else {
        match TrashChain::open(root)
            .map_err(|e| e.replace("nichts zurückgeholt", "nichts entfernt"))?
        {
            Some(c) => Some(c),
            None => return Err("Papierkorb nicht anlegbar; nichts entfernt.".into()),
        }
    };
    type Id = crate::managers::model::download::safe::Identity;
    let mut moved: Vec<(PathBuf, PathBuf, Id)> = Vec::new();
    let mut taken: Vec<PurgeChoice> = Vec::new();
    // Rücklauf: nur geprüft und exklusiv; gelingt einer nicht, bleibt alles Weitere,
    // wie es ist, und die Meldung nennt den Ort.
    let undo = |moved: &[(PathBuf, PathBuf, Id)]| -> String {
        let Some(chain) = &chain else {
            return String::new();
        };
        for (from, to, id) in moved.iter().rev() {
            if !matches!(checked_move(chain, to, Some(*id), from), Moved::Done) {
                halt.set(true);
                return format!(
                    " Nicht zurückgelegt, bitte nachsehen: {}, {}.",
                    to.display(),
                    from.display()
                );
            }
        }
        String::new()
    };
    for id in ids {
        let dir = book_dir(root, id)?;
        let to = trash_dir(root, id)?;
        let fail = |moved: &[(PathBuf, PathBuf, Id)], msg: String| -> String {
            let left = undo(moved);
            karte_neu(root);
            format!("{msg}{left}")
        };
        let source = match dir_check(&dir) {
            Ok(None) => continue,
            Ok(Some(i)) => Some(i),
            Err(DirFault::NoId) if chain.is_none() => None,
            Err(DirFault::NoId) => {
                return Err(fail(
                    &moved,
                    format!("{}", no_id_message(&dir.display().to_string()))
                        .replace("nicht zurückgeholt", "nicht entfernt"),
                ))
            }
            Err(DirFault::NotPlain) => {
                return Err(fail(
                    &moved,
                    format!(
                        "{} ist kein gewöhnlicher Ordner; nichts entfernt.",
                        dir.display()
                    ),
                ))
            }
            Err(DirFault::Io(e)) => {
                return Err(fail(
                    &moved,
                    format!("{} nicht prüfbar: {e}; nichts entfernt.", dir.display()),
                ))
            }
        };
        // Eine offene endgültige Löschung dieser Kennung nimmt kein neues Buch auf.
        match crate::library_layout::loeschung_offen(&to) {
            Ok(false) => {}
            Ok(true) => {
                return Err(fail(
                    &moved,
                    format!(
                        "Das endgültige Löschen eines früheren „{id}“ ist unterbrochen. Bitte \
                         es erst im Papierkorb erneut endgültig löschen; nichts entfernt."
                    ),
                ))
            }
            Err(e) => return Err(fail(&moved, e)),
        }
        // Ein älterer Papierkorb-Eintrag desselben Buchs wird nie ersetzt: er bliebe
        // sonst auch für „Rückgängig“ verloren. Erst wiederherstellen oder löschen.
        if !surely_missing(&to) {
            return Err(fail(
                &moved,
                format!(
                    "Im Papierkorb liegt schon ein älterer Eintrag von „{id}“. Bitte ihn erst \
                     wiederherstellen oder endgültig löschen; nichts entfernt."
                ),
            ));
        }
        if let Err(e) = kaskade_vorbereiten(root, &dir, kaskade) {
            return Err(fail(&moved, e));
        }
        match (&chain, source) {
            (Some(chain), Some(source)) => match checked_move(chain, &dir, Some(source), &to) {
                Moved::Done => {
                    taken.push(PurgeChoice {
                        id: id.clone(),
                        folder: Some(format!("{:x}-{:x}", source.volume, source.id)),
                    });
                    moved.push((dir, to.clone(), source))
                }
                Moved::Changed => {
                    return Err(fail(
                        &moved,
                        format!(
                            "{} hat sich vor dem Entfernen geändert; nichts entfernt.",
                            dir.display()
                        ),
                    ))
                }
                Moved::Failed(e) => {
                    return Err(fail(&moved, format!("Entfernen fehlgeschlagen: {e}")))
                }
                Moved::Unclear => {
                    // Sofort anhalten: kein Rücklauf, kein Stempel, nichts weiter.
                    halt.set(true);
                    return Err(format!(
                        "Nach dem Entfernen weicht ein Ordner ab; nichts weiter geändert. \
                         Bitte nachsehen: {}, {}, {}.",
                        dir.display(),
                        to.display(),
                        root.join(TRASH).display()
                    ));
                }
            },
            _ => {
                // Ohne Kennung: exklusiv und ohne Linkfolge, aber ohne Rücklauf; die
                // Kette wird davor und danach geprüft (lva#1312 C11).
                if let Err((e, stop)) = ohne_kennung_bewegen(root, &dir, &to) {
                    if stop {
                        halt.set(true);
                        return Err(e);
                    }
                    karte_neu(root);
                    return Err(format!("Entfernen fehlgeschlagen: {e}"));
                }
                taken.push(PurgeChoice {
                    id: id.clone(),
                    folder: None,
                });
            }
        }
        write_stamp(&to);
    }
    if kaskade {
        karte_neu(root);
    }
    Ok(taken)
}

/// Ergebnis des Zurückholens: die Bücher und, wo ein Ordner ohne Buchdaten im Weg
/// lag, wohin er gerettet wurde.
#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct LibraryRestore {
    pub books: Vec<LibraryBook>,
    /// Pfade der beiseitegelegten Ordner ohne Buchdaten (`.verwaist-…`).
    pub rescued: Vec<String>,
}

/// Laufsperre des Abgleichs (`SyncEngine::account_guard`). Wer sie hält, schließt
/// jeden Schreiber im Buchordner aus: Download und Einordnung laufen in einem Lauf
/// (`sync/engine.rs`), die dauerhafte Vormerkung steht in `sync.json`.
type RunGuard<'a> = tokio::sync::MutexGuard<'a, ()>;

#[cfg(test)]
thread_local! {
    /// Testnaht: Ordner, für die der Datenträger keine Datei-Kennung liefert.
    static NO_ID: std::cell::Cell<Option<fn(&Path) -> bool>> = const { std::cell::Cell::new(None) };
    /// Testnaht: zwischen der Prüfung vor einer Bewegung und dem Umbenennen.
    static IN_MOVE: std::cell::Cell<Option<fn(&Path, &Path)>> = const { std::cell::Cell::new(None) };
}

/// Warum ein Ordner nicht als echter Ordner mit Kennung gilt.
#[derive(Debug)]
enum DirFault {
    /// Link, Junction, Reparse-Punkt oder etwas anderes als ein Ordner.
    NotPlain,
    /// Der Datenträger liefert keine Datei-Kennung (etwa FAT, manche Netzlaufwerke).
    NoId,
    Io(std::io::Error),
}

/// Kennung eines echten Ordners, ohne einem Link oder Reparse-Punkt am letzten
/// Namen zu folgen. `Ok(None)`: der Name fehlt sicher.
fn dir_check(
    path: &Path,
) -> Result<Option<crate::managers::model::download::safe::Identity>, DirFault> {
    use crate::managers::model::download::safe;
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(DirFault::Io(e)),
        Ok(m) if !m.file_type().is_dir() => return Err(DirFault::NotPlain),
        Ok(_) => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_BACKUP_SEMANTICS (Ordner öffnen) | FILE_FLAG_OPEN_REPARSE_POINT.
        options.custom_flags(0x0200_0000 | 0x0020_0000);
    }
    let dir = match options.open(path) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) if std::fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_dir()) => {
            return Err(DirFault::NotPlain)
        }
        Err(e) => return Err(DirFault::Io(e)),
    };
    let info = safe::file_info(&dir).map_err(DirFault::Io)?;
    if !info.is_dir || info.reparse {
        return Err(DirFault::NotPlain);
    }
    #[cfg(test)]
    if NO_ID.get().is_some_and(|f| f(path)) {
        return Err(DirFault::NoId);
    }
    info.identity.map(Some).ok_or(DirFault::NoId)
}

/// Kennung eines echten Ordners; `None` bei allem anderen (auch Prüffehlern).
fn dir_identity(path: &Path) -> Option<crate::managers::model::download::safe::Identity> {
    dir_check(path).ok().flatten()
}

/// Name sicher nicht belegt: nur `NotFound` zählt, jeder Prüffehler nicht.
fn surely_missing(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// Ein echter Ordner (kein Link), in dem sicher keine `buch.json` und kein
/// Abgleichstand (`sync.json`) liegen. Reste eines Abgleichs (`*.download`,
/// `*.sync-<PID>`) hindern nicht: das Zurückholen hält die Laufsperre, also schreibt
/// niemand mehr daran (Codex zu lva#1312). Jeder Prüffehler zählt als „nicht verwaist“.
fn is_orphan_folder(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_dir())
        && surely_missing(&dir.join("buch.json"))
        && surely_missing(&dir.join("sync.json"))
}

/// Bibliothek und Papierkorb, wie sie zu Beginn geprüft wurden: echte Ordner ohne
/// Link, Junction oder Reparse-Punkt, mit Kennung. Vor und nach jeder Bewegung wird
/// beides erneut verglichen (Codex zu lva#1312).
struct TrashChain {
    lib: PathBuf,
    lib_id: crate::managers::model::download::safe::Identity,
    trash: PathBuf,
    trash_id: crate::managers::model::download::safe::Identity,
}

impl TrashChain {
    /// `Ok(None)`: es gibt keinen Papierkorb, also nichts zurückzuholen.
    fn open(root: &Path) -> Result<Option<Self>, String> {
        let check = |p: &Path| match dir_check(p) {
            Ok(id) => Ok(id),
            Err(DirFault::NotPlain) => Err(format!(
                "{} ist kein gewöhnlicher Ordner (Link oder Verknüpfung); nichts zurückgeholt.",
                p.display()
            )),
            Err(DirFault::NoId) => Err(no_id_message(&p.display().to_string())),
            Err(DirFault::Io(e)) => Err(format!(
                "{} nicht prüfbar ({e}); nichts zurückgeholt.",
                p.display()
            )),
        };
        let Some(lib_id) = check(root)? else {
            return Ok(None);
        };
        let trash = root.join(TRASH);
        let Some(trash_id) = check(&trash)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            lib: root.to_path_buf(),
            lib_id,
            trash,
            trash_id,
        }))
    }

    /// Bibliothek und Papierkorb sind noch dieselben Ordner.
    fn intact(&self) -> bool {
        dir_identity(&self.lib) == Some(self.lib_id)
            && dir_identity(&self.trash) == Some(self.trash_id)
    }
}

fn no_id_message(what: &str) -> String {
    format!(
        "Der Datenträger liefert keine Datei-Kennung (etwa FAT oder manche Netzlaufwerke); \
         ein Austausch von Ordnern ist dort nicht prüfbar, nicht zurückgeholt: {what}. \
         Die Bibliothek bitte auf einen NTFS- oder APFS-Datenträger legen."
    )
}

/// Ausgang einer geprüften Bewegung.
enum Moved {
    Done,
    /// Vorher geprüft und abgewichen: nichts bewegt.
    Changed,
    /// Umbenennen gescheitert: nichts bewegt.
    Failed(crate::buch_dateien::AtomarFehler),
    /// Bewegt, aber die Prüfung danach weicht ab: nichts weiter tun, Orte melden.
    Unclear,
}

/// Ordner `from` exklusiv nach `to` umbenennen. Unmittelbar davor und danach müssen
/// Bibliothek und Papierkorb dieselben sein und `from` bzw. danach `to` den Ordner
/// `id` nennen (ohne Kennung: nur die Kette).
fn checked_move(
    chain: &TrashChain,
    from: &Path,
    id: Option<crate::managers::model::download::safe::Identity>,
    to: &Path,
) -> Moved {
    if !chain.intact() || id.is_some_and(|id| dir_identity(from) != Some(id)) {
        return Moved::Changed;
    }
    #[cfg(test)]
    if let Some(hook) = IN_MOVE.get() {
        hook(from, to)
    }
    if let Err(e) = crate::buch_dateien::verschieben_atomar(from, to) {
        return Moved::Failed(e);
    }
    let landed = match id {
        Some(id) => dir_identity(to) == Some(id),
        None => surely_missing(from),
    };
    if chain.intact() && landed {
        Moved::Done
    } else {
        Moved::Unclear
    }
}

/// Bücher aus dem Papierkorb zurückholen (lva#1274 B1a, lva#1312). Wer aufruft,
/// hält die Laufsperre des Abgleichs (`_run`). Der Entfernt-Stempel bleibt im
/// zurückgeholten Ordner liegen; erst ein erneutes Entfernen setzt ihn neu.
///
/// Bibliothek, Papierkorb und beteiligte Buchordner werden ohne Linkfolge geprüft,
/// vor und nach jeder Bewegung erneut ([`checked_move`]); es wird nur exklusiv
/// umbenannt. Ein Buch, dessen Kennung belegt ist, bleibt im Papierkorb. Nur ein
/// echter Ordner ohne `buch.json` und `sync.json` wird vorher unverändert
/// beiseitegelegt; das Ergebnis nennt den Ort. Weicht eine Prüfung nach einer
/// Bewegung ab, wird nichts weiter bereinigt, und die Meldung nennt die Orte.
fn restore_in(root: &Path, ids: &[String], _run: &RunGuard<'_>) -> Result<LibraryRestore, String> {
    let _guard = lock();
    let _pages = crate::commands::pages::lock();
    let chain = match TrashChain::open(root)? {
        Some(c) => c,
        None => return Ok(LibraryRestore::default()),
    };
    let mut restored = Vec::new();
    let mut rescued: Vec<String> = Vec::new();
    let mut blocked = Vec::new();
    let mut refused = Vec::new();
    let mut no_id = Vec::new();
    let mut failed = None;
    let mut interrupted = Vec::new();
    for id in ids {
        let Ok(from) = trash_dir(root, id) else {
            failed = Some(format!("Ungültige Kennung: {id}"));
            break;
        };
        let source_id = match dir_check(&from) {
            Ok(None) => continue,
            Ok(Some(i)) => i,
            Err(DirFault::NotPlain) => {
                refused.push(id.clone());
                continue;
            }
            Err(DirFault::NoId) => {
                no_id.push(id.clone());
                continue;
            }
            Err(DirFault::Io(e)) => {
                failed = Some(format!("Papierkorb von {id} nicht prüfbar: {e}"));
                break;
            }
        };
        let to = book_dir(root, id)?;
        let orphan_id = match dir_check(&to) {
            Ok(None) => None,
            Ok(Some(i)) if is_orphan_folder(&to) => Some(i),
            Err(DirFault::NoId) => {
                no_id.push(id.clone());
                continue;
            }
            // Belegt ist alles außer einem sicher fehlenden Namen (auch ein Prüffehler).
            _ => {
                blocked.push(id.clone());
                continue;
            }
        };
        // Unterbrochene endgültige Löschung: nie von selbst fortsetzen und nie ein
        // halb gelöschtes Buch zurückholen. Die Person bestätigt das Löschen erneut.
        match crate::library_layout::loeschung_offen(&from) {
            Ok(false) => {}
            Ok(true) => {
                interrupted.push(id.clone());
                continue;
            }
            Err(e) => {
                failed = Some(e);
                break;
            }
        }
        let places = |extra: &[&Path]| -> String {
            let mut list = vec![from.display().to_string(), to.display().to_string()];
            list.extend(extra.iter().map(|p| p.display().to_string()));
            format!(" Bitte nachsehen: {}.", list.join(", "))
        };
        // Den beiseitegelegten Ordner geprüft an seinen Platz zurück; misslingt das,
        // nennt die Meldung, wo er jetzt liegt.
        let put_back = |aside: &Path, expected, msg: &mut String| {
            if !matches!(
                checked_move(&chain, aside, Some(expected), &to),
                Moved::Done
            ) {
                msg.push_str(&format!(
                    " Der Ordner ohne Buchdaten ließ sich nicht sicher zurücklegen.{}",
                    places(&[aside])
                ));
            }
        };
        #[cfg(test)]
        if orphan_id.is_some() {
            BEFORE_ASIDE.with(|h| {
                if let Some(hook) = h.get() {
                    hook(&from, &to)
                }
            });
        }
        let aside = match orphan_id {
            Some(expected) => match orphan_aside(&chain, &to, id, expected) {
                Ok(a) if is_orphan_folder(&a) => Some((a, expected)),
                Ok(a) => {
                    let mut msg = format!(
                        "Zurückholen von {id} abgebrochen: Der Ordner an seinem Platz wurde \
                         während der Prüfung verändert."
                    );
                    put_back(&a, expected, &mut msg);
                    failed = Some(msg);
                    break;
                }
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            },
            None => None,
        };
        #[cfg(test)]
        if aside.is_some() {
            AFTER_ASIDE.with(|h| {
                if let Some(hook) = h.get() {
                    hook(&from, &to)
                }
            });
        }
        #[cfg(test)]
        BEFORE_MOVE.with(|h| {
            if let Some(hook) = h.get() {
                hook(&from, &to)
            }
        });
        match checked_move(&chain, &from, Some(source_id), &to) {
            Moved::Done => {}
            Moved::Changed => {
                let mut msg = format!(
                    "Zurückholen von {id} abgebrochen: Bibliothek, Papierkorb oder der Ordner \
                     im Papierkorb wurden während der Prüfung ausgetauscht; nichts zurückgeholt."
                );
                if let Some((a, e)) = &aside {
                    put_back(a, *e, &mut msg);
                }
                failed = Some(msg);
                break;
            }
            Moved::Failed(e) => {
                let mut msg = format!("Zurückholen von {id} fehlgeschlagen: {e}");
                if let Some((a, e)) = &aside {
                    put_back(a, *e, &mut msg);
                }
                failed = Some(msg);
                break;
            }
            Moved::Unclear => {
                // Nach einer Abweichung wird nichts mehr geschrieben oder gelöscht, auch
                // kein Rücklauf (lva#1312); die Meldung nennt alle Orte.
                let mut msg = format!(
                    "Zurückholen von {id} abgebrochen: Nach dem Verschieben stimmte die \
                     Prüfung nicht; es wurde ausgetauscht."
                );
                let trash = root.join(TRASH);
                let mut extra: Vec<&Path> = vec![root, trash.as_path()];
                extra.extend(aside.iter().map(|(a, _)| a.as_path()));
                msg.push_str(" Nichts weiter geändert.");
                msg.push_str(&places(&extra));
                failed = Some(msg);
                break;
            }
        }
        if let Some((a, _)) = aside {
            log::warn!("Ordner ohne Buchdaten beiseitegelegt: {}", a.display());
            rescued.push(a.display().to_string());
        }
        if let Some(book) = read_book(&to) {
            restored.push(book);
        }
    }
    // Die Fassungen kamen mit dem Buch zurück (Löschkaskade); auch nach einem Fehler
    // sind schon zurückgeholte Bücher wieder da.
    karte_neu(root);
    // Ein schon Geretteter wird auch nach einem späteren Fehler genannt.
    let saved = |msg: String| {
        if rescued.is_empty() {
            msg
        } else {
            format!("{msg} Beiseitegelegt: {}", rescued.join(", "))
        }
    };
    if let Some(e) = failed {
        return Err(saved(e));
    }
    if !refused.is_empty() {
        return Err(saved(format!(
            "Im Papierkorb kein gewöhnlicher Ordner (Link oder Datei), nicht zurückgeholt: {}",
            refused.join(", ")
        )));
    }
    if !no_id.is_empty() {
        return Err(saved(no_id_message(&no_id.join(", "))));
    }
    if !blocked.is_empty() {
        return Err(saved(format!(
            "Schon wieder vorhanden: {}",
            blocked.join(", ")
        )));
    }
    if !interrupted.is_empty() {
        return Err(saved(format!(
            "Endgültiges Löschen war unterbrochen; bitte im Papierkorb erneut endgültig \
             löschen. Nicht zurückgeholt: {}",
            interrupted.join(", ")
        )));
    }
    Ok(LibraryRestore {
        books: restored,
        rescued,
    })
}

/// Auf die Laufsperre warten (höchstens `wait`), dann zurückholen. Nach einer
/// Zeitüberschreitung bleibt alles im Papierkorb; dort läuft nichts selbsttätig ab.
fn restore_guarded<'a>(
    root: &Path,
    ids: &[String],
    run: impl std::future::Future<Output = RunGuard<'a>>,
    wait: std::time::Duration,
) -> Result<LibraryRestore, String> {
    // Die Frist entsteht erst im Laufzeitkontext (auch außerhalb von `spawn_blocking`).
    let run = tauri::async_runtime::block_on(async move { tokio::time::timeout(wait, run).await })
        .map_err(|_| {
            "Der Abgleich läuft gerade. Nichts wurde zurückgeholt; die Einträge bleiben im \
         Papierkorb. Bitte gleich noch einmal versuchen."
                .to_string()
        })?;
    restore_in(root, ids, &run)
}

/// Den verwaisten Ordner `dir` als `.verwaist-<id>-<ms>[-n]` neben die Bücher legen,
/// geprüft und ohne je zu ersetzen (lva#1274 B1a). Liefert den neuen Pfad.
fn orphan_aside(
    chain: &TrashChain,
    dir: &Path,
    id: &str,
    expected: crate::managers::model::download::safe::Identity,
) -> Result<PathBuf, String> {
    let stamp = now_ms() as i64;
    for n in 0..50u32 {
        let name = if n == 0 {
            format!(".verwaist-{id}-{stamp}")
        } else {
            format!(".verwaist-{id}-{stamp}-{n}")
        };
        let aside = chain.lib.join(name);
        match checked_move(chain, dir, Some(expected), &aside) {
            Moved::Done => return Ok(aside),
            Moved::Failed(crate::buch_dateien::AtomarFehler::Belegt) => continue,
            Moved::Changed => {
                return Err(format!(
                    "Zurückholen von {id} abgebrochen: Der Ordner an seinem Platz wurde \
                     während der Prüfung ausgetauscht oder verändert; nichts geändert."
                ))
            }
            Moved::Failed(e) => {
                return Err(format!(
                    "Zurückholen von {id} abgebrochen: Der Ordner ohne Buchdaten an seinem \
                     Platz lässt sich nicht beiseitelegen ({e}); nichts geändert."
                ))
            }
            Moved::Unclear => {
                return Err(format!(
                    "Zurückholen von {id} abgebrochen: Nach dem Beiseitelegen stimmte die \
                     Prüfung nicht; nichts weiter geändert. Bitte nachsehen: {}, {}.",
                    dir.display(),
                    aside.display()
                ))
            }
        }
    }
    Err(format!(
        "Zurückholen von {id} abgebrochen: kein freier Name zum Beiseitelegen; nichts geändert."
    ))
}

/// Endgültig löschen, nur die ausdrücklich gewählten Bücher (lva#1312, Zuschnitt
/// 0.31): Ohne Auswahl oder mit leerer Auswahl löscht die Bibliothek in ihrem
/// Papierkorb nichts; ein Ablauf nach Zeit findet nicht statt. Jede Wahl ist an die
/// Ordnerkennung gebunden, die die Person in der Liste gesehen hat: ein anderer Ordner
/// unter demselben Namen wird nie gelöscht. Eine unterbrochene Löschung wird nur hier
/// fortgesetzt, wenn die Person das Buch erneut wählt.
///
/// Liefert die Bücher, deren Löschung bestätigt und abgeschlossen ist; nur für sie
/// räumt die Oberfläche Fortschritt und Aufträge ab.
fn purge_in(root: &Path, picks: Option<&[PurgeChoice]>) -> Result<Vec<String>, String> {
    let Some(picks) = picks.filter(|p| !p.is_empty()) else {
        return Ok(Vec::new());
    };
    let _guard = lock();
    // Löschkaskade: die Fassungen gehen mit, ihre Seiten verlassen den Index; der Sync
    // meldet sie danach als gelöscht.
    let Some(data) = root.parent() else {
        return Err("Bibliothek ohne Datenordner; nichts gelöscht.".into());
    };
    let mut deleted = Vec::new();
    for pick in picks {
        let dir = trash_dir(root, &pick.id)?;
        let _pages = crate::commands::pages::lock();
        crate::library_layout::buch_endgueltig_loeschen_mit(
            data,
            &dir,
            pick.folder.as_deref(),
            &folder_token,
        )
        .map_err(|e| format!("could not delete book: {e}"))?;
        deleted.push(pick.id.clone());
    }
    Ok(deleted)
}

/// Bücher in den Papierkorb legen; die Oberfläche bietet „Rückgängig“ an und
/// löscht danach mit [`library_purge`] endgültig.
#[tauri::command]
#[specta::specta]
pub async fn library_trash(app: AppHandle, ids: Vec<String>) -> Result<Vec<PurgeChoice>, String> {
    let _schutz = crate::projekte::versandschutz::bibliothek_schreiben().await;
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

/// Bücher aus dem Papierkorb zurückholen. Vor der Bibliothekssperre hält der
/// Befehl die Laufsperre des Abgleichs (lva#1312, Codex 2): ein laufender Lauf
/// kann den Ordner eines Buchs im Papierkorb neu anlegen, um dort einen Download
/// abzulegen; das Zurückholen soll diesen Ordner nie für verwaist halten oder
/// dem Lauf unter den Füßen wegziehen. Läuft der Abgleich länger, bricht es ab,
/// ohne etwas zu bewegen ([`restore_guarded`]); die Einträge bleiben im Papierkorb.
#[tauri::command]
#[specta::specta]
pub async fn library_restore(app: AppHandle, ids: Vec<String>) -> Result<LibraryRestore, String> {
    let _schutz = crate::projekte::versandschutz::bibliothek_schreiben().await;
    let root = library_root(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let engine = app.state::<crate::sync::SyncEngine>();
        restore_guarded(&root, &ids, engine.account_guard(), SYNC_PAUSE)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Endgültig löschen, nur die gewählten Bücher, jeweils an die Ordnerkennung aus der
/// Papierkorbliste gebunden; ohne Angabe oder mit leerer Liste geschieht nichts (kein
/// Ablauf nach Zeit, lva#1312).
#[tauri::command]
#[specta::specta]
pub async fn library_purge(
    app: AppHandle,
    picks: Option<Vec<PurgeChoice>>,
) -> Result<Vec<String>, String> {
    let _schutz = crate::projekte::versandschutz::bibliothek_schreiben().await;
    let root = library_root(&app)?;
    purge_in(&root, picks.as_deref())
}

/// Lässt der Datenträger der Bibliothek endgültiges Löschen zu? Ohne Ordnerkennung
/// (FAT, exFAT, manche Netzlaufwerke) nur Entfernen in den Papierkorb (lva#1312).
#[tauri::command]
#[specta::specta]
pub fn library_purge_supported(app: AppHandle) -> Result<bool, String> {
    let root = library_root(&app)?;
    Ok(purge_supported(&root))
}

// ---------------------------------------------------------------------------
// Sprachfassungen (lva#344)
// ---------------------------------------------------------------------------

/// Bücher als Sprachfassungen in `target_id` übernehmen (Quellen → Papierkorb).
#[tauri::command]
#[specta::specta]
pub async fn library_join_editions(
    app: AppHandle,
    target_id: String,
    source_ids: Vec<String>,
) -> Result<LibraryBook, String> {
    let _schutz = crate::projekte::versandschutz::bibliothek_schreiben().await;
    let root = library_root(&app)?;
    editions::join_in(&root, &target_id, &source_ids)
}

/// Sprachfassung als eigenes Buch abtrennen. Liefert [verbleibend, neu].
#[tauri::command]
#[specta::specta]
pub async fn library_split_edition(
    app: AppHandle,
    id: String,
    edition_id: String,
    new_primary: Option<String>,
) -> Result<Vec<LibraryBook>, String> {
    let _schutz = crate::projekte::versandschutz::bibliothek_schreiben().await;
    let root = library_root(&app)?;
    let (kept, fresh) = editions::split_in(&root, &id, &edition_id, new_primary.as_deref())?;
    Ok(vec![kept, fresh])
}

/// Sprachfassung löschen (Grabstein; die Dateien bleiben zum Wiederherstellen liegen,
/// der Papierkorb der Bibliothek zeigt und löscht sie nicht).
#[tauri::command]
#[specta::specta]
pub async fn library_remove_edition(
    app: AppHandle,
    id: String,
    edition_id: String,
    new_primary: Option<String>,
) -> Result<LibraryBook, String> {
    let _schutz = crate::projekte::versandschutz::bibliothek_schreiben().await;
    let root = library_root(&app)?;
    editions::remove_in(&root, &id, &edition_id, new_primary.as_deref())
}

/// Gelöschte Sprachfassung zurückholen (neue Kennung `<alt>_r`).
#[tauri::command]
#[specta::specta]
pub async fn library_restore_edition(
    app: AppHandle,
    id: String,
    edition_id: String,
    device: String,
) -> Result<LibraryBook, String> {
    let _schutz = crate::projekte::versandschutz::bibliothek_schreiben().await;
    let root = library_root(&app)?;
    editions::restore_in(&root, &id, &edition_id, &device)
}

#[tauri::command]
#[specta::specta]
pub async fn library_set_primary_edition(
    app: AppHandle,
    id: String,
    edition_id: String,
    device: String,
) -> Result<LibraryBook, String> {
    let _schutz = crate::projekte::versandschutz::bibliothek_schreiben().await;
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
    let hits = open_library_search(Herkunft::Frei, &title, &author, isbn.as_deref(), 8, 6).await?;
    for hit in &hits {
        if let Some(cover) = hit.cover_id {
            cover_merken(None, cover, Some(trefferabdruck(hit)));
        }
    }
    Ok(hits)
}

/// `search.json` abfragen: `fetch` Treffer holen, höchstens `keep` behalten.
async fn open_library_search(
    herkunft: Herkunft<'_>,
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
    let response = abruf(OPEN_LIBRARY_SEARCH, &query, herkunft).await?;
    if !response.status().is_success() {
        return Err(format!("Open Library antwortete mit {}", response.status()));
    }
    parse_search(&response.text().await?, keep)
}

fn valid_work_key(work_key: &str) -> bool {
    work_key
        .strip_prefix("/works/OL")
        .and_then(|r| r.strip_suffix('W'))
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Klappentext eines Werks (`/works/OL…W`).
#[tauri::command]
#[specta::specta]
pub async fn library_description(work_key: String) -> Result<Option<String>, String> {
    if !valid_work_key(&work_key) {
        return Err("Ungültiger Werk-Schlüssel.".into());
    }
    let work_url = format!("https://openlibrary.org{work_key}.json");
    let response = open_library_get(&work_url, &[]).await?;
    if !response.status().is_success() {
        return Ok(None);
    }
    Ok(parse_description(&response.text().await?))
}

/// Vorschaubild für die WebView, ausschließlich über die numerische Cover-ID.
#[tauri::command]
#[specta::specta]
pub async fn library_cover_preview(
    app: AppHandle,
    cover_id: i64,
    id: Option<String>,
) -> Result<String, String> {
    vorschau_frist(async {
        let dir = match id.as_deref() {
            Some(id) => Some(book_dir(&library_root(&app)?, id).map_err(|_| PROJECT)?),
            None => None,
        };
        preview(cover_id, dir.as_deref().zip(id.as_deref())).await
    })
    .await
}

/// Eine Trefferliste fragt viele Vorschauen auf einmal an; höchstens vier laden zugleich.
static VORSCHAUEN: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

async fn vorschau_frist(
    auftrag: impl std::future::Future<Output = Result<String, String>>,
) -> Result<String, String> {
    let stand = profilstand().ok_or(LOCAL_ONLY)?;
    tokio::time::timeout(std::time::Duration::from_secs(20), online(stand, auftrag))
        .await
        .map_err(|_| OFFLINE)?
}

async fn preview(cover_id: i64, buch: Option<(&Path, &str)>) -> Result<String, String> {
    use base64::Engine;
    if cover_id <= 0 {
        return Err(OFFLINE.into());
    }
    // Vor der Prüfung warten: Profil und Bestand gelten im Moment des Versands.
    let _platz = VORSCHAUEN.acquire().await.map_err(|_| OFFLINE)?;
    let url = format!("{OPEN_LIBRARY_COVERS}/id/{cover_id}-M.jpg?default=false");
    let bytes = cover_bytes(&url, Herkunft::Cover(buch, cover_id)).await?;
    let mime = match image_ext(&bytes) {
        Some("jpg") => "image/jpeg",
        Some("png") => "image/png",
        Some("webp")
            if bytes
                .get(12..16)
                .is_some_and(|v| matches!(v, b"VP8 " | b"VP8L" | b"VP8X")) =>
        {
            "image/webp"
        }
        _ => return Err(OFFLINE.into()),
    };
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{mime};base64,{data}"))
}

async fn cover_bytes(url: &str, herkunft: Herkunft<'_>) -> Result<Vec<u8>, String> {
    let response = abruf(url, &[], herkunft).await?;
    if !response.status().is_success() {
        return Err("Für diese Ausgabe gibt es kein Cover.".into());
    }
    if response
        .response
        .content_length()
        .is_some_and(|n| n > MAX_COVER_BYTES as u64)
    {
        return Err("Das Cover ist zu groß.".into());
    }
    online(response.stand, bild_lesen(response.response)).await
}

async fn bild_lesen(mut response: reqwest::Response) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| OFFLINE)? {
        if bytes.len() + chunk.len() > MAX_COVER_BYTES {
            return Err("Das Cover ist zu groß.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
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
    let dir = book_dir(&root, &id).map_err(|_| PROJECT)?;
    fetch_cover(&dir, &id, cover_id, isbn.as_deref()).await
}

async fn fetch_cover(
    dir: &Path,
    id: &str,
    cover_id: Option<i64>,
    isbn: Option<&str>,
) -> Result<LibraryBook, String> {
    let isbn = isbn.and_then(crate::isbn::normalize_isbn);
    let (url, herkunft) = match (cover_id.filter(|c| *c > 0), isbn.as_deref()) {
        (Some(c), _) => (
            format!("{OPEN_LIBRARY_COVERS}/id/{c}-L.jpg"),
            Herkunft::Cover(Some((dir, id)), c),
        ),
        (None, Some(i)) => (
            format!("{OPEN_LIBRARY_COVERS}/isbn/{i}-L.jpg?default=false"),
            Herkunft::Isbn(dir, id, i),
        ),
        _ => return Err("Ohne Cover-Kennung oder ISBN lässt sich kein Cover laden.".into()),
    };
    let bytes = cover_bytes(&url, herkunft).await?;
    let _schutz = crate::projekte::versandschutz::bibliothek_schreiben().await;
    let _guard = lock();
    let mut book = read_book(dir).ok_or("Buch nicht gefunden.")?;
    store_cover(dir, &bytes)?;
    book.cover_source = "openlibrary".into();
    write_book(dir, &book)?;
    read_book(dir).ok_or_else(|| "Buch unlesbar.".into())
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
    let dir = book_dir(&root, &id).map_err(|e| if online { PROJECT.into() } else { e })?;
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
    online_candidates(&dir, &book, out).await
}

async fn online_candidates(
    dir: &Path,
    book: &LibraryBook,
    mut out: Vec<CoverCandidate>,
) -> Result<Vec<CoverCandidate>, String> {
    profilstand().ok_or(LOCAL_ONLY)?;
    let herkunft = Herkunft::Suche(dir, book);
    let author = book.authors.join(" ");
    let mut hits = Vec::new();
    if let Some(isbn) = book.isbn.as_deref().and_then(crate::isbn::normalize_isbn) {
        // Scheitert die ISBN-Suche, hilft die Titelsuche trotzdem weiter.
        match open_library_search(herkunft, &book.title, &author, Some(&isbn), 8, 8).await {
            Ok(gefunden) => hits.extend(gefunden),
            Err(e) if e == LOCAL_ONLY || e == PROJECT => return Err(e),
            Err(_) => {}
        }
    }
    hits.extend(open_library_search(herkunft, &book.title, &author, None, 20, 20).await?);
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
        match abruf(&url, &[("limit", "40".into())], herkunft).await {
            Ok(response) if response.status().is_success() => match response.text().await {
                Ok(body) => out.extend(parse_edition_covers(&body)),
                Err(e) if e == LOCAL_ONLY => return Err(e),
                Err(_) => {}
            },
            Err(e) if e == LOCAL_ONLY || e == PROJECT => return Err(e),
            _ => {}
        }
    }
    let out = dedupe_covers(out);
    for cover in out.iter().filter_map(|c| c.cover_id) {
        cover_merken(Some(&book.id), cover, None);
    }
    Ok(out)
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
    let dir = book_dir(&root, &id)?;
    tauri::async_runtime::spawn_blocking(move || audio_import_core(&dir, &source, &ext))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
thread_local! {
    /// Test: läuft zwischen Ablage der Audiodatei und Bucheintrag.
    static AFTER_PLACE: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
}

/// Kern von [`library_audio_import`], ohne App-Handle prüfbar.
fn audio_import_core(dir: &Path, source: &Path, ext: &str) -> Result<LibraryBook, String> {
    // Buchsperre über den ganzen Import: parallele Importe ins selbe Buch überholen
    // sich nicht (lva#1284).
    let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let locks = book_locks(&[id.as_str()]);
    let _book_guards: Vec<_> = locks
        .iter()
        .map(|l| l.lock().unwrap_or_else(|e| e.into_inner()))
        .collect();
    let (_, audio_dir) = present_audio_dir(dir)?;
    #[cfg(test)]
    AFTER_FIRST_READ.with(|h| {
        if let Some(hook) = h.take() {
            hook(dir)
        }
    });
    let file = format!("hoerbuch.{ext}");
    let target = audio_dir.join(&file);
    let place = || -> Result<(), String> {
        // Erst vollständig kopieren, dann umbenennen: ein Abbruch hinterlässt
        // keine halbe Datei unter dem endgültigen Namen.
        // Altes Hörbuch erst entfernen, wenn das neue an seinem Platz ist.
        // Eigene Zwischendatei, nur neu angelegt (lva#1284); scheitert der Import,
        // entfernt er genau diese eigene Kopie.
        let tmp = audio_dir.join(format!(".hoerbuch-{}.part", now_ms() as i64));
        copy_new(source, &tmp).map_err(|e| format!("Kopieren fehlgeschlagen: {e}"))?;
        std::fs::rename(&tmp, &target).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })?;
        Ok(())
    };
    place()?;
    #[cfg(test)]
    AFTER_PLACE.with(|h| {
        if let Some(hook) = h.take() {
            hook(dir)
        }
    });
    let _guard = lock();
    let mut book = import_target_book(dir)?;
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
    write_book(dir, &book)?;
    let saved = read_book(dir).ok_or("Buch unlesbar.")?;
    clear_previous_single(&audio_dir, &file, &previous_files, &saved);
    Ok(saved)
}

/// Nach geschriebenem und gelesenem Bucheintrag (lva#1284): nur `hoerbuch.*`, die im
/// alten Eintrag standen und auf die keine Fassung mehr zeigt. `hoerbuch.pdf` und
/// Unbekanntes bleiben liegen.
fn clear_previous_single(audio_dir: &Path, current: &str, previous: &[String], book: &LibraryBook) {
    // Ohne Groß-/Kleinschreibung: unter NTFS ist `hoerbuch.MP3` dieselbe Datei
    // wie `hoerbuch.mp3`.
    let referenced: Vec<String> = editions::all_tracks(book).into_iter().map(|t| t.file).collect();
    for name in previous {
        let path = audio_dir.join(name);
        let ours = !name.eq_ignore_ascii_case(current)
            && !names_contain(&referenced, name)
            && plain_name(name)
            && path.file_stem().is_some_and(|s| s == "hoerbuch")
            && audio_ext(&path).is_ok();
        if ours && std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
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
    // Die Laufsperre gehört dem Hintergrundauftrag, nicht dem Befehl: sie gilt genau
    // so lange, wie der Import arbeitet.
    tauri::async_runtime::spawn_blocking(move || {
        let engine = app.state::<crate::sync::SyncEngine>();
        let dir = book_dir(&root, &id)?;
        let run = tauri::async_runtime::block_on(pause_sync(&engine, &dir, SYNC_PAUSE))?;
        import_tracks_with(&root, &id, &sources, append, run.is_some())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// So lange wartet ein Mehrteilimport auf einen laufenden Abgleich.
const SYNC_PAUSE: std::time::Duration = std::time::Duration::from_secs(60);

/// Hält den Abgleich für die Dauer eines Mehrteilimports an (lva#1284): ein Lauf
/// arbeitet eine früher gelesene Auftragsliste ab, die in `sync.json` nicht mehr
/// stehen muss, und könnte sonst eine neue Aufnahme durch eine alte ersetzen. Nicht
/// gewartet wird nur bei einem Buch ohne `sync.json`, ohne Ordner `audio` und ohne
/// eingetragene Aufnahme (gerade angelegt). Ob das beim Import noch stimmt, prüft
/// [`import_tracks_with`] unter der Bibliothekssperre.
async fn pause_sync<'a>(
    engine: &'a crate::sync::SyncEngine,
    dir: &Path,
    limit: std::time::Duration,
) -> Result<Option<tokio::sync::MutexGuard<'a, ()>>, String> {
    let missing = |name: &str| dir.join(name).try_exists().is_ok_and(|there| !there);
    let fresh = missing("sync.json")
        && missing("audio")
        && read_book(dir).is_some_and(|b| editions::all_tracks(&b).is_empty());
    if fresh {
        return Ok(None);
    }
    tokio::time::timeout(limit, engine.account_guard())
        .await
        .map(Some)
        .map_err(|_| {
            "Der Abgleich läuft gerade. Das Hörbuch wurde nicht geändert; bitte danach erneut importieren."
                .to_string()
        })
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
    // Übergangsweise gesperrt (lva#1297): Vor jeder Änderung ablehnen, auch ohne
    // den Bibliotheksordner anzulegen. Die Oberfläche übersetzt den Code.
    let _ = (app, target_id, source_ids, replace);
    merge_disabled()
}

/// Fehlercode, solange das Zusammenführen gesperrt ist (lva#1297).
pub const MERGE_DISABLED: &str = "library_merge_disabled";

/// Lehnt das Zusammenführen ab, ohne etwas zu lesen oder zu schreiben.
fn merge_disabled() -> Result<LibraryBook, String> {
    Err(MERGE_DISABLED.to_string())
}

/// Zusammenführen wie in 0.31.27 (Hotfix A, lva#1284): eigene, unveränderte Fassung
/// des alten Commit-Helfers; Nachbesserung des Zusammenführens folgt mit B1.
/// Legt die gestagten Dateien in `audio_dir` und schreibt dann (`write`) die
/// buch.json. Bei `replace` werden die alten Teile vorher nur beiseite
/// gelegt (`.alt-…`) und erst nach erfolgreichem Schreiben gelöscht. Jeder
/// Fehler rollt zurück: neue Dateien gehen zurück in `stage`, alte an ihren
/// Platz. Ein vorhandenes Ziel wird nie überschrieben. Gibt Meldungen über
/// Aufräumfehler zurück (das Ergebnis selbst steht dann).
// Bleibt für die Nachbesserung in B1 (lva#1297); bis dahin gesperrt.
#[cfg_attr(not(test), allow(dead_code))]
fn merge_commit_staged(
    audio_dir: &Path,
    stage: &Path,
    files: &[String],
    replace: bool,
    write: impl FnOnce() -> Result<(), String>,
) -> Result<Vec<String>, String> {
    let alt = audio_dir.join(format!(".alt-{}", now_ms() as i64));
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
        let _ = std::fs::remove_dir(&alt);
        if failed.is_empty() {
            err
        } else {
            format!("{err} (Zurückrollen unvollständig: {})", failed.join("; "))
        }
    };
    if replace {
        std::fs::create_dir_all(&alt).map_err(|e| e.to_string())?;
        for entry in std::fs::read_dir(audio_dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if !is_audio_part(&path) {
                continue;
            }
            let to = alt.join(entry.file_name());
            if let Err(e) = std::fs::rename(&path, &to) {
                return Err(undo(&parked, &placed, e.to_string()));
            }
            parked.push((path, to));
        }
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
        if let Err(e) = std::fs::remove_dir_all(&alt) {
            warnings.push(format!("Alte Hörbuch-Dateien nicht gelöscht: {e}"));
        }
    }
    Ok(warnings)
}

/// Verschiebt eine Datei, ohne je etwas zu ersetzen (lva#1297, Punkte 7–9): ein
/// einziges Umbenennen ohne Ersetzen. Über Laufwerksgrenzen wird nicht kopiert,
/// sondern abgelehnt (Zuschnitt B1a, Codex zu lva#1312); die Datei bleibt, wo sie ist.
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    move_file_via(from, to, crate::buch_dateien::verschieben_atomar)
}

/// Kern von [`move_file`]; Tests geben das Umbenennen vor.
fn move_file_via(
    from: &Path,
    to: &Path,
    rename: impl Fn(&Path, &Path) -> Result<(), crate::buch_dateien::AtomarFehler>,
) -> Result<(), String> {
    use crate::buch_dateien::AtomarFehler;
    rename(from, to).map_err(|e| match e {
        AtomarFehler::Belegt => format!(
            "Verschieben abgebrochen: \u{201e}{}\u{201c} gibt es schon; nichts ersetzt.",
            to.display()
        ),
        AtomarFehler::AndererDatentraeger => format!(
            "Verschieben abgebrochen: \u{201e}{}\u{201c} und \u{201e}{}\u{201c} liegen auf \
             verschiedenen Datenträgern. Über Laufwerksgrenzen wird nicht verschoben; \
             nichts geändert.",
            from.display(),
            to.display()
        ),
        e => format!("Verschieben fehlgeschlagen: {e}; nichts geändert."),
    })
}

// Bleibt für die Nachbesserung in B1 (lva#1297); bis dahin gesperrt.
#[cfg_attr(not(test), allow(dead_code))]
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
    let target_audio = if replace { None } else { target.audio.take() };
    let previous_narrator = target.audio.take().and_then(|a| a.narrator);
    let target_audio_dir = target_dir.join("audio");
    std::fs::create_dir_all(&target_audio_dir).map_err(|e| e.to_string())?;
    let mut tracks = target_audio.as_ref().map(tracks_of).unwrap_or_default();
    let mut number = if replace {
        1
    } else {
        next_part_number(&target_audio_dir, &tracks)
    };
    let stage = target_audio_dir.join(format!(".neu-{}", now_ms() as i64));
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    // Zurückrollen ersetzt nie. Der eigene Zwischenordner weicht nur leer
    // (`remove_dir`); scheitert ein Rückweg, bleibt er samt Inhalt und wird genannt.
    let rollback = |moved: &[(PathBuf, PathBuf)]| -> String {
        #[cfg(test)]
        VOR_RUECKLAUF.with(|h| {
            if let Some(hook) = h.get() {
                hook(moved)
            }
        });
        let mut failed = Vec::new();
        for (from, to) in moved.iter().rev() {
            if let Err(e) = move_file(to, from) {
                log::warn!("Zurückrollen von {} fehlgeschlagen: {e}", from.display());
                failed.push(e);
            }
        }
        if failed.is_empty() && std::fs::remove_dir(&stage).is_ok() {
            return String::new();
        }
        format!(
            " (Zurückrollen unvollständig, Dateien liegen in {}: {})",
            stage.display(),
            failed.join("; ")
        )
    };
    let mut added: Vec<AudioTrack> = Vec::new();
    for (dir, book) in &sources {
        let audio = book.audio.as_ref().expect("oben geprüft");
        for track in tracks_of(audio) {
            let from = dir.join("audio").join(&track.file);
            if !from.is_file() {
                let undo = rollback(&moved);
                return Err(format!(
                    "Die Datei \u{201e}{}\u{201c} von \u{201e}{}\u{201c} fehlt.{undo}",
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
                let undo = rollback(&moved);
                return Err(format!("{e}{undo}"));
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
    let warnings = match merge_commit_staged(&target_audio_dir, &stage, &files, replace, || {
        write_book(&target_dir, &target)
    }) {
        Ok(w) => w,
        Err(e) => {
            let undo = rollback(&moved);
            return Err(format!("{e}{undo}"));
        }
    };
    // Leer nach dem Ablegen; sonst bleibt der Rest liegen.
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

/// Ein Buch im Abgleich aus dem Papierkorb `from` an seinen Platz `to` holen
/// (lva#1312): exklusiv umbenennen, Bibliothek, Papierkorb und Ordner unmittelbar davor
/// und danach an ihrer Kennung prüfen. Fehler: Meldung und, ob nach einer Abweichung
/// nichts mehr geschrieben werden darf (`true`). Ohne Kennung des Datenträgers wird
/// exklusiv und ohne Linkfolge verschoben. Ohne Ordner am Namen geschieht nichts.
pub(crate) fn sync_untrash(root: &Path, from: &Path, to: &Path) -> Result<(), (String, bool)> {
    let no_id = |p: &Path| matches!(dir_check(p), Err(DirFault::NoId));
    let soft = |m: String| (m, false);
    let source = match dir_check(from) {
        Ok(None) => return Ok(()),
        Ok(Some(i)) => Some(i),
        Err(DirFault::NoId) => None,
        Err(DirFault::NotPlain) => {
            return Err(soft(format!(
                "{} ist kein gewöhnlicher Ordner; nichts zurückgeholt.",
                from.display()
            )))
        }
        Err(DirFault::Io(e)) => {
            return Err(soft(format!(
                "{} nicht prüfbar ({e}); nichts zurückgeholt.",
                from.display()
            )))
        }
    };
    let moved = |e| soft(format!("Buch aus dem Papierkorb zurückholen: {e}"));
    if source.is_none() || no_id(root) || no_id(&root.join(TRASH)) {
        return ohne_kennung_bewegen(root, from, to);
    }
    let Some(chain) = TrashChain::open(root).map_err(soft)? else {
        return Err(soft(
            "Papierkorb nicht prüfbar; nichts zurückgeholt.".into(),
        ));
    };
    match checked_move(&chain, from, source, to) {
        Moved::Done => Ok(()),
        Moved::Changed => Err(soft(format!(
            "{} hat sich vor dem Zurückholen geändert; nichts zurückgeholt.",
            from.display()
        ))),
        Moved::Failed(e) => Err(moved(e)),
        Moved::Unclear => Err((
            format!(
                "Nach dem Zurückholen weicht ein Ordner ab; nichts weiter geändert. Bitte \
                 nachsehen: {}, {}, {}, {}.",
                from.display(),
                to.display(),
                root.display(),
                root.join(TRASH).display()
            ),
            true,
        )),
    }
}

/// Ohne Kennung des Datenträgers (lva#1312 C11): Bibliothek und Papierkorb müssen
/// trotzdem echte Ordner sein, kein Link und kein Reparse-Punkt. Geprüft wird
/// unmittelbar vor und nach jeder Bewegung ohne Kennung.
fn kette_ohne_kennung(root: &Path) -> Result<(), String> {
    for p in [root.to_path_buf(), root.join(TRASH)] {
        match dir_check(&p) {
            Ok(Some(_)) | Err(DirFault::NoId) => {}
            Ok(None) => return Err(format!("{} fehlt.", p.display())),
            Err(DirFault::NotPlain) => {
                return Err(format!("{} ist kein gewöhnlicher Ordner.", p.display()))
            }
            Err(DirFault::Io(e)) => return Err(format!("{} nicht prüfbar: {e}.", p.display())),
        }
    }
    Ok(())
}

/// Ohne Kennung exklusiv und ohne Linkfolge verschieben, mit der Prüfung der Kette
/// davor und danach (lva#1312 C11). Nach der Bewegung ist eine Abweichung ein Halt.
fn ohne_kennung_bewegen(root: &Path, from: &Path, to: &Path) -> Result<(), (String, bool)> {
    kette_ohne_kennung(root).map_err(|e| (format!("{e} Nichts bewegt."), false))?;
    crate::buch_dateien::verschieben_atomar(from, to)
        .map_err(|e| (format!("Verschieben fehlgeschlagen: {e}"), false))?;
    kette_ohne_kennung(root).map_err(|e| {
        (
            format!(
                "Nach dem Verschieben weicht ein Ordner ab ({e}); nichts weiter geändert. \
                 Bitte nachsehen: {}, {}.",
                from.display(),
                to.display()
            ),
            true,
        )
    })
}

/// Ein Buch im Abgleich (Grabstein) in den Papierkorb legen (lva#1312 C10): exklusiv
/// umbenennen, nie einen Eintrag ersetzen (belegt: neuer Name mit Zeitstempel),
/// Bibliothek, Papierkorb und Ordner davor und danach an ihrer Kennung prüfen.
/// Ohne Ordner am Namen geschieht nichts.
pub(crate) fn sync_trash(root: &Path, dir: &Path, name: &str) -> Result<(), (String, bool)> {
    let soft = |m: String| (m, false);
    let source = match dir_check(dir) {
        Ok(None) => return Ok(()),
        Ok(Some(i)) => Some(i),
        Err(DirFault::NoId) => None,
        Err(DirFault::NotPlain) => {
            return Err(soft(format!(
                "{} ist kein gewöhnlicher Ordner; nichts entfernt.",
                dir.display()
            )))
        }
        Err(DirFault::Io(e)) => {
            return Err(soft(format!(
                "{} nicht prüfbar ({e}); nichts entfernt.",
                dir.display()
            )))
        }
    };
    let trash = root.join(TRASH);
    match std::fs::create_dir(&trash) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => {
            return Err(soft(format!(
                "Papierkorb nicht anlegbar: {e}; nichts entfernt."
            )))
        }
    }
    let mut to = trash.join(name);
    if !surely_missing(&to) {
        to = trash.join(format!("{name}-{}", now_ms() as i64));
    }
    let no_id = |p: &Path| matches!(dir_check(p), Err(DirFault::NoId));
    if source.is_none() || no_id(root) || no_id(&trash) {
        return ohne_kennung_bewegen(root, dir, &to);
    }
    let Some(chain) = TrashChain::open(root).map_err(soft)? else {
        return Err(soft("Papierkorb nicht prüfbar; nichts entfernt.".into()));
    };
    match checked_move(&chain, dir, source, &to) {
        Moved::Done => Ok(()),
        Moved::Changed => Err(soft(format!(
            "{} hat sich vor dem Entfernen geändert; nichts entfernt.",
            dir.display()
        ))),
        Moved::Failed(e) => Err(soft(format!("Buch in den Papierkorb legen: {e}"))),
        Moved::Unclear => Err((
            format!(
                "Nach dem Entfernen weicht ein Ordner ab; nichts weiter geändert. Bitte \
                 nachsehen: {}, {}, {}.",
                dir.display(),
                to.display(),
                trash.display()
            ),
            true,
        )),
    }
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
    /// Zurückholen mit einer tatsächlich gehaltenen (frischen) Laufsperre.
    fn restore_t(root: &Path, ids: &[String]) -> Result<LibraryRestore, String> {
        let run = tokio::sync::Mutex::new(());
        let guard = run.blocking_lock();
        restore_in(root, ids, &guard)
    }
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
        assert!(err.starts_with("Audiodatei geändert"), "{err}");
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

    /// NTFS: `hoerbuch.MP3` im alten Eintrag ist dieselbe Datei wie die neue
    /// `hoerbuch.mp3` und bleibt; ebenso ein noch verwiesener Name in anderer Schreibung.
    #[test]
    fn clear_previous_single_ignores_case() {
        let dir = import_dir("gross-klein");
        let audio = dir.join("audio");
        std::fs::write(audio.join("hoerbuch.MP3"), b"neu").unwrap();
        std::fs::write(audio.join("hoerbuch.m4b"), b"alt").unwrap();
        let mut book = LibraryBook { id: "book_9".into(), ..Default::default() };
        book.editions = vec![];
        book.audio = Some(AudioVersion { file: "HOERBUCH.M4B".into(), ..Default::default() });
        clear_previous_single(&audio, "hoerbuch.mp3", &["hoerbuch.MP3".into(), "hoerbuch.m4b".into()], &book);
        assert!(audio.join("hoerbuch.MP3").is_file(), "gleiche Datei unter NTFS");
        assert!(audio.join("hoerbuch.m4b").is_file(), "noch verwiesen");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Eigene Teilkopie weg, ein vorhandenes Ziel bleibt unberührt.
    #[test]
    fn copy_new_removes_only_its_own_partial_copy() {
        let dir = import_dir("kopie");
        let fremd = dir.join("fremd.mp3");
        std::fs::write(&fremd, b"fremd").unwrap();
        let src = dir.join("q.mp3");
        std::fs::write(&src, b"q").unwrap();
        assert!(copy_new(&src, &fremd).is_err());
        assert_eq!(std::fs::read(&fremd).unwrap(), b"fremd");
        let own = dir.join("eigen.mp3");
        assert!(copy_new(&dir.join("fehlt.mp3"), &own).is_err());
        assert!(!own.exists(), "eigene leere Kopie entfernt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Nach erfolgreichem Einzelimport weichen nur `hoerbuch.*`, die im alten Eintrag
    /// standen; `hoerbuch.pdf`, unregistrierte und noch verwiesene bleiben.
    #[test]
    fn single_import_clears_only_previously_registered_audio() {
        let dir = import_dir("einzel-alt");
        let audio = dir.join("audio");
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
        let book = audio_import_core(&dir, &src, "mp3").unwrap();
        assert_eq!(book.audio.unwrap().file, "hoerbuch.mp3");
        assert!(!audio.join("hoerbuch.m4b").exists(), "registriert: weg");
        for kept in ["hoerbuch.pdf", "hoerbuch.wav", "teil_001.mp3"] {
            assert!(audio.join(kept).is_file(), "{kept} bleibt");
        }
        let _ = std::fs::remove_dir_all(&dir);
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
        let err = restore_t(&root, &[id.to_string()]).unwrap_err();
        assert!(err.contains(id), "{err}");
        assert_eq!(std::fs::read(root.join(id).join("buch.json")).unwrap(), b"{kaputt");
        assert!(trash.join("buch.json").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn trashed_book(root: &Path, id: &str, title: &str) -> PathBuf {
        let trash = root.join(TRASH).join(id);
        std::fs::create_dir_all(&trash).unwrap();
        write_book(
            &trash,
            &LibraryBook {
                id: id.into(),
                title: title.into(),
                ..Default::default()
            },
        )
        .unwrap();
        trash
    }

    fn aside_dirs(root: &Path, id: &str) -> Vec<PathBuf> {
        std::fs::read_dir(root)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(&format!(".verwaist-{id}-"))
            })
            .map(|e| e.path())
            .collect()
    }

    /// B1a: Ein echter Ordner ohne Buchdaten wird beiseitegelegt, das Buch kommt
    /// zurück, und das Ergebnis nennt den Rettungsort.
    #[test]
    fn restore_sets_an_orphan_folder_aside_and_reports_where() {
        let root = import_dir("rueckholen-verwaist");
        let id = "book_2";
        trashed_book(&root, id, "Zurück");
        std::fs::create_dir_all(root.join(id).join("audio")).unwrap();
        std::fs::write(root.join(id).join("audio").join("teil_001.mp3"), b"rest").unwrap();
        let r = restore_t(&root, &[id.to_string()]).unwrap();
        assert_eq!(r.books.len(), 1);
        assert_eq!(read_book(&root.join(id)).unwrap().title, "Zurück");
        let aside = aside_dirs(&root, id);
        assert_eq!(aside.len(), 1);
        assert_eq!(r.rescued, vec![aside[0].display().to_string()]);
        assert_eq!(
            std::fs::read(aside[0].join("audio").join("teil_001.mp3")).unwrap(),
            b"rest"
        );
        assert!(
            list_books(&root).iter().all(|b| b.id == id),
            "Rettung zählt nicht als Buch"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Gegenproben: Datei am Platz, Abgleichstand (wartender Abgleich), Link als
    /// Buchdaten oder als Ordner. Alles blockiert, nichts ändert sich.
    #[test]
    fn restore_blocks_on_anything_but_a_surely_orphaned_folder() {
        type Setup = fn(&Path);
        let cases: Vec<(&str, Setup)> = vec![
            ("datei", |p: &Path| std::fs::write(p, b"datei").unwrap()),
            ("abgleich", |p: &Path| {
                std::fs::create_dir_all(p).unwrap();
                std::fs::write(p.join("sync.json"), b"{}").unwrap();
            }),
            #[cfg(unix)]
            ("buchdaten-link", |p: &Path| {
                std::fs::create_dir_all(p).unwrap();
                std::os::unix::fs::symlink(p.join("nirgends.json"), p.join("buch.json")).unwrap();
            }),
            #[cfg(unix)]
            ("ordner-link", |p: &Path| {
                let echt = p.with_file_name("echt");
                std::fs::create_dir_all(&echt).unwrap();
                std::os::unix::fs::symlink(&echt, p).unwrap();
            }),
        ];
        for (name, setup) in cases {
            let root = import_dir(&format!("rueckholen-block-{name}"));
            let id = "book_2";
            let trash = trashed_book(&root, id, "Zurück");
            let target = root.join(id);
            setup(&target);
            let before = std::fs::symlink_metadata(&target).unwrap().file_type();
            let err = restore_t(&root, &[id.to_string()]).unwrap_err();
            assert!(err.contains(id), "{name}: {err}");
            assert_eq!(
                std::fs::symlink_metadata(&target).unwrap().file_type(),
                before,
                "{name}"
            );
            assert!(trash.join("buch.json").is_file(), "{name}");
            assert!(aside_dirs(&root, id).is_empty(), "{name}");
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    fn occupy_target(_from: &Path, to: &Path) {
        std::fs::write(to, b"konkurrent").unwrap();
    }

    fn take_trash_away(from: &Path, _to: &Path) {
        std::fs::rename(from, from.with_file_name("weg")).unwrap();
    }

    /// Scheitert das Zurückholen nach dem Beiseitelegen: Mit freiem Platz kommt der
    /// Ordner zurück. Belegt ein Konkurrent den Platz, wird er nicht ersetzt, und die
    /// Meldung nennt den Rettungsort.
    #[test]
    fn restore_failure_after_setting_aside_puts_back_or_names_the_rescue() {
        for (name, hook, back) in [
            ("zurueck", take_trash_away as fn(&Path, &Path), true),
            ("konkurrent", occupy_target as fn(&Path, &Path), false),
        ] {
            let root = import_dir(&format!("rueckholen-rueckweg-{name}"));
            let id = "book_2";
            trashed_book(&root, id, "Zurück");
            std::fs::create_dir_all(root.join(id).join("audio")).unwrap();
            std::fs::write(root.join(id).join("audio").join("teil_001.mp3"), b"rest").unwrap();
            AFTER_ASIDE.with(|h| h.set(Some(hook)));
            let err = restore_t(&root, &[id.to_string()]).unwrap_err();
            AFTER_ASIDE.with(|h| h.set(None));
            assert!(err.contains(id), "{name}: {err}");
            if back {
                assert_eq!(
                    std::fs::read(root.join(id).join("audio").join("teil_001.mp3")).unwrap(),
                    b"rest",
                    "{name}"
                );
                assert!(aside_dirs(&root, id).is_empty(), "{name}");
            } else {
                assert_eq!(
                    std::fs::read(root.join(id)).unwrap(),
                    b"konkurrent",
                    "{name}"
                );
                let aside = aside_dirs(&root, id);
                assert_eq!(aside.len(), 1, "{name}");
                assert!(
                    err.contains(&aside[0].display().to_string()),
                    "{name}: {err}"
                );
                assert_eq!(
                    std::fs::read(aside[0].join("audio").join("teil_001.mp3")).unwrap(),
                    b"rest"
                );
                assert!(root.join(TRASH).join(id).join("buch.json").is_file());
            }
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    fn swap_target_dir(_from: &Path, to: &Path) {
        std::fs::rename(to, to.with_file_name("geprueft")).unwrap();
        std::fs::create_dir_all(to).unwrap();
        std::fs::write(to.join("fremd.txt"), b"fremd").unwrap();
    }

    fn swap_trash_dir(from: &Path, _to: &Path) {
        std::fs::rename(from, from.with_file_name("geprueft")).unwrap();
        std::fs::create_dir_all(from).unwrap();
        std::fs::write(from.join("fremd.txt"), b"fremd").unwrap();
    }

    /// Codex 3 (lva#1312): Wird der geprüfte Ordner am Platz des Buchs oder im
    /// Papierkorb vor dem Verschieben ausgetauscht, bricht das Zurückholen ab, legt
    /// alles an seinen Ort zurück und löscht nichts.
    #[test]
    fn restore_refuses_swapped_folders_and_puts_everything_back() {
        // Ordner am Platz des Buchs ausgetauscht.
        let root = import_dir("rueckholen-tausch-ziel");
        let id = "book_2";
        let trash = trashed_book(&root, id, "Zurück");
        std::fs::create_dir_all(root.join(id).join("audio")).unwrap();
        std::fs::write(root.join(id).join("audio").join("teil_001.mp3"), b"rest").unwrap();
        BEFORE_ASIDE.with(|h| h.set(Some(swap_target_dir)));
        let err = restore_t(&root, &[id.to_string()]).unwrap_err();
        BEFORE_ASIDE.with(|h| h.set(None));
        assert!(err.contains("ausgetauscht"), "{err}");
        assert_eq!(
            std::fs::read(root.join(id).join("fremd.txt")).unwrap(),
            b"fremd"
        );
        assert_eq!(
            std::fs::read(root.join("geprueft").join("audio").join("teil_001.mp3")).unwrap(),
            b"rest"
        );
        assert!(aside_dirs(&root, id).is_empty());
        assert!(trash.join("buch.json").is_file());
        let _ = std::fs::remove_dir_all(&root);

        // Ordner im Papierkorb ausgetauscht.
        let root = import_dir("rueckholen-tausch-korb");
        let trash = trashed_book(&root, id, "Zurück");
        BEFORE_MOVE.with(|h| h.set(Some(swap_trash_dir)));
        let err = restore_t(&root, &[id.to_string()]).unwrap_err();
        BEFORE_MOVE.with(|h| h.set(None));
        assert!(err.contains("ausgetauscht"), "{err}");
        assert!(surely_missing(&root.join(id)), "nichts am Platz des Buchs");
        assert_eq!(std::fs::read(trash.join("fremd.txt")).unwrap(), b"fremd");
        assert!(trash.with_file_name("geprueft").join("buch.json").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Codex 3: Ein Link im Papierkorb wird nie zurückgeholt; Link und sein Ziel
    /// samt Ablaufstempel bleiben unberührt, die Meldung nennt das Buch.
    #[cfg(unix)]
    #[test]
    fn restore_refuses_a_link_in_the_trash() {
        let root = import_dir("rueckholen-link");
        let id = "book_2";
        let real = root.join("anderswo");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join(TRASH_STAMP), b"1").unwrap();
        std::fs::create_dir_all(root.join(TRASH)).unwrap();
        std::os::unix::fs::symlink(&real, root.join(TRASH).join(id)).unwrap();
        let err = restore_t(&root, &[id.to_string()]).unwrap_err();
        assert!(
            err.contains(id) && err.contains("kein gewöhnlicher Ordner"),
            "{err}"
        );
        assert!(std::fs::symlink_metadata(root.join(TRASH).join(id))
            .unwrap()
            .file_type()
            .is_symlink());
        assert!(real.join(TRASH_STAMP).is_file());
        assert!(surely_missing(&root.join(id)));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Uralter, gültiger Stempel: früher wäre der Eintrag abgelaufen, jetzt nie (lva#1312).
    fn old_stamp(dir: &Path) {
        std::fs::write(dir.join(TRASH_STAMP), b"1").unwrap();
    }

    /// Wie die Oberfläche: jede Wahl mit der Ordnerkennung, die die Liste gerade zeigt.
    /// Löschabsicht, wie `buch_endgueltig_loeschen` sie schreibt: mit der Kennung
    /// des Papierkorb-Ordners.
    fn absicht_mit_kennung(root: &Path, id: &str) -> String {
        let token = folder_token(&root.join(TRASH).join(id)).unwrap().unwrap();
        serde_json::json!({ "buch": id, "seiten": [], "ordner": token }).to_string()
    }

    fn purge_ids(root: &Path, ids: &[String]) -> Result<Vec<String>, String> {
        let picks: Vec<PurgeChoice> = ids
            .iter()
            .map(|id| PurgeChoice {
                id: id.clone(),
                // Wie die Liste im Papierkorb: Ordner, Löschort, sonst die Absicht.
                folder: trash_list_in(root)
                    .into_iter()
                    .find(|e| &e.book.id == id)
                    .and_then(|e| e.folder)
                    .or_else(|| folder_token(&root.join(TRASH).join(id)).ok().flatten()),
            })
            .collect();
        purge_in(root, Some(&picks))
    }

    fn free_run() -> tokio::sync::Mutex<()> {
        tokio::sync::Mutex::new(())
    }

    fn restore_free(root: &Path, ids: &[String]) -> Result<LibraryRestore, String> {
        let run = free_run();
        restore_guarded(root, ids, run.lock(), std::time::Duration::from_secs(5))
    }

    /// Bibliothek oder Papierkorb als Link: nichts wird bewegt, nichts am Linkziel.
    #[cfg(unix)]
    #[test]
    fn restore_refuses_a_linked_library_or_trash() {
        // Papierkorb als Link auf einen fremden Ordner mit einem Eintrag samt Stempel.
        let root = scratch("rueck-korb-link");
        let foreign = root.with_file_name("fremd");
        std::fs::create_dir_all(foreign.join("book_2")).unwrap();
        old_stamp(&foreign.join("book_2"));
        std::os::unix::fs::symlink(&foreign, root.join(TRASH)).unwrap();
        let err = restore_t(&root, &["book_2".into()]).unwrap_err();
        assert!(err.contains("kein gewöhnlicher Ordner"), "{err}");
        assert!(surely_missing(&root.join("book_2")));
        assert!(foreign.join("book_2").join(TRASH_STAMP).is_file());
        // Bibliothek als Link.
        let real = root.with_file_name("echt");
        std::fs::create_dir_all(&real).unwrap();
        trashed_book(&real, "book_3", "Zurück");
        let linked = root.with_file_name("verlinkt");
        std::os::unix::fs::symlink(&real, &linked).unwrap();
        let err = restore_t(&linked, &["book_3".into()]).unwrap_err();
        assert!(err.contains("kein gewöhnlicher Ordner"), "{err}");
        assert!(real.join(TRASH).join("book_3").join("buch.json").is_file());
        assert!(surely_missing(&real.join("book_3")));
    }

    fn swap_trash_for_link(from: &Path, _to: &Path) {
        let trash = from.parent().unwrap();
        let foreign = trash.parent().unwrap().with_file_name("fremd-korb");
        std::fs::create_dir_all(foreign.join("book_2")).unwrap();
        std::fs::write(foreign.join("book_2").join(TRASH_STAMP), b"fremd").unwrap();
        std::fs::rename(trash, trash.with_file_name("korb-alt")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&foreign, trash).unwrap();
        #[cfg(not(unix))]
        std::fs::rename(&foreign, trash).unwrap();
    }

    /// Austausch des Papierkorbs zwischen der Prüfung und dem Umbenennen: die Prüfung
    /// danach weicht ab, nichts wird weiter bereinigt, die Meldung nennt die Orte, und
    /// der fremde Stempel bleibt.
    #[test]
    fn restore_after_a_swapped_parent_cleans_nothing_and_names_the_places() {
        let root = scratch("rueck-eltern");
        trashed_book(&root, "book_2", "Zurück");
        IN_MOVE.with(|h| h.set(Some(swap_trash_for_link)));
        let err = restore_t(&root, &["book_2".into()]).unwrap_err();
        IN_MOVE.with(|h| h.set(None));
        assert!(err.contains("Bitte nachsehen"), "{err}");
        assert!(
            err.contains(&root.join("book_2").display().to_string()),
            "{err}"
        );
        let foreign = root.parent().unwrap().with_file_name("fremd-korb");
        let _cleanup = (foreign.clone(),);
        // Fremder Inhalt: Stempel nicht entfernt, wo immer er jetzt liegt.
        let stamp_kept = [root.join("book_2"), foreign.join("book_2")]
            .iter()
            .any(|d| std::fs::read(d.join(TRASH_STAMP)).is_ok_and(|b| b == b"fremd"));
        assert!(stamp_kept);
        assert!(root
            .join("korb-alt")
            .join("book_2")
            .join("buch.json")
            .is_file());
        let _ = std::fs::remove_dir_all(&foreign);
    }

    #[cfg(unix)]
    fn stamp_to_link(dir: &Path) {
        let foreign = dir.with_file_name("fremd-stempel");
        std::fs::write(&foreign, b"fremd").unwrap();
        std::fs::remove_file(dir.join(TRASH_STAMP)).unwrap();
        std::os::unix::fs::symlink(&foreign, dir.join(TRASH_STAMP)).unwrap();
    }

    /// Der Stempel bleibt nach dem Zurückholen stehen (lva#1312). Erneutes Entfernen
    /// ersetzt ihn sicher; ist er ein Link, bleiben Link und Ziel unverändert.
    #[test]
    fn restore_keeps_the_stamp_and_retrash_replaces_it_safely() {
        let root = scratch("rueck-stempel");
        let trash = trashed_book(&root, "book_2", "Zurück");
        old_stamp(&trash);
        restore_free(&root, &["book_2".into()]).unwrap();
        let stamp = root.join("book_2").join(TRASH_STAMP);
        assert_eq!(std::fs::read(&stamp).unwrap(), b"1", "Stempel bleibt");
        // Rest einer früheren Zwischendatei mit derselben Prozessnummer blockiert nicht.
        let rest = root
            .join("book_2")
            .join(format!("{TRASH_STAMP}.neu-{}", std::process::id()));
        std::fs::write(&rest, b"rest").unwrap();
        trash_in(&root, &["book_2".into()]).unwrap();
        assert_eq!(
            std::fs::read(trash.join(rest.file_name().unwrap())).unwrap(),
            b"rest"
        );
        std::fs::remove_file(trash.join(rest.file_name().unwrap())).unwrap();
        let neu = std::fs::read_to_string(trash.join(TRASH_STAMP)).unwrap();
        assert_ne!(neu, "1", "neuer Stempel");
        assert!(neu.trim().parse::<u64>().is_ok(), "{neu}");
        let reste: Vec<_> = std::fs::read_dir(&trash)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".neu-"))
            .collect();
        assert!(reste.is_empty(), "keine Zwischendatei");
        #[cfg(unix)]
        {
            restore_free(&root, &["book_2".into()]).unwrap();
            stamp_to_link(&root.join("book_2"));
            trash_in(&root, &["book_2".into()]).unwrap();
            assert!(std::fs::symlink_metadata(trash.join(TRASH_STAMP))
                .unwrap()
                .file_type()
                .is_symlink());
            assert_eq!(std::fs::read(root.join("fremd-stempel")).unwrap(), b"fremd");
        }
    }

    /// Ein tatsächlich laufender Abgleich hält die Laufsperre: das Zurückholen wartet,
    /// bricht nach der Frist ab, und ein Aufräumen ohne Auswahl lässt den Eintrag stehen.
    /// Danach gelingt es; Reste beider Arten (`*.download`, `*.sync-<PID>`) werden
    /// unverändert beiseitegelegt und genannt.
    #[test]
    fn restore_waits_for_a_running_sync_and_rescues_its_leftovers_afterwards() {
        let root = scratch("rueck-lauf");
        let trash = trashed_book(&root, "book_2", "Zurück");
        old_stamp(&trash);
        let place = root.join("book_2");
        std::fs::create_dir_all(place.join("audio")).unwrap();
        std::fs::write(
            place.join("audio").join("teil_001.mp3.download"),
            b"vorgemerkt",
        )
        .unwrap();
        std::fs::write(place.join("audio").join("teil_002.sync-4242"), b"halb").unwrap();
        let engine = std::sync::Arc::new(crate::sync::SyncEngine::default());
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let lauf = {
            let engine = engine.clone();
            std::thread::spawn(move || {
                tauri::async_runtime::block_on(async {
                    let _run = engine.account_guard().await;
                    held_tx.send(()).unwrap();
                    let _ = go_rx.recv();
                })
            })
        };
        held_rx.recv().unwrap();
        let err = restore_guarded(
            &root,
            &["book_2".into()],
            engine.account_guard(),
            std::time::Duration::from_millis(200),
        )
        .unwrap_err();
        assert!(err.contains("Abgleich läuft"), "{err}");
        purge_in(&root, None).unwrap();
        assert!(trash.join("buch.json").is_file(), "nichts läuft ab");
        assert!(place.join("audio").join("teil_002.sync-4242").is_file());
        go_tx.send(()).unwrap();
        lauf.join().unwrap();
        let r = restore_guarded(
            &root,
            &["book_2".into()],
            engine.account_guard(),
            std::time::Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(read_book(&place).unwrap().title, "Zurück");
        let aside = aside_dirs(&root, "book_2");
        assert_eq!(r.rescued, vec![aside[0].display().to_string()]);
        let audio = aside[0].join("audio");
        assert_eq!(
            std::fs::read(audio.join("teil_001.mp3.download")).unwrap(),
            b"vorgemerkt"
        );
        assert_eq!(
            std::fs::read(audio.join("teil_002.sync-4242")).unwrap(),
            b"halb"
        );
    }

    /// Fehlt die Datei-Kennung (Papierkorbeintrag, Platz des Buchs oder Kette), sagt
    /// die Meldung das ausdrücklich; nichts wird bewegt oder gelöscht.
    #[test]
    fn restore_names_a_volume_without_file_ids() {
        type Pick = fn(&Path) -> bool;
        let cases: [(&str, Pick, bool); 3] = [
            ("eintrag", |p| p.ends_with(".papierkorb/book_2"), false),
            (
                "platz",
                |p| {
                    p.file_name().is_some_and(|n| n == "book_2")
                        && !p.parent().unwrap().ends_with(".papierkorb")
                },
                true,
            ),
            ("kette", |p| p.ends_with(".papierkorb"), false),
        ];
        for (name, pick, occupied) in cases {
            let root = scratch(&format!("rueck-kennung-{name}"));
            let trash = trashed_book(&root, "book_2", "Zurück");
            old_stamp(&trash);
            if occupied {
                std::fs::create_dir_all(root.join("book_2")).unwrap();
            }
            NO_ID.with(|h| h.set(Some(pick)));
            let err = restore_free(&root, &["book_2".into()]).unwrap_err();
            NO_ID.with(|h| h.set(None));
            assert!(err.contains("keine Datei-Kennung"), "{name}: {err}");
            assert!(trash.join("buch.json").is_file(), "{name}");
            purge_in(&root, None).unwrap();
            assert!(trash.join("buch.json").is_file(), "{name}: nichts läuft ab");
        }
    }

    /// Ohne Auswahl löscht nichts, auch nicht uralte Einträge mit Stempel oder solche,
    /// die eine Mehrfachauswahl nicht zurückholen konnte (lva#1312). Ausdrücklich
    /// gewählte Einträge gehen; die übrigen bleiben.
    #[test]
    fn purge_without_selection_deletes_nothing_even_with_old_stamps() {
        let root = scratch("purge-nichts");
        let ok = trashed_book(&root, "book_2", "Gut");
        let busy = trashed_book(&root, "book_3", "Belegt");
        let old = trashed_book(&root, "book_4", "Alt");
        let unstamped = trashed_book(&root, "book_5", "Ohne Stempel");
        for d in [&ok, &busy, &old] {
            old_stamp(d);
        }
        std::fs::write(root.join("book_3"), b"datei").unwrap();
        let ids: Vec<String> = ["book_2", "book_3"].map(String::from).into();
        assert!(restore_free(&root, &ids).is_err());
        assert!(read_book(&root.join("book_2")).is_some());
        purge_in(&root, None).unwrap();
        purge_in(&root, Some(&[])).unwrap();
        for d in [&busy, &old, &unstamped] {
            assert!(d.join("buch.json").is_file(), "{}", d.display());
        }
        purge_ids(&root, &["book_3".into(), "book_4".into()]).unwrap();
        assert!(surely_missing(&busy), "ausdrücklich gelöscht");
        assert!(surely_missing(&old), "ausdrücklich gelöscht");
        assert!(unstamped.join("buch.json").is_file());
    }

    /// Die Wahl gilt nur dem Ordner, den die Liste gezeigt hat (lva#1312): ohne
    /// Kennung, mit fremder Kennung oder nach einem Austausch unter demselben Namen
    /// wird nichts gelöscht, auch kein neues Buch mit derselben Kennung.
    #[test]
    fn purge_binds_to_the_listed_folder() {
        let root = scratch("purge-bindung");
        let trash = trashed_book(&root, "book_2", "Gesehen");
        let entry = trash_list_in(&root)
            .into_iter()
            .find(|e| e.book.id == "book_2")
            .unwrap();
        assert!(entry.deletable);
        let seen = entry.folder.clone().unwrap();
        let pick = |folder: Option<String>| PurgeChoice {
            id: "book_2".into(),
            folder,
        };
        assert!(purge_in(&root, Some(&[pick(None)])).is_err());
        assert!(purge_in(&root, Some(&[pick(Some("0-0".into()))])).is_err());
        assert!(trash.join("buch.json").is_file(), "nichts gelöscht");
        // Austausch: der gesehene Ordner wandert weg, ein anderer nimmt den Namen ein.
        let away = root.join("weg");
        std::fs::rename(&trash, &away).unwrap();
        trashed_book(&root, "book_2", "Neu");
        assert!(purge_in(&root, Some(&[pick(Some(seen.clone()))])).is_err());
        assert!(trash.join("buch.json").is_file(), "das neue Buch bleibt");
        assert!(away.join("buch.json").is_file(), "der alte Ordner bleibt");
        // Mit der aktuellen Kennung geht es.
        let now = folder_token(&trash).unwrap().unwrap();
        assert_ne!(now, seen);
        purge_in(&root, Some(&[pick(Some(now))])).unwrap();
        assert!(surely_missing(&trash));
        assert!(away.join("buch.json").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// „Sofort endgültig löschen“ bindet an den Ordner, der gerade eingelegt wurde.
    #[test]
    fn trash_returns_the_folder_it_moved() {
        let root = scratch("einlegen-kennung");
        std::fs::create_dir_all(root.join("book_2")).unwrap();
        write_book(
            &root.join("book_2"),
            &LibraryBook {
                id: "book_2".into(),
                title: "Weg".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let before = folder_token(&root.join("book_2")).unwrap();
        let taken = trash_in(&root, &["book_2".into()]).unwrap();
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].folder, before);
        assert_eq!(
            folder_token(&root.join(TRASH).join("book_2")).unwrap(),
            before
        );
        purge_in(&root, Some(&taken)).unwrap();
        assert!(surely_missing(&root.join(TRASH).join("book_2")));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Eine offene Löschabsicht sperrt Einlegen und Zurückholen derselben Kennung.
    #[test]
    fn open_intent_blocks_trash_and_restore() {
        let root = scratch("absicht-sperrt");
        let trash = trashed_book(&root, "book_2", "Halb gelöscht");
        std::fs::write(
            root.join(TRASH).join(".loeschabsicht-book_2.json"),
            br#"{"buch":"book_2","seiten":[]}"#,
        )
        .unwrap();
        assert!(restore_free(&root, &["book_2".into()]).is_err());
        assert!(trash.join("buch.json").is_file());
        // Ein neues Buch gleicher Kennung kommt nicht in den Papierkorb.
        let other = root.join("book_3");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::rename(&trash, root.join("weg")).unwrap();
        std::fs::create_dir_all(root.join("book_2")).unwrap();
        write_book(
            &root.join("book_2"),
            &LibraryBook {
                id: "book_2".into(),
                title: "Neu".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let err = trash_in(&root, &["book_2".into()]).unwrap_err();
        assert!(err.contains("unterbrochen"), "{err}");
        assert!(root.join("book_2/buch.json").is_file());
        assert!(!trash.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Ohne Ordnerkennung (FAT, exFAT, manche Netzlaufwerke) bleibt Entfernen in den
    /// Papierkorb möglich, endgültiges Löschen nicht; die Liste sagt es vorher.
    /// lva#1312 C11: Auch ohne Kennung des Datenträgers wird geprüft, dass der
    /// Papierkorb ein echter Ordner ist. Ist er ein Link auf einen fremden Ordner,
    /// wird nichts bewegt. Früher landete das Buch im Linkziel.
    #[cfg(unix)]
    #[test]
    fn ohne_kennung_kein_bewegen_durch_einen_verlinkten_papierkorb() {
        let root = scratch("ohne-kennung-link");
        std::fs::create_dir_all(root.join("book_2")).unwrap();
        write_book(
            &root.join("book_2"),
            &LibraryBook {
                id: "book_2".into(),
                title: "FAT".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let fremd = root.with_file_name(format!(
            "{}-fremd",
            root.file_name().unwrap().to_string_lossy()
        ));
        std::fs::create_dir_all(&fremd).unwrap();
        std::os::unix::fs::symlink(&fremd, root.join(TRASH)).unwrap();
        NO_ID.with(|h| h.set(Some(|_: &Path| true)));
        let trashed = trash_in(&root, &["book_2".into()]);
        NO_ID.with(|h| h.set(None));
        let err = trashed.unwrap_err();
        assert!(err.contains("kein gewöhnlicher Ordner"), "{err}");
        assert!(root.join("book_2/buch.json").is_file());
        assert_eq!(std::fs::read_dir(&fremd).unwrap().count(), 0);
        // Zurückholen ohne Kennung prüft ebenso: aus dem verlinkten Korb nichts.
        std::fs::create_dir_all(fremd.join("book_3")).unwrap();
        NO_ID.with(|h| h.set(Some(|_: &Path| true)));
        let back = sync_untrash(
            &root,
            &root.join(TRASH).join("book_3"),
            &root.join("book_3"),
        );
        NO_ID.with(|h| h.set(None));
        assert!(back.is_err());
        assert!(fremd.join("book_3").is_dir());
        assert!(!root.join("book_3").exists());
        let _ = std::fs::remove_dir_all(&fremd);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// lva#1312 C10: Der Grabstein des Abgleichs legt exklusiv und geprüft in den
    /// Papierkorb: ein belegter Eintrag bleibt, ein Austausch des Papierkorbs während
    /// der Bewegung hält an (nichts weiter geändert), ein Link wird nicht bewegt.
    #[test]
    fn grabstein_legt_geprueft_in_den_papierkorb() {
        let root = scratch("grabstein-korb");
        trashed_book(&root, "book_1", "Alt");
        std::fs::write(root.join(TRASH).join("book_1").join("fremd.txt"), b"x").unwrap();
        std::fs::create_dir_all(root.join("book_1")).unwrap();
        std::fs::write(root.join("book_1").join("buch.json"), b"{}").unwrap();
        sync_trash(&root, &root.join("book_1"), "book_1").unwrap();
        assert!(
            root.join(TRASH).join("book_1/fremd.txt").is_file(),
            "belegt bleibt"
        );
        assert!(!root.join("book_1").exists());
        let neu: Vec<_> = std::fs::read_dir(root.join(TRASH))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("book_1-"))
            .collect();
        assert_eq!(neu.len(), 1, "{neu:?}");
        // Austausch des Papierkorbs zwischen Prüfung und Umbenennen.
        std::fs::create_dir_all(root.join("book_2")).unwrap();
        fn korb_neu(from: &Path, _to: &Path) {
            let root = from.parent().unwrap();
            std::fs::rename(root.join(TRASH), root.join(".korb-alt")).unwrap();
            std::fs::create_dir(root.join(TRASH)).unwrap();
        }
        IN_MOVE.with(|h| h.set(Some(korb_neu)));
        let err = sync_trash(&root, &root.join("book_2"), "book_2").unwrap_err();
        IN_MOVE.with(|h| h.set(None));
        assert!(err.1, "nach Abweichung: nichts weiter schreiben");
        assert!(err.0.contains("Bitte nachsehen"), "{}", err.0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn volume_without_ids_trashes_but_never_purges() {
        let root = scratch("ohne-kennung");
        std::fs::create_dir_all(root.join("book_2")).unwrap();
        write_book(
            &root.join("book_2"),
            &LibraryBook {
                id: "book_2".into(),
                title: "FAT".into(),
                ..Default::default()
            },
        )
        .unwrap();
        NO_ID.with(|h| h.set(Some(|_: &Path| true)));
        let trashed = trash_in(&root, &["book_2".into()]);
        let supported = purge_supported(&root);
        let list = trash_list_in(&root);
        let purged = purge_in(
            &root,
            Some(&[PurgeChoice {
                id: "book_2".into(),
                folder: Some("1-1".into()),
            }]),
        );
        NO_ID.with(|h| h.set(None));
        assert_eq!(
            trashed.unwrap()[0].folder,
            None,
            "ohne Kennung keine Bindung"
        );
        assert!(!supported);
        let entry = list.into_iter().find(|e| e.book.id == "book_2").unwrap();
        assert!(!entry.deletable);
        assert_eq!(entry.folder, None);
        let err = purged.unwrap_err();
        assert!(err.contains("keine Ordnerkennung"), "{err}");
        assert!(root.join(TRASH).join("book_2/buch.json").is_file());
        assert!(root.join(TRASH).join("book_2").join(TRASH_STAMP).is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn move_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "lva-move-{tag}-{}-{}",
            std::process::id(),
            now_ms() as u64
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn other_drive(_: &Path, _: &Path) -> Result<(), crate::buch_dateien::AtomarFehler> {
        Err(crate::buch_dateien::AtomarFehler::AndererDatentraeger)
    }

    fn unsupported(_: &Path, _: &Path) -> Result<(), crate::buch_dateien::AtomarFehler> {
        Err(crate::buch_dateien::AtomarFehler::NichtUnterstuetzt)
    }

    /// Beide Dateien unverändert, kein drittes Ziel angelegt.
    fn unchanged(d: &Path) {
        assert_eq!(std::fs::read(d.join("a")).unwrap(), b"1");
        assert_eq!(std::fs::read(d.join("b")).unwrap(), b"2");
        assert!(surely_missing(&d.join("c")));
    }

    /// lva#1297 Punkt 7, Zuschnitt B1a (Codex zu lva#1312), in beiden Richtungen:
    /// exklusives Umbenennen gelingt; ein belegtes Ziel, ein anderer Datenträger und
    /// ein Dateisystem ohne Umbenennen ohne Ersetzen lassen alles unverändert.
    #[test]
    fn move_file_renames_only_and_never_replaces_in_either_direction() {
        let d = move_dir("belegt");
        std::fs::write(d.join("a"), b"1").unwrap();
        std::fs::write(d.join("b"), b"2").unwrap();
        for (from, to) in [("a", "b"), ("b", "a")] {
            let err = move_file(&d.join(from), &d.join(to)).unwrap_err();
            assert!(err.contains("gibt es schon"), "{err}");
            unchanged(&d);
            for (to, why) in [(to, "gibt es schon"), ("c", "verschiedenen Datenträgern")] {
                let err = move_file_via(&d.join(from), &d.join(to), other_drive).unwrap_err();
                assert!(err.contains("verschiedenen Datenträgern"), "{why}: {err}");
                assert!(err.contains("nichts geändert"), "{err}");
                unchanged(&d);
                let err = move_file_via(&d.join(from), &d.join(to), unsupported).unwrap_err();
                assert!(err.contains("ohne vorhandene zu ersetzen"), "{err}");
                unchanged(&d);
            }
        }
        move_file(&d.join("a"), &d.join("c")).unwrap();
        assert!(surely_missing(&d.join("a")));
        move_file(&d.join("c"), &d.join("a")).unwrap();
        unchanged(&d);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Der Rücklauf des Zusammenführens auf einem anderen Datenträger: abgelehnt, die
    /// Dateien bleiben im eigenen Zwischenordner, und die Meldung nennt ihn.
    #[test]
    fn move_file_way_back_on_another_drive_keeps_the_files_and_names_the_place() {
        let d = move_dir("rueck");
        let stage = d.join(".neu-1");
        std::fs::create_dir_all(&stage).unwrap();
        std::fs::write(stage.join("teil"), b"x").unwrap();
        let err = move_file_via(&stage.join("teil"), &d.join("teil"), other_drive).unwrap_err();
        assert!(
            err.contains(&stage.join("teil").display().to_string()),
            "{err}"
        );
        assert_eq!(std::fs::read(stage.join("teil")).unwrap(), b"x");
        assert!(surely_missing(&d.join("teil")));
        let _ = std::fs::remove_dir_all(&d);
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
            let dir = import_dir(tag);
            write_book(&dir, &LibraryBook { id: "book_7".into(), title: "Buch".into(), ..Default::default() })
                .unwrap();
            std::fs::write(dir.join("fremd.txt"), b"fremd").unwrap();
            let src = dir.join("quelle.mp3");
            std::fs::write(&src, b"neu").unwrap();
            AFTER_PLACE.with(|h| h.set(Some(hook)));
            let err = audio_import_core(&dir, &src, "mp3").unwrap_err();
            assert!(err.starts_with("Audiodatei geändert"), "{err}");
            assert!(err.contains(expect), "{err}");
            assert!(dir.join("fremd.txt").is_file(), "{tag}");
            assert_eq!(std::fs::read(dir.join("audio").join("hoerbuch.mp3")).unwrap(), b"neu");
            if tag == "e2e-kaputt" {
                assert_eq!(std::fs::read(dir.join("buch.json")).unwrap(), b"{kaputt");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Durchgängig über den echten Mehrteilimport: scheitert eine Kopie, entfernt der
    /// Lauf nur seine eigenen Kopien; Fremddateien und Buchdaten bleiben.
    #[test]
    fn tracks_import_end_to_end_removes_only_its_own_copies_on_a_copy_error() {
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
        // Die eigenen Kopien samt Teilkopie und der leere eigene Zwischenordner sind weg.
        let stages: Vec<_> = std::fs::read_dir(dir.join("audio"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".neu-"))
            .collect();
        assert!(stages.is_empty(), "eigener Zwischenordner aufgeräumt");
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

    /// Alle Dateien unter `root` mit Inhalt, sortiert (für Vorher-nachher-Vergleiche).
    fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut todo = vec![root.to_path_buf()];
        while let Some(dir) = todo.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    todo.push(path);
                } else {
                    let rel = path.strip_prefix(root).unwrap().to_path_buf();
                    out.push((rel, std::fs::read(&path).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    /// lva#1297: Zusammenführen ist gesperrt. Die Ablehnung kommt vor jeder Änderung,
    /// Dateien und buch.json bleiben Byte für Byte, wie sie waren.
    #[test]
    fn merge_is_refused_and_changes_nothing() {
        let root = scratch("merge-gesperrt");
        audio_book(&root, "book_1", "Ziel", legacy("hoerbuch.mp3", Some("m1"), None));
        touch(&root.join("book_1/audio/hoerbuch.mp3"), "alt");
        touch(&root.join("book_1/audio/hoerbuch.pdf"), "pdf");
        audio_book(&root, "book_2", "Q1", legacy("hoerbuch.mp3", None, Some(5.0)));
        touch(&root.join("book_2/audio/hoerbuch.mp3"), "q1");
        let before = snapshot(&root);
        assert_eq!(merge_disabled().unwrap_err(), MERGE_DISABLED);
        assert_eq!(snapshot(&root), before);
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    /// Der Befehl selbst ruft keinen Weg auf, der liest, anlegt oder verschiebt.
    #[test]
    fn merge_command_only_refuses() {
        let src = include_str!("library.rs").replace("\r\n", "\n");
        let start = src.find("pub fn library_merge_audio(").unwrap();
        let body = &src[start..start + src[start..].find("\n}\n").unwrap()];
        assert!(body.contains("merge_disabled()"), "{body}");
        for forbidden in ["library_root", "merge_audio_in", "read_book", "std::fs"] {
            assert!(!body.contains(forbidden), "{forbidden} in {body}");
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
        // Nicht eingetragen: bleibt liegen (lva#1284).
        assert_eq!(std::fs::read_to_string(audio_dir.join("hoerbuch.m4b")).unwrap(), "alt");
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
    fn rollback_never_puts_an_old_file_over_an_occupied_place() {
        let root = scratch("rollback-occupied");
        let dir = root.join("book_1/audio");
        touch(&dir.join("teil_001.mp3"), "alt");
        let stage = dir.join(".neu-1");
        touch(&stage.join("teil_001.mp3"), "neu");
        let park = ["teil_001.mp3".to_string()];
        // Schreiben scheitert, und der Rückweg der neuen Datei in den Zwischenordner
        // auch (der Zwischenordner ist dann weg): die alte darf sie nicht überschreiben.
        let err = commit_staged(&dir, &stage, &["teil_001.mp3".to_string()], &park, || {
            std::fs::remove_dir(&stage).unwrap();
            Err("Schreiben kaputt".into())
        }, || None)
        .err()
        .unwrap();
        assert!(!err.undone, "{}", err.msg);
        assert_eq!(std::fs::read_to_string(dir.join("teil_001.mp3")).unwrap(), "neu");
        let alt: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".alt-"))
            .collect();
        assert_eq!(alt.len(), 1);
        assert_eq!(std::fs::read_to_string(alt[0].path().join("teil_001.mp3")).unwrap(), "alt");
    }

    #[test]
    fn replacing_keeps_old_files_when_writing_fails_and_drops_transcript_text() {
        let root = scratch("replace-fail");
        let dir = root.join("book_1/audio");
        touch(&dir.join("teil_001.mp3"), "alt1");
        touch(&dir.join("teil_002.mp3"), "alt2");
        touch(&dir.join("hoerbuch.pdf"), "pdf");
        touch(&dir.join("teil_009.mp3"), "fremd");
        let stage = dir.join(".neu-1");
        touch(&stage.join("teil_001.mp3"), "neu1");
        let park = ["teil_001.mp3".to_string(), "teil_002.mp3".to_string(), "hoerbuch.pdf".to_string()];
        let new_book = || {
            let mut b = book("T", &[], None);
            b.audio = Some(AudioVersion {
                file: "teil_001.mp3".into(),
                tracks: vec![AudioTrack { file: "teil_001.mp3".into(), ..Default::default() }],
                ..Default::default()
            });
            b
        };
        let err = commit_staged(&dir, &stage, &["teil_001.mp3".to_string()], &park, || {
            Err("Schreiben kaputt".into())
        }, || None)
        .err()
        .unwrap();
        assert!(err.msg.contains("Schreiben kaputt") && err.undone);
        assert_eq!(std::fs::read_to_string(dir.join("teil_001.mp3")).unwrap(), "alt1");
        assert_eq!(std::fs::read_to_string(dir.join("teil_002.mp3")).unwrap(), "alt2");
        assert_eq!(std::fs::read_to_string(stage.join("teil_001.mp3")).unwrap(), "neu1");
        // Geschrieben, aber nicht lesbar: kein Rücklauf, nichts wird entfernt.
        let err = commit_staged(&dir, &stage, &["teil_001.mp3".to_string()], &park, || Ok(()), || None)
            .err()
            .unwrap();
        assert!(!err.undone);
        assert_eq!(std::fs::read_to_string(dir.join("teil_001.mp3")).unwrap(), "neu1");
        let alt: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".alt-"))
            .collect();
        assert_eq!(alt.len(), 1);
        assert_eq!(std::fs::read_to_string(alt[0].path().join("teil_002.mp3")).unwrap(), "alt2");
        // Erfolg mit Leseprobe: nur eingetragene Audioteile weg, PDF und Fremdes bleiben.
        std::fs::rename(dir.join("teil_001.mp3"), stage.join("teil_001.mp3")).unwrap();
        std::fs::rename(alt[0].path().join("teil_001.mp3"), dir.join("teil_001.mp3")).unwrap();
        std::fs::rename(alt[0].path().join("teil_002.mp3"), dir.join("teil_002.mp3")).unwrap();
        std::fs::remove_dir(alt[0].path()).unwrap();
        let (_, warnings) = commit_staged(&dir, &stage, &["teil_001.mp3".to_string()], &park, || {
            assert!(dir.join("teil_001.mp3").is_file(), "Neue Datei liegt schon");
            Ok(())
        }, || Some(new_book()))
        .ok()
        .unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(std::fs::read_to_string(dir.join("teil_001.mp3")).unwrap(), "neu1");
        assert!(!dir.join("teil_002.mp3").exists());
        assert_eq!(std::fs::read_to_string(dir.join("hoerbuch.pdf")).unwrap(), "pdf");
        assert_eq!(std::fs::read_to_string(dir.join("teil_009.mp3")).unwrap(), "fremd");
        // Ohne Ersetzen wird nie überschrieben.
        touch(&stage.join("teil_001.mp3"), "dritte");
        assert!(commit_staged(&dir, &stage, &["teil_001.mp3".to_string()], &[], || Ok(()), || None).is_err());
        assert_eq!(std::fs::read_to_string(dir.join("teil_001.mp3")).unwrap(), "neu1");

        // Ersetzen verwirft einen Transkript-Text, behält aber einen Dokumenttext.
        let src = root.join("q");
        touch(&src.join("n.mp3"), "n");
        for (origin, kept) in [("transcript", false), ("document", true)] {
            let mut b = book("T", &["A B"], None);
            b.id = "book_9".into();
            b.text = Some(TextVersion {
                page_id: "p".into(),
                origin: origin.into(),
                source_name: None,
            });
            b.audio = Some(legacy("hoerbuch.mp3", None, None));
            write_book(&root.join("book_9"), &b).unwrap();
            touch(&root.join("book_9/audio/hoerbuch.mp3"), "x");
            let r = import_tracks_core(&root, "book_9", &[src.join("n.mp3")], false).unwrap();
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

    /// Gescheiterter Rücklauf (Zuschnitt B1a): ist der alte Platz inzwischen belegt,
    /// bleibt der verschobene Teil im eigenen Zwischenordner, das Fremde unverändert,
    /// und die Meldung nennt den Ort.
    #[test]
    fn merge_failed_way_back_keeps_the_content_and_names_the_place() {
        let root = scratch("merge-rueck");
        audio_book(&root, "book_1", "Ziel", legacy("hoerbuch.mp3", None, None));
        touch(&root.join("book_1/audio/hoerbuch.mp3"), "t1");
        audio_book(
            &root,
            "book_2",
            "Teil 2",
            legacy("hoerbuch.mp3", None, None),
        );
        touch(&root.join("book_2/audio/hoerbuch.mp3"), "t2");
        // Die Datei von book_3 fehlt: das Zusammenführen bricht ab und rollt zurück.
        audio_book(
            &root,
            "book_3",
            "Teil 3",
            legacy("hoerbuch.mp3", None, None),
        );
        fn occupy(moved: &[(PathBuf, PathBuf)]) {
            std::fs::write(&moved[0].0, "fremd").unwrap();
        }
        VOR_RUECKLAUF.with(|h| h.set(Some(occupy)));
        let err = merge_audio_in(&root, "book_1", &["book_2".into(), "book_3".into()], false)
            .unwrap_err();
        VOR_RUECKLAUF.with(|h| h.set(None));
        assert!(err.contains("Zurückrollen unvollständig"), "{err}");
        let stage = std::fs::read_dir(root.join("book_1/audio"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(".neu-")
            })
            .expect("Zwischenordner bleibt");
        let name = stage.file_name().unwrap().to_string_lossy();
        assert!(err.contains(name.as_ref()), "{err}");
        let kept: Vec<_> = std::fs::read_dir(&stage).unwrap().flatten().collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read_to_string(kept[0].path()).unwrap(), "t2");
        assert_eq!(
            std::fs::read_to_string(root.join("book_2/audio/hoerbuch.mp3")).unwrap(),
            "fremd"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("book_1/audio/hoerbuch.mp3")).unwrap(),
            "t1"
        );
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

    /// Abgleich gegen Import (lva#1284): Das Buch geht nach der ersten Leseprobe in den
    /// Papierkorb. Der Import legt den Buchordner nicht neu an; Wiederherstellen holt
    /// das Original vollständig zurück. Einzel- und Mehrteilimport.
    #[test]
    fn import_never_recreates_a_book_moved_away_meanwhile() {
        fn away(dir: &Path) {
            let to = dir.parent().unwrap().join(TRASH).join("book_1");
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::rename(dir, &to).unwrap();
        }
        for single in [true, false] {
            let root = scratch(if single { "away-single" } else { "away-tracks" });
            audio_book(&root, "book_1", "Original", legacy("hoerbuch.mp3", Some("m1"), None));
            touch(&root.join("book_1/audio/hoerbuch.mp3"), "original");
            touch(&root.join("book_1/audio/hoerbuch.pdf"), "pdf");
            let before = std::fs::read(root.join("book_1/buch.json")).unwrap();
            let src = root.join("neu.m4a");
            touch(&src, "neu");
            AFTER_FIRST_READ.with(|h| h.set(Some(away)));
            let result = if single {
                audio_import_core(&root.join("book_1"), &src, "m4a")
            } else {
                import_tracks_core(&root, "book_1", &[src.clone()], false)
            };
            assert!(result.is_err(), "single={single}");
            assert!(!root.join("book_1").exists(), "kein neu angelegter Buchordner");
            restore_t(&root, &["book_1".to_string()]).unwrap();
            assert_eq!(std::fs::read(root.join("book_1/buch.json")).unwrap(), before);
            assert_eq!(std::fs::read_to_string(root.join("book_1/audio/hoerbuch.mp3")).unwrap(), "original");
            assert_eq!(std::fs::read_to_string(root.join("book_1/audio/hoerbuch.pdf")).unwrap(), "pdf");
            let names: Vec<_> = std::fs::read_dir(root.join("book_1/audio"))
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            assert_eq!(names.len(), 2, "{names:?}");
            assert!(src.is_file());
        }
    }

    /// Einzelimport mit Schreibfehler und anderer Endung: alte Aufnahme, Buchdaten und
    /// fremde Dateien bleiben unverändert.
    #[test]
    fn single_import_write_error_keeps_old_audio_data_and_foreign_files() {
        let root = scratch("single-write-error");
        audio_book(&root, "book_1", "Buch", legacy("hoerbuch.mp3", Some("m1"), None));
        let dir = root.join("book_1");
        touch(&dir.join("audio/hoerbuch.mp3"), "alt");
        touch(&dir.join("audio/fremd.txt"), "fremd");
        let before = std::fs::read(dir.join("buch.json")).unwrap();
        // Die Zwischendatei von `write_atomic` ist belegt: das Schreiben scheitert.
        std::fs::create_dir_all(dir.join(format!("buch.tmp-{}/x", std::process::id()))).unwrap();
        let src = root.join("neu.m4a");
        touch(&src, "neu");
        assert!(audio_import_core(&dir, &src, "m4a").is_err());
        assert_eq!(std::fs::read(dir.join("buch.json")).unwrap(), before);
        assert_eq!(std::fs::read_to_string(dir.join("audio/hoerbuch.mp3")).unwrap(), "alt");
        assert_eq!(std::fs::read_to_string(dir.join("audio/fremd.txt")).unwrap(), "fremd");
        assert_eq!(read_book(&dir).unwrap().audio.unwrap().transcript_job.as_deref(), Some("m1"));
    }

    /// Zwei Sprachfassungen teilen eine Aufnahme, die Hauptfassung wird ersetzt
    /// (Einzel- und Mehrteilimport): die gemeinsame Aufnahme bleibt.
    #[test]
    fn replacing_one_edition_keeps_a_recording_shared_with_another() {
        for (single, shared) in [(true, "hoerbuch.mp3"), (false, "teil_001.mp3")] {
            let root = scratch(if single { "shared-single" } else { "shared-tracks" });
            let dir = root.join("book_1");
            let track = AudioVersion {
                file: shared.into(),
                tracks: if single {
                    Vec::new()
                } else {
                    vec![AudioTrack { file: shared.into(), ..Default::default() }]
                },
                ..Default::default()
            };
            let edition = |id: &str, added: f64| Edition {
                id: id.into(),
                audio: Some(track.clone()),
                added_ms: added,
                ..Default::default()
            };
            let mut b = book("Buch", &[], None);
            b.id = "book_1".into();
            b.audio = Some(track.clone());
            b.editions = vec![edition("ed_de", 1.0), edition("ed_en", 2.0)];
            write_book(&dir, &b).unwrap();
            touch(&dir.join("audio").join(shared), "gemeinsam");
            let src = root.join(if single { "neu.m4a" } else { "neu.mp3" });
            touch(&src, "neu");
            let saved = if single {
                audio_import_core(&dir, &src, "m4a").unwrap()
            } else {
                import_tracks_core(&root, "book_1", &[src.clone()], false).unwrap()
            };
            assert_eq!(
                std::fs::read_to_string(dir.join("audio").join(shared)).unwrap(),
                "gemeinsam",
                "single={single}"
            );
            let en = saved.editions.iter().find(|e| e.id == "ed_en").unwrap();
            assert_eq!(tracks_of(en.audio.as_ref().unwrap())[0].file, shared);
            assert!(tracks_of(saved.audio.as_ref().unwrap()).iter().all(|t| t.file != shared));
        }
    }

    /// Zwei Sprachfassungen teilen `teil_099.mp3` und `TEIL_100.mp3`, daneben liegt
    /// eine nicht eingetragene `TEIL_001.mp3`. Zweimal ersetzen: beide gemeinsamen
    /// Aufnahmen und die fremde Datei behalten ihren Inhalt (Codex Runde 8).
    #[test]
    fn replacing_twice_keeps_shared_parts_regardless_of_case() {
        let root = scratch("shared-case");
        let dir = root.join("book_1");
        let shared = ["teil_099.mp3", "TEIL_100.mp3"];
        let version = AudioVersion {
            file: shared[0].into(),
            tracks: shared.iter().map(|f| AudioTrack { file: (*f).into(), ..Default::default() }).collect(),
            ..Default::default()
        };
        let edition = |id: &str, added: f64| Edition {
            id: id.into(),
            audio: Some(version.clone()),
            added_ms: added,
            ..Default::default()
        };
        let mut b = book("Buch", &[], None);
        b.id = "book_1".into();
        b.audio = Some(version.clone());
        b.editions = vec![edition("ed_de", 1.0), edition("ed_en", 2.0)];
        write_book(&dir, &b).unwrap();
        for f in shared {
            touch(&dir.join("audio").join(f), &format!("gemeinsam {f}"));
        }
        touch(&dir.join("audio/TEIL_001.mp3"), "fremd");
        for round in 0..2 {
            PARKED_NAMES.with(|p| p.borrow_mut().clear());
            let src = root.join(format!("neu{round}.mp3"));
            touch(&src, &format!("neu {round}"));
            let saved = import_tracks_core(&root, "book_1", &[src.clone()], false).unwrap();
            for f in shared {
                assert_eq!(
                    std::fs::read_to_string(dir.join("audio").join(f)).unwrap(),
                    format!("gemeinsam {f}"),
                    "Runde {round}"
                );
            }
            assert_eq!(std::fs::read_to_string(dir.join("audio/TEIL_001.mp3")).unwrap(), "fremd");
            // Nie bewegt: keine gemeinsame Aufnahme und nicht die fremde Datei wurde
            // beiseitegelegt; in Runde 1 nur der eigene Teil aus Runde 0.
            let parked = PARKED_NAMES.with(|p| p.borrow().clone());
            assert!(
                parked.iter().all(|n| !names_contain(&shared.map(String::from), n) && n != "TEIL_001.mp3"),
                "Runde {round}: {parked:?}"
            );
            assert_eq!(parked.len(), round, "Runde {round}: {parked:?}");
            let own = tracks_of(saved.audio.as_ref().unwrap());
            assert!(own.iter().all(|t| !names_contain(&shared.map(String::from), &t.file)), "Runde {round}");
            assert!(own.iter().all(|t| part_number(&t.file).unwrap() > 100), "Runde {round}");
            let en = saved.editions.iter().find(|e| e.id == "ed_en").unwrap();
            let en_files: Vec<String> = tracks_of(en.audio.as_ref().unwrap()).into_iter().map(|t| t.file).collect();
            assert_eq!(en_files, shared.map(String::from).to_vec());
        }
    }

    /// Fehlt die Datei einer gemeinsamen Aufnahme gerade, beginnen die neuen Teile
    /// trotzdem hinter ihr: kein neuer Teil übernimmt ihren Namen.
    #[test]
    fn start_number_counts_a_shared_part_whose_file_is_missing() {
        let root = scratch("shared-missing");
        let dir = root.join("book_1");
        let version = AudioVersion {
            file: "teil_007.mp3".into(),
            tracks: vec![AudioTrack { file: "teil_007.mp3".into(), ..Default::default() }],
            ..Default::default()
        };
        let mut b = book("Buch", &[], None);
        b.id = "book_1".into();
        b.audio = Some(version.clone());
        b.editions = ["ed_de", "ed_en"]
            .iter()
            .enumerate()
            .map(|(i, id)| Edition {
                id: (*id).into(),
                audio: Some(version.clone()),
                added_ms: i as f64 + 1.0,
                ..Default::default()
            })
            .collect();
        write_book(&dir, &b).unwrap();
        std::fs::create_dir_all(dir.join("audio")).unwrap();
        let src = root.join("neu.mp3");
        touch(&src, "neu");
        let saved = import_tracks_core(&root, "book_1", &[src.clone()], false).unwrap();
        let own = tracks_of(saved.audio.as_ref().unwrap());
        assert_eq!(own[0].file, "teil_008.mp3");
    }

    #[test]
    fn import_part_number_ignores_case_and_next_part_number_stays() {
        assert_eq!(import_part_number("TEIL_100.mp3"), Some(100));
        assert_eq!(import_part_number("Teil_002.m4a"), Some(2));
        assert_eq!(import_part_number("teil_099.mp3"), Some(99));
        assert_eq!(import_part_number("tel_1.mp3"), None);
        assert_eq!(import_part_number("ä"), None);
        // Zusammenführen und Anhängen zählen wie in 0.31.27.
        assert_eq!(part_number("TEIL_100.mp3"), None);
        let root = scratch("next-part-case");
        let audio = root.join("audio");
        touch(&audio.join("teil_099.mp3"), "a");
        touch(&audio.join("TEIL_100.mp3"), "b");
        assert_eq!(next_part_number(&audio, &[]), 100);
    }

    /// Bringt der Abgleich nach der ersten Leseprobe eine Sprachfassung, die einen
    /// der neuen Namen nutzt (Datei fehlt noch), bricht der Import ab und ändert
    /// nichts, beim Ersetzen wie beim Anhängen (Codex Runde 9).
    #[test]
    fn import_aborts_when_a_new_name_meanwhile_belongs_to_another_edition() {
        for append in [false, true] {
            let root = scratch(if append { "shared-race-append" } else { "shared-race-replace" });
            let dir = root.join("book_1");
            let own = AudioVersion {
                file: "teil_050.mp3".into(),
                tracks: vec![AudioTrack { file: "teil_050.mp3".into(), ..Default::default() }],
                ..Default::default()
            };
            let mut b = book("Buch", &[], None);
            b.id = "book_1".into();
            b.audio = Some(own.clone());
            b.editions = vec![Edition {
                id: "ed_de".into(),
                audio: Some(own.clone()),
                added_ms: 1.0,
                ..Default::default()
            }];
            write_book(&dir, &b).unwrap();
            touch(&dir.join("audio/teil_050.mp3"), "eigen");
            // Nicht eingetragen: die neuen Teile beginnen in beiden Arten bei 101.
            touch(&dir.join("audio/teil_100.mp3"), "fremd");
            fn add_en(dir: &Path) {
                    let mut b = read_book(dir).unwrap();
                    b.editions.push(Edition {
                        id: "ed_en".into(),
                        audio: Some(AudioVersion {
                            file: "Teil_101.Mp3".into(),
                            tracks: vec![AudioTrack { file: "Teil_101.Mp3".into(), ..Default::default() }],
                            ..Default::default()
                        }),
                        added_ms: 2.0,
                        ..Default::default()
                    });
                    write_book(dir, &b).unwrap();
                    std::fs::copy(dir.join("buch.json"), dir.parent().unwrap().join("erwartet.json")).unwrap();
            }
            AFTER_FIRST_READ.with(|h| h.set(Some(add_en)));
            let src = root.join("neu.mp3");
            touch(&src, "neu");
            let err = import_tracks_core(&root, "book_1", &[src.clone()], append).unwrap_err();
            assert!(err.contains("teil_101.mp3"), "append={append}: {err}");
            // Die ganze buch.json ist genau die des Abgleichs.
            assert_eq!(
                std::fs::read(dir.join("buch.json")).unwrap(),
                std::fs::read(root.join("erwartet.json")).unwrap(),
                "append={append}"
            );
            // Die Buchdaten sind genau die des Abgleichs: eigene Fassung unverändert,
            // die neue Sprachfassung zeigt weiter auf teil_101.mp3.
            let after = read_book(&dir).unwrap();
            let own: Vec<String> = tracks_of(after.audio.as_ref().unwrap()).into_iter().map(|t| t.file).collect();
            assert_eq!(own, vec!["teil_050.mp3".to_string()], "append={append}");
            let en = after.editions.iter().find(|e| e.id == "ed_en").unwrap();
            assert_eq!(tracks_of(en.audio.as_ref().unwrap())[0].file, "Teil_101.Mp3");
            assert_eq!(std::fs::read_to_string(dir.join("audio/teil_050.mp3")).unwrap(), "eigen");
            assert_eq!(std::fs::read_to_string(dir.join("audio/teil_100.mp3")).unwrap(), "fremd");
            assert!(!dir.join("audio/teil_101.mp3").exists(), "append={append}");
            let mut left: Vec<String> = std::fs::read_dir(dir.join("audio"))
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            left.sort();
            assert_eq!(left, vec!["teil_050.mp3".to_string(), "teil_100.mp3".to_string()], "append={append}");
            assert!(src.is_file());
        }
    }

    /// Codex Runde 10: eingetragen sind `teil_099.mp3` und `TEIL_101.mp3` (Datei
    /// fehlt), `TEIL_100.mp3` gehört einer anderen Fassung. Anhängen beginnt bei
    /// 102; Ersetzen bewegt die gemeinsame Aufnahme nie. Danach dasselbe mit einer
    /// Änderung nach dem ersten Lesen (eigener `TEIL_102.mp3` ohne Datei): Abbruch.
    fn codex_r10_book(root: &Path) -> PathBuf {
        let dir = root.join("book_1");
        let version = |files: &[&str]| AudioVersion {
            file: files[0].into(),
            tracks: files.iter().map(|f| AudioTrack { file: (*f).into(), ..Default::default() }).collect(),
            ..Default::default()
        };
        let own = version(&["teil_099.mp3", "TEIL_101.mp3"]);
        let mut b = book("Buch", &[], None);
        b.id = "book_1".into();
        b.audio = Some(own.clone());
        b.editions = vec![
            Edition { id: "ed_de".into(), audio: Some(own), added_ms: 1.0, ..Default::default() },
            Edition {
                id: "ed_en".into(),
                audio: Some(version(&["TEIL_100.mp3"])),
                added_ms: 2.0,
                ..Default::default()
            },
        ];
        write_book(&dir, &b).unwrap();
        touch(&dir.join("audio/teil_099.mp3"), "eigen");
        touch(&dir.join("audio/TEIL_100.mp3"), "gemeinsam");
        dir
    }

    #[test]
    fn import_numbers_behind_every_registered_name_regardless_of_case() {
        for append in [true, false] {
            let root = scratch(if append { "r10-append" } else { "r10-replace" });
            let dir = codex_r10_book(&root);
            PARKED_NAMES.with(|p| p.borrow_mut().clear());
            let src = root.join("neu.mp3");
            touch(&src, "neu");
            let saved = import_tracks_core(&root, "book_1", &[src.clone()], append).unwrap();
            let own: Vec<String> = tracks_of(saved.audio.as_ref().unwrap()).into_iter().map(|t| t.file).collect();
            if append {
                assert_eq!(own, vec!["teil_099.mp3", "TEIL_101.mp3", "teil_102.mp3"]);
                assert_eq!(std::fs::read_to_string(dir.join("audio/teil_099.mp3")).unwrap(), "eigen");
            } else {
                // Weichen dürfen nur die eigenen Teile; der neue liegt hinter 100.
                assert_eq!(own.len(), 1);
                assert!(import_part_number(&own[0]).unwrap() > 100, "{own:?}");
            }
            assert_eq!(std::fs::read_to_string(dir.join("audio/TEIL_100.mp3")).unwrap(), "gemeinsam");
            let parked = PARKED_NAMES.with(|p| p.borrow().clone());
            assert!(parked.iter().all(|n| !n.eq_ignore_ascii_case("TEIL_100.mp3")), "{parked:?}");
            let en = saved.editions.iter().find(|e| e.id == "ed_en").unwrap();
            assert_eq!(tracks_of(en.audio.as_ref().unwrap())[0].file, "TEIL_100.mp3");
        }
    }

    #[test]
    fn import_aborts_when_an_own_part_is_registered_meanwhile_without_file() {
        fn add_own(dir: &Path) {
            let mut b = read_book(dir).unwrap();
            let mut audio = b.audio.take().unwrap();
            audio.tracks.push(AudioTrack { file: "TEIL_102.mp3".into(), ..Default::default() });
            b.audio = Some(audio.clone());
            b.editions[0].audio = Some(audio);
            write_book(dir, &b).unwrap();
            std::fs::copy(dir.join("buch.json"), dir.parent().unwrap().join("erwartet.json")).unwrap();
        }
        let root = scratch("r10-race");
        let dir = codex_r10_book(&root);
        AFTER_FIRST_READ.with(|h| h.set(Some(add_own)));
        PARKED_NAMES.with(|p| p.borrow_mut().clear());
        let src = root.join("neu.mp3");
        touch(&src, "neu");
        let err = import_tracks_core(&root, "book_1", &[src.clone()], true).unwrap_err();
        assert!(err.contains("teil_102.mp3"), "{err}");
        assert_eq!(
            std::fs::read(dir.join("buch.json")).unwrap(),
            std::fs::read(root.join("erwartet.json")).unwrap()
        );
        let mut left: Vec<String> = std::fs::read_dir(dir.join("audio"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, vec!["TEIL_100.mp3".to_string(), "teil_099.mp3".to_string()]);
        assert!(PARKED_NAMES.with(|p| p.borrow().is_empty()));
        assert!(src.is_file());
    }

    fn write_pending(dir: &Path, flat: &[&str], edition: &[&str]) {
        let r = |f: &&str| serde_json::json!({ "blob": format!("b-{f}"), "size": 1, "chunks": 1, "file": f });
        let side = serde_json::json!({
            "updated": 0.0,
            "hash": "",
            "pending": {
                "audio": flat.iter().map(r).collect::<Vec<_>>(),
                "editions": { "ed_en": { "audio": edition.iter().map(r).collect::<Vec<_>>() } }
            }
        });
        std::fs::write(dir.join("sync.json"), serde_json::to_vec(&side).unwrap()).unwrap();
    }

    fn single_audio_book(root: &Path) -> PathBuf {
        let dir = root.join("book_1");
        let mut b = book("Buch", &[], None);
        b.id = "book_1".into();
        b.audio = Some(AudioVersion { file: "hoerbuch.mp3".into(), ..Default::default() });
        write_book(&dir, &b).unwrap();
        touch(&dir.join("audio/hoerbuch.mp3"), "alt");
        dir
    }

    fn audio_listing(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir.join("audio"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    /// Codex Weg X: vorgemerkte Download-Namen vergibt der Mehrteilimport nie,
    /// flach und je Sprachfassung, ohne Rücksicht auf Groß-/Kleinschreibung.
    #[test]
    fn import_never_assigns_a_name_pending_for_download() {
        // Anhängen (Fall aus Runde 11): TEIL_001.mp3 liegt, teil_002 ist vorgemerkt.
        for (flat, edition) in [(&["Teil_002.MP3"][..], &[][..]), (&[][..], &["teil_002.mp3"][..])] {
            let root = scratch("pending-append");
            let dir = single_audio_book(&root);
            touch(&dir.join("audio/TEIL_001.mp3"), "fremd");
            write_pending(&dir, flat, edition);
            let src = root.join("neu.mp3");
            touch(&src, "neu");
            let saved = import_tracks_core(&root, "book_1", &[src.clone()], true).unwrap();
            let own: Vec<String> = tracks_of(saved.audio.as_ref().unwrap()).into_iter().map(|t| t.file).collect();
            assert_eq!(own, vec!["hoerbuch.mp3", "teil_003.mp3"], "{flat:?} {edition:?}");
            assert_eq!(std::fs::read_to_string(dir.join("audio/TEIL_001.mp3")).unwrap(), "fremd");
        }
        // Ersetzen: nicht eingetragene teil_001.mp3, Auftrag für die fehlende 003,
        // zwei neue Dateien: 004 und 005.
        let root = scratch("pending-replace");
        let dir = single_audio_book(&root);
        touch(&dir.join("audio/teil_001.mp3"), "fremd");
        write_pending(&dir, &["teil_003.mp3"], &[]);
        let a = root.join("a.mp3");
        let b = root.join("b.mp3");
        touch(&a, "a");
        touch(&b, "b");
        PARKED_NAMES.with(|p| p.borrow_mut().clear());
        let saved = import_tracks_core(&root, "book_1", &[a, b], false).unwrap();
        let own: Vec<String> = tracks_of(saved.audio.as_ref().unwrap()).into_iter().map(|t| t.file).collect();
        assert_eq!(own, vec!["teil_004.mp3", "teil_005.mp3"]);
        assert_eq!(std::fs::read_to_string(dir.join("audio/teil_001.mp3")).unwrap(), "fremd");
        assert_eq!(PARKED_NAMES.with(|p| p.borrow().clone()), vec!["hoerbuch.mp3".to_string()]);
        // Ein weichender eigener Teil, der vorgemerkt ist, zählt ebenfalls: 002 bleibt frei.
        let root = scratch("pending-leaving");
        let dir = root.join("book_1");
        let mut bk = book("Buch", &[], None);
        bk.id = "book_1".into();
        bk.audio = Some(AudioVersion {
            file: "teil_001.mp3".into(),
            tracks: ["teil_001.mp3", "teil_002.mp3"]
                .iter()
                .map(|f| AudioTrack { file: (*f).into(), ..Default::default() })
                .collect(),
            ..Default::default()
        });
        write_book(&dir, &bk).unwrap();
        touch(&dir.join("audio/teil_001.mp3"), "eigen");
        write_pending(&dir, &["teil_002.mp3"], &[]);
        let src = root.join("neu.mp3");
        touch(&src, "neu");
        let saved = import_tracks_core(&root, "book_1", &[src], false).unwrap();
        let own: Vec<String> = tracks_of(saved.audio.as_ref().unwrap()).into_iter().map(|t| t.file).collect();
        assert_eq!(own, vec!["teil_003.mp3"]);
    }

    /// Unlesbarer Abgleichstand vor dem ersten Mehrteilimport: kein Ordner `audio`
    /// bleibt zurück.
    #[test]
    fn unreadable_sync_state_leaves_no_audio_folder() {
        let root = scratch("pending-no-audio");
        let dir = root.join("book_1");
        let mut b = book("Buch", &[], None);
        b.id = "book_1".into();
        write_book(&dir, &b).unwrap();
        std::fs::write(dir.join("sync.json"), b"{kaputt").unwrap();
        let src = root.join("neu.mp3");
        touch(&src, "neu");
        assert!(import_tracks_core(&root, "book_1", &[src], false).is_err());
        assert!(!dir.join("audio").exists());
    }

    /// Scheitert erst die zweite Lesung, bleibt der selbst angelegte Ordner nicht
    /// liegen; ein schon vorhandener bleibt.
    #[test]
    fn late_unreadable_sync_state_removes_only_the_own_empty_audio_folder() {
        for existed in [false, true] {
            let root = scratch(&format!("pending-late-folder-{existed}"));
            let dir = root.join("book_1");
            let mut b = book("Buch", &[], None);
            b.id = "book_1".into();
            write_book(&dir, &b).unwrap();
            if existed {
                std::fs::create_dir(dir.join("audio")).unwrap();
            }
            let src = root.join("neu.mp3");
            touch(&src, "neu");
            AFTER_FIRST_READ.with(|h| h.set(Some(broken_sync_after_first_read)));
            assert!(import_tracks_core(&root, "book_1", &[src], false).is_err());
            assert_eq!(dir.join("audio").exists(), existed);
        }
    }

    /// lva#1284, Codex Runde 14: ein laufender Abgleich hält den Mehrteilimport auf,
    /// außer bei einem gerade angelegten Buch ohne Aufnahme und Abgleichstand.
    #[test]
    fn multi_part_import_waits_for_a_running_sync_unless_the_book_is_new() {
        let ms = std::time::Duration::from_millis;
        let dir = scratch("pause-sync").join("book_1");
        let mut b = book("Buch", &[], None);
        b.id = "book_1".into();
        write_book(&dir, &b).unwrap();
        let engine = crate::sync::SyncEngine::default();
        tauri::async_runtime::block_on(async {
            let run = engine.account_guard().await;
            assert!(pause_sync(&engine, &dir, ms(20)).await.unwrap().is_none());
            std::fs::create_dir(dir.join("audio")).unwrap();
            assert!(pause_sync(&engine, &dir, ms(20)).await.is_err());
            std::fs::remove_dir(dir.join("audio")).unwrap();
            std::fs::write(dir.join("sync.json"), b"{}").unwrap();
            assert!(pause_sync(&engine, &dir, ms(20)).await.is_err());
            drop(run);
            let import = pause_sync(&engine, &dir, ms(20)).await.unwrap();
            assert!(import.is_some());
            // Umgekehrt beginnt kein Lauf, solange der Import die Sperre hält.
            assert!(tokio::time::timeout(ms(20), engine.account_guard()).await.is_err());
            drop(import);
            assert!(tokio::time::timeout(ms(20), engine.account_guard()).await.is_ok());
            // Auch ein Absturz im Import gibt die Sperre frei.
            // Aufbau wie im Befehl: Sperre im Hintergrundauftrag.
            let engine = std::sync::Arc::new(engine);
            let (engine2, dir2) = (engine.clone(), dir.clone());
            // Getrennter Nachweis, dass der Import die Sperre wirklich hielt: sonst
            // ginge auch ein früher Fehlschlag als „Absturz“ durch.
            let entered = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let entered2 = entered.clone();
            let crashed = tauri::async_runtime::spawn_blocking(move || {
                let run = tauri::async_runtime::block_on(pause_sync(&engine2, &dir2, ms(20)));
                if matches!(run, Ok(Some(_))) {
                    entered2.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                let _held = run;
                panic!("Import");
            })
            .await;
            assert!(crashed.is_err());
            assert!(
                entered.load(std::sync::atomic::Ordering::SeqCst),
                "Import nie erreicht"
            );
            assert!(tokio::time::timeout(ms(20), engine.account_guard())
                .await
                .is_ok());
        });
    }

    fn pending_after_first_read(dir: &Path) {
        write_pending(dir, &[], &["TEIL_003.mp3"]);
        std::fs::copy(dir.join("sync.json"), dir.parent().unwrap().join("sync-erwartet.json")).unwrap();
    }

    /// lva#1284, Codex Runde 15: Der Abgleich ergänzt das eben noch neue Buch, bevor
    /// der Import beginnt, und verliert danach die Vormerkung. Ohne Laufsperre kein
    /// Import mit höherer Nummer; mit Laufsperre oder bei 1 beginnend schon.
    #[test]
    fn import_without_paused_sync_never_uses_higher_numbers() {
        for (n, (known, paused, ok)) in
            [(true, false, false), (true, true, true), (false, false, true)].into_iter().enumerate()
        {
            let root = scratch(&format!("unpaused-{n}"));
            let dir = root.join("book_1");
            let mut b = book("Buch", &[], None);
            if known {
                b.audio = Some(AudioVersion { file: "teil_002.mp3".into(), ..Default::default() });
            }
            b.id = "book_1".into();
            write_book(&dir, &b).unwrap();
            let before = std::fs::read(dir.join("buch.json")).unwrap();
            let src = root.join("neu.mp3");
            touch(&src, "neu");
            let r = import_tracks_with(&root, "book_1", &[src], true, paused);
            assert_eq!(r.is_ok(), ok, "Fall {n}");
            if !ok {
                assert!(!dir.join("audio").exists());
                let after = std::fs::read(dir.join("buch.json")).unwrap();
                assert_eq!(before, after);
            } else if !known {
                assert!(dir.join("audio").join("teil_001.mp3").is_file());
            }
        }
    }

    fn broken_sync_after_first_read(dir: &Path) {
        std::fs::write(dir.join("sync.json"), b"{kaputt").unwrap();
    }

    /// Nachträgliche Vormerkung (gemischt geschrieben) und unlesbarer
    /// Abgleichstand nach der ersten Leseprobe sowie von Anfang an: Abbruch,
    /// Buchdaten, Dateien und Abgleichstand unverändert, nichts beiseitegelegt.
    #[test]
    fn import_aborts_on_late_pending_name_or_unreadable_sync_state() {
        type Hook = Option<fn(&Path)>;
        let cases: [(&str, Hook, bool, bool); 4] = [
            ("late-append", Some(pending_after_first_read), true, false),
            ("late-replace", Some(pending_after_first_read), false, false),
            ("broken-late", Some(broken_sync_after_first_read), true, true),
            ("broken-start", None, false, true),
        ];
        for (name, hook, append, broken) in cases {
            let root = scratch(&format!("pending-{name}"));
            let dir = single_audio_book(&root);
            touch(&dir.join("audio/TEIL_001.mp3"), "fremd");
            // Mit dem fremden Teil 002 beginnen beide Arten bei 003.
            touch(&dir.join("audio/teil_002.mp3"), "fremd2");
            if hook.is_none() {
                std::fs::write(dir.join("sync.json"), b"{kaputt").unwrap();
            }
            let before_book = std::fs::read(dir.join("buch.json")).unwrap();
            let before_files = audio_listing(&dir);
            AFTER_FIRST_READ.with(|h| h.set(hook));
            PARKED_NAMES.with(|p| p.borrow_mut().clear());
            let src = root.join("neu.mp3");
            touch(&src, "neu");
            let err = import_tracks_core(&root, "book_1", &[src.clone()], append).unwrap_err();
            if broken {
                assert!(err.contains("Abgleichstand"), "{name}: {err}");
            } else {
                assert!(err.contains("teil_003.mp3"), "{name}: {err}");
                assert_eq!(
                    std::fs::read(dir.join("sync.json")).unwrap(),
                    std::fs::read(root.join("sync-erwartet.json")).unwrap(),
                    "{name}"
                );
            }
            assert_eq!(std::fs::read(dir.join("buch.json")).unwrap(), before_book, "{name}");
            assert_eq!(audio_listing(&dir), before_files, "{name}");
            assert_eq!(std::fs::read_to_string(dir.join("audio/hoerbuch.mp3")).unwrap(), "alt");
            assert!(PARKED_NAMES.with(|p| p.borrow().is_empty()), "{name}");
            assert!(src.is_file());
            AFTER_FIRST_READ.with(|h| h.set(None));
        }
    }

    /// Mehrteilimport in ein gerade unlesbares Buch: dieselbe Meldung wie beim
    /// Einzelimport, nichts kopiert, nichts gelöscht.
    #[test]
    fn tracks_import_into_an_unreadable_book_says_so() {
        let root = scratch("tracks-unreadable");
        let dir = root.join("book_1");
        touch(&dir.join("buch.json"), "{kaputt");
        touch(&dir.join("audio/teil_001.mp3"), "alt");
        let src = root.join("quelle.mp3");
        touch(&src, "neu");
        let err = import_tracks_core(&root, "book_1", &[src.clone()], false).unwrap_err();
        assert!(err.contains("nicht lesbar"), "{err}");
        assert_eq!(std::fs::read_to_string(dir.join("buch.json")).unwrap(), "{kaputt");
        assert_eq!(std::fs::read_to_string(dir.join("audio/teil_001.mp3")).unwrap(), "alt");
        assert!(src.is_file());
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
        let back = restore_t(&root, &["book_1".into()]).unwrap();
        assert_eq!(back.books.len(), 1);
        assert_eq!(list_books(&root).len(), 1);
        assert!(
            root.join("book_1/.entfernt").is_file(),
            "Stempel bleibt (lva#1312)"
        );

        // Ohne Angabe läuft nichts ab, auch kein uralter Eintrag (lva#1312).
        purge_in(&root, None).unwrap();
        assert!(root.join(".papierkorb/book_2").exists());
        std::fs::write(root.join(".papierkorb/book_2/.entfernt"), "0").unwrap();
        purge_in(&root, None).unwrap();
        assert!(root.join(".papierkorb/book_2/buch.json").is_file());
        purge_ids(&root, &["book_2".into()]).unwrap();
        assert!(!root.join(".papierkorb/book_2").exists());

        trash_in(&root, &["book_1".into()]).unwrap();
        // Gleiche Kennung schon im Papierkorb: abgelehnt, der ältere Eintrag bleibt.
        audio_book(&root, "book_1", "A2", legacy("hoerbuch.mp3", None, None));
        assert!(trash_in(&root, &["book_1".into()]).is_err());
        assert!(root.join("book_1").is_dir());
        assert!(root.join(".papierkorb/book_1/audio/hoerbuch.mp3").is_file());
        std::fs::remove_dir_all(root.join("book_1")).unwrap();
        purge_ids(&root, &["book_1".into()]).unwrap();
        assert!(!root.join(".papierkorb/book_1").exists());
        assert!(trash_in(&root, &["../x".into()]).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Eine unterbrochene Löschung wird nie von selbst fortgesetzt (lva#1312): das
    /// Zurückholen sperrt sie, nennt den Ausweg und lässt Absicht und Ordner, wie sie
    /// sind; auch ein Aufräumen ohne Auswahl tut nichts. Erst das erneut bestätigte
    /// Löschen schließt ab, auch ohne Ordner.
    #[test]
    fn unterbrochenes_loeschen_ruht_bis_zur_erneuten_bestaetigung() {
        let root = scratch("trash-absicht");
        audio_book(&root, "book_1", "A", legacy("hoerbuch.mp3", None, None));
        trash_in(&root, &["book_1".into()]).unwrap();
        let absicht = root.join(".papierkorb/.loeschabsicht-book_1.json");
        let roh = absicht_mit_kennung(&root, "book_1");
        let roh = roh.as_str();
        std::fs::write(&absicht, roh).unwrap();
        let liste = trash_list_in(&root);
        assert!(liste.iter().any(|e| e.book.id == "book_1" && e.interrupted));
        let err = restore_t(&root, &["book_1".into()]).unwrap_err();
        assert!(err.contains("erneut endgültig löschen"), "{err}");
        assert!(!root.join("book_1").exists());
        assert!(root.join(".papierkorb/book_1/buch.json").is_file());
        assert_eq!(std::fs::read_to_string(&absicht).unwrap(), roh);
        purge_in(&root, None).unwrap();
        assert!(root.join(".papierkorb/book_1/buch.json").is_file());
        assert_eq!(std::fs::read_to_string(&absicht).unwrap(), roh);
        std::fs::remove_file(root.join(".papierkorb/book_1/buch.json")).unwrap();
        let liste = trash_list_in(&root);
        assert!(
            liste.iter().any(|e| e.book.id == "book_1" && e.interrupted),
            "ohne buch.json weiter sichtbar"
        );
        purge_ids(&root, &["book_1".into()]).unwrap();
        assert!(!root.join(".papierkorb/book_1").exists());
        assert!(!absicht.exists());
        assert!(trash_list_in(&root).is_empty());
        // Ein wiederholter Purge ohne Ordner schließt eine liegengebliebene Absicht ab.
        std::fs::write(&absicht, roh).unwrap();
        purge_ids(&root, &["book_1".into()]).unwrap();
        assert!(!absicht.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Gesamtablauf mit Neustart (lva#1312): Entfernen, Zurückholen, erneut Entfernen,
    /// unterbrochenes Löschen, Neustart, Abgleich-freie Wartezeit, erneute Bestätigung.
    /// Zu keinem Zeitpunkt löscht oder bewegt etwas ohne ausdrückliche Auswahl.
    #[test]
    fn papierkorb_gesamtablauf_mit_neustart() {
        let root = scratch("papierkorb-ablauf");
        let data = root.parent().unwrap().to_path_buf();
        audio_book(&root, "book_1", "A", legacy("hoerbuch.mp3", None, None));
        audio_book(&root, "book_2", "B", legacy("hoerbuch.mp3", None, None));
        trash_in(&root, &["book_1".into(), "book_2".into()]).unwrap();
        restore_t(&root, &["book_1".into()]).unwrap();
        trash_in(&root, &["book_1".into()]).unwrap();
        // Beide uralt gestempelt: früher wären sie beim Öffnen abgelaufen.
        for id in ["book_1", "book_2"] {
            std::fs::write(root.join(TRASH).join(id).join(TRASH_STAMP), b"1").unwrap();
        }
        // Löschen von book_1 bricht nach dem Schreiben der Absicht ab (Absturz).
        let absicht = root.join(TRASH).join(".loeschabsicht-book_1.json");
        std::fs::write(&absicht, absicht_mit_kennung(&root, "book_1")).unwrap();
        // „Neustart“: Startschritt und Öffnen der Bibliothek.
        for _ in 0..2 {
            assert_eq!(
                crate::commands::library_layout::papierkorb_beim_start(&data),
                1
            );
            purge_in(&root, None).unwrap();
        }
        assert!(root.join(TRASH).join("book_1/buch.json").is_file());
        assert!(root.join(TRASH).join("book_2/buch.json").is_file());
        assert!(absicht.is_file());
        let liste = trash_list_in(&root);
        assert_eq!(liste.len(), 2);
        assert!(liste.iter().any(|e| e.book.id == "book_1" && e.interrupted));
        assert!(liste
            .iter()
            .any(|e| e.book.id == "book_2" && !e.interrupted));
        // Zurückholen: book_2 kommt, book_1 bleibt gesperrt und unverändert.
        let ids: Vec<String> = ["book_1", "book_2"].map(String::from).into();
        assert!(restore_t(&root, &ids).is_err());
        assert!(read_book(&root.join("book_2")).is_some());
        assert!(root.join(TRASH).join("book_1/buch.json").is_file());
        assert!(!root.join("book_1").exists());
        // Erst die erneute Bestätigung schließt ab; danach ist nichts mehr offen.
        purge_ids(&root, &["book_1".into()]).unwrap();
        assert!(!root.join(TRASH).join("book_1").exists());
        assert!(!absicht.exists());
        assert_eq!(
            crate::commands::library_layout::papierkorb_beim_start(&data),
            0
        );
        assert!(trash_list_in(&root).is_empty());
        assert!(read_book(&root.join("book_2")).is_some());
        let _ = std::fs::remove_dir_all(&data);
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
    fn merge_into_a_target_without_audio_clears_stale_files() {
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
        assert!(!root.join("book_1/audio/hoerbuch.mp3").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod online_tests {
    use super::*;
    use crate::managers::youtube::test_support::{delayed, json_ok, serve, Seen};
    use crate::projekte::tests_p4::versandumgebung;
    use crate::projekte::versandschutz::{testprofil, TESTBESTAND};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::oneshot;
    use wai_projekte::Klasse;

    const ISBN: &str = "9783161484100";
    const HIT: &str = r#"{"docs":[{"key":"/works/OL1W","title":"B","cover_i":7}]}"#;
    // Die Tests teilen sich die vier Plätze und die prozessweite Versandsperre.
    static ONLINE_TESTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    // Der Server hält die Verbindung bis zum Abbruch offen. Die Barriere
    // liegt hinter dem vollständigen Request, optional mitten im Antwortkörper.
    async fn haenger(teil: &'static [u8]) -> (url::Url, Seen, oneshot::Receiver<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Seen::default();
        let log = seen.clone();
        let (bereit, angekommen) = oneshot::channel();
        tokio::spawn(async move {
            let mut bereit = Some(bereit);
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(sock.read_u8().await.unwrap());
                }
                log.lock()
                    .unwrap()
                    .push(String::from_utf8(request).unwrap());
                if let Some(bereit) = bereit.take() {
                    sock.write_all(teil).await.unwrap();
                    bereit.send(()).unwrap();
                }
                tokio::spawn(async move {
                    let _ = sock.read_u8().await;
                });
            }
        });
        (base.parse().unwrap(), seen, angekommen)
    }

    fn profil(pfad: &Path, wert: &str) {
        let roh = serde_json::json!({"settings":{"compliance_profile":wert}});
        std::fs::write(pfad, roh.to_string()).unwrap();
    }

    async fn wechsel(pfad: PathBuf) {
        let _guard = crate::projekte::versandschutz::profil_gewechselt()
            .await
            .unwrap();
        profil(&pfad, "local_only");
    }

    struct TestAblage {
        pfad: PathBuf,
        fehler: bool,
    }

    impl crate::settings::EinstellungsAblage for TestAblage {
        fn lesen(&self) -> Option<serde_json::Value> {
            let roh = std::fs::read_to_string(&self.pfad).unwrap();
            serde_json::from_str::<serde_json::Value>(&roh)
                .unwrap()
                .get("settings")
                .cloned()
        }

        fn schreiben(&self, wert: serde_json::Value) {
            let roh = serde_json::json!({"settings": wert});
            std::fs::write(&self.pfad, roh.to_string()).unwrap();
        }

        fn profil_speichern(&self, wert: serde_json::Value) -> Result<(), String> {
            if self.fehler {
                return Err("Testfehler".into());
            }
            self.schreiben(wert);
            Ok(())
        }

        fn spiegeln(&self, _: &crate::settings::AppSettings) -> Result<(), String> {
            Ok(())
        }
    }

    async fn profilwechsel_mit_modellversand(fehler: bool) {
        use crate::app_context::berechtigung::Zaehler;
        use crate::managers::compliance::ComplianceProfile;
        use crate::settings::{self, EinstellungsAblage};

        let _test = ONLINE_TESTS.lock().await;
        let (data, _meetings, dienst, _) = versandumgebung().await;
        let ablage = TestAblage {
            pfad: data.path().join("profil.json"),
            fehler,
        };
        let zaehler = Zaehler::neu();
        profil(&ablage.pfad, "eu");
        testprofil(&ablage.pfad);
        let (base, seen) = serve(vec![json_ok(HIT)]).await;
        TESTBESTAND
            .scope(
                (dienst, data.path().to_owned()),
                TESTZIEL.scope(base.parse().unwrap(), async {
                    let leser = Nachweis::ohne().pruefen().await.unwrap();
                    let wechsel = settings::profil_aendern_in(
                        &ablage,
                        &zaehler,
                        ComplianceProfile::LocalOnly,
                    );
                    fn send<T: Send>(_: &T) {}
                    send(&wechsel);
                    tokio::pin!(wechsel);
                    assert!(futures_util::poll!(&mut wechsel).is_pending());
                    assert!(profilstand().is_none());
                    assert_eq!(
                        open_library_get(OPEN_LIBRARY_SEARCH, &[])
                            .await
                            .unwrap_err(),
                        LOCAL_ONLY
                    );
                    assert_eq!(anzahl(&seen), 0);

                    // Die Einstellungssperre muss frei sein. Ein anderer
                    // Richtlinienbefehl darf auch bei aktivem Leser schreiben.
                    drop(zaehler.sperren());
                    settings::richtlinie_aendern_in(
                        &ablage,
                        &zaehler,
                        |s| s.meeting_own_domains = vec!["example.org".into()],
                        None,
                    )
                    .unwrap();
                    drop(leser);
                    let ergebnis = wechsel.await;
                    let roh = ablage.lesen().unwrap();
                    assert_eq!(
                        roh["meeting_own_domains"],
                        serde_json::json!(["example.org"])
                    );
                    if fehler {
                        assert_eq!(ergebnis.unwrap_err(), "Testfehler");
                        assert_eq!(roh["compliance_profile"], "eu");
                        open_library_get(OPEN_LIBRARY_SEARCH, &[]).await.unwrap();
                        assert_eq!(anzahl(&seen), 1);
                    } else {
                        ergebnis.unwrap();
                        assert_eq!(roh["compliance_profile"], "local_only");
                        assert_eq!(
                            open_library_get(OPEN_LIBRARY_SEARCH, &[])
                                .await
                                .unwrap_err(),
                            LOCAL_ONLY
                        );
                        assert_eq!(anzahl(&seen), 0);
                    }
                }),
            )
            .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn profilwechsel_wartet_mehrere_threads() {
        profilwechsel_mit_modellversand(false).await;
    }

    #[tokio::test]
    async fn profilwechsel_wartet_ein_thread() {
        profilwechsel_mit_modellversand(false).await;
    }

    #[tokio::test]
    async fn profilwechsel_speicherfehler_gibt_abrufe_wieder_frei() {
        profilwechsel_mit_modellversand(true).await;
    }

    /// Der Versand wartet schon auf die Lesesperre, während „Nur lokal“ gespeichert wird.
    #[tokio::test]
    async fn profilwechsel_sperrt_wartenden_modellversand() {
        let _test = ONLINE_TESTS.lock().await;
        let data = tempfile::tempdir().unwrap();
        let pfad = data.path().join("profil.json");
        profil(&pfad, "eu");
        testprofil(&pfad);
        assert!(Nachweis::ohne().cloud().await.is_ok());
        let wechsel = crate::projekte::versandschutz::profil_gewechselt()
            .await
            .unwrap();
        let versand = Nachweis::ohne().cloud();
        tokio::pin!(versand);
        assert!(futures_util::poll!(&mut versand).is_pending());
        profil(&pfad, "local_only");
        drop(wechsel);
        assert!(versand.await.is_err());
    }

    #[tokio::test]
    async fn profilwechsel_frist_gibt_abrufe_wieder_frei() {
        use crate::projekte::versandschutz::{gesperrt, profil_gewechselt};

        let _test = ONLINE_TESTS.lock().await;
        let data = tempfile::tempdir().unwrap();
        let pfad = data.path().join("profil.json");
        profil(&pfad, "eu");
        testprofil(&pfad);
        let leser = Nachweis::ohne().pruefen().await.unwrap();
        tokio::time::pause();
        let wechsel = profil_gewechselt();
        tokio::pin!(wechsel);
        assert!(futures_util::poll!(&mut wechsel).is_pending());
        tokio::time::advance(Duration::from_secs(15)).await;
        assert_eq!(wechsel.await.err().unwrap(), gesperrt().alte_textform());
        assert!(profilstand().is_some());
        drop(leser);
    }

    #[tokio::test]
    async fn profilwechsel_vor_koepfen_und_nach_rueckkehr() {
        let _test = ONLINE_TESTS.lock().await;
        let (data, _meetings, dienst, _) = versandumgebung().await;
        let pfad = data.path().join("profil.json");
        profil(&pfad, "eu");
        testprofil(&pfad);
        let (base, seen, angekommen) = haenger(b"").await;
        TESTBESTAND
            .scope(
                (dienst, data.path().to_owned()),
                TESTZIEL.scope(base, async {
                    let abruf = crate::isbn::isbn_lookup(ISBN.into());
                    tokio::pin!(abruf);
                    tokio::select! {
                        signal = angekommen => signal.unwrap(),
                        result = &mut abruf => panic!("{result:?}"),
                    }
                    let (result, ()) = tokio::join!(&mut abruf, wechsel(pfad));
                    assert_eq!(result.unwrap_err(), LOCAL_ONLY);
                    assert_eq!(anzahl(&seen), 1);
                    assert_eq!(
                        crate::isbn::isbn_lookup(ISBN.into()).await.unwrap_err(),
                        LOCAL_ONLY
                    );
                    assert_eq!(anzahl(&seen), 1);
                }),
            )
            .await;
    }

    #[tokio::test]
    async fn profilwechsel_mitten_im_koerper() {
        let _test = ONLINE_TESTS.lock().await;
        let (data, _meetings, dienst, _) = versandumgebung().await;
        let pfad = data.path().join("profil.json");
        profil(&pfad, "eu");
        testprofil(&pfad);
        let (base, seen, angekommen) =
            haenger(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{").await;
        TESTBESTAND
            .scope(
                (dienst, data.path().to_owned()),
                TESTZIEL.scope(base, async {
                    let antwort = open_library_get(OPEN_LIBRARY_SEARCH, &[]).await.unwrap();
                    angekommen.await.unwrap();
                    let text = antwort.text();
                    tokio::pin!(text);
                    assert!(futures_util::poll!(&mut text).is_pending());
                    // Erst danach anhalten: Mit stehender Uhr läuft die Frist der Versandsperre
                    // sofort ab, wenn ein anderer Test sie gerade hält.
                    wechsel(pfad).await;
                    tokio::time::pause();
                    tokio::time::advance(Duration::from_millis(100)).await;
                    assert_eq!(
                        futures_util::poll!(&mut text),
                        std::task::Poll::Ready(Err(LOCAL_ONLY.into()))
                    );
                    assert_eq!(anzahl(&seen), 1);
                }),
            )
            .await;
    }

    #[tokio::test]
    async fn volle_vorschau_und_gesamtfrist() {
        let _test = ONLINE_TESTS.lock().await;
        let data = tempfile::tempdir().unwrap();
        let pfad = data.path().join("profil.json");
        profil(&pfad, "eu");
        testprofil(&pfad);
        let (base, seen) = serve(vec![json_ok(HIT)]).await;
        let _plaetze = VORSCHAUEN.acquire_many(4).await.unwrap();
        tokio::time::pause();
        TESTZIEL
            .scope(base.parse().unwrap(), async {
                let frist = vorschau_frist(preview(71, None));
                tokio::pin!(frist);
                assert!(futures_util::poll!(&mut frist).is_pending());
                tokio::time::advance(Duration::from_secs(20)).await;
                assert_eq!(frist.await.unwrap_err(), OFFLINE);
                drop(_plaetze);
                let _plaetze = VORSCHAUEN.acquire_many(4).await.unwrap();
                let dienste = TESTDIENSTE.scope((), vorschau_frist(preview(71, None)));
                tokio::pin!(dienste);
                assert!(futures_util::poll!(&mut dienste).is_pending());
                tokio::time::advance(Duration::from_secs(19)).await;
                drop(_plaetze);
                assert!(futures_util::poll!(&mut dienste).is_pending());
                tokio::time::advance(Duration::from_secs(1)).await;
                assert_eq!(dienste.await.unwrap_err(), OFFLINE);
                let _plaetze = VORSCHAUEN.acquire_many(4).await.unwrap();
                let wartend = vorschau_frist(preview(71, None));
                tokio::pin!(wartend);
                assert!(futures_util::poll!(&mut wartend).is_pending());
                profil(&pfad, "local_only");
                tokio::time::advance(Duration::from_millis(100)).await;
                assert_eq!(wartend.await.unwrap_err(), LOCAL_ONLY);
                assert_eq!(anzahl(&seen), 0);
            })
            .await;
    }

    #[tokio::test]
    async fn freie_treffer_erst_nach_metadatenuebernahme_gebunden() {
        let _test = ONLINE_TESTS.lock().await;
        let (data, _meetings, dienst, _) = versandumgebung().await;
        let (dir, mut book) = buch(data.path());
        let hit = r#"{"docs":[{"title":"Neues Buch","cover_i":914,"author_name":["A"]}]}"#;
        let (base, seen) = serve(vec![json_ok(hit)]).await;
        TESTBESTAND
            .scope(
                (dienst, data.path().to_owned()),
                TESTZIEL.scope(base.parse().unwrap(), async {
                    library_metadata_search("Neues Buch".into(), "A".into(), None)
                        .await
                        .unwrap();
                    assert!(cover_erlaubt(None, 914));
                    assert_eq!(
                        fetch_cover(&dir, &book.id, Some(914), None)
                            .await
                            .unwrap_err(),
                        PROJECT
                    );
                    book.title = "Neues Buch".into();
                    book.authors = vec!["A".into()];
                    book.metadata_source = Some("openlibrary".into());
                    write_book(&dir, &book).unwrap();
                    cover_uebernehmen(&book);
                    assert!(cover_erlaubt(Some((&dir, &book.id)), 914));
                    assert!(cover_erlaubt(None, 914));
                    assert_eq!(anzahl(&seen), 1);
                }),
            )
            .await;
    }

    #[test]
    fn cover_speicher_verdraengt_aelteste_und_liest_bucheintrag() {
        let mut treffer = std::collections::VecDeque::new();
        for id in 1..=513 {
            eintragen(&mut treffer, Some("book_1"), id, None);
        }
        assert_eq!(treffer.len(), 512);
        assert_eq!(treffer.front().unwrap().cover, 2);
        let data = tempfile::tempdir().unwrap();
        let (dir, book) = buch(data.path());
        let mut roh = serde_json::to_value(&book).unwrap();
        roh["cover_id"] = 763.into();
        std::fs::write(dir.join("buch.json"), roh.to_string()).unwrap();
        assert!(cover_erlaubt(Some((&dir, &book.id)), 763));
        assert!(!cover_erlaubt(Some((&dir, "book_2")), 763));
    }

    #[tokio::test]
    async fn fremdes_freigegebenes_buch_erhaelt_kein_cover() {
        let _test = ONLINE_TESTS.lock().await;
        let (data, _meetings, dienst, _) = versandumgebung().await;
        let (dir, book) = buch(data.path());
        let mut fremd = book.clone();
        fremd.id = "book_2".into();
        fremd.text.as_mut().unwrap().page_id = "page_frei".into();
        let ander = data.path().join("library/book_2");
        write_book(&ander, &fremd).unwrap();
        let frei = dienst
            .anlegen("Frei", Klasse::Internal, false)
            .await
            .unwrap();
        for seite in ["page_test", "page_frei"] {
            dienst.seite_zuordnen(&frei.id, seite).await.unwrap();
        }
        let (base, seen) = serve(vec![json_ok(&HIT.replace("7", "813"))]).await;
        TESTBESTAND
            .scope(
                (dienst, data.path().to_owned()),
                TESTZIEL.scope(base.parse().unwrap(), async {
                    online_candidates(&dir, &book, vec![]).await.unwrap();
                    assert!(cover_erlaubt(Some((&dir, &book.id)), 813));
                    let vorher = anzahl(&seen);
                    assert_eq!(vorher, 3);
                    assert_eq!(
                        preview(813, Some((&ander, &fremd.id))).await.unwrap_err(),
                        PROJECT
                    );
                    assert_eq!(
                        fetch_cover(&ander, &fremd.id, Some(813), Some(ISBN))
                            .await
                            .unwrap_err(),
                        PROJECT
                    );
                    assert_eq!(preview(813, None).await.unwrap_err(), PROJECT);
                    assert_eq!(anzahl(&seen), vorher);
                }),
            )
            .await;
    }

    #[tokio::test]
    async fn seite_speichern_waehrend_cover_haengt() {
        let _test = ONLINE_TESTS.lock().await;
        let (data, _meetings, dienst, _) = versandumgebung().await;
        let (dir, book) = buch(data.path());
        let (base, seen, angekommen) = haenger(b"").await;
        cover_merken(Some(&book.id), 992, None);
        let datei = data.path().join("projects/page_test/state.json");
        std::fs::create_dir_all(datei.parent().unwrap()).unwrap();
        let abruf = TESTBESTAND.scope(
            (dienst, data.path().to_owned()),
            TESTZIEL.scope(base, preview(992, Some((&dir, &book.id)))),
        );
        tokio::pin!(abruf);
        tokio::select! {
            signal = angekommen => signal.unwrap(),
            result = &mut abruf => panic!("{result:?}"),
        }
        tokio::time::pause();
        let start = tokio::time::Instant::now();
        let schreiber = tokio::task::spawn_blocking(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .build()
                .unwrap();
            runtime.block_on(async {
                let _schutz = crate::projekte::versandschutz::bibliothek().unwrap();
                let _guard = crate::commands::pages::lock();
                crate::commands::pages::write_atomic(&datei, b"{}").unwrap();
                std::fs::read(datei).unwrap()
            })
        });
        let (result, gespeichert) = tokio::join!(&mut abruf, schreiber);
        assert!(start.elapsed() < Duration::from_secs(1));
        assert_eq!(result.unwrap_err(), PROJECT);
        assert_eq!(gespeichert.unwrap().as_slice(), b"{}");
        assert_eq!(anzahl(&seen), 1);
    }

    #[test]
    fn dns_verwirft_gemischte_und_eingebettete_adressen() {
        let adresse = |ip: &str| std::net::SocketAddr::new(ip.parse().unwrap(), 0);
        let public = adresse("93.184.216.34");
        for ip in [
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "127.0.0.1",
            "169.254.1.2",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:192.168.1.1",
            "::127.0.0.1",
        ] {
            assert!(
                gepruefte_adressen([public, adresse(ip)].into_iter()).is_err(),
                "{ip}"
            );
        }
        let erlaubt = [public, adresse("2606:4700::1")];
        assert_eq!(
            gepruefte_adressen(erlaubt.into_iter())
                .unwrap()
                .collect::<Vec<_>>(),
            erlaubt
        );
    }

    #[test]
    fn dns_sperrt_private_ziele_und_laesst_den_proxy_zu() {
        let privat = || {
            ["127.0.0.1:0", "10.0.0.5:0"]
                .into_iter()
                .map(|a| a.parse::<std::net::SocketAddr>().unwrap())
        };
        for ziel in [
            "openlibrary.org",
            "covers.openlibrary.org",
            "archive.org",
            "ia800505.us.archive.org",
        ] {
            assert!(dns_filtern(ziel, privat()).is_err(), "{ziel}");
        }
        assert_eq!(
            dns_filtern("proxy.firma.example", privat())
                .unwrap()
                .count(),
            2
        );
    }

    #[tokio::test]
    async fn abruf_geht_ueber_den_eingestellten_proxy() {
        use tokio::io::AsyncReadExt;
        let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = proxy.local_addr().unwrap().port();
        let client = online_client()
            .proxy(reqwest::Proxy::all(format!("http://localhost:{port}")).unwrap())
            .build()
            .unwrap();
        let abruf = client
            .get("https://covers.openlibrary.org/b/id/1-L.jpg")
            .send();
        let annahme = async {
            let (mut sock, _) = proxy.accept().await.unwrap();
            let mut kopf = vec![0; 1024];
            let n = sock.read(&mut kopf).await.unwrap();
            String::from_utf8_lossy(&kopf[..n]).into_owned()
        };
        let (antwort, kopf) = tokio::join!(abruf, annahme);
        assert!(antwort.is_err());
        assert!(
            kopf.starts_with("CONNECT covers.openlibrary.org:443 "),
            "{kopf}"
        );
    }

    #[tokio::test]
    async fn fremde_weiterleitungen_erreichen_keinen_zweiten_serveraufruf() {
        let _test = ONLINE_TESTS.lock().await;
        let (data, _meetings, dienst, _) = versandumgebung().await;
        let ziele = [
            "https://evilarchive.org/download/x",
            "https://x.us.archive.org/x",
            "https://ia1.us.archive.org.evil.org/x",
            "https://ia1.us.archive.org:444/x",
            "https://user@ia1.us.archive.org/x",
            "https://archive.org/details/x",
        ];
        let antworten = ziele
            .iter()
            .map(|ziel| {
                format!("HTTP/1.1 302 Found\r\nLocation: {ziel}\r\nContent-Length: 0\r\n\r\n")
                    .into_bytes()
            })
            .collect();
        let (base, seen) = serve::<Vec<u8>>(antworten).await;
        cover_merken(None, 553, None);
        TESTBESTAND
            .scope(
                (dienst, data.path().to_owned()),
                TESTZIEL.scope(base.parse().unwrap(), async {
                    for n in 1..=ziele.len() {
                        assert_eq!(preview(553, None).await.unwrap_err(), OFFLINE);
                        assert_eq!(anzahl(&seen), n);
                    }
                }),
            )
            .await;
    }

    fn anzahl(seen: &Seen) -> usize {
        seen.lock().unwrap().len()
    }

    fn buch(data: &Path) -> (PathBuf, LibraryBook) {
        let dir = data.join("library/book_1");
        let book = LibraryBook {
            id: "book_1".into(),
            title: "Titel".into(),
            isbn: Some(ISBN.into()),
            text: Some(TextVersion {
                page_id: "page_test".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        write_book(&dir, &book).unwrap();
        let buch = read_book(&dir).unwrap();
        (dir, buch)
    }

    async fn gesperrt(dir: &Path, book: &LibraryBook, code: &str) {
        let id = &book.id;
        for isbn in [Some(ISBN), None] {
            let result =
                open_library_search(Herkunft::Suche(dir, book), &book.title, "", isbn, 8, 8).await;
            assert_eq!(result.unwrap_err(), code);
        }
        assert_eq!(
            crate::isbn::isbn_lookup(ISBN.into()).await.unwrap_err(),
            code
        );
        assert_eq!(
            library_metadata_search("Titel".into(), String::new(), None)
                .await
                .unwrap_err(),
            code
        );
        assert_eq!(
            library_metadata_search(String::new(), String::new(), Some(ISBN.into()))
                .await
                .unwrap_err(),
            code
        );
        assert_eq!(
            library_description("/works/OL1W".into()).await.unwrap_err(),
            code
        );
        assert_eq!(
            online_candidates(dir, book, vec![]).await.unwrap_err(),
            code
        );
        assert_eq!(
            abruf(
                "https://openlibrary.org/works/OL1W/editions.json",
                &[],
                Herkunft::Suche(dir, book)
            )
            .await
            .unwrap_err(),
            code
        );
        assert_eq!(fetch_cover(dir, id, Some(7), None).await.unwrap_err(), code);
        assert_eq!(
            fetch_cover(dir, id, None, Some(ISBN)).await.unwrap_err(),
            code
        );
        assert_eq!(preview(7, Some((dir, id))).await.unwrap_err(), code);
        assert_eq!(preview(7, None).await.unwrap_err(), code);
    }

    #[tokio::test]
    async fn profil_und_bestand_zaehlen_jeden_ausgang() {
        let _test = ONLINE_TESTS.lock().await;
        let (data, _meetings, dienst, privat) = versandumgebung().await;
        let (dir, book) = buch(data.path());
        let profil = data.path().join("profil.json");
        testprofil(&profil);
        let (base, seen) = serve(vec![json_ok(HIT)]).await;
        TESTBESTAND
            .scope(
                (dienst.clone(), data.path().to_owned()),
                TESTZIEL.scope(base.parse().unwrap(), async {
                    for roh in [
                        r#"{"settings":{"compliance_profile":"local_only"}}"#,
                        "{",
                        "{}",
                        r#"{"settings":{"compliance_profile":null}}"#,
                    ] {
                        std::fs::write(&profil, roh).unwrap();
                        gesperrt(&dir, &book, LOCAL_ONLY).await;
                        assert_eq!(anzahl(&seen), 0);
                    }
                    std::fs::write(&profil, r#"{"settings":{"compliance_profile":"eu"}}"#).unwrap();
                    crate::isbn::isbn_lookup(ISBN.into()).await.unwrap();
                    library_metadata_search("Titel".into(), String::new(), None)
                        .await
                        .unwrap();
                    library_description("/works/OL1W".into()).await.unwrap();
                    online_candidates(&dir, &book, vec![]).await.unwrap();
                    assert_eq!(anzahl(&seen), 6);
                    let log = seen.lock().unwrap().clone();
                    assert!(log[3].contains("isbn="));
                    assert!(log[4].contains("title="));
                    assert!(log[5].contains("/editions.json"));

                    let art9 = dienst
                        .anlegen("Art9", Klasse::Internal, true)
                        .await
                        .unwrap()
                        .id;
                    for projekt in [&privat, &art9] {
                        dienst.seite_zuordnen(projekt, "page_test").await.unwrap();
                        gesperrt(&dir, &book, PROJECT).await;
                        assert_eq!(anzahl(&seen), 6);
                        dienst.seite_entfernen(projekt, "page_test").await.unwrap();
                    }
                    dienst.seite_zuordnen(&privat, "page_frei").await.unwrap();
                    gesperrt(&dir, &book, PROJECT).await;
                    assert_eq!(anzahl(&seen), 6);
                    let frei = dienst
                        .anlegen("Frei", Klasse::Internal, false)
                        .await
                        .unwrap()
                        .id;
                    dienst.seite_zuordnen(&frei, "page_test").await.unwrap();
                    online_candidates(&dir, &book, vec![]).await.unwrap();
                    assert_eq!(anzahl(&seen), 9);
                    assert_eq!(
                        fetch_cover(&dir, &book.id, None, Some("316148410X"))
                            .await
                            .unwrap_err(),
                        PROJECT
                    );
                    assert_eq!(anzahl(&seen), 9);
                }),
            )
            .await;
    }

    #[tokio::test]
    async fn wechsel_vor_titelsuche_ausgaben_und_umleitung() {
        let _test = ONLINE_TESTS.lock().await;
        let (data, _meetings, dienst, privat) = versandumgebung().await;
        let (dir, book) = buch(data.path());
        let redirect = b"HTTP/1.1 302 Found\r\nLocation: /search.json?limit=1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        for (vorher, antwort) in [(0, json_ok(HIT)), (1, json_ok(HIT)), (0, redirect.to_vec())] {
            let mut replies = vec![delayed(0, json_ok(HIT)); vorher];
            replies.push(delayed(250, antwort));
            let (base, seen) = serve(replies).await;
            let suche = TESTBESTAND.scope(
                (dienst.clone(), data.path().to_owned()),
                TESTZIEL.scope(
                    base.parse().unwrap(),
                    online_candidates(&dir, &book, vec![]),
                ),
            );
            let wechsel = async {
                while anzahl(&seen) <= vorher {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
                dienst.seite_zuordnen(&privat, "page_test").await.unwrap();
            };
            let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
                tokio::join!(suche, wechsel)
            })
            .await
            .unwrap();
            assert_eq!(result.unwrap_err(), PROJECT);
            assert_eq!(anzahl(&seen), vorher + 1);
            dienst.seite_entfernen(&privat, "page_test").await.unwrap();
        }
    }

    #[test]
    fn cover_ziele_sind_genau_die_echten_stationen() {
        let erlaubt = |u: &str| ziel_erlaubt(&url::Url::parse(u).unwrap(), true);
        // So leitet covers.openlibrary.org tatsächlich weiter.
        assert!(erlaubt("https://covers.openlibrary.org/b/id/7-M.jpg"));
        assert!(erlaubt(
            "https://archive.org/download/m_covers_0012/m_covers_0012_54.zip/0012547191-M.jpg"
        ));
        assert!(erlaubt(
            "https://ia600505.us.archive.org/view_archive.php?archive=/5/x.zip&file=7-M.jpg"
        ));
        for fremd in [
            "https://evilarchive.org/download/x",
            "https://x.us.archive.org/x",
            "https://ia1.us.archive.org.evil.org/x",
            "https://ia.us.archive.org/x",
            "https://ia1.us.archive.org/",
            "https://archive.org/download/",
            "https://covers.openlibrary.org/details/x",
            "http://ia600505.us.archive.org/x.jpg",
            "https://ia600505.us.archive.org:8443/x.jpg",
            "https://us.archive.org.example.com/x.jpg",
            "https://fremdus.archive.org/x.jpg",
            "https://a@ia600505.us.archive.org/x.jpg",
            "https://archive.org/details/x",
        ] {
            assert!(!erlaubt(fremd), "{fremd}");
        }
    }

    #[tokio::test]
    async fn cover_ziele_bildkopf_und_groesse() {
        let _test = ONLINE_TESTS.lock().await;
        let (data, _meetings, dienst, _) = versandumgebung().await;
        let (dir, book) = buch(data.path());
        let (fremd, fremde_abrufe) = serve(vec![json_ok("{}")]).await;
        let umleitung =
            format!("HTTP/1.1 302 Found\r\nLocation: {fremd}\r\nContent-Length: 0\r\n\r\n");
        let mut jpeg = vec![0xff, 0xd8, 0xff];
        jpeg.resize(600, 0);
        let bild = |bytes: &[u8]| {
            let mut reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                bytes.len()
            )
            .into_bytes();
            reply.extend_from_slice(bytes);
            reply
        };
        let (base, seen) = serve(vec![
            umleitung.into_bytes(),
            b"HTTP/1.1 302 Found\r\nLocation: /b/id/7-M.jpg\r\nContent-Length: 0\r\n\r\n".to_vec(),
            bild(&jpeg),
            bild(b"<svg/>"),
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                MAX_COVER_BYTES + 1
            )
            .into_bytes(),
            bild(&jpeg),
            bild(b"\x89PNG\r\n\x1a\n"),
            bild(b"RIFF\x0c\0\0\0WEBPVP8 "),
            bild(&jpeg),
            bild(&jpeg),
        ])
        .await;
        TESTBESTAND
            .scope(
                (dienst, data.path().to_owned()),
                TESTZIEL.scope(base.parse().unwrap(), async {
                    for id in [-1, 0] {
                        assert!(preview(id, None).await.is_err());
                    }
                    assert_eq!(anzahl(&seen), 0);
                    cover_merken(None, 7, None);
                    cover_merken(Some(&book.id), 7, None);
                    assert!(preview(7, None).await.is_err());
                    assert!(preview(7, None)
                        .await
                        .unwrap()
                        .starts_with("data:image/jpeg;"));
                    for _ in 0..2 {
                        assert!(preview(7, None).await.is_err());
                    }
                    assert_eq!(anzahl(&fremde_abrufe), 0);
                    for mime in ["jpeg", "png", "webp"] {
                        let url = preview(7, Some((&dir, &book.id))).await.unwrap();
                        assert!(url.starts_with(&format!("data:image/{mime};base64,")));
                    }
                    fetch_cover(&dir, &book.id, Some(7), None).await.unwrap();
                    fetch_cover(&dir, &book.id, None, Some(ISBN)).await.unwrap();
                    assert_eq!(anzahl(&seen), 10);
                }),
            )
            .await;
    }
}
