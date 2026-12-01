import { test } from "node:test";
import assert from "node:assert/strict";
import { stripTypeScriptTypes } from "node:module";
import { readFileSync } from "node:fs";

const source = readFileSync(new URL("../../src/lib/meetingTabs.ts", import.meta.url), "utf8");
const load = (text) => import(`data:text/javascript;base64,${Buffer.from(stripTypeScriptTypes(text)).toString("base64")}`);

test("Meine Notizen ist ein gueltiger, persistierbarer Blattreiter", async () => {
  const { isCenterTab } = await load(source);
  for (const tab of ["transcript", "notes", "minutes", "slides", "compare"]) {
    assert.equal(isCenterTab(tab), true);
  }
  for (const tab of ["chat", "ai", "", "Notes", "unknown"]) {
    assert.equal(isCenterTab(tab), false);
  }
});

test("Gegenprobe: ohne Y2-Pruefung wird der neue Blattreiter verworfen", async () => {
  const baseline = source.replace(/  value === "notes" \|\|\r?\n/, "");
  assert.ok(baseline !== source, "Gegenprobe muss die Y2-Bedingung entfernen");
  const { isCenterTab } = await load(baseline);
  assert.throws(() => assert.equal(isCenterTab("notes"), true));
});
