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
    Ok(ids_of(&audio))
}

/// Alle Hilfsauftraege eines Hoerbuchs, sortiert und ohne Doppelte.
fn ids_of(audio: &crate::library::AudioVersion) -> Vec<String> {
    let mut ids = Vec::new();
    for track in crate::library::tracks_of(audio) {
        if track.transcript_jobs.is_empty() {
            ids.extend(track.transcript_job);
        } else {
            ids.extend(track.transcript_jobs.into_iter().map(|part| part.job));
        }
    }
    // Wie `jobsOfTrack` in der Oberflaeche: eine leere Kennung ist kein Auftrag.
    ids.retain(|id| !id.is_empty());
    ids.sort();
    ids.dedup();
    ids
}

/// Seite des Transkripts, falls das Buch schon eines hat.
fn transcript_page(book: &crate::library::LibraryBook) -> Option<String> {
    book.audio
        .as_ref()
        .and_then(|a| a.transcript_page_id.clone())
        .or_else(|| {
            book.text
                .as_ref()
                .filter(|t| t.origin == "transcript")
                .map(|t| t.page_id.clone())
        })
}

/// Neue Auftraege nur dann an die Teile haengen, wenn das gespeicherte Buch
/// noch genau den gelesenen Stand hat (lva#1266): dieselben Auftraege, dieselbe
/// Transkriptseite, dieselben Teile in derselben Reihenfolge. Sonst
/// `stale_audiobook_jobs`, und am Buch aendert sich nichts.
pub(crate) fn link_jobs(
    book: &mut crate::library::LibraryBook,
    expected: &[String],
    expected_page: Option<&str>,
    tracks: Vec<crate::library::AudioTrack>,
) -> Result<(), String> {
    let page = transcript_page(book);
    let audio = book.audio.as_mut().ok_or("audio_missing")?;
    let mut want = expected.to_vec();
    want.sort();
    want.dedup();
    let files = |t: &[crate::library::AudioTrack]| t.iter().map(|t| t.file.clone()).collect::<Vec<_>>();
    if ids_of(audio) != want
        || page.as_deref() != expected_page
        || files(&crate::library::tracks_of(audio)) != files(&tracks)
    {
        return Err(STALE_JOBS.into());
    }
    if !audio.tracks.is_empty() {
        for (current, next) in audio.tracks.iter_mut().zip(tracks) {
            current.transcript_job = next.transcript_job;
            current.transcript_jobs = next.transcript_jobs;
        }
        return Ok(());
    }
    // Altbestand mit einer Datei: Abschnitte machen daraus einen Teil, sonst
    // bleibt der Auftrag am Hoerbuch.
    let Some(only) = tracks.into_iter().next() else {
        return Ok(());
    };
    if only.transcript_jobs.is_empty() {
        audio.transcript_job = only.transcript_job;
    } else {
        audio.transcript_job = None;
        audio.tracks = vec![only];
    }
    Ok(())
}

const STALE_JOBS: &str = "stale_audiobook_jobs";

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

/// Vergleich und Speichern in einem Schritt unter der Bibliothekssperre
/// (lva#1266). Fehler: `book_not_found` (das Buch ist weg),
/// `stale_audiobook_jobs` (inzwischen anders belegt; nichts gespeichert),
/// sonst ein Lese- oder Schreibfehler.
#[tauri::command]
#[specta::specta]
pub fn library_transcription_link(
    app: AppHandle,
    book_id: String,
    expected: Vec<String>,
    expected_page: Option<String>,
    tracks: Vec<crate::library::AudioTrack>,
) -> Result<crate::library::LibraryBook, String> {
    let _book = crate::library::lock();
    let mut book = crate::library::library_list(app.clone())?
        .into_iter()
        .find(|b| b.id == book_id)
        .ok_or("book_not_found")?;
    link_jobs(&mut book, &expected, expected_page.as_deref(), tracks)?;
    crate::library::save_locked(app, book)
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

#[cfg(test)]
mod link_tests {
    use super::*;
    use crate::library::{AudioTrack, AudioVersion, LibraryBook, TextVersion, TranscriptPart};

    fn track(file: &str, job: Option<&str>) -> AudioTrack {
        AudioTrack {
            file: file.into(),
            transcript_job: job.map(Into::into),
            ..AudioTrack::default()
        }
    }

    fn book(tracks: Vec<AudioTrack>) -> LibraryBook {
        LibraryBook {
            id: "b1".into(),
            title: "Buch".into(),
            audio: Some(AudioVersion {
                file: tracks.first().map(|t| t.file.clone()).unwrap_or_default(),
                tracks,
                ..AudioVersion::default()
            }),
            ..LibraryBook::default()
        }
    }

    #[test]
    fn links_new_jobs_when_unchanged() {
        let mut b = book(vec![track("t1.mp3", Some("m1")), track("t2.mp3", None)]);
        let next = vec![track("t1.mp3", Some("m1")), track("t2.mp3", Some("m2"))];
        link_jobs(&mut b, &["m1".into()], None, next).unwrap();
        let audio = b.audio.unwrap();
        assert_eq!(audio.tracks[1].transcript_job.as_deref(), Some("m2"));
    }

    #[test]
    fn refuses_when_jobs_changed_meanwhile() {
        let mut b = book(vec![track("t1.mp3", Some("m1")), track("t2.mp3", Some("other"))]);
        let before = b.clone();
        let next = vec![track("t1.mp3", Some("m1")), track("t2.mp3", Some("m2"))];
        assert_eq!(
            link_jobs(&mut b, &["m1".into()], None, next).unwrap_err(),
            STALE_JOBS
        );
        assert_eq!(b, before);
    }

    #[test]
    fn refuses_when_transcript_was_adopted() {
        let mut b = book(vec![track("t1.mp3", None)]);
        b.text = Some(TextVersion {
            page_id: "p1".into(),
            origin: "transcript".into(),
            source_name: None,
        });
        let next = vec![track("t1.mp3", Some("m2"))];
        assert_eq!(link_jobs(&mut b, &[], None, next).unwrap_err(), STALE_JOBS);
    }

    #[test]
    fn refuses_when_parts_differ() {
        let mut b = book(vec![track("t1.mp3", None), track("t2.mp3", None)]);
        let next = vec![track("t2.mp3", Some("m2")), track("t1.mp3", None)];
        assert_eq!(link_jobs(&mut b, &[], None, next).unwrap_err(), STALE_JOBS);
    }

    #[test]
    fn expected_order_and_duplicates_do_not_matter() {
        let mut b = book(vec![track("t1.mp3", Some("m1")), track("t2.mp3", Some("m2"))]);
        let next = vec![track("t1.mp3", Some("m1")), track("t2.mp3", Some("m3"))];
        link_jobs(&mut b, &["m2".into(), "m1".into(), "m2".into()], None, next).unwrap();
        assert_eq!(b.audio.unwrap().tracks[1].transcript_job.as_deref(), Some("m3"));
    }

    #[test]
    fn missing_audio_is_reported() {
        let mut b = book(Vec::new());
        b.audio = None;
        assert_eq!(link_jobs(&mut b, &[], None, Vec::new()).unwrap_err(), "audio_missing");
    }

    #[test]
    fn legacy_single_file_keeps_job_on_the_audiobook() {
        let mut b = book(Vec::new());
        b.audio.as_mut().unwrap().file = "a.mp3".into();
        link_jobs(&mut b, &[], None, vec![track("a.mp3", Some("m9"))]).unwrap();
        let audio = b.audio.unwrap();
        assert!(audio.tracks.is_empty());
        assert_eq!(audio.transcript_job.as_deref(), Some("m9"));
    }

    #[test]
    fn legacy_single_file_with_sections_becomes_one_track() {
        let mut b = book(Vec::new());
        b.audio.as_mut().unwrap().file = "a.mp3".into();
        let mut only = track("a.mp3", None);
        only.transcript_jobs = vec![TranscriptPart {
            job: "s1".into(),
            ..TranscriptPart::default()
        }];
        link_jobs(&mut b, &[], None, vec![only]).unwrap();
        let audio = b.audio.unwrap();
        assert_eq!(audio.tracks.len(), 1);
        assert_eq!(audio.tracks[0].transcript_jobs[0].job, "s1");
        assert!(audio.transcript_job.is_none());
    }
}
