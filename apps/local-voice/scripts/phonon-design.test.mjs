// lva#1235: reine Logik des Phonon-Stimmen-Designers (Beschreibung aus Merkmalen, Speichern der
// Merkmale, Vorlagen). Lauf: node --test scripts/phonon-design.test.mjs (Node >= 22.6; Typen
// werden beim Laden entfernt).
import assert from "node:assert/strict";
import test from "node:test";

import {
  PHONON_DESIGN_PRESETS,
  PROMPT_MAX,
  PROBE_MAX,
  buildPrompt,
  clampCharacter,
  clampSamples,
  clipText,
  emptyTraits,
  parseTraits,
  promptSentences,
  serializeTraits,
  weightOf,
} from "../src/components/settings/tts/providers/phononDesignModel.ts";

const santa = PHONON_DESIGN_PRESETS[0];

test("Weihnachtsmann ist die erste Vorlage", () => {
  assert.equal(santa.id, "santa");
  assert.equal(santa.language, "de");
  assert.ok(santa.probeText.startsWith("Ho, ho, ho!"));
});

test("Weihnachtsmann-Beschreibung: Rolle, Merkmale, fünf Sätze, höchstens 500 Zeichen", () => {
  const prompt = buildPrompt(santa.traits);
  assert.ok(prompt.length <= PROMPT_MAX, `zu lang: ${prompt.length}`);
  assert.ok(
    prompt.includes(
      "Rolle: Weihnachtsmann, der Kindern am Heiligabend Geschenke bringt.",
    ),
    prompt,
  );
  assert.ok(prompt.startsWith("Ein alter Mann mit tiefer Stimme."), prompt);
  assert.ok(prompt.includes("Hochdeutsch"), prompt);
  assert.ok(prompt.includes("fröhlich und väterlich-gütig"), prompt);
  assert.ok(prompt.includes("Die Stimme klingt warm und rau."), prompt);
  assert.equal(promptSentences(santa.traits).length, 5);
});

test("alle Vorlagen: Beschreibung und Probetext innerhalb der Grenzen", () => {
  const ids = new Set();
  for (const p of PHONON_DESIGN_PRESETS) {
    assert.ok(!ids.has(p.id), `doppelt: ${p.id}`);
    ids.add(p.id);
    const prompt = buildPrompt(p.traits);
    assert.ok(prompt.length > 0 && prompt.length <= PROMPT_MAX, p.id);
    assert.ok(p.probeText.length <= PROBE_MAX, p.id);
  }
  assert.ok(PHONON_DESIGN_PRESETS.length >= 4);
});

test("lange Rolle und langer Freitext: nie über 500 Zeichen", () => {
  const traits = {
    ...santa.traits,
    role: "x ".repeat(400),
    freeText: "Sehr lange Beschreibung mit vielen Wörtern ".repeat(40),
  };
  const prompt = buildPrompt(traits);
  assert.ok(prompt.length <= PROMPT_MAX, `zu lang: ${prompt.length}`);
  assert.ok(prompt.endsWith("…"));
  // Auch ohne Merkmale, nur mit Freitext.
  const only = buildPrompt({ ...emptyTraits(), freeText: "ä".repeat(2000) });
  assert.ok(only.length <= PROMPT_MAX);
});

test("ohne Merkmale: leere Beschreibung", () => {
  assert.equal(buildPrompt(emptyTraits()), "");
});

test("clipText kürzt an Wortgrenzen und hält die Grenze", () => {
  assert.equal(clipText("kurz", 10), "kurz");
  const clipped = clipText("eins zwei drei vier fünf sechs", 20);
  assert.ok(clipped.length <= 20);
  assert.ok(clipped.endsWith("…"));
  // Kein halbes Emoji am Ende.
  const emoji = clipText("😀".repeat(20), 10);
  assert.ok(emoji.length <= 10);
  assert.ok(!/[\uD800-\uDBFF]…$/.test(emoji));
});

test("serializeTraits und parseTraits: Hin und zurück", () => {
  const raw = serializeTraits(santa.traits, true);
  const doc = parseTraits(raw);
  assert.deepEqual(doc.traits, santa.traits);
  assert.equal(doc.manualPrompt, true);
});

test("parseTraits: kaputtes JSON, leer und Unsinn ergeben leere Merkmale", () => {
  for (const raw of ["{kaputt", "", null, undefined, "42", "[1,2]", "null"]) {
    const doc = parseTraits(raw);
    assert.deepEqual(doc.traits, emptyTraits(), String(raw));
    assert.equal(doc.manualPrompt, false);
  }
});

test("parseTraits: unbekannte Werte fallen weg, Listen bleiben eindeutig", () => {
  const doc = parseTraits(
    JSON.stringify({
      gender: "robot",
      age: "old",
      pitch: 3,
      timbre: ["warm", "warm", "metallisch", "clear"],
      moods: "cheerful",
      accent: "swiss",
      role: 12,
      freeText: "a".repeat(1000),
      manualPrompt: "ja",
    }),
  );
  assert.equal(doc.traits.gender, null);
  assert.equal(doc.traits.age, "old");
  assert.equal(doc.traits.pitch, null);
  assert.deepEqual(doc.traits.timbre, ["clear", "warm"]);
  assert.deepEqual(doc.traits.moods, []);
  assert.equal(doc.traits.accent, "swiss");
  assert.equal(doc.traits.role, "");
  assert.equal(doc.traits.freeText.length, 300);
  assert.equal(doc.manualPrompt, false);
});

test("Regler: Gewicht, Charakter und Anzahl begrenzt", () => {
  assert.equal(weightOf(0), 0);
  assert.equal(weightOf(35), 0.35);
  assert.equal(weightOf(150), 1);
  assert.equal(clampCharacter(0.1), 0.5);
  assert.equal(clampCharacter(2), 1.6);
  assert.equal(clampCharacter(Number.NaN), 1);
  assert.equal(clampSamples(0), 1);
  assert.equal(clampSamples(9), 5);
  assert.equal(clampSamples(Number.NaN), 3);
});

const MODEL = "../src/components/settings/tts/providers/phononDesignModel.ts";

/** Dialog offen, Entwurf A aktiv (so, wie die Komponente nach dem Laden dasteht). */
const openWith = async (draftId = "A") => {
  const m = await import(MODEL);
  const g = m.createGuard();
  m.openGuard(g);
  const load = m.begin(g, "load", "load");
  assert.ok(load);
  assert.ok(m.activate(g, load, draftId));
  assert.equal(m.end(g, load), true);
  return { m, g };
};

test("Marke: gilt nur im offenen Dialog, in der Sitzung und beim aktiven Entwurf", async () => {
  const { m, g } = await openWith("A");
  const tk = m.begin(g, "playVersion");
  assert.deepEqual(
    { session: tk.session, draftId: tk.draftId, kind: tk.kind },
    { session: g.session, draftId: "A", kind: "playVersion" },
  );
  assert.equal(m.live(g, tk), true);
  // Laufende Nummern zählen hoch.
  assert.ok(m.begin(g, "playVersion").n > tk.n);
  // Anderer Entwurf aktiv: die Marke von A gilt nicht mehr.
  const switching = m.begin(g, "switch", "switch");
  assert.equal(m.activate(g, switching, "B"), true);
  assert.equal(m.live(g, tk), false);
  assert.equal(
    m.live(g, switching),
    false,
    "die wechselnde Aktion ist danach zu Ende",
  );
  const onB = m.begin(g, "removeVersion");
  assert.equal(onB.draftId, "B");
  assert.equal(m.live(g, onB), true);
  // Schließen und neu öffnen: alle alten Marken sind ungültig.
  m.closeGuard(g);
  assert.equal(m.live(g, onB), false);
  m.openGuard(g);
  assert.equal(m.live(g, onB), false);
  assert.equal(g.draftId, null, "neue Sitzung beginnt ohne aktiven Entwurf");
});

test("Marke: nur eine Aktion mit gültiger Marke setzt den aktiven Entwurf", async () => {
  const { m, g } = await openWith("A");
  const old = m.begin(g, "create", "switch");
  m.end(g, old);
  const winner = m.begin(g, "switch", "switch");
  assert.equal(m.activate(g, winner, "B"), true);
  // Die ältere Aktion kommt zu spät: Entwurf bleibt B.
  assert.equal(m.activate(g, old, "C"), false);
  assert.equal(g.draftId, "B");
  // Geschlossen: niemand setzt mehr etwas.
  const late = m.begin(g, "switch");
  m.closeGuard(g);
  assert.equal(m.activate(g, late, "A"), false);
  assert.equal(g.draftId, "B");
});

test("Ergebnis anzeigen: nur für den Entwurf der Marke", async () => {
  const { m, g } = await openWith("A");
  const tk = m.begin(g, "audition", "audition:e1");
  assert.equal(m.mayShow(g, tk, "A"), true);
  assert.equal(m.mayShow(g, tk, "B"), false);
  const other = m.begin(g, "switch");
  m.activate(g, other, "B");
  assert.equal(m.mayShow(g, tk, "A"), false);
});

test("Sperre gehört einer Aktion: nur sie gibt sie frei, auch mit ungültiger Marke", async () => {
  const { m, g } = await openWith("A");
  const first = m.begin(g, "audition", "audition:e1");
  assert.equal(m.busyOf(g), "audition:e1");
  // Eine zweite sperrende Aktion startet nicht, solange die erste läuft.
  assert.equal(m.begin(g, "generate", "generate"), null);
  // Dialog schließen und neu öffnen: das Laden übernimmt die Sperre.
  m.closeGuard(g);
  m.openGuard(g);
  const load = m.begin(g, "load", "load");
  assert.equal(m.busyOf(g), "load");
  // Antwort der alten Aktion: ungültig, gibt aber die fremde Sperre nicht frei.
  assert.equal(m.live(g, first), false);
  assert.equal(m.end(g, first), false);
  assert.equal(m.busyOf(g), "load");
  assert.equal(m.end(g, load), true);
  assert.equal(m.busyOf(g), null);
  // Eine Aktion mit ungültiger Marke gibt ihre eigene Sperre sehr wohl frei (kein Hängenbleiben).
  const own = m.begin(g, "tune", "tune");
  m.closeGuard(g);
  assert.equal(m.live(g, own), false);
  assert.equal(m.end(g, own), true);
  assert.equal(m.busyOf(g), null);
  // Zweites end ist wirkungslos.
  assert.equal(m.end(g, own), false);
});

test("Aktionen ohne Sperre starten immer und berühren die Sperre nicht", async () => {
  const { m, g } = await openWith("A");
  const holder = m.begin(g, "publish", "publish");
  const play = m.begin(g, "playCandidate");
  assert.ok(play);
  assert.equal(m.end(g, play), false);
  assert.equal(m.busyOf(g), "publish");
  assert.equal(m.end(g, holder), true);
});

test("Schließen gescheitert: der Dialog gilt wieder, der aktive Entwurf bleibt", async () => {
  const { m, g } = await openWith("A");
  const before = m.begin(g, "save");
  m.closeGuard(g);
  m.resumeGuard(g);
  assert.equal(g.open, true);
  assert.equal(g.draftId, "A");
  assert.equal(
    m.live(g, before),
    false,
    "Aktionen von vor dem Schließen bleiben tot",
  );
  assert.equal(m.live(g, m.begin(g, "save")), true);
});

test("Auswahl A, B, A: die alte Marke von A gilt nach der Rückkehr nicht wieder", async () => {
  const { m, g } = await openWith("A");
  const old = m.begin(g, "playVersion");
  assert.equal(m.live(g, old), true);
  const toB = m.begin(g, "switch", "switch");
  assert.equal(m.activate(g, toB, "B"), true);
  m.end(g, toB);
  const back = m.begin(g, "switch", "switch");
  assert.equal(m.activate(g, back, "A"), true);
  m.end(g, back);
  assert.equal(g.draftId, "A");
  assert.equal(m.live(g, old), false, "dieselbe Kennung, aber andere Auswahl");
  assert.equal(m.mayShow(g, old, "A"), false);
  // Eine neue Marke gilt, und dieselbe Auswahl erneut zu setzen verbraucht keine Generation.
  const fresh = m.begin(g, "playVersion");
  assert.equal(m.live(g, fresh), true);
  const again = m.begin(g, "switch");
  assert.equal(m.activate(g, again, "A"), true);
  assert.equal(m.live(g, fresh), true);
});

test("Abbrechen: vermerkt an der Marke der laufenden Aktion, vor jedem Netzstart geprüft", async () => {
  const { m, g } = await openWith("A");
  const run = m.begin(g, "generate", "generate");
  assert.equal(m.startNet(g, run), true);
  assert.equal(m.cancelBusy(g), true);
  assert.equal(m.cancelled(g, run), true);
  assert.equal(m.startNet(g, run), false, "abgebrochen: kein Netzauftrag");
  // Die Sperre bleibt bis end() bei der Aktion; danach ist alles frei und nichts mehr vermerkt.
  assert.equal(m.busyOf(g), "generate");
  assert.equal(m.end(g, run), true);
  assert.equal(m.cancelBusy(g), false, "nichts läuft: nichts zu vermerken");
  const next = m.begin(g, "generate", "generate");
  assert.equal(
    m.startNet(g, next),
    true,
    "der Vermerk gilt nur für die eine Aktion",
  );
  // Ungültige Marke: auch ohne Abbrechen kein Netzstart.
  m.closeGuard(g);
  assert.equal(m.startNet(g, next), false);
});

test("Abbrechen trifft nur den Halter der Sperre, nicht eine Aktion ohne Sperre", async () => {
  const { m, g } = await openWith("A");
  const holder = m.begin(g, "adopt", "adopt:e1");
  const play = m.begin(g, "playCandidate");
  m.cancelBusy(g);
  assert.equal(m.cancelled(g, holder), true);
  assert.equal(m.cancelled(g, play), false);
});

test("Schließen: eigene Marke, nur eines zur Zeit, nur das aktuelle schließt oder setzt fort", async () => {
  const { m, g } = await openWith("A");
  const first = m.beginClose(g);
  assert.ok(first);
  assert.equal(first.kind, "close");
  assert.equal(g.open, false, "alle anderen Marken sind ab jetzt tot");
  assert.equal(m.busyOf(g), "close");
  assert.equal(m.closeCurrent(g, first), true);
  // Ein zweites Schließen, solange eines läuft: nicht angenommen.
  assert.equal(m.beginClose(g), null);
  // Erfolgreich: Dialog darf zugehen; ein zweites Beenden derselben Marke zählt nicht.
  assert.equal(m.finishClose(g, first, true), true);
  assert.equal(m.finishClose(g, first, true), false);
  assert.equal(m.end(g, first), true);
});

test("Schließen: nach Öffnen oder Abschluss der Sitzung ruft die alte Marke nichts mehr", async () => {
  const { m, g } = await openWith("A");
  const old = m.beginClose(g);
  // Dialog schließt von außen, wird neu geöffnet, der Nutzer tippt: die späte Antwort der alten
  // Schließen-Aktion darf weder den Dialog schließen noch fortsetzen.
  m.closeGuard(g);
  m.openGuard(g);
  const load = m.begin(g, "load", "load");
  m.activate(g, load, "A");
  m.end(g, load);
  assert.equal(m.closeCurrent(g, old), false);
  assert.equal(m.finishClose(g, old, true), false);
  assert.equal(m.finishClose(g, old, false), false);
  assert.equal(g.open, true, "ein falsches Fortsetzen hätte nichts verändert");
  // Auch ohne Neuöffnen: nach dem Schließen von außen ist die Marke abgelöst.
  const { m: m2, g: g2 } = await openWith("A");
  const t2 = m2.beginClose(g2);
  m2.closeGuard(g2);
  assert.equal(m2.finishClose(g2, t2, true), false);
});

test("Schließen gescheitert: der Dialog gilt wieder, ein neuer Versuch ist möglich", async () => {
  const { m, g } = await openWith("A");
  const old = m.beginClose(g);
  assert.equal(m.finishClose(g, old, false), true);
  assert.equal(g.open, true);
  assert.equal(g.draftId, "A");
  m.end(g, old);
  assert.equal(m.busyOf(g), null);
  assert.equal(m.live(g, old), false);
  const second = m.beginClose(g);
  assert.ok(second, "neuer Versuch nach dem gescheiterten");
  assert.equal(m.finishClose(g, second, true), true);
});

test("Schließen nimmt die Sperre einer laufenden Aktion; deren Ende gibt sie nicht frei", async () => {
  const { m, g } = await openWith("A");
  const audition = m.begin(g, "audition", "audition:e1");
  const close = m.beginClose(g);
  assert.equal(m.busyOf(g), "close");
  assert.equal(m.end(g, audition), false);
  assert.equal(m.busyOf(g), "close");
  assert.equal(m.end(g, close), true);
  assert.equal(m.busyOf(g), null);
  // Geschlossener Dialog: nichts zu schließen.
  m.closeGuard(g);
  assert.equal(m.beginClose(g), null);
});

test("Übernehmen: abgelaufen nur mit gesicherter Gradium-Kennung", async () => {
  const m =
    await import("../src/components/settings/tts/providers/phononDesignModel.ts");
  const past = "2020-01-01T00:00:00Z";
  assert.equal(m.canAdopt({ expires_at: past, adopted: false }), false);
  assert.equal(
    m.canAdopt({ expires_at: past, adopted: false, remote_uid: "abc" }),
    true,
  );
  assert.equal(m.canAdopt({ expires_at: null, adopted: false }), true);
  assert.equal(
    m.canAdopt({ expires_at: null, adopted: true, remote_uid: "abc" }),
    false,
  );
});

test("Löschen: „wird gelöscht“ ab der Bestätigung, „gelöscht“ nur nach erfolgreichem Befehl", async () => {
  const m = await import(MODEL);
  const l = m.createLedger();
  assert.equal(m.mayWrite(l, "A"), true);
  assert.equal(m.isHidden(l, "A"), false);
  // Bestätigt: nie mehr schreiben, nicht anzeigen, aber noch nicht „gelöscht“.
  m.beginDelete(l, "A");
  assert.equal(m.mayWrite(l, "A"), false);
  assert.equal(m.isHidden(l, "A"), true);
  assert.equal(l.gone.has("A"), false);
  // Andere Entwürfe bleiben unberührt.
  assert.equal(m.mayWrite(l, "B"), true);
  assert.equal(m.isHidden(l, "B"), false);
  // Erfolg: endgültig weg.
  m.deleteSucceeded(l, "A");
  assert.equal(l.deleting.has("A"), false);
  assert.equal(l.gone.has("A"), true);
  assert.equal(m.mayWrite(l, "A"), false);
  assert.equal(m.isHidden(l, "A"), true);
});

test("Löschen gescheitert: der Entwurf ist wieder normal speicherbar und sichtbar", async () => {
  const m = await import(MODEL);
  const l = m.createLedger();
  m.beginDelete(l, "A");
  m.deleteFailed(l, "A");
  assert.equal(l.gone.has("A"), false, "gelöscht wird nur nach Erfolg");
  assert.equal(m.mayWrite(l, "A"), true);
  assert.equal(m.isHidden(l, "A"), false);
  // Ein späterer Löschversuch geht wieder.
  m.beginDelete(l, "A");
  assert.equal(m.mayWrite(l, "A"), false);
});

test("Als neuen Entwurf speichern: gesperrt gegen Doppelklick, danach wechselt nur die Kennung", async () => {
  const { m, g } = await openWith("A");
  const first = m.begin(g, "saveAsNew", "save");
  assert.ok(first);
  assert.equal(
    m.begin(g, "saveAsNew", "save"),
    null,
    "zweiter Klick: kein zweiter Versuch",
  );
  const sel = g.selection;
  assert.equal(m.activate(g, first, "N"), true);
  assert.equal(g.draftId, "N");
  assert.equal(g.selection, sel + 1);
  assert.equal(m.end(g, first), true);
  assert.equal(m.busyOf(g), null);
  // Alte Marken von A sind tot, eine neue gilt für N.
  assert.equal(m.live(g, first), false);
  assert.equal(m.live(g, m.begin(g, "playVersion")), true);
});
