//! lva#806 P1a: Buchbefehle ueber vorhandene Teilauftraege und JobControl.
use serde::{Deserialize, Serialize};
use specta::Type;
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};

use crate::managers::meetings::audiobook::AudiobookTempo;
use crate::managers::meetings::{job, queue::ImportQueue, store::MeetingStore};

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct LibraryTranscriptionControl {
    pub book_id: String,
    /// `running`, `pausing`, `paused`, `stopping`, `cancelled`.
    pub state: String,
    pub generations: Vec<(String, u64)>,
}

fn job_ids(app: &AppHandle, book_id: &str) -> Result<Vec<String>, String> {
    let book = crate::library::library_list(app.clone())?
        .into_iter()
        .find(|b| b.id == book_id)
        .ok_or("book_not_found")?;
    let audio = book.audio.ok_or("audio_missing")?;
    let mut ids = Vec::new();
    for track in crate::library::tracks_of(&audio) {
        if track.transcript_jobs.is_empty() {
            ids.extend(track.transcript_job);
        } else {
            ids.extend(track.transcript_jobs.into_iter().map(|part| part.job));
        }
    }
    ids.sort();
    ids.dedup();
    Ok(ids)
}

#[tauri::command]
#[specta::specta]
pub fn library_transcription_status(
    app: AppHandle,
    store: State<'_, Arc<MeetingStore>>,
    book_id: String,
) -> Result<LibraryTranscriptionControl, String> {
    let ids = job_ids(&app, &book_id)?;
    let progress = job::global().snapshots();
    let mut paused = false;
    let mut cancelled = false;
    let mut active = false;
    let mut moving = false;
    let mut generations = Vec::new();
    for id in ids {
        if let Some(c) = store.audiobook_control(&id).map_err(|e| e.to_string())? {
            generations.push((id.clone(), c.generation));
            paused |= c.desired_state == "paused";
            cancelled |= c.desired_state == "cancelled";
        }
        if let Some(p) = progress.iter().find(|p| p.meeting_id == id) {
            active = true;
            moving |= p.state != job::JobRunState::Paused;
        }
    }
    let state = if cancelled {
        if active {
            "stopping"
        } else {
            "cancelled"
        }
    } else if paused {
        if moving {
            "pausing"
        } else {
            "paused"
        }
    } else {
        "running"
    };
    Ok(LibraryTranscriptionControl {
        book_id,
        state: state.into(),
        generations,
    })
}

#[tauri::command]
#[specta::specta]
pub fn library_transcription_finish(
    app: AppHandle,
    store: State<'_, Arc<MeetingStore>>,
    book: crate::library::LibraryBook,
    token: String,
    segments: Vec<crate::managers::transcription::TimedSegment>,
) -> Result<crate::library::LibraryBook, String> {
    let _book = crate::library::lock();
    let ids = job_ids(&app, &book.id)?;
    store
        .audiobook_check_claim(&book.id, &token, &ids)
        .map_err(|e| e.to_string())?;
    // lva#1274 B3: Übernommen wird nur, was aus derselben unveränderten Aufnahme
    // stammt. Die Teile müssen dieselben sein, und jeder Teil mit Aufträgen trägt
    // die Basis, die beim Eintragen galt und jetzt frisch nachgerechnet wird.
    let root = crate::library::sync_root(&app)?;
    let dir = crate::library::sync_book_dir(&root, &book.id)?;
    let stored = crate::library::read_book_strict(&dir)?;
    check_finish(&dir, &stored, &book)?;
    // Nach erfolgreicher Übernahme löscht die Oberfläche die Hilfsaufnahmen.
    // Zeiten vorher sichern, unter demselben Claim wie den Seitenstand.
    crate::library::timeline::adopt(&app, &book, &segments)?;
    let saved = crate::library::save_locked(app, book)?;
    // Das Buch ist bereits gespeichert: ein Freigabefehler darf keinen
    // Frontend-Rollback ausloesen. Finally versucht die Freigabe erneut.
    if store.audiobook_release_claim(&saved.id, &token).is_err() {
        log::warn!("library: adoption claim release failed");
    }
    Ok(saved)
}

#[tauri::command]
#[specta::specta]
pub fn library_transcription_claim(
    app: AppHandle,
    store: State<'_, Arc<MeetingStore>>,
    book_id: String,
    generations: Vec<(String, u64)>,
) -> Result<String, String> {
    let _book = crate::library::lock();
    let ids = job_ids(&app, &book_id)?;
    let mut expected: Vec<_> = generations.iter().map(|(id, _)| id.clone()).collect();
    expected.sort();
    if ids != expected {
        return Err("stale_audiobook_completion".into());
    }
    store
        .audiobook_claim(&book_id, &generations)
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn library_transcription_release(
    store: State<'_, Arc<MeetingStore>>,
    book_id: String,
    token: String,
) -> Result<(), String> {
    let _book = crate::library::lock();
    store
        .audiobook_release_claim(&book_id, &token)
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn library_transcription_pause(
    app: AppHandle,
    queue: State<'_, Arc<ImportQueue>>,
    book_id: String,
) -> Result<(), String> {
    let _book = crate::library::lock();
    queue.control_audiobooks(&job_ids(&app, &book_id)?, "paused", true)
}

#[tauri::command]
#[specta::specta]
pub fn library_transcription_resume(
    app: AppHandle,
    queue: State<'_, Arc<ImportQueue>>,
    book_id: String,
) -> Result<(), String> {
    let _book = crate::library::lock();
    queue.control_audiobooks(&job_ids(&app, &book_id)?, "running", true)
}

#[tauri::command]
#[specta::specta]
pub fn library_transcription_cancel(
    app: AppHandle,
    queue: State<'_, Arc<ImportQueue>>,
    book_id: String,
    keep_partial: bool,
) -> Result<(), String> {
    let _book = crate::library::lock();
    queue.control_audiobooks(&job_ids(&app, &book_id)?, "cancelled", keep_partial)
}

#[tauri::command]
#[specta::specta]
pub fn change_audiobook_tempo_setting(app: AppHandle, value: AudiobookTempo) -> Result<(), String> {
    let mut settings = crate::settings::get_settings(&app);
    settings.audiobook_tempo = value;
    crate::settings::write_settings(&app, settings);
    if let Some(queue) = app.try_state::<Arc<ImportQueue>>() {
        queue.notify();
    }
    Ok(())
}

/// Prüft vor dem Abschluss (lva#1274 B3): gleiche Teile in gleicher Reihenfolge,
/// und jeder Teil mit Aufträgen hat eine Basis gleich dem frischen Hash.
fn check_finish(
    dir: &std::path::Path,
    stored: &crate::library::LibraryBook,
    incoming: &crate::library::LibraryBook,
) -> Result<(), String> {
    let files = |b: &crate::library::LibraryBook| -> Vec<String> {
        b.audio
            .as_ref()
            .map(crate::library::tracks_of)
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.file)
            .collect()
    };
    if files(stored) != files(incoming) {
        return Err("stale_audiobook_completion".into());
    }
    let audio = stored.audio.as_ref().ok_or("audio_missing")?;
    if audio.tracks.is_empty() && audio.transcript_job.is_some() {
        return Err("transcript_without_basis".into());
    }
    let basis = crate::library::audio_basis_locked(dir, stored)?;
    for (track, part) in audio.tracks.iter().zip(&basis.parts) {
        if track.transcript_job.is_none() && track.transcript_jobs.is_empty() {
            continue;
        }
        match &track.basis {
            None => return Err("transcript_without_basis".into()),
            Some(b) if *b != part.sha256 => return Err("audio_changed".into()),
            Some(_) => {}
        }
    }
    Ok(())
}

/// Buchstand und frische Basis zusammen unter der Bibliothekssperre (lva#1274 B3).
/// Nur für Vorgänge mit Ton; berechnet den Hash jeder Datei.
#[tauri::command]
#[specta::specta]
pub fn library_audio_basis(
    app: AppHandle,
    book_id: String,
) -> Result<crate::library::AudioSnapshot, String> {
    let _book = crate::library::lock();
    let root = crate::library::sync_root(&app)?;
    let dir = crate::library::sync_book_dir(&root, &book_id)?;
    let book = crate::library::read_book_strict(&dir)?;
    let basis = crate::library::audio_basis_locked(&dir, &book)?;
    Ok(crate::library::AudioSnapshot { book, basis })
}

/// Aufträge unter der Sperre eintragen (lva#1271, lva#1274 B3/B4), nur wenn die Basis
/// noch gilt, und nur in Teile, deren Aufträge seit dem Lesen unverändert sind. Neu
/// eingetragene Aufträge bekommen die Basis ihres Teils. Übernommen werden nur die
/// Auftragsfelder, nie Datei, Titel oder Dauer. Weicht die Basis ab: `audio_changed`,
/// nichts wird geschrieben.
#[tauri::command]
#[specta::specta]
pub fn library_transcription_update_tracks(
    app: AppHandle,
    book_id: String,
    basis: crate::library::AudioBasis,
    expected: Vec<crate::library::AudioTrack>,
    next: Vec<crate::library::AudioTrack>,
) -> Result<crate::library::LibraryBook, String> {
    let _book = crate::library::lock();
    let root = crate::library::sync_root(&app)?;
    let dir = crate::library::sync_book_dir(&root, &book_id)?;
    let book = crate::library::read_book_strict(&dir)?;
    if crate::library::audio_basis_locked(&dir, &book)? != basis {
        return Err("audio_changed".into());
    }
    let merged = merge_tracks(book, &expected, &next, &basis)?;
    crate::library::save_locked(app, merged)
}

/// Auftragsverweise und Basis am Hörbuch löschen („Entfernen“), unter der Sperre.
#[tauri::command]
#[specta::specta]
pub fn library_transcription_clear_jobs(
    app: AppHandle,
    book_id: String,
) -> Result<crate::library::LibraryBook, String> {
    let _book = crate::library::lock();
    let root = crate::library::sync_root(&app)?;
    let dir = crate::library::sync_book_dir(&root, &book_id)?;
    let mut book = crate::library::read_book_strict(&dir)?;
    if let Some(audio) = book.audio.as_mut() {
        audio.transcript_job = None;
        for t in audio.tracks.iter_mut() {
            t.transcript_job = None;
            t.transcript_jobs.clear();
            t.basis = None;
        }
    }
    crate::library::save_locked(app, book)
}

fn same_jobs(a: &crate::library::AudioTrack, b: &crate::library::AudioTrack) -> bool {
    a.file == b.file
        && a.transcript_job == b.transcript_job
        && a.transcript_jobs == b.transcript_jobs
}

fn has_jobs(t: &crate::library::AudioTrack) -> bool {
    t.transcript_job.is_some() || !t.transcript_jobs.is_empty()
}

fn merge_tracks(
    mut book: crate::library::LibraryBook,
    expected: &[crate::library::AudioTrack],
    next: &[crate::library::AudioTrack],
    basis: &crate::library::AudioBasis,
) -> Result<crate::library::LibraryBook, String> {
    if expected.len() != next.len() || expected.iter().zip(next).any(|(e, n)| e.file != n.file) {
        return Err("tracks_invalid".into());
    }
    let hash_of = |file: &str| {
        basis
            .parts
            .iter()
            .find(|p| p.file == file)
            .map(|p| p.sha256.clone())
    };
    let audio = book.audio.as_mut().ok_or("audio_missing")?;
    if audio.tracks.is_empty() {
        // Altbestand mit einer Datei: wird ein Teil, damit die Basis Platz hat.
        let stored = crate::library::tracks_of(audio).into_iter().next();
        if let (Some(stored), [e], [n]) = (stored, expected, next) {
            if same_jobs(&stored, e) && has_jobs(n) {
                audio.transcript_job = None;
                audio.tracks = vec![crate::library::AudioTrack {
                    transcript_job: n.transcript_job.clone(),
                    transcript_jobs: n.transcript_jobs.clone(),
                    basis: hash_of(&stored.file),
                    ..stored
                }];
            }
        }
        return Ok(book);
    }
    for track in audio.tracks.iter_mut() {
        let mut hits = expected
            .iter()
            .zip(next)
            .filter(|(e, _)| e.file == track.file);
        // Ein Dateiname, der im erwarteten Stand doppelt steht, ist nie eindeutig.
        if let (Some((e, n)), None) = (hits.next(), hits.next()) {
            if same_jobs(track, e) && !same_jobs(track, n) {
                track.transcript_job = n.transcript_job.clone();
                track.transcript_jobs = n.transcript_jobs.clone();
                track.basis = if has_jobs(n) {
                    hash_of(&track.file)
                } else {
                    None
                };
            }
        }
    }
    Ok(book)
}

#[cfg(test)]
mod update_tests {
    use super::*;
    use crate::library::{AudioBasis, AudioPartBasis, AudioTrack, AudioVersion, LibraryBook, TranscriptPart};

    fn track(file: &str, job: &str) -> AudioTrack {
        AudioTrack {
            file: file.into(),
            title: file.into(),
            transcript_job: Some(job.into()),
            ..Default::default()
        }
    }

    fn book(tracks: Vec<AudioTrack>) -> LibraryBook {
        LibraryBook {
            id: "book_1".into(),
            audio: Some(AudioVersion {
                file: tracks.first().map(|t| t.file.clone()).unwrap_or_default(),
                tracks,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn basis(files: &[&str]) -> AudioBasis {
        AudioBasis {
            edition_id: String::new(),
            parts: files
                .iter()
                .map(|f| AudioPartBasis {
                    file: (*f).into(),
                    sha256: format!("h-{f}"),
                })
                .collect(),
        }
    }

    fn jobs(b: &LibraryBook) -> Vec<(String, Option<String>, Option<String>)> {
        b.audio
            .as_ref()
            .unwrap()
            .tracks
            .iter()
            .map(|t| (t.file.clone(), t.transcript_job.clone(), t.basis.clone()))
            .collect()
    }

    #[test]
    fn a_track_appended_meanwhile_survives_and_new_jobs_carry_the_basis() {
        let read = vec![track("teil_001.mp3", "gone")];
        let mut stored = read.clone();
        stored.push(track("teil_002.mp3", "appended"));
        let next = vec![track("teil_001.mp3", "new")];
        let b = basis(&["teil_001.mp3", "teil_002.mp3"]);
        let merged = merge_tracks(book(stored), &read, &next, &b).unwrap();
        assert_eq!(
            jobs(&merged),
            vec![
                ("teil_001.mp3".into(), Some("new".into()), Some("h-teil_001.mp3".into())),
                ("teil_002.mp3".into(), Some("appended".into()), None),
            ]
        );
    }

    #[test]
    fn a_track_changed_meanwhile_keeps_its_jobs() {
        let read = vec![track("teil_001.mp3", "gone"), track("teil_002.mp3", "x")];
        let stored = vec![track("teil_001.mp3", "other_window"), track("teil_002.mp3", "x")];
        let next = vec![track("teil_001.mp3", "new"), track("teil_002.mp3", "x")];
        let b = basis(&["teil_001.mp3", "teil_002.mp3"]);
        let merged = merge_tracks(book(stored), &read, &next, &b).unwrap();
        assert_eq!(jobs(&merged)[0].1.as_deref(), Some("other_window"));
        assert_eq!(jobs(&merged)[1].2, None, "unverändert: keine neue Basis");
    }

    #[test]
    fn only_job_fields_are_taken_and_mismatched_lists_are_refused() {
        let read = vec![track("teil_001.mp3", "gone")];
        let mut next = vec![track("teil_001.mp3", "new")];
        next[0].title = "fremd".into();
        let b = basis(&["teil_001.mp3"]);
        let merged = merge_tracks(book(read.clone()), &read, &next, &b).unwrap();
        assert_eq!(merged.audio.unwrap().tracks[0].title, "teil_001.mp3");
        let renamed = vec![track("anders.mp3", "new")];
        assert!(merge_tracks(book(read.clone()), &read, &renamed, &b).is_err());
        assert!(merge_tracks(book(read.clone()), &read, &[], &b).is_err());
    }

    #[test]
    fn legacy_single_file_becomes_a_track_with_basis_only_when_unchanged() {
        let mut legacy = book(Vec::new());
        let audio = legacy.audio.as_mut().unwrap();
        audio.file = "hoerbuch.mp3".into();
        audio.transcript_job = Some("gone".into());
        let read = crate::library::tracks_of(audio);
        let mut next = read.clone();
        next[0].transcript_job = None;
        next[0].transcript_jobs = vec![TranscriptPart {
            job: "s1".into(),
            ..Default::default()
        }];
        let b = basis(&["hoerbuch.mp3"]);
        let merged = merge_tracks(legacy.clone(), &read, &next, &b).unwrap();
        let a = merged.audio.unwrap();
        assert_eq!(a.transcript_job, None);
        assert_eq!(a.tracks[0].transcript_jobs[0].job, "s1");
        assert_eq!(a.tracks[0].basis.as_deref(), Some("h-hoerbuch.mp3"));
        legacy.audio.as_mut().unwrap().transcript_job = Some("other".into());
        let kept = merge_tracks(legacy, &read, &next, &b).unwrap().audio.unwrap();
        assert_eq!(kept.transcript_job.as_deref(), Some("other"));
        assert!(kept.tracks.is_empty());
    }

    fn dir_with(files: &[(&str, &[u8])]) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "lva-basis-{}-{}",
            std::process::id(),
            files.iter().map(|(f, _)| *f).collect::<Vec<_>>().join("-")
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("audio")).unwrap();
        for (f, c) in files {
            std::fs::write(d.join("audio").join(f), c).unwrap();
        }
        d
    }

    #[test]
    fn finish_requires_the_unchanged_basis() {
        let dir = dir_with(&[("fin_a.mp3", b"a")]);
        let mut stored = book(vec![track("fin_a.mp3", "j")]);
        // Ohne Basis (Altbestand): nicht automatisch übernehmen.
        assert_eq!(check_finish(&dir, &stored, &stored).unwrap_err(), "transcript_without_basis");
        let fresh = crate::library::audio_basis_locked(&dir, &stored).unwrap();
        stored.audio.as_mut().unwrap().tracks[0].basis = Some(fresh.parts[0].sha256.clone());
        check_finish(&dir, &stored, &stored).unwrap();
        // Datei inzwischen anders: abweisen.
        std::fs::write(dir.join("audio/fin_a.mp3"), b"b").unwrap();
        assert_eq!(check_finish(&dir, &stored, &stored).unwrap_err(), "audio_changed");
        // Andere Teile im eingehenden Stand: veraltet.
        let other = book(vec![track("fin_x.mp3", "j")]);
        assert_eq!(check_finish(&dir, &stored, &other).unwrap_err(), "stale_audiobook_completion");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
