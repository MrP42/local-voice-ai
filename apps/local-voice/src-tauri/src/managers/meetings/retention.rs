//! M8 meetings: audio retention policy and the hard-delete cascade (Spec A2).
//!
//! `retention_until` is pure — it only decides *when* a meeting's audio
//! expires, never touches the filesystem or the store. `purge_due_audio` and
//! `delete_audio_files` do the actual I/O: the former sweeps the store for
//! meetings whose `audio_retention_until` is in the past (startup + the
//! `AfterMinutes` fast path right after a protocol is generated), the latter
//! is the shared file-deletion primitive also used by the soft-delete
//! cascade (a tombstoned meeting must never leave an orphaned WAV behind).

use log::warn;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::store::MeetingStore;

pub(super) static RECORDINGS_STARTED: AtomicUsize = AtomicUsize::new(0);
pub(super) static IMPORTS_REFUSED: AtomicUsize = AtomicUsize::new(0);

/// Nur im eigenen, geprüften Ordner dekodieren. So erreicht auch der
/// Löschlauf nach einem Absturz die WAV des Decoders.
pub(super) fn media_dir(store: &MeetingStore, id: &str) -> Result<std::path::PathBuf, String> {
    let path = super::trim::meeting_dir(store, id).ok_or("meeting_dir_failed")?;
    std::fs::create_dir_all(&path).map_err(|_| "meeting_dir_failed")?;
    super::trim::open_folder(store, id).map_err(|_| "meeting_dir_failed")?;
    Ok(path)
}

/// How long a meeting's audio survives after the meeting ends.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum MeetingAudioRetention {
    /// Delete the audio as soon as a minutes document exists for the
    /// meeting (the spec default — the transcript plus protocol are the
    /// durable record, the raw audio is not).
    AfterMinutes,
    /// Keep the audio for a fixed number of days after the meeting ended.
    Days(u32),
    /// Never delete the audio automatically.
    Forever,
}

const SECONDS_PER_DAY: i64 = 86_400;

/// Pure: determines the audio's expiry timestamp, or `None` if it must not
/// be deleted (yet). `AfterMinutes` only expires once a minutes document
/// exists — before that, `has_minutes` is `false` and the audio is kept
/// indefinitely, same as `Forever`.
pub fn retention_until(
    policy: &MeetingAudioRetention,
    now_unix: i64,
    ended_at: i64,
    has_minutes: bool,
) -> Option<i64> {
    match policy {
        MeetingAudioRetention::AfterMinutes => has_minutes.then_some(now_unix),
        MeetingAudioRetention::Days(days) => Some(ended_at + (*days as i64) * SECONDS_PER_DAY),
        MeetingAudioRetention::Forever => None,
    }
}

/// Permanent, even when the same person consents again. Also used inside
/// the planning gate's read and write transactions.
pub(crate) fn revoked(conn: &rusqlite::Connection, id: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM meetings WHERE id = ?1 AND audio_state = 'revoked')",
        [id],
        |r| r.get(0),
    )
}

pub(crate) fn check_access(store: &MeetingStore, id: &str) -> Result<(), String> {
    let conn = store.get_connection().map_err(|_| "store_failed")?;
    if revoked(&conn, id).map_err(|_| "store_failed")? {
        return Err("nur_notizen: abgelehnt".into());
    }
    Ok(())
}

pub(crate) fn locked(store: &MeetingStore, id: &str) -> anyhow::Result<bool> {
    Ok(store.get_connection()?.query_row(
        "SELECT audio_state <> 'kept' FROM meetings WHERE id = ?1 AND deleted_at IS NULL",
        [id],
        |r| r.get(0),
    )?)
}

#[derive(Clone, Copy, PartialEq)]
enum Removal {
    Temporary,
    Audio,
    Revoked,
}

/// Never interpret a database path or the original import as a deletion target.
/// The app owns the WAVs in this one folder, including obsolete and unfinished trims.
fn remove_tracks(
    store: &MeetingStore,
    id: &str,
    removal: Removal,
    app: Option<&tauri::AppHandle>,
) -> (u32, bool) {
    use super::trim::{open_folder, Unusable};
    use tauri::Manager;
    let home = match open_folder(store, id) {
        Ok(home) => home,
        Err(Unusable::Missing) => return (0, true),
        Err(_) => return (0, false),
    };
    let mut deleted = 0;
    let mut complete = true;
    let mut dirs = vec![(home.dir.try_clone(), home.path.clone())];
    while let Some((dir, path)) = dirs.pop() {
        let Ok(dir) = dir else {
            complete = false;
            continue;
        };
        let Ok(entries) = dir.entries() else {
            complete = false;
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                complete = false;
                continue;
            };
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if removal == Removal::Temporary
                && !(name.starts_with("lva-media-") && name.ends_with(".wav"))
            {
                continue;
            }
            if path == home.path
                && name
                    .strip_prefix("trim-")
                    .is_some_and(|s| ulid::Ulid::from_string(s).is_ok())
            {
                match home.open_trim(name.as_ref()) {
                    Ok(trim) => dirs.push((Ok(trim), path.join(name))),
                    Err(_) => complete = false,
                }
                continue;
            }
            let audio =
                name.ends_with(".wav") || name.ends_with(".wav.tmp") || name.ends_with(".wav.part");
            let derived = matches!(
                name,
                "transcript_live.json" | "transcript_live.json.tmp" | "protokoll.md"
            ) || (name.starts_with("protokoll_") && name.ends_with(".md"));
            if audio || (removal == Removal::Revoked && derived) {
                if let Some(app) = app {
                    let _ = app.asset_protocol_scope().forbid_file(path.join(name));
                }
                match dir.remove_file(name) {
                    Ok(()) => deleted += 1,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                    Err(_) => complete = false,
                }
            }
        }
    }
    (deleted, complete)
}

/// Mark first, unlink second. The pending marker survives a crash or a locked
/// file. A concurrent revocation upgrades a tone-only request and must win.
pub(crate) fn delete_audio(
    store: &MeetingStore,
    id: &str,
    app: Option<&tauri::AppHandle>,
) -> anyhow::Result<(u32, bool)> {
    use tauri::{Emitter, Manager};
    let conn = store.get_connection()?;
    conn.execute(
        "UPDATE meetings SET audio_state = 'deleted'
         WHERE id = ?1 AND deleted_at IS NULL AND audio_state = 'kept'
           AND (mic_audio_path IS NOT NULL OR system_audio_path IS NOT NULL)",
        [id],
    )?;
    let (state, pending): (String, bool) = conn.query_row(
        "SELECT audio_state, audio_retention_until IS 0 FROM meetings
         WHERE id = ?1 AND (deleted_at IS NULL OR audio_state <> 'kept')",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if state == "kept" || !pending {
        return Ok((0, true));
    }
    let withdrawn = state == "revoked";
    if withdrawn {
        crate::managers::people::prep::cache_clear();
        crate::commands::meeting_voiceprint::forget_meeting(id);
        let _ = super::job::global().stop(id);
    }
    if let Some(app) = app {
        let _ = app.emit("meeting-audio-removed", (id, withdrawn));
    }
    let removal = if withdrawn {
        Removal::Revoked
    } else {
        Removal::Audio
    };
    // ffmpeg, ein Zuschnitt oder eine begonnene Kopie kann die Datei nach dem
    // ersten Durchlauf noch anlegen, auch beim reinen Tonlöschen. Erst nach Ende
    // des Auftrags quittieren; bis dahin bleibt der Marker für den nächsten Lauf.
    let writing = super::job::global().is_running(id);
    let (deleted, complete) = remove_tracks(store, id, removal, app);
    // lva#1344: auch die Kopien der Aufnahmen, aus denen importiert wurde.
    let (kopien, ohne_rest) = super::aufnahmequellen::kopien_loeschen(store, id);
    let ohne_rest = ohne_rest && (!withdrawn || super::aufnahmequellen::nach_loeschen(store));
    let (deleted, complete) = (deleted + kopien, complete && ohne_rest);
    // Sicherungen vor Migrationen tragen widerrufene Inhalte weiter (Codex H2).
    let backups = !withdrawn || store.remove_migration_backups().is_ok();
    let complete = complete && backups && !writing && !super::job::global().is_running(id);
    if !complete {
        if let (Some(app), Some(folder)) = (app, super::trim::meeting_dir(store, id)) {
            app.asset_protocol_scope().forbid_directory(folder, true)?;
        }
    } else {
        conn.execute(
            "UPDATE meetings SET audio_retention_until = NULL WHERE id = ?1 AND audio_state = ?2",
            [id, &state],
        )?;
    }
    Ok((deleted, complete))
}

// Apply the cap to older recordings too. After a crash the start is the
// earliest possible end time. Never extend a shorter, existing deadline.
fn prepare_startup(store: &MeetingStore) -> anyhow::Result<()> {
    let conn = store.get_connection()?;
    conn.execute(
        "UPDATE meetings SET audio_retention_until = min(
             coalesce(audio_retention_until, 9223372036854775807),
             coalesce(ended_at, capture_started_at, created_at) + 86400),
             audio_state = CASE WHEN EXISTS (SELECT 1 FROM meeting_documents
                 WHERE meeting_id = meetings.id AND kind = 'minutes')
                 THEN 'deleted' ELSE 'kept' END
         WHERE source IN ('live','youtube') AND deleted_at IS NULL AND audio_state = 'kept'
           AND (mic_audio_path IS NOT NULL OR system_audio_path IS NOT NULL)",
        [],
    )?;
    Ok(())
}

fn cleanup_temporary(store: &MeetingStore) -> anyhow::Result<()> {
    let conn = store.get_connection()?;
    // Der TempPath-Guard konnte nach einem Absturz nicht mehr laufen. Auch
    // bei weiter aufbewahrtem Ton gehören Dekodierkopien nicht zum Bestand.
    let mut stmt = conn.prepare("SELECT id FROM meetings WHERE source IN ('import','youtube')")?;
    let mut failed = 0;
    for id in stmt.query_map([], |row| row.get::<_, String>(0))? {
        let id = id?;
        if !super::job::global().is_running(&id)
            && !remove_tracks(store, &id, Removal::Temporary, None).1
        {
            failed += 1;
        }
    }
    anyhow::ensure!(failed == 0, "temporary audio deletions pending: {failed}");
    Ok(())
}

// Der Recorder setzt vor dem Abschluss den Status auf „processing“. Fehlt
// danach die Endzeit, zählt der tatsächliche Aufnahmestart. Nur bei Altbeständen
// ohne beide Zeitpunkte bleibt die frühere Anlage als sichere Untergrenze.
fn repair_deadlines(store: &MeetingStore) -> anyhow::Result<()> {
    store.get_connection()?.execute(
        "UPDATE meetings SET audio_retention_until = coalesce(ended_at, capture_started_at, created_at) + 86400
         WHERE source IN ('live','youtube') AND status <> 'recording' AND deleted_at IS NULL
           AND audio_state = 'kept' AND audio_retention_until IS NULL
           AND (mic_audio_path IS NOT NULL OR system_audio_path IS NOT NULL)",
        [],
    )?;
    Ok(())
}

pub(crate) fn start(app: &tauri::AppHandle, store: &std::sync::Arc<MeetingStore>) {
    let app = app.clone();
    let store = store.clone();
    let mut prepared = false;
    let mut cleaned = false;
    let mut run = move || {
        let started = RECORDINGS_STARTED.swap(0, Ordering::Relaxed);
        let refused = IMPORTS_REFUSED.swap(0, Ordering::Relaxed);
        if started + refused > 0 {
            log::info!("meetings: recordings started: {started}, imports refused: {refused}");
        }
        let deadlines = if prepared {
            repair_deadlines(&store)
        } else {
            prepare_startup(&store)
        };
        prepared |= deadlines.is_ok();
        cleaned = cleaned || cleanup_temporary(&store).is_ok();
        // lva#1344: Kopien geloeschter Gespraeche, die beim Loeschen noch in Gebrauch waren.
        let _ = super::aufnahmequellen::nachholen(&store);
        // Sweep one tick ahead so the polling interval does not extend the cap.
        if sweep(&store, chrono::Utc::now().timestamp() + 10, Some(&app)).is_err()
            || deadlines.is_err()
            || !cleaned
        {
            warn!("meetings: audio deletion sweeps failed: 1");
        }
    };
    run();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(10));
        run();
    });
}

pub fn purge_due_audio(store: &MeetingStore, now_unix: i64) -> anyhow::Result<u32> {
    sweep(store, now_unix, None)
}

pub(crate) fn sweep(
    store: &MeetingStore,
    now_unix: i64,
    app: Option<&tauri::AppHandle>,
) -> anyhow::Result<u32> {
    let mut deleted = 0;
    let mut failed = 0;
    for meeting in store.meetings_with_due_audio(now_unix)? {
        if meeting.deleted_at.is_none()
            && !locked(store, &meeting.id)?
            && store.audiobook_retains_audio(&meeting.id)?
        {
            continue;
        }
        match delete_audio(store, &meeting.id, app) {
            Ok((n, complete)) => {
                deleted += n;
                failed += u32::from(!complete);
            }
            Err(_) => failed += 1,
        }
    }
    if failed > 0 {
        warn!("meetings: audio deletion pending: {failed}");
    }
    Ok(deleted)
}

/// Hard-deletes the given audio files from disk unconditionally. Used by the
/// soft-delete cascade (`meetings_delete`), which already nulled the DB
/// paths as part of `soft_delete_meeting`'s own transaction and so has no
/// path state left to keep on a failed deletion — unlike `purge_due_audio`,
/// there is nothing here to retry from. A file that is already missing is
/// not an error — deleting is idempotent. Returns the number of files
/// actually removed.
pub fn delete_audio_files(paths: &[String]) -> u32 {
    paths
        .iter()
        .flat_map(|p| std::iter::once(p.clone()).chain(super::derived_audio_paths(p)))
        .filter(|p| std::fs::remove_file(p).is_ok())
        .count() as u32
}

/// #15: der Ordner einer geloeschten Besprechung (`<meetings>/<id>`). `meetings_delete`
/// loeschte bisher nur die Audiodateien aus der Datenbank; der Ordner blieb mit
/// allem, was die App daneben ablegt (Protokoll als Markdown, `import.wav` ohne
/// DB-Eintrag, Reste), fuer immer liegen. Gibt `Ok(true)` zurueck, wenn er
/// entfernt wurde, `Ok(false)`, wenn es ihn nicht gab. Eine `meeting_id`, die kein
/// einzelner Ordnername ist (`..`, Trennzeichen, leer, absolut), wird abgelehnt,
/// ohne etwas zu loeschen: die ID kommt zwar aus der Datenbank, aber ein
/// `remove_dir_all` auf einem zusammengesetzten Pfad prueft sich selbst.
pub fn remove_meeting_dir(base: &std::path::Path, meeting_id: &str) -> Result<bool, String> {
    use std::path::Component;
    let mut parts = std::path::Path::new(meeting_id).components();
    let one_name = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(_)), None)
    );
    // Auch ein Rueckwaertsstrich (unter Linux ein gueltiger Name) zaehlt als Trenner:
    // die IDs sind ULIDs, nie etwas anderes.
    if !one_name || meeting_id.contains(['/', '\\']) {
        return Err("meeting_dir_invalid_id".to_string());
    }
    match std::fs::remove_dir_all(base.join(meeting_id)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        // Nur der Pfad im Detail, nie Inhalt (Log-Datenschutz).
        Err(e) => Err(format!("meeting_dir_remove_failed: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::super::store::MeetingSource;
    use super::*;

    fn store() -> (MeetingStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("meetings.db");
        let s = MeetingStore::open_at(&path).unwrap();
        (s, dir)
    }

    #[test]
    fn withdrawal_while_decoding_blocks_the_late_import_even_after_consent() {
        use crate::managers::planning::{self, testhilfe as th};
        let (s, _dir) = store();
        let id = s
            .create_meeting("T", MeetingSource::Import, None)
            .unwrap()
            .id;
        let (plan, _) = th::plan_fuer_besprechung(&s, &id, "decode", true);
        planning::tor_pruefen_besprechung(&s, &id).unwrap();
        let job = super::super::job::global()
            .try_start(&id, std::sync::Arc::new(|_| {}))
            .unwrap();
        let dir = media_dir(&s, &id).unwrap();
        let temp = crate::media::temporary_wav(&dir).unwrap().keep().unwrap();
        planning::einwilligung_setzen(&s, &th::widerruf(&plan.id, th::ANNA), th::NOW + 1).unwrap();
        assert_eq!(delete_audio(&s, &id, None).unwrap(), (1, false));
        assert!(!temp.exists());
        assert!(job.handle().is_stopped());
        let late = dir.join("import.wav");
        std::fs::write(&late, b"RIFF").unwrap();
        drop(job);
        assert_eq!(purge_due_audio(&s, 1).unwrap(), 1);
        assert!(!late.exists());
        planning::einwilligung_setzen(&s, &th::zustimmung(&plan.id, th::ANNA), th::NOW + 2)
            .unwrap();
        assert!(planning::tor_pruefen_besprechung(&s, &id).is_err());
        assert!(s
            .set_audio_paths(&id, Some("import.wav"), None, None)
            .is_err());
    }

    /// Codex H1 zu PR 1222: Auch beim reinen Tonlöschen darf ein laufender Auftrag
    /// (z. B. ein Zuschnitt mit offenem Ausgabestrom) die Löschung nicht vorzeitig
    /// quittieren. Der Marker bleibt, bis der Auftrag endet und der Rest weg ist.
    #[test]
    fn deleting_audio_waits_for_a_running_trim_before_it_confirms() {
        let (s, _dir) = store();
        let id = s.create_meeting("T", MeetingSource::Live, None).unwrap().id;
        let dir = media_dir(&s, &id).unwrap();
        let mic = dir.join("mic.wav");
        std::fs::write(&mic, b"RIFF").unwrap();
        s.begin_capture(&id, Some(&mic.to_string_lossy()), None)
            .unwrap();
        let job = super::super::job::global()
            .try_start(&id, std::sync::Arc::new(|_| {}))
            .unwrap();
        assert_eq!(delete_audio(&s, &id, None).unwrap(), (1, false));
        assert!(!mic.exists());
        assert!(
            !job.handle().is_stopped(),
            "Tonlöschen bricht keinen Auftrag ab"
        );
        let pending = |s: &MeetingStore| -> bool {
            s.get_connection()
                .unwrap()
                .query_row(
                    "SELECT audio_retention_until IS 0 FROM meetings WHERE id = ?1",
                    [&id],
                    |r| r.get(0),
                )
                .unwrap()
        };
        assert!(pending(&s), "Marker bleibt, solange geschrieben wird");
        // Der Zuschnitt legt seine Ausgabe noch nach der ersten Runde an.
        let late = dir.join("mic_trim.wav.part");
        std::fs::write(&late, b"RIFF").unwrap();
        assert_eq!(purge_due_audio(&s, 1).unwrap(), 1);
        assert!(!late.exists());
        assert!(
            pending(&s),
            "noch nicht quittiert, der Auftrag läuft weiter"
        );
        let late = dir.join("mic_trim.wav");
        std::fs::write(&late, b"RIFF").unwrap();
        drop(job);
        assert_eq!(purge_due_audio(&s, 1).unwrap(), 1);
        assert!(!late.exists());
        assert!(!pending(&s));
    }

    /// Codex H2 zu PR 1222: Eine Sicherung vor der Migration enthält das Transkript.
    /// Der Widerruf entfernt sie, das reine Tonlöschen lässt sie stehen.
    #[test]
    fn a_withdrawal_removes_migration_backups_but_plain_audio_deletion_keeps_them() {
        use crate::managers::planning::{self, testhilfe as th};
        let (s, dir) = store();
        let backup = dir.path().join("meetings.db.bak-v26");
        let stale = dir.path().join("meetings.db.bak-v25.4711.tmp");
        let other = dir.path().join("andere.db.bak-v26");
        for f in [&backup, &stale, &other] {
            std::fs::write(f, b"SQLite format 3").unwrap();
        }

        let plain = s.create_meeting("T", MeetingSource::Live, None).unwrap().id;
        let mic = media_dir(&s, &plain).unwrap().join("mic.wav");
        std::fs::write(&mic, b"RIFF").unwrap();
        s.begin_capture(&plain, Some(&mic.to_string_lossy()), None)
            .unwrap();
        assert_eq!(delete_audio(&s, &plain, None).unwrap(), (1, true));
        assert!(backup.exists() && stale.exists());

        let id = s.create_meeting("T", MeetingSource::Live, None).unwrap().id;
        let (plan, _) = th::plan_fuer_besprechung(&s, &id, "backup", true);
        planning::tor_pruefen_besprechung(&s, &id).unwrap();
        let mic = media_dir(&s, &id).unwrap().join("mic.wav");
        std::fs::write(&mic, b"RIFF").unwrap();
        s.begin_capture(&id, Some(&mic.to_string_lossy()), None)
            .unwrap();
        planning::einwilligung_setzen(&s, &th::widerruf(&plan.id, th::ANNA), th::NOW + 1).unwrap();
        assert_eq!(delete_audio(&s, &id, None).unwrap(), (1, true));
        assert!(!backup.exists());
        assert!(!stale.exists());
        assert!(other.exists(), "nur die Sicherungen dieser Datenbank");
    }

    #[test]
    fn resetting_the_appointment_preserves_audio_but_explicit_open_revokes() {
        use crate::managers::planning::{self, testhilfe as th};
        let (s, _dir) = store();
        let id = s.create_meeting("T", MeetingSource::Live, None).unwrap().id;
        let (plan, _) = th::plan_fuer_besprechung(&s, &id, "reset", true);
        planning::tor_pruefen_besprechung(&s, &id).unwrap();
        s.begin_capture(&id, Some("mic.wav"), None).unwrap();
        planning::identitaet_loesen(&s, &plan.id, th::NOW + 1).unwrap();
        assert!(!locked(&s, &id).unwrap());
        assert!(planning::tor_pruefen_besprechung(&s, &id).is_err());
        let open = planning::einwilligungen(&s, &plan.id).unwrap().remove(0);
        planning::einwilligung_setzen(&s, &th::zustimmung(&plan.id, &open.person), th::NOW + 2)
            .unwrap();
        planning::einwilligung_setzen(&s, &open, th::NOW + 3).unwrap();
        assert!(revoked(&s.get_connection().unwrap(), &id).unwrap());
    }

    #[test]
    fn migration_honours_a_past_withdrawal_only_for_recordings_already_bound() {
        use super::super::store::MIGRATIONS;
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        let migrations = rusqlite_migration::Migrations::new(MIGRATIONS.to_vec());
        let vorher = MIGRATIONS
            .iter()
            .position(|m| *m == rusqlite_migration::M::up(include_str!("retention.sql")))
            .unwrap();
        migrations.to_version(&mut db, vorher).unwrap();
        db.execute_batch(
            "INSERT INTO meetings(id,title,status,source,created_at,updated_at,mic_audio_path)
             VALUES ('m','M','ready','live',1,1,'mic.wav'), ('later','L','ready','live',1,1,'mic.wav'),
                    ('bare','R','ready','live',1,1,'mic.wav'), ('open','O','ready','live',1,1,'mic.wav');
             UPDATE meetings SET metadata_json = '{\"capture_open\":{\"at\":1234}}' WHERE id = 'later';
             INSERT INTO meeting_plans(id,title,goal_type,goal_text,duration_min,transcription_planned,status,created_at,updated_at)
             VALUES ('p','t','t','t',1,1,'ok',1,1);
             INSERT INTO meeting_plan_bindings(meeting_id,plan_id,attendees_json,created_at)
             VALUES ('m','p','[\"a@example.org\"]',1000), ('later','p','[\"a@example.org\"]',4000),
                    ('bare','p','[\"b@example.org\"]',1000), ('open','p','[\"c@example.org\"]',1000);
             INSERT INTO meeting_plan_consent_log(plan_id,person,state,logged_at)
             VALUES ('p','a@example.org','zugestimmt',900), ('p','a@example.org','abgelehnt',2000),
                    ('p','a@example.org','zugestimmt',3000),
                    ('p','b@example.org','zugestimmt',900), ('p','b@example.org','offen',2000),
                    ('p','b@example.org','zugestimmt',3000),
                    ('p','c@example.org','zugestimmt',900);
             INSERT INTO meeting_plan_consent_log(plan_id,person,state,logged_at,channel,recorded_at)
             VALUES ('p','c@example.org','offen',2000,'muendlich_bei_start',2000);
             INSERT INTO meeting_plan_consents VALUES ('p','a@example.org','zugestimmt','test',3000);
             INSERT INTO meeting_plan_consents VALUES ('p','b@example.org','zugestimmt','test',3000);
             INSERT INTO transcripts(id,meeting_id,created_at,updated_at) VALUES ('t','m',1,1);",
        ).unwrap();
        migrations.to_latest(&mut db).unwrap();
        assert!(revoked(&db, "m").unwrap());
        assert!(!revoked(&db, "later").unwrap());
        assert_eq!(
            db.query_row(
                "SELECT capture_started_at FROM meetings WHERE id = 'later'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap(),
            1234
        );
        assert!(revoked(&db, "bare").unwrap());
        assert!(revoked(&db, "open").unwrap());
        assert_eq!(
            db.query_row("SELECT count(*) FROM transcripts", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn widerruf_loescht_beide_spuren_auch_bei_erneuter_zustimmung() {
        use crate::managers::planning::{self, testhilfe as th};
        let (s, dir) = store();
        let id = s
            .create_meeting("T", MeetingSource::Live, Some(1))
            .unwrap()
            .id;
        let (plan, _) = th::plan_fuer_besprechung(&s, &id, "u-1219", true);
        planning::tor_pruefen_besprechung(&s, &id).unwrap();
        let folder = dir.path().join(&id);
        std::fs::create_dir(&folder).unwrap();
        let files = [
            "mic.wav",
            "system.wav",
            "mic_aec.wav",
            "system.wav.tmp",
            "transcript_live.json",
            "protokoll_2026-12-15_12-00-00.md",
        ];
        for name in files {
            std::fs::write(folder.join(name), b"RIFF").unwrap();
        }
        s.begin_capture(
            &id,
            folder.join("mic.wav").to_str(),
            folder.join("system.wav").to_str(),
        )
        .unwrap();
        let note = super::super::notes::model::NoteBlock {
            id: "n".into(),
            kind: super::super::notes::model::NoteBlockKind::Paragraph,
            text: "Selbst geschrieben".into(),
            at_ms: Some(12),
            checked: false,
        };
        s.save_notes(&id, std::slice::from_ref(&note), 0).unwrap();
        let delta = super::super::store::TranscriptDelta {
            new_segments: vec![],
        };
        s.append_delta(&id, &delta).unwrap();
        s.upsert_document(&id, "enhanced_notes", "json", "{}", None)
            .unwrap();
        s.get_connection()
            .unwrap()
            .execute(
                "INSERT INTO chat_messages VALUES ('a','t','assistant','summary',?1,NULL,1)",
                [serde_json::json!([{"meeting_id": id}]).to_string()],
            )
            .unwrap();
        planning::einwilligung_setzen(&s, &th::widerruf(&plan.id, "absent@example.org"), th::NOW)
            .unwrap();
        assert_eq!(s.get_documents(&id).unwrap().len(), 1);
        planning::einwilligung_setzen(&s, &th::widerruf(&plan.id, th::ANNA), th::NOW + 1).unwrap();
        planning::einwilligung_setzen(&s, &th::zustimmung(&plan.id, th::ANNA), th::NOW + 2)
            .unwrap();
        assert!(planning::tor_pruefen_besprechung(&s, &id).is_err());
        assert!(super::super::export::build_bundle(&s, &id).is_err());
        assert!(s.ki_lage(&id).is_err());
        assert!(s.append_delta(&id, &delta).is_err());
        assert!(s
            .upsert_document(&id, "minutes", "markdown", "late", None)
            .is_err());
        assert!(s
            .set_audio_paths(&id, folder.join("mic.wav").to_str(), None, None)
            .is_err());
        assert_eq!(s.get_notes(&id).unwrap().blocks, [note]);
        assert!(s.get_documents(&id).unwrap().is_empty());
        let db = s.get_connection().unwrap();
        for table in [
            "transcripts",
            "transcript_deltas",
            "meeting_documents",
            "chat_messages",
        ] {
            assert_eq!(
                db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                0
            );
        }
        purge_due_audio(&s, chrono::Utc::now().timestamp()).unwrap();
        for name in files {
            assert!(!folder.join(name).exists(), "{name}");
        }
        assert!(s
            .get_meeting(&id)
            .unwrap()
            .unwrap()
            .audio_paths()
            .is_empty());
    }

    #[test]
    fn live_audio_expires_at_minutes_or_one_day_even_with_forever() {
        for minutes in [false, true] {
            let (s, dir) = store();
            let id = s
                .create_meeting("T", MeetingSource::Live, Some(1))
                .unwrap()
                .id;
            let folder = dir.path().join(&id);
            let trim = folder.join(format!("trim-{}", ulid::Ulid::new()));
            std::fs::create_dir_all(&trim).unwrap();
            let mic = trim.join("mic.wav");
            let old = folder.join("mic.wav");
            for path in [&mic, &old] {
                std::fs::write(path, b"RIFF").unwrap();
            }
            s.set_audio_paths(&id, mic.to_str(), None, Some(10))
                .unwrap();
            s.set_ended_at(&id, 100).unwrap();
            s.set_retention_until(&id, None).unwrap();
            assert_eq!(purge_due_audio(&s, 86499).unwrap(), 0);
            if minutes {
                s.upsert_document(&id, "minutes", "markdown", "Protokoll", None)
                    .unwrap();
            }
            assert_eq!(
                purge_due_audio(&s, if minutes { 86499 } else { 86500 }).unwrap(),
                2
            );
            assert!(!mic.exists() && !old.exists());
            assert_eq!(s.get_documents(&id).unwrap().len(), usize::from(minutes));
        }
    }

    #[test]
    fn repair_uses_capture_time_even_for_an_old_entry_or_a_future_meeting_date() {
        use super::super::{
            metadata::MetadataEdit, recorder::begin_live_row, store::MeetingStatus,
        };
        for future in [false, true] {
            let (s, dir) = store();
            let id = s.create_empty_meeting("Alt", None).unwrap().id;
            s.get_connection()
                .unwrap()
                .execute("UPDATE meetings SET created_at = 1 WHERE id = ?1", [&id])
                .unwrap();
            begin_live_row(&s, "T", 1, Some(&id)).unwrap();
            let mic = dir.path().join(&id).join("mic.wav");
            std::fs::create_dir(dir.path().join(&id)).unwrap();
            std::fs::write(&mic, b"RIFF").unwrap();
            let before = chrono::Utc::now().timestamp();
            s.begin_capture(&id, mic.to_str(), None).unwrap();
            let after = chrono::Utc::now().timestamp();
            s.set_status(&id, MeetingStatus::Processing).unwrap();
            if future {
                s.end_capture(&id).unwrap();
                s.update_metadata(
                    &id,
                    &MetadataEdit {
                        started_at: Some(after + 86400 * 10),
                        ..Default::default()
                    },
                )
                .unwrap();
                prepare_startup(&s).unwrap();
            } else {
                repair_deadlines(&s).unwrap();
            }
            assert_eq!(purge_due_audio(&s, before + 10).unwrap(), 0);
            assert!(mic.exists());
            assert_eq!(purge_due_audio(&s, after + 86400).unwrap(), 1);
            assert!(!mic.exists());
        }
    }

    #[test]
    fn periodic_repair_after_a_failed_end_time_write_skips_running_recordings() {
        use super::super::store::MeetingStatus;
        let (s, _dir) = store();
        let m = s.create_meeting("T", MeetingSource::Live, None).unwrap();
        s.begin_capture(&m.id, Some("mic.wav"), None).unwrap();
        repair_deadlines(&s).unwrap();
        assert_eq!(
            s.get_meeting(&m.id).unwrap().unwrap().audio_retention_until,
            None
        );
        s.set_status(&m.id, MeetingStatus::Processing).unwrap();
        let conn = s.get_connection().unwrap();
        conn.execute_batch(
            "CREATE TRIGGER fail_end BEFORE UPDATE OF ended_at ON meetings
                            BEGIN SELECT RAISE(ABORT, 'write failed'); END;",
        )
        .unwrap();
        assert!(s.set_ended_at(&m.id, m.created_at + 100).is_err());
        conn.execute_batch("DROP TRIGGER fail_end").unwrap();
        repair_deadlines(&s).unwrap();
        assert_eq!(
            s.get_meeting(&m.id).unwrap().unwrap().audio_retention_until,
            Some(capture_start(&s, &m.id) + 86400)
        );
    }

    #[test]
    fn startup_removes_orphaned_decoder_temp_but_keeps_the_import() {
        let (s, dir) = store();
        let id = s
            .create_meeting("T", MeetingSource::Import, None)
            .unwrap()
            .id;
        let folder = dir.path().join(&id);
        std::fs::create_dir(&folder).unwrap();
        let path = crate::media::temporary_wav(&folder)
            .unwrap()
            .keep()
            .unwrap();
        assert_eq!(path.parent(), Some(folder.as_path()));
        std::fs::write(&path, b"RIFF").unwrap();
        let audio = folder.join("import.wav");
        std::fs::write(&audio, b"RIFF").unwrap();
        let reopened = MeetingStore::open_at(s.db_path()).unwrap();
        cleanup_temporary(&reopened).unwrap();
        assert!(!path.exists());
        assert!(audio.exists());
    }

    fn capture_start(s: &MeetingStore, id: &str) -> i64 {
        s.metadata_json(id).unwrap().unwrap()["capture_open"]["at"]
            .as_i64()
            .unwrap()
    }

    #[test]
    fn startup_caps_an_unfinished_recording_without_extending_an_earlier_deadline() {
        let (s, _dir) = store();
        let id = s
            .create_meeting("T", MeetingSource::Live, Some(1))
            .unwrap()
            .id;
        s.begin_capture(&id, Some("mic.wav"), None).unwrap();
        let start = capture_start(&s, &id);
        for earlier in [None, Some(start + 60)] {
            s.set_retention_until(&id, earlier).unwrap();
            prepare_startup(&s).unwrap();
            assert_eq!(
                s.get_meeting(&id).unwrap().unwrap().audio_retention_until,
                earlier.or(Some(start + 86400))
            );
        }
    }

    #[test]
    fn manual_delete_only_removes_owned_audio() {
        let (s, dir) = store();
        let id = s
            .create_meeting("T", MeetingSource::Import, None)
            .unwrap()
            .id;
        let folder = dir.path().join(&id);
        std::fs::create_dir(&folder).unwrap();
        let original = dir.path().join("original.wav");
        let copy = folder.join("import.wav");
        let minutes = folder.join("protokoll.md");
        for path in [&original, &copy, &minutes] {
            std::fs::write(path, b"test").unwrap();
        }
        s.set_audio_paths(&id, copy.to_str(), original.to_str(), None)
            .unwrap();
        s.upsert_document(&id, "minutes", "markdown", "Protokoll", None)
            .unwrap();
        assert_eq!(delete_audio(&s, &id, None).unwrap(), (1, true));
        assert!(original.exists() && minutes.exists() && !copy.exists());
        assert_eq!(s.get_documents(&id).unwrap().len(), 1);
        assert_eq!(delete_audio(&s, &id, None).unwrap(), (0, true));
    }

    #[test]
    fn after_minutes_policy_expires_once_minutes_exist() {
        let p = MeetingAudioRetention::AfterMinutes;
        assert_eq!(retention_until(&p, 1_000, 900, false), None);
        assert_eq!(retention_until(&p, 1_000, 900, true), Some(1_000));
    }

    #[test]
    fn days_policy_counts_from_meeting_end() {
        let p = MeetingAudioRetention::Days(3);
        assert_eq!(
            retention_until(&p, 0, 1_000_000, false),
            Some(1_000_000 + 3 * 86_400)
        );
    }

    #[test]
    fn forever_never_expires() {
        assert_eq!(
            retention_until(&MeetingAudioRetention::Forever, 5, 1, true),
            None
        );
    }

    /// Regression for the review finding: a `Days(n)` expiry must stay
    /// anchored to the import's real `ended_at` (persisted via
    /// `set_ended_at`) even when it is
    /// recomputed much later — e.g. once minutes are generated well after
    /// the meeting ended. Recomputing with "now" instead of the stored
    /// `ended_at` would silently push the expiry further into the future
    /// every time it's recomputed.
    #[test]
    fn days_retention_stays_anchored_to_stored_ended_at_when_recomputed_later() {
        let (s, _dir) = store();
        let meeting = s
            .create_meeting("T", MeetingSource::Import, Some(1))
            .unwrap();

        let ended_at = 1_000_000;
        s.set_ended_at(&meeting.id, ended_at).unwrap();

        let policy = MeetingAudioRetention::Days(3);
        let expected = Some(ended_at + 3 * 86_400);

        // Computed at import time.
        let now_at_end = ended_at + 100;
        let until_at_end = retention_until(&policy, now_at_end, ended_at, false);
        s.set_retention_until(&meeting.id, until_at_end).unwrap();
        assert_eq!(until_at_end, expected);

        // Recomputed much later (mirrors minutes generated after a delay):
        // reading `ended_at` back from the store, not substituting "now".
        let now_much_later = ended_at + 500_000;
        let stored = s.get_meeting(&meeting.id).unwrap().unwrap();
        let until_later = retention_until(&policy, now_much_later, stored.ended_at.unwrap(), true);
        assert_eq!(
            until_later, expected,
            "Days(n) expiry must not drift when recomputed later"
        );
    }

    #[test]
    fn purge_deletes_files_and_clears_paths() {
        let (s, dir) = store();
        let meeting = s.create_meeting("T", MeetingSource::Live, Some(1)).unwrap();

        let folder = dir.path().join(&meeting.id);
        std::fs::create_dir(&folder).unwrap();
        let mic_path = folder.join("mic.wav");
        let system_path = folder.join("system.wav");
        std::fs::write(&mic_path, b"RIFF....WAVEfmt ").unwrap();
        std::fs::write(&system_path, b"RIFF....WAVEfmt ").unwrap();

        s.set_audio_paths(
            &meeting.id,
            mic_path.to_str(),
            system_path.to_str(),
            Some(1_000),
        )
        .unwrap();
        // Due in the past relative to the `now_unix` passed to purge below.
        s.set_retention_until(&meeting.id, Some(500)).unwrap();

        let deleted = purge_due_audio(&s, 1_000).unwrap();
        assert_eq!(deleted, 2);
        assert!(!mic_path.exists());
        assert!(!system_path.exists());

        let stored = s.get_meeting(&meeting.id).unwrap().unwrap();
        assert_eq!(stored.mic_audio_path, None);
        assert_eq!(stored.system_audio_path, None);
        // #15: sind beide Dateien weg, faellt auch die Marke; sonst meldete sich
        // die Besprechung bei jedem Start erneut als "faellig".
        assert_eq!(stored.audio_retention_until, None, "Marke wird geleert");
        assert!(
            s.meetings_with_due_audio(1_000_000).unwrap().is_empty(),
            "nichts mehr faellig"
        );
    }

    #[test]
    fn purge_clears_the_path_when_the_file_is_already_gone() {
        let (s, dir) = store();
        let meeting = s.create_meeting("T", MeetingSource::Live, Some(1)).unwrap();

        // Points at a file that was never written / already removed by hand.
        let missing_path = dir.path().join("missing.wav");
        s.set_audio_paths(&meeting.id, missing_path.to_str(), None, Some(1_000))
            .unwrap();
        s.set_retention_until(&meeting.id, Some(500)).unwrap();

        let deleted = purge_due_audio(&s, 1_000).unwrap();
        assert_eq!(deleted, 0, "nothing was actually unlinked");

        let stored = s.get_meeting(&meeting.id).unwrap().unwrap();
        assert_eq!(
            stored.mic_audio_path, None,
            "a NotFound file still clears its path — there's nothing to retry"
        );
        assert_eq!(stored.audio_retention_until, None);
    }

    /// Deterministic simulation of an undeletable file. Two more obvious
    /// approaches were tried and rejected here because Rust's std on Windows
    /// works around them (both let the delete through, which would make
    /// this test flake on a false negative): a plain open read handle
    /// (`std::fs::File` opens with `FILE_SHARE_DELETE`, so `DeleteFileW`
    /// succeeds while a reader holds it), and a read-only attribute
    /// (`std::fs::remove_file` clears `FILE_ATTRIBUTE_READONLY` and retries
    /// before giving up, to match Unix `unlink` semantics). What reliably
    /// fails on every platform: `remove_file` refuses a path that is a
    /// directory rather than a file, with neither `Ok` nor `NotFound` — a
    /// stand-in for "a file that exists at the stored path but cannot be
    /// removed by `remove_file`".
    #[test]
    fn purge_hides_path_and_retries_after_restart() {
        let (s, dir) = store();
        let meeting = s.create_meeting("T", MeetingSource::Live, Some(1)).unwrap();

        // A directory at the audio path: `remove_file` errors on it (neither
        // `Ok` nor `NotFound`) on every platform, deterministically.
        let folder = dir.path().join(&meeting.id);
        std::fs::create_dir(&folder).unwrap();
        let mic_path = folder.join("mic.wav");
        std::fs::create_dir(&mic_path).unwrap();

        s.set_audio_paths(&meeting.id, mic_path.to_str(), None, Some(1_000))
            .unwrap();
        s.set_retention_until(&meeting.id, Some(500)).unwrap();

        let deleted = purge_due_audio(&s, 1_000).unwrap();

        assert_eq!(deleted, 0, "the locked file could not be removed");
        assert!(mic_path.exists(), "file must survive an undeletable purge");

        let stored = s.get_meeting(&meeting.id).unwrap().unwrap();
        assert!(stored.audio_paths().is_empty());
        assert_eq!(stored.audio_retention_until, Some(0));
        std::fs::remove_dir(&mic_path).unwrap();
        std::fs::write(&mic_path, b"RIFF").unwrap();
        let reopened = MeetingStore::open_at(s.db_path()).unwrap();
        assert_eq!(purge_due_audio(&reopened, 1001).unwrap(), 1);
        assert!(!mic_path.exists());
        assert_eq!(
            reopened
                .get_meeting(&meeting.id)
                .unwrap()
                .unwrap()
                .audio_retention_until,
            None
        );
    }

    #[test]
    fn tombstone_does_not_cancel_a_failed_deletion() {
        let (s, dir) = store();
        let id = s.create_meeting("T", MeetingSource::Live, None).unwrap().id;
        let mic = dir.path().join(&id).join("mic.wav");
        std::fs::create_dir_all(&mic).unwrap();
        s.begin_capture(&id, mic.to_str(), None).unwrap();
        assert_eq!(delete_audio(&s, &id, None).unwrap(), (0, false));
        s.soft_delete_meeting(&id).unwrap();
        std::fs::remove_dir(&mic).unwrap();
        std::fs::write(&mic, b"RIFF").unwrap();
        let reopened = MeetingStore::open_at(s.db_path()).unwrap();
        assert_eq!(purge_due_audio(&reopened, 1001).unwrap(), 1);
        assert!(!mic.exists());
        assert!(reopened.meetings_with_due_audio(1002).unwrap().is_empty());
    }

    #[test]
    fn soft_delete_cascade_removes_files_from_disk() {
        let (s, dir) = store();
        let meeting = s.create_meeting("T", MeetingSource::Live, Some(1)).unwrap();

        let folder = dir.path().join(&meeting.id);
        std::fs::create_dir(&folder).unwrap();
        let mic_path = folder.join("mic.wav");
        std::fs::write(&mic_path, b"RIFF....WAVEfmt ").unwrap();
        s.set_audio_paths(&meeting.id, mic_path.to_str(), None, Some(1_000))
            .unwrap();

        let paths = s.soft_delete_meeting(&meeting.id).unwrap();
        let deleted = delete_audio_files(&paths);

        assert_eq!(deleted, 1);
        assert!(!mic_path.exists());
    }

    // -- M2-P2c2: mic_aec.wav teilt das Schicksal der mic.wav --

    #[test]
    fn purge_and_delete_also_remove_the_echo_free_mic_track() {
        let (s, dir) = store();
        let meeting = s.create_meeting("T", MeetingSource::Live, Some(1)).unwrap();
        let folder = dir.path().join(&meeting.id);
        std::fs::create_dir(&folder).unwrap();
        let mic_path = folder.join("mic.wav");
        let aec_path = folder.join(super::super::MIC_AEC_FILE);
        std::fs::write(&mic_path, b"RIFF....WAVEfmt ").unwrap();
        std::fs::write(&aec_path, b"RIFF....WAVEfmt ").unwrap();
        s.set_audio_paths(&meeting.id, mic_path.to_str(), None, Some(1_000))
            .unwrap();
        s.set_retention_until(&meeting.id, Some(500)).unwrap();

        assert_eq!(purge_due_audio(&s, 1_000).unwrap(), 2);
        assert!(!mic_path.exists());
        assert!(!aec_path.exists(), "Aufbewahrung gilt auch fuer die Kopie");
        let stored = s.get_meeting(&meeting.id).unwrap().unwrap();
        assert_eq!(stored.mic_audio_path, None);

        // Loeschen der Besprechung (soft delete + Dateien).
        let meeting = s
            .create_meeting("T2", MeetingSource::Live, Some(1))
            .unwrap();
        std::fs::write(&mic_path, b"RIFF....WAVEfmt ").unwrap();
        std::fs::write(&aec_path, b"RIFF....WAVEfmt ").unwrap();
        s.set_audio_paths(&meeting.id, mic_path.to_str(), None, Some(1_000))
            .unwrap();
        let paths = s.soft_delete_meeting(&meeting.id).unwrap();
        assert_eq!(delete_audio_files(&paths), 2);
        assert!(!aec_path.exists());
    }

    // -- #15: der Ordner einer geloeschten Besprechung geht mit --

    #[test]
    fn deleting_a_meeting_removes_its_whole_folder_including_what_the_db_does_not_know() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("01ABC");
        std::fs::create_dir_all(folder.join("unter")).unwrap();
        std::fs::write(folder.join("mic.wav"), b"RIFF").unwrap();
        std::fs::write(folder.join("Protokoll.md"), b"# Protokoll").unwrap();
        std::fs::write(folder.join("import.wav"), b"RIFF").unwrap();
        std::fs::write(folder.join("unter").join("rest.bin"), b"x").unwrap();
        let other = dir.path().join("01XYZ");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("mic.wav"), b"RIFF").unwrap();

        assert_eq!(remove_meeting_dir(dir.path(), "01ABC"), Ok(true));
        assert!(!folder.exists());
        assert!(
            other.join("mic.wav").exists(),
            "eine andere Besprechung bleibt"
        );
        // Idempotent: den Ordner gibt es nicht mehr.
        assert_eq!(remove_meeting_dir(dir.path(), "01ABC"), Ok(false));
    }

    #[test]
    fn a_meeting_id_that_is_not_one_folder_name_deletes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("meetings");
        std::fs::create_dir_all(base.join("01ABC")).unwrap();
        let victim = dir.path().join("fremd");
        std::fs::create_dir_all(&victim).unwrap();
        std::fs::write(victim.join("wichtig.txt"), b"x").unwrap();

        for bad in [
            "",
            ".",
            "..",
            "../fremd",
            "01ABC/..",
            "a/b",
            "a\\b",
            "C:\\Windows",
            "/etc",
        ] {
            assert!(
                remove_meeting_dir(&base, bad).is_err(),
                "{bad:?} muss abgelehnt werden"
            );
        }
        assert!(victim.join("wichtig.txt").exists());
        assert!(base.join("01ABC").exists());
    }

    #[test]
    fn a_missing_base_directory_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            remove_meeting_dir(&dir.path().join("gibt-es-nicht"), "01ABC"),
            Ok(false)
        );
    }
}
