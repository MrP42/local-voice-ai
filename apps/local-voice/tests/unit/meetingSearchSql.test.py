"""Offline-Pruefung der echten Snippet-SQL ohne Rust-/App-Build (lva#1061)."""
from pathlib import Path
import re
import sqlite3
import unittest


class SearchTimeTest(unittest.TestCase):
    def test_snippet_carries_time_from_matching_chunk(self):
        source = (Path(__file__).resolve().parents[2] /
                  "src-tauri/src/managers/meetings/search/index.rs").read_text(encoding="utf8")
        sql = re.search(
            r'let mut snippet_stmt = conn.prepare\(&format!\(\s*"([^"]+)"', source
        ).group(1)
        with sqlite3.connect(":memory:") as db:
            db.execute("create table meeting_chunks(id integer primary key, start_ms integer)")
            db.executemany("insert into meeting_chunks values(?,?)", [(1, 0), (2, 42000)])
            for table, tokenizer in [("meeting_chunks_fts_words", "unicode61"),
                                     ("meeting_chunks_fts_tri", "trigram")]:
                db.execute(f"create virtual table {table} using fts5(text, tokenize={tokenizer})")
                db.executemany(f"insert into {table}(rowid,text) values(?,?)",
                               [(1, "Anfang"), (2, "Budget")])
                query = sql.format(table=table, window=24)
                for word, rowid, expected in [("Anfang", 1, 0), ("Budget", 2, 42000)]:
                    with self.subTest(table=table, time=expected):
                        row = db.execute(query, (word, rowid)).fetchone()
                        self.assertEqual(row[1], expected)
                        self.assertIn(chr(1), row[0])
                # Gegenprobe: die alte Projektion liefert nur das Snippet, keine Zeit.
                baseline = query.replace(", c.start_ms", "")
                self.assertNotEqual(baseline, query)
                row = db.execute(baseline, ("Budget", 2)).fetchone()
                with self.assertRaises(IndexError):
                    self.assertEqual(row[1], 42000)


if __name__ == "__main__":
    unittest.main()
