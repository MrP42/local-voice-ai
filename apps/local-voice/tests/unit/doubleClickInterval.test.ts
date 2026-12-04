// node --experimental-strip-types --test tests/unit/doubleClickInterval.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { loadDoubleClickInterval } from "../../src/lib/doubleClickInterval.ts";

test("verwendet auch eine System-Doppelklickzeit über 500 ms", async () => {
  assert.equal(await loadDoubleClickInterval(async () => 900), 900);
  assert.equal(await loadDoubleClickInterval(async () => 250), 250);
});

test("fällt bei einem fehlgeschlagenen Systemaufruf auf 500 ms zurück", async () => {
  assert.equal(
    await loadDoubleClickInterval(async () => {
      throw new Error("IPC nicht verfügbar");
    }),
    500,
  );
});

test("verwendet für ungültige Systemwerte den Rückfall", async () => {
  for (const value of [0, -1, NaN, Infinity]) {
    assert.equal(await loadDoubleClickInterval(async () => value), 500);
  }
});
