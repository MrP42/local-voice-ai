import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import test from "node:test";

const source = readFileSync(
  new URL("../tests/meeting-notes.spec.ts", import.meta.url),
  "utf8",
);
const body = source.match(
  /const openRecordingNotice = async \(page: Page\) => \{([\s\S]*?)\n\};/,
)?.[1];
assert.ok(body, "Der echte Helfer muss ausgefuehrt werden");

// Die Kapsel hat genau einen Knopf; ein weiterer liegt ausserhalb ihres Bereichs.
async function openNotice(code) {
  let clicked = false;
  const buttons = [{ area: "rec-live" }, { area: "other" }];
  const locator = (items) => ({
    getByTestId: (id) => locator(id === "recording-notice-open" ? items : []),
    async click() {
      assert.equal(items.length, 1, "Klick braucht einen eindeutigen Treffer");
      assert.equal(items[0].area, "rec-live");
      clicked = true;
    },
    count: () => items.length,
  });
  const dialog = {
    getByTestId: (id) => ({ visible: clicked && id === "recording-notice" }),
  };
  const page = {
    getByTestId: (id) =>
      locator(id === "recording-notice-open" ? buttons : buttons.filter((b) => b.area === id)),
    getByRole: (role) => {
      assert.equal(role, "dialog");
      return dialog;
    },
  };
  const result = await runInNewContext(`(async () => {${code}\n})()`, {
    page,
    startRecording: async () => {},
    openRecordings: async () => {},
    expect: (target) => ({
      toHaveCount: async (count) => assert.equal(target.count(), count, "Trefferzahl"),
      toBeVisible: async () => assert.equal(target.visible, true),
    }),
  });
  assert.equal(result, dialog);
  assert.equal(clicked, true);
}

test("Hinweis-Helfer oeffnet genau den Knopf in der Aufnahmekapsel", async () => {
  await openNotice(body);
});

test("Gegenprobe: Null-Erwartung verhindert das Oeffnen des vorhandenen Knopfs", async () => {
  const broken = body.replace("toHaveCount(1)", "toHaveCount(0)");
  assert.notEqual(broken, body);
  await assert.rejects(openNotice(broken), /Trefferzahl/);
});

test("Gegenprobe: globaler Locator trifft auch den Knopf ausserhalb der Kapsel", async () => {
  const broken = body.replaceAll('getByTestId("rec-live").', "");
  assert.notEqual(broken, body);
  await assert.rejects(openNotice(broken), /Trefferzahl|eindeutigen Treffer/);
});
