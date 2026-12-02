import { readFileSync } from "node:fs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { createRequire } from "node:module";
import { runInNewContext } from "node:vm";

const require = createRequire(import.meta.url);
const ts = require("typescript");

// Die Produktions-SQL gegen synthetische Zeilen ausfuehren. Gegenprobe:
// ohne den Y9-Pfad fehlen diese Methoden; die alte Kaskade erhaelt keine Kinder.
const source = readFileSync(new URL("../src-tauri/src/managers/meetings/store.rs", import.meta.url), "utf8");
const sqlOf = (method) => {
  const body = source.split(`pub fn ${method}(`)[1];
  assert.ok(body, method);
  return body.match(/"(UPDATE meetings[\s\S]*?)",/)[1];
};

const queryOf = (method) => source.split(`pub fn ${method}(`)[1].match(/"(SELECT[\s\S]*?)",/)[1];
test("Papierkorb und Wiederherstellung erhalten Kinder und Metadaten; alte Loeschungen bleiben tot", () => {
  const db = new DatabaseSync(":memory:");
  db.exec(`CREATE TABLE meetings(id TEXT, status TEXT, deleted_at INTEGER, updated_at INTEGER, metadata_json TEXT);
    CREATE TABLE notes(meeting_id TEXT, body TEXT);
    INSERT INTO meetings VALUES('new','ready',NULL,0,'{"other":42}'),('old','ready',5,0,'{}'),('busy','recording',NULL,0,'{}');
    INSERT INTO notes VALUES('new','synthetic');`);
  const trash = db.prepare(sqlOf("trash_meeting"));
  assert.equal(trash.run(10, "new").changes, 1);
  assert.equal(trash.run(11, "new").changes, 0);
  assert.equal(trash.run(11, "busy").changes, 0);
  assert.equal(trash.run(11, "old").changes, 0);
  assert.equal(db.prepare("SELECT body FROM notes").get().body, "synthetic");
  const restore = db.prepare(sqlOf("restore_meeting"));
  assert.equal(restore.run(12, "old").changes, 0);
  assert.equal(restore.run(12, "new").changes, 1);
  assert.equal(restore.run(12, "new").changes, 0);
  const row = db.prepare("SELECT * FROM meetings WHERE id='new'").get();
  assert.equal(row.deleted_at, null);
  assert.deepEqual(JSON.parse(row.metadata_json), { other: 42 });
  db.close();
});

test("Papierkorb bleibt im Audio-Aufbewahrungslauf, alte Tombstones bleiben ausgeschlossen", () => {
  const db = new DatabaseSync(":memory:");
  db.exec(`CREATE TABLE meetings(id TEXT, title TEXT, status TEXT, source TEXT,
    started_at INTEGER, ended_at INTEGER, language TEXT, mic_audio_path TEXT,
    system_audio_path TEXT, duration_ms INTEGER, consent_confirmed_at INTEGER,
    audio_retention_until INTEGER, source_path TEXT, description TEXT,
    created_at INTEGER, updated_at INTEGER, deleted_at INTEGER, metadata_json TEXT);
    INSERT INTO meetings(id,status,deleted_at,metadata_json,audio_retention_until,mic_audio_path)
    VALUES('trash','ready',5,'{"trash_v1":1}',10,'synthetic.wav'),
      ('old','ready',5,'{}',10,'old.wav'),('alive','ready',NULL,'{}',11,'alive.wav');`);
  const due = queryOf("meetings_with_due_audio");
  assert.deepEqual(db.prepare(due).all(10).map((m) => m.id), ["trash"]);
  // Gegenprobe: die fruehere Abfrage verpasst genau diesen Eintrag.
  const oldDue = due.replace(/\(deleted_at IS NULL OR json_extract\(metadata_json, '\$\.trash_v1'\) = 1\)/, "deleted_at IS NULL");
  assert.notEqual(oldDue, due);
  assert.deepEqual(db.prepare(oldDue).all(10), []);
  assert.equal(db.prepare(sqlOf("set_audio_paths")).run(null, null, 100, 12, "trash").changes, 1);
  assert.equal(db.prepare(sqlOf("set_retention_until")).run(null, 12, "trash").changes, 1);
  assert.equal(db.prepare(sqlOf("set_audio_paths")).run(null, null, 100, 12, "old").changes, 0);
  assert.deepEqual(db.prepare(queryOf("list_trash")).all().map((m) => m.id), ["trash"]);
  assert.equal(db.prepare(sqlOf("delete_trashed_meeting")).run("old").changes, 0);
  assert.equal(db.prepare(sqlOf("delete_trashed_meeting")).run("alive").changes, 0);
  assert.equal(db.prepare(sqlOf("delete_trashed_meeting")).run("trash").changes, 1);
  assert.deepEqual(JSON.parse(db.prepare("SELECT metadata_json FROM meetings WHERE id='trash'").get().metadata_json), {});
  db.close();
});

const undoFixture = () => {
  const calls = [];
  const notices = [];
  let changed = 0;
  const commands = {
    meetingsTrash: async (id) => { calls.push(["trash", id]); return { status: "ok", data: null }; },
    meetingsRestore: async (id) => { calls.push(["restore", id]); return { status: "ok", data: null }; },
  };
  const dependencies = {
    "@/bindings": { commands },
    "@/lib/meetingsBus": { notifyMeetingsChanged: () => { changed++; } },
    sonner: { toast: {
      success: (message, options) => notices.push({ message, options }),
      error: (message) => notices.push({ message }),
    } },
  };
  const module = { exports: {} };
  const output = ts.transpileModule(readFileSync(new URL("../src/components/settings/meetings/trashMeeting.ts", import.meta.url), "utf8"), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 },
  }).outputText;
  runInNewContext(output, { exports: module.exports, require: (id) => {
    assert.ok(dependencies[id], id);
    return dependencies[id];
  } });
  return { trash: module.exports.trashMeeting, commands, calls, notices, changed: () => changed };
};

test("Rueckgaengig nutzt den nicht zerstoerenden Pfad und meldet Wiederherstellung", async () => {
  const f = undoFixture();
  assert.equal(await f.trash("synthetic", (key) => key), true);
  assert.deepEqual(f.calls, [["trash", "synthetic"]]);
  assert.equal(f.changed(), 1);
  assert.equal(f.notices[0].options.action.label, "meetings.trash.undo");
  f.notices[0].options.action.onClick();
  await new Promise(setImmediate);
  assert.deepEqual(f.calls, [["trash", "synthetic"], ["restore", "synthetic"]]);
  assert.equal(f.changed(), 2);
  assert.equal(f.notices[1].message, "meetings.trash.restored");
});

test("Fehler erzeugen weder falsches Rueckgaengig noch falsche Aenderungsmeldungen", async () => {
  for (const throws of [false, true]) {
    const f = undoFixture();
    f.commands.meetingsTrash = async () => {
      if (throws) throw new Error("synthetic");
      return { status: "error", error: "synthetic" };
    };
    assert.equal(await f.trash("synthetic", (key) => key), false);
    assert.equal(f.changed(), 0);
    assert.equal(f.notices[0].options, undefined);
  }
  const f = undoFixture();
  await f.trash("synthetic", (key) => key);
  f.commands.meetingsRestore = async () => ({ status: "error", error: "synthetic" });
  f.notices[0].options.action.onClick();
  await new Promise(setImmediate);
  assert.equal(f.changed(), 1);
  assert.equal(f.notices[1].message, "meetings.trash.failed");
});
