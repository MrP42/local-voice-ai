//! Satzzeiten für den Bibliotheksleser (#1208). Zeitquellen überleben die
//! Hilfsaufnahmen. Nur Offsets und Prüfsummen, keine Kopie des Buchtexts.
use super::{book_dir, editions, lock, LibraryBook};
use crate::commands::pages;
use crate::managers::{transcription::TimedSegment, tts::protocol};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tauri::AppHandle;

#[cfg(test)]
pub(crate) mod tests;

const INVALID: &str = "timeline_invalid";
const VERSION: u32 = 2;
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Kapitel und Satz ab 0. Halboffene Bereiche in globalen Audio-ms bei
/// Tempo 1 und UTF-16-Codeeinheiten der Seite (wie JS String.slice).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct TimelineEntry {
    pub chapter: u32,
    pub sentence: u32,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text_start: u32,
    pub text_end: u32,
}

/// Die Offsets gelten ausschließlich für diese Seite. Beim Hörbuch bedeutet
/// fallback = true, dass die Transkriptseite statt des Buchtexts zu zeigen ist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct Timeline {
    pub page_id: String,
    pub fallback: bool,
    pub entries: Vec<TimelineEntry>,
}

fn units(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

fn valid(rows: &[TimelineEntry], text: &str) -> bool {
    // Einmal vorwärts laufen, auch bei sehr vielen Sätzen. Eine Position
    // innerhalb eines UTF-16-Surrogatpaars ist keine gültige Grenze.
    let mut chars = text.chars();
    let mut pos = 0;
    let mut boundary = |at| {
        while pos < at {
            let Some(c) = chars.next() else {
                return false;
            };
            pos += c.len_utf16() as u32;
        }
        pos == at
    };
    !rows.is_empty()
        && rows.iter().all(|r| {
            r.start_ms < r.end_ms
                && r.end_ms <= 9_007_199_254_740_991
                && r.text_start < r.text_end
                && boundary(r.text_start)
                && boundary(r.text_end)
        })
        && rows.windows(2).all(|p| {
            p[0].end_ms <= p[1].start_ms
                && p[0].text_end <= p[1].text_start
                && (p[0].chapter, p[0].sentence) < (p[1].chapter, p[1].sentence)
        })
}

/// Überschriften sind im EPUB eigene Blöcke, auch ohne Schlusspunkt.
fn sentences(text: &str) -> Vec<(TimelineEntry, String)> {
    let mut out = vec![];
    let (mut chapter, mut sentence, mut offset) = (0, 0, 0);
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('#') && !out.is_empty() {
            chapter += 1;
            sentence = 0;
        }
        let mut rest = line;
        for part in protocol::split_live_sentences(line) {
            let Some((before, after)) = rest.split_once(&part) else {
                break;
            };
            offset += units(before);
            let end = offset + units(&part);
            out.push((
                TimelineEntry {
                    chapter,
                    sentence,
                    start_ms: 0,
                    end_ms: 0,
                    text_start: offset,
                    text_end: end,
                },
                part,
            ));
            offset = end;
            rest = after;
            sentence += 1;
        }
        offset += units(rest);
    }
    out
}

// Die Engine liefert Satzzeichen teils am Wort, teils gar nicht. Nur bei
// identischer Buchstabenfolge und plausiblen Zeiten die Wortgrenzen nutzen.
fn word_spans(line: &str, pos: u32, s: &TimedSegment) -> Option<Vec<(u32, u32, u64, u64)>> {
    let mut at = pos;
    let mut letters = line.chars().filter_map(|c| {
        let start = at;
        at += c.len_utf16() as u32;
        c.is_alphanumeric().then_some((c, start, at))
    });
    let mut result = Vec::new();
    let mut last = s.start_ms;
    for w in s.words.as_ref()? {
        let mut start = None;
        let mut end = 0;
        for c in w.text.chars().filter(|c| c.is_alphanumeric()) {
            let (actual, a, b) = letters.next()?;
            if actual.to_lowercase().ne(c.to_lowercase()) {
                return None;
            }
            start.get_or_insert(a);
            end = b;
        }
        if let Some(start) = start {
            if w.start_ms < last || w.end_ms <= w.start_ms || w.end_ms > s.end_ms {
                return None;
            }
            result.push((start, end, w.start_ms, w.end_ms));
            last = w.end_ms;
        }
    }
    letters.next().is_none().then_some(result)
}

fn interpolate(start: u64, end: u64, offset: u32, length: u32) -> u64 {
    start + ((end - start) as u128 * u128::from(offset) / u128::from(length)) as u64
}

/// Transkript-Absätze verbinden Segmente mit Leerzeichen. Satzanfang und
/// -ende können in verschiedenen Segmenten liegen. Nur innerhalb eines
/// Segments ohne feinere Zeitmarken wird anteilig interpoliert.
fn transcript(
    text: &str,
    from: u32,
    segments: &[TimedSegment],
) -> Result<Vec<TimelineEntry>, String> {
    let body = String::from_utf16(&text.encode_utf16().skip(from as usize).collect::<Vec<_>>())
        .map_err(|_| INVALID)?;
    let mut rest = body.as_str();
    let mut pos = 0;
    let mut spans = Vec::new();
    let mut words = Vec::new();
    for s in segments {
        let line = s.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            continue;
        }
        if s.end_ms <= s.start_ms {
            return Err(INVALID.into());
        }
        let trimmed = rest.trim_start();
        pos += units(&rest[..rest.len() - trimmed.len()]);
        rest = trimmed.strip_prefix(&line).ok_or(INVALID)?;
        let end = pos + units(&line);
        if let Some(timed) = word_spans(&line, pos, s) {
            words.extend(timed);
        }
        spans.push((pos, end, s));
        pos = end;
    }
    if !rest.trim().is_empty() {
        return Err(INVALID.into());
    }
    let time = |at: u32, end: bool| -> Result<u64, String> {
        let i = spans.partition_point(|&(_, b, _)| b < at || (!end && b == at));
        let &(a, b, s) = spans.get(i).ok_or(INVALID)?;
        if at < a {
            return Err(INVALID.into());
        }
        Ok(interpolate(s.start_ms, s.end_ms, at - a, b - a))
    };
    let mut rows = vec![];
    let mut last = 0;
    for (mut r, _) in sentences(&body) {
        let first = words.partition_point(|w| w.0 < r.text_start);
        let after = words.partition_point(|w| w.1 <= r.text_end);
        let mut start = time(r.text_start, false)?;
        let mut end = time(r.text_end, true)?;
        if first < after {
            // Ein Satz kann auch in einem Segment ohne Wortzeiten anfangen
            // oder enden. Nie über diese Segmentgrenze hinweg springen.
            let a = spans.partition_point(|&(_, b, _)| b <= r.text_start);
            let b = spans.partition_point(|&(_, b, _)| b < r.text_end);
            if words[first].0 < spans[a].1 {
                start = words[first].2;
            }
            if words[after - 1].1 > spans[b].0 {
                end = words[after - 1].3;
            }
        }
        r.start_ms = start.max(last);
        r.end_ms = end;
        r.text_start += from;
        r.text_end += from;
        if r.end_ms > r.start_ms {
            last = r.end_ms;
            rows.push(r);
        }
    }
    valid(&rows, text)
        .then_some(rows)
        .ok_or_else(|| INVALID.into())
}

/// Vor #1208 blieben nach der Übernahme nur die Absatzanfänge übrig.
/// Die Zeit je Absatz ist damit die feinste verfügbare Schätzung.
fn legacy(
    text: &str,
    sync: &[super::SyncPoint],
    duration: u64,
) -> Result<Vec<TimelineEntry>, String> {
    let utf16: Vec<_> = text.encode_utf16().collect();
    let mut rows = Vec::new();
    let (mut chapter, mut sentence) = (0, 0);
    for (i, p) in sync.iter().enumerate() {
        let next = sync.get(i + 1);
        let end = next.map_or(utf16.len(), |q| q.chars as usize);
        let slice = utf16.get(p.chars as usize..end).ok_or(INVALID)?;
        let block = String::from_utf16(slice).map_err(|_| INVALID)?;
        // joinTranscripts fügt die stumme Überschrift VOR dem nächsten
        // Stützpunkt ein. Nur den gesprochenen Absatz zeitlich aufteilen.
        let heading = block
            .strip_suffix("\n\n")
            .and_then(|b| b.rsplit_once("\n\n## "))
            .filter(|(_, title)| next.is_some() && !title.contains('\n'));
        let body = heading.map_or(block.as_str(), |(body, _)| body).trim_end();
        let len = units(body);
        let start = p.ms.round() as u64;
        let end = next.map_or(duration, |q| q.ms.round() as u64);
        if len == 0 || end <= start {
            return Err(INVALID.into());
        }
        for (mut r, _) in sentences(body) {
            r.chapter = chapter;
            r.sentence = sentence;
            r.start_ms = interpolate(start, end, r.text_start, len);
            r.end_ms = interpolate(start, end, r.text_end, len);
            r.text_start += p.chars;
            r.text_end += p.chars;
            rows.push(r);
            sentence += 1;
        }
        if heading.is_some() {
            chapter += 1;
            sentence = 0;
        }
    }
    valid(&rows, text)
        .then_some(rows)
        .ok_or_else(|| INVALID.into())
}

// Wie PAGE_MARKS in spokenScript.ts. Die umgebenden Leerzeichen sind
// stumm, zählen aber wie die Marke selbst zum UTF-16-Offset der Seite.
fn pdf_mark_len(text: &str) -> Option<usize> {
    let rest = text.strip_prefix("{{S.")?;
    let rest = rest.strip_prefix(' ').unwrap_or(rest);
    let n = rest.bytes().take(6).take_while(u8::is_ascii_digit).count();
    (n > 0 && n <= 5 && rest[n..].starts_with("}}")).then_some(text.len() - rest.len() + n + 2)
}

/// TTS verbindet ggf. kurze Sätze. Nur die tatsächlich gesprochenen
/// Grenzen verwenden. Markdown fällt beim Sprechen weg, nie beim Zählen.
fn without_tags(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut last = 0;
    for span in protocol::tag_spans(line) {
        out.push_str(&line[last..span.start]);
        out.push(' ');
        last = span.end;
    }
    out.push_str(&line[last..]);
    out
}

fn tts_rows(
    text: &str,
    spoken: &[String],
    times: &[[u64; 2]],
) -> Result<Vec<TimelineEntry>, String> {
    let mut markers = protocol::scan_marker_candidates(text)
        .into_iter()
        .peekable();
    // Klammer-Tags ([short pause], [Kurze Pause] …) spricht die Engine nicht
    // als Wörter. Die Oberfläche schreibt sie deutsch oder englisch, die
    // Synthese bekommt die englische Form: auf beiden Seiten überspringen,
    // offsettreu auf der Seite (lva#1208, Codex B1).
    let mut tags = protocol::tag_spans(text).into_iter().peekable();
    let mut chars = text.char_indices().peekable();
    let (mut pos, mut chapter, mut sentence) = (0, 0, 0);
    let mut rows = vec![];
    for (line, &[start_us, end_us]) in spoken.iter().zip(times) {
        let mut start = None;
        let line = without_tags(line);
        for wanted in line.chars().filter(|c| c.is_alphanumeric()) {
            loop {
                let (at, c) = chars.next().ok_or(INVALID)?;
                while tags.next_if(|t| t.end <= at).is_some() {}
                if tags.peek().is_some_and(|t| t.start == at) {
                    let end = tags.next().ok_or(INVALID)?.end;
                    pos += units(&text[at..end]);
                    while chars.next_if(|(i, _)| *i < end).is_some() {}
                    continue;
                }
                if let Some(len) = pdf_mark_len(&text[at..]) {
                    pos += len as u32;
                    while chars.next_if(|(i, _)| *i < at + len).is_some() {}
                    continue;
                }
                if markers.peek().is_some_and(|m| m.start == at) {
                    let end = markers.next().ok_or(INVALID)?.end;
                    pos += units(&text[at..end]);
                    while chars.next_if(|(i, _)| *i < end).is_some() {}
                    continue;
                }
                if c == '#'
                    && chars.peek().is_some_and(|(_, x)| x.is_whitespace())
                    && !rows.is_empty()
                {
                    chapter += 1;
                    sentence = 0;
                }
                pos += c.len_utf16() as u32;
                if c.is_alphanumeric() {
                    if c != wanted {
                        return Err(INVALID.into());
                    }
                    start.get_or_insert(pos - c.len_utf16() as u32);
                    break;
                }
            }
        }
        // Satzzeichen hinter dem letzten Wort gehören zum Satz, ein Tag nicht:
        // er bleibt ganz für den nächsten Satz (sonst hinge die Suche mitten
        // im Tag, lva#1208 Codex B1).
        while let Some(&(i, c)) = chars.peek() {
            while tags.next_if(|t| t.end <= i).is_some() {}
            if c == '<'
                || c.is_whitespace()
                || c.is_alphanumeric()
                || tags.peek().is_some_and(|t| t.start == i)
                || pdf_mark_len(&text[i..]).is_some()
            {
                break;
            }
            pos += c.len_utf16() as u32;
            chars.next();
        }
        if let Some(text_start) = start.filter(|_| end_us > start_us) {
            rows.push(TimelineEntry {
                chapter,
                sentence,
                start_ms: start_us / 1000,
                end_ms: end_us / 1000,
                text_start,
                text_end: pos,
            });
            sentence += 1;
        }
    }
    valid(&rows, text)
        .then_some(rows)
        .ok_or_else(|| INVALID.into())
}

/// Vergleich auf Satzebene. Eindeutige Wortdreier und die monotone
/// Ankerkette von hoersync überbrücken auch längere Auslassungen.
fn align(text: &str, rows: &[TimelineEntry], book: &str) -> Vec<TimelineEntry> {
    let words = hoersync::book_words(book);
    let utf16: Vec<_> = text.encode_utf16().collect();
    let mut heard = vec![];
    for (i, r) in rows.iter().enumerate() {
        let line = String::from_utf16_lossy(&utf16[r.text_start as usize..r.text_end as usize]);
        heard.extend(hoersync::heard_words(&[hoersync::Segment {
            text: line,
            start_ms: i as f64,
            end_ms: (i + 1) as f64,
        }]));
    }
    let points = hoersync::align(&words, &heard, None, 0).points;
    let targets = sentences(book);
    let mut result = vec![];
    let mut next = 0;
    for (i, r) in rows.iter().enumerate() {
        let a = points.partition_point(|p| p.ms < i as f64);
        let b = points.partition_point(|p| p.ms < (i + 1) as f64);
        let hint = (a < b)
            .then(|| targets.partition_point(|(s, _)| s.text_end <= points[(a + b) / 2].chars));
        let line = super::fold(&String::from_utf16_lossy(
            &utf16[r.text_start as usize..r.text_end as usize],
        ));
        let mut best = None;
        let mut score = 0.74;
        for j in hint.into_iter().chain(next..(next + 6).min(targets.len())) {
            if j < next || j >= targets.len() {
                continue;
            }
            let candidate = super::fold(&targets[j].1);
            let similarity = if line == candidate && !line.is_empty() {
                1.0
            } else if line.len().max(candidate.len()) <= 512 {
                strsim::normalized_levenshtein(&line, &candidate)
            } else {
                0.0
            };
            if similarity > score {
                score = similarity;
                best = Some(j);
                if score == 1.0 {
                    break;
                }
            }
        }
        if let Some(j) = best {
            result.push(TimelineEntry {
                start_ms: r.start_ms,
                end_ms: r.end_ms,
                ..targets[j].0.clone()
            });
            next = j + 1;
        }
    }
    result
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn checked(path: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return Err(INVALID.into());
                }
            }
            if meta.is_symlink() || !(meta.is_dir() || meta.is_file()) {
                return Err(INVALID.into());
            }
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(INVALID.into()),
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    if !checked(path)? {
        return Ok(None);
    }
    let mut bytes = vec![];
    std::fs::File::open(path)
        .map_err(|_| INVALID)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| INVALID)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(INVALID.into());
    }
    Ok(Some(bytes))
}

fn write(path: &Path, value: &impl Serialize) -> Result<(), String> {
    checked(path)?;
    let bytes = serde_json::to_vec(value).map_err(|_| INVALID)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(INVALID.into());
    }
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(INVALID)?).map_err(|_| INVALID)?;
    tmp.write_all(&bytes).map_err(|_| INVALID)?;
    tmp.persist(path).map_err(|_| INVALID)?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Sidecar {
    version: u32,
    key: String,
    checksum: String,
    #[serde(flatten)]
    timeline: Timeline,
}

fn checksum(value: &impl Serialize) -> Result<String, String> {
    Ok(digest(&serde_json::to_vec(value).map_err(|_| INVALID)?))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    // Defekte Daten sind ersetzbar, unsichere Pfade und Lesefehler nicht.
    if !checked(path)? || std::fs::metadata(path).map_err(|_| INVALID)?.len() > MAX_BYTES {
        return Ok(None);
    }
    Ok(read(path)?.and_then(|b| serde_json::from_slice(&b).ok()))
}

fn cached(
    path: &Path,
    id: &str,
    text: &str,
    rows: &[TimelineEntry],
    audio: bool,
    original: Option<(&str, &str)>,
) -> Result<Timeline, String> {
    if !valid(rows, text) {
        return Err(INVALID.into());
    }
    let key = checksum(&(id, text, rows, audio, original))?;
    if let Some(cache) = read_json::<Sidecar>(path)? {
        let t = &cache.timeline;
        let matches = if t.page_id == id {
            t.fallback == audio && t.entries == rows
        } else {
            original.is_some_and(|(page, book)| {
                !t.fallback && t.page_id == page && valid(&t.entries, book)
            })
        };
        if cache.version == VERSION && cache.key == key && matches && cache.checksum == checksum(t)?
        {
            return Ok(cache.timeline);
        }
    }
    let aligned = original.and_then(|(page, book)| {
        let entries = align(text, rows, book);
        valid(&entries, book).then(|| Timeline {
            page_id: page.into(),
            fallback: false,
            entries,
        })
    });
    let timeline = aligned.unwrap_or_else(|| Timeline {
        page_id: id.into(),
        fallback: audio,
        entries: rows.to_vec(),
    });
    let cache = Sidecar {
        version: VERSION,
        key,
        checksum: checksum(&timeline)?,
        timeline,
    };
    let _guard = lock();
    let dir = path.parent().ok_or(INVALID)?;
    if !checked(dir.parent().ok_or(INVALID)?)? || !checked(dir)? {
        return Err(INVALID.into());
    }
    write(path, &cache)?;
    Ok(cache.timeline)
}

fn book_in(root: &Path, id: &str) -> Result<(PathBuf, LibraryBook), String> {
    let dir = book_dir(root, id).map_err(|_| INVALID)?;
    if !checked(root)? || !checked(&dir)? {
        return Err(INVALID.into());
    }
    let bytes = read(&dir.join("buch.json"))?.ok_or(INVALID)?;
    let mut book: LibraryBook = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    if book.id != id {
        return Err(INVALID.into());
    }
    editions::normalize(&mut book);
    editions::validate(&book).map_err(|_| INVALID)?;
    Ok((dir, book))
}

/// Seite eines Buchs: eigener Fassungsordner, Projektseite oder – nach dem
/// Aufteilen (`editions::split_in`) – der Fassungsordner eines anderen Buchs
/// derselben Bibliothek, in dem die Seite liegen geblieben ist.
fn page_allowed(dir: &Path, id: &str, found: &Path) -> bool {
    let Some(books) = dir.parent() else {
        return false;
    };
    let Some(root) = books.parent() else {
        return false;
    };
    if found == root.join("projects").join(id) {
        return true;
    }
    let edition_dir = found.parent();
    found.file_name() == Some(std::ffi::OsStr::new(id))
        && edition_dir.and_then(Path::file_name) == Some(std::ffi::OsStr::new("fassungen"))
        && edition_dir.and_then(Path::parent).and_then(Path::parent) == Some(books)
}

fn page(app: &AppHandle, dir: &Path, id: &str) -> Result<Option<String>, String> {
    let _pages = pages::lock_lesend().map_err(|_| INVALID)?;
    let Some(found) = pages::page_lookup(app, id).map_err(|_| INVALID)? else {
        return Ok(None);
    };
    if !page_allowed(dir, id, &found) {
        return Err(INVALID.into());
    }
    // Ganze Kette ab der Bibliothek prüfen: auch der Ordner eines anderen
    // Buchs (nach `split_in`) darf kein Link oder Junction sein.
    // Die Bibliothekswurzel selbst prüft `book_in`; darüber liegt das System.
    let root = dir.parent().and_then(Path::parent).ok_or(INVALID)?;
    for ancestor in found.ancestors().skip(1) {
        if ancestor == root {
            break;
        }
        checked(ancestor)?;
    }
    checked(&found)?;
    let Some(bytes) = read(&found.join("state.json"))? else {
        return Ok(None);
    };
    crate::hoersync_live::text_of_state(std::str::from_utf8(&bytes).map_err(|_| INVALID)?)
        .map(Some)
        .ok_or_else(|| INVALID.into())
}

/// Zeitquelle an Seite, Buch und Fassung binden. Bei einem neuen Hörbuch
/// verwirft der Import die alten Sync-Punkte. Angehängte Teile behalten sie.
#[derive(Serialize, Deserialize)]
struct Source {
    version: u32,
    page_id: String,
    text_hash: String,
    key: String,
    checksum: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    times_us: Vec<[u64; 2]>,
    entries: Vec<TimelineEntry>,
}

fn key(book: &str, edition: &str, sync: &[super::SyncPoint]) -> Result<String, String> {
    Ok(digest(
        &serde_json::to_vec(&(book, edition, sync)).map_err(|_| INVALID)?,
    ))
}

// Erst der atomare Austausch von buch.json schaltet die Zeitquelle um.
// Bei abgebrochener Übernahme bleibt die alte Fassung lesbar.
fn source_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("timing-{key}.json"))
}

fn store_source(
    dir: &Path,
    key: String,
    id: &str,
    text: &str,
    entries: Vec<TimelineEntry>,
    times_us: Vec<[u64; 2]>,
) -> Result<(), String> {
    if !valid(&entries, text) {
        return Err(INVALID.into());
    }
    let path = source_path(dir, &key);
    write(
        &path,
        &Source {
            version: VERSION,
            page_id: id.into(),
            text_hash: digest(text.as_bytes()),
            key,
            checksum: checksum(&(&entries, &times_us))?,
            entries,
            times_us,
        },
    )
}

fn source(dir: &Path, key: &str, id: &str, text: &str) -> Result<Option<Source>, String> {
    let Some(s) = read_json::<Source>(&source_path(dir, key))? else {
        return Ok(None);
    };
    Ok((s.version == VERSION
        && s.key == key
        && s.page_id == id
        && s.text_hash == digest(text.as_bytes())
        && valid(&s.entries, text)
        && s.checksum == checksum(&(&s.entries, &s.times_us))?)
    .then_some(s))
}

// Ausschließlich die Zuordnung in buch.json entscheidet, nie die Zeitdatei.
fn transcript_id<'a>(
    audio: &'a super::AudioVersion,
    text: Option<&'a super::TextVersion>,
) -> Result<Option<&'a str>, String> {
    let id = audio.transcript_page_id.as_deref();
    match text {
        Some(t) if t.origin == "transcript" && id.is_none_or(|p| p == t.page_id) => {
            Ok(Some(&t.page_id))
        }
        Some(t) if t.origin == "document" && id != Some(&t.page_id) => Ok(id),
        None => Ok(id),
        _ => Err(INVALID.into()),
    }
}

pub(crate) fn adopt(
    app: &AppHandle,
    book: &LibraryBook,
    segments: &[TimedSegment],
) -> Result<(), String> {
    adopt_in(&super::library_root(app)?, book, segments, |dir, id| {
        page(app, dir, id)
    })
}

fn adopt_in(
    root: &Path,
    book: &LibraryBook,
    segments: &[TimedSegment],
    read_page: impl Fn(&Path, &str) -> Result<Option<String>, String>,
) -> Result<(), String> {
    let (dir, old) = book_in(root, &book.id)?;
    let edition = editions::primary_id(&old).ok_or(INVALID)?;
    if editions::primary_id(book) != Some(edition) || (old.text.is_some() && old.text != book.text)
    {
        return Err(INVALID.into());
    }
    let audio = book.audio.as_ref().ok_or(INVALID)?;
    let id = transcript_id(audio, book.text.as_ref())?.ok_or(INVALID)?;
    let previous = old.audio.as_ref().ok_or(INVALID)?;
    let previous_id = transcript_id(previous, old.text.as_ref())?;
    if previous_id.is_some_and(|old_id| old_id != id) || previous.file != audio.file {
        return Err(INVALID.into());
    }
    let text = read_page(&dir, id)?.ok_or(INVALID)?;
    let sync = &audio.sync;
    let new_key = key(&book.id, edition, sync)?;
    let mut entries = vec![];
    let mut count = 0;
    if previous_id.is_some() {
        let prefix = &previous.sync;
        if !sync.starts_with(prefix) {
            return Err(INVALID.into());
        }
        count = prefix.len();
        let old_key = key(&book.id, edition, prefix)?;
        let from = sync.get(count).ok_or(INVALID)?;
        let before = String::from_utf16(
            &text
                .encode_utf16()
                .take(from.chars as usize)
                .collect::<Vec<_>>(),
        )
        .map_err(|_| INVALID)?;
        if let Some(previous) = source(&dir, &old_key, id, before.trim_end())? {
            entries = previous.entries;
        } else if !prefix.is_empty() {
            entries = legacy(before.trim_end(), prefix, from.ms.round() as u64)?;
        }
    }
    let from = sync.get(count).ok_or(INVALID)?.chars;
    let (chapter, first) = entries
        .last()
        .map_or((0, 0), |r| (r.chapter, r.sentence + 1));
    for mut r in transcript(&text, from, segments)? {
        if r.chapter == 0 {
            r.sentence += first;
        }
        r.chapter += chapter;
        entries.push(r);
    }
    store_source(&dir, new_key, id, &text, entries, vec![])
}

pub(crate) fn record_tts(
    app: &AppHandle,
    book_id: &str,
    page_id: &str,
    spoken: &[String],
    times: &[[u64; 2]],
) -> Result<(), String> {
    let _guard = lock();
    let (dir, book) = book_in(&super::library_root(app)?, book_id)?;
    let mut editions = book
        .editions
        .iter()
        .filter(|e| e.text.as_ref().is_some_and(|t| t.page_id == page_id));
    let edition = editions.next().ok_or(INVALID)?;
    if editions.next().is_some() {
        return Err(INVALID.into());
    }
    let text = page(app, &dir, page_id)?.ok_or(INVALID)?;
    let entries = tts_rows(&text, spoken, times)?;
    let key = key(book_id, &edition.id, &[])?;
    store_source(&dir, key, page_id, &text, entries, times.to_vec())
}

pub(crate) fn tts_prefix(
    app: &AppHandle,
    book_id: &str,
    page_id: &str,
    spoken: &[String],
) -> Result<Vec<[u64; 2]>, String> {
    let _guard = lock();
    let (dir, book) = book_in(&super::library_root(app)?, book_id)?;
    let ed = book
        .editions
        .iter()
        .find(|e| e.text.as_ref().is_some_and(|t| t.page_id == page_id))
        .ok_or(INVALID)?;
    let text = page(app, &dir, page_id)?.ok_or(INVALID)?;
    let key = key(book_id, &ed.id, &[])?;
    read_tts_prefix(&dir, &key, page_id, &text, spoken)
}

fn read_tts_prefix(
    dir: &Path,
    key: &str,
    page_id: &str,
    text: &str,
    spoken: &[String],
) -> Result<Vec<[u64; 2]>, String> {
    let Some(s) = source(dir, key, page_id, text)? else {
        return Ok(vec![]);
    };
    if s.times_us.len() > spoken.len() || tts_rows(text, spoken, &s.times_us)? != s.entries {
        return Err(INVALID.into());
    }
    Ok(s.times_us)
}

fn load_in(
    root: &Path,
    book_id: &str,
    edition: &str,
    read_page: impl Fn(&Path, &str) -> Result<Option<String>, String>,
    live: impl FnOnce(&str) -> Option<(Vec<String>, Vec<[u64; 2]>)>,
) -> Result<Option<Timeline>, String> {
    let guard = lock();
    let (dir, book) = book_in(root, book_id)?;
    let ed = book
        .editions
        .iter()
        .find(|e| e.id == edition)
        .ok_or(INVALID)?;
    let path = dir.join(format!("timeline-{}.json", digest(edition.as_bytes())));
    let (id, sync) = if let Some(a) = &ed.audio {
        let Some(id) = transcript_id(a, ed.text.as_ref())? else {
            return Ok(None);
        };
        if a.sync.is_empty() {
            return Ok(None);
        }
        (id, a.sync.as_slice())
    } else {
        let Some(t) = &ed.text else { return Ok(None) };
        (t.page_id.as_str(), &[][..])
    };
    let text = read_page(&dir, id)?.ok_or(INVALID)?;
    let key = key(book_id, edition, sync)?;
    let active = ed.audio.is_none().then(|| live(id)).flatten();
    let rows = if let Some((spoken, times)) = active {
        tts_rows(&text, &spoken, &times)?
    } else if let Some(src) = source(&dir, &key, id, &text)? {
        src.entries
    } else if let Some(a) = &ed.audio {
        let duration = a.duration_ms.or_else(|| {
            super::tracks_of(a)
                .iter()
                .map(|track| track.duration_ms)
                .sum::<Option<f64>>()
        });
        let Some(ms) = duration.filter(|ms| ms.is_finite() && *ms > 0.0) else {
            return Ok(None);
        };
        let rows = legacy(&text, sync, ms.round() as u64)?;
        store_source(&dir, key, id, &text, rows.clone(), vec![])?;
        rows
    } else {
        return Ok(None);
    };
    let mut original = None;
    if let Some(t) = ed.text.as_ref().filter(|t| t.page_id != id) {
        original = read_page(&dir, &t.page_id)?.map(|s| (t.page_id.as_str(), s));
    }
    // Alle Eingaben gehören zum selben Schnappschuss. Der Volltextabgleich
    // und die Cache-Prüfung dürfen andere Bibliotheksbefehle nicht aufhalten.
    drop(guard);
    cached(
        &path,
        id,
        &text,
        &rows,
        ed.audio.is_some(),
        original.as_ref().map(|(p, s)| (*p, s.as_str())),
    )
    .map(Some)
}

fn load(app: &AppHandle, book_id: &str, edition: &str) -> Result<Option<Timeline>, String> {
    use tauri::Manager;
    load_in(
        &super::library_root(app)?,
        book_id,
        edition,
        |dir, id| page(app, dir, id),
        |id| {
            app.try_state::<std::sync::Arc<crate::managers::tts::TtsManager>>()?
                .book_timing(book_id, id)
        },
    )
}

/// Stabile Fassungs-ID wie bei library_set_primary_edition.
#[tauri::command]
#[specta::specta]
pub async fn library_timeline(
    app: AppHandle,
    book_id: String,
    edition: String,
) -> Result<Option<Timeline>, String> {
    tauri::async_runtime::spawn_blocking(move || load(&app, &book_id, &edition))
        .await
        .map_err(|_| INVALID.to_owned())?
}
