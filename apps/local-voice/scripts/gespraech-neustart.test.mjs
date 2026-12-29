// lva#1354: Nach Auflegen und Neustart kommt jeder Beitrag vollständig an.
// Lauf: node --test scripts/gespraech-neustart.test.mjs (Node >= 22.6).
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
const settle = (ms = 20) => new Promise((r) => setTimeout(r, ms));

let lauf = 0;
/** Echter Speicher mit echter Engine; `erkannt` ist das Ergebnis der Spracherkennung. */
async function gespraech() {
  const g = { erkannt: "", samples: [] };
  tauri.calls = [];
  tauri.handlers = {
    conversation_get: ({ id }) => ({
      conversation: { id, title: "Neues Gespräch" },
      entries: [],
    }),
    conversations_list: () => [],
    conversation_create: () => ({ id: "k-neu" }),
    conversation_append_entry: () => ({ id: "e1" }),
    voice_call_start: () => ({ llm_local: true, llm: "m" }),
    voice_call_transcribe: () => g.erkannt,
    voice_call_synthesize: ({ text }) => `wav:${text}`,
    voice_call_chat: ({ requestId }) => {
      const sende = (payload) =>
        tauri.listeners.forEach((fn) =>
          fn({ payload: { request_id: requestId, ...payload } }),
        );
      sende({ kind: "sentence", text: "Ja." });
      sende({ kind: "done" });
      return "Ja.";
    },
  };
  await store.getState().openConversation(`k${++lauf}`);
  g.engine = globalThis.window.__voiceCallEngine;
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
  const slice = Object.getPrototypeOf(g.engine).sliceUtterance;
  g.engine.sliceUtterance = (...a) => {
    const r = slice.apply(g.engine, a);
    g.samples.push(r ? r.samples.filter((x) => x > 0.05).length : 0);
    return r;
  };
  g.sprich = async (text, ms = 500) => {
    g.erkannt = text;
    g.ton(ms, 0.1, 0.9);
    g.ton(2000, 0, 0.01);
    await settle();
    g.engine.player?.finish();
  };
  g.nutzer = () =>
    store
      .getState()
      .lines.filter((l) => l.role === "user")
      .map((l) => l.text);
  return g;
}

test("erster Anruf geht, nach Auflegen und Neustart kommt auch jeder kurze Beitrag vollständig an", async () => {
  const g = await gespraech();
  await store.getState().startCall();
  g.ton(5000, 0, 0.01);
  await g.sprich("Hallo");
  assert.deepEqual(g.nutzer(), ["Hallo"], "erster Anruf");
  await store.getState().stopCall();
  await store.getState().startCall();
  assert.equal(store.getState().error, null);
  g.ton(1000, 0, 0.01);
  await g.sprich("Noch da?");
  await g.sprich("Hörst du mich?");
  assert.deepEqual(g.nutzer(), ["Hallo", "Noch da?", "Hörst du mich?"]);
  // Jeder Ausschnitt enthält den ganzen gesprochenen Ton (500 ms bei 16 kHz).
  assert.deepEqual([...new Set(g.samples)], [8000]);
  await store.getState().stopCall();
});

test("nach dem Neustart fehlt auch einem langen Beitrag der Anfang nicht", async () => {
  const g = await gespraech();
  await store.getState().startCall();
  g.ton(5000, 0, 0.01);
  await store.getState().stopCall();
  await store.getState().startCall();
  g.ton(1000, 0, 0.01);
  await g.sprich("Ein längerer Satz", 4000);
  assert.deepEqual([...new Set(g.samples)], [64000]);
  await store.getState().stopCall();
});
