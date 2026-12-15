use super::publications::{self, Publication, EPUB, PDF};
use super::{CancelOnDrop, Share};
use crate::projekte::{herkunft, lokaler_principal};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use wai_projekte::{Art, Eintragsansicht};

/// Obergrenze je Feed. Größere Bibliotheken findet die Suche.
pub(super) const MAX_ENTRIES: usize = 500;
/// Höchstens so viele Bücher werden je Abruf überhaupt eingelesen.
pub(super) const MAX_BOOKS: usize = 2000;
/// Höchstens so viele Projekte im Wurzelfeed.
pub(super) const MAX_COLLECTIONS: usize = 100;

#[derive(PartialEq)]
pub(super) struct Collection {
    title: String,
    books: BTreeSet<String>,
}

impl Share {
    // Nur sichtbare Buchverweise, ohne den schreibenden Abgleich von eintraege().
    pub(super) async fn collections(&self) -> Option<BTreeMap<String, Collection>> {
        if self.ids.is_empty() {
            return None;
        }
        let mut selected = BTreeMap::new();
        let rights = self.projects.herkunft().await.ok()?;
        for id in &self.ids {
            if !herkunft::suite_id_gueltig(id) {
                return None;
            }
            let project = self.projects.projekt(id).await.ok()?;
            if project.archived {
                return None;
            }
            let entries = self
                .projects
                .verzeichnis()
                .eintraege_auflisten(&lokaler_principal(), id, &rights)
                .await
                .ok()?;
            let books = entries
                .into_iter()
                .filter_map(|entry| {
                    let Eintragsansicht::Sichtbar(item) = entry else {
                        return None;
                    };
                    if item.kind != Art::Book {
                        return None;
                    }
                    herkunft::buch_id(&item.ref_)
                        .filter(|id| crate::library_layout::gueltiges_buch(id))
                        .map(str::to_owned)
                })
                .collect();
            selected.insert(
                id.clone(),
                Collection {
                    title: project.title,
                    books,
                },
            );
        }
        Some(selected)
    }

    pub(super) async fn response(
        &self,
        base: &str,
        route: &str,
    ) -> Option<(&'static str, Vec<u8>)> {
        let collections = self.collections().await?;
        if route == "search.xml" {
            return Some((
                SEARCH,
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8"?>
<OpenSearchDescription xmlns="http://a9.com/-/spec/opensearch/1.1/">
<ShortName>Local Voice AI</ShortName><Description>Bibliothek durchsuchen</Description>
<Url type="{ACQ}" template="{base}search?q={{searchTerms}}"/>
</OpenSearchDescription>"#
                )
                .into_bytes(),
            ));
        }
        if route.is_empty() {
            let mut entries = navigation(base, "all", "Alle", ACQ)
                + &navigation(base, "recent", "Zuletzt", ACQ)
                + &navigation(base, "audiobooks", "Hörbücher", NAV);
            for (id, collection) in collections.iter().take(MAX_COLLECTIONS) {
                entries.push_str(&navigation(
                    base,
                    &format!("collection/{id}"),
                    &collection.title,
                    ACQ,
                ));
            }
            return Some(feed(base, route, "Bibliothek", NAV, &entries));
        }
        let (title, mut ids) = if let Some(id) = route.strip_prefix("collection/") {
            let c = collections.get(id)?;
            (c.title.as_str(), c.books.clone())
        } else {
            let title = match route {
                "all" => "Alle",
                "recent" => "Zuletzt",
                "audiobooks" => "Hörbücher",
                s if s.starts_with("search?") => "Suche",
                s if s.starts_with("book_") => "",
                _ => return None,
            };
            (
                title,
                collections
                    .values()
                    .flat_map(|c| c.books.iter().cloned())
                    .collect(),
            )
        };
        // Der Client liefert niemals einen Dateipfad. Selbst Direktlinks müssen
        // zu einem jetzt noch freigegebenen Katalogeintrag gehören.
        let download = route.starts_with("book_");
        if download {
            let (id, _) = route.split_once('/')?;
            if !ids.contains(id) {
                return None;
            }
            ids = BTreeSet::from([id.to_owned()]);
        }
        // Vor dem Einlesen begrenzen: gelesen werden höchstens MAX_BOOKS
        // Bücher, nicht erst alle und danach gekürzt.
        if !download && ids.len() > MAX_BOOKS {
            ids = ids.into_iter().take(MAX_BOOKS).collect();
        }
        let data = self.data.clone();
        let base = base.to_owned();
        let route = route.to_owned();
        let title = title.to_owned();
        // Der Platz wandert in die blockierende Arbeit: ein abgebrochener
        // Abruf hält ihn, bis er am nächsten Prüfpunkt aufgibt.
        let permit = self.jobs.clone().acquire_owned().await.ok()?;
        let cancel = Arc::new(AtomicBool::new(false));
        let _guard = CancelOnDrop(cancel.clone());
        let response = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let mut books = publications::list(&data, ids, &cancel)?;
            if download {
                if let Some(key) = route.strip_suffix("/metadata") {
                    let book = books.iter().find(|b| b.key == key && b.audio_only())?;
                    let info = format!("{} – {}", book.title, book.authors.join(", "));
                    return Some(feed(&base, &route, &info, ACQ, &entry(&base, book)));
                }
                return books.iter().find_map(|b| b.download(&route, &cancel));
            }
            if let Some(query) = route.strip_prefix("search?") {
                let (_, term) =
                    url::form_urlencoded::parse(query.as_bytes()).find(|(k, _)| k == "q")?;
                let term = term.trim().to_lowercase();
                if term.is_empty() {
                    return None;
                }
                books.retain(|b| {
                    b.title.to_lowercase().contains(&term)
                        || b.authors.iter().any(|a| a.to_lowercase().contains(&term))
                });
            }
            if route == "recent" {
                books.sort_by_key(|b| std::cmp::Reverse(b.added));
            } else {
                books.sort_by_cached_key(|b| b.title.to_lowercase());
            }
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            if route == "audiobooks" {
                let entries = books
                    .iter()
                    .filter(|b| b.audio_only())
                    .take(MAX_ENTRIES)
                    .map(|b| audio_entry(&base, b))
                    .collect::<String>();
                return Some(feed(&base, &route, &title, NAV, &entries));
            }
            let entries = books
                .iter()
                .take(MAX_ENTRIES)
                .map(|b| entry(&base, b))
                .collect::<String>();
            Some(feed(&base, &route, &title, ACQ, &entries))
        })
        .await
        .ok()??;
        #[cfg(test)]
        if let (true, Some(pause)) = (download, &self.pause) {
            pause.notify_one();
            std::future::pending::<()>().await;
        }
        // Auch Änderungen während der blockierenden Erzeugung berücksichtigen.
        (self.collections().await? == collections).then_some(response)
    }
}

const NAV: &str = "application/atom+xml;profile=opds-catalog;kind=navigation";
const ACQ: &str = "application/atom+xml;profile=opds-catalog;kind=acquisition";
const SEARCH: &str = "application/opensearchdescription+xml";

fn xml(s: &str) -> String {
    let clean: String = s
        .chars()
        .filter(|c| {
            matches!(c, '\t' | '\n' | '\r') || *c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}')
        })
        .collect();
    quick_xml::escape::escape(&clean).into_owned()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn feed(
    base: &str,
    route: &str,
    title: &str,
    kind: &'static str,
    entries: &str,
) -> (&'static str, Vec<u8>) {
    let route = xml(route);
    let id = if route.is_empty() {
        "root"
    } else {
        route.as_str()
    };
    let updated = now();
    let title = xml(title);
    let text = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:dc="http://purl.org/dc/terms/">
<id>urn:lva:opds:{id}</id><title>{title}</title><updated>{updated}</updated>
<author><name>Local Voice AI</name></author>
<link rel="self" type="{kind}" href="{base}{route}"/>
<link rel="start" type="{NAV}" href="{base}"/>
<link rel="search" type="{SEARCH}" href="{base}search.xml"/>
{entries}</feed>"#
    );
    (kind, text.into_bytes())
}

fn navigation(base: &str, route: &str, title: &str, kind: &str) -> String {
    let title = xml(title);
    let updated = now();
    format!(
        r#"<entry><id>urn:lva:opds:{route}</id><title>{title}</title><updated>{updated}</updated>
<link rel="subsection" type="{kind}" href="{base}{route}"/></entry>"#
    )
}

fn authors(b: &Publication) -> String {
    b.authors
        .iter()
        .map(|a| format!("<author><name>{}</name></author>", xml(a)))
        .collect()
}

// KOReader zeigt nur Atom-Einträge an. Die Navigation führt zu Metadaten,
// ohne im Erwerbsfeed einen Audio-Download vorzutäuschen.
fn audio_entry(base: &str, b: &Publication) -> String {
    let key = &b.key;
    let title = xml(&b.title);
    let authors = authors(b);
    let updated = b.updated();
    format!(
        r#"<entry><id>urn:lva:{key}</id><title>{title}</title><updated>{updated}</updated>{authors}
<link rel="subsection" type="{ACQ}" href="{base}{key}/metadata"/></entry>"#
    )
}

fn entry(base: &str, b: &Publication) -> String {
    let key = &b.key;
    let title = xml(&b.title);
    let authors = authors(b);
    let updated = b.updated();
    // OPDS 1.2 verlangt mindestens einen Erwerbslink je Eintrag. Reine
    // Hörbücher erhalten nur eine Textdatei mit Metadaten, nie das Audio.
    if b.audio_only() {
        return format!(
            r#"<entry><id>urn:lva:{key}</id><title>{title}</title><updated>{updated}</updated>{authors}<summary>Hörbuch – nur Metadaten</summary><link rel="http://opds-spec.org/acquisition" type="text/plain" href="{base}{key}.txt"/></entry>"#
        );
    }
    let mut links = String::new();
    for (available, ext, kind) in [(b.epub, "epub", EPUB), (b.pdf.is_some(), "pdf", PDF)] {
        if available {
            links.push_str(&format!(r#"<link rel="http://opds-spec.org/acquisition" href="{base}{key}.{ext}" type="{kind}"/>"#));
        }
    }
    let language = xml(&b.language);
    let updated = b.updated();
    let audio = if b.audio {
        "<summary>Mit Hörbuch</summary>"
    } else {
        ""
    };
    format!("<entry><id>urn:lva:{key}</id><title>{title}</title><updated>{updated}</updated>{authors}<dc:language>{language}</dc:language>{audio}{links}</entry>")
}
