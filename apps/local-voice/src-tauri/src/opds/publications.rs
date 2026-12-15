//! Nur zugeordnete Buchfassungen, nie freie Pfade, Anhänge oder Audio-Dateien.
use crate::book_ai::store::KiDocument;
use crate::library::{self, pdf, LibraryBook};
use crate::library_export::{clean, epub};
use crate::library_layout as layout;
use crate::managers::model::download::{anchor::Anchor, safe::file_info};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const EPUB: &str = "application/epub+zip";
pub(super) const PDF: &str = "application/pdf";

pub(super) struct Publication {
    pub key: String,
    pub title: String,
    pub authors: Vec<String>,
    pub language: String,
    pub added: i64,
    pub audio: bool,
    pub epub: bool,
    pub pdf: Option<String>,
    dir: PathBuf,
    document: Option<String>,
}

fn open(anchor: &Anchor, name: &str) -> Option<std::fs::File> {
    let file = anchor.open_read(name).ok()?;
    (file_info(&file).ok()?.links == 1).then_some(file)
}

fn read(dir: &Path, name: &str, max: u64) -> Option<Vec<u8>> {
    let file = open(&Anchor::open_path(dir).ok()?, name)?;
    if file.metadata().ok()?.len() > max {
        return None;
    }
    let mut bytes = vec![];
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

impl Publication {
    pub fn audio_only(&self) -> bool {
        self.audio && !self.epub && self.pdf.is_none()
    }

    pub fn updated(&self) -> String {
        chrono::DateTime::from_timestamp_millis(self.added)
            .unwrap_or_default()
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    }

    pub fn download(&self, route: &str, cancel: &AtomicBool) -> Option<(&'static str, Vec<u8>)> {
        if self.audio_only() && route == format!("{}.txt", self.key) {
            let info = format!("Hörbuch\n{}\n{}", self.title, self.authors.join(", "));
            return Some(("text/plain; charset=utf-8", info.into_bytes()));
        }
        if route == format!("{}.pdf", self.key) {
            let hash = self.pdf.as_deref()?;
            let bytes = read(&self.dir.join("original"), "source.pdf", pdf::MAX_BYTES)?;
            return (bytes.starts_with(b"%PDF-") && pdf::digest(&bytes) == hash)
                .then_some((PDF, bytes));
        }
        if !self.epub || route != format!("{}.epub", self.key) {
            return None;
        }
        #[derive(serde::Deserialize)]
        struct State {
            text: String,
        }
        let text = if let Some(id) = &self.document {
            String::from_utf8(read(&self.dir, &format!("{id}.md"), 2 * 1024 * 1024)?).ok()?
        } else {
            serde_json::from_slice::<State>(&read(&self.dir, "state.json", 32 * 1024 * 1024)?)
                .ok()?
                .text
        };
        let body = clean::for_export(&text);
        if body.is_empty() || cancel.load(Ordering::Relaxed) {
            return None;
        }
        let meta = epub::EpubMeta {
            id: &format!("urn:lva:{}", self.key),
            title: &self.title,
            authors: &self.authors,
            language: &self.language,
            modified: &self.updated(),
        };
        let cancelled = || cancel.load(Ordering::Relaxed);
        Some((
            EPUB,
            epub::build_cancellable(&meta, &body, None, &cancelled).ok()?,
        ))
    }
}

#[derive(serde::Deserialize)]
struct Documents {
    documents: Vec<KiDocument>,
}

fn documents(dir: &Path) -> Option<Vec<KiDocument>> {
    Some(
        serde_json::from_slice::<Documents>(&read(dir, "index.json", 4 * 1024 * 1024)?)
            .ok()?
            .documents,
    )
}

pub(super) fn list(
    data: &Path,
    ids: BTreeSet<String>,
    cancel: &AtomicBool,
) -> Option<Vec<Publication>> {
    let _library = library::lock();
    let _pages = crate::commands::pages::lock_lesend().ok()?;
    let locations = layout::Fundortkarte::aufbauen(data);
    let mut items = vec![];
    for id in ids {
        // Abgebrochene Abrufe geben zwischen zwei Büchern auf.
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let dir = data.join("library").join(&id);
        let Some(mut book) = read(&dir, "buch.json", 8 * 1024 * 1024)
            .and_then(|b| serde_json::from_slice::<LibraryBook>(&b).ok())
            .filter(|b| b.id == id)
        else {
            continue;
        };
        library::editions::normalize(&mut book);
        for edition in book.editions {
            let mut item = Publication {
                key: format!("{id}/{}", edition.id),
                title: if edition.title.is_empty() {
                    book.title.clone()
                } else {
                    edition.title
                },
                authors: book.authors.clone(),
                language: edition.lang,
                added: book.added_ms as i64,
                audio: edition.audio.is_some(),
                epub: false,
                pdf: None,
                dir: dir.clone(),
                document: None,
            };
            if let Some(text) = edition.text {
                let page = &text.page_id;
                if !layout::gueltige_seite(page) {
                    continue;
                }
                let owner = layout::index_buch(data, page).ok()?;
                if owner.as_ref().is_some_and(|b| b != &id) {
                    continue;
                }
                let Ok(layout::Aufloesung::Gefunden(path)) =
                    layout::aufloesen(data, page, owner.as_deref(), &locations)
                else {
                    continue;
                };
                let own = data.join(layout::rel_nach(&id, page));
                let legacy = data.join(layout::rel_von(page));
                if path != own && path != legacy {
                    continue;
                }
                // Auch bei einer losen Seite keine mehrdeutige Zuordnung zulassen.
                if locations
                    .orte(page)
                    .iter()
                    .any(|rel| data.join(rel) != own && data.join(rel) != legacy)
                {
                    continue;
                }
                let Ok(anchor) = Anchor::open_path(&path) else {
                    continue;
                };
                item.key = format!("{id}/{page}");
                item.epub = open(&anchor, "state.json").is_some();
                if text.origin == "document" {
                    let original = path.join("original");
                    item.pdf = read(&original, "source.sha256", 64)
                        .filter(|hash| hash.len() == 64 && hash.iter().all(u8::is_ascii_hexdigit))
                        .and_then(|hash| String::from_utf8(hash).ok())
                        .filter(|_| {
                            Anchor::open_path(&original)
                                .ok()
                                .and_then(|a| open(&a, "source.pdf"))
                                .is_some()
                        });
                }
                let docs = path.join("ki/dokumente");
                for doc in documents(&docs).unwrap_or_default() {
                    if doc.id.parse::<ulid::Ulid>().is_err() || doc.template_id == "import" {
                        continue;
                    }
                    items.push(Publication {
                        key: format!("{id}/{page}/{}", doc.id),
                        title: format!("{} – {}", item.title, doc.title),
                        authors: item.authors.clone(),
                        language: doc.language.unwrap_or_else(|| item.language.clone()),
                        added: doc.modified_ms as i64,
                        audio: false,
                        epub: true,
                        pdf: None,
                        dir: docs.clone(),
                        document: Some(doc.id),
                    });
                }
                item.dir = path;
            }
            if item.epub
                || item.pdf.is_some()
                || item.audio && library::editions::valid_edition_id(&edition.id)
            {
                items.push(item);
            }
        }
    }
    Some(items)
}
