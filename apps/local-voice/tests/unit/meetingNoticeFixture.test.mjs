import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";

const source = readFileSync(new URL("../meeting-notes.spec.ts", import.meta.url), "utf8");
const local = "Hinweis: Diese Besprechung wird mit Local Voice lokal auf meinem Rechner mitgeschrieben, um Notizen und ein Protokoll zu erstellen. Es werden keine Daten an Dritte übertragen. Wenn Sie damit nicht einverstanden sind, sagen Sie es bitte jetzt, dann beende ich die Mitschrift.";
const remote = "Hinweis: Diese Besprechung wird mit Local Voice lokal auf meinem Rechner mitgeschrieben, um Notizen und ein Protokoll zu erstellen. Für die Notizen wird der Text an OpenAI übermittelt. Wenn Sie damit nicht einverstanden sind, sagen Sie es bitte jetzt, dann beende ich die Mitschrift.";

// Die echte Tauri-Attrappe aus der Spec ohne Browser ausfuehren. Nur die
// Zwischenablage ersetzen; alle Daten sind synthetisch.
async function checkFixture(text, kind, inDialog) {
  const body = text.split("await page.addInitScript(() => {")[1].split('\n    localStorage.setItem("lva.ui.settings.tab", "dictation");')[0];
  assert.ok(body, "Initialisierung der Attrappe fehlt");
  const window = {};
  let clipboard = "";
  const navigator = { clipboard: { writeText: async (value) => { clipboard = value; } } };
  new Function("window", "navigator", stripTypeScriptTypes(body))(window, navigator);
  if (kind) {
    window.__settings.post_process_provider_id = kind === "local" ? "local" : "openai";
    window.__settings.post_process_providers = [kind === "local"
      ? { id: "local", label: "Lokales Modell", base_url: "http://127.0.0.1:0/v1" }
      : { id: "openai", label: "OpenAI", base_url: "https://api.openai.com/v1" }];
  }
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const expected = kind === "remote" ? remote : local;
  const args = { meetingId: inDialog ? null : "m1", dialogToken: null, noticeApp: "neutral", lang: "de" };
  if (inDialog) {
    args.dialogToken = await invoke("meeting_notice_dialog_open");
    assert.equal(typeof args.dialogToken, "string", "Startdialog braucht ein Token");
  }
  assert.equal(await invoke("meeting_notice_preview", args), expected, "Vorschau muss den Hinweis liefern");
  assert.deepEqual((await invoke("meeting_notice_status", args)).records, []);
  const outcome = await invoke("meeting_notice_copy", args);
  assert.equal(clipboard, expected, "Kopieren muss den vollstaendigen Hinweis uebertragen");
  assert.deepEqual(outcome, {
    record: { at: outcome.record.at, way: "clipboard", app: "neutral", lang: "de", text: expected, in_export: true, target: null },
    fallback: null,
  });
  assert.equal(typeof outcome.record.at, "number");
  assert.deepEqual((await invoke("meeting_notice_status", args)).records, [outcome.record]);
  assert.deepEqual((await invoke("meeting_notice_status", { meetingId: "anderer-termin", dialogToken: null })).records, []);
  if (inDialog) {
    await invoke("meeting_notice_dialog_close", { dialogToken: args.dialogToken });
    await assert.rejects(invoke("meeting_notice_copy", args), (error) => error === "notice_dialog_gone");
  }
}

for (const [name, kind, inDialog] of [
  ["lokal waehrend der Aufnahme", "local", false],
  ["extern waehrend der Aufnahme", "remote", false],
  ["extern im Startdialog", "remote", true],
  ["ohne Anbieter", null, false],
]) {
  test(`Teilnehmerhinweis-Attrappe: ${name}`, () => checkFixture(source, kind, inDialog));
  test(`Gegenprobe ohne Hinweisbefehle: ${name}`, async () => {
    const baseline = source.replace(/            case "meeting_notice_dialog_open":[^]*?(?=            case "get_selected_model":)/, "");
    assert.notEqual(baseline, source, "Gegenprobe muss die neuen Befehle entfernen");
    await assert.rejects(checkFixture(baseline, kind, inDialog), /Vorschau muss|Startdialog braucht/);
  });
}
