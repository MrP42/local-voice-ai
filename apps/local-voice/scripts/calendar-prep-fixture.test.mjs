import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const root = new URL("../src-tauri/src/", import.meta.url);
const model = readFileSync(new URL("managers/calendar/model.rs", root), "utf8");
const prep = readFileSync(new URL("managers/people/prep.rs", root), "utf8");

// Offline tripwire for an incomplete fixture; Rust compilation remains the type check.
function checkFixture(source) {
  const fields = model.match(/pub struct CalEvent \{([\s\S]*?)\n\}/);
  assert.ok(fields, "calendar model must exist");
  const fixture = source.match(
    /fn event\(uid: &str, start_ms: i64, attendees: Vec<Attendee>\) -> CalEvent \{\s*CalEvent \{([\s\S]*?)\n        \}/,
  );
  assert.ok(fixture, "preparation fixture must exist");
  for (const [, field] of fields[1].matchAll(/^    pub (\w+):/gm)) {
    assert.match(fixture[1], new RegExp(`^\\s*${field}\\s*[:,]`, "m"),
      `preparation fixture must initialize ${field}`);
  }
}

test("preparation fixture initializes every calendar event field", () => {
  checkFixture(prep);
});

test("counterprobe: missing recurrence identity is rejected", () => {
  const incomplete = prep.replace(/^\s*instance_start: None,\r?\n/m, "\n");
  assert.throws(() => checkFixture(incomplete), {
    name: "AssertionError",
    message: "preparation fixture must initialize instance_start",
  });
});
