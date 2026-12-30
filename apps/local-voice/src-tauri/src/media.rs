//! Dokumente und Medien als Eingabe (statt nur Texteingabe/WAV).
//!
//! - Text aus Dokumenten: TXT/MD direkt, PDF über pdf-extract (seitenweise,
//!   ohne Kopf-/Fußzeilen und Seitenzahlen, Zeilen zu Absätzen, lva#149), DOCX über zip + Tag-Stripping von word/document.xml,
//!   EPUB über `crate::ebook` (Kapitel und Formatierung als Markdown).
//! - Beliebige Audio-/Videoformate (mp3, m4a, mp4, mov, mkv, …) werden über
//!   das lokale ffmpeg zu Mono-WAV dekodiert; ohne ffmpeg gibt es eine
//!   sprechende Fehlermeldung statt eines stillen Scheiterns.

pub mod mediendienst;
pub mod zeitachse;

use std::path::{Path, PathBuf};

pub mod bild;

pub const DOCUMENT_EXTENSIONS: [&str; 13] = [
    "txt", "md", "pdf", "docx", "epub", "png", "jpg", "jpeg", "webp", "tif", "tiff", "bmp", "gif",
];
pub const MEDIA_EXTENSIONS: [&str; 13] = [
    "wav", "mp3", "m4a", "aac", "flac", "ogg", "opus", "wma", "mp4", "mov", "mkv", "webm", "avi",
];

fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase()
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Überschriftenebene aus der Absatzformatvorlage: „Heading1“, deutsches Word
/// „berschrift1“ (Überschrift 1), „Title“/„Titel“ = Ebene 1.
fn docx_heading_level(style: &str) -> Option<usize> {
    let s = style.to_lowercase();
    if s == "title" || s == "titel" {
        return Some(1);
    }
    let digits = s
        .strip_prefix("heading")
        .or_else(|| s.strip_prefix("berschrift"))
        .or_else(|| s.strip_prefix("überschrift"))?;
    digits
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|n| (1..=6).contains(n))
}

/// Ein Lauf ist fett/kursiv, wenn das Element da ist und nicht `w:val="0"`/`"false"` trägt.
fn docx_flag(props: &str, tag: &str) -> bool {
    let re = regex::Regex::new(&format!(r#"<w:{tag}(?:\s+w:val="([^"]*)")?\s*/>"#))
        .expect("static regex");
    re.captures(props)
        .is_some_and(|c| !matches!(c.get(1).map(|m| m.as_str()), Some("0" | "false" | "off")))
}

/// DOCX-Body-XML als Markdown (lva#152): Überschriften (`#`), Aufzählungen
/// (`- `), fett und kursiv; Absätze durch Leerzeilen getrennt wie beim EPUB.
pub fn docx_xml_to_markdown(xml: &str) -> String {
    let para = regex::Regex::new(r"(?s)<w:p[ >].*?</w:p>|<w:p/>").expect("static regex");
    let style = regex::Regex::new(r#"<w:pStyle\s+w:val="([^"]+)""#).expect("static regex");
    let run = regex::Regex::new(r"(?s)<w:r[ >].*?</w:r>").expect("static regex");
    let rpr = regex::Regex::new(r"(?s)<w:rPr>.*?</w:rPr>").expect("static regex");
    let piece = regex::Regex::new(r"(?s)<w:t(?:\s[^>]*)?>(.*?)</w:t>|<w:tab/>|<w:br/>")
        .expect("static regex");
    let mut blocks: Vec<String> = Vec::new();
    for p in para.find_iter(xml).map(|m| m.as_str()) {
        let level = style.captures(p).and_then(|c| docx_heading_level(&c[1]));
        let list = p.contains("<w:numPr>") || p.contains("<w:numPr ");
        let mut line = String::new();
        for r in run.find_iter(p).map(|m| m.as_str()) {
            let props = rpr.find(r).map(|m| m.as_str()).unwrap_or("");
            let mut text = String::new();
            for c in piece.captures_iter(r) {
                match c.get(1) {
                    Some(t) => text.push_str(&xml_unescape(t.as_str())),
                    None if c[0].starts_with("<w:tab") => text.push('\t'),
                    None => text.push('\n'),
                }
            }
            if text.trim().is_empty() || level.is_some() {
                line.push_str(&text);
                continue;
            }
            // Leerraum außerhalb der Marker, sonst liest Markdown sie nicht.
            let (lead, rest) = text.split_at(text.len() - text.trim_start().len());
            let (core, trail) = rest.split_at(rest.trim_end().len());
            let (b, i) = (docx_flag(props, "b"), docx_flag(props, "i"));
            let mark = match (b, i) {
                (true, true) => "***",
                (true, false) => "**",
                (false, true) => "*",
                _ => "",
            };
            line.push_str(lead);
            line.push_str(mark);
            line.push_str(core);
            line.push_str(mark);
            line.push_str(trail);
        }
        let line = line.trim().to_string();
        if line.is_empty() {
            continue;
        }
        blocks.push(match level {
            Some(n) => format!("{} {}", "#".repeat(n), line.replace('\n', " ")),
            None if list => format!("- {line}"),
            None => line,
        });
    }
    // Aufeinanderfolgende Listenpunkte bilden eine Liste ohne Leerzeilen.
    let mut out = String::new();
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            let both_list = b.starts_with("- ") && blocks[i - 1].starts_with("- ");
            out.push_str(if both_list { "\n" } else { "\n\n" });
        }
        out.push_str(b);
    }
    out
}

fn extract_docx(path: &Path) -> Result<String, String> {
    let file =
        std::fs::File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("not a DOCX (zip) file: {e}"))?;
    let mut doc = archive
        .by_name("word/document.xml")
        .map_err(|_| "not a DOCX file (word/document.xml missing)".to_string())?;
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut doc, &mut xml).map_err(|e| e.to_string())?;
    Ok(docx_xml_to_markdown(&xml))
}

pub(crate) fn pdf_text(bytes: &[u8]) -> Result<String, String> {
    let book =
        crate::pdf_text::read_pdf(bytes).map_err(|e| format!("PDF text extraction failed: {e}"))?;
    let text = crate::ebook::pdf_book_to_text(&book);
    if text.trim().is_empty() {
        return Err("Das Dokument enthält keinen extrahierbaren Text".into());
    }
    Ok(text.trim().to_owned())
}

/// Text aus einem Dokument extrahieren. Der Rückgabetext ist unverändert —
/// Kürzung auf `tts_max_chars` passiert erst beim Sprechen.
pub fn extract_document_text(path: &Path) -> Result<String, String> {
    let text = match extension_of(path).as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "tif" | "tiff" | "bmp" | "gif" => {
            return bild::extrahieren(path, &bild::BildOptionen::default());
        }
        "txt" | "md" => {
            let bytes =
                std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes))
                .to_string()
        }
        // Seitenweise, damit Kopf-/Fußzeilen und Seitenzahlen erkannt werden (lva#149).
        // Mit Schriftgröße und Lesezeichen für die Überschriften (lva#149).
        "pdf" => {
            let bytes =
                std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            return pdf_text(&bytes);
        }
        "docx" => extract_docx(path)?,
        "epub" => {
            let file = std::fs::File::open(path)
                .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
            let mut archive =
                zip::ZipArchive::new(file).map_err(|e| format!("kein EPUB (zip): {e}"))?;
            crate::ebook::epub_to_markdown(&mut archive)?
        }
        other => {
            return Err(format!(
                "Nicht unterstütztes Dokumentformat '.{other}' — unterstützt: {}",
                DOCUMENT_EXTENSIONS.join(", ")
            ))
        }
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("Das Dokument enthält keinen extrahierbaren Text".into());
    }
    Ok(trimmed.to_string())
}

/// Sichtbaren Text aus HTML ziehen — Artikel-Niveau (kein Browser-Ersatz):
/// Script/Style/Head raus, Block-Enden werden Zeilenumbrüche, Tags weg,
/// gängige Entities aufgelöst, Leerraum verdichtet.
pub fn html_to_text(html: &str) -> String {
    let no_hidden = regex::Regex::new(r"(?is)<(script|style|noscript|head|svg|nav|footer)\b.*?</(script|style|noscript|head|svg|nav|footer)>")
        .expect("static regex")
        .replace_all(html, " ");
    let with_breaks =
        regex::Regex::new(r"(?i)<(br\s*/?|/p|/div|/h[1-6]|/li|/tr|/section|/article)[^>]*>")
            .expect("static regex")
            .replace_all(&no_hidden, "\n");
    let stripped = regex::Regex::new("<[^>]+>")
        .expect("static regex")
        .replace_all(&with_breaks, " ");
    let decoded = stripped
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");
    // Leerraum verdichten: Zeilen trimmen, leere Mehrfachzeilen zusammenfassen.
    let mut out: Vec<String> = Vec::new();
    for line in decoded.lines() {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            if out.last().is_some_and(|l| !l.is_empty()) {
                out.push(String::new());
            }
        } else {
            out.push(collapsed);
        }
    }
    out.join("\n").trim().to_string()
}

/// Webseite laden und als Fließtext zurückgeben (für die KI-Zusammenfassung).
pub async fn extract_url_text(url: &str) -> Result<String, String> {
    let full_url = if url.starts_with("http://") || url.starts_with("https://") {
        url.to_string()
    } else {
        format!("https://{url}")
    };
    let client = crate::netz::proxy::client_fuer(&full_url)
        .await
        .user_agent("LocalVoiceAI/0.1 (+local reader)")
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(&full_url)
        .send()
        .await
        .map_err(|e| format!("Seite nicht erreichbar: {}", e.without_url()))?;
    if !response.status().is_success() {
        return Err(format!("Seite antwortete mit {}", response.status()));
    }
    let html = response.text().await.map_err(|e| e.to_string())?;
    let text = html_to_text(&html);
    if text.chars().count() < 200 {
        return Err(
            "Die Seite lieferte kaum lesbaren Text (evtl. JavaScript-Seite oder Paywall)".into(),
        );
    }
    Ok(text)
}

/// Beliebiges Audio/Video über ffmpeg zu Mono-WAV mit gegebener Samplerate.
pub fn decode_media_to_wav(input: &Path, out_wav: &Path, sample_rate: u32) -> Result<(), String> {
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-i",
        &input.to_string_lossy(),
        "-vn",
        "-ac",
        "1",
        "-ar",
        &sample_rate.to_string(),
        &out_wav.to_string_lossy(),
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = cmd.output().map_err(|e| {
        format!("ffmpeg nicht gefunden ({e}) — Installation z. B.: winget install ffmpeg")
    })?;
    if !output.status.success() {
        return Err(NICHT_DEKODIERT.into());
    }
    if !out_wav.exists() {
        return Err("ffmpeg lieferte keine Ausgabedatei".into());
    }
    Ok(())
}

/// Fehlertext, wenn eine Dekodierung vom Nutzer abgebrochen wurde (P8a).
pub const DECODE_CANCELLED: &str = "decode_cancelled";
/// Ohne Pfad und ohne die Ausgabe von ffmpeg (sie nennt ihn): der Text landet im Protokoll.
const NICHT_DEKODIERT: &str = "ffmpeg konnte die Datei nicht dekodieren";

/// Wie ein abbrechbarer Kindprozess endete.
#[derive(Debug, PartialEq, Eq)]
pub enum ChildEnd {
    /// Der Prozess ist von selbst zu Ende gegangen.
    Finished {
        success: bool,
        /// Die letzten Zeilen der Fehlerausgabe (hoechstens ~4 KB gelesen).
        /// Kann den Pfad der Datei enthalten: nie weitergeben oder protokollieren.
        #[cfg_attr(not(test), allow(dead_code))]
        stderr_tail: String,
    },
    /// `cancel` wurde gesetzt: der Prozess wurde beendet (nie gestartet, wenn
    /// das Flag schon vor dem Start stand).
    Cancelled,
}

/// Startet `cmd`, wartet darauf und beendet den Prozess, sobald `cancel`
/// gesetzt wird. Beenden geschieht nur ueber DIESEN Prozess (Handle, also seine
/// PID), nie ueber den Programmnamen; unter Windows haengt der Prozess dazu in
/// einem Job-Objekt (`process_guard`, KILL_ON_JOB_CLOSE): auch eventuelle
/// Kindprozesse gehen mit, nichts bleibt verwaist. `pid_out` bekommt die PID
/// (Tests, Diagnose). Stdin und Stdout sind zu; die Fehlerausgabe wird
/// nebenher gelesen (sonst blockiert ein voller Pipe-Puffer den Prozess).
pub fn run_child_cancellable(
    mut cmd: std::process::Command,
    cancel: &std::sync::atomic::AtomicBool,
    pid_out: Option<&std::sync::atomic::AtomicU32>,
) -> std::io::Result<ChildEnd> {
    use std::io::Read;
    use std::process::Stdio;
    use std::sync::atomic::Ordering;

    if cancel.load(Ordering::Acquire) {
        return Ok(ChildEnd::Cancelled);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    if let Some(out) = pid_out {
        out.store(child.id(), Ordering::Release);
    }
    // Ohne Speicherdeckel (Dekodieren braucht wenig), mit CPU-Deckel,
    // niedriger Prioritaet und KILL_ON_JOB_CLOSE.
    #[cfg(windows)]
    let _job = crate::process_guard::ProcessGuard::attach(
        &child,
        None,
        crate::process_guard::CPU_CAP_PERCENT,
    );

    let reader = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            const KEEP: usize = 4096;
            let mut tail: Vec<u8> = Vec::new();
            let mut buf = [0u8; 1024];
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                tail.extend_from_slice(&buf[..n]);
                if tail.len() > KEEP {
                    tail.drain(..tail.len() - KEEP);
                }
            }
            String::from_utf8_lossy(&tail).into_owned()
        })
    });
    let stderr_of = |reader: Option<std::thread::JoinHandle<String>>| {
        reader.and_then(|r| r.join().ok()).unwrap_or_default()
    };

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(ChildEnd::Finished {
                    success: status.success(),
                    stderr_tail: stderr_of(reader),
                });
            }
            Ok(None) => {
                if cancel.load(Ordering::Acquire) {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stderr_of(reader);
                    return Ok(ChildEnd::Cancelled);
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stderr_of(reader);
                return Err(e);
            }
        }
    }
}

/// Wie [`decode_media_to_wav`], aber abbrechbar: `cancel` beendet ffmpeg (und
/// entfernt die halbe Ausgabedatei); der Fehler ist dann [`DECODE_CANCELLED`].
pub fn decode_media_to_wav_cancellable(
    input: &Path,
    out_wav: &Path,
    sample_rate: u32,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    decode_media_range_to_wav_cancellable(input, out_wav, sample_rate, None, cancel)
}

/// Eingabeoptionen fuer einen Zeitbereich (ms): schnelles Suchen VOR `-i`
/// (bei der Neukodierung samplegenau), dann die Laenge. Leer ohne Bereich.
pub fn range_input_args(range: Option<(u64, Option<u64>)>) -> Vec<String> {
    let Some((start_ms, end_ms)) = range else {
        return Vec::new();
    };
    let secs = |ms: u64| format!("{}.{:03}", ms / 1_000, ms % 1_000);
    let mut args = vec!["-ss".to_string(), secs(start_ms)];
    // Ohne Ende kein `-t`: ffmpeg liest bis zum Dateiende (eine falsch geschaetzte
    // Dauer bei VBR darf nichts am Ende abschneiden).
    if let Some(end_ms) = end_ms {
        args.push("-t".to_string());
        args.push(secs(end_ms.saturating_sub(start_ms)));
    }
    args
}

/// Wie [`decode_media_to_wav_cancellable`], aber nur der Bereich `range`
/// (Anfang, Ende in ms) der Datei (lva#208, Abschnitte langer Hoerbuecher).
pub fn decode_media_range_to_wav_cancellable(
    input: &Path,
    out_wav: &Path,
    sample_rate: u32,
    range: Option<(u64, Option<u64>)>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(["-nostdin", "-y"]);
    cmd.args(range_input_args(range));
    cmd.args([
        "-i",
        &input.to_string_lossy(),
        "-vn",
        "-ac",
        "1",
        "-ar",
        &sample_rate.to_string(),
        &out_wav.to_string_lossy(),
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let end = run_child_cancellable(cmd, cancel, None).map_err(|e| {
        format!("ffmpeg nicht gefunden ({e}) — Installation z. B.: winget install ffmpeg")
    })?;
    match end {
        ChildEnd::Cancelled => {
            let _ = std::fs::remove_file(out_wav);
            Err(DECODE_CANCELLED.to_string())
        }
        ChildEnd::Finished { success: false, .. } => Err(NICHT_DEKODIERT.into()),
        ChildEnd::Finished { success: true, .. } => {
            if out_wav.exists() {
                Ok(())
            } else {
                Err("ffmpeg lieferte keine Ausgabedatei".into())
            }
        }
    }
}

/// Wie [`ensure_wav`] mit abbrechbarer Dekodierung (Import, P8a).
pub fn ensure_wav_cancellable(
    input: &Path,
    sample_rate: u32,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(PathBuf, Option<tempfile::TempPath>), String> {
    ensure_wav_range_cancellable(input, sample_rate, None, cancel, &std::env::temp_dir())
}

pub(crate) fn temporary_wav(dir: &Path) -> Result<tempfile::TempPath, String> {
    Ok(tempfile::Builder::new()
        .prefix("lva-media-")
        .suffix(".wav")
        .tempfile_in(dir)
        .map_err(|e| e.to_string())?
        .into_temp_path())
}

/// Wie [`ensure_wav_cancellable`], aber nur der Bereich `range` (ms) der Datei.
/// Mit Bereich wird immer dekodiert, auch eine WAV-Datei (sie muss geschnitten
/// werden); ohne Bereich verhaelt sich die Funktion wie [`ensure_wav_cancellable`].
pub fn ensure_wav_range_cancellable(
    input: &Path,
    sample_rate: u32,
    range: Option<(u64, Option<u64>)>,
    cancel: &std::sync::atomic::AtomicBool,
    dir: &Path,
) -> Result<(PathBuf, Option<tempfile::TempPath>), String> {
    if range.is_none() && extension_of(input) == "wav" {
        return Ok((input.to_path_buf(), None));
    }
    let tmp = temporary_wav(dir)?;
    decode_media_range_to_wav_cancellable(input, &tmp, sample_rate, range, cancel)?;
    Ok((tmp.to_path_buf(), Some(tmp)))
}

/// Eingabedatei als WAV bereitstellen: WAV geht direkt durch, alles andere
/// wird in eine Tempdatei dekodiert. Rückgabe: (Pfad, Option<Tempdatei zum
/// Aufräumen durch den Aufrufer über NamedTempFile-Drop>).
pub fn ensure_wav(
    input: &Path,
    sample_rate: u32,
) -> Result<(PathBuf, Option<tempfile::TempPath>), String> {
    if extension_of(input) == "wav" {
        return Ok((input.to_path_buf(), None));
    }
    let tmp = tempfile::Builder::new()
        .prefix("lva-media-")
        .suffix(".wav")
        .tempfile()
        .map_err(|e| e.to_string())?
        .into_temp_path();
    decode_media_to_wav(input, &tmp, sample_rate)?;
    Ok((tmp.to_path_buf(), Some(tmp)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_range_becomes_seek_and_length_before_the_input() {
        assert!(range_input_args(None).is_empty());
        assert_eq!(
            range_input_args(Some((1_198_000, Some(2_402_500)))),
            vec!["-ss", "1198.000", "-t", "1204.500"]
        );
        assert_eq!(
            range_input_args(Some((90, Some(100)))),
            vec!["-ss", "0.090", "-t", "0.010"]
        );
        assert_eq!(
            range_input_args(Some((1_198_000, None))),
            vec!["-ss", "1198.000"],
            "letzter Abschnitt: keine Obergrenze"
        );
    }

    #[test]
    fn plain_text_and_markdown_read_directly_with_bom_stripped() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("notiz.txt");
        std::fs::write(&p, b"\xEF\xBB\xBFHallo Dokument.\nZweite Zeile.").unwrap();
        assert_eq!(
            extract_document_text(&p).unwrap(),
            "Hallo Dokument.\nZweite Zeile."
        );
    }

    #[test]
    fn docx_body_xml_becomes_readable_paragraphs() {
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>Erster Absatz mit &amp; Zeichen.</w:t></w:r></w:p><w:p><w:r><w:t>Zweiter</w:t></w:r><w:r><w:t xml:space="preserve"> Absatz.</w:t></w:r></w:p></w:body></w:document>"#;
        assert_eq!(
            docx_xml_to_markdown(xml),
            "Erster Absatz mit & Zeichen.\n\nZweiter Absatz."
        );
    }

    #[test]
    fn docx_keeps_headings_lists_and_emphasis() {
        let xml = concat!(
            r#"<w:body><w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Das Buch</w:t></w:r></w:p>"#,
            r#"<w:p><w:pPr><w:pStyle w:val="berschrift2"/></w:pPr><w:r><w:t>Kapitel 1</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:t xml:space="preserve">Ein </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">fettes </w:t></w:r>"#,
            r#"<w:r><w:rPr><w:i/></w:rPr><w:t>Wort</w:t></w:r><w:r><w:rPr><w:b w:val="0"/></w:rPr><w:t>.</w:t></w:r></w:p>"#,
            r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>Punkt A</w:t></w:r></w:p>"#,
            r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>Punkt B</w:t></w:r></w:p>"#,
            r#"<w:p/><w:p><w:pPr><w:pStyle w:val="Heading3"/></w:pPr><w:r><w:t>Ende</w:t></w:r></w:p></w:body>"#,
        );
        assert_eq!(
            docx_xml_to_markdown(xml),
            "# Das Buch\n\n## Kapitel 1\n\nEin **fettes** *Wort*.\n\n- Punkt A\n- Punkt B\n\n### Ende"
        );
    }

    #[test]
    fn a_real_docx_zip_is_extracted() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("brief.docx");
        let file = std::fs::File::create(&p).unwrap();
        let mut z = zip::ZipWriter::new(file);
        let options: zip::write::SimpleFileOptions = Default::default();
        z.start_file("word/document.xml", options).unwrap();
        z.write_all("<w:document><w:body><w:p><w:r><w:t>Inhalt aus Word.</w:t></w:r></w:p></w:body></w:document>".as_bytes()).unwrap();
        z.finish().unwrap();
        assert_eq!(extract_document_text(&p).unwrap(), "Inhalt aus Word.");
    }

    #[test]
    fn html_becomes_readable_prose_without_script_noise() {
        let html = r#"<html><head><title>x</title><style>p{color:red}</style></head>
<body><script>var a=1;</script><h1>Überschrift</h1><p>Erster &amp; wichtigster Absatz.</p>
<div>Zweiter&nbsp;Absatz.</div><footer>Impressum</footer></body></html>"#;
        let text = html_to_text(html);
        assert!(text.contains("Überschrift"));
        assert!(text.contains("Erster & wichtigster Absatz."));
        assert!(text.contains("Zweiter Absatz."));
        assert!(
            !text.contains("var a"),
            "Script-Inhalt darf nicht auftauchen"
        );
        assert!(!text.contains("color:red"));
        assert!(!text.contains("Impressum"), "Footer wird entfernt");
    }

    #[test]
    fn unsupported_and_empty_documents_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("x.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        assert!(extract_document_text(&exe)
            .unwrap_err()
            .contains("txt, md, pdf, docx"));
        let empty = dir.path().join("leer.txt");
        std::fs::write(&empty, b"   \n").unwrap();
        assert!(extract_document_text(&empty).is_err());
    }

    /// Braucht ein installiertes ffmpeg; ohne wird übersprungen (lokal ist es
    /// vorhanden, der Test deckt den echten Dekodierpfad ab).
    #[test]
    fn media_files_decode_to_mono_16k_wav_via_ffmpeg() {
        if std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_err()
        {
            eprintln!("ffmpeg fehlt — Test übersprungen");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        // 1 s 440-Hz-Ton als WAV schreiben, per ffmpeg nach mp3, dann zurück.
        let src = dir.path().join("ton.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&src, spec).unwrap();
        for i in 0..44_100u32 {
            w.write_sample(((i as f32 * 0.0627).sin() * 12000.0) as i16)
                .unwrap();
        }
        w.finalize().unwrap();
        let mp3 = dir.path().join("ton.mp3");
        decode_media_to_wav(&src, &dir.path().join("umweg.wav"), 44_100).unwrap();
        assert!(std::process::Command::new("ffmpeg")
            .args(["-y", "-i", &src.to_string_lossy(), &mp3.to_string_lossy()])
            .output()
            .unwrap()
            .status
            .success());

        let (wav_path, _guard) = ensure_wav(&mp3, 16_000).unwrap();
        let reader = hound::WavReader::open(&wav_path).unwrap();
        assert_eq!(reader.spec().sample_rate, 16_000);
        assert_eq!(reader.spec().channels, 1);
        let secs = reader.duration() as f32 / 16_000.0;
        assert!((secs - 1.0).abs() < 0.15, "Dauer blieb ~1 s, war {secs}");
    }

    // ---- P8a: abbrechbare Kindprozesse ---------------------------------------

    #[cfg(windows)]
    fn process_alive(pid: u32) -> bool {
        crate::prozessliste::pid_alive(pid)
    }

    #[cfg(windows)]
    fn ping_seconds(n: u32) -> std::process::Command {
        // Ein einzelner Prozess (kein cmd davor), der ~n Sekunden laeuft.
        let mut cmd = std::process::Command::new("ping");
        cmd.args(["-n", &n.to_string(), "127.0.0.1"]);
        cmd
    }

    #[cfg(windows)]
    #[test]
    fn a_stopped_child_is_killed_by_its_pid_and_does_not_linger() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
        use std::sync::Arc;
        let cancel = Arc::new(AtomicBool::new(false));
        let pid = Arc::new(AtomicU32::new(0));
        let stopper = {
            let (cancel, pid) = (Arc::clone(&cancel), Arc::clone(&pid));
            std::thread::spawn(move || {
                while pid.load(Ordering::Acquire) == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                std::thread::sleep(std::time::Duration::from_millis(300));
                cancel.store(true, Ordering::Release);
            })
        };
        let started = std::time::Instant::now();
        let end = run_child_cancellable(ping_seconds(60), &cancel, Some(&pid)).unwrap();
        stopper.join().unwrap();
        assert_eq!(end, ChildEnd::Cancelled);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "kein Warten auf das natuerliche Ende (60 s)"
        );
        let pid = pid.load(Ordering::Acquire);
        assert_ne!(pid, 0);
        assert!(!process_alive(pid), "der Prozess {pid} ist beendet");
    }

    #[cfg(windows)]
    #[test]
    fn a_cancel_flag_set_before_the_start_never_spawns_anything() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
        let cancel = AtomicBool::new(true);
        let pid = AtomicU32::new(0);
        let end = run_child_cancellable(ping_seconds(60), &cancel, Some(&pid)).unwrap();
        assert_eq!(end, ChildEnd::Cancelled);
        assert_eq!(pid.load(Ordering::Acquire), 0, "kein Prozess gestartet");
    }

    #[cfg(windows)]
    #[test]
    fn a_child_that_ends_on_its_own_reports_success_and_the_stderr_tail() {
        use std::sync::atomic::AtomicBool;
        let cancel = AtomicBool::new(false);
        assert_eq!(
            run_child_cancellable(ping_seconds(1), &cancel, None).unwrap(),
            ChildEnd::Finished {
                success: true,
                stderr_tail: String::new()
            }
        );
        let mut failing = std::process::Command::new("cmd");
        failing.args(["/C", "echo boom 1>&2 & exit 3"]);
        match run_child_cancellable(failing, &cancel, None).unwrap() {
            ChildEnd::Finished {
                success,
                stderr_tail,
            } => {
                assert!(!success);
                assert!(stderr_tail.contains("boom"), "{stderr_tail:?}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_missing_program_is_an_error_not_a_hang() {
        use std::sync::atomic::AtomicBool;
        let cancel = AtomicBool::new(false);
        let cmd = std::process::Command::new("lva-programm-gibt-es-nicht");
        assert!(run_child_cancellable(cmd, &cancel, None).is_err());
    }

    /// Mit echtem ffmpeg: ohne Abbruch dekodiert es wie bisher, mit gesetztem
    /// Abbruch wird nichts gestartet und keine Datei hinterlassen.
    #[test]
    fn the_cancellable_decode_matches_the_plain_one_and_leaves_nothing_when_cancelled() {
        use std::sync::atomic::AtomicBool;
        if std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_err()
        {
            eprintln!("ffmpeg fehlt — Test uebersprungen");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("ton.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&src, spec).unwrap();
        for i in 0..44_100u32 {
            w.write_sample(((i as f32 * 0.0627).sin() * 12000.0) as i16)
                .unwrap();
        }
        w.finalize().unwrap();

        let out = dir.path().join("out.wav");
        let go = AtomicBool::new(false);
        decode_media_to_wav_cancellable(&src, &out, 16_000, &go).unwrap();
        let reader = hound::WavReader::open(&out).unwrap();
        assert_eq!(reader.spec().sample_rate, 16_000);
        assert!((reader.duration() as f32 / 16_000.0 - 1.0).abs() < 0.15);

        let meeting = dir.path().join("meeting");
        std::fs::create_dir(&meeting).unwrap();
        let (decoded, guard) =
            ensure_wav_range_cancellable(&src, 16_000, Some((0, Some(500))), &go, &meeting)
                .unwrap();
        assert_eq!(decoded.parent(), Some(meeting.as_path()));
        assert!(hound::WavReader::open(&decoded).unwrap().duration() > 0);
        drop(guard);
        assert!(!decoded.exists());
        assert!(src.exists());

        let out2 = dir.path().join("out2.wav");
        let stop = AtomicBool::new(true);
        assert_eq!(
            decode_media_to_wav_cancellable(&src, &out2, 16_000, &stop),
            Err(DECODE_CANCELLED.to_string())
        );
        assert!(!out2.exists(), "keine halbe Datei");
        // Ein Nicht-Audio-Eingang scheitert mit dem ffmpeg-Text, nicht mit Abbruch.
        let junk = dir.path().join("kaputt.mp3");
        std::fs::write(&junk, b"das ist kein Audio").unwrap();
        let err = decode_media_to_wav_cancellable(&junk, &dir.path().join("x.wav"), 16_000, &go)
            .unwrap_err();
        assert!(err.contains("nicht dekodieren"), "{err}");
        // Der Text landet im Protokoll: kein Name, kein Ordner, keine Ausgabe von ffmpeg.
        assert!(!err.contains("kaputt"), "{err}");
        assert!(!err.contains(dir.path().to_str().unwrap()), "{err}");
        let err = decode_media_to_wav(&junk, &dir.path().join("y.wav"), 16_000).unwrap_err();
        assert!(!err.contains("kaputt"), "{err}");
    }
}
