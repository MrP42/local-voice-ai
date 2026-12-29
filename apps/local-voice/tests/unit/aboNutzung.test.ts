import test from "node:test";
import assert from "node:assert/strict";
import {
  gueltigeFenster,
  istErschoepft,
  prozentGanz,
  zeitText,
  type AboFenster,
} from "../../src/lib/llm/aboNutzung.ts";

const JETZT = new Date(2026, 11, 29, 12, 0).getTime();
const s = (ms: number) => Math.floor(ms / 1000);
const fenster = (p: Partial<AboFenster>): AboFenster => ({
  art: "sitzung", fuer: null, prozent: 10, zurueck_um: null, dauer_min: null, ...p,
});

test("Abgelaufene Fenster fallen weg, Sitzung steht vor Woche", () => {
  const liste = gueltigeFenster({
    anbieter: "claude", status: "ok", stand: s(JETZT),
    fenster: [
      fenster({ art: "woche_modell", fuer: "Fable" }),
      fenster({ art: "woche", zurueck_um: s(JETZT) + 60 }),
      fenster({ art: "sitzung", prozent: 100, zurueck_um: s(JETZT) - 1 }),
      fenster({ art: "sitzung", zurueck_um: s(JETZT) + 60 }),
      fenster({ art: "sonstig", prozent: Number.NaN }),
    ],
  }, JETZT);
  assert.deepEqual(liste.map((f) => f.art), ["sitzung", "woche", "woche_modell"]);
});

test("Erst 100 % gilt als erreicht, gerundet wird nie auf 100", () => {
  assert.equal(prozentGanz(fenster({ prozent: 99.9 })), 99);
  assert.equal(istErschoepft(fenster({ prozent: 99.9 })), false);
  assert.equal(istErschoepft(fenster({ prozent: 100 })), true);
});

test("Heute nur die Uhrzeit, sonst mit Datum", () => {
  assert.equal(zeitText(s(new Date(2026, 11, 29, 15, 45).getTime()), JETZT, "de"), "15:45");
  assert.match(zeitText(s(new Date(2027, 0, 5, 14, 0).getTime()), JETZT, "de"), /05\.01\..*14:00/);
});
