//! Thin command shell over `MeetingRecorderManager` and `MeetingStore`
//! (pattern: `commands/history.rs`). No logic beyond argument shuffling and
//! error mapping lives here.

use crate::managers::meetings::relabel::Relabeler;
use std::path::PathBuf;
use std::sync::Arc;

use tauri::{Manager, State};

use crate::managers::meetings::basis::DocBasis;
use crate::managers::meetings::import::{import_media_file, import_subtitle_file_into};
use crate::managers::meetings::job;
use crate::managers::meetings::minutes::latest_minutes_file;
use crate::managers::meetings::queue::{self, ImportQueue};
use crate::managers::meetings::recorder::MeetingRecorderManager;
use crate::managers::meetings::retention::{delete_audio_files, remove_meeting_dir};
use crate::managers::meetings::retranscribe::retranscribe_meeting;
use crate::managers::meetings::search::indexer::{self, IndexJob};
use crate::managers::meetings::store::{Meeting, MeetingDocument, MeetingStore, StoredSegment};
use crate::managers::meetings::trim::{trim_now, TimeRange, TrimResult};
use crate::managers::transcription::TranscriptionManager;

/// Fehlercode, wenn die Besprechungen nicht zur Verfuegung stehen, weil der Store
/// beim Start nicht geoeffnet werden konnte (`lib.rs` verwaltet Store, Recorder
/// und Warteschlange dann gar nicht, damit Diktat und Vorlesen weiterlaufen).
/// Die Oberflaeche uebersetzt ihn (`meetingErrors.ts`).
pub(crate) const MEETINGS_UNAVAILABLE: &str = "meetings_unavailable";

/// Verwalteter Zustand der Besprechungen oder `meetings_unavailable`. Ein
/// `State`-Parameter schlaegt bei fehlendem Zustand mit einem Tauri-internen
/// Extraktionsfehler fehl ("state not managed for field ..."): fuer den Nutzer
/// ein unlesbarer Satz statt "Besprechungen sind nicht verfuegbar" (#15).
pub(crate) fn require_managed<T>(state: Option<T>) -> Result<T, String> {
    state.ok_or_else(|| MEETINGS_UNAVAILABLE.to_string())
}

/// Fehlerkonvention der Befehle (#15): `"<code>"` oder `"<code>: <Detail>"`.
/// Der Code ist snake_case-ASCII und der einzige Teil, den die Oberflaeche
/// auswertet (`translateMeetingError`: alles vor dem ersten Doppelpunkt); das
/// Detail (die Ursache, oft englisch oder aus einer Bibliothek) ist fuer das Log
/// und die Fehlermeldung an uns, nie fuer den Nutzer. Datenbank- und
/// Ablagefehler heissen `store_failed`.
pub(crate) fn store_err(error: impl std::fmt::Display) -> String {
    format!("store_failed: {error}")
}

/// Der Store der Besprechungen oder `meetings_unavailable` (siehe `require_managed`).
fn store_of(app: &tauri::AppHandle) -> Result<Arc<MeetingStore>, String> {
    require_managed(
        app.try_state::<Arc<MeetingStore>>()
            .map(|state| Arc::clone(&state)),
    )
}

/// Der Recorder oder `meetings_unavailable`.
fn recorder_of(app: &tauri::AppHandle) -> Result<Arc<MeetingRecorderManager>, String> {
    require_managed(
        app.try_state::<Arc<MeetingRecorderManager>>()
            .map(|state| Arc::clone(&state)),
    )
}

/// Die Import-Warteschlange oder `meetings_unavailable`.
fn queue_of(app: &tauri::AppHandle) -> Result<Arc<ImportQueue>, String> {
    require_managed(
        app.try_state::<Arc<ImportQueue>>()
            .map(|state| Arc::clone(&state)),
    )
}

/// Starting touches audio hardware and can block for seconds (loopback
/// start-up), hence `spawn_blocking` rather than running on the command task.
///
/// G1 (#70): mit `target_meeting_id` nimmt die Aufnahme in einem vorhandenen
/// LEEREN Eintrag auf (Notizen, Projekte und Id bleiben); ist das Ziel nicht
/// (mehr) leer, kommt `target_not_empty`. Die Einwilligung gilt in jedem Fall.
///
/// G2 (#497): `notice_token` ist das Token des Startdialogs (`meeting_notice_dialog_open`),
/// in dem der Hinweis an Teilnehmende bereitgestellt wurde; ohne es gilt bei Pflicht
/// `notice_required`.
#[tauri::command]
#[specta::specta]
pub async fn meetings_start(
    app: tauri::AppHandle,
    title: String,
    consent_confirmed: bool,
    capture_system: bool,
    target_meeting_id: Option<String>,
    notice_token: Option<String>,
) -> Result<Meeting, String> {
    let recorder = recorder_of(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        recorder.start_into(
            title,
            consent_confirmed,
            capture_system,
            target_meeting_id.as_deref(),
            notice_token.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("meetings_start panicked: {e}"))?
}

/// #537: "Beim Abspielen mitschreiben". Nimmt NUR den Systemton (Loopback, kein
/// Mikrofon) in die vorhandene YouTube-Besprechung `meeting_id` auf, waehrend der
/// Nutzer das Video im eingebetteten Player abspielt; Live-Transkript, Stopp
/// (`meetings_stop`) und Enddurchlauf wie bei jeder Aufnahme. Kein Download, der
/// Player bleibt unveraendert. Eigener Befehl statt eines Parameters an
/// `meetings_start`: dort ist das Ziel ein LEERER Eintrag und es gibt einen Titel,
/// ein Mikrofon und einen Systemton-Schalter; hier ist das Ziel ein YouTube-Eintrag
/// ohne Transkript, und es gibt nichts davon zu waehlen.
///
/// Die Einwilligung (`consent_confirmed`) gilt zuerst. Fehler (Codes, die die
/// Oberflaeche uebersetzt): `consent_required`, `already_recording`,
/// `dictation_active`, `meeting_not_found`, `target_not_empty` (kein YouTube-Eintrag
/// ohne Transkript und Aufnahme), `playback_capture_failed`,
/// `playback_capture_timeout` (der Systemton liess sich nicht oeffnen; der Eintrag
/// ist danach wie vorher), `start_cancelled` (ein Abbruch oder Stopp kam dazwischen).
///
/// lva#538: `op_id` ist die Vorgangs-Id, die die Oberflaeche fuer diesen Start erzeugt. Mit
/// ihr adressiert `meetings_cancel_start` genau diesen Start, auch wenn der Abbruch-Befehl den
/// Start-Befehl ueberholt (der Abbruch wird vermerkt, der Start endet bei seiner
/// Registrierung mit `start_cancelled`). Fehlt sie, erzeugt der Recorder eine eigene.
#[tauri::command]
#[specta::specta]
pub async fn meetings_start_playback_capture(
    app: tauri::AppHandle,
    meeting_id: String,
    consent_confirmed: bool,
    op_id: Option<String>,
) -> Result<Meeting, String> {
    if let Some(op) = op_id.as_deref() {
        check_op_id(op)?;
    }
    let recorder = recorder_of(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        recorder.start_playback_capture(&meeting_id, consent_confirmed, op_id.as_deref())
    })
    .await
    .map_err(|e| format!("meetings_start_playback_capture panicked: {e}"))?
}

/// lva#538: "Start abbrechen" fuer genau den Start mit der Vorgangs-Id `op_id`. Geht nie
/// verloren: kommt der Befehl vor der Registrierung des Starts, wird die Id vermerkt und der
/// Start endet mit `start_cancelled`; laeuft er, kehrt der Befehl zurueck, wenn er aufgeraeumt
/// hat (`start_busy`, wenn er in einem Treiber haengt); hat er schon veroeffentlicht, ist es
/// ein Stopp dieser Aufnahme.
#[tauri::command]
#[specta::specta]
pub async fn meetings_cancel_start(app: tauri::AppHandle, op_id: String) -> Result<(), String> {
    check_op_id(&op_id)?;
    let recorder = recorder_of(&app)?;
    tauri::async_runtime::spawn_blocking(move || recorder.cancel_start(&op_id))
        .await
        .map_err(|e| format!("meetings_cancel_start panicked: {e}"))?
}

/// Eine Vorgangs-Id ist kurz und nicht leer (die Oberflaeche erzeugt eine UUID).
fn check_op_id(op: &str) -> Result<(), String> {
    if op.is_empty() || op.len() > 128 {
        return Err("invalid_operation".to_string());
    }
    Ok(())
}

/// G1 (#70): legt einen leeren Eintrag an, ein Notizblock ohne Audio und ohne
/// Quelle, auf Wunsch gleich im Projekt `folder_id`. `title` ist der
/// vorgeschlagene Titel (die Oberflaeche liefert den lokalisierten). Aufnahme,
/// Datei und YouTube-Link fuellen den Eintrag spaeter (`target_meeting_id` der
/// jeweiligen Befehle). Fehler: `title_empty`, `title_too_long`, `folder_not_found`.
#[tauri::command]
#[specta::specta]
pub async fn meetings_create_empty(
    app: tauri::AppHandle,
    title: String,
    folder_id: Option<String>,
) -> Result<Meeting, String> {
    let store = store_of(&app)?;
    let meeting = tauri::async_runtime::spawn_blocking(move || {
        store.create_empty_meeting(&title, folder_id.as_deref())
    })
    .await
    .map_err(|e| format!("meetings_create_empty panicked: {e}"))?
    .map_err(|e| e.to_string())?;
    indexer::submit(&app, IndexJob::Meeting(meeting.id.clone())); // M4-P4b
    Ok(meeting)
}

#[tauri::command]
#[specta::specta]
pub async fn meetings_pause(app: tauri::AppHandle) -> Result<(), String> {
    let recorder = recorder_of(&app)?;
    recorder.pause()
}

#[tauri::command]
#[specta::specta]
pub async fn meetings_resume(app: tauri::AppHandle) -> Result<(), String> {
    let recorder = recorder_of(&app)?;
    recorder.resume()
}

/// Stopping waits for the tail chunks to finish transcribing, so it must not
/// occupy the async runtime's worker.
#[tauri::command]
#[specta::specta]
pub async fn meetings_stop(app: tauri::AppHandle) -> Result<String, String> {
    let recorder = recorder_of(&app)?;
    tauri::async_runtime::spawn_blocking(move || recorder.stop())
        .await
        .map_err(|e| format!("meetings_stop panicked: {e}"))?
}

/// Stoppt nur die erwartete laufende Besprechung (auch pausiert).
/// Fehlercodes: `anderer_lauf` bei fremder Aufnahme, `kein_lauf` ohne Aufnahme.
#[tauri::command]
#[specta::specta]
pub async fn meetings_stop_erwartet(
    app: tauri::AppHandle,
    meeting_id: String,
) -> Result<String, String> {
    let recorder = recorder_of(&app)?;
    tauri::async_runtime::spawn_blocking(move || recorder.stop_erwartet(&meeting_id))
        .await
        .map_err(|e| format!("meetings_stop_erwartet panicked: {e}"))?
}

#[tauri::command]
#[specta::specta]
pub async fn meetings_is_recording(app: tauri::AppHandle) -> Result<bool, String> {
    // Ohne Recorder (Store nicht geoeffnet) laeuft keine Aufnahme: die Frage nach dem
    // Zustand schlaegt nicht fehl.
    Ok(app
        .try_state::<Arc<MeetingRecorderManager>>()
        .is_some_and(|recorder| recorder.is_recording()))
}

#[tauri::command]
#[specta::specta]
pub async fn meetings_list(
    app: tauri::AppHandle,
    offset: u32,
    limit: u32,
) -> Result<Vec<Meeting>, String> {
    let store = store_of(&app)?;
    store.list_meetings(offset, limit).map_err(store_err)
}

/// One meeting by id (`None` when it does not exist or is deleted) — for views that
/// only need to refresh the single record (lva#522: after a trim) instead of paging the list.
#[tauri::command]
#[specta::specta]
pub async fn meetings_get(
    app: tauri::AppHandle,
    meeting_id: String,
) -> Result<Option<Meeting>, String> {
    let store = store_of(&app)?;
    store.get_meeting(&meeting_id).map_err(store_err)
}

#[tauri::command]
#[specta::specta]
pub async fn meetings_get_segments(
    app: tauri::AppHandle,
    meeting_id: String,
) -> Result<Vec<StoredSegment>, String> {
    let store = store_of(&app)?;
    store.get_segments(&meeting_id).map_err(store_err)
}

#[tauri::command]
#[specta::specta]
pub async fn meetings_update_segment(
    app: tauri::AppHandle,
    meeting_id: String,
    segment_index: u32,
    text: String,
) -> Result<(), String> {
    let store = store_of(&app)?;
    store
        .update_segment_text(&meeting_id, segment_index, &text)
        .map_err(store_err)?;
    indexer::submit(&app, IndexJob::Meeting(meeting_id)); // M4-P4b
    Ok(())
}

/// Renames a meeting. The title is free text and deliberately independent of
/// the file an imported meeting came from (that is kept in `source_path`).
#[tauri::command]
#[specta::specta]
pub async fn meetings_rename(
    app: tauri::AppHandle,
    meeting_id: String,
    title: String,
) -> Result<(), String> {
    let store = store_of(&app)?;
    store.set_title(&meeting_id, &title).map_err(store_err)?;
    indexer::submit(&app, IndexJob::Meeting(meeting_id)); // M4-P4b
    Ok(())
}

/// Re-runs the transcription of a finished meeting from its stored audio,
/// optionally with a different model and language (G5; `auto`/`None`: detect). The old
/// transcript stays as a version — see `retranscribe_meeting`.
///
/// lva#522: `range` (ms) transcribes only that part of the recording; the segments keep the
/// absolute times of the recording. An invalid range is `invalid_range`.
#[tauri::command]
#[specta::specta]
pub async fn meetings_retranscribe(
    app: tauri::AppHandle,
    transcription: State<'_, Arc<TranscriptionManager>>,
    meeting_id: String,
    model_id: Option<String>,
    language: Option<String>,
    range: Option<TimeRange>,
) -> Result<(), String> {
    let store = store_of(&app)?;
    let transcription = Arc::clone(&transcription);
    retranscribe_meeting(
        &app,
        store,
        transcription,
        meeting_id,
        model_id,
        language,
        range,
    )
    .await
}

/// lva#522: cuts the recording of a meeting down to `[start_ms, end_ms)` — destructive:
/// the audio outside is deleted for good, transcripts (all versions), speaker turns, notes
/// and parts move with it, the time axis starts at 0:00 afterwards. Returns the new
/// duration in ms and the number of old files that could not be deleted yet (locked; the
/// app retries at start). Error codes: `meeting_busy`, `no_audio`, `audio_missing`,
/// `invalid_range`, `nothing_to_trim`, `trim_changed`, `store_failed`, `wav_*` — see
/// `managers::meetings::trim`.
#[tauri::command]
#[specta::specta]
pub async fn meetings_trim_audio(
    app: tauri::AppHandle,
    meeting_id: String,
    start_ms: u64,
    end_ms: u64,
) -> Result<TrimResult, String> {
    let store = store_of(&app)?;
    let range = TimeRange { start_ms, end_ms };
    tauri::async_runtime::spawn_blocking(move || trim_now(&app, &store, &meeting_id, range))
        .await
        .map_err(|e| format!("trim_failed: {e}"))?
}

#[tauri::command]
#[specta::specta]
pub async fn meetings_get_documents(
    app: tauri::AppHandle,
    meeting_id: String,
) -> Result<Vec<MeetingDocument>, String> {
    let store = store_of(&app)?;
    // #242: Texte von vor dem Benennen zeigen die aktuellen Sprechernamen.
    let names = Relabeler::load(&store, &meeting_id);
    Ok(store
        .get_documents(&meeting_id)
        .map_err(store_err)?
        .into_iter()
        .map(|d| names.document(d))
        .collect())
}

/// Soft-deletes the meeting, then hard-deletes its audio files from disk
/// (Spec A2 — a tombstoned meeting must never leave an orphaned WAV behind).
///
/// lva#538: zuerst reserviert das Loeschen die Besprechung und bringt den Recorder in einen
/// Zustand, in dem ihre Dateien weg duerfen: ein laufender Start in sie endet mit
/// `meeting_not_found` und hat aufgeraeumt, die laufende Aufnahme ist beendet (ohne
/// Enddurchlauf), ein laufender Stopp samt Abschluss ist abgewartet. Die Reservierung haelt bis
/// zum Ende dieses Befehls, also NACH dem Tombstone und dem Entfernen der Dateien: bis dahin
/// nimmt kein Start mehr in diese Besprechung auf. Faellt das Warten aus (`recording_busy`) oder
/// laeuft schon ein Loeschen (`delete_in_progress`), wird NICHTS geloescht: ein Fehler, nie ein
/// stiller Erfolg.
#[tauri::command]
#[specta::specta]
pub async fn meetings_delete(app: tauri::AppHandle, meeting_id: String) -> Result<(), String> {
    delete_or_trash(app, meeting_id, DeleteKind::Legacy).await
}

#[tauri::command]
#[specta::specta]
pub async fn meetings_trash(app: tauri::AppHandle, meeting_id: String) -> Result<(), String> {
    delete_or_trash(app, meeting_id, DeleteKind::Trash).await
}

#[tauri::command]
#[specta::specta]
pub async fn meetings_purge(app: tauri::AppHandle, meeting_id: String) -> Result<(), String> {
    delete_or_trash(app, meeting_id, DeleteKind::Purge).await
}

#[tauri::command]
#[specta::specta]
pub async fn meetings_list_trash(app: tauri::AppHandle) -> Result<Vec<Meeting>, String> {
    store_of(&app)?.list_trash().map_err(store_err)
}

#[tauri::command]
#[specta::specta]
pub async fn meetings_restore(app: tauri::AppHandle, meeting_id: String) -> Result<(), String> {
    store_of(&app)?.restore_meeting(&meeting_id).map_err(store_err)?;
    indexer::submit(&app, IndexJob::Restored(meeting_id));
    Ok(())
}

#[derive(Clone, Copy)]
enum DeleteKind {
    Legacy,
    Trash,
    Purge,
}

fn purge_trashed_meeting(
    store: &MeetingStore,
    meeting_id: &str,
    base: &std::path::Path,
) -> Result<(), String> {
    store
        .purge_trash(meeting_id, |paths| {
            for path in paths.iter().flat_map(|p| {
                std::iter::once(p.clone())
                    .chain(crate::managers::meetings::derived_audio_paths(p))
            }) {
                match std::fs::remove_file(&path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        return Err(anyhow::anyhow!(
                            "meeting_audio_remove_failed: {}",
                            e.kind()
                        ));
                    }
                }
            }
            remove_meeting_dir(base, meeting_id).map_err(anyhow::Error::msg)?;
            Ok(())
        })
        .map_err(store_err)?;
    Ok(())
}

/// Prüft die Vorbedingungen vor der Reservierung und jeder destruktiven Aktion.
fn reserve_meeting_deletion<R>(
    store: &MeetingStore,
    meeting_id: &str,
    kind: DeleteKind,
    reserve_quietly: impl FnOnce() -> Result<R, String>,
    reserve_destructively: impl FnOnce() -> Result<R, String>,
) -> Result<R, String> {
    if matches!(kind, DeleteKind::Purge) && !store.is_in_trash(meeting_id).map_err(store_err)? {
        return Err("meeting_not_in_trash".into());
    }
    if matches!(kind, DeleteKind::Trash)
        && store
            .get_meeting(meeting_id)
            .map_err(store_err)?
            .is_some_and(|m| m.status == "recording")
    {
        return Err("recording_busy".into());
    }
    if matches!(kind, DeleteKind::Trash | DeleteKind::Purge) {
        reserve_quietly()
    } else {
        reserve_destructively()
    }
}

async fn delete_or_trash(
    app: tauri::AppHandle,
    meeting_id: String,
    kind: DeleteKind,
) -> Result<(), String> {
    let store = store_of(&app)?;
    let queue = queue_of(&app)?;
    let _reservation = {
        let store = Arc::clone(&store);
        let recorder = app
            .try_state::<Arc<MeetingRecorderManager>>()
            .map(|state| Arc::clone(&state));
        let id = meeting_id.clone();
        tauri::async_runtime::spawn_blocking(move || {
            reserve_meeting_deletion(
                &store,
                &id,
                kind,
                || recorder.as_ref().map(|r| r.reserve_trash(&id)).transpose(),
                || recorder.as_ref().map(|r| r.reserve_delete(&id)).transpose(),
            )
        })
        .await
        .map_err(|e| format!("meetings_delete panicked: {e}"))??
    };
    // P8a: eine laufende Verarbeitung (Import, Enddurchlauf, Notizen ...) endet,
    // bevor ihre Audiodateien verschwinden. Ohne Auftrag ist das ein leerer Aufruf.
    let _ = job::global().stop(&meeting_id);
    // U7: aus der Warteschlange nehmen (ein laufender Import endet, ein wartender
    // wird nie mehr gestartet).
    queue.forget(&meeting_id);
    if matches!(kind, DeleteKind::Trash) {
        store.trash_meeting(&meeting_id).map_err(store_err)?;
        indexer::submit(&app, IndexJob::Deleted(meeting_id));
        return Ok(());
    }
    if matches!(kind, DeleteKind::Purge) {
        let base = crate::managers::meetings::meetings_data_dir(&app).map_err(store_err)?;
        purge_trashed_meeting(&store, &meeting_id, &base)?;
        indexer::submit(&app, IndexJob::Deleted(meeting_id.clone()));
        super::meeting_voiceprint::forget_meeting(&meeting_id);
        return Ok(());
    }
    let paths = store.soft_delete_meeting(&meeting_id).map_err(store_err)?;
    indexer::submit(&app, IndexJob::Deleted(meeting_id.clone())); // M4-P4b
    super::meeting_voiceprint::forget_meeting(&meeting_id); // Stimmprofile 2a
    delete_audio_files(&paths);
    // #15: der Ordner der Besprechung geht mit (Protokoll als Markdown, Reste ohne
    // DB-Eintrag). Die Besprechung ist hier schon geloescht: ein Fehler wird nur
    // geloggt, damit er das Loeschen nicht rueckgaengig aussehen laesst.
    match crate::managers::meetings::meetings_data_dir(&app) {
        Ok(base) => {
            if let Err(e) = remove_meeting_dir(&base, &meeting_id) {
                log::warn!("meetings_delete: folder of {meeting_id} not removed: {e}");
            }
        }
        Err(e) => log::warn!("meetings_delete: data folder unknown, folder kept: {e}"),
    }
    Ok(())
}

/// Generates the minutes for a finished meeting, following a template, and
/// stores them as a new document version. `template_id`: a template id, `"auto"`
/// (chosen by content) or `None` (the meeting's own choice, else the standard
/// template). The meeting status stays untouched — a failed generation leaves a
/// 'ready' meeting 'ready' and only returns the error. One run per meeting: a
/// second start is refused with `minutes_busy` (P1k, B14). G5: `basis` chooses the
/// transcript version the minutes are written from (default: the active one) and the
/// language they are written in (default: like the transcript).
#[tauri::command]
#[specta::specta]
pub async fn meetings_generate_minutes(
    app: tauri::AppHandle,
    meeting_id: String,
    template_id: Option<String>,
    basis: Option<DocBasis>,
) -> Result<MeetingDocument, String> {
    let store = store_of(&app)?;
    super::meeting_minutes::generate_and_notify(
        &app,
        store,
        &meeting_id,
        template_id.as_deref(),
        &basis.unwrap_or_default(),
    )
    .await
}

/// Where this meeting's minutes were filed as Markdown, if the file is there.
/// The database holds the authoritative copy; this is the convenience copy the
/// generator drops next to the recording so it can be opened without the app.
#[tauri::command]
#[specta::specta]
pub async fn meetings_minutes_file(
    app: tauri::AppHandle,
    meeting_id: String,
) -> Result<Option<String>, String> {
    let path = latest_minutes_file(&app, &meeting_id).map_err(|e| e.to_string())?;
    Ok(path.map(|p| p.to_string_lossy().into_owned()))
}

/// Writes a document the user assembled in the app to a path they picked in
/// the system save dialog — as Markdown, plain text or Word, chosen by the
/// file extension.
///
/// This deliberately does NOT go through the fs plugin from the frontend:
/// its capability scope is limited to `$APPDATA`, so saving into Documents —
/// what the save dialog offers — failed with "not allowed by ACL". The path
/// comes from the user's own choice in a system dialog; re-checking it
/// against an allowlist protects nobody. Writing here also makes Word export
/// possible at all, since a .docx is a ZIP archive rather than text.
#[tauri::command]
#[specta::specta]
pub async fn meetings_export_document(path: String, body: String) -> Result<(), String> {
    let target = std::path::PathBuf::from(&path);
    crate::managers::meetings::export::write_document(&target, &body)
}

/// Imports a local audio/video file or a VTT/SRT subtitle file as a new
/// meeting. Einwilligung (#15): `consent_confirmed = false` wird im Backend
/// bewusst NICHT abgelehnt (Oberflaechen-Gate; nur die Live-Aufnahme prueft
/// `consent_gate` im Recorder), siehe `import_media_file`. G1 (#70): mit `target_meeting_id` fuellt die Datei einen vorhandenen
/// LEEREN Eintrag (Titel, Projekte und Notizen bleiben; der Titel wird nur
/// ersetzt, solange er der vorgeschlagene ist) und kehrt mit dessen Id zurueck;
/// ist das Ziel nicht (mehr) leer, kommt `target_not_empty`.
///
/// U7: Audio und Video werden in die Import-Warteschlange gestellt und der
/// Befehl kehrt SOFORT mit der ID der neuen Besprechung (Status `queued`)
/// zurueck, statt bis zum Ende der Transkription zu laufen: weitere Dateien
/// lassen sich jederzeit hinzufuegen, sie laufen in der Reihenfolge des
/// Hinzufuegens. Untertitel (VTT/SRT) brauchen keine Transkription und sind
/// sofort fertig. Fortschritt, Position und Ende kommen ueber
/// `MeetingEvent::Progress`/`State` und `ImportQueueEvent`.
#[tauri::command]
#[specta::specta]
pub async fn meetings_import_file(
    app: tauri::AppHandle,
    transcription: State<'_, Arc<TranscriptionManager>>,
    path: String,
    consent_confirmed: bool,
    target_meeting_id: Option<String>,
) -> Result<String, String> {
    let store = store_of(&app)?;
    let queue = queue_of(&app)?;
    let path = PathBuf::from(path);
    let consent_at = consent_confirmed.then(|| chrono::Utc::now().timestamp());
    if queue::is_subtitle(&path) {
        let store = Arc::clone(&store);
        if target_meeting_id.is_some() {
            let title = queue::title_from_path(&path);
            return tauri::async_runtime::spawn_blocking(move || {
                import_subtitle_file_into(
                    &store,
                    &title,
                    &path,
                    consent_at,
                    target_meeting_id.as_deref(),
                )
            })
            .await
            .map_err(|e| format!("meetings_import_file panicked: {e}"))?;
        }
        let transcription = Arc::clone(&transcription);
        return import_media_file(&app, store, transcription, path, consent_confirmed).await;
    }
    let source = path
        .to_str()
        .ok_or_else(|| "import_path_invalid".to_string())?
        .to_string();
    let title = queue::title_from_path(&path);
    match target_meeting_id {
        Some(target) => queue.enqueue_into(&target, &title, &source, consent_at),
        None => queue.enqueue(&title, &source, consent_at),
    }
    .map(|meeting| meeting.id)
}

/// lva#208: stellt einen Hörbuch-Teil in die Import-Warteschlange und kehrt sofort
/// mit der ID der Hilfs-Besprechung zurück. Mit `start_ms`/`end_ms` wird nur
/// dieser Abschnitt der Datei transkribiert (Segmentzeiten relativ zum Beginn des
/// Abschnitts). Hörbuch-Aufträge laufen bis zu vier gleichzeitig. Fehler:
/// `import_path_invalid`, `range_invalid` (Ende nicht hinter dem Anfang, nur eine
/// Grenze), `queue_enqueue_failed: …`.
#[tauri::command]
#[specta::specta]
pub async fn meetings_import_audiobook_part(
    app: tauri::AppHandle,
    path: String,
    start_ms: Option<u64>,
    end_ms: Option<u64>,
) -> Result<String, String> {
    let queue = queue_of(&app)?;
    let path = PathBuf::from(path);
    let range = queue::part_range(start_ms, end_ms)?;
    let source = path
        .to_str()
        .ok_or_else(|| "import_path_invalid".to_string())?
        .to_string();
    let title = queue::part_title(&path, range);
    queue
        .enqueue_part(&title, &source, range)
        .map(|meeting| meeting.id)
}

/// lva#208: Stand einer Besprechung (z. B. Hilfs-Auftrag eines Hörbuch-Teils)
/// einzeln abgefragt. `Ok(None)` heißt wirklich "nicht gefunden"; ein
/// Lesefehler ist ein `Err` und darf nie als "fehlt" gelten.
#[tauri::command]
#[specta::specta]
pub async fn meetings_get_status(
    app: tauri::AppHandle,
    meeting_id: String,
) -> Result<Option<String>, String> {
    let store = store_of(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        store
            .get_meeting(&meeting_id)
            .map(|m| m.map(|m| m.status))
            .map_err(|e| format!("meetings_get_status_failed: {e}"))
    })
    .await
    .map_err(|e| format!("meetings_get_status panicked: {e}"))?
}

// M6-P6a: Export einer ganzen Besprechung.

/// Schreibt die Besprechung in eine vom Nutzer gewählte Datei; das Format
/// ergibt sich aus der Endung (`md`, `txt`, `docx`, `html`, `pdf`, `srt`,
/// `vtt`, `json`). `parts` wählt die Teile (SRT/VTT enthalten immer nur das
/// Transkript). Audio wird nie exportiert.
///
/// `pdf` läuft über ein verstecktes WebView2-Fenster (`meetings::pdf`, höchstens
/// 20 s). Ein Fehler beginnt mit `pdf_unavailable`, `pdf_timeout`,
/// `pdf_low_memory` oder `pdf_failed`; daran erkennt die Oberfläche, dass sie
/// „Drucken…" als Rückfall anbieten kann.
#[tauri::command]
#[specta::specta]
pub async fn meetings_export(
    app: tauri::AppHandle,
    meeting_id: String,
    path: String,
    parts: crate::managers::meetings::export::ExportParts,
) -> Result<(), String> {
    let store = store_of(&app)?;
    use crate::managers::meetings::export::{build_bundle, write_export, ExportFormat};
    let store = Arc::clone(&store);
    tauri::async_runtime::spawn_blocking(move || {
        let bundle = build_bundle(&store, &meeting_id)?;
        let target = PathBuf::from(&path);
        write_export(&target, ExportFormat::from_path(&target), &bundle, &parts)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Legt die Besprechung formatiert (HTML + Klartext) in die Zwischenablage.
#[tauri::command]
#[specta::specta]
pub async fn meetings_copy_formatted(
    app: tauri::AppHandle,
    meeting_id: String,
    parts: crate::managers::meetings::export::ExportParts,
) -> Result<(), String> {
    let store = store_of(&app)?;
    use crate::managers::meetings::export::{build_bundle, clipboard_payload};
    use tauri_plugin_clipboard_manager::ClipboardExt;
    let store = Arc::clone(&store);
    let (html, text) = tauri::async_runtime::spawn_blocking(move || {
        build_bundle(&store, &meeting_id).map(|b| clipboard_payload(&b, &parts))
    })
    .await
    .map_err(|e| e.to_string())??;
    app.clipboard()
        .write_html(html, Some(text))
        .map_err(|e| e.to_string())
}

// M6-P6c: Follow-up-Mail.

/// Ausgang eines Follow-up-Entwurfs für `meeting_followup_open`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum FollowupMode {
    /// HTML + Text in die Zwischenablage.
    Copy,
    /// Mailprogramm per `mailto:` öffnen.
    Mailto,
    /// Als .eml-Datei speichern (`path`).
    Eml,
}

/// Erzeugt den Follow-up-Entwurf (B13): eigener Prompt über KI-Notizen, eigene
/// Notizen und Protokoll (soweit vorhanden), sonst das Transkript; das Recipe
/// "Follow-up-E-Mail an ..." ist die Vorlage. Bewusst NICHT über den Chat: der
/// hat eine strenge Belegpflicht und antwortet bei Aufnahmen ohne Beschluss
/// "nicht gefunden". Gleiche Sperren wie der Chat (ein Lauf gleichzeitig, kein
/// lokales CPU-Modell während einer Aufnahme, KI-Notizen haben Vorrang).
/// Empfänger sind die Teilnehmenden ohne die eigene Person (leer, wenn keine
/// bekannt). Fehlercodes: die des Chats (`no_provider`, `no_model`,
/// `memory_low`, `recording_active_cpu`, `chat_busy`, `llm_failed`,
/// `meeting_not_found`, `store_failed`) sowie `followup_no_content` (keine
/// Grundlage, ein neuer Versuch hilft nicht) und `followup_empty` (das Modell
/// lieferte auch im zweiten Versuch keinen Text).
#[tauri::command]
#[specta::specta]
pub async fn meeting_followup_draft(
    app: tauri::AppHandle,
    meeting_id: String,
) -> Result<crate::managers::meetings::mail::MailDraft, String> {
    let store = store_of(&app)?;
    let recorder = recorder_of(&app)?;
    use crate::managers::meetings::chat::controller::{running_flag, CancelFlag, ChatEnv};
    use crate::managers::meetings::followup::{draft_guarded, RunLimits};
    use crate::managers::meetings::mail::participant_recipients;
    let settings = crate::settings::get_settings(&app);
    let (recipients, addressee) = {
        let store = Arc::clone(&store);
        let id = meeting_id.clone();
        let own = settings.meeting_self_emails.clone();
        tauri::async_runtime::spawn_blocking(move || {
            store
                .get_meeting(&id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "meeting_not_found".to_string())?;
            let recipients =
                participant_recipients(&store, &id, &own).map_err(|e| e.to_string())?;
            let addressee = if recipients.names.is_empty() {
                "die Teilnehmenden".to_string()
            } else {
                recipients.names.join(", ")
            };
            Ok::<_, String>((recipients, addressee))
        })
        .await
        .map_err(|e| e.to_string())??
    };
    let local = crate::managers::meetings::llm_call::resolve_provider_coded(&settings)
        .map(|(provider, _, _)| crate::managers::llm::is_local(&provider))
        .unwrap_or(false);
    let env = ChatEnv {
        ctx_tokens: crate::managers::llm::DEFAULT_CONTEXT_TOKENS,
        backend_cpu: local && crate::commands::meeting_chat::local_backend_is_cpu(&app).await,
        recording_active: recorder.is_recording(),
        now: chrono::Utc::now().timestamp(),
        cancel: CancelFlag::default(),
        enhance_running: Arc::new(crate::commands::meeting_chat::enhance_running),
    };
    draft_guarded(
        running_flag(),
        &settings,
        Arc::clone(&store),
        &meeting_id,
        &addressee,
        recipients.emails,
        &env,
        RunLimits::default(),
    )
    .await
    .map_err(|e| {
        log::warn!("Follow-up fehlgeschlagen: {}", e.code);
        e.to_string()
    })
}

/// Gibt einen (im Dialog bearbeiteten) Entwurf aus. `Copy`: HTML + Text in die
/// Zwischenablage. `Mailto`: Mailprogramm öffnen; ist die Adresse zu lang
/// (> 1 800 Zeichen), gehen nur Empfänger und Betreff mit, der Text kommt in
/// die Zwischenablage und das Ergebnis ist `true` (UI: Hinweis "einfügen").
/// `Eml`: Datei nach `path` schreiben (Endung `.eml` wird ergänzt).
/// Fehler: `clipboard_failed`, `mailto_failed` (Kopieren bleibt möglich),
/// `path_missing`, `write_failed`.
#[tauri::command]
#[specta::specta]
pub async fn meeting_followup_open(
    app: tauri::AppHandle,
    draft: crate::managers::meetings::mail::MailDraft,
    mode: FollowupMode,
    path: Option<String>,
) -> Result<bool, String> {
    use crate::managers::meetings::mail::{
        finalize, mailto_url, write_eml, MailDraft, MAILTO_MAX_LEN,
    };
    use tauri_plugin_clipboard_manager::ClipboardExt;
    use tauri_plugin_opener::OpenerExt;
    let d = finalize(&draft);
    let copy = |d: &MailDraft| {
        app.clipboard()
            .write_html(d.body_html.clone(), Some(d.body_text.clone()))
            .map_err(|e| {
                log::warn!("Follow-up: Zwischenablage fehlgeschlagen ({e})");
                "clipboard_failed".to_string()
            })
    };
    match mode {
        FollowupMode::Copy => copy(&d).map(|()| false),
        FollowupMode::Mailto => {
            let (url, clipped) = mailto_url(&d, MAILTO_MAX_LEN);
            if clipped {
                copy(&d)?;
            }
            app.opener().open_url(url, None::<String>).map_err(|e| {
                log::warn!("Follow-up: mailto nicht geöffnet ({e})");
                "mailto_failed".to_string()
            })?;
            Ok(clipped)
        }
        FollowupMode::Eml => {
            let raw = path.unwrap_or_default();
            if raw.trim().is_empty() {
                return Err("path_missing".to_string());
            }
            let mut target = PathBuf::from(raw.trim());
            if target.extension().is_none() {
                target.set_extension("eml");
            }
            let now = chrono::Utc::now();
            let seed = now.timestamp_nanos_opt().unwrap_or_default() as u64;
            let bytes = write_eml(&d, now, seed);
            tauri::async_runtime::spawn_blocking(move || std::fs::write(&target, bytes))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| {
                    log::warn!("Follow-up: .eml nicht geschrieben ({e})");
                    "write_failed".to_string()
                })?;
            Ok(false)
        }
    }
}

/// Einstellung `meeting_self_emails` ("Meine E-Mail-Adressen"): gespeichert
/// wird die bereinigte Liste (klein geschrieben, nur brauchbare, ohne Dubletten).
#[tauri::command]
#[specta::specta]
pub fn change_meeting_self_emails_setting(
    app: tauri::AppHandle,
    emails: Vec<String>,
) -> Result<(), String> {
    let mut settings = crate::settings::get_settings(&app);
    settings.meeting_self_emails = crate::managers::meetings::mail::normalize_self_emails(&emails);
    crate::settings::write_settings(&app, settings);
    Ok(())
}

// M5-P5b: Aufnahme aus einem Kalendertermin.

/// Startet eine Aufnahme mit dem Bezug zu einem Termin: Titel = was der Nutzer
/// eingegeben hat, sonst der Termintitel; Vorlage = die der letzten Besprechung
/// derselben Serie (UID), sonst die Standardvorlage; danach Verknuepfung und
/// Teilnehmenden-Schnappschuss. `meetings_start` bleibt unveraendert.
///
/// `link_mode`: `prompt` (Hinweisfenster, Terminkarte; Standard) oder `auto`
/// (Titelvorschlag der Aufnahmekarte). `app_key` gehoert der Erkennung (P5c) und
/// wird bis dahin nicht gelesen. Ohne bestaetigte Einwilligung startet nichts
/// (`consent_required` vom Recorder). Fehler NACH dem Start (Verknuepfung,
/// Vorlage) kippen die laufende Aufnahme nicht; sie stehen im Log. G1 (#70):
/// `target_meeting_id` wie bei `meetings_start` (Aufnahme in einen leeren Eintrag).
/// G2 (#497): `notice_token` wie bei `meetings_start`; das Hinweisfenster hat keinen
/// Startdialog und uebergibt keins.
#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn meetings_start_from_event(
    app: tauri::AppHandle,
    event_key: Option<String>,
    app_key: Option<String>,
    consent_confirmed: bool,
    capture_system: bool,
    title: Option<String>,
    link_mode: Option<String>,
    target_meeting_id: Option<String>,
    notice_token: Option<String>,
) -> Result<Meeting, String> {
    let store = store_of(&app)?;
    let recorder = recorder_of(&app)?;
    use crate::managers::calendar::service::{finish_start, plan_start};
    let _ = app_key; // P5c
    let linked_by = match link_mode.as_deref() {
        Some("auto") => "auto",
        _ => "prompt",
    };
    let recorder = Arc::clone(&recorder);
    let store = Arc::clone(&store);
    let meeting = tauri::async_runtime::spawn_blocking(move || {
        let plan = plan_start(&store, event_key.as_deref(), title.as_deref())?;
        let meeting = recorder.start_for_event(
            plan.title.clone(),
            consent_confirmed,
            capture_system,
            target_meeting_id.as_deref(),
            plan.event.as_ref(),
            notice_token.as_deref(),
        )?;
        let now = chrono::Utc::now().timestamp_millis();
        for problem in finish_start(&store, &meeting.id, &plan, linked_by, now) {
            log::warn!("meetings_start_from_event: {problem}");
        }
        Ok::<Meeting, String>(meeting)
    })
    .await
    .map_err(|e| format!("meetings_start_from_event panicked: {e}"))??;
    crate::meeting_prompt::close(&app);
    Ok(meeting)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purge_of_live_recording_keeps_capture_and_pipeline_untouched() {
        use crate::managers::meetings::lifecycle::{DeleteStep, RunCore};
        use crate::managers::meetings::store::MeetingSource;
        use std::cell::Cell;
        use std::time::Instant;

        let dir = tempfile::tempdir().unwrap();
        let store = MeetingStore::open_at(&dir.path().join("meetings.db")).unwrap();
        let meeting = store
            .create_meeting("Synthetic live recording", MeetingSource::Live, Some(1))
            .unwrap();
        let core = RunCore::new();
        let starting = core.begin_start(None, Some(&meeting.id)).unwrap();
        core.publish_started(&starting, &meeting.id, "synthetic pipeline")
            .unwrap();
        drop(starting);
        let pipeline_aborted = Cell::new(false);
        let quiet_reservation_called = Cell::new(false);

        let result = reserve_meeting_deletion(
            &store,
            &meeting.id,
            DeleteKind::Purge,
            || {
                quiet_reservation_called.set(true);
                core.reserve_trash(&meeting.id)
            },
            || {
                core.reserve_delete(&meeting.id)?;
                if let DeleteStep::Running(_, ticket) =
                    core.delete_step(&meeting.id, Instant::now())?
                {
                    pipeline_aborted.set(true);
                    drop(ticket.finish());
                }
                Ok(())
            },
        );

        assert_eq!(result, Err("meeting_not_in_trash".to_string()));
        assert!(!quiet_reservation_called.get(), "Prüfung vor Reservierung");
        assert!(!pipeline_aborted.get());
        assert_eq!(
            core.with_session(|s| s.copied()),
            Some("synthetic pipeline")
        );
        assert_eq!(
            store.get_meeting(&meeting.id).unwrap().unwrap().status,
            "recording"
        );
        // Keine liegengebliebene Reservierung nach dem abgewiesenen Purge.
        core.reserve_delete(&meeting.id).unwrap();
        core.release_delete(&meeting.id);
    }

    #[test]
    fn purge_of_trashed_meeting_uses_reservation_without_recorder_cleanup() {
        use crate::managers::meetings::lifecycle::RunCore;
        use crate::managers::meetings::store::{MeetingSource, MeetingStatus};

        let dir = tempfile::tempdir().unwrap();
        let store = MeetingStore::open_at(&dir.path().join("meetings.db")).unwrap();
        let meeting = store
            .create_meeting("Synthetic trash", MeetingSource::Live, Some(1))
            .unwrap();
        store.set_status(&meeting.id, MeetingStatus::Ready).unwrap();
        store.trash_meeting(&meeting.id).unwrap();
        let core = RunCore::<()>::new();

        reserve_meeting_deletion(
            &store,
            &meeting.id,
            DeleteKind::Purge,
            || core.reserve_trash(&meeting.id),
            || panic!("Purge darf den Recorder nicht destruktiv aufräumen"),
        )
        .unwrap();
        assert_eq!(
            core.begin_start(None, Some(&meeting.id)).err(),
            Some("meeting_not_found".to_string())
        );
        core.release_delete(&meeting.id);
        assert!(core.begin_start(None, Some(&meeting.id)).is_ok());
    }

    #[test]
    fn purge_errors_keep_the_trash_entry_and_allow_retry() {
        use crate::managers::meetings::search::chunking::ChunkSource;
        use crate::managers::meetings::search::index::tests::{draft, state};
        use crate::managers::meetings::store::{MeetingSource, MeetingStatus};

        // Ein Verzeichnis am Dateipfad scheitert unter Windows und Unix,
        // ohne Berechtigungen oder echte Audiodaten vorauszusetzen.
        for failure in [
            "audio",
            "derived_audio",
            "folder",
            "index",
            "index_already_removed",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let store = MeetingStore::open_at(&dir.path().join("meetings.db")).unwrap();
            let meeting = store
                .create_meeting("Synthetic purge", MeetingSource::Live, Some(1))
                .unwrap();
            store.set_status(&meeting.id, MeetingStatus::Ready).unwrap();
            let audio = dir.path().join("mic.wav");
            let derived = dir.path().join("mic_aec.wav");
            let folder = dir.path().join(&meeting.id);
            std::fs::write(&audio, b"synthetic audio").unwrap();
            std::fs::write(&derived, b"synthetic derived audio").unwrap();
            store
                .set_audio_paths(&meeting.id, audio.to_str(), None, Some(1000))
                .unwrap();
            let chunks = store
                .replace_meeting_chunks(
                    &meeting.id,
                    &[ChunkSource::Title],
                    &[draft(ChunkSource::Title, "Synthetic purge")],
                    &state("lexical"),
                )
                .unwrap();
            store
                .put_vectors("synthetic", &[(chunks[0], vec![1.0, 0.0])])
                .unwrap();
            let index_counts = || {
                store
                    .get_connection()
                    .unwrap()
                    .query_row(
                        "SELECT (SELECT COUNT(*) FROM meeting_chunks),
                            (SELECT COUNT(*) FROM meeting_chunk_vectors)",
                        [],
                        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
                    )
                    .unwrap()
            };
            store.trash_meeting(&meeting.id).unwrap();
            let blocked = match failure {
                "audio" => &audio,
                "derived_audio" => &derived,
                _ => &folder,
            };
            let index_failure = failure.starts_with("index");
            if index_failure {
                std::fs::create_dir(&folder).unwrap();
                std::fs::write(folder.join("synthetic.txt"), b"synthetic content").unwrap();
                store
                    .get_connection()
                    .unwrap()
                    .execute_batch(
                        "CREATE TRIGGER fail_purge_index BEFORE DELETE ON meeting_chunks
                     BEGIN SELECT RAISE(ABORT, 'synthetic index failure'); END;",
                    )
                    .unwrap();
            } else if failure == "folder" {
                std::fs::write(blocked, b"synthetic obstruction").unwrap();
            } else {
                std::fs::remove_file(blocked).unwrap();
                std::fs::create_dir(blocked).unwrap();
            }

            let error = purge_trashed_meeting(&store, &meeting.id, dir.path()).unwrap_err();
            assert!(error.starts_with("store_failed:"), "{failure}: {error}");
            let trash = store.list_trash().unwrap();
            assert_eq!(trash.len(), 1, "{failure}: Papierkorbeintrag behalten");
            assert_eq!(trash[0].id, meeting.id);
            assert_eq!(trash[0].mic_audio_path.as_deref(), audio.to_str());
            assert_eq!(index_counts(), (1, 1));
            assert!(store.index_state(&meeting.id).unwrap().is_some());
            assert!(store.search_index_is_consistent().unwrap());

            if index_failure {
                assert!(!audio.exists(), "Audio vor der Indexloeschung entfernt");
                assert!(!derived.exists(), "Abgeleitetes Audio ebenfalls entfernt");
                assert!(!folder.exists(), "Besprechungsordner ebenfalls entfernt");
                store
                    .get_connection()
                    .unwrap()
                    .execute_batch("DROP TRIGGER fail_purge_index;")
                    .unwrap();
                if failure == "index_already_removed" {
                    // Auch eine zwischen den Versuchen bereits erfolgte
                    // Indexbereinigung darf den zweiten Lauf nicht verhindern.
                    store
                        .get_connection()
                        .unwrap()
                        .execute_batch(
                            "DELETE FROM meeting_chunks;
                             DELETE FROM meeting_index_state;",
                        )
                        .unwrap();
                    assert_eq!(index_counts(), (0, 0));
                    assert!(store.index_state(&meeting.id).unwrap().is_none());
                }
            } else if failure == "folder" {
                std::fs::remove_file(blocked).unwrap();
            } else {
                std::fs::remove_dir(blocked).unwrap();
            }
            // Bereits entfernte Dateien sind beim Wiederholen kein Fehler.
            purge_trashed_meeting(&store, &meeting.id, dir.path()).unwrap();
            assert!(store.list_trash().unwrap().is_empty());
            assert!(store.restore_meeting(&meeting.id).is_err());
            assert_eq!(index_counts(), (0, 0));
            assert!(store.index_state(&meeting.id).unwrap().is_none());
            assert!(store.search_index_is_consistent().unwrap());
            assert!(!audio.exists());
            assert!(!derived.exists());
            assert!(!folder.exists());
        }
    }

    #[test]
    fn missing_meetings_state_becomes_a_readable_code_not_a_tauri_extraction_error() {
        assert_eq!(
            require_managed::<Arc<MeetingStore>>(None).err(),
            Some("meetings_unavailable".to_string())
        );
        assert_eq!(require_managed(Some(7)), Ok(7));
    }

    #[test]
    fn database_errors_follow_the_code_colon_detail_convention() {
        let message = store_err(anyhow::anyhow!("no such table: transcripts"));
        assert_eq!(message, "store_failed: no such table: transcripts");
        // Der Code vor dem ersten Doppelpunkt ist, was die Oberflaeche auswertet.
        assert_eq!(message.split(':').next().unwrap().trim(), "store_failed");
    }

    /// Kein Befehl dieser Datei darf Store, Recorder oder Warteschlange noch ueber
    /// einen `State`-Parameter beziehen: fehlt der Zustand (Store nicht geoeffnet),
    /// ist die Fehlermeldung sonst wieder der Tauri-Extraktionsfehler.
    #[test]
    fn no_command_here_takes_the_meetings_state_as_a_state_parameter() {
        let source = include_str!("meetings.rs");
        let production = source.split("#[cfg(test)]").next().unwrap();
        for needle in [
            concat!("State<'_, ", "Arc<MeetingStore>>"),
            concat!("State<'_, ", "Arc<MeetingRecorderManager>>"),
            concat!("State<'_, ", "Arc<ImportQueue>>"),
        ] {
            assert!(
                !production.contains(needle),
                "{needle} gefunden: require_managed ueber try_state benutzen"
            );
        }
    }
}
