// Paket A1: reine Logik der Projektordner. Lauf: node --test scripts/ablage-projektordner.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import {
  ersterOrdner,
  projektInhalt,
  projektVon,
  wurzelnTeilen,
} from "../src/components/ablage/projektordner.ts";

const o = (id, eltern = null, dateien = 0, projekt) => ({
  id,
  eltern,
  dateien,
  wiederhergestellt: false,
  ...(projekt ? { projekt } : {}),
});
const p = (id, archiviert = false) => ({ id, titel: id, archiviert });
const k = (ordner) => ({ ordner, kinder: [], tiefe: 0 });

test("Bindung gilt nur am obersten Ordner und fehlt bei altem Kern", () => {
  assert.equal(projektVon(null), null);
  assert.equal(projektVon(o("a")), null);
  assert.equal(projektVon(o("a", "b", 0, p("x"))), null);
  assert.equal(projektVon(o("a", null, 0, p("x"))).id, "x");
});

test("Wurzeln teilen: Projekte, Archiv, eigene Ordner", () => {
  const t = wurzelnTeilen([
    k(o("a")),
    k(o("b", null, 0, p("x"))),
    k(o("c", null, 0, p("y", true))),
  ]);
  assert.deepEqual(
    [t.projekte, t.archivierte, t.meine].map((l) => l.map((x) => x.ordner.id)),
    [["b"], ["c"], ["a"]],
  );
});

test("Start im ersten eigenen Ordner, sonst im ersten Ordner", () => {
  const proj = o("b", null, 0, p("x"));
  assert.equal(ersterOrdner([proj, o("a")]).id, "a");
  assert.equal(ersterOrdner([proj]).id, "b");
  assert.equal(ersterOrdner([]), null);
});

test("Inhalt zählt den ganzen Unterbaum, unabhängig von der Reihenfolge", () => {
  const liste = [
    o("enkel", "kind", 4),
    o("kind", "wurzel", 2),
    o("wurzel", null, 1, p("x")),
    o("fremd", null, 9),
  ];
  const r = projektInhalt(liste, "x");
  assert.deepEqual([r.ordner.id, r.dateien, r.unterordner], ["wurzel", 7, 2]);
  assert.equal(projektInhalt(liste, "y"), null);
  // Ein Kreis in den Daten beendet die Zählung trotzdem.
  assert.equal(
    projektInhalt(
      [o("w", null, 1, p("x")), o("a", "b", 5), o("b", "a", 5)],
      "x",
    ).dateien,
    1,
  );
});
