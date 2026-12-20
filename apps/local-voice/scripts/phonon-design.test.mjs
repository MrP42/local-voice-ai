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

test("Dialog: schließen, öffnen, anhören – alte Antwort spielt nicht, busy wird frei", async () => {
  const m =
    await import("../src/components/settings/tts/providers/phononDesignModel.ts");
  const s = m.createSession();
  const first = m.openSession(s);
  // „Neu anhören“ startet in Sitzung 1 …
  let busy = "audition:vox_emb_1";
  const token = first;
  // … der Dialog wird geschlossen und wieder geöffnet, bevor die Antwort kommt.
  m.closeSession(s);
  const second = m.openSession(s);
  // Antwort der alten Sitzung: busy schließen, aber nicht abspielen.
  busy = m.finishBusy(busy, "audition:vox_emb_1");
  assert.equal(busy, null);
  assert.equal(m.sessionLive(s, token), false);
  // Ein neues Anhören in der neuen Sitzung wirkt.
  assert.equal(m.sessionLive(s, second), true);
  // Eine inzwischen begonnene andere Aktion wird nicht überschrieben.
  assert.equal(m.finishBusy("load", "audition:vox_emb_1"), "load");
  m.closeSession(s);
  assert.equal(m.sessionLive(s, second), false);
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
