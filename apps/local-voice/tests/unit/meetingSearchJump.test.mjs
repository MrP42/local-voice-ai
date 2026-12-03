import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";

const root = new URL("../../src/components/settings/meetings/", import.meta.url);
const settings = readFileSync(new URL("MeetingsSettings.tsx", root), "utf8");
const detail = readFileSync(new URL("MeetingDetail.tsx", root), "utf8");
const command = readFileSync(new URL("command/CommandSearch.tsx", root), "utf8");
const handler = settings.slice(settings.indexOf("const openFromCommand ="), settings.indexOf("  const goToProject ="));
const effect = detail.slice(detail.indexOf("  const handledFind ="), detail.indexOf("  // Live mitlesen:"));

function navigate(startMs, text = handler) {
  const requests = [];
  const run = new Function("select", "layout", "setCenterTab", "setFindRequest", "setRightTab",
    `${stripTypeScriptTypes(text)}\nreturn openFromCommand;`);
  run(() => {}, { drawer: { setOpen() {} } }, () => {}, (r) => requests.push(r), () => {})({
    meeting: { id: "synthetic" }, source: "transcript", query: "needle", startMs,
  });
  return requests[0];
}

function reveal(request, text = effect) {
  const calls = [];
  const segments = [
    { segment_index: 0, start_ms: 0 },
    { segment_index: 7, start_ms: 42000 },
    { segment_index: 9, start_ms: 48000 },
  ];
  const run = new Function("useRef", "find", "useEffect", "findRequest", "loading", "meetingId",
    "segments", "setCenterTab", "setHighlightIndex", "highlightTimer", "clearTimeout", "setTimeout",
    "SOURCE_HIGHLIGHT_MS", stripTypeScriptTypes(text));
  run(() => ({ current: null }), {
    openFindWith: (q) => calls.push(["find", q]),
    closeFind: () => calls.push(["close"]),
  }, (fn) => fn(), request, false, "synthetic", segments,
  (tab) => calls.push(["tab", tab]), (index) => calls.push(["highlight", index]),
  { current: null }, () => {}, () => 1, 2000);
  return calls;
}

test("Strg+K reicht die Fundzeit auch bei null Sekunden weiter", () => {
  assert.equal(navigate(42000).startMs, 42000);
  assert.equal(navigate(0).startMs, 0);
});

test("Auswahl im Befehlsfeld übergibt die Zeit des gewählten Treffers", () => {
  const start = command.indexOf("        onOpenMeeting({");
  const call = command.slice(start, command.indexOf("        onClose();", start));
  const run = new Function("onOpenMeeting", "option", "results", call);
  for (const time of [0, 42000, null]) {
    let target;
    run((t) => { target = t; }, { item: { meeting: { id: "synthetic" }, hit_source: "transcript", hit_start_ms: time }, group: "transcript" }, { query: "needle" });
    assert.equal(target.startMs, time);
  }
});

test("Fundzeit zeigt die spätere Zeile direkt statt den ersten Texttreffer", () => {
  assert.deepEqual(reveal({ meetingId: "synthetic", query: "needle", nonce: 1, startMs: 42000 }), [
    ["close"], ["tab", "transcript"], ["highlight", 7],
  ]);
  assert.deepEqual(reveal({ meetingId: "synthetic", query: "needle", nonce: 2, startMs: 0 }), [
    ["close"], ["tab", "transcript"], ["highlight", 0],
  ]);
});

test("eine Sprunganfrage für eine andere Aufnahme verändert die Ansicht nicht", () => {
  assert.deepEqual(reveal({ meetingId: "other", query: "needle", nonce: 1, startMs: 42000 }), []);
});

test("ohne passende Fundzeit bleibt die Textsuche als Rückfall", () => {
  for (const startMs of [null, undefined, 99999]) {
    assert.deepEqual(reveal({ meetingId: "synthetic", query: "needle", nonce: 1, startMs }), [["find", "needle"]]);
  }
});

test("Gegenprobe: ohne Weitergabe der Zeit landet der Sprung wieder in der Textsuche", () => {
  const baseline = handler.replace("startMs, nonce:", "nonce:");
  assert.notEqual(baseline, handler);
  assert.deepEqual(reveal(navigate(42000, baseline)), [["find", "needle"]]);
});
