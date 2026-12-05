//! Y9 (lva#1031): Papierkorb ohne Kinddaten- oder Dateiloeschung, ohne Migration.
use anyhow::{anyhow, Result};
use chrono::Utc;
use rusqlite::{params, TransactionBehavior};

use super::store::{Meeting, MeetingStore};

// Nur dieser Pfad setzt den Marker. Alte Tombstones haben ihre Inhalte bereits
// verloren und duerfen weder gelistet noch wiederhergestellt werden.
const TRASH_SQL: &str = "UPDATE meetings
    SET deleted_at = ?1, updated_at = ?1,
        status = CASE WHEN status IN ('queued', 'processing') THEN 'cancelled' ELSE status END,
        metadata_json = json_set(CASE WHEN metadata_json IS NULL OR trim(metadata_json) = ''
            THEN '{}' ELSE metadata_json END, '$._trash_y9', 1)
    WHERE id = ?2 AND deleted_at IS NULL AND status <> 'recording'
      AND (metadata_json IS NULL OR trim(metadata_json) = '' OR CASE WHEN json_valid(metadata_json)
           THEN json_type(metadata_json) = 'object' ELSE 0 END)";
const RESTORE_SQL: &str = "UPDATE meetings
    SET deleted_at = NULL, updated_at = ?1,
        metadata_json = json_remove(metadata_json, '$._trash_y9')
    WHERE id = ?2 AND deleted_at IS NOT NULL
      AND CASE WHEN json_valid(metadata_json) THEN json_extract(metadata_json, '$._trash_y9') END = 1";
const PURGE_GUARD_SQL: &str = "SELECT EXISTS(SELECT 1 FROM meetings
    WHERE id = ?1 AND deleted_at IS NOT NULL
      AND CASE WHEN json_valid(metadata_json) THEN json_extract(metadata_json, '$._trash_y9') END = 1)";

impl MeetingStore {
    /// Vorprüfung vor Recorder-/Pipeline-Eingriffen. `purge_trash` prüft erneut
    /// unter der Schreibtransaktion, falls inzwischen wiederhergestellt wurde.
    pub fn is_in_trash(&self, id: &str) -> Result<bool> {
        let conn = self.get_connection()?;
        Ok(conn.query_row(PURGE_GUARD_SQL, params![id], |r| r.get(0))?)
    }

    /// Nur die Aufbewahrung darf Audiopfade im Papierkorb aktualisieren;
    /// normale Recorder-/Import-Schreiber behalten ihren Lebend-Check.
    pub(super) fn set_retained_audio_paths(
        &self,
        meeting: &Meeting,
        mic: Option<&str>,
        system: Option<&str>,
    ) -> Result<()> {
        let conn = self.get_connection()?;
        let changed = conn.execute(
            "UPDATE meetings SET mic_audio_path = ?1, system_audio_path = ?2,
                duration_ms = ?3, updated_at = ?4 WHERE id = ?5
                AND (deleted_at IS NULL OR CASE WHEN json_valid(metadata_json) THEN json_extract(metadata_json, '$._trash_y9') END = 1)",
            params![mic, system, meeting.duration_ms.map(|v| v as i64), Utc::now().timestamp(), meeting.id],
        )?;
        if changed != 1 {
            return Err(anyhow!("meeting_not_found"));
        }
        Ok(())
    }

    pub fn trash_meeting(&self, id: &str) -> Result<()> {
        let mut conn = self.get_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.execute(TRASH_SQL, params![Utc::now().timestamp(), id])? != 1 {
            return Err(anyhow!("meeting_not_found_or_recording"));
        }
        // Steuerzustand entfernen, Quelldaten (import_part) behalten. Auch ein
        // sofortiges Undo darf keinen zuvor abgebrochenen Import neu starten.
        tx.execute("DELETE FROM import_queue WHERE meeting_id = ?1", params![id])?;
        tx.commit()?;
        crate::managers::people::prep::cache_clear();
        Ok(())
    }

    pub fn restore_meeting(&self, id: &str) -> Result<()> {
        let conn = self.get_connection()?;
        if conn.execute(RESTORE_SQL, params![Utc::now().timestamp(), id])? != 1 {
            return Err(anyhow!("meeting_not_in_trash"));
        }
        crate::managers::people::prep::cache_clear();
        Ok(())
    }

    pub fn list_trash(&self) -> Result<Vec<Meeting>> {
        let conn = self.get_connection()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM meetings WHERE deleted_at IS NOT NULL
             AND CASE WHEN json_valid(metadata_json) THEN json_extract(metadata_json, '$._trash_y9') END = 1
             ORDER BY deleted_at DESC, id",
        )?;
        let rows = stmt
            .query_map([], Self::map_meeting)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Pruefung und destruktive Kaskade in EINER Transaktion: ein zeitgleiches
    /// Wiederherstellen darf keine lebende Besprechung endgueltig loeschen.
    /// Die Dateiloeschung laeuft vor der Indexloeschung; bei einem Fehler bleiben
    /// Papierkorbmarker, Kinddaten und Suchindex fuer einen neuen Versuch stehen.
    pub fn purge_trash(
        &self,
        id: &str,
        remove_files: impl FnOnce(&[String]) -> Result<()>,
    ) -> Result<Vec<String>> {
        let mut conn = self.get_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let eligible: bool = tx.query_row(PURGE_GUARD_SQL, params![id], |r| r.get(0))?;
        if !eligible {
            return Err(anyhow!("meeting_not_in_trash"));
        }
        let (mic, system): (Option<String>, Option<String>) = tx.query_row(
            "SELECT mic_audio_path, system_audio_path FROM meetings WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let paths: Vec<String> = mic.into_iter().chain(system).collect();
        // Dateien sind nicht rueckrollbar. Ihre Pfade bleiben bei einem spaeteren
        // Index-/Commitfehler erhalten; der Aufrufer akzeptiert fehlende Dateien.
        remove_files(&paths)?;
        // Nur innerhalb der Schreibtransaktion fuer die bestehende Kaskade
        // freigeben. Kein anderer Leser sieht die Aufnahme zwischenzeitlich.
        tx.execute(RESTORE_SQL, params![Utc::now().timestamp(), id])?;
        Self::soft_delete_in_tx(&tx, id, Utc::now().timestamp())?;
        tx.commit()?;
        crate::managers::people::prep::cache_clear();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::store::{MeetingSource, MeetingStatus, TranscriptDelta, StoredSegment};

    #[test]
    fn trash_roundtrip_keeps_content_and_purge_is_irreversible() {
        let dir = tempfile::tempdir().unwrap();
        let store = MeetingStore::open_at(&dir.path().join("meetings.db")).unwrap();
        let m = store.create_meeting("Synthetic", MeetingSource::Live, Some(1)).unwrap();
        store.set_status(&m.id, MeetingStatus::Ready).unwrap();
        store.set_audio_paths(&m.id, Some("synthetic.wav"), None, Some(1000)).unwrap();
        store.append_delta(&m.id, &TranscriptDelta { new_segments: vec![StoredSegment {
            segment_index: 0, text: "Synthetic transcript".into(), start_ms: 0,
            end_ms: 1000, channel: 0, speaker_index: None, words: None,
        }] }).unwrap();
        store.trash_meeting(&m.id).unwrap();
        assert!(store.set_audio_paths(&m.id, None, None, None).is_err());
        assert!(store.get_meeting(&m.id).unwrap().is_none());
        assert!(store.list_meetings(0, 100).unwrap().is_empty());
        assert_eq!(store.list_trash().unwrap()[0].mic_audio_path.as_deref(), Some("synthetic.wav"));
        assert!(store.trash_meeting(&m.id).is_err());
        store.restore_meeting(&m.id).unwrap();
        assert_eq!(store.get_segments(&m.id).unwrap()[0].text, "Synthetic transcript");
        assert!(store.purge_trash(&m.id, |_| Ok(())).is_err(), "lebende Aufnahme bleibt erhalten");
        store.trash_meeting(&m.id).unwrap();
        assert_eq!(store.purge_trash(&m.id, |_| Ok(())).unwrap(), vec!["synthetic.wav"]);
        assert!(store.list_trash().unwrap().is_empty());
        assert!(store.restore_meeting(&m.id).is_err());
        assert!(store.get_segments(&m.id).unwrap().is_empty());
    }

    #[test]
    fn restored_queued_import_keeps_source_but_does_not_restart_itself() {
        let dir = tempfile::tempdir().unwrap();
        let store = MeetingStore::open_at(&dir.path().join("meetings.db")).unwrap();
        let m = store.queue_enqueue("Synthetic import", "synthetic.wav", Some(1)).unwrap();
        assert_eq!(store.queue_rows().unwrap().len(), 1);
        store.trash_meeting(&m.id).unwrap();
        store.restore_meeting(&m.id).unwrap();
        assert!(store.queue_rows().unwrap().is_empty());
        let restored = store.get_meeting(&m.id).unwrap().unwrap();
        assert_eq!(restored.status, "cancelled");
        assert_eq!(restored.source_path.as_deref(), Some("synthetic.wav"));
    }

    #[test]
    fn old_tombstones_are_not_recoverable_and_retention_applies_in_trash() {
        let dir = tempfile::tempdir().unwrap();
        let store = MeetingStore::open_at(&dir.path().join("meetings.db")).unwrap();
        let old = store.create_meeting("Old synthetic", MeetingSource::Live, Some(1)).unwrap();
        store.soft_delete_meeting(&old.id).unwrap();
        assert!(store.list_trash().unwrap().is_empty());
        assert!(store.restore_meeting(&old.id).is_err());
        assert!(store.purge_trash(&old.id, |_| Ok(())).is_err());

        let m = store.create_meeting("Synthetic retention", MeetingSource::Live, Some(1)).unwrap();
        store.set_status(&m.id, MeetingStatus::Ready).unwrap();
        let audio = dir.path().join("synthetic.wav");
        std::fs::write(&audio, b"synthetic audio").unwrap();
        store.set_audio_paths(&m.id, Some(audio.to_str().unwrap()), None, Some(1000)).unwrap();
        store.set_retention_until(&m.id, Some(10)).unwrap();
        store.trash_meeting(&m.id).unwrap();
        assert!(audio.exists(), "Verschieben entfernt keine Datei");
        let due = store.meetings_with_due_audio(20).unwrap();
        assert_eq!(due.len(), 1);
        super::super::retention::purge_meeting_audio(&store, &due[0]);
        assert!(!audio.exists());
        assert!(store.meetings_with_due_audio(20).unwrap().is_empty());
        store.restore_meeting(&m.id).unwrap();
        let restored = store.get_meeting(&m.id).unwrap().unwrap();
        assert!(restored.mic_audio_path.is_none());
        assert!(restored.audio_retention_until.is_none());
    }
}
