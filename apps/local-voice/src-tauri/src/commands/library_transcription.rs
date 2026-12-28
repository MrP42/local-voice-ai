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
    check_unchanged(book, expected, expected_page, &tracks)?;
    apply_tracks(book, tracks)
}

/// Das gespeicherte Buch hat noch genau den gelesenen Stand (lva#1266).
fn check_unchanged(
    book: &crate::library::LibraryBook,
    expected: &[String],
    expected_page: Option<&str>,
    tracks: &[crate::library::AudioTrack],
) -> Result<(), String> {
    let page = transcript_page(book);
    let audio = book.audio.as_ref().ok_or("audio_missing")?;
    let mut want = expected.to_vec();
    want.sort();
    want.dedup();
    let files = |t: &[crate::library::AudioTrack]| t.iter().map(|t| t.file.clone()).collect::<Vec<_>>();
    if ids_of(audio) != want
        || page.as_deref() != expected_page
        || files(&crate::library::tracks_of(audio)) != files(tracks)
    {
        return Err(STALE_JOBS.into());
    }
    Ok(())
}

/// Die Auftragsfelder der Teile aus `tracks` übernehmen (Stand geprüft).
fn apply_tracks(
    book: &mut crate::library::LibraryBook,
    tracks: Vec<crate::library::AudioTrack>,
) -> Result<(), String> {
    let audio = book.audio.as_mut().ok_or("audio_missing")?;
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
/// Übernahme mit unklarem Ausgang (Codex #1266).
const ADOPTION_UNCLEAR: &str = "adoption_unclear";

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
    // Ab hier kann gespeichert sein: die Oberfläche nimmt dann nichts zurück
    // und versucht es nicht von selbst erneut (Codex #1266).
    let unclear = |e: String| format!("{ADOPTION_UNCLEAR}: {e}");
    crate::library::timeline::adopt(&app, &book, &segments).map_err(unclear)?;
    let saved = crate::library::save_locked(app, book).map_err(unclear)?;
    // Das Buch ist bereits gespeichert: ein Freigabefehler darf keinen
    // Frontend-Rollback ausloesen. Finally versucht die Freigabe erneut.
    if store.audiobook_release_claim(&saved.id, &token).is_err() {
        log::warn!("library: adoption claim release failed");
    }
    Ok(saved)
}

/// Platzhalter für einen Auftrag, den erst der Kern anlegt (lva#1266).
pub(crate) const NEW_JOB: &str = "new:";
const FOREIGN_JOB: &str = "foreign_audiobook_job";
const BOOK_UNREADABLE: &str = "book_unreadable";

/// Ein neuer Auftrag laut Plan: Teil, Platzhalter und Bereich in der Datei.
#[derive(Debug, PartialEq)]
pub(crate) struct NewJob {
    pub track: usize,
    pub key: String,
    pub range: Option<(u64, Option<u64>)>,
}

/// Aufträge eines Teils: der ganze Teil oder seine Abschnitte.
fn entries(track: &crate::library::AudioTrack) -> Vec<crate::library::TranscriptPart> {
    if track.transcript_jobs.is_empty() {
        track
            .transcript_job
            .iter()
            .filter(|j| !j.is_empty())
            .map(|job| crate::library::TranscriptPart { job: job.clone(), ..Default::default() })
            .collect()
    } else {
        track.transcript_jobs.clone()
    }
}

fn ms(v: f64) -> Result<u64, String> {
    (v.is_finite() && v >= 0.0)
        .then(|| v.round() as u64)
        .ok_or_else(|| "range_invalid".to_string())
}

/// Plan der Oberfläche gegen das gespeicherte Hörbuch prüfen (Codex #1266):
/// Jeder bestehende Auftrag bleibt genau so an seinem Teil, wie er war; neu
/// ist nur, was als [`NEW_JOB`] kommt. Eine fremde oder umgehängte Kennung ist
/// `foreign_audiobook_job`. Zurück: neue Aufträge und weggelassene Kennungen.
pub(crate) fn plan_start(
    audio: &crate::library::AudioVersion,
    target: &[crate::library::AudioTrack],
) -> Result<(Vec<NewJob>, Vec<String>), String> {
    let current = crate::library::tracks_of(audio);
    let mut fresh = Vec::new();
    let mut kept = std::collections::HashSet::new();
    for (i, track) in target.iter().enumerate() {
        let own = current.get(i).map(entries).unwrap_or_default();
        let whole = track.transcript_jobs.is_empty();
        for part in entries(track) {
            if let Some(key) = part.job.strip_prefix(NEW_JOB) {
                if fresh.iter().any(|n: &NewJob| n.key == key) {
                    return Err(FOREIGN_JOB.into());
                }
                let range = if whole {
                    None
                } else {
                    crate::managers::meetings::queue::part_range(
                        Some(ms(part.start_ms)?),
                        part.end_ms.map(ms).transpose()?,
                    )?
                };
                fresh.push(NewJob { track: i, key: key.to_string(), range });
                continue;
            }
            if !own.contains(&part) || !kept.insert(part.job.clone()) {
                return Err(FOREIGN_JOB.into());
            }
        }
    }
    let dropped = current
        .iter()
        .flat_map(entries)
        .map(|p| p.job)
        .filter(|id| !kept.contains(id))
        .collect();
    Ok((fresh, dropped))
}

/// Platzhalter durch die angelegten Kennungen ersetzen.
fn with_created(
    mut tracks: Vec<crate::library::AudioTrack>,
    created: &[(String, String)],
) -> Vec<crate::library::AudioTrack> {
    let real = |job: &mut String| {
        if let Some(key) = job.strip_prefix(NEW_JOB) {
            if let Some((_, id)) = created.iter().find(|(k, _)| k == key) {
                *job = id.clone();
            }
        }
    };
    for t in &mut tracks {
        if let Some(job) = t.transcript_job.as_mut() {
            real(job);
        }
        for part in &mut t.transcript_jobs {
            real(&mut part.job);
        }
    }
    tracks
}

/// Buch streng lesen (Codex #1266): nur ein fehlender Ordner ist `book_not_found`;
/// ein Ordner ohne lesbare `buch.json` ist `book_unreadable`, nie „weg“.
fn strict_book(
    app: &AppHandle,
    id: &str,
) -> Result<Option<(std::path::PathBuf, crate::library::LibraryBook)>, String> {
    let root = crate::library::sync_root(app)?;
    let dir = crate::library::sync_book_dir(&root, id)?;
    if !dir.is_dir() {
        return Ok(None);
    }
    match crate::library::sync_read_book_strict(&dir) {
        Ok(Some(book)) => Ok(Some((dir, book))),
        _ => Err(BOOK_UNREADABLE.into()),
    }
}

/// Ein Buch streng gelesen: `None` nur, wenn sein Ordner fehlt; ein unlesbares
/// Buch ist der Fehler `book_unreadable` (Codex #1266).
#[tauri::command]
#[specta::specta]
pub fn library_transcription_book(
    app: AppHandle,
    book_id: String,
) -> Result<Option<crate::library::LibraryBook>, String> {
    let _book = crate::library::lock();
    Ok(strict_book(&app, &book_id)?.map(|(_, b)| b))
}

/// Eigene, nie sicher verknüpfte Aufträge anhalten, nichts löschen.
fn stop_created(queue: &ImportQueue, ids: &[String]) {
    if !ids.is_empty() && queue.control_audiobooks(ids, "cancelled", true).is_err() {
        log::warn!("library: could not stop unlinked audiobook jobs");
    }
}

/// Transkription eines Hörbuchs starten (lva#1266): Prüfen, Einreihen und
/// Verknüpfen in einem Schritt unter der Bibliothekssperre. Die Oberfläche
/// schickt die Teile mit [`NEW_JOB`]-Platzhaltern; der Kern legt die Aufträge
/// für Datei und Bereich dieses Buchs selbst an, so läuft nichts doppelt und
/// keine fremde Kennung landet am Buch. Weggelassen werden darf nur ein
/// Auftrag, den es nicht mehr gibt; nichts wird gelöscht.
/// Fehler: `book_not_found`, `book_unreadable`, `audio_missing`,
/// `stale_audiobook_jobs`, `foreign_audiobook_job`, `import_source_missing`.
#[tauri::command]
#[specta::specta]
pub fn library_transcription_start(
    app: AppHandle,
    store: State<'_, Arc<MeetingStore>>,
    queue: State<'_, Arc<ImportQueue>>,
    book_id: String,
    expected: Vec<String>,
    expected_page: Option<String>,
    tracks: Vec<crate::library::AudioTrack>,
) -> Result<crate::library::LibraryBook, String> {
    let _book = crate::library::lock();
    let (dir, mut book) = strict_book(&app, &book_id)?.ok_or("book_not_found")?;
    check_unchanged(&book, &expected, expected_page.as_deref(), &tracks)?;
    let audio = book.audio.as_ref().ok_or("audio_missing")?;
    let (fresh, dropped) = plan_start(audio, &tracks)?;
    for id in &dropped {
        // Ein vorhandener Auftrag wird nie von selbst ersetzt (Codex #1269).
        if store.get_meeting(id).map_err(|e| e.to_string())?.is_some() {
            return Err(STALE_JOBS.into());
        }
    }
    let paths = fresh
        .iter()
        .map(|n| {
            let path = dir.join("audio").join(&tracks[n.track].file);
            path.is_file()
                .then_some(path)
                .ok_or_else(|| "import_source_missing".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut created: Vec<(String, String)> = Vec::new();
    for (n, path) in fresh.iter().zip(&paths) {
        let title = crate::managers::meetings::queue::part_title(path, n.range);
        match queue.enqueue_part(&title, &path.to_string_lossy(), n.range) {
            Ok(meeting) => created.push((n.key.clone(), meeting.id)),
            Err(e) => {
                stop_created(&queue, &created.into_iter().map(|(_, id)| id).collect::<Vec<_>>());
                return Err(e);
            }
        }
    }
    let ids: Vec<String> = created.iter().map(|(_, id)| id.clone()).collect();
    apply_tracks(&mut book, with_created(tracks, &created))?;
    match crate::library::save_locked(app.clone(), book) {
        Ok(saved) => Ok(saved),
        Err(e) => {
            // Ausgang unklar: erst den gespeicherten Stand abgleichen.
            if let Ok(Some((_, stored))) = strict_book(&app, &book_id) {
                let have = stored.audio.as_ref().map(ids_of).unwrap_or_default();
                if ids.iter().all(|id| have.contains(id)) {
                    return Ok(stored);
                }
            }
            stop_created(&queue, &ids);
            Err(e)
        }
    }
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

    fn part(job: &str, start: f64, end: Option<f64>) -> TranscriptPart {
        TranscriptPart { job: job.into(), start_ms: start, end_ms: end, from_ms: start, to_ms: end }
    }

    #[test]
    fn plan_creates_only_placeholders_and_keeps_existing() {
        let mut sectioned = track("a.wav", None);
        sectioned.transcript_jobs = vec![part("s1", 0.0, Some(60_000.0)), part("s2", 58_000.0, None)];
        let b = book(vec![sectioned.clone(), track("b.wav", None)]);
        let mut target = vec![sectioned, track("b.wav", Some("new:0"))];
        target[0].transcript_jobs[1] = part("new:1", 58_000.0, None);
        let audio = b.audio.as_ref().unwrap();
        let (fresh, dropped) = plan_start(audio, &target).unwrap();
        assert_eq!(
            fresh,
            vec![
                NewJob { track: 0, key: "1".into(), range: Some((58_000, None)) },
                NewJob { track: 1, key: "0".into(), range: None },
            ]
        );
        assert_eq!(dropped, vec!["s2".to_string()]);
    }

    #[test]
    fn plan_refuses_foreign_moved_or_changed_jobs() {
        let b = book(vec![track("a.wav", Some("j1")), track("b.wav", None)]);
        let audio = b.audio.as_ref().unwrap();
        // Fremde Kennung.
        let foreign = vec![track("a.wav", Some("j1")), track("b.wav", Some("other"))];
        assert_eq!(plan_start(audio, &foreign).unwrap_err(), FOREIGN_JOB);
        // Eigene Kennung an einen anderen Teil gehängt.
        let moved = vec![track("a.wav", None), track("b.wav", Some("j1"))];
        assert_eq!(plan_start(audio, &moved).unwrap_err(), FOREIGN_JOB);
        // Doppelt verwendet.
        let twice = vec![track("a.wav", Some("j1")), track("b.wav", Some("j1"))];
        assert_eq!(plan_start(audio, &twice).unwrap_err(), FOREIGN_JOB);
        // Doppelter Platzhalter.
        let dup = vec![track("a.wav", Some("new:0")), track("b.wav", Some("new:0"))];
        assert_eq!(plan_start(audio, &dup).unwrap_err(), FOREIGN_JOB);
        // Bereich eines bestehenden Abschnitts verändert.
        let mut s = track("a.wav", None);
        s.transcript_jobs = vec![part("s1", 0.0, Some(60_000.0))];
        let b = book(vec![s.clone()]);
        let mut changed = s;
        changed.transcript_jobs[0].end_ms = Some(90_000.0);
        assert_eq!(plan_start(b.audio.as_ref().unwrap(), &[changed]).unwrap_err(), FOREIGN_JOB);
    }

    #[test]
    fn plan_rejects_invalid_ranges() {
        let b = book(vec![track("a.wav", None)]);
        let mut t = track("a.wav", None);
        t.transcript_jobs = vec![part("new:0", 60_000.0, Some(10_000.0))];
        assert_eq!(plan_start(b.audio.as_ref().unwrap(), &[t.clone()]).unwrap_err(), "range_invalid");
        t.transcript_jobs = vec![part("new:0", -1.0, None)];
        assert_eq!(plan_start(b.audio.as_ref().unwrap(), &[t]).unwrap_err(), "range_invalid");
    }

    #[test]
    fn placeholders_become_created_ids() {
        let mut t = track("a.wav", None);
        t.transcript_jobs = vec![part("keep", 0.0, Some(1.0)), part("new:3", 1.0, None)];
        let out = with_created(vec![t, track("b.wav", Some("new:4"))], &[("3".into(), "m3".into()), ("4".into(), "m4".into())]);
        assert_eq!(out[0].transcript_jobs[0].job, "keep");
        assert_eq!(out[0].transcript_jobs[1].job, "m3");
        assert_eq!(out[1].transcript_job.as_deref(), Some("m4"));
    }
}
