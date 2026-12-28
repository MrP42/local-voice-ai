// lva#1256: Kennung der Übersetzungsströme, gleiche Werte wie im Kern.
// Lauf: node --test scripts/strom-kennung.test.mjs (Node >= 22.6).
import assert from "node:assert/strict";
import test from "node:test";

import { stromKennung } from "../src/lib/reader/stromKennung.ts";

test("gleiche Werte wie strom_kennung im Kern", () => {
  assert.equal(
    stromKennung("Ein Satz. Über Ärger.", "English"),
    "a4739a18e4edaefc",
  );
  assert.equal(stromKennung("  x ", "French"), "bb1e59ed90e79785");
});

test("Original und Sprache trennen", () => {
  assert.notEqual(stromKennung("Af", "English"), stromKennung("A", "fEnglish"));
  assert.notEqual(
    stromKennung("Text", "English"),
    stromKennung("Text", "French"),
  );
});
