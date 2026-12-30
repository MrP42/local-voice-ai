// lva#1393: Nach jedem Ausgang außer einem gelungenen Start sind alle Tonspuren des Mikrofons beendet.
// Echter Speicher, echte Engine und echtes audio.ts; Attrappen sind nur Mikrofon, Tonkontext und Kern.
// Lauf: node --test scripts/mikrofon.test.mjs (Node >= 22.6).
import assert from "node:assert/strict";
import { register } from "node:module";
import test from "node:test";

register("./test-stubs/hooks.mjs", {
  parentURL: import.meta.url,
  data: { echterTon: true },
});
globalThis.window = { addEventListener() {}, removeEventListener() {} };
const tauri = (globalThis.__tauri = {
  calls: [],
  handlers: {},
  listeners: [],
  prepare: undefined,
});
const settle = () => new Promise((r) => setTimeout(r, 5));

/** Ein Halt im Start: `halten()` lässt ihn dort warten, bis `weiter()` kommt. */
const halt = () => {
  const h = { erreicht: 0, tor: Promise.resolve(), weiter() {} };
  h.halten = () => (h.tor = new Promise((r) => (h.weiter = r)));
  h.warten = async () => {
    h.erreicht++;
    await h.tor;
  };
  return h;
};
let halte, spuren, scheitert, knoten;
const werfen = (stelle) => {
  if (scheitert === stelle) throw new Error(stelle);
};
globalThis.AudioContext = class {
  state = "running";
  currentTime = 0;
  destination = {};
  audioWorklet = {
    addModule: async () => {
      await halte.aufbau.warten();
      werfen("Aufbau");
    },
  };
  createGain() {
    return { gain: { value: 1 }, connect() {}, disconnect() {} };
  }
  async resume() {
    await halte.ton.warten();
  }
  async close() {
    this.state = "closed";
  }
  createMediaStreamSource() {
    // Wie im Browser: an einem geschlossenen Kontext entsteht nichts mehr.
    if (this.state === "closed") throw new Error("geschlossen");
    werfen("Quelle");
    return { connect: () => werfen("Verbinden"), disconnect() {} };
  }
};
globalThis.AudioWorkletNode = class {
  port = { onmessage: null };
  constructor() {
    werfen("Knoten");
    knoten.push(this);
  }
  disconnect() {}
};
Object.defineProperty(globalThis, "navigator", {
  configurable: true,
  value: {
    language: "de",
    mediaDevices: {
      getUserMedia: async () => {
        await halte.mikrofon.warten();
        werfen("Mikrofon");
        const neu = [0, 0].map(() => {
          const s = { beendet: 0, stop: () => s.beendet++ };
          return s;
        });
        spuren.push(...neu);
        return { getTracks: () => neu };
      },
    },
  },
});
const { useVoiceCallStore: store } =
  await import("../src/stores/voiceCallStore.ts");
const S = () => store.getState();

function neu() {
  halte = {
    update: halt(),
    kern: halt(),
    ton: halt(),
    mikrofon: halt(),
    aufbau: halt(),
  };
  [spuren, knoten, scheitert] = [[], [], null];
  tauri.handlers = {
    conversations_list: () => [],
    update_call_begin: async () => {
      await halte.update.warten();
      return "u";
    },
    voice_call_start: async () => {
      await halte.kern.warten();
      return { llm_local: true, llm: "m" };
    },
  };
}
const beendet = () => spuren.map((s) => s.beendet);

test("Gewöhnlicher Start und Stopp: das Mikrofon ist bis zum Auflegen offen, dann genau einmal beendet", async () => {
  neu();
  await S().startCall();
  assert.equal(S().error, null);
  assert.equal(S().state, "listening");
  assert.deepEqual(beendet(), [0, 0]);
  assert.equal(typeof knoten[0].port.onmessage, "function");
  await S().stopCall();
  assert.equal(S().state, "idle");
  assert.deepEqual(beendet(), [1, 1]);
  assert.equal(knoten[0].port.onmessage, null);
});

for (const stelle of ["update", "kern", "ton", "mikrofon", "aufbau"]) {
  test(`Abbruch, während der Start hängt (${stelle}): keine Tonspur bleibt offen, auch wenn es danach weitergeht`, async () => {
    neu();
    halte[stelle].halten();
    const start = S().startCall();
    await settle();
    assert.equal(halte[stelle].erreicht, 1);
    assert.equal(S().state, "starting");
    await S().stopCall();
    assert.equal(S().state, "idle");
    assert.deepEqual(beendet(), stelle === "aufbau" ? [1, 1] : []);
    halte[stelle].weiter();
    await start;
    await settle();
    assert.deepEqual(
      beendet(),
      spuren.map(() => 1),
    );
    assert.equal(
      spuren.length,
      ["mikrofon", "aufbau"].includes(stelle) ? 2 : 0,
    );
    assert.equal(knoten.length, 0, "keine Aufnahme");
    assert.equal(S().state, "idle");
    assert.equal(S().error, null, "ein Abbruch ist kein Fehler");
  });

  test(`Abbruch (${stelle}) und sofort neu angerufen: nur das neue Mikrofon ist offen`, async () => {
    neu();
    halte[stelle].halten();
    const alt = S().startCall();
    await settle();
    await S().stopCall();
    const { weiter } = halte[stelle];
    halte[stelle].tor = Promise.resolve();
    await S().startCall();
    weiter();
    await alt;
    await settle();
    assert.equal(S().state, "listening");
    assert.equal(knoten.length, 1);
    assert.equal(beendet().filter((n) => n === 0).length, 2);
    assert.ok(beendet().every((n) => n <= 1));
    await S().stopCall();
    assert.deepEqual(
      beendet(),
      spuren.map(() => 1),
    );
  });
}

test("Abbruch in jedem Zwischenschritt des Starts: danach sind alle Tonspuren beendet", async () => {
  let offenGesehen = 0;
  for (let schritte = 0; schritte < 60; schritte++) {
    neu();
    const start = S().startCall();
    for (let i = 0; i < schritte; i++) await null;
    if (S().state === "listening") offenGesehen++;
    const stopp = S().stopCall();
    await Promise.all([start, stopp]);
    await settle();
    if (S().state !== "idle") await S().stopCall();
    assert.deepEqual(
      beendet(),
      spuren.map(() => 1),
      `nach ${schritte}`,
    );
  }
  assert.ok(offenGesehen > 0, "die Schritte reichen bis zum fertigen Start");
});

for (const stelle of ["Mikrofon", "Aufbau", "Quelle", "Knoten", "Verbinden"])
  test(`Der Start scheitert (${stelle}): die Tonspuren sind beendet, der Fehler wird gemeldet`, async () => {
    neu();
    scheitert = stelle;
    await S().startCall();
    assert.equal(S().state, "idle");
    assert.match(S().error, new RegExp(stelle));
    assert.deepEqual(beendet(), stelle === "Mikrofon" ? [] : [1, 1]);
  });
