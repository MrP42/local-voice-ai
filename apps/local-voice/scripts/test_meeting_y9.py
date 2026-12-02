"""Y9: echte SQL-Anweisungen mit synthetischen Daten, ohne App/Build pruefen."""
import pathlib
import re
import sqlite3
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class TrashSql(unittest.TestCase):
    def setUp(self):
        path = ROOT / "src-tauri/src/managers/meetings/trash.rs"
        self.assertTrue(path.exists(), "Y9-Papierkorbpfad fehlt (Gegenprobe)")
        self.source = path.read_text(encoding="utf-8")
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.db.executescript("""
            CREATE TABLE meetings(id TEXT PRIMARY KEY, title TEXT, status TEXT,
              deleted_at INTEGER, updated_at INTEGER, metadata_json TEXT,
              audio_retention_until INTEGER, mic_audio_path TEXT);
            CREATE TABLE child(meeting_id TEXT, body TEXT);
            INSERT INTO meetings VALUES('new','Synthetic','ready',NULL,0,
              '{"other":42}',10,'synthetic.wav');
            INSERT INTO meetings VALUES('old','Old','ready',5,5,NULL,NULL,NULL);
            INSERT INTO meetings VALUES('busy','Busy','recording',NULL,0,NULL,NULL,NULL);
            INSERT INTO child VALUES('new','Synthetic note');
        """)

    def sql(self, name):
        match = re.search(rf'const {name}: &str = "(.*?)";', self.source, re.S)
        self.assertIsNotNone(match, f"SQL {name} fehlt")
        return match[1]

    def trash(self, meeting="new"):
        return self.db.execute(self.sql("TRASH_SQL"), (20, meeting)).rowcount

    def test_roundtrip_preserves_children_audio_and_metadata(self):
        self.assertEqual(self.trash(), 1)
        self.assertEqual(self.db.execute("SELECT body FROM child").fetchone()[0], "Synthetic note")
        self.assertEqual(self.db.execute("SELECT mic_audio_path FROM meetings WHERE id='new'").fetchone()[0], "synthetic.wav")
        self.assertEqual(self.db.execute(self.sql("RESTORE_SQL"), (30, "new")).rowcount, 1)
        self.assertEqual(self.db.execute("SELECT deleted_at,metadata_json FROM meetings WHERE id='new'").fetchone(), (None, '{"other":42}'))

    def test_legacy_and_active_rows_cannot_be_restored(self):
        for meeting in ["old", "new", "missing"]:
            self.assertEqual(self.db.execute(self.sql("RESTORE_SQL"), (30, meeting)).rowcount, 0)

    def test_busy_and_duplicate_trash_refused(self):
        self.assertEqual(self.trash("busy"), 0)
        self.assertEqual(self.trash(), 1)
        self.assertEqual(self.trash(), 0)

    def test_interrupted_processing_is_restored_as_cancelled_not_stuck(self):
        self.db.execute("UPDATE meetings SET status='processing' WHERE id='new'")
        self.trash()
        self.db.execute(self.sql("RESTORE_SQL"), (30, "new"))
        self.assertEqual(self.db.execute("SELECT status FROM meetings WHERE id='new'").fetchone()[0], "cancelled")

    def test_invalid_or_non_object_metadata_is_never_turned_into_unrecoverable_trash(self):
        for metadata in ["null", "[]", "invalid"]:
            self.db.execute("UPDATE meetings SET metadata_json=? WHERE id='new'", (metadata,))
            self.assertEqual(self.trash(), 0)
            self.assertIsNone(self.db.execute("SELECT deleted_at FROM meetings WHERE id='new'").fetchone()[0])

    def test_empty_legacy_metadata_can_be_trashed_and_restored(self):
        self.db.execute("UPDATE meetings SET metadata_json='  ' WHERE id='new'")
        self.assertEqual(self.trash(), 1)
        self.assertEqual(self.db.execute(self.sql("RESTORE_SQL"), (30, "new")).rowcount, 1)

    def test_purge_guard_only_accepts_new_trash(self):
        self.assertEqual(self.trash(), 1)
        for meeting, count in [("new", 1), ("old", 0), ("busy", 0)]:
            self.assertEqual(self.db.execute(self.sql("PURGE_GUARD_SQL"), (meeting,)).fetchone()[0], count)

    def test_list_excludes_legacy_tombstones(self):
        self.db.execute("UPDATE meetings SET metadata_json='  ' WHERE id='old'")
        self.trash()
        query = re.search(r'"(SELECT \* FROM meetings.*?)"', self.source, re.S)[1]
        self.assertEqual([row[0] for row in self.db.execute(query)], ["new"])

    def test_retention_selects_trash_and_clears_its_paths(self):
        store = (ROOT / "src-tauri/src/managers/meetings/store.rs").read_text(encoding="utf-8")
        for column in ["source TEXT", "started_at INTEGER", "ended_at INTEGER", "language TEXT",
                       "system_audio_path TEXT", "duration_ms INTEGER", "consent_confirmed_at INTEGER",
                       "source_path TEXT", "description TEXT", "created_at INTEGER"]:
            self.db.execute(f"ALTER TABLE meetings ADD COLUMN {column}")
        self.trash()
        method = store.split("pub fn meetings_with_due_audio", 1)[1].split("pub fn", 1)[0]
        query = re.search(r'"(SELECT.*?)"', method, re.S)[1]
        self.assertEqual([row[0] for row in self.db.execute(query, (20,))], ["new"])
        # Gegenprobe: der bisherige Filter findet abgelaufenes Audio im Papierkorb nicht.
        eligible = "CASE WHEN json_valid(metadata_json) THEN json_extract(metadata_json, '$._trash_y9') END = 1"
        old_query = query.replace(f"(deleted_at IS NULL OR {eligible})", "deleted_at IS NULL")
        self.assertNotEqual(query, old_query)
        self.assertEqual(list(self.db.execute(old_query, (20,))), [])
        update = re.search(r'"(UPDATE meetings SET mic_audio_path.*?)"', self.source, re.S)[1]
        self.assertEqual(self.db.execute(update, (None, None, 1000, 20, "new")).rowcount, 1)
        method = store.split("pub fn set_retention_until", 1)[1].split("pub fn", 1)[0]
        clear = re.search(r'"(UPDATE.*?)"', method, re.S)[1]
        self.assertEqual(self.db.execute(clear, (None, 20, "new")).rowcount, 1)
        self.db.execute(self.sql("RESTORE_SQL"), (30, "new"))
        self.assertEqual(self.db.execute("SELECT mic_audio_path,audio_retention_until FROM meetings WHERE id='new'").fetchone(), (None, None))


if __name__ == "__main__":
    unittest.main()
