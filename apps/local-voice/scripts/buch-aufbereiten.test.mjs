// lva#976: Knopf- und Anzeigelogik des Buchmodus (src/lib/reader/buchAufbereiten.ts).
// Lauf: node --test scripts/buch-aufbereiten.test.mjs (Node >= 22.6).
import assert from "node:assert/strict";
import * as modul from "node:module";
import test from "node:test";

modul.register("./test-stubs/hooks.mjs", import.meta.url);

const b = await import("../src/lib/reader/buchAufbereiten.ts");
const s = (phase) => ({
  id: "j",
  phase,
  kapitel_fertig: 0,
  kapitel_gesamt: 3,
  prozent: 0,
  rest_sekunden: null,
  aenderungen: [],
  fehler: null,
});

test("Knöpfe je Phase", () => {
  assert.deepEqual(b.buchSchritte(null), {
    starten: true, pausieren: false, fortsetzen: false, stoppen: false, pruefen: false,
  });
  assert.deepEqual(b.buchSchritte(s("laeuft")), {
    starten: false, pausieren: true, fortsetzen: false, stoppen: true, pruefen: false,
  });
  assert.deepEqual(b.buchSchritte(s("pausiert")), {
    starten: false, pausieren: false, fortsetzen: true, stoppen: true, pruefen: true,
  });
  assert.deepEqual(b.buchSchritte(s("gestoppt")), {
    starten: false, pausieren: false, fortsetzen: true, stoppen: false, pruefen: true,
  });
  assert.deepEqual(b.buchSchritte(s("fertig")), {
    starten: false, pausieren: false, fortsetzen: false, stoppen: false, pruefen: true,
  });
  assert.equal(b.buchSchritte(s("fehler")).starten, true);
});

test("Restzeit", () => {
  assert.equal(b.buchRestzeit(null), null);
  assert.equal(b.buchRestzeit(-1), null);
  assert.deepEqual(b.buchRestzeit(0), { einheit: "sekunden", wert: 1 });
  assert.deepEqual(b.buchRestzeit(45), { einheit: "sekunden", wert: 45 });
  assert.deepEqual(b.buchRestzeit(90), { einheit: "minuten", wert: 2 });
  assert.deepEqual(b.buchRestzeit(7199), { einheit: "minuten", wert: 120 });
  assert.deepEqual(b.buchRestzeit(10800), { einheit: "stunden", wert: 3 });
});

test("Fehlercodes", () => {
  assert.equal(b.buchFehler("job_exists"), "job_exists");
  assert.equal(b.buchFehler("irgendwas"), "general");
});
