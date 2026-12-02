// Reine Verhaltenspruefung des echten TS-Helfers, ohne App, Server oder Installation.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import vm from "node:vm";

const require = createRequire(import.meta.url);
const ts = require("typescript");
const source = readFileSync(new URL("../src/components/settings/meetings/trashMeeting.ts", import.meta.url), "utf8");

function rig(code = source, sonner) {
  const calls = [];
  const notices = [];
  let action;
  const state = { flush: true, fail: null, wait: null };
  const commands = Object.fromEntries(["Trash", "Restore", "Delete"].map((name) => [
    `meetings${name}`, async (id) => {
      calls.push([name, id]);
      if (state.wait) await state.wait;
      if (state.fail === "throw") throw new Error("synthetic");
      return state.fail === name ? { status: "error", error: "synthetic" } : { status: "ok", data: null };
    },
  ]));
  const imports = {
    sonner: sonner ?? { toast: {
      success: (message, options) => { notices.push(message); action = options?.action ?? action; },
      error: (message) => notices.push(message),
    } },
    "@/bindings": { commands },
    "@/lib/meetingsBus": { notifyMeetingsChanged: () => calls.push(["changed"]) },
    "./notes/useNotesAutosave": { flushNotesFor: async (id) => { calls.push(["flush", id]); return state.flush; } },
  };
  const context = {
    exports: {}, require: (id) => { assert.ok(id in imports, id); return imports[id]; },
    requestAnimationFrame: () => {},
  };
  const js = ts.transpileModule(code, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText;
  vm.runInNewContext(js, context);
  return { calls, notices, state, move: (id = "synthetic-id") => context.exports.trashMeeting(id, (key) => key), undo: () => action.onClick() };
}

async function checkUndoCount(code) {
  // Echter Sonner-Speicher: wiederholtes Verschieben ersetzt dieselbe Aktion,
  // verschiedene Aufnahmen behalten ihre eigenen Rueckgaengig-Handlungen.
  const sonner = require("sonner");
  sonner.toast.dismiss();
  try {
    const r = rig(code, sonner);
    await r.move();
    await sonner.toast.getToasts().find((item) => item.action)?.action.onClick();
    await new Promise(setImmediate);
    await r.move();
    assert.equal(sonner.toast.getToasts().filter((item) => item.action).length, 1);
    await r.move("synthetic-other");
    assert.equal(sonner.toast.getToasts().filter((item) => item.action).length, 2);
  } finally {
    sonner.toast.dismiss();
  }
}

test("Y9 erneutes Verschieben derselben Aufnahme bietet genau ein Undo", () => checkUndoCount(source));

test("Gegenprobe: ohne feste Meldungs-ID entstehen doppelte Undo-Aktionen", async () => {
  const broken = source.replace(/      id: `meeting-trash-\$\{id\}`,\n/, "");
  assert.notEqual(broken, source);
  await assert.rejects(() => checkUndoCount(broken), assert.AssertionError);
});

test("Y9 sichert Notizen vor dem eigenen Backendpfad, Undo stellt wieder her", async () => {
  const r = rig();
  assert.equal(await r.move(), true);
  assert.deepEqual(r.calls, [["flush", "synthetic-id"], ["Trash", "synthetic-id"], ["changed"]]);
  r.undo();
  await new Promise(setImmediate);
  assert.deepEqual(r.calls.slice(-2), [["Restore", "synthetic-id"], ["changed"]]);
  assert.ok(r.notices.includes("meetings.trash.restored"));
});

test("Y9 fehlgeschlagenes Sichern verschiebt nichts", async () => {
  const r = rig();
  r.state.flush = false;
  assert.equal(await r.move(), false);
  assert.deepEqual(r.calls, [["flush", "synthetic-id"]]);
  assert.deepEqual(r.notices, ["meetings.trash.notesFailed"]);
});

test("Y9 Backendfehler und IPC-Ausnahme bleiben wiederholbar", async () => {
  for (const fail of ["Trash", "throw"]) {
    const r = rig();
    r.state.fail = fail;
    assert.equal(await r.move(), false);
    assert.deepEqual(r.notices, ["meetings.trash.moveFailed"]);
    assert.equal(r.calls.some(([kind]) => kind === "changed"), false);
    r.state.fail = null;
    assert.equal(await r.move(), true);
  }
});

test("Y9 Doppelklick verschiebt dieselbe Aufnahme nur einmal", async () => {
  const r = rig();
  let release;
  r.state.wait = new Promise((resolve) => { release = resolve; });
  const first = r.move();
  assert.equal(await r.move(), false);
  release();
  assert.equal(await first, true);
  assert.equal(r.calls.filter(([kind]) => kind === "Trash").length, 1);
});

test("Y9 fehlgeschlagenes Undo meldet Fehler ohne Erfolgsmeldung", async () => {
  const r = rig();
  await r.move();
  r.state.fail = "Restore";
  r.undo();
  await new Promise(setImmediate);
  assert.ok(r.notices.includes("meetings.trash.restoreFailed"));
  assert.equal(r.notices.includes("meetings.trash.restored"), false);
});

test("Gegenprobe: destruktiver alter Befehl verletzt den Vertrag", async () => {
  const r = rig(source.replace("commands.meetingsTrash(id)", "commands.meetingsDelete(id)"));
  await r.move();
  assert.throws(() => assert.deepEqual(r.calls[1], ["Trash", "synthetic-id"]), assert.AssertionError);
});

test("Y9 geaenderte TS-Dateien sind syntaktisch lesbar, en/de-Schluessel stimmen ueberein", () => {
  for (const file of [
    "src/bindings.ts",
    "src/components/settings/meetings/TrashView.tsx",
    "src/components/settings/meetings/trashMeeting.ts",
    "src/components/settings/meetings/MeetingActions.tsx",
    "src/components/settings/meetings/MeetingDetail.tsx",
    "src/components/settings/meetings/MeetingList.tsx",
    "src/components/settings/meetings/MeetingsSettings.tsx",
    "src/components/settings/meetings/RecWorkspace.tsx",
    "src/components/settings/meetings/projects/ProjectsRail.tsx",
    "tests/recLayoutMock.ts",
    "tests/meeting-y9.spec.ts",
    "tests/meeting-live-narrow.spec.ts",
    "tests/meeting-empty-entry.spec.ts",
    "tests/meeting-header.spec.ts",
    "tests/meeting-quiet-header.spec.ts",
  ]) {
    const text = readFileSync(new URL(`../${file}`, import.meta.url), "utf8");
    const parsed = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true);
    assert.deepEqual(parsed.parseDiagnostics, [], file);
    assert.equal(text.includes("\r"), false, `${file}: LF`);
  }
  const keys = ["en", "de"].map((lang) => {
    const json = JSON.parse(readFileSync(new URL(`../src/i18n/locales/${lang}/translation.json`, import.meta.url), "utf8"));
    return Object.keys(json.meetings.trash).sort();
  });
  assert.deepEqual(keys[0], keys[1]);
});
