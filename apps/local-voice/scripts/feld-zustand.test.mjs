// lva#1256: Zustandsautomat des Übersetzungsfelds. Bearbeitbar ist nur „bereit“.
// Lauf: node --test scripts/feld-zustand.test.mjs (Node >= 22.6).
import assert from "node:assert/strict";
import test from "node:test";

import {
  bearbeitbar,
  fehlerDes,
  leererAutomat,
  markSchluessel,
  teilDes,
  uebergang,
} from "../src/lib/reader/feldZustand.ts";

const W = { seite: "p1", nr: 1, original: "Guten Tag.", lang: "English" };
const andere = {
  "andere Seite": { ...W, seite: "p2" },
  "anderes Laden": { ...W, nr: 2 },
  "anderer Text": { ...W, original: "Gute Nacht." },
  "andere Sprache": { ...W, lang: "French" },
};
const teil = { kind: "cancelled", message: "" };

const lauf = (...ereignisse) => ereignisse.reduce(uebergang, leererAutomat());
const pruefen = (wahl = W, neu = true) => ({ art: "pruefen", wahl, neu });
const still = { art: "stillstand" };
/** Bis „gelesen“: Marke der laufenden Lesung mitgeben. */
const liesBereit = (a) => uebergang(a, { art: "bereit", marke: a.gen });
const bereit = () => liesBereit(lauf(pruefen(), still));

test("bereit: nur nach bestätigtem Stillstand und gelesener Fassung dieser Wahl", () => {
  const a = bereit();
  assert.equal(a.feld.art, "bereit");
  assert.equal(bearbeitbar(a, W), true);
  for (const [was, wahl] of Object.entries(andere))
    assert.equal(bearbeitbar(a, wahl), false, was);
  assert.equal(bearbeitbar(a, null), false);
});

test("„läuft nicht“ allein genügt nicht, eine Lesung allein auch nicht", () => {
  const nurStill = lauf(pruefen(), still);
  assert.equal(nurStill.feld.art, "lesen");
  assert.equal(bearbeitbar(nurStill, W), false);
  const ohneStillstand = liesBereit(lauf(pruefen()));
  assert.equal(ohneStillstand.feld.art, "pruefen", "bereit ohne Stillstand");
});

test("Laden, Start, Auftrag, Teilstand, Fehler, Stand unbekannt und Neulesung sind gesperrt", () => {
  const gesperrt = {
    leer: leererAutomat(),
    laden: lauf(pruefen(null)),
    pruefen: lauf(pruefen()),
    lesen: lauf(pruefen(), still),
    "Stand unbekannt": lauf(pruefen(), { art: "standUnbekannt" }),
    Lesefehler: lauf(pruefen(), still, { art: "lesefehler", fehler: "E/A" }),
    "Start angefragt": uebergang(bereit(), { art: "startAngefragt" }),
    "Auftrag läuft": uebergang(bereit(), { art: "auftrag", wahl: W }),
    Teilstand: (() => {
      const a = lauf(pruefen(), still);
      return uebergang(a, { art: "teilstand", marke: a.gen, teil });
    })(),
    "nach dem Ende vor der Neulesung": uebergang(
      uebergang(bereit(), { art: "auftrag", wahl: W }),
      { art: "auftragEnde" },
    ),
    Neulesung: uebergang(bereit(), pruefen(W, false)),
    "Strom beginnt": uebergang(bereit(), { art: "sperren" }),
  };
  for (const [was, a] of Object.entries(gesperrt))
    assert.equal(bearbeitbar(a, W), false, was);
});

test("eine überholte Lesung (alte Marke) gibt nichts frei", () => {
  const alt = lauf(pruefen(), still);
  const neu = uebergang(uebergang(alt, pruefen(W, false)), still);
  const spaet = uebergang(neu, { art: "bereit", marke: alt.gen });
  assert.equal(spaet, neu);
  const teilSpaet = uebergang(neu, { art: "teilstand", marke: alt.gen, teil });
  assert.equal(teilSpaet, neu);
});

test("eigener Auftrag einer anderen Wahl sperrt auch das bereite Feld", () => {
  const a = lauf(
    { art: "auftrag", wahl: { ...W, seite: "p2" } },
    pruefen(),
    still,
  );
  const b = liesBereit(a);
  assert.equal(b.feld.art, "bereit");
  assert.equal(bearbeitbar(b, W), false);
  const c = uebergang(b, { art: "auftragEnde" });
  assert.equal(c.feld.art, "pruefen", "nach dem Ende wird neu gelesen");
  assert.equal(bearbeitbar(liesBereit(uebergang(c, still)), W), true);
});

test("Lesefehler: späte Antwort nach der Frist wird noch angenommen", () => {
  const a = lauf(pruefen(), still, { art: "lesefehler", fehler: "Frist" });
  assert.equal(fehlerDes(a.feld), "Frist");
  const b = liesBereit(a);
  assert.equal(bearbeitbar(b, W), true);
  assert.equal(fehlerDes(b.feld), null);
});

test("erneutes Laden derselben Wahl behält Fehler und Teilstand sichtbar, ein Wechsel nicht", () => {
  const a = lauf(pruefen(), still, { art: "lesefehler", fehler: "E/A" });
  assert.equal(fehlerDes(uebergang(a, pruefen(W, false)).feld), "E/A");
  assert.equal(
    fehlerDes(uebergang(a, pruefen(andere["andere Seite"])).feld),
    null,
  );
  const t0 = lauf(pruefen(), still);
  const t = uebergang(t0, { art: "teilstand", marke: t0.gen, teil });
  assert.deepEqual(teilDes(uebergang(t, pruefen(W, false)).feld), teil);
  assert.equal(teilDes(uebergang(t, pruefen(W, true)).feld), null);
});

test("Teilstand: nur „Fortsetzen“ (neuer Auftrag) führt weiter, nie direkt zu bereit", () => {
  const t0 = lauf(pruefen(), still);
  const t = uebergang(t0, { art: "teilstand", marke: t0.gen, teil });
  assert.equal(uebergang(t, { art: "bereit", marke: t.gen }), t);
  const a = uebergang(t, { art: "auftrag", wahl: W });
  assert.equal(a.feld.art, "laeuft");
  assert.equal(teilDes(a.feld), null);
});

test("Stand unbekannt: sichtbar, verschwindet bei Stillstand", () => {
  const a = lauf(pruefen(), { art: "standUnbekannt" });
  assert.equal(a.feld.unbekannt, true);
  // Die Wiederholung derselben Wahl behält den Hinweis.
  assert.equal(uebergang(a, pruefen(W, false)).feld.unbekannt, true);
  assert.equal(uebergang(a, { art: "standBekannt" }).feld.unbekannt, false);
  assert.equal(uebergang(a, still).feld.art, "lesen");
});

test("Ausweg nach angenommenem Abbruch: nur lesend und gekennzeichnet bis zur Neulesung", () => {
  const schluessel = markSchluessel(W.original, W.lang);
  const ohne = lauf(pruefen(), { art: "standUnbekannt" });
  const frei = { art: "ungeprueftFrei", auswahl: "s1", schluessel };
  assert.equal(uebergang(ohne, frei), ohne, "ohne angenommenen Abbruch");
  const angenommen = uebergang(ohne, {
    art: "abbruchAngenommen",
    auswahl: "s1",
  });
  assert.equal(
    uebergang(angenommen, { ...frei, auswahl: "s2" }),
    angenommen,
    "Abbruch einer anderen Auswahl",
  );
  const a = uebergang(angenommen, frei);
  assert.equal(a.ungeprueft.has(schluessel), true);
  assert.equal(a.abbruch, null);
  assert.equal(bearbeitbar(a, W), false);
  // Scheitert die Neulesung, bleibt die Kennzeichnung.
  const fehler = uebergang(uebergang(a, still), {
    art: "lesefehler",
    fehler: "E/A",
  });
  assert.equal(fehler.ungeprueft.has(schluessel), true);
  // Ein Neustartversuch auch.
  const neustart = uebergang(a, { art: "auftrag", wahl: W });
  assert.equal(neustart.ungeprueft.has(schluessel), true);
  // Erst die bestätigte Neulesung hebt sie auf.
  const gelesen = liesBereit(uebergang(a, still));
  assert.equal(gelesen.ungeprueft.has(schluessel), false);
  assert.equal(bearbeitbar(gelesen, W), true);
});

test("Start: gesperrt bis Ende; ein zweiter Start oder ein Start im Auftrag zählt nicht", () => {
  const a = uebergang(bereit(), { art: "startAngefragt" });
  assert.equal(uebergang(a, { art: "startAngefragt" }), a);
  assert.equal(bearbeitbar(a, W), false);
  const zurueck = uebergang(a, { art: "startEnde" });
  assert.equal(bearbeitbar(zurueck, W), true, "verweigerter Start");
  const laeuft = uebergang(bereit(), { art: "auftrag", wahl: W });
  assert.equal(uebergang(laeuft, { art: "startAngefragt" }), laeuft);
});

test("Freigabe und Sperre zählen die Generation", () => {
  const a = bereit();
  for (const e of [
    pruefen(W, false),
    { art: "sperren" },
    { art: "auftrag", wahl: W },
  ])
    assert.ok(uebergang(a, e).gen > a.gen, e.art);
});

test("Startanfrage und Startende sperren, ohne eine Generation zu zählen", () => {
  const a = bereit();
  const angefragt = uebergang(a, { art: "startAngefragt" });
  assert.equal(angefragt.gen, a.gen);
  assert.equal(bearbeitbar(angefragt, W), false);
  const beendet = uebergang(angefragt, { art: "startEnde" });
  assert.equal(beendet.gen, a.gen);
  assert.equal(bearbeitbar(beendet, W), true);
});

test("verweigerter Start entwertet keine laufende Lesung oder Statusabfrage", () => {
  const start = { art: "startAngefragt" };
  const ende = { art: "startEnde" };
  // Die Lesung läuft, der Start wird verweigert, erst dann kommt ihre Antwort.
  const lesend = lauf(pruefen(), still);
  const verweigert = uebergang(uebergang(lesend, start), ende);
  const danach = uebergang(verweigert, { art: "bereit", marke: lesend.gen });
  assert.equal(bearbeitbar(danach, W), true, "Lesung nach dem Startende");
  // Sie kommt, während der Start noch wartet: gesperrt, danach bearbeitbar.
  const waehrend = uebergang(uebergang(lesend, start), {
    art: "bereit",
    marke: lesend.gen,
  });
  assert.equal(bearbeitbar(waehrend, W), false);
  assert.equal(bearbeitbar(uebergang(waehrend, ende), W), true);
  // Auch die Statusabfrage läuft noch: Stillstand und Lesung gelten danach.
  const pruefend = lauf(pruefen());
  const spaet = uebergang(
    uebergang(uebergang(pruefend, start), ende),
    still,
  );
  const gelesen = uebergang(spaet, { art: "bereit", marke: pruefend.gen });
  assert.equal(bearbeitbar(gelesen, W), true, "Status kam nach dem Startende");
});

test("Zurück zum eigenen laufenden Auftrag", () => {
  const a = lauf({ art: "auftrag", wahl: W }, pruefen(W, false));
  const b = uebergang(a, { art: "folgt" });
  assert.equal(b.feld.art, "laeuft");
  const c = uebergang(b, { art: "lesefehler", fehler: "E/A" });
  assert.equal(fehlerDes(c.feld), "E/A");
  // Ohne eigenen Auftrag gibt es nichts zu folgen.
  const d = lauf(pruefen());
  assert.equal(uebergang(d, { art: "folgt" }), d);
});
