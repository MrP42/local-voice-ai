// lva#1350: Eine Äußerung ohne Beitrag hinterlässt genau eine Protokollzeile mit Grund und Dauer, ohne Text.
// Lauf: node --test scripts/verworfene-aeusserung.test.mjs (Node >= 22.6).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { register } from "node:module";
import test from "node:test";

register("./test-stubs/hooks.mjs", import.meta.url);
globalThis.window = { addEventListener() {}, removeEventListener() {} };
const tauri = (globalThis.__tauri = {
  calls: [],
  handlers: {},
  listeners: [],
  prepare: undefined,
});
const { VoiceCallEngine } =
  await import("../src/components/voice-call/engine.ts");
const { DEFAULT_TURN_CONFIG } =
  await import("../src/components/voice-call/turnTaking.ts");
const { SpeechPlayer, FRAME_SAMPLES } =
  await import("./test-stubs/audio.ts");

/** Gespräch ohne Mikrofon; `sprich` speist Frames zu 20 ms mit Pegel und Silero-Wert ein. */
function gespraech(erkannt = "") {
  tauri.calls = [];
  tauri.handlers = { voice_call_transcribe: () => erkannt };
  const engine = new VoiceCallEngine(
    {
      onState() {},
      onLevel() {},
      onUser() {},
      onAssistant() {},
      onMetrics() {},
      onError() {},
      conversationId: () => "c1",
    },
    { systemPrompt: "sys", turn: DEFAULT_TURN_CONFIG, orchestration: {} },
  );
  engine.player = new SpeechPlayer(null);
  engine.state = "listening";
  engine.stopped = false;
  // Die Audio-Attrappe misst keinen Pegel: hier setzt ihn der Test.
  let laut = 0;
  const frame = engine.taker.frame.bind(engine.taker);
  engine.taker.frame = (at, _pegel, ki) => frame(at, laut, ki);
  const sprich = (ms, pegel, prob) => {
    laut = pegel;
    for (let i = 0; i < ms / 20; i++) {
      if (prob !== undefined)
        engine.taker.vadProb((engine.frameIndex + 1) * 20, prob);
      engine.onFrame(new Float32Array(FRAME_SAMPLES));
    }
  };
  const zeilen = () =>
    tauri.calls
      .filter((c) => c.cmd === "voice_call_aeusserung_verworfen")
      .map((c) => c.args);
  return { engine, sprich, zeilen };
}
const settle = () => new Promise((r) => setTimeout(r, 5));

test("zu kurze Äußerung: eine Zeile mit Grund und Dauer, sonst nichts", () => {
  const g = gespraech();
  g.sprich(500, 0.001, 0.01);
  g.sprich(200, 0.1, 0.9);
  g.sprich(2000, 0.001, 0.01);
  const zeilen = g.zeilen();
  assert.equal(zeilen.length, 1);
  assert.deepEqual(Object.keys(zeilen[0]).sort(), ["dauerMs", "grund"]);
  assert.equal(zeilen[0].grund, "zu_kurz");
  assert.ok(zeilen[0].dauerMs >= 120 && zeilen[0].dauerMs < 300);
});

test("laut, aber von Silero nicht als Sprache erkannt: kein_beginn, höchstens alle 10 s", () => {
  const g = gespraech();
  g.sprich(500, 0.001, 0.01);
  for (let i = 0; i < 4; i++) {
    g.sprich(400, 0.1, 0.3);
    g.sprich(1000, 0.001, 0.01);
  }
  assert.deepEqual(g.zeilen(), [{ grund: "kein_beginn", dauerMs: 400 }]);
  g.sprich(10_000, 0.001, 0.01);
  g.sprich(400, 0.1, 0.3);
  g.sprich(1000, 0.001, 0.01);
  assert.equal(g.zeilen().length, 2);
});

test("Ruhe und kurzes Knacken erzeugen keine Zeile", () => {
  const g = gespraech();
  g.sprich(3000, 0.001, 0.01);
  g.sprich(60, 0.1, 0.1);
  g.sprich(3000, 0.001, 0.01);
  assert.deepEqual(g.zeilen(), []);
});

test("kurzer Anfang, dann weitergesprochen: gilt nicht als verworfen", async () => {
  const g = gespraech("Hallo");
  g.engine.respond = async () => {};
  g.sprich(500, 0.001, 0.01);
  g.sprich(200, 0.1, 0.9);
  g.sprich(700, 0.001, 0.01);
  g.sprich(600, 0.1, 0.9);
  g.sprich(2000, 0.001, 0.01);
  await settle();
  assert.deepEqual(g.zeilen(), []);
  assert.ok(tauri.calls.some((c) => c.cmd === "voice_call_transcribe"));
});

test("Spracherkennung ohne Text: ohne_text, genau eine Zeile", async () => {
  const g = gespraech("");
  g.sprich(500, 0.001, 0.01);
  g.sprich(600, 0.1, 0.9);
  g.sprich(2000, 0.001, 0.01);
  await settle();
  assert.deepEqual(
    g.zeilen().map((z) => z.grund),
    ["ohne_text"],
  );
});

test("ohne Pause bis zur Höchstdauer: hoechstdauer", () => {
  const g = gespraech();
  g.sprich(500, 0.001, 0.01);
  g.sprich(30_500, 0.1, 0.9);
  assert.deepEqual(
    g.zeilen().map((z) => z.grund),
    ["hoechstdauer"],
  );
});

test("Protokolldatei und Protokollansicht gehen beide durch den Filter gegen getippten Text", () => {
  const quelle = readFileSync(
    new URL("../src-tauri/src/lib.rs", import.meta.url),
    "utf8",
  );
  const ziele = quelle.slice(
    quelle.indexOf(".targets(["),
    quelle.indexOf(".plugin(", quelle.indexOf(".targets([")),
  );
  // Konsole (RUST_LOG), Datei, Ansicht: jedes Ziel hat genau einen Filter.
  assert.equal(ziele.match(/Target::new\(/g)?.length, 3);
  assert.equal(ziele.match(/protokolldatei::erlaubt\(/g)?.length, 2);
  assert.ok(!ziele.includes("metadata.level()"));
});
