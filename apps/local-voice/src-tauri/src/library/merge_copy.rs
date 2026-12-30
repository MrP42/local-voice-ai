//! lva#1297: Nur das neue Buch wird veröffentlicht. Die Quellen werden ausschließlich gelesen.

use super::*;
use crate::buch_dateien::{self, verschieben_ohne_ersetzen};
use crate::commands::pages::{self, PageInfo, PagesIndex};
use crate::library_layout as layout;
use crate::managers::meetings::{job, store::MeetingStore};
use crate::managers::model::download::safe;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use ulid::Ulid;

const SOURCE: &str = "library_merge_source";
const CHANGED: &str = "library_merge_changed";
const BUSY: &str = "library_merge_busy";
const WRITE: &str = "library_merge_write";
const JOURNAL: &str = ".zusammenfuehrung.json";

#[derive(Serialize, Deserialize, specta::Type, Clone)]
pub struct MergeSource {
    pub id: String,
    pub folder: Option<String>,
}

#[derive(Serialize, Deserialize, specta::Type, Clone)]
pub struct MergeRequest {
    pub sources: Vec<MergeSource>,
    pub text_from: Option<String>,
    pub title: String,
}

#[derive(Serialize, specta::Type)]
pub struct MergePart {
    pub id: String,
    pub title: String,
    pub tracks: u32,
    pub bytes: u64,
}

#[derive(Serialize, specta::Type)]
pub struct MergeLeftOut {
    pub book: String,
    pub art: String,
    pub name: String,
}

#[derive(Serialize, specta::Type)]
pub struct MergePreview {
    pub order: Vec<MergePart>,
    pub text: Option<String>,
    pub left_out: Vec<MergeLeftOut>,
    pub token: String,
}

#[tauri::command]
#[specta::specta]
pub fn library_merge_preview(app: AppHandle, req: MergeRequest) -> Result<MergePreview, String> {
    let data = pages::data_root(&app).map_err(|_| SOURCE)?;
    let store = app
        .try_state::<std::sync::Arc<MeetingStore>>()
        .ok_or(SOURCE)?;
    locked(&req, || {
        let plan = plan(&data, &req, Some(store.inner().as_ref()))?;
        Ok(plan.preview)
    })
}

#[tauri::command]
#[specta::specta]
pub async fn library_merge_copy(
    app: AppHandle,
    req: MergeRequest,
    token: String,
) -> Result<LibraryBook, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let data = pages::data_root(&app).map_err(|_| SOURCE)?;
        let engine = app.state::<crate::sync::SyncEngine>();
        let store = app
            .try_state::<std::sync::Arc<MeetingStore>>()
            .ok_or(SOURCE)?;
        copy(
            &engine,
            &data,
            &req,
            &token,
            Some(store.inner().as_ref()),
            &Disk,
            SYNC_PAUSE,
        )
    })
    .await
    .map_err(|_| WRITE.to_string())?
}

fn locked<T>(req: &MergeRequest, run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let ids = req
        .sources
        .iter()
        .map(|s| checked_id(&s.id))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| SOURCE)?;
    let locks = book_locks(&ids);
    let _books: Vec<_> = locks
        .iter()
        .map(|l| l.lock().unwrap_or_else(|e| e.into_inner()))
        .collect();
    let _library = lock();
    let _pages = pages::lock();
    run()
}

fn copy(
    engine: &crate::sync::SyncEngine,
    data: &Path,
    req: &MergeRequest,
    token: &str,
    store: Option<&MeetingStore>,
    disk: &impl Io,
    wait: std::time::Duration,
) -> Result<LibraryBook, String> {
    // Die Sperre gehört dem blockierenden Auftrag, auch wenn der Aufrufer abbricht.
    let _sync = tauri::async_runtime::block_on(async {
        tokio::time::timeout(wait, engine.account_guard()).await
    })
    .map_err(|_| BUSY)?;
    locked(req, || {
        let plan = plan(data, req, store)?;
        if plan.preview.token != token {
            return Err(CHANGED.into());
        }
        let root = data.join(layout::BIBLIOTHEK);
        let id = format!("{}_{}", fresh_id(&root), Ulid::new());
        let page = plan.text.as_ref().map(|_| format!("page_{}", Ulid::new()));
        reserve(data, &plan.index, &id, page.as_deref())?;
        let stage = root.join(stage_name(&id));
        make_dir(disk, &stage)?;
        let result = publish(data, req, plan, store, disk, &stage, id, page);
        if result.is_err() {
            let _ = clean(data, &stage);
        }
        result
    })
}

fn directory(path: &Path) -> Result<(), String> {
    for parent in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        let meta = fs::symlink_metadata(parent).map_err(|_| SOURCE)?;
        if !meta.is_dir() || safe::is_link(&meta) {
            return Err(SOURCE.into());
        }
    }
    Ok(())
}

fn optional(path: &Path) -> Result<Option<Vec<u8>>, String> {
    if layout::frei(path).map_err(|_| SOURCE)? {
        return Ok(None);
    }
    let mut file = safe::open_read(path).map_err(|_| SOURCE)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|_| SOURCE)?;
    Ok(Some(bytes))
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

struct Index {
    raw: Option<Vec<u8>>,
    value: Value,
    pages: PagesIndex,
}

fn index(data: &Path) -> Result<Index, String> {
    let projects = data.join(layout::PROJEKTE);
    if !layout::frei(&projects).map_err(|_| WRITE)? {
        directory(&projects).map_err(|_| WRITE)?;
    }
    let raw = optional(&projects.join(layout::INDEX)).map_err(|_| WRITE)?;
    let (value, pages) = match &raw {
        Some(bytes) => (
            serde_json::from_slice::<Value>(bytes).map_err(|_| WRITE)?,
            serde_json::from_slice::<PagesIndex>(bytes).map_err(|_| WRITE)?,
        ),
        None => (json!({"pages": []}), PagesIndex::default()),
    };
    let mut seen = BTreeSet::new();
    for page in &pages.pages {
        if !pages::valid_id(&page.id)
            || !seen.insert(page.id.to_ascii_lowercase())
            || page
                .buch
                .as_deref()
                .is_some_and(|id| !layout::gueltiges_buch(id))
        {
            return Err(WRITE.into());
        }
    }
    Ok(Index { raw, value, pages })
}

struct Plan {
    preview: MergePreview,
    index: Index,
    tracks: Vec<(PathBuf, AudioTrack)>,
    text: Option<(TextVersion, Vec<u8>)>,
    sync: Vec<SyncPoint>,
}

fn omitted(out: &mut Vec<MergeLeftOut>, book: &str, art: &str, name: &str) {
    out.push(MergeLeftOut {
        book: book.into(),
        art: art.into(),
        name: name.into(),
    });
}

fn inventory(
    dir: &Path,
    book: &LibraryBook,
    progress: &BTreeMap<String, String>,
    out: &mut Vec<MergeLeftOut>,
) -> Result<(), String> {
    let id = &book.id;
    let primary = editions::primary_id(book);
    let mut keys = vec![id.as_str()];
    for edition in &book.editions {
        keys.push(&edition.audio_key);
        if let Some(text) = &edition.text {
            keys.push(&text.page_id);
        }
        if let Some(audio) = &edition.audio {
            check_jobs(audio, &audio.tracks)?;
            if let Some(page) = &audio.transcript_page_id {
                keys.push(page);
                if edition.text.as_ref().is_none_or(|t| t.page_id != *page) {
                    omitted(out, id, "document", page);
                }
            }
        }
        if Some(edition.id.as_str()) != primary {
            let name = if edition.title.is_empty() {
                &edition.id
            } else {
                &edition.title
            };
            omitted(out, id, "edition", name);
        }
    }
    if book.reading.is_some() || book.finished {
        omitted(out, id, "progress", &book.title);
    }
    for key in progress.keys() {
        let art = if key.starts_with("tts.bookmarks.") {
            "bookmark"
        } else if key.starts_with("progress.") || key.starts_with("tts.resume.") {
            "progress"
        } else {
            continue;
        };
        if key.split(['.', ':']).any(|s| keys.contains(&s))
            || keys
                .iter()
                .any(|k| k.starts_with("audio:") && key.ends_with(*k))
        {
            omitted(out, id, art, key);
        }
    }
    // Auch nicht eingetragene Dateien, etwa eine PDF neben der Aufnahme, anzeigen.
    let mut pending = vec![dir.to_path_buf()];
    let mut names = Vec::new();
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(&folder).map_err(|_| SOURCE)? {
            let path = entry.map_err(|_| SOURCE)?.path();
            let meta = fs::symlink_metadata(&path).map_err(|_| SOURCE)?;
            if safe::is_link(&meta) {
                return Err(SOURCE.into());
            }
            if meta.is_dir() {
                pending.push(path);
            } else if meta.is_file() {
                names.push(layout::relativ(dir, &path));
            } else {
                return Err(SOURCE.into());
            }
        }
    }
    names.sort();
    for name in names {
        let lower = name.to_lowercase();
        let art = if lower.ends_with(".pdf") {
            "pdf"
        } else if lower.starts_with("covers/")
            || matches!(lower.as_str(), "cover.jpg" | "cover.png" | "cover.webp")
        {
            "cover"
        } else if lower.starts_with("notizen/") {
            "note"
        } else if lower.starts_with("anhaenge/") {
            "attachment"
        } else if lower.starts_with("transkript/") {
            "document"
        } else {
            continue;
        };
        omitted(out, id, art, &name);
    }
    Ok(())
}

fn check_jobs(audio: &AudioVersion, tracks: &[AudioTrack]) -> Result<(), String> {
    if audio.transcript_job.is_some()
        || tracks
            .iter()
            .any(|t| t.transcript_job.is_some() || !t.transcript_jobs.is_empty())
    {
        return Err(SOURCE.into());
    }
    Ok(())
}

/// Pfad in Teilen, damit Schrägstriche, Großschreibung und der Vorsatz `\\?\`
/// keinen Unterschied machen. Nur Text: Fremde Aufträge können auf Netzpfade zeigen.
fn pfadteile(path: &Path) -> Vec<String> {
    use std::path::{Component, Prefix};
    path.components()
        .map(|part| match part {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(disk) | Prefix::VerbatimDisk(disk) => {
                    format!("{}:", char::from(disk).to_ascii_lowercase())
                }
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => format!(
                    "//{}/{}",
                    server.to_string_lossy().to_lowercase(),
                    share.to_string_lossy().to_lowercase()
                ),
                _ => prefix.as_os_str().to_string_lossy().to_lowercase(),
            },
            part => part.as_os_str().to_string_lossy().to_lowercase(),
        })
        .collect()
}

fn check_queue(
    store: &MeetingStore,
    tracks: &[(PathBuf, AudioTrack)],
    text_only_dir: Option<&Path>,
) -> Result<(), String> {
    // Ein Auftrag kann schon eingereiht sein, bevor die Oberfläche seine ID speichert.
    let mut ids = BTreeSet::new();
    for row in store.queue_rows().map_err(|_| SOURCE)? {
        if row.is_audiobook() {
            ids.insert(row.meeting_id);
        }
    }
    ids.extend(job::global().snapshots().into_iter().map(|j| j.meeting_id));
    if ids.is_empty() {
        return Ok(());
    }
    let buchordner = text_only_dir.map(pfadteile);
    let mut identities = Vec::new();
    for (source, _) in tracks {
        let file = safe::open_read(source).map_err(|_| SOURCE)?;
        identities.push(
            safe::file_info(&file)
                .map_err(|_| SOURCE)?
                .identity
                .ok_or(SOURCE)?,
        );
    }
    for id in ids {
        let Some(path) = store.queue_source(&id).map_err(|_| SOURCE)? else {
            continue;
        };
        let path = Path::new(&path);
        let teile = pfadteile(path);
        // Auch vor dem Eintrag im Buch kann ein Auftrag schon auf dessen Ordner zeigen.
        if buchordner
            .as_ref()
            .is_some_and(|dir| teile.starts_with(dir))
        {
            return Err(SOURCE.into());
        }
        if tracks.iter().any(|(source, _)| pfadteile(source) == teile) {
            return Err(SOURCE.into());
        }
        // Fremde Aufträge können auf beliebige Orte zeigen. Nur im eigenen
        // Audioordner nach einem zweiten Namen derselben Datei suchen.
        if tracks
            .iter()
            .any(|(source, _)| source.parent().map(pfadteile) == path.parent().map(pfadteile))
        {
            let file = safe::open_read(path).map_err(|_| SOURCE)?;
            let identity = safe::file_info(&file)
                .map_err(|_| SOURCE)?
                .identity
                .ok_or(SOURCE)?;
            if identities.contains(&identity) {
                return Err(SOURCE.into());
            }
        }
    }
    Ok(())
}

fn plan(data: &Path, req: &MergeRequest, store: Option<&MeetingStore>) -> Result<Plan, String> {
    if req.sources.len() < 2 || req.title.trim().is_empty() {
        return Err(SOURCE.into());
    }
    let root = data.join(layout::BIBLIOTHEK);
    directory(&root)?;
    layout::buch_ordner_bewegbar(data).map_err(|_| SOURCE)?;
    let index = index(data)?;
    let progress: BTreeMap<String, String> = optional(&progress_path(&root))?
        .map(|raw| serde_json::from_slice(&raw))
        .transpose()
        .map_err(|_| SOURCE)?
        .unwrap_or_default();
    let mut seen = BTreeSet::new();
    let mut tracks = Vec::new();
    let mut order = Vec::new();
    let mut left_out = Vec::new();
    let mut observed = vec![json!(req)];
    let mut texts = Vec::new();
    let mut text_only_dir = None;
    let map = layout::Fundortkarte::aufbauen(data);
    let mut offset = 0.0;
    for source in &req.sources {
        let dir = book_dir(&root, &source.id).map_err(|_| SOURCE)?;
        directory(&dir)?;
        let folder = layout::ordner_token(&dir).map_err(|_| SOURCE)?;
        if !seen.insert(folder.clone()) || source.folder.as_ref().is_some_and(|f| f != &folder) {
            return Err(SOURCE.into());
        }
        let raw = optional(&dir.join(layout::BUCH_JSON))?.ok_or(SOURCE)?;
        let mut book: LibraryBook = serde_json::from_slice(&raw).map_err(|_| SOURCE)?;
        if book.id != source.id {
            return Err(SOURCE.into());
        }
        validate_book(&book).map_err(|_| SOURCE)?;
        editions::normalize(&mut book);
        inventory(&dir, &book, &progress, &mut left_out)?;
        let pending = crate::sync::books::pending_audio_names(&dir).map_err(|_| SOURCE)?;
        observed.push(json!([folder, digest(&raw)]));
        let start = offset;
        if let Some(audio) = &book.audio {
            let parts = tracks_of(audio);
            let count = u32::try_from(parts.len()).map_err(|_| SOURCE)?;
            check_jobs(audio, &parts)?;
            if parts.is_empty() || parts[0].file != audio.file {
                return Err(SOURCE.into());
            }
            let mut bytes = 0u64;
            let mut duration = 0.0;
            directory(&dir.join("audio"))?;
            for mut track in parts {
                if pending
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&track.file))
                {
                    return Err(SOURCE.into());
                }
                let path = dir.join("audio").join(&track.file);
                if track.file.ends_with([' ', '.'])
                    || track.file.contains(['\0', '*', '?', '"', '<', '>', '|'])
                {
                    return Err(SOURCE.into());
                }
                let ext = audio_ext(&path).map_err(|_| SOURCE)?;
                let len = safe::plain_len(&path)
                    .map_err(|_| SOURCE)?
                    .filter(|n| *n > 0)
                    .ok_or(SOURCE)?;
                let stamp = layout::datei_abdruck(&path).map_err(|_| SOURCE)?;
                let modified = fs::symlink_metadata(&path)
                    .and_then(|m| m.modified())
                    .map_err(|_| SOURCE)?;
                observed.push(json!([
                    &track.file,
                    len,
                    format!("{stamp:?}"),
                    format!("{modified:?}")
                ]));
                bytes = bytes.checked_add(len).ok_or(SOURCE)?;
                duration += track.duration_ms.unwrap_or_default();
                if audio.tracks.is_empty() {
                    track.title = book.title.clone();
                }
                let number = u32::try_from(tracks.len() + 1).map_err(|_| SOURCE)?;
                track.file = part_name(number, &ext);
                tracks.push((path, track));
            }
            order.push(MergePart {
                id: book.id.clone(),
                title: book.title.clone(),
                tracks: count,
                bytes,
            });
            offset += duration
                .max(audio.duration_ms.unwrap_or_default())
                .max(audio.sync.last().map_or(0.0, |p| p.ms));
        } else if req.text_from.as_deref() == Some(book.id.as_str()) && book.text.is_some() {
            text_only_dir = Some(dir.clone());
        } else {
            return Err(SOURCE.into());
        }
        if let Some(text) = &book.text {
            let item = index
                .pages
                .pages
                .iter()
                .find(|p| p.id == text.page_id)
                .ok_or(SOURCE)?;
            let found = layout::aufloesen(data, &text.page_id, item.buch.as_deref(), &map)
                .map_err(|_| SOURCE)?;
            let layout::Aufloesung::Gefunden(page) = found else {
                return Err(SOURCE.into());
            };
            directory(&page)?;
            if item.buch.as_ref().is_some_and(|id| id != &book.id)
                || (page != dir.join(layout::FASSUNGEN).join(&text.page_id)
                    && page != data.join(layout::PROJEKTE).join(&text.page_id))
            {
                return Err(SOURCE.into());
            }
            let mut extras = Vec::new();
            for entry in fs::read_dir(&page).map_err(|_| SOURCE)? {
                let path = entry.map_err(|_| SOURCE)?.path();
                let meta = fs::symlink_metadata(&path).map_err(|_| SOURCE)?;
                if safe::is_link(&meta) {
                    return Err(SOURCE.into());
                }
                if meta.is_file() && !path.ends_with("state.json") {
                    extras.push(layout::relativ(&page, &path));
                }
            }
            extras.sort();
            for name in extras {
                let art = if name.to_lowercase().ends_with(".pdf") {
                    "pdf"
                } else {
                    "attachment"
                };
                omitted(&mut left_out, &book.id, art, &name);
            }
            let selected = match &req.text_from {
                Some(from) => from == &text.page_id || from == &book.id,
                None => text.origin == "transcript",
            };
            if selected {
                texts.push((
                    text.clone(),
                    book.audio.as_ref().map(|audio| audio.sync.clone()),
                    start,
                    book.title.clone(),
                    page,
                ));
            } else {
                omitted(
                    &mut left_out,
                    &book.id,
                    "document",
                    text.source_name.as_deref().unwrap_or(&text.page_id),
                );
            }
        }
    }
    if order.len() < 2 || (req.text_from.is_some() && texts.len() != 1) {
        return Err(SOURCE.into());
    }
    if let Some(store) = store {
        check_queue(store, &tracks, text_only_dir.as_deref())?;
    }
    let text_id = texts.first().map(|t| t.0.page_id.clone());
    let mut sync = Vec::new();
    let text = if texts.is_empty() {
        None
    } else {
        let mut version = texts[0].0.clone();
        let mut joined = String::new();
        let mut seen = BTreeSet::new();
        for (text, points, offset, title, dir) in texts {
            if !seen.insert(text.page_id.clone()) {
                return Err(SOURCE.into());
            }
            let raw = optional(&dir.join("state.json"))?.ok_or(SOURCE)?;
            observed.push(json!([
                &text.page_id,
                layout::ordner_token(&dir).map_err(|_| SOURCE)?,
                digest(&raw)
            ]));
            let state: Value = serde_json::from_slice(&raw).map_err(|_| SOURCE)?;
            let body = state["text"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or(SOURCE)?;
            if let Some(points) = points.filter(|_| text.origin == "transcript") {
                if !joined.is_empty() {
                    joined.push_str("\n\n");
                }
                joined.push_str(&format!("## {title}\n\n"));
                let base = u32::try_from(joined.encode_utf16().count()).map_err(|_| SOURCE)?;
                let length = u32::try_from(body.encode_utf16().count()).map_err(|_| SOURCE)?;
                for point in points {
                    if point.chars > length || point.ms < 0.0 {
                        return Err(SOURCE.into());
                    }
                    sync.push(SyncPoint {
                        chars: base.checked_add(point.chars).ok_or(SOURCE)?,
                        ms: offset + point.ms,
                    });
                }
                version.source_name = None;
            }
            joined.push_str(body);
        }
        let state = json!({"text": joined, "tab": "original", "summary": "", "sourceUrl": ""});
        Some((version, serde_json::to_vec(&state).map_err(|_| WRITE)?))
    };
    observed.push(json!(left_out));
    let token = crate::sync::collect::hash(&Value::Array(observed));
    Ok(Plan {
        preview: MergePreview {
            order,
            text: text_id,
            left_out,
            token,
        },
        index,
        tracks,
        text,
        sync,
    })
}

// Für die Gegenproben liegen die Eingriffe an den wirklichen E/A-Grenzen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Directory,
    Created,
    Write,
    Flush,
    Compare,
    Verified,
    Recorded,
    Rename,
    Index,
    Indexed,
    Published,
}

trait Io {
    fn step(&self, _step: Step, _path: &Path) -> io::Result<()> {
        Ok(())
    }

    fn create(&self, path: &Path) -> io::Result<File> {
        let file = OpenOptions::new().write(true).create_new(true).open(path)?;
        self.step(Step::Created, path)?;
        Ok(file)
    }

    fn flush(&self, file: &mut File, path: &Path) -> io::Result<()> {
        self.step(Step::Flush, path)?;
        file.flush()?;
        file.sync_all()
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step(Step::Rename, to)?;
        verschieben_ohne_ersetzen(from, to)
    }
}

struct Disk;
impl Io for Disk {}

fn compare(mut a: impl Read, mut b: impl Read) -> io::Result<String> {
    let mut left = vec![0; 128 * 1024];
    let mut right = vec![0; left.len()];
    let mut hash = Sha256::new();
    loop {
        let count = a.read(&mut left)?;
        if count == 0 {
            if b.read(&mut right[..1])? != 0 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            return Ok(format!("{:x}", hash.finalize()));
        }
        b.read_exact(&mut right[..count])?;
        if left[..count] != right[..count] {
            return Err(io::ErrorKind::InvalidData.into());
        }
        hash.update(&left[..count]);
    }
}

fn write_checked(disk: &impl Io, path: &Path, mut source: impl Read + Seek) -> io::Result<String> {
    let mut out = disk.create(path)?;
    let info = safe::file_info(&out)?;
    if info.identity.is_none() || info.links != 1 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    disk.step(Step::Write, path)?;
    io::copy(&mut source, &mut out)?;
    disk.flush(&mut out, path)?;
    drop(out);
    disk.step(Step::Compare, path)?;
    source.rewind()?;
    let input = safe::open_read(path)?;
    if safe::file_info(&input)? != info {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let hash = compare(source, input)?;
    disk.step(Step::Verified, path)?;
    Ok(hash)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    id: String,
    folder: String,
    page: Option<String>,
    index: Option<String>,
    files: Vec<Record>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    name: String,
    hash: String,
    identity: String,
}

fn identity(file: &File) -> io::Result<String> {
    let info = safe::file_info(file)?;
    let id = info
        .identity
        .filter(|_| info.links == 1)
        .ok_or(io::ErrorKind::InvalidData)?;
    Ok(format!("{:016x}-{:032x}", id.volume, id.id))
}

struct Journal {
    path: PathBuf,
    file: File,
    count: usize,
}

impl Journal {
    fn start(disk: &impl Io, stage: &Path, proof: &Proof) -> io::Result<Self> {
        let path = stage.join(JOURNAL);
        let mut file = disk.create(&path)?;
        disk.step(Step::Write, &path)?;
        serde_json::to_writer(&mut file, proof)?;
        disk.flush(&mut file, &path)?;
        disk.step(Step::Recorded, &path)?;
        Ok(Self {
            path,
            file,
            count: 0,
        })
    }

    // Das eigene Handle bleibt bis zum Abschluss offen. Ein abgerissener Eintrag
    // macht das Protokoll unlesbar und verhindert jede automatische Bereinigung.
    fn record(
        &mut self,
        disk: &impl Io,
        path: &Path,
        name: String,
        hash: String,
    ) -> io::Result<()> {
        let entry = Record {
            name,
            hash,
            identity: identity(&safe::open_read(path)?)?,
        };
        disk.step(Step::Write, &self.path)?;
        self.file.seek(SeekFrom::End(-2))?;
        if self.count > 0 {
            self.file.write_all(b",")?;
        }
        serde_json::to_writer(&mut self.file, &entry)?;
        self.file.write_all(b"]}")?;
        disk.flush(&mut self.file, &self.path)?;
        self.count += 1;
        disk.step(Step::Recorded, path)
    }
}

fn stage_name(id: &str) -> String {
    format!(".merge-{}", id.trim_start_matches("book_"))
}

fn merge_id(id: &str) -> bool {
    layout::gueltiges_buch(id)
        && id
            .strip_prefix("book_")
            .and_then(|s| s.split_once('_'))
            .is_some_and(|(stamp, nonce)| {
                stamp.parse::<u64>().is_ok() && nonce.parse::<Ulid>().is_ok()
            })
}

fn make_dir(disk: &impl Io, path: &Path) -> Result<(), String> {
    fs::create_dir(path).map_err(|_| WRITE)?;
    disk.step(Step::Directory, path)
        .map_err(|_| WRITE.to_string())
}

fn reserve(data: &Path, index: &Index, id: &str, page: Option<&str>) -> Result<(), String> {
    let root = data.join(layout::BIBLIOTHEK);
    let trash = root.join(TRASH);
    if !layout::frei(&trash).map_err(|_| WRITE)? {
        directory(&trash).map_err(|_| WRITE)?;
    }
    if !layout::frei(&root.join(id)).map_err(|_| WRITE)?
        || !layout::frei(&trash.join(id)).map_err(|_| WRITE)?
        || layout::loeschung_offen(&trash.join(id)).map_err(|_| WRITE)?
        || index
            .pages
            .pages
            .iter()
            .any(|p| p.buch.as_deref() == Some(id))
    {
        return Err(WRITE.into());
    }
    let Some(page) = page else { return Ok(()) };
    if index
        .pages
        .pages
        .iter()
        .any(|p| p.id.eq_ignore_ascii_case(page))
        || !layout::frei(&data.join(layout::PROJEKTE).join(page)).map_err(|_| WRITE)?
        || !layout::Fundortkarte::aufbauen(data).orte(page).is_empty()
    {
        return Err(WRITE.into());
    }
    if !layout::frei(&trash).map_err(|_| WRITE)? {
        for entry in fs::read_dir(&trash).map_err(|_| WRITE)? {
            let path = entry.map_err(|_| WRITE)?.path();
            if !path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(layout::gueltiges_buch)
            {
                continue;
            }
            directory(&path).map_err(|_| WRITE)?;
            let editions = path.join(layout::FASSUNGEN);
            if !layout::frei(&editions).map_err(|_| WRITE)? {
                directory(&editions).map_err(|_| WRITE)?;
                if !layout::frei(&editions.join(page)).map_err(|_| WRITE)? {
                    return Err(WRITE.into());
                }
            }
        }
    }
    Ok(())
}

fn install_index(
    disk: &impl Io,
    data: &Path,
    id: &str,
    before: &Option<Vec<u8>>,
    bytes: &[u8],
) -> Result<(), String> {
    let projects = data.join(layout::PROJEKTE);
    if layout::frei(&projects).map_err(|_| WRITE)? {
        make_dir(disk, &projects)?;
    }
    directory(&projects).map_err(|_| WRITE)?;
    let target = projects.join(layout::INDEX);
    let tmp = projects.join(format!(".merge-{id}.tmp"));
    write_checked(disk, &tmp, io::Cursor::new(bytes)).map_err(|_| WRITE)?;
    disk.step(Step::Index, &target).map_err(|_| WRITE)?;
    if &optional(&target).map_err(|_| WRITE)? != before {
        return Err(WRITE.into());
    }
    if before.is_some() {
        fs::rename(&tmp, &target).map_err(|_| WRITE)?;
    } else {
        disk.rename(&tmp, &target).map_err(|_| WRITE)?;
    }
    disk.step(Step::Indexed, &target).map_err(|_| WRITE)?;
    layout::ordner_sync(&projects).map_err(|_| WRITE)?;
    Ok(())
}

fn publish(
    data: &Path,
    req: &MergeRequest,
    mut plan: Plan,
    store: Option<&MeetingStore>,
    disk: &impl Io,
    stage: &Path,
    id: String,
    page: Option<String>,
) -> Result<LibraryBook, String> {
    let root = data.join(layout::BIBLIOTHEK);
    let target = root.join(&id);
    let mut book = LibraryBook {
        id: id.clone(),
        title: req.title.trim().into(),
        added_ms: now_ms(),
        cover_source: generated(),
        ..Default::default()
    };
    let mut next_index = None;
    if let (Some(page), Some((version, _))) = (&page, &mut plan.text) {
        version.page_id = page.clone();
        let info = PageInfo {
            id: page.clone(),
            title: book.title.clone(),
            buch: Some(id.clone()),
            ..Default::default()
        };
        // Unbekannte Felder der vorhandenen Seiten bleiben erhalten.
        plan.index.value["pages"]
            .as_array_mut()
            .ok_or(WRITE)?
            .push(serde_json::to_value(info).map_err(|_| WRITE)?);
        next_index = Some(serde_json::to_vec_pretty(&plan.index.value).map_err(|_| WRITE)?);
    }
    let proof = Proof {
        id: id.clone(),
        folder: layout::ordner_token(stage).map_err(|_| WRITE)?,
        page: page.clone(),
        index: next_index.as_deref().map(digest),
        files: Vec::new(),
    };
    let mut log = Journal::start(disk, stage, &proof).map_err(|_| WRITE)?;
    let audio_dir = stage.join("audio");
    make_dir(disk, &audio_dir)?;
    let mut tracks = Vec::new();
    for (source, track) in plan.tracks {
        let path = audio_dir.join(&track.file);
        let input = safe::open_read(&source).map_err(|_| SOURCE)?;
        let hash = write_checked(disk, &path, input).map_err(|_| WRITE)?;
        log.record(disk, &path, format!("audio/{}", track.file), hash)
            .map_err(|_| WRITE)?;
        tracks.push(track);
    }
    layout::ordner_sync(&audio_dir).map_err(|_| WRITE)?;
    let mut audio = with_tracks(None, tracks, false);
    audio.sync = plan.sync;
    if let Some((version, bytes)) = plan.text {
        let dir = stage.join(layout::FASSUNGEN);
        make_dir(disk, &dir)?;
        let page_dir = dir.join(&version.page_id);
        make_dir(disk, &page_dir)?;
        let path = page_dir.join("state.json");
        let hash = write_checked(disk, &path, io::Cursor::new(bytes)).map_err(|_| WRITE)?;
        log.record(
            disk,
            &path,
            format!("fassungen/{}/state.json", version.page_id),
            hash,
        )
        .map_err(|_| WRITE)?;
        layout::ordner_sync(&page_dir).map_err(|_| WRITE)?;
        layout::ordner_sync(&dir).map_err(|_| WRITE)?;
        if version.origin == "transcript" {
            audio.transcript_page_id = Some(version.page_id.clone());
        }
        book.text = Some(version);
    }
    book.audio = Some(audio);
    let edition = format!("ed_{}_{}", layout::jetzt_ms(), Ulid::new());
    book.editions.push(Edition {
        id: edition.clone(),
        audio_key: editions::new_audio_key(&id, &edition),
        origin: "merge".into(),
        title: book.title.clone(),
        added_ms: book.added_ms,
        updated: book.added_ms,
        audio: book.audio.clone(),
        text: book.text.clone(),
        ..Default::default()
    });
    book.primary = Some(Stamp {
        edition,
        updated: book.added_ms,
        device: String::new(),
    });
    editions::normalize(&mut book);
    validate_book(&book).map_err(|_| WRITE)?;
    let raw = serde_json::to_vec_pretty(&book).map_err(|_| WRITE)?;
    let tmp = stage.join("buch.json.tmp");
    let hash = write_checked(disk, &tmp, io::Cursor::new(raw)).map_err(|_| WRITE)?;
    let metadata = stage.join(layout::BUCH_JSON);
    disk.rename(&tmp, &metadata).map_err(|_| WRITE)?;
    log.record(disk, &metadata, layout::BUCH_JSON.into(), hash)
        .map_err(|_| WRITE)?;
    drop(log);
    layout::ordner_sync(stage).map_err(|_| WRITE)?;
    layout::ordner_sync(&root).map_err(|_| WRITE)?;
    // Auch Änderungen während des Kopierens und erst dann eingereihte Aufträge erkennen.
    let latest = self::plan(data, req, store)?;
    if latest.preview.token != plan.preview.token {
        return Err(CHANGED.into());
    }
    reserve(data, &latest.index, &id, page.as_deref())?;
    if let Some(bytes) = next_index {
        install_index(disk, data, &id, &plan.index.raw, &bytes)?;
    }
    disk.rename(stage, &target).map_err(|_| WRITE)?;
    // Ab hier ist das Buch veröffentlicht. Kein Rücklauf und kein Fehlercode mehr.
    let _ = disk.step(Step::Published, &target);
    karte_neu(&root);
    Ok(read_book(&target).unwrap_or(book))
}

// Ein vor dem Ordnerwechsel installierter Indexeintrag darf weder als Seite
// erscheinen noch zu einem Upload führen. Der Ordnerwechsel gibt ihn frei.
pub(crate) fn hide_pending(data: &Path, index: &mut PagesIndex) {
    let root = data.join(layout::BIBLIOTHEK);
    index.pages.retain(|p| {
        let Some(id) = p.buch.as_deref().filter(|id| merge_id(id)) else {
            return true;
        };
        layout::frei(&root.join(stage_name(id))).unwrap_or(false)
    });
}

/// Nur beim Start unter Bibliotheks- und Seitensperre. Unvollständige Protokolle,
/// fremde Dateien und nicht eindeutig zuordenbare Indexstände bleiben liegen.
pub(crate) fn recover(data: &Path) {
    let root = data.join(layout::BIBLIOTHEK);
    if directory(&root).is_err() {
        return;
    }
    let Ok(entries) = fs::read_dir(&root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .is_some_and(|s| s.starts_with(".merge-"))
            && clean(data, &entry.path()).is_err()
        {
            log::warn!("Unfertige Zusammenführung bleibt zur Prüfung erhalten");
        }
    }
}

fn clean(data: &Path, stage: &Path) -> Result<(), String> {
    directory(stage)?;
    let root = data.join(layout::BIBLIOTHEK);
    let journal = stage.join(JOURNAL);
    let mut log = safe::open_read(&journal).map_err(|_| WRITE)?;
    identity(&log).map_err(|_| WRITE)?;
    let mut raw = Vec::new();
    log.read_to_end(&mut raw).map_err(|_| WRITE)?;
    let proof: Proof = serde_json::from_slice(&raw).map_err(|_| WRITE)?;
    if !merge_id(&proof.id)
        || stage != root.join(stage_name(&proof.id))
        || layout::ordner_token(stage)? != proof.folder
        || !layout::frei(&root.join(&proof.id))?
        || !layout::frei(&root.join(TRASH).join(&proof.id))?
        || proof.page.is_some() != proof.index.is_some()
        || proof.page.as_deref().is_some_and(|p| !pages::valid_id(p))
    {
        return Err(WRITE.into());
    }
    let mut files = BTreeSet::new();
    let mut dirs = BTreeSet::new();
    let state = proof
        .page
        .as_ref()
        .map(|p| format!("fassungen/{p}/state.json"));
    for record in &proof.files {
        let audio = record.name.strip_prefix("audio/").is_some_and(|name| {
            plain_name(name)
                && import_part_number(name).is_some()
                && audio_ext(Path::new(name)).is_ok()
        });
        if !audio && record.name != layout::BUCH_JSON && Some(&record.name) != state.as_ref() {
            return Err(WRITE.into());
        }
        let path = layout::absolut(stage, &record.name);
        let parent = path.parent().ok_or(WRITE)?;
        directory(parent)?;
        let file = safe::open_read(&path).map_err(|_| WRITE)?;
        if !files.insert(path.clone())
            || identity(&file).map_err(|_| WRITE)? != record.identity
            || buch_dateien::sha256_datei(&path)? != record.hash
        {
            return Err(WRITE.into());
        }
        if parent != stage {
            dirs.insert(parent.to_path_buf());
            if let Some(outer) = parent.parent().filter(|p| *p != stage) {
                dirs.insert(outer.to_path_buf());
            }
        }
    }
    // Erst den ganzen Baum prüfen. Selbst ein unerwarteter leerer Ordner stoppt den Lauf.
    for dir in std::iter::once(stage).chain(dirs.iter().map(PathBuf::as_path)) {
        for entry in fs::read_dir(dir).map_err(|_| WRITE)? {
            let path = entry.map_err(|_| WRITE)?.path();
            if path != journal && !dirs.contains(&path) && !files.contains(&path) {
                return Err(WRITE.into());
            }
        }
    }
    if let Some(page) = &proof.page {
        let mut current = index(data)?;
        if current
            .pages
            .pages
            .iter()
            .any(|p| p.id == *page || p.buch.as_ref() == Some(&proof.id))
        {
            // Nur den eigenen letzten Eintrag eines bytegenau belegten Index zurücknehmen.
            let bytes = current.raw.as_deref().ok_or(WRITE)?;
            if proof.index.as_deref() != Some(digest(bytes).as_str())
                || !current
                    .pages
                    .pages
                    .last()
                    .is_some_and(|p| p.id == *page && p.buch.as_ref() == Some(&proof.id))
            {
                return Err(WRITE.into());
            }
            current.value["pages"].as_array_mut().ok_or(WRITE)?.pop();
            let previous = serde_json::to_vec_pretty(&current.value).map_err(|_| WRITE)?;
            install_index(&Disk, data, &proof.id, &current.raw, &previous)?;
        }
    }
    for path in files {
        let file = safe::open_read(&path).map_err(|_| WRITE)?;
        let name = layout::relativ(stage, &path);
        let record = proof.files.iter().find(|r| r.name == name).ok_or(WRITE)?;
        if identity(&file).map_err(|_| WRITE)? != record.identity {
            return Err(WRITE.into());
        }
        #[cfg(windows)]
        safe::remove_handle(&file).map_err(|_| WRITE)?;
        #[cfg(not(windows))]
        {
            drop(file);
            fs::remove_file(path).map_err(|_| WRITE)?;
        }
    }
    for dir in dirs.into_iter().rev() {
        fs::remove_dir(dir).map_err(|_| WRITE)?;
    }
    #[cfg(windows)]
    safe::remove_handle(&log).map_err(|_| WRITE)?;
    drop(log);
    #[cfg(not(windows))]
    fs::remove_file(journal).map_err(|_| WRITE)?;
    fs::remove_dir(stage).map_err(|_| WRITE.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::{mpsc, Arc};
    use std::time::Duration;
    use tempfile::TempDir;

    fn fixture() -> (TempDir, MergeRequest) {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let root = data.join("library");
        let mut sources = Vec::new();
        for n in 1..=2 {
            let id = format!("book_{n}");
            let dir = root.join(&id);
            fs::create_dir_all(dir.join("audio")).unwrap();
            fs::write(dir.join("audio/hoerbuch.mp3"), format!("Teil {n}")).unwrap();
            let book = LibraryBook {
                id: id.clone(),
                title: format!("Titel {n}"),
                cover_source: generated(),
                audio: Some(AudioVersion {
                    file: "hoerbuch.mp3".into(),
                    duration_ms: Some(1000.0),
                    sync: vec![SyncPoint { chars: 0, ms: 10.0 }],
                    ..Default::default()
                }),
                text: Some(TextVersion {
                    page_id: format!("page_{n}"),
                    origin: "transcript".into(),
                    source_name: None,
                }),
                ..Default::default()
            };
            // Altbestand ohne Fassungen und ohne Liste der Teile.
            fs::write(dir.join("buch.json"), serde_json::to_vec(&book).unwrap()).unwrap();
            let page = data.join("projects").join(format!("page_{n}"));
            fs::create_dir_all(&page).unwrap();
            fs::write(
                page.join("state.json"),
                json!({"text": format!("Text {n}")}).to_string(),
            )
            .unwrap();
            sources.push(MergeSource { id, folder: None });
        }
        fs::write(
            data.join("projects/index.json"),
            json!({
                "pages": [{"id":"page_1","title":"A","extra":42},{"id":"page_2","title":"B"}]
            })
            .to_string(),
        )
        .unwrap();
        (
            temp,
            MergeRequest {
                sources,
                title: "Gesamt".into(),
                text_from: None,
            },
        )
    }

    fn preview(data: &Path, req: &MergeRequest) -> MergePreview {
        locked(req, || plan(data, req, None).map(|p| p.preview)).unwrap()
    }

    fn run(data: &Path, req: &MergeRequest, disk: &impl Io) -> Result<LibraryBook, String> {
        let token = preview(data, req).token;
        copy(
            &crate::sync::SyncEngine::default(),
            data,
            req,
            &token,
            None,
            disk,
            SYNC_PAUSE,
        )
    }

    fn change(data: &Path, id: &str, edit: impl FnOnce(&mut LibraryBook)) {
        let dir = data.join("library").join(id);
        let mut book = read_book(&dir).unwrap();
        edit(&mut book);
        write_book(&dir, &book).unwrap();
    }

    #[test]
    fn abnahme_2_vollstaendige_vorschau() {
        let (temp, mut req) = fixture();
        let data = temp.path();
        let dir = data.join("library/book_1");
        for name in [
            "audio/Beilage.pdf",
            "cover.png",
            "notizen/a.md",
            "anhaenge/b.png",
        ] {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"x").unwrap();
        }
        change(data, "book_1", |book| {
            book.text.as_mut().unwrap().origin = "document".into();
            book.editions.push(Edition {
                id: "ed_en".into(),
                title: "Englisch".into(),
                ..Default::default()
            });
        });
        fs::write(
            data.join("library/fortschritt.json"),
            json!({
                "progress.audio:book_1": "{}", "tts.bookmarks.page_1:original": "[]"
            })
            .to_string(),
        )
        .unwrap();
        req.sources.reverse();
        req.text_from = Some("page_1".into());
        let p = preview(data, &req);
        assert_eq!(
            p.order.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
            ["book_2", "book_1"]
        );
        assert_eq!((p.order[0].tracks, p.order[0].bytes), (1, 6));
        assert_eq!(p.text.as_deref(), Some("page_1"));
        for art in [
            "pdf",
            "cover",
            "edition",
            "note",
            "attachment",
            "progress",
            "bookmark",
            "document",
        ] {
            assert!(
                p.left_out
                    .iter()
                    .any(|e| e.art == art && !e.name.is_empty()),
                "{art}"
            );
        }
        req.text_from = None;
        assert_eq!(preview(data, &req).text.as_deref(), Some("page_2"));
    }

    fn mit_textbuch() -> (TempDir, MergeRequest) {
        let (temp, mut req) = fixture();
        let data = temp.path();
        let dir = data.join("library/book_3");
        let book = LibraryBook {
            id: "book_3".into(),
            title: "Buchtext".into(),
            text: Some(TextVersion {
                page_id: "page_3".into(),
                origin: "document".into(),
                source_name: Some("Buch.pdf".into()),
            }),
            ..Default::default()
        };
        write_book(&dir, &book).unwrap();
        change(data, "book_3", |book| {
            book.editions.push(Edition {
                id: "ed_en".into(),
                title: "Englisch".into(),
                ..Default::default()
            });
        });
        let page = dir.join("fassungen/page_3");
        fs::create_dir_all(&page).unwrap();
        fs::write(
            page.join("state.json"),
            json!({"text":"Kapitel 1\nKapitel 2"}).to_string(),
        )
        .unwrap();
        let mut pages = index(data).unwrap().value;
        pages["pages"].as_array_mut().unwrap().push(json!({
            "id": "page_3", "title": "Buchtext", "buch": "book_3"
        }));
        fs::write(data.join("projects/index.json"), pages.to_string()).unwrap();
        for name in [
            "fassungen/page_3/Buch.pdf",
            "cover.png",
            "notizen/a.md",
            "anhaenge/b.png",
        ] {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
        }
        fs::write(
            data.join("library/fortschritt.json"),
            json!({
                "progress.text:page_3:original": "{}", "tts.bookmarks.page_3:original": "[]"
            })
            .to_string(),
        )
        .unwrap();
        req.sources.push(MergeSource {
            id: book.id.clone(),
            folder: Some(layout::ordner_token(&dir).unwrap()),
        });
        req.text_from = Some(book.id);
        (temp, req)
    }

    fn quellbytes(data: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut paths = vec![
            data.join("library/book_1"),
            data.join("library/book_2"),
            data.join("library/book_3"),
            data.join("library/fortschritt.json"),
            data.join("projects/page_1"),
            data.join("projects/page_2"),
        ];
        while let Some(path) = paths.pop() {
            if path.is_dir() {
                paths.extend(
                    fs::read_dir(path)
                        .unwrap()
                        .map(|entry| entry.unwrap().path()),
                );
            } else {
                files.insert(path.clone(), fs::read(path).unwrap());
            }
        }
        files
    }

    #[test]
    fn textbuch_ohne_hoerbuch_plus_zwei_teile() {
        for position in [0, 2] {
            let (temp, mut req) = mit_textbuch();
            let data = temp.path();
            req.sources.swap(0, 1);
            let text = req.sources.pop().unwrap();
            req.sources.insert(position, text);
            let before = quellbytes(data);
            let p = preview(data, &req);
            assert_eq!(p.text.as_deref(), Some("page_3"));
            assert_eq!(
                p.order
                    .iter()
                    .map(|part| part.id.as_str())
                    .collect::<Vec<_>>(),
                ["book_2", "book_1"]
            );
            for (book, art, name) in [
                ("book_3", "pdf", "Buch.pdf"),
                ("book_3", "cover", "cover.png"),
                ("book_3", "edition", "Englisch"),
                ("book_3", "note", "notizen/a.md"),
                ("book_3", "attachment", "anhaenge/b.png"),
                ("book_3", "progress", "progress.text:page_3:original"),
                ("book_3", "bookmark", "tts.bookmarks.page_3:original"),
                ("book_1", "document", "page_1"),
                ("book_2", "document", "page_2"),
            ] {
                assert!(
                    p.left_out
                        .iter()
                        .any(|e| e.book == book && e.art == art && e.name == name),
                    "{book} {art} {name}"
                );
            }
            let book = copy(
                &crate::sync::SyncEngine::default(),
                data,
                &req,
                &p.token,
                None,
                &Disk,
                SYNC_PAUSE,
            )
            .unwrap();
            let dir = data.join("library").join(&book.id);
            let audio = book.audio.unwrap();
            assert_eq!(audio.tracks.len(), 2);
            assert!(audio.sync.is_empty() && audio.transcript_page_id.is_none());
            for (track, expected) in audio.tracks.iter().zip(["Teil 2", "Teil 1"]) {
                assert_eq!(
                    fs::read(dir.join("audio").join(&track.file)).unwrap(),
                    expected.as_bytes()
                );
            }
            let page = book.text.unwrap().page_id;
            assert_ne!(page, "page_3");
            let state = dir.join("fassungen").join(page).join("state.json");
            let state: Value = serde_json::from_slice(&fs::read(state).unwrap()).unwrap();
            assert_eq!(state["text"], "Kapitel 1\nKapitel 2");
            assert_eq!(quellbytes(data), before);
        }
    }

    #[test]
    fn textbuch_nur_mit_buchkennung_und_zwei_hoerbuechern() {
        let (temp, mut req) = mit_textbuch();
        let data = temp.path();
        for from in [None, Some("page_3"), Some("book_1")] {
            req.text_from = from.map(String::from);
            assert_eq!(plan(data, &req, None).err().unwrap(), SOURCE);
        }
        req.text_from = Some("book_3".into());
        let mut short = req.clone();
        short.sources.remove(0);
        assert_eq!(plan(data, &short, None).err().unwrap(), SOURCE);
        let mut wrong = req.clone();
        wrong.sources[2].folder = Some("fremd".into());
        assert_eq!(plan(data, &wrong, None).err().unwrap(), SOURCE);
        change(data, "book_1", |book| book.audio = None);
        assert_eq!(plan(data, &req, None).err().unwrap(), SOURCE);
    }

    #[test]
    fn textwahl_per_seitenkennung_muss_eindeutig_sein() {
        let (temp, mut req) = fixture();
        let data = temp.path();
        req.text_from = Some("page_1".into());
        assert_eq!(preview(data, &req).text.as_deref(), Some("page_1"));
        change(data, "book_2", |book| {
            book.text.as_mut().unwrap().page_id = "page_1".into();
        });
        assert_eq!(plan(data, &req, None).err().unwrap(), SOURCE);
    }

    #[test]
    fn textbuch_geaendert_nach_vorschau() {
        let (temp, req) = mit_textbuch();
        let data = temp.path();
        let token = preview(data, &req).token;
        fs::write(
            data.join("library/book_3/fassungen/page_3/state.json"),
            json!({"text":"Kapitel 1\nKapitel 3"}).to_string(),
        )
        .unwrap();
        let before = quellbytes(data);
        assert_eq!(
            copy(
                &crate::sync::SyncEngine::default(),
                data,
                &req,
                &token,
                None,
                &Disk,
                SYNC_PAUSE
            )
            .unwrap_err(),
            CHANGED
        );
        assert_eq!(quellbytes(data), before);
        assert_eq!(
            crate::sync::books::book_dirs(&data.join("library"))
                .unwrap()
                .len(),
            3
        );
    }

    #[cfg(windows)]
    #[test]
    fn pfade_mit_anderer_schreibweise_sind_gleich() {
        let soll = pfadteile(Path::new(r"C:\Daten\library\book_3"));
        for gleich in [
            "C:/Daten/library/book_3",
            r"c:\daten\Library/BOOK_3\",
            r"\\?\C:\Daten\library\book_3",
        ] {
            assert_eq!(pfadteile(Path::new(gleich)), soll, "{gleich}");
        }
        for fremd in [r"D:\Daten\library\book_3", r"C:\Daten\library\book_33"] {
            assert_ne!(pfadteile(Path::new(fremd)), soll, "{fremd}");
        }
    }

    #[test]
    fn textbuch_offener_auftrag_oder_fehlender_text() {
        let (temp, req) = mit_textbuch();
        let data = temp.path();
        let dir = data.join("library/book_3");
        let store = MeetingStore::open_at(&data.join("test.sqlite")).unwrap();
        let audio = dir.join("audio/neu.mp3");
        fs::create_dir_all(audio.parent().unwrap()).unwrap();
        fs::write(&audio, b"neu").unwrap();
        store
            .queue_enqueue_part("Teil", audio.to_str().unwrap(), None, Some((0, Some(10))))
            .unwrap();
        assert_eq!(plan(data, &req, Some(&store)).err().unwrap(), SOURCE);
        fs::write(dir.join("fassungen/page_3/state.json"), b"{}").unwrap();
        assert_eq!(plan(data, &req, None).err().unwrap(), SOURCE);
    }

    #[test]
    fn abnahme_3_langer_lauf_abbruch_und_import() {
        struct Wait(mpsc::Sender<()>, mpsc::Receiver<()>);
        impl Io for Wait {
            fn step(&self, step: Step, path: &Path) -> io::Result<()> {
                if step == Step::Write && path.extension().is_some_and(|s| s == "mp3") {
                    self.0.send(()).unwrap();
                    self.1.recv().unwrap();
                    return Err(io::ErrorKind::Interrupted.into());
                }
                Ok(())
            }
        }
        let (temp, req) = fixture();
        let data = temp.path();
        let engine = Arc::new(crate::sync::SyncEngine::default());
        let token = preview(data, &req).token;
        let (entered, wait) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        let source = data.join("import.mp3");
        fs::write(&source, b"Import").unwrap();
        let limit = Duration::from_millis(40);
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                copy(
                    &engine,
                    data,
                    &req,
                    &token,
                    None,
                    &Wait(entered, resume),
                    limit,
                )
            });
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            let importer = scope.spawn(|| {
                let result = import_tracks_core(&data.join("library"), "book_1", &[source], true);
                done.send(()).unwrap();
                result
            });
            let busy = copy(&engine, data, &req, &token, None, &Disk, limit);
            let blocked = finished.recv_timeout(Duration::from_millis(80)).is_err();
            release.send(()).unwrap();
            assert_eq!(busy.unwrap_err(), BUSY);
            assert!(blocked);
            assert_eq!(worker.join().unwrap().unwrap_err(), WRITE);
            assert!(importer.join().unwrap().is_ok());
        });
        assert_eq!(list_books(&data.join("library")).len(), 2);
    }

    #[test]
    fn abnahme_4_altformat_token_und_auftraege() {
        let (temp, mut req) = fixture();
        let data = temp.path();
        let engine = crate::sync::SyncEngine::default();
        let token = preview(data, &req).token;
        req.sources.reverse();
        assert_eq!(
            copy(&engine, data, &req, &token, None, &Disk, SYNC_PAUSE).unwrap_err(),
            CHANGED
        );
        req.sources.reverse();
        req.sources[0].folder = Some("fremd".into());
        assert_eq!(plan(data, &req, None).err().unwrap(), SOURCE);
        req.sources[0].folder = None;
        let audio = data.join("library/book_1/audio/hoerbuch.mp3");
        let store = MeetingStore::open_at(&data.join("test.sqlite")).unwrap();
        store
            .queue_enqueue_part("Teil", audio.to_str().unwrap(), None, Some((0, Some(10))))
            .unwrap();
        assert_eq!(plan(data, &req, Some(&store)).err().unwrap(), SOURCE);
        fs::remove_file(data.join("library/book_2/audio/hoerbuch.mp3")).unwrap();
        assert_eq!(plan(data, &req, None).err().unwrap(), SOURCE);
        fs::write(data.join("library/book_2/audio/hoerbuch.mp3"), b"Teil 2").unwrap();
        change(data, "book_1", |book| {
            book.audio.as_mut().unwrap().transcript_job = Some("m1".into())
        });
        assert_eq!(plan(data, &req, None).err().unwrap(), SOURCE);
        change(data, "book_1", |book| {
            let a = book.audio.as_mut().unwrap();
            a.transcript_job = None;
            a.tracks = tracks_of(a);
            a.tracks[0].transcript_jobs.push(TranscriptPart {
                job: "m2".into(),
                ..Default::default()
            });
        });
        assert_eq!(plan(data, &req, None).err().unwrap(), SOURCE);
    }

    #[test]
    #[cfg(unix)]
    fn abnahme_4_symlink() {
        let (temp, req) = fixture();
        let data = temp.path();
        let path = data.join("library/book_1/audio/hoerbuch.mp3");
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(data.join("library/book_2/audio/hoerbuch.mp3"), &path).unwrap();
        assert_eq!(plan(data, &req, None).err().unwrap(), SOURCE);
    }

    #[test]
    #[cfg(windows)]
    fn abnahme_4_umgeleiteter_audioordner() {
        let (temp, req) = fixture();
        let data = temp.path();
        let audio = data.join("library/book_1/audio");
        fs::rename(&audio, data.join("echt")).unwrap();
        let link = std::os::windows::fs::symlink_dir(data.join("echt"), &audio);
        if link.as_ref().is_err_and(|e| e.raw_os_error() == Some(1314)) {
            // Ohne Entwicklermodus darf der Testprozess keinen Symlink anlegen.
            return;
        }
        link.unwrap();
        assert_eq!(plan(data, &req, None).err().unwrap(), SOURCE);
        fs::remove_dir(&audio).unwrap();
    }

    #[test]
    fn abnahme_4_quellwechsel_waehrend_des_kopierens() {
        struct Change(PathBuf);
        impl Io for Change {
            fn step(&self, step: Step, path: &Path) -> io::Result<()> {
                if step == Step::Recorded && path.ends_with("teil_001.mp3") {
                    fs::write(&self.0, b"anderer Stand")?;
                }
                Ok(())
            }
        }
        let (temp, req) = fixture();
        let data = temp.path();
        let path = data.join("library/book_1/audio/hoerbuch.mp3");
        assert_eq!(run(data, &req, &Change(path.clone())).unwrap_err(), CHANGED);
        assert_eq!(fs::read(path).unwrap(), b"anderer Stand");
        assert_eq!(list_books(&data.join("library")).len(), 2);
    }

    struct Fault(Step, &'static str);
    impl Io for Fault {
        fn step(&self, step: Step, path: &Path) -> io::Result<()> {
            if step == self.0 && path.ends_with(self.1) {
                if step == Step::Compare {
                    let bytes = fs::read(path)?;
                    fs::write(path, vec![b'x'; bytes.len()])?;
                } else {
                    if step == Step::Write {
                        OpenOptions::new()
                            .append(true)
                            .open(path)?
                            .write_all(b"Teil")?;
                    }
                    return Err(io::Error::from_raw_os_error(if cfg!(windows) {
                        112
                    } else {
                        28
                    }));
                }
            }
            Ok(())
        }
    }

    #[test]
    fn abnahme_5_gleich_lange_verfaelschung() {
        let (temp, req) = fixture();
        let data = temp.path();
        let original = data.join("library/book_1/audio/hoerbuch.mp3");
        assert_eq!(
            run(data, &req, &Fault(Step::Compare, "teil_001.mp3")).unwrap_err(),
            WRITE
        );
        assert_eq!(fs::read(&original).unwrap(), b"Teil 1");
        assert_eq!(list_books(&data.join("library")).len(), 2);
        assert!(write_checked(&Disk, &original, io::Cursor::new(b"neu")).is_err());
        assert_eq!(fs::read(&original).unwrap(), b"Teil 1");
    }

    #[test]
    fn abnahme_6_volles_laufwerk_und_flush() {
        for step in [Step::Write, Step::Flush, Step::Rename] {
            let (temp, req) = fixture();
            let data = temp.path();
            let target = if step == Step::Rename {
                "buch.json"
            } else {
                "teil_002.mp3"
            };
            assert_eq!(run(data, &req, &Fault(step, target)).unwrap_err(), WRITE);
            assert_eq!(list_books(&data.join("library")).len(), 2);
            assert_eq!(
                fs::read(data.join("library/book_2/audio/hoerbuch.mp3")).unwrap(),
                b"Teil 2"
            );
        }
    }

    #[test]
    fn abnahme_7_text_kollision_und_index() {
        let (temp, req) = fixture();
        let data = temp.path();
        let before = index(data).unwrap();
        assert!(reserve(data, &before, "book_3", Some("page_1")).is_err());
        assert_eq!(
            run(data, &req, &Fault(Step::Compare, "state.json")).unwrap_err(),
            WRITE
        );
        assert_eq!(
            run(data, &req, &Fault(Step::Index, "index.json")).unwrap_err(),
            WRITE
        );
        assert_eq!(index(data).unwrap().raw, before.raw);
        let path = data.join("projects/index.json");
        fs::write(&path, b"{kaputt").unwrap();
        assert_eq!(plan(data, &req, None).err().unwrap(), WRITE);
        assert_eq!(fs::read(&path).unwrap(), b"{kaputt");
        fs::write(&path, before.raw.unwrap()).unwrap();
        fs::write(data.join("projects/page_1/state.json"), b"{}").unwrap();
        assert_eq!(plan(data, &req, None).err().unwrap(), SOURCE);
        assert_eq!(list_books(&data.join("library")).len(), 2);
    }

    #[test]
    fn abnahme_8_neustart_nach_jedem_schritt() {
        struct Crash {
            at: usize,
            count: Cell<usize>,
        }
        impl Io for Crash {
            fn step(&self, step: Step, _: &Path) -> io::Result<()> {
                self.count.set(self.count.get() + 1);
                if self.count.get() == self.at {
                    panic!("Absturz bei {step:?}");
                }
                Ok(())
            }
        }
        for at in 1.. {
            let (temp, req) = fixture();
            let data = temp.path();
            let disk = Crash {
                at,
                count: Cell::new(0),
            };
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(data, &req, &disk)));
            let root = data.join("library");
            let published = list_books(&root).len() == 3;
            let before = crate::sync::books::book_dirs(&root).unwrap();
            let expected = if published { 3 } else { 2 };
            assert_eq!(before.len(), expected);
            let mut pages = index(data).unwrap().pages;
            hide_pending(data, &mut pages);
            let map = layout::Fundortkarte::aufbauen(data);
            let (objects, held) =
                crate::sync::collect::collect_pages(&pages.pages, |page| match layout::aufloesen(
                    data,
                    &page.id,
                    page.buch.as_deref(),
                    &map,
                )? {
                    layout::Aufloesung::Gefunden(dir) => Ok(Some(dir)),
                    _ => Ok(None),
                });
            assert!(held.is_empty());
            assert_eq!(objects.len(), expected);
            recover(data);
            let mut pages = index(data).unwrap().pages;
            hide_pending(data, &mut pages);
            assert_eq!(list_books(&root).len(), expected);
            assert_eq!(
                crate::sync::books::book_dirs(&root).unwrap().len(),
                expected
            );
            assert_eq!(pages.pages.len(), expected);
            assert_eq!(
                fs::read(root.join("book_1/audio/hoerbuch.mp3")).unwrap(),
                b"Teil 1"
            );
            if let Ok(book) = result {
                assert!(book.is_ok());
                assert!(published);
                break;
            }
        }
    }

    #[test]
    fn abnahme_8_nur_belegte_reste() {
        let (temp, req) = fixture();
        let data = temp.path();
        let root = data.join("library");
        struct Crash;
        impl Io for Crash {
            fn step(&self, step: Step, path: &Path) -> io::Result<()> {
                if step == Step::Recorded && path.ends_with("buch.json") {
                    panic!("Absturz vor Veröffentlichung");
                }
                Ok(())
            }
        }
        assert!(std::panic::catch_unwind(|| run(data, &req, &Crash)).is_err());
        let stage = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.join(JOURNAL).is_file())
            .unwrap();
        let file = stage.join("audio/teil_001.mp3");
        fs::write(&file, b"Fremde").unwrap();
        recover(data);
        assert_eq!(fs::read(&file).unwrap(), b"Fremde");
        fs::write(&file, b"Teil 1").unwrap();
        fs::write(stage.join("fremd"), b"X").unwrap();
        recover(data);
        assert!(file.is_file() && stage.join("fremd").is_file());
        fs::remove_file(stage.join("fremd")).unwrap();
        recover(data);
        assert!(!stage.exists());
    }

    #[test]
    fn abnahme_9_zwei_geraete_und_alte_kennungen() {
        let (a, req) = fixture();
        let (b, _) = fixture();
        let book = run(a.path(), &req, &Disk).unwrap();
        let root = a.path().join("library");
        let old = read_book(&root.join("book_1")).unwrap();
        let old_page = &old.text.as_ref().unwrap().page_id;
        let page = &book.text.as_ref().unwrap().page_id;
        assert_ne!(page, old_page);
        assert_ne!(book.id, old.id);
        assert_ne!(book.editions[0].id, old.editions[0].id);
        assert_ne!(book.editions[0].audio_key, old.editions[0].audio_key);
        assert_eq!(index(a.path()).unwrap().value["pages"][0]["extra"], 42);
        let audio = book.audio.as_ref().unwrap();
        assert!(audio.transcript_job.is_none());
        assert!(audio
            .tracks
            .iter()
            .all(|t| t.transcript_job.is_none() && t.transcript_jobs.is_empty()));
        assert_eq!(audio.sync[1].ms, 1010.0);
        let state = root
            .join(&book.id)
            .join("fassungen")
            .join(page)
            .join("state.json");
        let text = fs::read_to_string(&state).unwrap();
        assert!(text.contains("Text 1") && text.contains("Text 2"));
        let other = b.path().join("library");
        crate::sync::books::test_transfer(&root, &other, &book);
        let remote_state = other
            .join(&book.id)
            .join("fassungen")
            .join(page)
            .join("state.json");
        let received: Value = serde_json::from_slice(&fs::read(&remote_state).unwrap()).unwrap();
        assert_eq!(
            received["text"],
            serde_json::from_str::<Value>(&text).unwrap()["text"]
        );
        let old_keys = [
            old.editions[0].audio_key.clone(),
            format!("text:{old_page}:original"),
        ];
        let new_keys = [
            book.editions[0].audio_key.clone(),
            format!("text:{page}:original"),
        ];
        let progress = |keys: &[String]| {
            let map = keys
                .iter()
                .map(|k| (format!("progress.{k}"), r#"{"offset":2}"#.into()))
                .collect();
            crate::sync::books::progress_objects(&map)
        };
        let old_progress = progress(&old_keys);
        let new_progress = progress(&new_keys);
        assert_eq!(old_progress.len(), 2);
        assert_eq!(new_progress.len(), 2);
        assert!(old_progress
            .iter()
            .all(|o| new_progress.iter().all(|n| o.id != n.id)));
        // Die alte Oberfläche kennt nur die vor dem Kopieren gelesenen Schlüssel.
        let mut saved = old_keys
            .iter()
            .chain(&new_keys)
            .map(|k| (format!("progress.{k}"), r#"{"offset":2}"#.into()))
            .collect();
        merge_progress(
            &mut saved,
            old_keys
                .iter()
                .map(|k| ProgressEntry {
                    key: format!("progress.{k}"),
                    value: None,
                })
                .collect(),
        );
        assert_eq!(saved.len(), 2);
        assert!(new_keys
            .iter()
            .all(|k| saved.contains_key(&format!("progress.{k}"))));
        // Je Richtung zwei frische Geräte: Das endgültige Löschen nimmt sonst der
        // zweiten Richtung das Buch, dessen Überleben sie prüfen soll.
        for altes_weg in [true, false] {
            let (a, req) = fixture();
            let (b, _) = fixture();
            let book = run(a.path(), &req, &Disk).unwrap();
            let root = a.path().join("library");
            let other = b.path().join("library");
            let old = read_book(&root.join("book_1")).unwrap();
            crate::sync::books::test_transfer(&root, &other, &book);
            let fassung = Path::new(&book.id)
                .join("fassungen")
                .join(&book.text.as_ref().unwrap().page_id)
                .join("state.json");
            let state = root.join(&fassung);
            let remote_state = other.join(&fassung);
            let text = fs::read_to_string(&state).unwrap();
            let received = fs::read(&remote_state).unwrap();
            let (local, remote, id, survivor) = if altes_weg {
                (&root, &other, &old.id, &book.id)
            } else {
                (&other, &root, &book.id, &old.id)
            };
            let keep = remote.join(survivor);
            let before = fs::read(keep.join("buch.json")).unwrap();
            trash_in(local, std::slice::from_ref(id)).unwrap();
            crate::sync::books::test_tombstone(remote, id);
            assert!(remote.join(TRASH).join(id).is_dir());
            restore_in(local, std::slice::from_ref(id)).unwrap();
            crate::sync::books::test_transfer(local, remote, &read_book(&local.join(id)).unwrap());
            assert!(remote.join(id).is_dir());
            trash_in(local, std::slice::from_ref(id)).unwrap();
            crate::sync::books::test_tombstone(remote, id);
            for device in [local, remote] {
                purge_in(device, Some(std::slice::from_ref(id))).unwrap();
                assert!(!device.join(TRASH).join(id).exists());
                assert!(read_book(&device.join(survivor)).is_some());
            }
            assert_eq!(fs::read(keep.join("buch.json")).unwrap(), before);
            if survivor == &book.id {
                assert_eq!(fs::read_to_string(&state).unwrap(), text);
                assert_eq!(fs::read(&remote_state).unwrap(), received);
                assert_eq!(
                    fs::read(keep.join("audio/teil_001.mp3")).unwrap(),
                    b"Teil 1"
                );
            } else {
                assert_eq!(
                    fs::read(keep.join("audio/hoerbuch.mp3")).unwrap(),
                    b"Teil 1"
                );
            }
        }
    }
}
