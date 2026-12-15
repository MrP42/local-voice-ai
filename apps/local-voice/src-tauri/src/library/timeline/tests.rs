use super::*;

pub(crate) fn round_trip_tts(text: &str, spoken: &[String], times: Vec<[u64; 2]>) -> Vec<[u64; 2]> {
    let dir = tempfile::tempdir().unwrap();
    let key = key("book_1", "ed_1", &[]).unwrap();
    let entries = tts_rows(text, spoken, &times).unwrap();
    store_source(dir.path(), key.clone(), "page_1", text, entries, times).unwrap();
    read_tts_prefix(dir.path(), &key, "page_1", text, spoken).unwrap()
}

#[test]
fn sentence_boundaries_follow_words_across_long_pauses() {
    use crate::managers::transcription::WordTime;
    let text = "Hallo. Welt.";
    let mut s = segment(text, 0, 10_000);
    s.words = Some(vec![
        WordTime {
            text: "Hallo".into(),
            start_ms: 400,
            end_ms: 900,
        },
        WordTime {
            text: "Welt".into(),
            start_ms: 9000,
            end_ms: 9800,
        },
    ]);
    let rows = transcript(text, 0, &[s]).unwrap();
    assert_eq!((rows[0].start_ms, rows[0].end_ms), (400, 900));
    assert_eq!((rows[1].start_ms, rows[1].end_ms), (9000, 9800));
}

#[test]
fn pdf_marks_keep_original_utf16_offsets() {
    let text = "🌙 {{S. 12}} Hallo.{{S.3}} Welt.";
    let rows = tts_rows(
        text,
        &["Hallo.".into(), "Welt.".into()],
        &[[0, 500_000], [500_000, 900_000]],
    )
    .unwrap();
    assert_eq!((rows[0].text_start, rows[0].text_end), (13, 19));
    assert_eq!(rows[1].text_start, units(text) - 5);
}

#[test]
fn bracket_tags_in_page_and_synthesis_keep_offsets() {
    // Seite deutsch beschriftet, Synthese englisch kanonisiert oder ohne Tag
    // (Piper): die Zeitleiste entsteht trotzdem, Offsets bleiben UTF-16-treu.
    let text = "[Kurze Pause] Hallo 🌙. [Entspannt]Welt.";
    for spoken in [
        [
            "[short pause] Hallo 🌙.".to_string(),
            "[relaxed]Welt.".to_string(),
        ],
        ["Hallo 🌙.".to_string(), "Welt.".to_string()],
    ] {
        let rows = tts_rows(text, &spoken, &[[0, 500_000], [500_000, 900_000]]).unwrap();
        assert_eq!(rows.len(), 2);
        let hallo = text.encode_utf16().count() as u32
            - "Hallo 🌙. [Entspannt]Welt.".encode_utf16().count() as u32;
        assert_eq!(rows[0].text_start, hallo);
        assert_eq!(rows[1].text_end, units(text));
        assert_eq!(rows[1].text_start, units(text) - units("Welt."));
    }
}

#[test]
fn tag_after_the_last_word_stays_with_the_next_sentence() {
    let text = "Ein langer erster Satz[Kurze Pause]. Danach folgt der zweite Satz.";
    let spoken = [
        "Ein langer erster Satz[short pause].".to_string(),
        "Danach folgt der zweite Satz.".to_string(),
    ];
    let rows = tts_rows(text, &spoken, &[[0, 500_000], [500_000, 900_000]]).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].text_start, 0);
    assert_eq!(rows[0].text_end, units("Ein langer erster Satz"));
    assert_eq!(
        rows[1].text_start,
        units("Ein langer erster Satz[Kurze Pause]. ")
    );
    assert_eq!(rows[1].text_end, units(text));
}

fn segment(text: &str, start_ms: u64, end_ms: u64) -> TimedSegment {
    TimedSegment {
        text: text.into(),
        start_ms,
        end_ms,
        words: None,
    }
}

#[test]
fn transcript_without_epub_uses_segment_times_and_utf16() {
    let text = "# 🌙\n\nEine kleine Wolke fliegt. Dann regnet es. Es klart auf!";
    let segments = [
        segment("Eine kleine", 125, 700),
        segment("Wolke fliegt.", 750, 1250),
        segment("Dann regnet es. Es klart auf!", 2010, 4910),
    ];
    let rows = transcript(text, 6, &segments).unwrap();
    let result = rows;
    assert_eq!(result.len(), 3);
    assert_eq!((result[0].text_start, result[0].text_end), (6, 31));
    assert_eq!((result[0].start_ms, result[0].end_ms), (125, 1250));
    assert_eq!(result[1].start_ms, 2010);
    assert_eq!(result[2].end_ms, 4910);
    assert!(valid(&result, text));
}

#[test]
fn fuzzy_alignment_keeps_at_least_95_percent_with_gaps() {
    let mut original = String::from("# Testkapitel\n\n");
    let mut spoken = String::new();
    let mut segments = vec![];
    let mut expected = vec![];
    for i in 0..100 {
        if i == 34 {
            original.push_str("Eine zusätzliche Zeile im Buch.\n\n");
        }
        let line = format!("Auf Insel {i} steht ein kleines Windrad.");
        let start = original.encode_utf16().count() as u32;
        original.push_str(&line);
        expected.push((start, original.encode_utf16().count() as u32, i * 2000));
        original.push(' ');
        if i == 41 || i == 87 {
            continue;
        }
        if i == 52 {
            segments.push(segment("Nur im Ton hörbar.", i * 2000 - 750, i * 2000 - 50));
            spoken.push_str("Nur im Ton hörbar. ");
        }
        let heard = if i % 3 == 0 {
            line.replace("kleines", "kleine")
        } else {
            line
        };
        spoken.push_str(&heard);
        spoken.push(' ');
        segments.push(segment(&heard, i * 2000, i * 2000 + 1000));
    }
    let rows = transcript(&spoken, 0, &segments).unwrap();
    let aligned = align(&spoken, &rows, &original);
    assert!(valid(&aligned, &original));
    let hits = aligned
        .iter()
        .filter(|r| expected.contains(&(r.text_start, r.text_end, r.start_ms)))
        .count();
    assert!(hits >= 95, "{hits}/100");
    assert_eq!(hits, 98, "beide ausgelassenen Sätze bleiben Lücken");
}

#[test]
fn corrupt_or_stale_cache_is_rebuilt_from_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("timeline.json");
    let text = "Das erste Testsignal.";
    let rows = transcript(text, 0, &[segment(text, 40, 1000)]).unwrap();
    let load = |original: Option<&str>| {
        cached(
            &path,
            "page_1",
            text,
            &rows,
            true,
            original.map(|s| ("page_2", s)),
        )
        .unwrap()
        .entries
    };
    assert!(!path.exists());
    assert_eq!(load(None), rows);
    std::fs::write(&path, "{").unwrap();
    assert_eq!(load(None), rows);
    std::fs::File::create(&path)
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    assert_eq!(load(None), rows);
    let mut stored: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(stored["version"], VERSION);
    stored["entries"][0]["end_ms"] = 42.into();
    std::fs::write(&path, stored.to_string()).unwrap();
    assert_eq!(load(None), rows);
    assert_eq!(
        load(Some("# Neu\n\nDas erste Testsignal."))[0].text_start,
        7
    );
    assert!(!std::fs::read_to_string(path)
        .unwrap()
        .contains("Testsignal"));
}

#[test]
fn rejects_unrelated_pages_and_invalid_offsets() {
    assert!(transcript("Eins.", 0, &[segment("Fremde Seite.", 0, 1000)]).is_err());
    assert!(transcript("Eins.", 0, &[segment("Eins.", 900, 2)]).is_err());
    assert!(transcript("🌙 Eins.", 1, &[segment("Eins.", 0, 42)]).is_err());
    let rows = transcript("🌙 Eins.", 0, &[segment("🌙 Eins.", 0, 42)]).unwrap();
    assert!(!valid(
        &[TimelineEntry {
            text_start: 1,
            ..rows[0].clone()
        }],
        "🌙 Eins."
    ));
}

#[test]
fn tts_uses_audio_samples_across_sentences_including_pauses() {
    use crate::managers::tts::{
        providers::{wav::wav_from_pcm, AudioEncoding},
        timing::sentence_timing,
    };
    let wav = wav_from_pcm(AudioEncoding::Pcm16Le, 24_000, 1, &vec![1; 24_036]).unwrap();
    let pause = wav_from_pcm(AudioEncoding::Pcm16Le, 24_000, 1, &vec![0; 19_200]).unwrap();
    let timing = sentence_timing([wav.as_slice(), pause.as_slice()]);
    let text = "Eine synthetische Testzeile. ".repeat(1000);
    let sentences = vec!["Eine synthetische Testzeile.".to_string(); 1000];
    let mut times = crate::managers::tts::timing::BookTiming::default();
    for i in 0..1000 {
        times.record(i, &timing);
    }
    let rows = tts_rows(&text, &sentences, &times.times_us).unwrap();
    assert_eq!(rows.len(), 1000);
    for (i, row) in rows.iter().enumerate() {
        let expected = i as u64 * 900_750 / 1000;
        assert!(row.start_ms.abs_diff(expected) <= 300);
    }
    assert_eq!(rows.last().unwrap().end_ms, 900_750);
}

#[test]
fn legacy_transcript_keeps_paragraph_anchors_and_title_offset() {
    let text = "# A\n\nGuten Morgen!\n\nEin neuer Tag.";
    let sync = [
        super::super::SyncPoint {
            chars: 5,
            ms: 310.0,
        },
        super::super::SyncPoint {
            chars: 20,
            ms: 2570.0,
        },
    ];
    let rows = legacy(text, &sync, 4000).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].start_ms, rows[0].text_start), (310, 5));
    assert_eq!((rows[1].start_ms, rows[1].end_ms), (2570, 4000));
    assert!(legacy(text, &sync, 1500).is_err());
}

#[test]
fn joined_transcript_recovers_and_appends_without_speaking_headings() {
    use super::super::{import_tracks_core, write_book, SyncPoint, TextVersion};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("book_1");
    let audio = root.path().join("test.mp3");
    std::fs::write(&audio, b"synthetic").unwrap();
    let mut book = LibraryBook {
        id: "book_1".into(),
        ..Default::default()
    };
    write_book(&dir, &book).unwrap();
    book = import_tracks_core(root.path(), &book.id, &[audio], false).unwrap();
    let edition = editions::primary_id(&book).unwrap().to_owned();
    book.text = Some(TextVersion {
        page_id: "page_1".into(),
        origin: "transcript".into(),
        source_name: None,
    });
    // joinTranscripts setzt die Stützpunkte erst hinter die Überschriften.
    let text =
        "# Buch\n\n## Teil 1\n\nErster Absatz.\n\nZweiter Absatz.\n\n## Teil 🌙\n\nDritter Absatz.";
    let point = |word, ms| SyncPoint {
        chars: units(text.split_once(word).unwrap().0),
        ms,
    };
    let a = book.audio.as_mut().unwrap();
    a.transcript_page_id = Some("page_1".into());
    a.duration_ms = Some(12000.0);
    a.sync = vec![
        point("Erster", 0.0),
        point("Zweiter", 4000.0),
        point("Dritter", 10500.0),
    ];
    let path = source_path(&dir, &key(&book.id, &edition, &a.sync).unwrap());
    write_book(&dir, &book).unwrap();
    let load = |body: &str| {
        load_in(
            root.path(),
            "book_1",
            &edition,
            |_, _| Ok(Some(body.into())),
            |_| None,
        )
        .unwrap()
        .unwrap()
        .entries
    };
    let rows = load(text);
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[1].text_end,
        units(text.split_once("\n\n## Teil 🌙").unwrap().0)
    );
    assert_eq!((rows[2].chapter, rows[2].sentence), (1, 0));
    assert_eq!(
        (rows[2].text_start, rows[2].start_ms),
        (point("Dritter", 0.0).chars, 10500)
    );
    std::fs::write(&path, "{").unwrap();
    assert_eq!(load(text), rows);
    std::fs::write(&path, "{").unwrap();
    let expanded = format!("{text}\n\nVierter Absatz.");
    let a = book.audio.as_mut().unwrap();
    a.sync.push(SyncPoint {
        chars: units(text) + 2,
        ms: 12000.0,
    });
    a.duration_ms = Some(14000.0);
    adopt_in(
        root.path(),
        &book,
        &[segment("Vierter Absatz.", 12000, 13500)],
        |_, _| Ok(Some(expanded.clone())),
    )
    .unwrap();
    write_book(&dir, &book).unwrap();
    let appended = load(&expanded);
    assert_eq!(&appended[..3], rows.as_slice());
    assert_eq!((appended[3].chapter, appended[3].sentence), (1, 1));
    assert_eq!((appended[3].start_ms, appended[3].end_ms), (12000, 13500));
}

#[test]
fn edition_files_are_separate_and_book_ids_are_checked() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("book_1");
    let book = LibraryBook {
        id: "book_1".into(),
        ..Default::default()
    };
    super::super::write_book(&dir, &book).unwrap();
    assert!(book_in(root.path(), "book_1").is_ok());
    assert!(book_in(root.path(), "../book_1").is_err());
    let source_for = |edition, sync| source_path(&dir, &key("book_1", edition, sync).unwrap());
    let sync = [super::super::SyncPoint {
        chars: 5,
        ms: 310.0,
    }];
    assert_ne!(source_for("ed_A", &sync), source_for("ed_a", &sync));
    assert_ne!(source_for("ed_A", &sync), source_for("ed_A", &[]));
    assert_ne!(
        key("book_1", "ed_2", &[]).unwrap(),
        key("book_2", "ed_2", &[]).unwrap()
    );
}

#[test]
fn tts_export_respects_silence_between_paragraphs() {
    let lines = ["Die Lampe leuchtet.".into(), "Das Fenster klirrt.".into()];
    let rows = tts_rows(
        "Die Lampe leuchtet.\n\nDas Fenster klirrt.",
        &lines,
        &[[0, 800_000], [1_250_000, 2_050_000]],
    )
    .unwrap();
    assert_eq!((rows[0].end_ms, rows[1].start_ms), (800, 1250));
}

#[test]
fn tts_offsets_include_silent_speaker_markers_and_markdown() {
    let rows = tts_rows(
        "# Start\n\n<Mira> **Hallo**!",
        &["Start.".into(), "Hallo!".into()],
        &[[0, 900_000], [900_000, 1_300_000]],
    )
    .unwrap();
    assert_eq!((rows[1].text_start, rows[1].text_end), (18, 26));
}

#[test]
fn import_both_orders_repair_timing_and_bind_the_fallback_page() {
    use super::super::{import_tracks_core, write_book, SyncPoint, TextVersion};
    for epub_first in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("book_1");
        let audio = root.path().join("test.mp3");
        std::fs::write(&audio, b"synthetic").unwrap();
        let document = TextVersion {
            page_id: "page_1".into(),
            origin: "document".into(),
            source_name: None,
        };
        let mut book = LibraryBook {
            id: "book_1".into(),
            title: "Test".into(),
            text: epub_first.then(|| document.clone()),
            ..Default::default()
        };
        write_book(&dir, &book).unwrap();
        book = import_tracks_core(root.path(), &book.id, &[audio], false).unwrap();
        let edition = editions::primary_id(&book).unwrap().to_owned();
        let load = |original: &str, body: &str| {
            load_in(
                root.path(),
                "book_1",
                &edition,
                |_, id| match id {
                    "page_1" => Ok(Some(original.to_owned())),
                    "page_2" => Ok(Some(body.to_owned())),
                    _ => panic!("unberechtigter Seitenzugriff"),
                },
                |_| panic!("kein TTS bei importiertem Ton"),
            )
        };
        let text = "Ein Testsignal erklingt.";
        if epub_first {
            assert!(load(text, text).unwrap().is_none());
        } else {
            book.text = Some(TextVersion {
                page_id: "page_2".into(),
                origin: "transcript".into(),
                source_name: None,
            });
        }
        let a = book.audio.as_mut().unwrap();
        a.transcript_page_id = Some("page_2".into());
        a.duration_ms = Some(2500.0);
        a.sync = vec![SyncPoint {
            chars: 0,
            ms: 310.0,
        }];
        let path = source_path(&dir, &key(&book.id, &edition, &a.sync).unwrap());
        adopt_in(root.path(), &book, &[segment(text, 310, 1200)], |_, _| {
            Ok(Some(text.into()))
        })
        .unwrap();
        write_book(&dir, &book).unwrap();
        if !epub_first {
            let plain = load("", text).unwrap().unwrap();
            assert!(plain.fallback && plain.page_id == "page_2");
            book.text = Some(document);
            write_book(&dir, &book).unwrap();
        }
        let aligned = load("# A\n\nEin Testsignal erklingt.", text)
            .unwrap()
            .unwrap();
        assert!(!aligned.fallback && aligned.page_id == "page_1");
        assert_eq!(aligned.entries[0].text_start, 5);
        assert_eq!(aligned.entries[0].end_ms, 1200);
        for _ in 0..2 {
            let fallback = load("Fremd.", text).unwrap().unwrap();
            assert!(fallback.fallback && fallback.page_id == "page_2");
            assert_eq!(fallback.entries[0].text_start, 0);
        }
        let mut forged: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        forged["page_id"] = "page_3".into();
        write(&path, &forged).unwrap();
        let repaired = load("", text).unwrap().unwrap();
        assert_eq!(repaired.page_id, "page_2");
        assert_eq!(repaired.entries[0].end_ms, 2500);
        std::fs::write(&path, "{").unwrap();
        assert_eq!(load("", text).unwrap().unwrap(), repaired);
        assert!(serde_json::from_slice::<Source>(&std::fs::read(&path).unwrap()).is_ok());
        std::fs::write(&path, "{").unwrap();
        let expanded = format!("{text}\n\nNoch ein Ton.");
        let a = book.audio.as_mut().unwrap();
        a.sync.push(SyncPoint {
            chars: units(text) + 2,
            ms: 2600.0,
        });
        a.duration_ms = Some(4000.0);
        adopt_in(
            root.path(),
            &book,
            &[segment("Noch ein Ton.", 2600, 3400)],
            |_, _| Ok(Some(expanded.clone())),
        )
        .unwrap();
        write_book(&dir, &book).unwrap();
        let appended = load("", &expanded).unwrap().unwrap();
        assert_eq!(appended.entries.len(), 2);
        assert_eq!(appended.entries[1].start_ms, 2600);
    }
}

#[test]
fn split_editions_keep_their_page_in_the_source_book() {
    let root = Path::new("/bib");
    let dir = root.join("buecher").join("neu");
    let own = dir.join("fassungen").join("seite_1");
    let other = root
        .join("buecher")
        .join("alt")
        .join("fassungen")
        .join("seite_1");
    let project = root.join("projects").join("seite_1");
    assert!(page_allowed(&dir, "seite_1", &own));
    assert!(page_allowed(&dir, "seite_1", &other));
    assert!(page_allowed(&dir, "seite_1", &project));
    assert!(!page_allowed(&dir, "seite_2", &other));
    assert!(!page_allowed(
        &dir,
        "seite_1",
        &root
            .join("fremd")
            .join("x")
            .join("fassungen")
            .join("seite_1")
    ));
    assert!(!page_allowed(
        &dir,
        "seite_1",
        &root
            .join("buecher")
            .join("alt")
            .join("andere")
            .join("seite_1")
    ));
}
