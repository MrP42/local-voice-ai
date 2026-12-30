//! K3 (lva#1344): fertiger Text (TXT, MD, DOCX, Zwischenablage) als Transkript.
//!
//! Text hat keine Zeiten. Es wird keine erfunden: jedes Segment steht auf 0/0, und
//! [`zeitlos`] sagt der Ausgabe, dass sie dann keine Zeitmarken schreibt.
//! Zeilen der Form „Name: …“ gelten als Sprecherbeitraege.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

use super::store::StoredSegment;

/// Textdateien, die ohne Transkription zu einem Gespraech werden.
pub const TEXT_EXTENSIONS: [&str; 3] = ["txt", "md", "docx"];
/// Groesste Datei und groesster ausgepackter Dokumenttext.
const MAX_BYTES: u64 = 32 * 1024 * 1024;
/// Laengster Text (rund 60 Stunden gesprochene Sprache).
pub const MAX_CHARS: usize = 4_000_000;
const MAX_NAME_CHARS: usize = 60;
const MAX_NAME_WORDS: usize = 5;

pub fn is_text(path: &Path) -> bool {
    extension(path).is_some_and(|e| TEXT_EXTENSIONS.contains(&e.as_str()))
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
}

/// Ein Transkript ohne jede Zeitangabe (aus Text).
pub fn zeitlos(segments: &[StoredSegment]) -> bool {
    !segments.is_empty() && segments.iter().all(|s| s.start_ms == 0 && s.end_ms == 0)
}

/// Transkript aus Text: Segmente und die Namen der Sprecher ab Nummer 1.
#[derive(Debug)]
pub struct TextTranscript {
    pub segments: Vec<StoredSegment>,
    pub speakers: Vec<String>,
}

fn bounded(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "text_unreadable")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("text_too_long".into());
    }
    Ok(bytes)
}

/// UTF-8 und UTF-16 mit BOM; alles andere gilt als Windows-1252 (alte Editoren).
fn decode(bytes: &[u8]) -> String {
    let utf16 = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|b| unit([b[0], b[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, ..] => utf16(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => utf16(u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => bytes.iter().map(|b| windows_1252(*b)).collect(),
        },
    }
}

fn windows_1252(byte: u8) -> char {
    match byte {
        0x80 => '€',
        0x82 => '‚',
        0x84 => '„',
        0x85 => '…',
        0x91 => '‘',
        0x92 => '’',
        0x93 => '“',
        0x94 => '”',
        0x95 => '•',
        0x96 => '–',
        0x97 => '—',
        0x8A => 'Š',
        0x8C => 'Œ',
        0x8E => 'Ž',
        0x9A => 'š',
        0x9C => 'œ',
        0x9E => 'ž',
        other => char::from(other),
    }
}

/// Text einer Datei. Fehler: `text_unreadable`, `text_too_long`, `text_empty`.
pub fn read_file(path: &Path) -> Result<TextTranscript, String> {
    // Schutz wie bei Aufnahmen: kein Netzpfad, keine Verknuepfung, kein Abruf aus der Cloud.
    let _sperre = crate::ablage::eintrag::abruf_sperren();
    if _sperre.fehlt() {
        return Err("text_unreadable".into());
    }
    let file = super::aufnahmequellen::text_oeffnen(path).map_err(|_| "text_unreadable")?;
    let ext = extension(path).unwrap_or_default();
    let text = if ext == "docx" {
        let mut archive = zip::ZipArchive::new(file).map_err(|_| "text_unreadable")?;
        let part = archive
            .by_name("word/document.xml")
            .map_err(|_| "text_unreadable")?;
        crate::media::docx_xml_to_markdown(&String::from_utf8_lossy(&bounded(part)?))
    } else {
        decode(&bounded(file)?)
    };
    // Dokumenttext kommt als Markdown an; im Transkript steht lesbarer Text.
    parse(&if ext == "txt" { text } else { plain(&text) })
}

/// Entfernt Ueberschriftenzeichen und Fettdruck, sonst nichts.
fn plain(markdown: &str) -> String {
    markdown
        .lines()
        .map(|line| {
            let rest = line.trim_start_matches('#');
            let line = if rest.len() < line.len() && rest.starts_with(' ') {
                rest.trim_start()
            } else {
                line
            };
            line.replace("**", "")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// „Name: Beitrag“, der Beitrag darf auch erst in der naechsten Zeile beginnen.
/// Kein Name: Uhrzeiten, Adressen (`https://`), Aufzaehlungen, ganze Saetze.
fn turn(line: &str) -> Option<(&str, &str)> {
    static NAME: OnceLock<Regex> = OnceLock::new();
    let (name, rest) = line.split_once(':')?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let name = name.trim();
    let valid = name.chars().count() <= MAX_NAME_CHARS
        && name.split_whitespace().count() <= MAX_NAME_WORDS
        && NAME
            .get_or_init(|| {
                Regex::new(r"^\p{L}[\p{L}\p{M}\p{N} .,'’()/&_-]*$").expect("static regex")
            })
            .is_match(name);
    valid.then(|| (name, rest.trim()))
}

/// Sind die „Name:“-Zeilen ein Gespraech? Ja, wenn ein Name wiederkehrt oder wenn
/// mindestens zwei Namen die meisten Zeilen tragen. Ein einzelnes „Hinweis: …“ nicht.
fn is_dialogue(lines: &[&str]) -> bool {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for (name, _) in lines.iter().filter_map(|l| turn(l)) {
        *counts.entry(name).or_default() += 1;
    }
    let turns: usize = counts.values().sum();
    counts.values().any(|n| *n > 1) || (counts.len() > 1 && turns * 2 >= lines.len())
}

/// Text zu Segmenten. Fehler: `text_too_long`, `text_empty`.
pub fn parse(text: &str) -> Result<TextTranscript, String> {
    if text.chars().count() > MAX_CHARS {
        return Err("text_too_long".into());
    }
    let filled: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if filled.is_empty() {
        return Err("text_empty".into());
    }
    let dialogue = is_dialogue(&filled);
    let mut speakers: Vec<String> = Vec::new();
    // (Sprecher, Zeilen) je Abschnitt; eine Leerzeile beginnt einen neuen.
    let mut parts: Vec<(Option<u32>, Vec<&str>)> = Vec::new();
    let mut current: Option<u32> = None;
    let mut open = false;
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            // Nach „Name:“ allein in der Zeile folgt der Beitrag noch.
            open = open && parts.last().is_some_and(|(_, lines)| lines.is_empty());
            continue;
        }
        if let Some((name, rest)) = turn(line).filter(|_| dialogue) {
            let index = speakers.iter().position(|s| s == name).unwrap_or_else(|| {
                speakers.push(name.to_string());
                speakers.len() - 1
            });
            current = Some(index as u32 + 1);
            parts.push((
                current,
                Some(rest).filter(|r| !r.is_empty()).into_iter().collect(),
            ));
            open = true;
        } else if open {
            if let Some((_, lines)) = parts.last_mut() {
                lines.push(line);
            }
        } else {
            parts.push((current, vec![line]));
            open = true;
        }
    }
    let segments: Vec<StoredSegment> = parts
        .into_iter()
        .filter(|(_, lines)| !lines.is_empty())
        .enumerate()
        .map(|(i, (speaker_index, lines))| StoredSegment {
            segment_index: i as u32,
            text: lines.join(" "),
            start_ms: 0,
            end_ms: 0,
            channel: 2,
            speaker_index,
            words: None,
        })
        .collect();
    if segments.is_empty() {
        return Err("text_empty".into());
    }
    Ok(TextTranscript { segments, speakers })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn shape(t: &TextTranscript) -> Vec<(Option<u32>, &str)> {
        t.segments
            .iter()
            .map(|s| (s.speaker_index, s.text.as_str()))
            .collect()
    }

    #[test]
    fn named_lines_become_speakers_without_invented_times() {
        let t = parse(
            "Anna Muster: Guten Morgen.\nWeiter im Text.\nBernd: Hallo.\n\nAnna Muster:\nDanke.",
        )
        .unwrap();
        assert_eq!(t.speakers, ["Anna Muster", "Bernd"]);
        assert_eq!(
            shape(&t),
            [
                (Some(1), "Guten Morgen. Weiter im Text."),
                (Some(2), "Hallo."),
                (Some(1), "Danke."),
            ]
        );
        assert!(zeitlos(&t.segments));
    }

    #[test]
    fn plain_paragraphs_stay_one_unnamed_speaker() {
        let t = parse(
            "Beginn um 10:30 Uhr.\nHinweis: Der Raum ist offen.\n\nSiehe https://example.org dazu.",
        )
        .unwrap();
        assert!(t.speakers.is_empty());
        assert_eq!(
            shape(&t),
            [
                (None, "Beginn um 10:30 Uhr. Hinweis: Der Raum ist offen."),
                (None, "Siehe https://example.org dazu."),
            ]
        );
    }

    #[test]
    fn empty_and_oversized_text_are_refused() {
        assert_eq!(parse(" \n\t\n").unwrap_err(), "text_empty");
        assert_eq!(
            parse(&"a".repeat(MAX_CHARS + 1)).unwrap_err(),
            "text_too_long"
        );
    }

    #[test]
    fn files_in_utf8_utf16_and_windows_1252() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("Notiz.TXT");
        assert!(is_text(&p) && !is_text(Path::new("txt")) && !is_text(Path::new("a.pdf")));
        let utf16: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("Größe – gut".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        for bytes in [
            "\u{feff}Größe – gut".as_bytes().to_vec(),
            utf16,
            b"Gr\xF6\xDFe \x96 gut".to_vec(),
        ] {
            std::fs::write(&p, bytes).unwrap();
            assert_eq!(read_file(&p).unwrap().segments[0].text, "Größe – gut");
        }
        assert_eq!(
            read_file(&dir.path().join("fehlt.txt")).unwrap_err(),
            "text_unreadable"
        );
        // Ein Pfad ins Netz und eine Verknuepfung werden gar nicht erst geoeffnet.
        assert_eq!(
            read_file(Path::new(r"\\server\freigabe\a.txt")).unwrap_err(),
            "text_unreadable"
        );
        #[cfg(unix)]
        {
            let link = dir.path().join("link.txt");
            std::os::unix::fs::symlink(&p, &link).unwrap();
            assert_eq!(read_file(&link).unwrap_err(), "text_unreadable");
            let ordner = dir.path().join("ordner");
            std::os::unix::fs::symlink(dir.path(), &ordner).unwrap();
            let ueber = ordner.join(p.file_name().unwrap());
            assert_eq!(read_file(&ueber).unwrap_err(), "text_unreadable");
        }
    }

    #[test]
    fn docx_and_markdown_become_readable_text() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.docx");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        zip.start_file(
            "word/document.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(
            "<w:document><w:body><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Anna:</w:t></w:r><w:r><w:t xml:space=\"preserve\"> Hallo.</w:t></w:r></w:p><w:p><w:r><w:t>Bernd: Ja.</w:t></w:r></w:p></w:body></w:document>"
                .as_bytes(),
        )
        .unwrap();
        zip.finish().unwrap();
        let t = read_file(&p).unwrap();
        assert_eq!(t.speakers, ["Anna", "Bernd"]);
        assert_eq!(shape(&t), [(Some(1), "Hallo."), (Some(2), "Ja.")]);

        let md = dir.path().join("a.md");
        std::fs::write(&md, "# Termin\n\nEin **wichtiger** Satz.").unwrap();
        let t = read_file(&md).unwrap();
        assert_eq!(shape(&t), [(None, "Termin"), (None, "Ein wichtiger Satz.")]);
        std::fs::write(&p, b"kein zip").unwrap();
        assert_eq!(read_file(&p).unwrap_err(), "text_unreadable");
    }
}
