import { test } from "node:test";
import assert from "node:assert/strict";
import { stripTypeScriptTypes } from "node:module";
import { readFileSync } from "node:fs";

process.env.TZ = "Europe/Berlin";
const source = readFileSync(new URL("../../src/components/settings/meetings/projects/overviewModel.ts", import.meta.url), "utf8");
const load = (text) => import(`data:text/javascript;base64,${Buffer.from(stripTypeScriptTypes(text)).toString("base64")}`);
const stamp = (value) => Date.parse(value) / 1000;
const rows = [
  { id: "old", started_at: stamp("2026-10-24T23:30:00+02:00"), created_at: 0 },
  { id: "new", started_at: stamp("2026-10-25T23:30:00+01:00"), created_at: 0 },
  { id: "empty", started_at: null, created_at: stamp("2026-10-25T00:30:00+02:00") },
];

test("Tagesgruppen sind lokal, absteigend und nutzen created_at ohne Aufnahme", async () => {
  const { groupByDay } = await load(source);
  const groups = groupByDay(rows);
  assert.deepEqual(groups.map((g) => g.items.map((r) => r.id)), [["new", "empty"], ["old"]]);
  assert.deepEqual(rows.map((r) => r.id), ["old", "new", "empty"]);
  assert.deepEqual(groupByDay([]), []);
});

test("Heute und Gestern folgen Kalendertagen auch bei Zeitumstellung", async () => {
  const { relativeDay } = await load(source);
  const now = new Date("2026-10-26T00:15:00+01:00");
  assert.equal(relativeDay(new Date("2026-10-25T00:30:00+02:00"), now), "yesterday");
  assert.equal(relativeDay(now, now), "today");
  assert.equal(relativeDay(new Date("2026-10-24T23:30:00+02:00"), now), null);
});

test("Gegenprobe: UTC-Gruppierung trennt zwei Aufnahmen desselben lokalen Tages", async () => {
  const baseline = source.replace("date.getFullYear(), date.getMonth(), date.getDate()", "date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate()");
  assert.notEqual(baseline, source);
  const { groupByDay } = await load(baseline);
  assert.throws(() => assert.deepEqual(groupByDay(rows).map((g) => g.items.map((r) => r.id)), [["new", "empty"], ["old"]]));
});

test("Projektfarben bleiben ohne gespeicherte Farbe stabil und respektieren vorhandene Farben", async () => {
  const { projectColor } = await load(source);
  assert.equal(projectColor("f1", "#d13438"), "#d13438");
  assert.equal(projectColor("f1", null), projectColor("f1", null));
  assert.notEqual(projectColor("f1", null), projectColor("f2", null));
  assert.match(projectColor("f1", null), /^#[0-9a-f]{6}$/);
});

test("Gegenprobe: ohne Farbrückfall verschwinden die Projektfarben", async () => {
  const baseline = source.replace("return PROJECT_COLORS[hash % PROJECT_COLORS.length];", 'return "";');
  assert.notEqual(baseline, source);
  const { projectColor } = await load(baseline);
  assert.throws(() => assert.match(projectColor("f1", null), /^#[0-9a-f]{6}$/));
});
