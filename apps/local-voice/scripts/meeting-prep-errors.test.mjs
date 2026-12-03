import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import test from "node:test";

const card = readFileSync(new URL("../src/components/settings/meetings/people/PrepCard.tsx", import.meta.url), "utf8");
const rust = readFileSync(new URL("../src-tauri/src/managers/people/prep.rs", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const handler = card.match(/  const summarize = \(\) => \{[\s\S]*?\n  \};/)?.[0];
assert.ok(handler, "Zusammenfassen-Handler fehlt");

// Den echten Handler ausfuehren; nur das Promise fuer den Test zurueckgeben.
function start(source = handler) {
  const state = { summarizing: false, unavailable: false, prep: null };
  const keyRef = { current: "evt:test" };
  let resolve, reject;
  const pending = new Promise((yes, no) => { resolve = yes; reject = no; });
  const summarize = runInNewContext(`${source.replace("void commands", "return commands")}\nsummarize`, {
    eventKey: "evt:test", keyRef,
    setSummarizing: (value) => { state.summarizing = value; },
    setUnavailable: (value) => { state.unavailable = value; },
    setPrep: (value) => { state.prep = value; },
    commands: { meetingPrepGet: () => pending },
  });
  const done = summarize();
  assert.equal(state.summarizing, true);
  return { state, keyRef, resolve, reject, done };
}

async function checkIpcFailure(source = handler) {
  const run = start(source);
  run.reject(new Error("synthetic IPC failure"));
  await run.done.catch(() => {});
  assert.equal(run.state.summarizing, false, "Knopf muss nach IPC-Fehler wieder frei sein");
  assert.equal(run.state.unavailable, true, "Fehlerhinweis muss sichtbar sein");
}

test("IPC-Fehler gibt Zusammenfassen frei und zeigt den vorhandenen Fehlerhinweis", async () => {
  await checkIpcFailure();
  assert.match(card, /\{unavailable && \([\s\S]*?t\("meetings\.prep\.summarizeUnavailable"\)/);
});

test("Erfolg und fachlicher Fehler geben den Knopf frei", async () => {
  for (const result of [
    { status: "ok", data: { points: [], mode: "model", meetings: 0, summarizable: false } },
    { status: "error", error: "synthetic failure" },
  ]) {
    const run = start();
    run.resolve(result);
    await run.done;
    assert.equal(run.state.summarizing, false);
    assert.equal(run.state.unavailable, result.status === "error");
    assert.equal(run.state.prep, result.status === "ok" ? result.data : null);
  }
});

test("Spaete Antwort oder Ablehnung eines anderen Termins aendert dessen Karte nicht", async () => {
  for (const rejected of [false, true]) {
    const run = start();
    run.keyRef.current = "evt:other";
    const before = { ...run.state };
    if (rejected) run.reject(new Error("synthetic IPC failure"));
    else run.resolve({ status: "error", error: "synthetic failure" });
    await run.done.catch(() => {});
    assert.deepEqual(run.state, before);
  }
});

test("Gegenprobe: ohne catch fehlt der Fehlerhinweis", async () => {
  const broken = handler.replace(/\s*\.catch\(\(\) => \{[\s\S]*?\n\s*\}\)/, "");
  assert.notEqual(broken, handler);
  await assert.rejects(checkIpcFailure(broken), /Fehlerhinweis muss sichtbar sein/);
});

test("Gegenprobe: ohne finally bleibt der Knopf gesperrt", async () => {
  const broken = handler.replace(/\s*\.finally\(\(\) => \{[\s\S]*?\n\s*\}\)/, "");
  assert.notEqual(broken, handler);
  await assert.rejects(checkIpcFailure(broken), /Knopf muss nach IPC-Fehler wieder frei sein/);
});

// Offline-Sperrklinke; der Verhaltenstest des Hashes steht im Rust-Modul.
function checkFingerprint(source) {
  const body = source.match(/fn fingerprint\([\s\S]*?\n\}/)?.[0];
  assert.ok(body);
  for (const field of ["assignee", "source.title"]) {
    assert.ok(body.includes(`r.${field}.hash(&mut h);`), `${field} muss in den Fingerprint eingehen`);
  }
}

test("Fingerprint beruecksichtigt Zustaendige und Quelltitel", () => checkFingerprint(rust));

test("Gegenprobe: jeder fehlende Hash-Eingang wird erkannt", () => {
  for (const field of ["assignee", "source.title"]) {
    const broken = rust.replace(`        r.${field}.hash(&mut h);\n`, "");
    assert.notEqual(broken, rust);
    assert.throws(() => checkFingerprint(broken), /muss in den Fingerprint eingehen/);
  }
});
