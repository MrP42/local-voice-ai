-- lva#1344: Aufnahmen aus Ordnern importieren.
CREATE TABLE import_sources (
    id TEXT PRIMARY KEY, path TEXT NOT NULL, name TEXT NOT NULL, project_id TEXT,
    auto INTEGER NOT NULL DEFAULT 0 CHECK (auto IN (0, 1)),
    since_ms INTEGER, confirmed_ms INTEGER,
    CHECK (auto = 0 OR confirmed_ms IS NOT NULL));

-- Was beim Einschalten der Automatik schon im Ordner lag: Inhalte als SHA-256, damals nicht
-- lesbare Dateien (nur online) als SHA-256 des Namens mit Größe und Zeit.
CREATE TABLE import_source_known (
    source_id TEXT NOT NULL REFERENCES import_sources(id) ON DELETE CASCADE,
    sha256 TEXT NOT NULL, PRIMARY KEY (source_id, sha256)) WITHOUT ROWID;
CREATE TABLE import_source_unread (
    source_id TEXT NOT NULL REFERENCES import_sources(id) ON DELETE CASCADE,
    name_hash TEXT NOT NULL, stamp TEXT NOT NULL,
    PRIMARY KEY (source_id, name_hash)) WITHOUT ROWID;

-- Jede Kopie, die die App anlegt, steht hier, bevor es die Datei gibt. Nur was hier steht, darf
-- sie löschen. Mit `meeting_id` ist die Zeile zugleich der Beleg für den Inhalt des Gesprächs.
CREATE TABLE import_copies (
    path TEXT PRIMARY KEY, sha256 TEXT NOT NULL, meeting_id TEXT,
    state TEXT NOT NULL CHECK (state IN ('writing', 'kept', 'removing', 'gone')));
CREATE UNIQUE INDEX idx_import_copies_content ON import_copies(sha256) WHERE meeting_id IS NOT NULL;
CREATE INDEX idx_import_copies_meeting ON import_copies(meeting_id);

-- Inhalte gelöschter Gespräche, ohne Namen und Pfad. Einziger Zweck: sie nicht unbemerkt erneut
-- zu importieren.
CREATE TABLE import_deleted (sha256 TEXT PRIMARY KEY) WITHOUT ROWID;

ALTER TABLE import_queue ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0;

-- In derselben Transaktion wie das Löschen: es bleibt nur der belegte Inhalts-Hash. Die Datei
-- folgt, sobald niemand mehr liest.
CREATE TRIGGER import_meeting_deleted AFTER UPDATE OF deleted_at ON meetings
WHEN NEW.deleted_at IS NOT NULL AND OLD.deleted_at IS NULL
    AND EXISTS (SELECT 1 FROM import_copies WHERE meeting_id = NEW.id)
BEGIN
    INSERT OR IGNORE INTO import_deleted SELECT sha256 FROM import_copies WHERE meeting_id = NEW.id;
    UPDATE import_copies SET meeting_id = NULL, state = 'removing' WHERE meeting_id = NEW.id;
    UPDATE meetings SET title = '', source_path = NULL, metadata_json = NULL, description = NULL
    WHERE id = NEW.id;
    DELETE FROM meeting_parts WHERE meeting_id = NEW.id;
END;
CREATE TRIGGER import_meeting_revoked AFTER UPDATE OF audio_state ON meetings
WHEN NEW.audio_state = 'revoked' AND OLD.audio_state <> 'revoked'
BEGIN
    INSERT OR IGNORE INTO import_deleted SELECT sha256 FROM import_copies WHERE meeting_id = NEW.id;
    UPDATE import_copies SET meeting_id = NULL, state = 'removing' WHERE meeting_id = NEW.id;
END;
CREATE TRIGGER import_meeting_audio_deleted AFTER UPDATE OF audio_state ON meetings
WHEN NEW.audio_state = 'deleted' AND OLD.audio_state = 'kept'
BEGIN
    UPDATE import_copies SET state = 'removing' WHERE meeting_id = NEW.id AND state = 'kept';
END;
