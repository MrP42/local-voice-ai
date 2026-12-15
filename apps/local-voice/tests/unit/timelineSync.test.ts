// node --experimental-strip-types --test tests/unit/timelineSync.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import {
  bridgeProgress,
  coveredBy,
  timelinePoints,
} from "../../src/lib/library/timelineSync.ts";

const tl = {
  page_id: "p1",
  entries: [
    { start_ms: 0, end_ms: 1000, text_start: 0, text_end: 10 },
    { start_ms: 1200, end_ms: 2500, text_start: 11, text_end: 30 },
  ],
};

test("Zeitleiste liefert Satzgrenzen als Stützpunkte", () => {
  assert.deepEqual(timelinePoints(tl, "p1", 30), [
    { chars: 0, ms: 0 },
    { chars: 10, ms: 1000 },
    { chars: 11, ms: 1200 },
    { chars: 30, ms: 2500 },
  ]);
});

test("fremde Seite, zu kurzer Text oder Rückschritt: keine Ebene", () => {
  assert.deepEqual(timelinePoints(tl, "p2", 30), []);
  assert.deepEqual(timelinePoints(tl, "p1", 29), []);
  assert.deepEqual(timelinePoints(null, "p1", 30), []);
  const back = {
    page_id: "p1",
    entries: [tl.entries[1], tl.entries[0]],
  };
  assert.deepEqual(timelinePoints(back, "p1", 30), []);
});

test("Abdeckung nur innerhalb eines Satzes", () => {
  const p = timelinePoints(tl, "p1", 30);
  assert.equal(coveredBy(p, 500), true);
  assert.equal(coveredBy(p, 1100), false);
  assert.equal(coveredBy(p, 2499), true);
  assert.equal(coveredBy(p, 2500), false);
});

const points = [
  { chars: 0, ms: 0 },
  { chars: 100, ms: 10_000 },
  { chars: 120, ms: 12_000 },
  { chars: 220, ms: 22_000 },
];
test("bridgeProgress: Lesen am PC setzt den Hörstand für das iPhone", () => {
  const r = bridgeProgress(
    { offset: 170, updated: 50_000, unit: "chars" },
    { offset: 1000, updated: 10_000, unit: "ms" },
    points,
  );
  assert.deepEqual(r, { target: "audio", offset: 17_000, updated: 50_000 });
});
test("bridgeProgress: Hören am iPhone setzt den Lesestand am PC", () => {
  const r = bridgeProgress(
    { offset: 10, updated: 10_000, unit: "chars" },
    { offset: 5000, updated: 50_000, unit: "ms" },
    points,
  );
  assert.deepEqual(r, { target: "text", offset: 50, updated: 50_000 });
});
test("bridgeProgress: Lücke zwischen Sätzen, iPhone-Koordinaten und gleichzeitige Stände bleiben unverändert", () => {
  const audio = { offset: 0, updated: 10_000, unit: "ms" as const };
  assert.equal(
    bridgeProgress({ offset: 110, updated: 50_000 }, audio, points),
    null,
  );
  assert.equal(
    bridgeProgress(
      { offset: 50, updated: 50_000, source_hash: "x" },
      audio,
      points,
    ),
    null,
  );
  assert.equal(
    bridgeProgress(
      { offset: 50, updated: 10_500 },
      { offset: 0, updated: 10_000, unit: "ms" },
      points,
    ),
    null,
  );
  assert.equal(bridgeProgress({ offset: 50, updated: 1 }, null, []), null);
});
test("bridgeProgress: Ohne Hörstand entsteht einer aus dem Lesestand", () => {
  assert.deepEqual(
    bridgeProgress({ offset: 50, updated: 5000 }, null, points),
    {
      target: "audio",
      offset: 5000,
      updated: 5000,
    },
  );
});
