// lva#1355: Bleibt ein fertig erkannter Beitrag ohne Antwort, bleibt er im Gespräch und im Speicher stehen.
// Lauf: node --test scripts/beitrag-ohne-antwort.test.mjs (Node >= 22.6).
import assert from "node:assert/strict";
import { register } from "node:module";
import test from "node:test";

register("./test-stubs/hooks.mjs", import.meta.url);
globalThis.window = { addEventListener() {}, removeEventListener() {} };
globalThis.AudioContext = class {
  async resume() {}
  async close() {}
};
const tauri = (globalThis.__tauri = {
  calls: [],
  handlers: {},
  listeners: [],
  prepare: undefined,
});
const { useVoiceCallStore: store } =
  await import("../src/stores/voiceCallStore.ts");
const { FRAME_SAMPLES } = await import("./test-stubs/audio.ts");
const { TUNING } = await import("../src/components/voice-call/engine.ts");
const settle = (ms = 20) => new Promise((r) => setTimeout(r, ms));

const ablehnen = (code) => () => {
  throw code;
};
const ereignis = (payload) => tauri.listeners.forEach((fn) => fn({ payload }));

let lauf = 0;
/** Echter Speicher mit echter Engine; `erkannt` und `antwort` steuern Spracherkennung und Modell. */
async function gespraech() {
  const g = {
    erkannt: "",
    antwort: ablehnen("voiceCall.fehler.cli_limit"),
    gespeichert: [],
  };
  tauri.calls = [];
  tauri.handlers = {
    conversation_get: ({ id }) => ({
      conversation: { id, title: "Neues Gespräch" },
      entries: [],
    }),
    conversations_list: () => [],
    conversation_create: () => ({ id: "k-neu" }),
    conversation_append_entry: ({ entry }) => {
      g.gespeichert.push(entry.text);
      return { id: `e${g.gespeichert.length}` };
    },
    voice_call_start: () => ({ llm_local: true, llm: "m" }),
    voice_call_transcribe: () => g.erkannt,
    voice_call_chat: (args) => g.antwort(args),
  };
  await store.getState().openConversation(`k${++lauf}`);
  // Das Öffnen speichert noch Offenes des vorigen Gesprächs: gehört nicht zu diesem Test.
  g.gespeichert.length = 0;
  g.engine = globalThis.window.__voiceCallEngine;
  // Alle Tests teilen sich die Engine; der Versatz nach einem Neustart ist lva#1354, nicht dieser Fehler.
  g.engine.firstFrame = g.engine.frameIndex;
  // Die Audio-Attrappe misst keinen Pegel: hier setzt ihn der Test.
  let laut = 0;
  const taker = g.engine.taker;
  const frame = Object.getPrototypeOf(taker).frame;
  taker.frame = (at, _pegel, ki) => frame.call(taker, at, laut, ki);
  g.ton = (ms, pegel, prob) => {
    laut = pegel;
    for (let i = 0; i < ms / 20; i++) {
      taker.vadProb((g.engine.frameIndex + 1) * 20, prob);
      g.engine.onFrame(new Float32Array(FRAME_SAMPLES).fill(pegel));
    }
  };
  g.sprich = async (text, ms = 500) => {
    g.erkannt = text;
    g.ton(ms, 0.1, 0.9);
    g.ton(2000, 0, 0.01);
    await settle();
  };
  g.nutzer = () =>
    store
      .getState()
      .lines.filter((l) => l.role === "user")
      .map((l) => l.text);
  return g;
}

/** Zwei gesprochene Beiträge ohne Antwort: beide stehen im Gespräch, der erste ist gleich, der zweite nach dem Auflegen gespeichert. */
async function beideBleiben(g, hinweis) {
  await store.getState().startCall();
  g.ton(1000, 0, 0.01);
  await g.sprich("Erster Beitrag");
  assert.deepEqual(g.nutzer(), ["Erster Beitrag"]);
  assert.equal(store.getState().projektHinweis?.code, hinweis);
  assert.equal(g.engine.state, "listening");
  await g.sprich("Zweiter Beitrag");
  assert.deepEqual(g.nutzer(), ["Erster Beitrag", "Zweiter Beitrag"]);
  assert.deepEqual(g.gespeichert, ["Erster Beitrag"]);
  await store.getState().stopCall();
  await settle();
  assert.deepEqual(g.gespeichert, ["Erster Beitrag", "Zweiter Beitrag"]);
}
const imProjekt = () => store.setState({ projectId: "p1", projektStand: "s1" });

test("Limit erreicht (Aufruf abgelehnt)", async () => {
  await beideBleiben(await gespraech(), "voiceCall.fehler.cli_limit");
});

test("Modellfehler als Ereignis im laufenden Strom", async () => {
  const g = await gespraech();
  g.antwort = ({ requestId }) => {
    ereignis({ request_id: requestId, kind: "failed" });
    throw "voiceCall.fehler.netz";
  };
  await beideBleiben(g, "voiceCall.fehler.netz");
});

test("leere Antwort ohne Fehler", async () => {
  const g = await gespraech();
  g.antwort = ({ requestId }) => {
    ereignis({ request_id: requestId, kind: "done" });
    return "";
  };
  await beideBleiben(g, "voiceCall.fehler.unbekannt");
});

test("Zeitüberschreitung", async () => {
  const g = await gespraech();
  g.antwort = () => new Promise(() => {});
  const vorher = TUNING.modelFristMs;
  TUNING.modelFristMs = 5;
  try {
    await beideBleiben(g, "voiceCall.fehler.zeitueberschreitung");
  } finally {
    TUNING.modelFristMs = vorher;
  }
});

test("Projektsperre: Cloud-Modell abgelehnt (projekt.klasse_ziel)", async () => {
  const g = await gespraech();
  imProjekt();
  g.antwort = ablehnen("projekt.klasse_ziel: zu schutzbedürftig");
  await beideBleiben(g, "projekt.klasse_ziel");
});

test("Projekt: Freigabe während der Antwort entzogen", async () => {
  const g = await gespraech();
  imProjekt();
  g.antwort = ({ requestId }) => {
    ereignis({ request_id: requestId, kind: "revoked" });
    return "";
  };
  await store.getState().startCall();
  g.ton(1000, 0, 0.01);
  await g.sprich("Erster Beitrag");
  await g.sprich("Zweiter Beitrag");
  assert.deepEqual(g.nutzer(), ["Erster Beitrag", "Zweiter Beitrag"]);
  await store.getState().stopCall();
});

test("nach schnellem Fehler weitergesprochen: eine Zeile mit dem ganzen Satz, keine doppelte", async () => {
  const g = await gespraech();
  await store.getState().startCall();
  g.ton(1000, 0, 0.01);
  g.erkannt = "Ich möchte";
  g.ton(600, 0.1, 0.9);
  // Kurze Pause: frühes Ende, der Schritt scheitert sofort, das sichere Ende steht noch aus.
  for (let i = 0; i < 100 && !g.engine.fortsetzung; i++) g.ton(20, 0, 0.01);
  assert.ok(g.engine.fortsetzung);
  await settle();
  assert.deepEqual(g.nutzer(), ["Ich möchte"]);
  await g.sprich("Ich möchte Kaffee");
  assert.deepEqual(g.nutzer(), ["Ich möchte Kaffee"]);
  await store.getState().stopCall();
  await settle();
  assert.deepEqual(g.gespeichert, ["Ich möchte Kaffee"]);
});

test("Modellfehler beim Tippen ohne Anruf: beide Beiträge bleiben stehen", async () => {
  const g = await gespraech();
  await store.getState().sendText("Erste Frage");
  await store.getState().sendText("Zweite Frage");
  await settle();
  assert.deepEqual(g.nutzer(), ["Erste Frage", "Zweite Frage"]);
  assert.deepEqual(g.gespeichert, ["Erste Frage"]);
});

test("„Erneut versuchen“ mit demselben Text ersetzt den Beitrag, statt ihn zu verdoppeln", async () => {
  const g = await gespraech();
  await store.getState().sendText("Frage");
  await store.getState().sendText("Frage");
  assert.deepEqual(g.nutzer(), ["Frage"]);
  await store.getState().sendText("Andere Frage");
  await settle();
  assert.deepEqual(g.nutzer(), ["Frage", "Andere Frage"]);
  assert.deepEqual(g.gespeichert, ["Frage"]);
});
