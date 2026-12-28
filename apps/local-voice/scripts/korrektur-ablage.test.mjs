// lva#1249: Ablage der Übersetzungskorrekturen je Schlüssel.
// Lauf: node --test scripts/korrektur-ablage.test.mjs (Node >= 22.6; Typen werden beim Laden entfernt).
import assert from "node:assert/strict";
import test from "node:test";

import * as ablageModul from "../src/lib/reader/korrekturAblage.ts";

// Als Namensraum: auf älteren Ständen fehlen Ausfuhren, dann scheitern nur
// deren Tests.
const { korrekturAblage, schreibKetten } = ablageModul;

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
  assert.equal(
    c.auftraege.length,
    1,
    "kein zweites Schreiben durch den alten Zeitgeber",
  );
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
  assert.equal(
    c.auftraege.length,
    1,
    "B wartet hinter A, statt parallel zu schreiben",
  );
  c.auftraege[0].ok();
  await ruhig();
  assert.equal(c.auftraege[1].wert, "B");
});

// lva#1256: Vor einem Übersetzungsstart werden offene Korrekturen bestätigt.
const alle = () => true;

test("schreibe(): wartet auch auf Neueres, das während eines laufenden Schreibens dazukam", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A.");
  await u.vor(600);
  a.vormerken(EN, "B.");
  let ergebnis = null;
  void a.schreibe(alle, 5000).then((ok) => (ergebnis = ok));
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

test("schreibe(): ein Fehlschlag (Platte voll) meldet false und behält den Text", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A.");
  const alles = a.schreibe(alle, 5000);
  c.auftraege[0].fehl();
  assert.equal(await alles, false);
  assert.equal(a.offen(EN), "A.");
  // Der nächste Versuch schreibt sofort, ohne die Wartezeit der Wiederholung.
  const erneut = a.schreibe(alle, 5000);
  c.auftraege[1].ok();
  assert.equal(await erneut, true);
});

test("schreibe(): ein hängendes Schreiben endet nach der Frist mit false", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A.");
  const alles = a.schreibe(alle, 5000);
  await u.vor(5000);
  assert.equal(await alles, false);
  assert.equal(a.offen(EN), "A.");
});

test("schreibe(): wartet nur auf die passende Seite, ein fremdes Scheitern hält nicht auf", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  const P2 = { seite: "p2", text: "Guten Tag.", lang: "English" };
  a.vormerken(EN, "A1");
  await u.vor(600);
  c.auftraege[0].fehl();
  await ruhig();
  a.vormerken(P2, "B1");
  let ergebnis;
  void a.schreibe((k) => k.seite === "p2", 5000).then((ok) => (ergebnis = ok));
  await ruhig();
  assert.deepEqual(
    c.auftraege.slice(1).map((x) => [x.k.seite, x.wert]),
    [["p2", "B1"]],
  );
  c.auftraege[1].ok();
  await ruhig();
  assert.equal(ergebnis, true);
  assert.equal(a.offen(EN), "A1");
});

// Löschen des Ziels (Seite): nichts still verlieren, nichts mehr schreiben.
const p1 = (k) => k.seite === "p1";

test("Löschen: während des Löschens wird nicht geschrieben, scheitert es, geht es weiter", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A.");
  a.anhalten(p1);
  await u.vor(60_000);
  assert.equal(c.auftraege.length, 0);
  a.fortsetzen(p1);
  await u.vor(600);
  assert.equal(c.auftraege.length, 1);
  c.auftraege[0].ok();
  await ruhig();
  assert.equal(a.offen(EN), null);
});

test("Löschen: der Text bleibt verwaist erreichbar, wird nie mehr geschrieben und bis zum Verwerfen gehalten", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  let gemeldet = 0;
  a.beiVerwaisten(() => (gemeldet += 1));
  a.vormerken(EN, "A.");
  await u.vor(600);
  a.vormerken(EN, "B.");
  a.anhalten(p1);
  a.verwaisen(p1);
  assert.deepEqual(
    a.verwaiste().map((v) => [v.schluessel.seite, v.wert]),
    [["p1", "B."]],
  );
  assert.ok(gemeldet > 0);
  assert.equal(a.ausstehend(), false, "Verwaistes hält keinen Start auf");
  // Der laufende Auftrag von vorher endet, egal wie: der neueste Text bleibt.
  c.auftraege[0].ok();
  await ruhig();
  await u.vor(60_000);
  assert.equal(c.auftraege.length, 1);
  assert.deepEqual(
    a.verwaiste().map((v) => v.wert),
    ["B."],
  );
  assert.equal(await a.schreibe(alle, 5000), true);
  a.verwerfen(a.verwaiste()[0].schluessel);
  assert.deepEqual(a.verwaiste(), []);
  assert.equal(a.offen(EN), null);
});

test("Löschen: ein gescheiterter Auftrag nach dem Löschen lässt den Text bestehen", async () => {
  const u = uhr();
  const c = kern();
  const fehler = [];
  const a = korrekturAblage(c.schreiben, {
    uhr: u,
    fehler: (_k, m) => fehler.push(m),
  });
  a.vormerken(EN, "A.");
  await u.vor(600);
  a.anhalten(p1);
  a.verwaisen(p1);
  c.auftraege[0].fehl();
  await ruhig();
  await u.vor(60_000);
  assert.deepEqual(
    a.verwaiste().map((v) => v.wert),
    ["A."],
  );
  assert.equal(c.auftraege.length, 1);
  assert.deepEqual(
    fehler,
    [],
    "ein Ziel, das es nicht gibt, meldet keinen Fehler mehr",
  );
});

test("Löschen: bestätigt Geschriebenes erscheint nicht als verwaist", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A.");
  await u.vor(600);
  c.auftraege[0].ok();
  await ruhig();
  a.verwaisen(p1);
  assert.deepEqual(a.verwaiste(), []);
});

// Mehrere Schlüssel: je Ziel eine eigene Kette.
const dokument = (k) => JSON.stringify([k.seite, k.id]);
const A = { seite: "p1", id: "a" };
const B = { seite: "p1", id: "b" };

test("Schreibketten: B verdrängt das gescheiterte A nicht, die Wiederholung schreibt den neuesten Stand", async () => {
  const u = uhr();
  const c = kern();
  const a = schreibKetten(dokument, c.schreiben, { uhr: u });
  a.vormerken(A, "A1");
  await u.vor(600);
  c.auftraege[0].fehl();
  await ruhig();
  a.vormerken(B, "B1");
  let ergebnis;
  void a.schreibe(() => true, 5000).then((ok) => (ergebnis = ok));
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

test("Schreibketten: verwerfen lässt nichts mehr schreiben, auch nach einem laufenden Fehlschlag", async () => {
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

// lva#1256: Die Bestätigung während des Löschens vergisst nichts.

test("Löschen: bestätigt sich der laufende Auftrag vor der Löschantwort, bleibt der Text verwaist erreichbar", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A.");
  await u.vor(600);
  a.anhalten(p1);
  c.auftraege[0].ok();
  await ruhig();
  a.verwaisen(p1);
  assert.deepEqual(
    a.verwaiste().map((v) => v.wert),
    ["A."],
  );
});

test("Löschen: bestätigt und dann doch nicht gelöscht, bleibt kein Rest", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A.");
  await u.vor(600);
  a.anhalten(p1);
  c.auftraege[0].ok();
  await ruhig();
  a.fortsetzen(p1);
  await u.vor(60_000);
  assert.equal(c.auftraege.length, 1);
  a.verwaisen(p1);
  assert.deepEqual(a.verwaiste(), []);
});

test("Löschen: geschachtelte Sperren, die innere Freigabe hebt die äußere nicht auf", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  const alles = () => true;
  a.anhalten(alles);
  a.anhalten(p1);
  a.fortsetzen(p1);
  a.vormerken(EN, "A.");
  await u.vor(60_000);
  assert.equal(c.auftraege.length, 0);
  a.fortsetzen(alles);
  await u.vor(600);
  assert.equal(c.auftraege.length, 1);
});

// Buch löschen und Zusammenführen: erst alles festhalten, dann jedes Ziel prüfen.

test("Sicherung: ein während des Vorgangs bestätigter Text eines verlorenen Ziels bleibt erreichbar", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  const NEBEN = { seite: "p2", text: "Good day.", lang: "German" };
  a.vormerken(NEBEN, "Nebenfassung.");
  await u.vor(600);
  a.vormerken(EN, "Bleibt.");
  await ablageModul.unterSicherung(
    a,
    () => true,
    async () => {
      c.auftraege[0].ok();
      await ruhig();
      await u.vor(60_000);
      assert.equal(c.auftraege.length, 1, "während des Vorgangs kein Schreiben");
    },
    async (k) => k.seite === "p2",
  );
  assert.deepEqual(
    a.verwaiste().map((v) => [v.schluessel.seite, v.wert]),
    [["p2", "Nebenfassung."]],
  );
  await u.vor(600);
  assert.deepEqual(
    c.auftraege.slice(1).map((x) => x.wert),
    ["Bleibt."],
  );
});

test("Sicherung: scheitert der Vorgang oder die Prüfung, geht nichts verloren", async () => {
  const u = uhr();
  const c = kern();
  const a = korrekturAblage(c.schreiben, { uhr: u });
  a.vormerken(EN, "A.");
  await assert.rejects(
    ablageModul.unterSicherung(
      a,
      () => true,
      async () => {
        throw new Error("Kern weg");
      },
      async () => false,
    ),
    /Kern weg/,
  );
  await u.vor(600);
  assert.equal(c.auftraege.length, 1, "Ziel da: weiter wie zuvor");
  a.vormerken(FR, "F.");
  await ablageModul.unterSicherung(
    a,
    () => true,
    async () => {},
    async () => {
      throw new Error("Seitenliste nicht lesbar");
    },
  );
  assert.deepEqual(
    a.verwaiste().map((v) => v.wert).sort(),
    ["A.", "F."],
  );
});

// Vormerkung im Speicher des Fensters: übersteht Neuladen und Absturz.

/** `localStorage`-Attrappe; `voll` lässt das Ablegen scheitern. */
function speicher() {
  const daten = new Map();
  return {
    daten,
    voll: false,
    get length() {
      return daten.size;
    },
    key: (i) => [...daten.keys()][i] ?? null,
    getItem: (k) => daten.get(k) ?? null,
    setItem(k, v) {
      if (this.voll) throw new Error("QuotaExceededError");
      daten.set(k, v);
    },
    removeItem: (k) => void daten.delete(k),
  };
}
const mitVormerkung = (s, c, u, mehr = {}) =>
  korrekturAblage(c.schreiben, {
    uhr: u,
    vormerkung: ablageModul.speicherVormerkung(() => s),
    ...mehr,
  });

test("Vormerkung: jede Eingabe steht sofort im Speicher, Bestätigtes verschwindet", async () => {
  const u = uhr();
  const c = kern();
  const s = speicher();
  const a = mitVormerkung(s, c, u);
  a.vormerken(EN, "A.");
  assert.equal(s.daten.size, 1);
  await u.vor(600);
  a.vormerken(EN, "B.");
  assert.match([...s.daten.values()][0], /"B\."/);
  c.auftraege[0].ok();
  await ruhig();
  assert.equal(s.daten.size, 1, "B ist noch nicht bestätigt");
  await u.vor(600);
  c.auftraege[1].ok();
  await ruhig();
  assert.equal(s.daten.size, 0);
});

test("Vormerkung: nach dem Neustart erst prüfen, dann schreiben; Getipptes gewinnt", async () => {
  const s = speicher();
  mitVormerkung(s, kern(), uhr()).vormerken(EN, "Aus der alten Sitzung.");
  const u = uhr();
  const c = kern();
  const a = mitVormerkung(s, c, u);
  assert.equal(a.offen(EN), "Aus der alten Sitzung.");
  await u.vor(60_000);
  assert.equal(c.auftraege.length, 0, "vor der Zielprüfung kein Schreiben");
  a.vormerken(EN, "Neu getippt.");
  await a.wiederaufnehmen(async () => false);
  await u.vor(600);
  assert.deepEqual(
    c.auftraege.map((x) => x.wert),
    ["Neu getippt."],
  );
});

test("Vormerkung: fehlt das Ziel, bleibt der Text angeboten, bis er verworfen ist", async () => {
  const s = speicher();
  mitVormerkung(s, kern(), uhr()).vormerken(EN, "Ohne Seite.");
  const c = kern();
  const u = uhr();
  const a = mitVormerkung(s, c, u);
  await a.wiederaufnehmen(async () => true);
  await u.vor(60_000);
  assert.equal(c.auftraege.length, 0);
  assert.deepEqual(
    a.verwaiste().map((v) => v.wert),
    ["Ohne Seite."],
  );
  // Auch der nächste Start zeigt ihn, ohne erneut zu prüfen.
  const b = mitVormerkung(s, kern(), uhr());
  assert.deepEqual(
    b.verwaiste().map((v) => v.wert),
    ["Ohne Seite."],
  );
  b.verwerfen(b.verwaiste()[0].schluessel);
  assert.equal(s.daten.size, 0);
});

test("Vormerkung: ist der Speicher voll, bleibt kein älterer Stand liegen, und es wird gemeldet", async () => {
  const s = speicher();
  const c = kern();
  const gemeldet = [];
  const a = mitVormerkung(s, c, uhr(), {
    nichtVorgemerkt: (k) => gemeldet.push(k.seite),
  });
  a.vormerken(EN, "A.");
  s.voll = true;
  a.vormerken(EN, "B.");
  a.vormerken(EN, "B, weiter.");
  assert.equal(s.daten.size, 0, "A.“ darf nicht wiederkommen");
  assert.deepEqual(gemeldet, ["p1"]);
  assert.equal(a.offen(EN), "B, weiter.");
});
