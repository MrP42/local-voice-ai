// lva#1249: Ablage der Übersetzungskorrekturen je Schlüssel.
// Lauf: node --test scripts/korrektur-ablage.test.mjs (Node >= 22.6; Typen werden beim Laden entfernt).
import assert from "node:assert/strict";
import test from "node:test";

import {
  korrekturAblage,
  leseMitVorrang,
  schreibKetten,
} from "../src/lib/reader/korrekturAblage.ts";

/** Handgesteuerte Uhr: `vor(ms)` lässt fällige Zeitgeber laufen. */
function uhr() {
  let jetzt = 0;
  let nr = 0;
  const offen = new Map();
  return {
    setTimeout(f, ms) {
      nr += 1;
      offen.set(nr, { f, um: jetzt + ms });
      return nr;
    },
    clearTimeout(h) {
      offen.delete(h);
    },
    async vor(ms) {
      jetzt += ms;
      for (;;) {
        const faellig = [...offen.entries()].filter(([, z]) => z.um <= jetzt);
        if (faellig.length === 0) break;
        for (const [h, z] of faellig) {
          offen.delete(h);
          z.f();
        }
      }
      await ruhig();
    },
  };
}
const ruhig = () => new Promise((r) => setImmediate(r));

/** Kern-Attrappe: jeder Aufruf wartet, bis der Test ihn beantwortet. */
function kern() {
  const auftraege = [];
  const abgelegt = new Map();
  const schreiben = (k, wert) =>
    new Promise((resolve) => {
      auftraege.push({
        k,
        wert,
        ok: () => {
          abgelegt.set(JSON.stringify([k.seite, k.text, k.lang]), wert);
          resolve({ ok: true });
        },
        fehl: () => resolve({ ok: false, fehler: "Platte voll" }),
      });
    });
  return { auftraege, abgelegt, schreiben };
}

const EN = { seite: "p1", text: "Guten Tag.", lang: "English" };
const FR = { seite: "p1", text: "Guten Tag.", lang: "French" };
const id = (k) => JSON.stringify([k.seite, k.text, k.lang]);

test("vorgemerkt ist sofort nachschlagbar, geschrieben wird nach der Ruhezeit", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "Good day. Plus.");
  assert.equal(a.offen(EN), "Good day. Plus.");
  assert.equal(a.offen(FR), null);
  await u.vor(599);
  assert.equal(c.auftraege.length, 0);
  await u.vor(1);
  assert.equal(c.auftraege.length, 1);
  assert.equal(a.offen(EN), "Good day. Plus.", "laufend gilt weiter als offen");
  c.auftraege[0].ok();
  await ruhig();
  assert.equal(a.offen(EN), null);
  assert.equal(a.ausstehend(), false);
});

test("zwei schnelle Änderungen, erste Antwort kommt zuletzt: die neueste gewinnt", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A");
  await u.vor(600);
  assert.equal(c.auftraege.length, 1);
  a.vormerken(EN, "B");
  await u.vor(600);
  // Höchstens ein Auftrag je Schlüssel: B wartet, bis A fertig ist.
  assert.equal(c.auftraege.length, 1);
  assert.equal(a.offen(EN), "B");
  c.auftraege[0].ok();
  await ruhig();
  assert.equal(c.auftraege.length, 2);
  assert.equal(c.auftraege[1].wert, "B");
  c.auftraege[1].ok();
  await ruhig();
  assert.equal(c.abgelegt.get(id(EN)), "B");
  assert.equal(a.offen(EN), null);
});

test("Schlüssel sind getrennt: Sprachwechsel schreibt unter der alten Sprache", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "Good day. Plus.");
  a.vormerken(FR, "Bonjour. Plus.");
  await u.vor(600);
  assert.deepEqual(
    c.auftraege.map((x) => [x.k.lang, x.wert]),
    [
      ["English", "Good day. Plus."],
      ["French", "Bonjour. Plus."],
    ],
  );
});

test("Schreibfehler: Text bleibt vorgemerkt und wird erneut versucht", async () => {
  const u = uhr();
  const c = kern();
  const fehler = [];
  const a = korrekturAblage(c.schreiben, {
    uhr: u,
    wiederholung: [1000, 3000],
    fehler: (_k, m) => fehler.push(m),
  });
  a.vormerken(EN, "A");
  await u.vor(600);
  c.auftraege[0].fehl();
  await ruhig();
  assert.deepEqual(fehler, ["Platte voll"]);
  assert.equal(a.offen(EN), "A");
  await u.vor(999);
  assert.equal(c.auftraege.length, 1);
  await u.vor(1);
  assert.equal(c.auftraege.length, 2);
  c.auftraege[1].fehl();
  await ruhig();
  await u.vor(3000);
  assert.equal(c.auftraege.length, 3);
  c.auftraege[2].ok();
  await ruhig();
  assert.equal(c.abgelegt.get(id(EN)), "A");
  assert.equal(a.ausstehend(), false);
});

test("Schreibfehler, dann neuere Eingabe: die neuere wird geschrieben, nicht die alte", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u, wiederholung: [1000] });
  a.vormerken(EN, "A");
  await u.vor(600);
  a.vormerken(EN, "B");
  c.auftraege[0].fehl();
  await ruhig();
  assert.equal(a.offen(EN), "B");
  await u.vor(1000);
  assert.equal(c.auftraege.at(-1).wert, "B");
});

test("hängender Aufruf blockiert weder Nachschlagen noch andere Schlüssel", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A");
  await u.vor(600);
  a.vormerken(EN, "B");
  a.vormerken(FR, "C");
  await u.vor(600);
  assert.equal(a.offen(EN), "B");
  assert.equal(c.auftraege.at(-1).k.lang, "French");
  c.auftraege.at(-1).ok();
  await ruhig();
  assert.equal(a.offen(FR), null);
  assert.equal(a.ausstehend(), true, "EN hängt noch");
});

test("jetzt() schreibt ohne Ruhezeit (Ansicht verlassen)", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A");
  a.jetzt();
  await ruhig();
  assert.equal(c.auftraege.length, 1);
  await u.vor(600);
  assert.equal(c.auftraege.length, 1, "kein zweites Schreiben durch den alten Zeitgeber");
});

test("gespeichert wird je gelungenem Schreiben gemeldet", async () => {
  const u = uhr();
  const c = kern();
  const gemeldet = [];
  const a = korrekturAblage(c.schreiben, {
    uhr: u,
    gespeichert: (k, w) => gemeldet.push([k.lang, w]),
  });
  a.vormerken(EN, "A");
  await u.vor(600);
  c.auftraege[0].ok();
  await ruhig();
  assert.deepEqual(gemeldet, [["English", "A"]]);
});

test("Rand des Originals zählt nicht: eine Warteschlange wie im Kern", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken({ ...EN, text: "Guten Tag. " }, "A");
  await u.vor(600);
  a.vormerken(EN, "B");
  assert.equal(a.offen({ ...EN, text: " Guten Tag." }), "B");
  await u.vor(600);
  assert.equal(c.auftraege.length, 1, "B wartet hinter A, statt parallel zu schreiben");
  c.auftraege[0].ok();
  await ruhig();
  assert.equal(c.auftraege[1].wert, "B");
});

test("Beenden (lva#1256): schreibeAlles wartet auch auf Neueres, das während eines laufenden Schreibens dazukam", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A.");
  await u.vor(600);
  a.vormerken(EN, "B.");
  let ergebnis = null;
  void a.schreibeAlles(5000).then((ok) => (ergebnis = ok));
  await ruhig();
  assert.equal(ergebnis, null);
  c.auftraege[0].ok();
  await ruhig();
  assert.equal(ergebnis, null, "B ist noch nicht bestätigt");
  assert.equal(c.auftraege[1].wert, "B.");
  c.auftraege[1].ok();
  await ruhig();
  assert.equal(ergebnis, true);
  assert.equal(c.abgelegt.get(id(EN)), "B.");
});

test("Beenden (lva#1256): scheitert ein Schreiben, meldet schreibeAlles false und behält den Text", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A.");
  const alles = a.schreibeAlles(5000);
  c.auftraege[0].fehl();
  assert.equal(await alles, false);
  assert.equal(a.offen(EN), "A.");
  // Der nächste Versuch schreibt sofort, ohne die Wartezeit der Wiederholung.
  const erneut = a.schreibeAlles(5000);
  c.auftraege[1].ok();
  assert.equal(await erneut, true);
});

test("Beenden (lva#1256): ein hängendes Schreiben endet nach der Frist mit false", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A.");
  const alles = a.schreibeAlles(5000);
  await u.vor(5000);
  assert.equal(await alles, false);
  assert.equal(a.offen(EN), "A.");
});

// lva#1256, Fixrunde 3: je KI-Dokument eine eigene Kette.
const dokument = (k) => JSON.stringify([k.seite, k.id]);
const A = { seite: "p1", id: "a" };
const B = { seite: "p1", id: "b" };

test("Schreibketten (lva#1256): B verdrängt das gescheiterte A nicht, die Wiederholung schreibt den neuesten Stand", async () => {
  const u = uhr();
  const c = kern();
  const a = schreibKetten(dokument, c.schreiben, { uhr: u });
  a.vormerken(A, "A1");
  await u.vor(600);
  c.auftraege[0].fehl();
  await ruhig();
  a.vormerken(B, "B1");
  let ergebnis;
  void a.schreibeAlles(5000).then((ok) => (ergebnis = ok));
  await ruhig();
  assert.deepEqual(
    c.auftraege.slice(1).map((x) => [x.k.id, x.wert]),
    [
      ["a", "A1"],
      ["b", "B1"],
    ],
  );
  c.auftraege[2].ok();
  await ruhig();
  c.auftraege[1].fehl();
  await ruhig();
  assert.equal(ergebnis, false);
  assert.equal(a.offen(A), "A1");
  // Neuer Stand von A: die Wiederholung schreibt ihn, nie mehr den alten.
  a.vormerken(A, "A2");
  await u.vor(600);
  assert.equal(c.auftraege.at(-1).wert, "A2");
  c.auftraege.at(-1).ok();
  await ruhig();
  await u.vor(60_000);
  assert.equal(a.ausstehend(), false);
  assert.deepEqual(
    c.auftraege.filter((x) => x.k.id === "a").map((x) => x.wert),
    ["A1", "A1", "A2"],
  );
});

test("Schreibketten (lva#1256): verwerfen lässt nichts mehr schreiben, auch nach einem laufenden Fehlschlag", async () => {
  const u = uhr();
  const c = kern();
  const fehler = [];
  const a = schreibKetten(dokument, c.schreiben, {
    uhr: u,
    fehler: (k) => fehler.push(k.id),
  });
  a.vormerken(A, "A1");
  a.verwerfen(A);
  await u.vor(600);
  assert.equal(c.auftraege.length, 0);
  a.vormerken(B, "B1");
  await u.vor(600);
  a.verwerfen(B);
  c.auftraege[0].fehl();
  await ruhig();
  await u.vor(60_000);
  assert.equal(c.auftraege.length, 1);
  assert.deepEqual(fehler, []);
  assert.equal(a.ausstehend(), false);
});

test("Schreibketten (lva#1256): ein verschwundenes Dokument wird gemeldet verworfen, nicht endlos wiederholt", async () => {
  const u = uhr();
  const auftraege = [];
  const gemeldet = [];
  const a = schreibKetten(
    dokument,
    (k, wert) =>
      new Promise((resolve) => auftraege.push({ k, wert, resolve })),
    {
      uhr: u,
      entfallen: (k, wert, meldung) => gemeldet.push([k.id, wert, meldung]),
    },
  );
  a.vormerken(A, "A1");
  await u.vor(600);
  // Während des Schreibens kam Neueres: auch dafür gibt es kein Ziel mehr.
  a.vormerken(A, "A2");
  auftraege[0].resolve({
    ok: false,
    fehler: "book_ai:document_missing",
    endgueltig: true,
  });
  await ruhig();
  await u.vor(60_000);
  assert.equal(auftraege.length, 1);
  assert.equal(a.offen(A), null);
  assert.equal(a.ausstehend(), false);
  assert.deepEqual(gemeldet, [["a", "A2", "book_ai:document_missing"]]);
});

test("Schreibketten (lva#1256): endgültig Verschwundenes lässt das Beenden nicht scheitern", async () => {
  const u = uhr();
  const a = schreibKetten(
    dokument,
    async () => ({ ok: false, fehler: "weg", endgueltig: true }),
    { uhr: u },
  );
  a.vormerken(A, "A1");
  assert.equal(await a.schreibeAlles(5000), true);
});

test("Lesen (lva#1256): Ungeschriebenes geht vor dem Kern, auch wenn es während des Lesens entstand", async () => {
  const offene = new Map();
  const ablage = { offen: (k) => offene.get(k.id) ?? null };
  offene.set("a", "noch nicht geschrieben");
  let gelesen = 0;
  const lies = async () => {
    gelesen += 1;
    return "aus dem Kern";
  };
  assert.equal(await leseMitVorrang(ablage, A, lies), "noch nicht geschrieben");
  assert.equal(gelesen, 0);
  offene.clear();
  assert.equal(await leseMitVorrang(ablage, A, lies), "aus dem Kern");
  assert.equal(
    await leseMitVorrang(ablage, A, async () => {
      offene.set("a", "inzwischen getippt");
      return "aus dem Kern";
    }),
    "inzwischen getippt",
  );
  offene.clear();
  assert.equal(await leseMitVorrang(ablage, A, async () => null), null);
});
