-- #1219. Die Sperre gehört zur Aufnahme, nicht zum aktuellen Stand der
-- Einwilligungen. 0 als Fälligkeit bleibt bis zum letzten erfolgreichen Unlink.
ALTER TABLE meetings ADD COLUMN audio_state TEXT NOT NULL DEFAULT 'kept'
    CHECK (audio_state IN ('kept', 'deleted', 'revoked'));
-- Unabhängig vom bearbeitbaren Besprechungsdatum und vom Alter eines leeren
-- Eintrags. Bleibt auch nach dem Entfernen von capture_open erhalten.
ALTER TABLE meetings ADD COLUMN capture_started_at INTEGER;
UPDATE meetings SET capture_started_at = json_extract(metadata_json, '$.capture_open.at')
WHERE source IN ('live','youtube') AND ended_at IS NULL
  AND CASE WHEN json_valid(metadata_json)
           THEN json_type(metadata_json, '$.capture_open.at') = 'integer'
                AND json_extract(metadata_json, '$.capture_open.at') BETWEEN 0 AND unixepoch()
      END;

-- Dieselbe Zuordnung für den Verlauf und für neue Widerrufe. Zeitstempel der
-- Planung und der Bindungen sind Millisekunden. Bei kaputtem JSON alle sperren.
CREATE VIEW meeting_recording_sources AS
    SELECT b.meeting_id, b.plan_id, a.value AS person, b.created_at AS bound_at
    FROM meeting_plan_bindings b
    JOIN meeting_plan_bindings present ON present.meeting_id = b.meeting_id
    JOIN json_each(CASE WHEN json_valid(present.attendees_json)
                        THEN present.attendees_json ELSE '[null]' END) a
    UNION ALL
    SELECT c.meeting_id, c.plan_id, c.person, b.created_at
    FROM meeting_recording_calendar c JOIN meeting_plan_bindings b USING(meeting_id, plan_id)
    WHERE c.person IS NOT NULL
    UNION ALL
    -- Pro Termin die zugehörige Zeit verwenden, auch bei mehreren Startterminen.
    SELECT s.meeting_id, s.plan_id, s.person, t.created_at
    FROM meeting_recording_start s JOIN (
        SELECT meeting_id, created_at, event_key, uid, instance_start, 1 AS instance_known
        FROM meeting_start_events
        UNION ALL SELECT meeting_id, created_at, event_key, uid, NULL, 0 FROM meeting_calendar_links
    ) t USING(meeting_id)
    LEFT JOIN calendar_events e ON e.key = t.event_key
    JOIN meeting_plan_links l ON l.plan_id = s.plan_id
      AND (l.remote_id = coalesce(e.uid, t.uid) OR l.ical_uid = coalesce(e.uid, t.uid))
      AND ((e.key IS NULL AND NOT t.instance_known)
           OR l.instance_start IS CASE WHEN e.key IS NULL THEN t.instance_start ELSE e.instance_start END)
    WHERE s.person IS NOT NULL;

-- Nur beim Einzelentscheid steht die Zustimmung beim Schreiben des Verlaufs
-- noch im aktuellen Stand. Beim Terminwechsel ist sie schon zurückgesetzt.
-- Auch ein ausdrücklicher Widerruf kann „offen“ heißen. Beim Import ist die
-- Zuordnung schon vor der Dekodierung da, der Audiopfad aber noch nicht.
CREATE TRIGGER meeting_revoke AFTER INSERT ON meeting_plan_consent_log
WHEN NEW.state <> 'zugestimmt' AND EXISTS (
    SELECT 1 FROM meeting_plan_consents WHERE plan_id = NEW.plan_id
      AND person = NEW.person AND state = 'zugestimmt')
BEGIN
    UPDATE meetings SET audio_state = 'revoked'
    -- Auch nach dem Löschen der Besprechung können globale Antworten bestehen.
    WHERE audio_state <> 'revoked'
      AND (deleted_at IS NOT NULL OR source = 'import' OR mic_audio_path IS NOT NULL OR system_audio_path IS NOT NULL
           OR audio_state = 'deleted' OR EXISTS (SELECT 1 FROM transcripts WHERE meeting_id = meetings.id))
      AND id IN (
          SELECT meeting_id FROM meeting_recording_sources
          WHERE plan_id = NEW.plan_id AND (person = NEW.person OR person IS NULL)
      );
END;

-- Noch in derselben Transaktion verschwinden alle lesbaren Pfade. Späte
-- Schreiber (Stopp, Zuschnitt, Wiederherstellung) dürfen sie nie zurücksetzen.
CREATE TRIGGER meeting_audio_lock AFTER UPDATE OF audio_state ON meetings
WHEN NEW.audio_state <> OLD.audio_state
BEGIN
    UPDATE meetings SET mic_audio_path = NULL, system_audio_path = NULL,
        audio_retention_until = 0, updated_at = unixepoch()
    WHERE id = NEW.id;
END;
CREATE TRIGGER meeting_audio_no_restore BEFORE UPDATE OF mic_audio_path, system_audio_path ON meetings
WHEN OLD.audio_state <> 'kept' AND (NEW.mic_audio_path IS NOT NULL OR NEW.system_audio_path IS NOT NULL)
BEGIN
    SELECT RAISE(ABORT, 'no_audio');
END;

-- Eigenständige Notizblöcke (meeting_notes) und manuelle Aufgaben bleiben.
CREATE TRIGGER meeting_revoke_contents AFTER UPDATE OF audio_state ON meetings
WHEN NEW.audio_state = 'revoked' AND OLD.audio_state <> 'revoked'
BEGIN
    DELETE FROM transcript_deltas WHERE transcript_id IN (SELECT id FROM transcripts WHERE meeting_id = NEW.id);
    DELETE FROM transcripts WHERE meeting_id = NEW.id;
    DELETE FROM transcript_variants WHERE meeting_id = NEW.id;
    DELETE FROM speakers WHERE meeting_id = NEW.id;
    UPDATE meeting_plan_protocols SET approved_document_id = NULL, approved_hash = NULL, approved_at = NULL
    WHERE approved_document_id IN
        (SELECT id FROM meeting_documents WHERE meeting_id = NEW.id);
    DELETE FROM meeting_documents WHERE meeting_id = NEW.id;
    DELETE FROM action_items WHERE meeting_id = NEW.id AND source <> 'manual';
    -- Globale Antworten können Zitate oder Auszüge ohne sichtbares Zitat enthalten.
    DELETE FROM chat_messages WHERE role = 'assistant' AND (
        EXISTS (SELECT 1 FROM json_each(CASE WHEN json_valid(citations_json) THEN citations_json ELSE '[]' END)
                WHERE CASE WHEN type = 'object' THEN json_extract(value, '$.meeting_id') END = NEW.id)
        -- Alte globale Antworten ohne vollständigen Herkunftsnachweis lassen
        -- sich nach einer Neuindizierung nicht mehr sicher zuordnen.
        OR CASE WHEN json_valid(coverage_json)
                     AND json_type(coverage_json, '$.source_meeting_ids') IS 'array'
                THEN EXISTS (SELECT 1 FROM json_each(coverage_json, '$.source_meeting_ids')
                             WHERE value = NEW.id)
                ELSE thread_id IN (SELECT id FROM chat_threads WHERE meeting_id IS NULL) END);
    DELETE FROM meeting_chunks WHERE meeting_id = NEW.id;
    DELETE FROM meeting_index_state WHERE meeting_id = NEW.id;
    DELETE FROM chat_messages WHERE thread_id IN (SELECT id FROM chat_threads WHERE meeting_id = NEW.id);
    DELETE FROM chat_threads WHERE meeting_id = NEW.id;
    DELETE FROM project_minutes WHERE EXISTS (
        SELECT 1 FROM json_each(CASE WHEN json_valid(recordings_json) THEN recordings_json ELSE '[]' END)
        WHERE CASE WHEN type = 'object' THEN json_extract(value, '$.meeting_id') END = NEW.id);
    DELETE FROM meeting_ai_confirmations WHERE meeting_id = NEW.id;
    UPDATE meeting_ai_revision SET rev = rev + 1 WHERE id = 1;
END;
CREATE TRIGGER meeting_no_transcript BEFORE INSERT ON transcripts
WHEN EXISTS (SELECT 1 FROM meetings WHERE id = NEW.meeting_id AND audio_state = 'revoked')
BEGIN SELECT RAISE(ABORT, 'nur_notizen: abgelehnt'); END;
CREATE TRIGGER meeting_no_variant BEFORE INSERT ON transcript_variants
WHEN EXISTS (SELECT 1 FROM meetings WHERE id = NEW.meeting_id AND audio_state = 'revoked')
BEGIN SELECT RAISE(ABORT, 'nur_notizen: abgelehnt'); END;
CREATE TRIGGER meeting_no_document BEFORE INSERT ON meeting_documents
WHEN EXISTS (SELECT 1 FROM meetings WHERE id = NEW.meeting_id AND audio_state = 'revoked')
BEGIN SELECT RAISE(ABORT, 'nur_notizen: abgelehnt'); END;

CREATE TRIGGER meeting_no_derived_index BEFORE INSERT ON meeting_chunks
WHEN NEW.source IN ('transcript','ai_notes')
    AND EXISTS (SELECT 1 FROM meetings WHERE id = NEW.meeting_id AND audio_state = 'revoked')
BEGIN SELECT RAISE(ABORT, 'nur_notizen: abgelehnt'); END;

CREATE TRIGGER meeting_no_project_minutes BEFORE INSERT ON project_minutes
WHEN EXISTS (
    SELECT 1 FROM json_each(NEW.recordings_json) j
    JOIN meetings m ON m.id = json_extract(j.value, '$.meeting_id')
    WHERE m.audio_state = 'revoked')
BEGIN SELECT RAISE(ABORT, 'nur_notizen: abgelehnt'); END;
CREATE TRIGGER meeting_no_chat BEFORE INSERT ON chat_messages
WHEN NEW.role = 'assistant' AND EXISTS (
    SELECT 1 FROM meetings m WHERE (m.deleted_at IS NOT NULL OR m.audio_state = 'revoked') AND (
        m.id = (SELECT meeting_id FROM chat_threads WHERE id = NEW.thread_id)
        OR m.id IN (SELECT CASE WHEN type = 'object' THEN json_extract(value, '$.meeting_id') END
                    FROM json_each(NEW.citations_json))
        OR m.id IN (SELECT value FROM json_each(NEW.coverage_json, '$.source_meeting_ids'))))
BEGIN SELECT RAISE(ABORT, 'nur_notizen: abgelehnt'); END;

-- Auch die Protokollerstellung ohne Oberfläche und ein Absturz unmittelbar
-- nach dem Speichern hinterlassen einen dauerhaften Löschauftrag.
CREATE TRIGGER meeting_minutes_audio AFTER INSERT ON meeting_documents
WHEN NEW.kind = 'minutes'
BEGIN
    UPDATE meetings SET audio_state = 'deleted' WHERE id = NEW.meeting_id
      AND source IN ('live','youtube') AND audio_state = 'kept'
      AND (mic_audio_path IS NOT NULL OR system_audio_path IS NOT NULL);
END;

-- Erst nach Installation der Löschtrigger nachziehen. Die letzte Zustimmung
-- allein genügt nicht. Im alten Verlauf ist „offen“ ohne Nachweis nicht
-- eindeutig von einem ausdrücklichen Widerruf zu unterscheiden. Im Zweifel
-- sperren. Eine erst später gebundene Aufnahme bleibt frei.
WITH history AS (
    SELECT plan_id, person, state, logged_at,
           lag(state) OVER (PARTITION BY plan_id, person ORDER BY seq) AS previous
    FROM meeting_plan_consent_log
)
UPDATE meetings SET audio_state = 'revoked'
WHERE (deleted_at IS NOT NULL OR source = 'import' OR mic_audio_path IS NOT NULL OR system_audio_path IS NOT NULL
       OR EXISTS (SELECT 1 FROM transcripts WHERE meeting_id = meetings.id)
       OR EXISTS (SELECT 1 FROM meeting_documents WHERE meeting_id = meetings.id))
  AND id IN (
      SELECT s.meeting_id FROM history h JOIN meeting_recording_sources s
        ON s.plan_id = h.plan_id AND (s.person = h.person OR s.person IS NULL)
      WHERE h.previous = 'zugestimmt' AND h.state <> 'zugestimmt' AND h.logged_at >= s.bound_at
  );
