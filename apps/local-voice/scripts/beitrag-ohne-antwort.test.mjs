// lva#1355: Kein erkannter Beitrag geht verloren und keiner steht doppelt da, gleich wie sein Schritt endet.
// `WEGE_ANRUF` und `WEGE_TEXT` zählen die Ausgänge auf; geprüft werden Ansicht, Speicher und Modellverlauf.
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
  const g = { antwort: ablehnen("voiceCall.fehler.cli_limit"), anfragen: [] };
  let erkannt = "";
  const ablage = new Map();
  tauri.calls = [];
  tauri.prepare = undefined;
  tauri.handlers = {
    conversation_get: ({ id }) => ({
      conversation: { id, title: "Neues Gespräch" },
      entries: structuredClone(ablage.get(id) ?? []),
    }),
    conversations_list: () => [],
    conversation_create: () => ({ id: `neu${++lauf}` }),
    conversation_append_entry: ({ conversationId, entry }) => {
      const liste = ablage.get(conversationId) ?? [];
      ablage.set(conversationId, liste);
      const e = { ...entry, id: `e${++lauf}` };
      liste.push(e);
      return e;
    },
    conversation_update_entry: ({ id, text, status }) => {
      const e = [...ablage.values()].flat().find((x) => x.id === id);
      Object.assign(e, { text, status });
      return e;
    },
    voice_call_start: () => ({ llm_local: true, llm: "m" }),
    voice_call_transcribe: () =>
      typeof erkannt === "function" ? erkannt() : erkannt,
    voice_call_synthesize: () => "wav",
    voice_call_chat: (args) => {
      g.anfragen.push(args.messages.filter((m) => m.role !== "system"));
      return g.antwort(args);
    },
  };
  g.id = `k${++lauf}`;
  await store.getState().openConversation(g.id);
  g.engine = globalThis.window.__voiceCallEngine;
  delete g.engine.sofortStarten;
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
  /** Ganze Äußerung mit sicherem Ende; danach lässt sie sich nicht mehr fortsetzen. */
  g.sprich = async (text) => {
    erkannt = text;
    g.ton(500, 0.1, 0.9);
    g.ton(2500, 0, 0.01);
    await settle();
  };
  /** Nur bis zum frühen Ende: der Schritt läuft schon, weitersprechen geht noch. */
  g.anfang = async (text) => {
    erkannt = text;
    g.ton(600, 0.1, 0.9);
    for (let i = 0; i < 100 && !g.engine.fortsetzung; i++) g.ton(20, 0, 0.01);
    assert.ok(g.engine.fortsetzung);
    await settle();
  };
  g.sagt = (text) => {
    g.antwort = ({ requestId }) => {
      ereignis({ request_id: requestId, kind: "sentence", text });
      ereignis({ request_id: requestId, kind: "done" });
      return text;
    };
  };
  g.denkt = () => (g.antwort = () => new Promise(() => {}));
  g.zeilen = () => store.getState().lines.map((l) => l.text);
  g.offen = () =>
    store.getState().lines.filter((l) => l.role === "assistant" && !l.final);
  g.gespeichert = (id = g.id) => (ablage.get(id) ?? []).map((e) => e.text);
  return g;
}
const imProjekt = () => store.setState({ projectId: "p1", projektStand: "s1" });
const S = () => store.getState();
const widerruf = ({ requestId }) => {
  ereignis({ request_id: requestId, kind: "sentence", text: "Geheim." });
  ereignis({ request_id: requestId, kind: "revoked" });
  return "";
};
/** Der Sofort-Sprecher überbrückt hörbar, vom Modell kommt kein Inhalt. */
const nurUeberbrueckung = (g) => {
  g.engine.sofortStarten = (o) => {
    o.sagen("Moment, ich sehe nach.", true);
    return {
      zustand: () => "weiter",
      denkerKommt() {},
      stop() {},
      gewonnen: new Promise(() => {}),
      gesprochen: () => true,
      abwarten: async () => {},
      weiter: () => true,
    };
  };
};
const gesperrt = () =>
  (tauri.prepare = () => ({ side: null, blocked: true, systemPrompt: "" }));
const FRAGE = "Erster Beitrag";

/** Ausgänge ohne Zutun des Nutzers, gesprochen wie getippt: `vor` stellt sie her. */
const ENDEN = {
  "Limit erreicht (Aufruf abgelehnt)": () => {},
  "Modellfehler als Ereignis im laufenden Strom": (g) => {
    g.antwort = ({ requestId }) => {
      ereignis({ request_id: requestId, kind: "failed" });
      throw "voiceCall.fehler.netz";
    };
  },
  "leere Antwort ohne Fehler": (g) => {
    g.antwort = ({ requestId }) => {
      ereignis({ request_id: requestId, kind: "done" });
      return "";
    };
  },
  Zeitüberschreitung: (g) => {
    g.denkt();
    TUNING.modelFristMs = 5;
  },
  "Projektsperre: Cloud-Modell abgelehnt": (g) => {
    imProjekt();
    g.antwort = ablehnen("projekt.klasse_ziel: zu schutzbedürftig");
  },
  "Projekt: Freigabe während der Antwort entzogen": (g) => {
    imProjekt();
    g.antwort = widerruf;
  },
  "Freigabe entzogen ohne Projekt": (g) => {
    g.antwort = widerruf;
  },
  "Modell gesperrt (blocked)": gesperrt,
};
const denkendDann = (tun) => ({ vor: (g) => g.denkt(), tun });
/** Dazu die Ausgänge, die der Nutzer im Anruf auslöst: `tun` nach dem Beitrag, `rest` = zusätzliche Zeilen. */
const WEGE_ANRUF = {
  ...Object.fromEntries(Object.entries(ENDEN).map(([k, vor]) => [k, { vor }])),
  "nur Überbrückung gesprochen, kein Modellinhalt": {
    vor: nurUeberbrueckung,
    rest: ["Moment, ich sehe nach."],
  },
  "Esc während des Denkens": denkendDann((g) => g.engine.interrupt()),
  "neuer getippter Text während des Denkens": denkendDann(async (g) => {
    void S().sendText("Dazwischen");
    await settle();
    g.engine.interrupt();
  }),
  "aufgelegt während des Denkens und neu angerufen": denkendDann(async (g) => {
    await S().stopCall();
    assert.deepEqual(g.gespeichert(), [FRAGE], "beim Auflegen gespeichert");
    await S().startCall();
    g.engine.firstFrame = g.engine.frameIndex; // lva#1354
  }),
  "weitergesprochen, neue Erkennung scheitert": {
    ohneFrage: true,
    tun: async (g) => {
      await g.anfang(FRAGE);
      await g.sprich(ablehnen("stt.fehler"));
    },
  },
  "weitergesprochen, neue Erkennung ist leer": {
    ohneFrage: true,
    tun: async (g) => {
      await g.anfang(FRAGE);
      await g.sprich("");
    },
  },
  "weitergesprochen, dann Esc vor der neuen Erkennung": {
    ohneFrage: true,
    tun: async (g) => {
      g.denkt();
      await g.anfang(FRAGE);
      g.ton(300, 0.1, 0.9);
      g.engine.interrupt();
      g.engine.utt = null;
      g.engine.taker.reset();
      g.ton(2500, 0, 0.01);
      await settle();
    },
  },
};
WEGE_ANRUF["neuer getippter Text während des Denkens"].rest = ["Dazwischen"];
const WEGE_TEXT = {
  ...Object.fromEntries(Object.entries(ENDEN).map(([k, vor]) => [k, { vor }])),
  "Stopp während des Denkens": denkendDann(() => S().stopText()),
  "Esc während des Denkens": denkendDann((g) => g.engine.interrupt()),
  "Fehler nach dem ersten Satz": {
    vor: (g) => {
      g.antwort = ({ requestId }) => {
        ereignis({ request_id: requestId, kind: "sentence", text: "Halb." });
        ereignis({ request_id: requestId, kind: "failed" });
        throw "voiceCall.fehler.netz";
      };
    },
    rest: ["Halb."],
    verlauf: true,
  },
};

const VORGABE = TUNING.modelFristMs;
/** Danach muss der Beitrag stehen, gespeichert sein, den nächsten überleben und das Wiederöffnen auch. */
async function pruefe(g, weg, naechster) {
  const bisher = [FRAGE, ...(weg.rest ?? [])];
  assert.deepEqual(g.zeilen(), bisher, "Ansicht");
  assert.deepEqual(g.offen(), [], "keine unfertige Antwortzeile");
  assert.deepEqual(g.gespeichert(), bisher, "schon jetzt gespeichert");
  TUNING.modelFristMs = VORGABE;
  tauri.prepare = undefined;
  delete g.engine.sofortStarten;
  store.setState({ projectId: null, projektStand: null });
  g.sagt("Gute Antwort.");
  await naechster("Zweiter Beitrag");
  g.engine.player?.finish();
  await settle();
  const alles = [...bisher, "Zweiter Beitrag", "Gute Antwort."];
  assert.deepEqual(g.zeilen(), alles, "Ansicht nach dem nächsten");
  // Der laufende Verlauf der KI kennt nur beantwortete Beiträge; die neue Frage steht genau einmal darin.
  const letzte = g.anfragen.at(-1);
  assert.equal(letzte.at(-1).content, "Zweiter Beitrag");
  if (!weg.verlauf) assert.equal(letzte.length, 1, "Modellverlauf");
  await S().openConversation(`anderes${++lauf}`);
  assert.deepEqual(g.zeilen(), []);
  await S().openConversation(g.id);
  assert.deepEqual(g.zeilen(), alles, "nach dem Wiederöffnen");
  assert.deepEqual(
    g.engine.history.map((m) => m.content),
    alles,
    "Modellverlauf nach dem Wiederöffnen",
  );
}

for (const [name, weg] of Object.entries(WEGE_ANRUF))
  test(`Anruf: ${name}`, async () => {
    const g = await gespraech();
    try {
      weg.vor?.(g);
      await S().startCall();
      g.ton(1000, 0, 0.01);
      if (!weg.ohneFrage) await g.sprich(FRAGE);
      await weg.tun?.(g);
      await settle();
      await pruefe(g, weg, g.sprich);
    } finally {
      TUNING.modelFristMs = VORGABE;
      await S().stopCall();
    }
  });

for (const [name, weg] of Object.entries(WEGE_TEXT))
  test(`Text: ${name}`, async () => {
    const g = await gespraech();
    try {
      weg.vor?.(g);
      const lauf = S().sendText(FRAGE);
      await settle();
      await weg.tun?.(g);
      if (!weg.tun) await lauf;
      await settle();
      await pruefe(g, weg, async (t) => {
        await S().sendText(t);
        await settle();
      });
    } finally {
      TUNING.modelFristMs = VORGABE;
    }
  });

for (const art of ["Anruf", "Text"])
  test(`${art}: Gespräch gewechselt während des Denkens`, async () => {
    const g = await gespraech();
    g.denkt();
    if (art === "Anruf") {
      await S().startCall();
      g.ton(1000, 0, 0.01);
      await g.sprich(FRAGE);
    } else {
      void S().sendText(FRAGE);
      await settle();
    }
    const anderes = `anderes${++lauf}`;
    await S().openConversation(anderes);
    await settle();
    assert.deepEqual(g.zeilen(), []);
    assert.deepEqual(g.gespeichert(anderes), []);
    await S().openConversation(g.id);
    assert.deepEqual(g.zeilen(), [FRAGE]);
    assert.deepEqual(g.gespeichert(), [FRAGE]);
  });

test("getippt, dann gesprochen, bevor die Antwort kommt: der getippte Text bleibt", async () => {
  const g = await gespraech();
  g.denkt();
  await S().startCall();
  g.ton(1000, 0, 0.01);
  void S().sendText("Getippt");
  await settle();
  await g.sprich("Gesprochen");
  assert.deepEqual(g.zeilen(), ["Getippt", "Gesprochen"]);
  await S().stopCall();
  assert.deepEqual(g.gespeichert(), ["Getippt", "Gesprochen"]);
});

for (const [name, vor] of Object.entries({
  "nach schnellem Fehler": () => {},
  "während des Denkens": (g) => g.denkt(),
  "nach gesprochener Überbrückung": nurUeberbrueckung,
}))
  test(`weitergesprochen ${name}: eine Zeile mit dem ganzen Satz, auch im Speicher`, async () => {
    const g = await gespraech();
    vor(g);
    await S().startCall();
    g.ton(1000, 0, 0.01);
    await g.anfang("Ich möchte");
    assert.equal(g.zeilen()[0], "Ich möchte");
    delete g.engine.sofortStarten;
    g.antwort = ablehnen("voiceCall.fehler.netz");
    await g.sprich("Ich möchte Kaffee");
    assert.deepEqual(g.zeilen(), ["Ich möchte Kaffee"]);
    await S().stopCall();
    assert.deepEqual(g.gespeichert(), ["Ich möchte Kaffee"]);
  });

for (const art of ["Anruf", "Text"])
  test(`${art}: derselbe Text noch einmal ist ein eigener Beitrag`, async () => {
    const g = await gespraech();
    if (art === "Anruf") await S().startCall();
    await S().sendText("Ja");
    await S().sendText("Ja");
    await settle();
    assert.deepEqual(g.zeilen(), ["Ja", "Ja"]);
    if (art === "Anruf") await S().stopCall();
    assert.deepEqual(g.zeilen(), ["Ja", "Ja"]);
    assert.deepEqual(g.gespeichert(), ["Ja", "Ja"]);
  });

for (const art of ["Anruf", "Text"])
  test(`${art}: „Erneut versuchen“ ersetzt genau den gemeinten Beitrag, auch im Speicher`, async () => {
    const g = await gespraech();
    if (art === "Anruf") await S().startCall();
    await S().sendText("Frage");
    await settle();
    assert.deepEqual(g.gespeichert(), ["Frage"]);
    const hinweis = S().projektHinweis;
    g.sagt("Gute Antwort.");
    await S().sendText("Frage", undefined, undefined, hinweis.turnId);
    g.engine.player?.finish();
    await settle();
    if (art === "Anruf") await S().stopCall();
    await S().openConversation(`anderes${++lauf}`);
    await S().openConversation(g.id);
    assert.deepEqual(g.zeilen(), ["Frage", "Gute Antwort."]);
    assert.deepEqual(
      g.engine.history.map((m) => m.content),
      ["Frage", "Gute Antwort."],
    );
  });

test("Speichern scheitert: der Beitrag bleibt offen und wird beim nächsten nachgeholt", async () => {
  const g = await gespraech();
  const anhaengen = tauri.handlers.conversation_append_entry;
  tauri.handlers.conversation_append_entry = ablehnen("db");
  await S().sendText("Eins");
  await settle();
  assert.deepEqual(g.gespeichert(), []);
  tauri.handlers.conversation_append_entry = anhaengen;
  await S().sendText("Zwei");
  await settle();
  assert.deepEqual(g.gespeichert(), ["Eins", "Zwei"]);
});
