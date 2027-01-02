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
const { useAssistentStore } = await import("../src/stores/assistentStore.ts");
const { installQuitGuard, sichernVorEnde, sicherungZuruecknehmen } =
  await import("../src/lib/quitGuard.ts");
const { nachlaufend } =
  await import("../src/components/settings/meetings/notes/leaveGuard.ts");
const { FRAME_SAMPLES } = await import("./test-stubs/audio.ts");
const { TUNING } = await import("../src/components/voice-call/engine.ts");
const settle = (ms = 20) => new Promise((r) => setTimeout(r, ms));

const ablehnen = (code) => () => {
  throw code;
};
const ereignis = (payload) => tauri.listeners.forEach((fn) => fn({ payload }));

/** Antwortet auf die Frage, die gerade offen ist, oder (mit `nr`) noch auf eine frühere. */
const klick = (antwort, nr = store.getState().frageNr) =>
  store.getState()[antwort](nr);
/** Räumt alle offenen Aufnahmen weg, auch wenn gerade niemand danach fragt. */
const allesVerwerfen = () => {
  klick("aufnahmenVerwerfen");
  klick("speichernTrotzdem");
  store.setState({ sichert: true });
  store.getState().entsperren();
  klick("aufnahmenVerwerfen");
};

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
      // Wie der Kern: nach Zeit geordnet, bei Gleichstand nach Einfügen.
      entries: structuredClone(ablage.get(id) ?? []).sort((a, b) =>
        a.created_at.localeCompare(b.created_at),
      ),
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
    conversation_update: ({ title }) => void (g.titel = title),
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
  // Die Sperre eines früheren gelungenen Sicherns: im Betrieb endet die App.
  store.getState().entsperren();
  await globalThis.window.__voiceCallEngine?.erkennungenAufgeben();
  allesVerwerfen();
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
  /** Die nächste Äußerung wird erst erkannt, wenn der Test das Ergebnis liefert. */
  g.erkenntSpaeter = async () => {
    let liefern;
    const text = new Promise((r) => (liefern = r));
    await g.sprich(() => text);
    return async (t) => {
      liefern(t);
      await settle();
    };
  };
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
/** Widerruf, während eine Unterbrechung noch erkannt wird: der Schritt endet, das Gesagte ist ein neuer Beitrag.
 * Die entzogene Antwort bleibt weg. */
const widerrufDabei = (vor, melden) => ({
  vor,
  rest: ["Unterbrechung"],
  tun: async (g) => {
    const erkannt = await g.erkenntSpaeter();
    assert.ok(g.engine.turn, "der Schritt läuft während der Erkennung");
    melden(g, g.engine.turn);
    assert.equal(g.engine.turn, null, "der Widerruf beendet den Schritt");
    delete g.engine.sofortStarten;
    g.antwort = ablehnen("voiceCall.fehler.netz");
    await erkannt("Unterbrechung");
  },
});
const nachWeiter = (g) => {
  nurUeberbrueckung(g);
  g.denkt();
};
const antwortet = (g) => {
  g.antwort = ({ requestId }) => {
    ereignis({ request_id: requestId, kind: "sentence", text: "Halb." });
    return new Promise(() => {});
  };
};
const einSchritt = (g, turn) =>
  ereignis({ request_id: turn.id, kind: "revoked" });
const alleMitKontext = (g, turn) => {
  turn.withContext = true;
  ereignis({ request_id: "*", kind: "revoked" });
};
/** Dazu die Ausgänge, die der Nutzer im Anruf auslöst: `tun` nach dem Beitrag, `rest` = zusätzliche Zeilen. */
const WEGE_ANRUF = {
  ...Object.fromEntries(Object.entries(ENDEN).map(([k, vor]) => [k, { vor }])),
  "nur Überbrückung gesprochen, kein Modellinhalt": {
    vor: nurUeberbrueckung,
    rest: ["Moment, ich sehe nach."],
  },
  "Esc während des Denkens": denkendDann((g) => g.engine.interrupt()),
  "neuer getippter Text während des Denkens": denkendDann(async (g) => {
    void S().sendText("Dazwischen", "selbst");
    await settle();
    g.engine.interrupt();
  }),
  "aufgelegt während des Denkens und neu angerufen": denkendDann(async (g) => {
    await S().stopCall();
    assert.deepEqual(g.gespeichert(), [FRAGE], "beim Auflegen gespeichert");
    await S().startCall();
    g.engine.firstFrame = g.engine.frameIndex; // lva#1354
  }),
  "Modell gewechselt während des Denkens, dann Esc": denkendDann((g) => {
    S().setConfig((k) => ({
      ...k,
      orchestration: { ...k.orchestration, denkerModelId: `m${++lauf}` },
    }));
    g.engine.interrupt();
  }),
  "Widerruf beim Unterbrechen nach „WEITER“": widerrufDabei(
    nachWeiter,
    einSchritt,
  ),
  "Widerruf für alle beim Unterbrechen nach „WEITER“": widerrufDabei(
    nachWeiter,
    alleMitKontext,
  ),
  "Widerruf beim Unterbrechen der Antwort": widerrufDabei(
    antwortet,
    einSchritt,
  ),
  "Widerruf für alle beim Unterbrechen der Antwort": widerrufDabei(
    antwortet,
    alleMitKontext,
  ),
  "weitergesprochen, neue Erkennung scheitert": {
    ohneFrage: true,
    tun: async (g) => {
      await g.anfang(FRAGE);
      await g.sprich(ablehnen("stt.fehler"));
      // Sonst fragt der Wechsel des Gesprächs danach.
      allesVerwerfen();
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
      const lauf = S().sendText(FRAGE, "selbst");
      await settle();
      await weg.tun?.(g);
      if (!weg.tun) await lauf;
      await settle();
      await pruefe(g, weg, async (t) => {
        await S().sendText(t, "selbst");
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
      void S().sendText(FRAGE, "selbst");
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
  void S().sendText("Getippt", "selbst");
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
    await S().sendText("Ja", "selbst");
    await S().sendText("Ja", "selbst");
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
    await S().sendText("Frage", "selbst");
    await settle();
    assert.deepEqual(g.gespeichert(), ["Frage"]);
    const hinweis = S().projektHinweis;
    g.sagt("Gute Antwort.");
    await S().sendText("Frage", "selbst", undefined, undefined, hinweis.turnId);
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

test("Text: Gespräch gleich nach dem Senden gewechselt: der Beitrag steht im alten Gespräch", async () => {
  for (const warten of [false, true]) {
    const g = await gespraech();
    g.denkt();
    // Der Hörer für die Antworten ist noch nicht bereit.
    let bereit;
    const echt = g.engine.ensureListener;
    if (warten)
      g.engine.ensureListener = () => new Promise((r) => (bereit = r));
    void S().sendText(FRAGE, "selbst");
    await S().openConversation(`anderes${++lauf}`);
    delete g.engine.ensureListener;
    assert.equal(g.engine.ensureListener, echt);
    bereit?.();
    await settle();
    assert.deepEqual(g.zeilen(), [], "nichts im neuen Gespräch");
    await S().openConversation(g.id);
    assert.deepEqual(g.zeilen(), [FRAGE]);
    assert.deepEqual(g.gespeichert(), [FRAGE]);
  }
});

test("Text: gewechselt, während der Assistent noch lädt: der Beitrag steht im alten Gespräch", async () => {
  const g = await gespraech();
  let geladen;
  const bereit = useAssistentStore.getState().bereit;
  useAssistentStore.setState({
    bereit: () => new Promise((r) => (geladen = r)),
  });
  try {
    const senden = S().sendText(FRAGE, "selbst");
    await S().openConversation(`anderes${++lauf}`);
    geladen();
    await senden;
    await settle();
  } finally {
    useAssistentStore.setState({ bereit });
  }
  assert.deepEqual(g.zeilen(), []);
  assert.equal(g.anfragen.length, 0, "keine Antwort ins falsche Gespräch");
  assert.deepEqual(g.gespeichert(), [FRAGE]);
});

test("App-Ende: ein erkannter Beitrag ist gespeichert, sobald er dasteht, auch wenn man noch weitersprechen könnte", async () => {
  const g = await gespraech();
  g.denkt();
  await S().startCall();
  g.ton(1000, 0, 0.01);
  await g.anfang("Ich möchte");
  assert.deepEqual(g.gespeichert(), ["Ich möchte"]);
  await g.sprich("Ich möchte Kaffee");
  assert.deepEqual(g.gespeichert(), ["Ich möchte Kaffee"]);
  assert.equal(g.titel, "Ich möchte Kaffee", "der Titel zieht nach");
  await S().stopCall();
});

test("„Erneut versuchen“ einer gesprochenen Frage: sie bleibt gesprochen, vor und nach dem Wiederöffnen", async () => {
  const g = await gespraech();
  await S().startCall();
  g.ton(1000, 0, 0.01);
  await g.sprich(FRAGE);
  const zeile = () => S().lines.map((l) => [l.text, l.mode]);
  const vorher = zeile();
  assert.deepEqual(vorher, [[FRAGE, "spoken"]]);
  await S().sendText(FRAGE, "selbst", undefined, undefined, S().lines[0].turnId);
  await settle();
  assert.deepEqual(zeile(), vorher);
  await S().stopCall();
  await S().openConversation(`anderes${++lauf}`);
  await S().openConversation(g.id);
  assert.deepEqual(zeile(), vorher);
});

/** Lässt einen Speicherbefehl scheitern, bis `heil()`; `nochmal()` löst den Versuch aus, der von selbst käme. */
function gestoert(befehl) {
  const echt = tauri.handlers[befehl];
  const uhr = globalThis.setTimeout;
  let versuch;
  globalThis.setTimeout = (fn, ms, ...rest) =>
    ms === 5000 ? ((versuch = fn), 0) : uhr(fn, ms, ...rest);
  tauri.handlers[befehl] = ablehnen("db");
  return {
    /** Steht von selbst noch ein Versuch aus? */
    wartet: () => versuch !== undefined,
    heil: () => {
      tauri.handlers[befehl] = echt;
      globalThis.setTimeout = uhr;
    },
    nochmal: async () => {
      const jetzt = versuch;
      versuch = undefined;
      jetzt();
      await settle();
    },
  };
}

/** Der Weg fragt nach nicht Gespeichertem; die Antwort ist „Ohne Sichern auflegen“. */
async function trotzdem(weg) {
  await settle();
  assert.deepEqual(S().speichernFrage, { laeuft: false, aufgelegt: false });
  klick("speichernTrotzdem");
  await weg;
}

for (const wie of ["mit dem nächsten Beitrag", "von selbst"])
  test(`Speichern der neuen Fassung scheitert: sie wird ${wie} nachgeholt`, async () => {
    const g = await gespraech();
    await S().startCall();
    g.ton(1000, 0, 0.01);
    await g.anfang("Ich möchte");
    const db = gestoert("conversation_update_entry");
    await g.sprich("Ich möchte Kaffee");
    assert.deepEqual(g.gespeichert(), ["Ich möchte"]);
    assert.ok(S().saveError);
    db.heil();
    const alles = ["Ich möchte Kaffee"];
    if (wie === "von selbst") await db.nochmal();
    else {
      await g.sprich("Zwei");
      alles.push("Zwei");
    }
    assert.equal(S().saveError, null);
    await S().stopCall();
    await S().openConversation(`anderes${++lauf}`);
    await S().openConversation(g.id);
    assert.deepEqual(g.zeilen(), alles);
  });

test("Speichern der neuen Fassung scheitert weiter: der nächste Beitrag löscht die Fehlermeldung nicht", async () => {
  const g = await gespraech();
  await S().startCall();
  g.ton(1000, 0, 0.01);
  await g.anfang("Ich möchte");
  const db = gestoert("conversation_update_entry");
  await g.sprich("Ich möchte Kaffee");
  await g.sprich("Zwei");
  assert.deepEqual(g.gespeichert(), ["Ich möchte", "Zwei"]);
  assert.ok(S().saveError);
  db.heil();
  await db.nochmal();
  assert.deepEqual(g.gespeichert(), ["Ich möchte Kaffee", "Zwei"]);
  await S().stopCall();
});

test("Speichern scheitert, dann gewechselt: der Beitrag kommt nach, ins alte Gespräch", async () => {
  const g = await gespraech();
  const db = gestoert("conversation_append_entry");
  await S().sendText("Eins", "selbst");
  await settle();
  const anderes = `anderes${++lauf}`;
  await S().openConversation(anderes);
  assert.deepEqual(g.gespeichert(), []);
  db.heil();
  await db.nochmal();
  assert.deepEqual(g.gespeichert(), ["Eins"]);
  assert.deepEqual(g.gespeichert(anderes), []);
  await S().openConversation(g.id);
  assert.deepEqual(g.zeilen(), ["Eins"]);
});

test("der Kern lehnt einen Beitrag dauerhaft ab (51 Anhänge): nach drei Versuchen von selbst Ruhe, der Fehler bleibt, der nächste Beitrag stößt an", async () => {
  const g = await gespraech();
  const echt = tauri.handlers.conversation_append_entry;
  const db = gestoert("conversation_append_entry");
  tauri.handlers.conversation_append_entry = (args) => {
    if (args.entry.attachments?.length > 50) throw "Zu viele Anhänge";
    return echt(args);
  };
  const zahl = (cmd) => tauri.calls.filter((c) => c.cmd === cmd).length;
  const anhaenge = Array.from({ length: 51 }, (_, i) => ({ name: `${i}.txt` }));
  try {
    await S().sendText("Viele", "selbst", undefined, anhaenge);
    await settle();
    const listen = zahl("conversations_list");
    let versuche = 0;
    while (db.wartet() && versuche < 10) {
      versuche++;
      await db.nochmal();
    }
    assert.equal(versuche, 3);
    const bisher = zahl("conversation_append_entry");
    assert.equal(zahl("conversations_list"), listen, "Liste nicht neu geladen");
    assert.ok(S().saveError);
    await S().sendText("Zwei", "selbst");
    await settle();
    assert.deepEqual(g.gespeichert(), ["Zwei"]);
    assert.ok(zahl("conversation_append_entry") >= bisher + 2, "angestoßen");
    assert.ok(S().saveError);
    assert.equal(db.wartet(), false);
  } finally {
    db.heil();
    await S().remove(g.id);
  }
  assert.equal(S().saveError, null);
});

test("Löschen scheitert: der offene Beitrag geht nicht verloren", async () => {
  const g = await gespraech();
  const db = gestoert("conversation_append_entry");
  await S().sendText("Eins", "selbst");
  await settle();
  tauri.handlers.conversation_delete = ablehnen("db");
  await S().remove(g.id);
  assert.ok(S().saveError);
  db.heil();
  await db.nochmal();
  assert.deepEqual(g.gespeichert(), ["Eins"]);
  assert.equal(S().saveError, null);
});

test("gescheiterte Fassung, gewechselt, wieder geöffnet, neu korrigiert: die neueste gewinnt", async () => {
  const g = await gespraech();
  await S().startCall();
  g.ton(1000, 0, 0.01);
  await g.anfang("Alt");
  const db = gestoert("conversation_update_entry");
  await g.sprich("Mittel");
  await trotzdem(S().stopCall());
  await S().openConversation(`anderes${++lauf}`);
  await S().openConversation(g.id);
  assert.deepEqual(g.zeilen(), ["Mittel"], "die offene Fassung ist zu sehen");
  // Der alte Versuch scheitert noch einmal, die neue Korrektur gelingt.
  await db.nochmal();
  db.heil();
  await S().editLine(S().lines[0].id, "Neu");
  await settle();
  assert.deepEqual(g.gespeichert(), ["Neu"]);
  await S().sendText("Danach", "selbst");
  await settle();
  assert.deepEqual(g.gespeichert(), ["Neu", "Danach"]);
  assert.equal(S().saveError, null);
});

test("nie gespeicherter Beitrag, gewechselt, wieder geöffnet: er steht an seinem Platz und wird genau einmal gespeichert", async () => {
  const g = await gespraech();
  const db = gestoert("conversation_append_entry");
  await S().sendText("Eins", "selbst");
  await settle();
  await S().openConversation(`anderes${++lauf}`);
  await S().openConversation(g.id);
  assert.deepEqual(g.zeilen(), ["Eins"]);
  db.heil();
  await S().sendText("Zwei", "selbst");
  await settle();
  assert.deepEqual(g.zeilen(), ["Eins", "Zwei"]);
  assert.deepEqual(g.gespeichert(), ["Eins", "Zwei"]);
});

test("zwei gescheiterte Beiträge: jeder wird von selbst genau dreimal versucht, der zweite verlängert den ersten nicht", async () => {
  const g = await gespraech();
  const db = gestoert("conversation_append_entry");
  const zahl = (text) =>
    tauri.calls.filter(
      (c) =>
        c.cmd === "conversation_append_entry" && c.args.entry.text === text,
    ).length;
  try {
    await S().sendText("A", "selbst");
    await settle();
    await db.nochmal();
    await db.nochmal();
    await S().sendText("B", "selbst");
    await settle();
    const vorher = [zahl("A"), zahl("B")];
    for (let i = 0; i < 10 && db.wartet(); i++) await db.nochmal();
    assert.deepEqual([zahl("A"), zahl("B")], [vorher[0] + 1, vorher[1] + 3]);
    assert.equal(db.wartet(), false);
    assert.ok(S().saveError);
  } finally {
    db.heil();
  }
  await S().sendText("C", "selbst");
  await settle();
  assert.deepEqual(g.gespeichert().sort(), ["A", "B", "C"]);
  assert.equal(S().saveError, null);
});

test("ein Versuch von selbst fällt in das Öffnen des Gesprächs, die Bestätigung kommt spät: eine Zeile, ein Eintrag", async () => {
  const g = await gespraech();
  const db = gestoert("conversation_append_entry");
  await S().sendText("Eins", "selbst");
  await settle();
  await S().openConversation(`anderes${++lauf}`);
  const laden = tauri.handlers.conversation_get;
  let anhaengen;
  tauri.handlers.conversation_get = async (args) => {
    db.heil();
    anhaengen = tauri.handlers.conversation_append_entry;
    // Der Eintrag steht schon in der Datenbank, die Bestätigung kommt erst nach dem Laden.
    tauri.handlers.conversation_append_entry = async (neu) => {
      const e = anhaengen(neu);
      await settle(40);
      return e;
    };
    void db.nochmal();
    await settle(5);
    return laden(args);
  };
  await S().openConversation(g.id);
  tauri.handlers.conversation_get = laden;
  await settle(100);
  tauri.handlers.conversation_append_entry = anhaengen;
  assert.deepEqual(g.zeilen(), ["Eins"]);
  await S().sendText("Zwei", "selbst");
  await settle();
  assert.deepEqual(g.zeilen(), ["Eins", "Zwei"]);
  assert.deepEqual(g.gespeichert(), ["Eins", "Zwei"]);
  await S().openConversation(`anderes${++lauf}`);
  await S().openConversation(g.id);
  assert.deepEqual(g.zeilen(), ["Eins", "Zwei"]);
});

test("Beitrag und Antwort in derselben Millisekunde, der Beitrag wird nachgeholt: die Reihenfolge bleibt", async () => {
  const g = await gespraech();
  const uhr = Date.now;
  const fest = uhr() + 1000;
  Date.now = () => fest;
  const db = gestoert("conversation_append_entry");
  try {
    g.antwort = ({ requestId }) => {
      // Die Frage ist gescheitert, die Antwort lässt sich speichern.
      db.heil();
      ereignis({ request_id: requestId, kind: "sentence", text: "Antwort." });
      ereignis({ request_id: requestId, kind: "done" });
      return "Antwort.";
    };
    await S().sendText("Frage", "selbst");
    await settle();
  } finally {
    Date.now = uhr;
  }
  await S().openConversation(`anderes${++lauf}`);
  await S().openConversation(g.id);
  assert.deepEqual(g.zeilen(), ["Frage", "Antwort."]);
  const zeiten = S().lines.map((l) => l.at);
  assert.ok(zeiten[0] < zeiten[1]);
});

for (const neues of [false, true])
  test(`das Laden eines Gesprächs antwortet nie${neues ? ", dann „Neues Gespräch“" : ""}: nach der Frist speichert die Kette weiter, die späte Antwort ändert nichts`, async () => {
    const g = await gespraech();
    await S().sendText("Eins", "selbst");
    await settle();
    const vorher = S().conversationId;
    const laden = tauri.handlers.conversation_get;
    const stellen = globalThis.setTimeout;
    const loeschen = globalThis.clearTimeout;
    const fristen = new Map();
    let antworten;
    globalThis.setTimeout = (fn, ms, ...rest) => {
      const griff = stellen(ms === 15_000 ? () => {} : fn, ms, ...rest);
      if (ms === 15_000) fristen.set(griff, fn);
      return griff;
    };
    globalThis.clearTimeout = (griff) => {
      fristen.delete(griff);
      loeschen(griff);
    };
    try {
      tauri.handlers.conversation_get = (args) =>
        new Promise((r) => (antworten = () => r(laden(args))));
      void S().openConversation(`anderes${++lauf}`);
      await settle();
      assert.equal(S().switching, true);
      if (neues) await S().newConversation();
      assert.equal(fristen.size, 1);
      const [[griff, ablauf]] = fristen;
      loeschen(griff);
      ablauf();
      await settle();
      assert.equal(S().switching, false);
      assert.equal(!!S().error, !neues, "überholt: kein Fehler mehr");
      assert.equal(fristen.size, 0);
      if (!neues) assert.equal(S().conversationId, vorher);

      await S().sendText("Zwei", "selbst");
      await settle();
      const zeilen = neues ? ["Zwei"] : ["Eins", "Zwei"];
      assert.deepEqual(g.zeilen(), zeilen);
      assert.ok(S().lines.every((l) => l.persisted));

      const id = S().conversationId;
      antworten();
      await settle();
      assert.equal(S().conversationId, id);
      assert.deepEqual(g.zeilen(), zeilen);

      // Kommt die Antwort rechtzeitig, bleibt kein Zeitgeber zurück.
      tauri.handlers.conversation_get = laden;
      await S().openConversation(`anderes${++lauf}`);
      assert.equal(fristen.size, 0);
    } finally {
      globalThis.setTimeout = stellen;
      globalThis.clearTimeout = loeschen;
      tauri.handlers.conversation_get = laden;
    }
  });

for (const [wie, ende] of [
  ["wird abgelehnt", ablehnen("update_laeuft")],
  ["bleibt ohne Antwort", () => new Promise(() => {})],
])
  test(`Auflegen, die Meldung an die Update-Sperre ${wie}: der Wechsel des Gesprächs bleibt möglich`, async () => {
    const g = await gespraech();
    tauri.handlers.update_call_begin = () => "7";
    tauri.handlers.update_call_end = ende;
    const oeffnen = async () => {
      const id = `anderes${++lauf}`;
      void S().openConversation(id);
      await settle();
      assert.equal(S().switching, false);
      assert.equal(S().conversationId, id);
      assert.equal(S().state, "idle");
    };
    await S().startCall();
    g.ton(1000, 0, 0.01);
    await g.sprich("Eins");
    await oeffnen();
    assert.deepEqual(g.gespeichert(), ["Eins"]);
    assert.deepEqual(
      tauri.calls.filter((c) => c.cmd === "update_call_end").map((c) => c.args),
      [{ id: "7" }],
    );
    // Ein Start, der scheitert, meldet sich ebenso ab und bleibt nicht hängen.
    tauri.handlers.voice_call_start = ablehnen("start");
    void S().startCall();
    await settle();
    assert.equal(S().state, "idle");
    assert.ok(S().error);
    await oeffnen();
  });

/** Fängt die Fristen des App-Endes ab (Gespräch 7 s, KI-Notizen 8 s): `ablauf(ms)` lässt eine sofort ablaufen. */
function beendenFristen() {
  const uhr = globalThis.setTimeout;
  const fristen = new Map();
  globalThis.setTimeout = (fn, ms, ...rest) =>
    ms === 7000 || ms === 8000
      ? (fristen.set(ms, fn), 0)
      : uhr(fn, ms, ...rest);
  return {
    ablauf: async (ms) => {
      fristen.get(ms)();
      await settle();
    },
    zurueck: () => (globalThis.setTimeout = uhr),
  };
}
/** Nur das Gespräch, wie `sichernVorEnde`: sichern, dann auflegen, sonst die Sperre aufheben. */
async function gespraechSichern() {
  const gut = (await S().sichern()) && S().gesichertAuflegen();
  if (!gut) S().entsperren();
  return gut;
}
/** Startet das Sichern vor dem Ende; `ergebnis` bleibt `undefined`, solange es wartet. */
function beenden(sichern = gespraechSichern) {
  const lauf = { ergebnis: undefined };
  void sichern().then((r) => (lauf.ergebnis = r));
  return lauf;
}

test("App-Ende mit offenem Auftrag, die Datenbank ist wieder erreichbar: nichts geht verloren", async () => {
  const g = await gespraech();
  const db = gestoert("conversation_append_entry");
  await S().sendText("Eins", "selbst");
  await settle();
  const altes = g.id;
  await S().openConversation(`anderes${++lauf}`);
  const neues = S().conversationId;
  await S().sendText("Zwei", "selbst");
  await settle();
  assert.deepEqual(g.gespeichert(altes), []);
  assert.equal(
    await gespraechSichern(),
    false,
    "noch gestört: nicht gesichert",
  );
  db.heil();
  assert.equal(await gespraechSichern(), true);
  assert.deepEqual(g.gespeichert(altes), ["Eins"]);
  assert.deepEqual(g.gespeichert(neues), ["Zwei"]);
});

test("App-Ende während der Erkennung: der Beitrag wird abgewartet und gespeichert, danach ist aufgelegt", async () => {
  const g = await gespraech();
  g.denkt();
  await S().startCall();
  g.ton(1000, 0, 0.01);
  const liefern = await g.erkenntSpaeter();
  const ende = beenden();
  await settle();
  assert.equal(ende.ergebnis, undefined);
  await liefern("Noch erkannt");
  assert.equal(ende.ergebnis, true);
  assert.deepEqual(g.gespeichert(), ["Noch erkannt"]);
  assert.equal(S().state, "idle");
});

test("App-Ende, die Erkennung antwortet nicht: Offenes ist gespeichert, die App bleibt offen und der Anruf läuft weiter", async () => {
  const g = await gespraech();
  g.denkt();
  await S().startCall();
  g.ton(1000, 0, 0.01);
  const db = gestoert("conversation_append_entry");
  await g.sprich("Eins");
  db.heil();
  const liefern = await g.erkenntSpaeter();
  const uhr = beendenFristen();
  try {
    const ende = beenden();
    await settle();
    assert.deepEqual(g.gespeichert(), ["Eins"]);
    assert.equal(ende.ergebnis, undefined);
    await uhr.ablauf(7000);
    assert.equal(ende.ergebnis, false);
  } finally {
    uhr.zurueck();
  }
  // Vor der Antwort weitergesprochen: die Erkennung umfasst die ganze Äußerung.
  await liefern("Eins Zwei");
  assert.notEqual(S().state, "idle");
  assert.deepEqual(g.gespeichert(), ["Eins Zwei"]);
  await S().stopCall();
});

test("App-Ende, die Datenbank antwortet nie: nach der Frist gilt es als nicht gesichert", async () => {
  await gespraech();
  let loesen;
  tauri.handlers.conversation_append_entry = () =>
    new Promise((r) => (loesen = r));
  void S().sendText("Eins", "selbst");
  await settle();
  const uhr = beendenFristen();
  try {
    const ende = beenden();
    await settle();
    assert.equal(ende.ergebnis, undefined);
    await uhr.ablauf(7000);
    assert.equal(ende.ergebnis, false);
  } finally {
    uhr.zurueck();
    loesen({ id: "e" });
    await settle();
  }
});

test("App-Ende, der zu ändernde Beitrag ist gelöscht: die neue Fassung gilt nicht als gesichert", async () => {
  const g = await gespraech();
  await S().startCall();
  g.ton(1000, 0, 0.01);
  await g.anfang("Ich möchte");
  const db = gestoert("conversation_update_entry");
  tauri.handlers.conversation_update_entry = ablehnen(
    "Den Beitrag gibt es nicht (mehr).",
  );
  await g.sprich("Ich möchte Kaffee");
  assert.ok(S().saveError);
  assert.equal(db.wartet(), false, "von selbst kein weiterer Versuch");
  assert.equal(await gespraechSichern(), false);
  assert.ok(S().saveError);
  db.heil();
  assert.equal(await gespraechSichern(), true);
  assert.deepEqual(g.gespeichert(), ["Ich möchte Kaffee"]);
  assert.equal(S().saveError, null);
});

/** Anruf mit gelerntem Grundrauschen; die Antwort lässt auf sich warten. */
async function imAnruf() {
  const g = await gespraech();
  g.denkt();
  await S().startCall();
  g.ton(1000, 0, 0.01);
  return g;
}
/** Eine Äußerung, deren Erkennung erst auf `liefern(text)` oder `scheitern()` hin endet. */
function erkennungen() {
  const offen = [];
  tauri.handlers.voice_call_transcribe = () =>
    new Promise((liefern, scheitern) =>
      offen.push({
        liefern: (t) => (liefern(t), settle()),
        scheitern: () => (scheitern("stt.geheimer Text"), settle()),
      }),
    );
  return offen;
}

test("App-Ende mitten im Satz: das bis dahin Gesagte wird erkannt und gespeichert, eine Antwort beginnt nicht", async () => {
  const g = await imAnruf();
  const stt = erkennungen();
  g.ton(700, 0.1, 0.9);
  assert.equal(stt.length, 0, "der Nutzer spricht noch");
  const ende = beenden();
  assert.equal(stt.length, 1, "erkannt wird sofort, ohne auf Stille zu warten");
  // Was danach ins Mikrofon kommt, zählt nicht mehr.
  g.ton(2000, 0.1, 0.9);
  g.ton(2500, 0, 0.01);
  await settle();
  assert.equal(stt.length, 1);
  assert.notEqual(S().state, "idle", "noch nicht aufgelegt");
  await stt[0].liefern("Mitten im Satz");
  assert.equal(ende.ergebnis, true);
  assert.deepEqual(g.gespeichert(), ["Mitten im Satz"]);
  assert.equal(g.anfragen.length, 0);
  assert.equal(S().state, "idle");
});

test("App-Ende, eine überholte Erkennung hängt: gewartet wird nur auf die gültige", async () => {
  const g = await imAnruf();
  const stt = erkennungen();
  g.ton(600, 0.1, 0.9);
  g.ton(700, 0, 0.01);
  assert.equal(stt.length, 1);
  g.ton(600, 0.1, 0.9);
  const ende = beenden();
  assert.equal(stt.length, 2);
  await stt[1].liefern("Eins und Zwei");
  assert.equal(ende.ergebnis, true);
  assert.deepEqual(g.gespeichert(), ["Eins und Zwei"]);
});

test("App-Ende während der Antwort: sie endet, soweit gehört, und steht so im Speicher", async () => {
  const g = await imAnruf();
  g.sagt("Halbe Antwort.");
  await g.sprich("Frage");
  assert.equal(await gespraechSichern(), true);
  const stand = g.gespeichert();
  assert.equal(stand[0], "Frage");
  assert.ok(stand.length <= 2);
  assert.equal(g.offen().length, 0);
});

/** Die drei Wege, auf denen eine Äußerung erkannt wird. */
const ERKENNUNGSWEGE = {
  "freies Gespräch": { vor: () => {} },
  "Unterbrechen der Antwort": {
    vor: async (g) => {
      antwortet(g);
      await g.sprich("Frage");
    },
    davor: ["Frage"],
  },
  "Unterbrechen nach „WEITER“": {
    vor: async (g) => {
      nachWeiter(g);
      await g.sprich("Frage");
    },
    davor: ["Frage"],
  },
};
for (const [name, weg] of Object.entries(ERKENNUNGSWEGE)) {
  const vorbereitet = async () => {
    const g = await imAnruf();
    await weg.vor(g);
    const stt = erkennungen();
    g.ton(700, 0.1, 0.9);
    const ende = beenden();
    assert.equal(stt.length, 1);
    await stt[0].scheitern();
    assert.equal(ende.ergebnis, false, "Nicht Erkanntes hält auf");
    assert.notEqual(S().state, "idle", "der Anruf läuft weiter");
    assert.deepEqual(S().aufnahmenFrage, { anzahl: 1, laeuft: false });
    assert.ok(
      !JSON.stringify([S().error, S().projektHinweis]).includes("geheim"),
    );
    return { g, stt };
  };
  const nutzer = () =>
    S()
      .lines.filter((l) => l.role === "user")
      .map((l) => l.text);
  test(`App-Ende, die Erkennung scheitert (${name}): erneut erkannt steht der Beitrag im Gespräch`, async () => {
    const { g, stt } = await vorbereitet();
    let lauf2 = klick("aufnahmenErkennen");
    assert.equal(S().aufnahmenFrage.laeuft, true);
    await stt[1].scheitern();
    await lauf2;
    assert.deepEqual(S().aufnahmenFrage, { anzahl: 1, laeuft: false });
    lauf2 = klick("aufnahmenErkennen");
    await stt[2].liefern("Doch erkannt");
    await lauf2;
    assert.equal(S().aufnahmenFrage, null);
    assert.deepEqual(nutzer(), [...(weg.davor ?? []), "Doch erkannt"]);
    assert.equal(await gespraechSichern(), true);
    assert.ok(g.gespeichert().includes("Doch erkannt"));
    assert.equal(g.gespeichert().filter((t) => t === "Doch erkannt").length, 1);
  });
  test(`App-Ende, die Erkennung scheitert (${name}): „Zurück“ behält die Aufnahme, erst Verwerfen gibt sie frei`, async () => {
    await vorbereitet();
    klick("aufnahmenZurueck");
    assert.equal(S().aufnahmenFrage, null);
    assert.equal(await gespraechSichern(), false);
    assert.equal(S().aufnahmenFrage.anzahl, 1);
    klick("aufnahmenVerwerfen");
    assert.equal(await gespraechSichern(), true);
    assert.deepEqual(nutzer(), weg.davor ?? []);
  });
}

test("Nicht erkannt, dann gewechselt: erneut erkannt steht der Beitrag im alten Gespräch", async () => {
  const g = await imAnruf();
  await g.sprich(ablehnen("stt"));
  // Mit der Seite endet der Anruf in jedem Fall, gefragt wird danach.
  await S().leave();
  assert.equal(S().state, "idle");
  assert.equal(S().aufnahmenFrage.anzahl, 1);
  await S().openConversation(`anderes${++lauf}`);
  assert.equal(await gespraechSichern(), false);
  tauri.handlers.voice_call_transcribe = () => "Aus dem alten";
  await klick("aufnahmenErkennen");
  await settle();
  assert.deepEqual(g.zeilen(), []);
  assert.deepEqual(g.gespeichert(), ["Aus dem alten"]);
  assert.equal(await gespraechSichern(), true);
});

test("Weitergesprochen, die neue Erkennung scheitert: erneut erkannt ersetzt sie die Zeile, die sie mit abdeckt", async () => {
  const g = await imAnruf();
  await g.anfang("Eins");
  await g.sprich(ablehnen("stt"));
  assert.deepEqual(g.zeilen(), ["Eins"]);
  assert.equal(await gespraechSichern(), false);
  tauri.handlers.voice_call_transcribe = () => "Eins Zwei";
  await klick("aufnahmenErkennen");
  await settle();
  assert.deepEqual(g.zeilen(), ["Eins Zwei"]);
  assert.deepEqual(g.gespeichert(), ["Eins Zwei"]);
  await S().stopCall();
});

test("Nur Rauschen erkannt: hält das App-Ende nicht auf", async () => {
  const g = await imAnruf();
  await g.sprich("");
  assert.equal(await gespraechSichern(), true);
});

test("Während des Sicherns ist alles gesperrt, danach geht alles wieder, das Mikrofon bleibt stumm wie zuvor", async () => {
  const g = await imAnruf();
  const stt = erkennungen();
  g.ton(700, 0.1, 0.9);
  S().setMuted(true);
  const ende = beenden();
  const id = S().conversationId;
  await S().sendText("Zu spät", "selbst");
  await S().stopCall();
  await S().startCall();
  await S().toggleMainCall();
  await S().newConversation();
  await S().openConversation("anderes");
  await S().newMainConversation();
  assert.equal(await S().newProjectConversation("p", null), null);
  assert.equal(await S().assistentWechseln("x"), false);
  await S().archive(id);
  await S().remove(id);
  let verlassen = false;
  void S()
    .leave()
    .then(() => (verlassen = true));
  await settle();
  assert.equal(S().conversationId, id);
  assert.notEqual(S().state, "idle");
  assert.equal(verlassen, false);
  assert.equal(ende.ergebnis, undefined);
  S().entsperren();
  await settle();
  await stt[0].liefern("Spät");
  assert.equal(verlassen, true, "das Verlassen wird nachgeholt");
  assert.deepEqual(g.gespeichert(), ["Zu spät", "Spät"]);
  assert.equal(S().muted, true);
  S().setMuted(false);
  assert.equal(ende.ergebnis, false, "ein zurückgenommenes Sichern gilt nicht");
  await S().startCall();
  assert.notEqual(S().state, "idle");
  await S().stopCall();
});

test("App-Ende, während ein Text noch auf den Assistenten wartet: er wird gespeichert, ohne Antwort", async () => {
  const g = await gespraech();
  let geladen;
  const echt = useAssistentStore.getState().bereit;
  useAssistentStore.setState({
    bereit: () => new Promise((r) => (geladen = r)),
  });
  try {
    void S().sendText("Angenommen", "selbst");
    const ende = beenden();
    await settle();
    assert.equal(ende.ergebnis, undefined);
    geladen();
    await settle();
    assert.equal(ende.ergebnis, true);
    assert.deepEqual(g.zeilen(), ["Angenommen"]);
    assert.deepEqual(g.gespeichert(), ["Angenommen"]);
    assert.equal(g.anfragen.length, 0);
  } finally {
    useAssistentStore.setState({ bereit: echt });
  }
});

/** Eine hörbare Antwort wird unterbrochen; die Erkennung der Unterbrechung ist noch offen. */
async function unterbrochen() {
  const g = await imAnruf();
  antwortet(g);
  await g.sprich("Frage");
  const stt = erkennungen();
  g.ton(700, 0.1, 0.9);
  g.ton(2500, 0, 0.01);
  await settle();
  const { player } = g.engine;
  assert.equal(player.active, true);
  return { g, stt, player };
}
for (const [name, laeuftWieder] of [
  ["angehaltene Antwort", false],
  ["Antwort, die nach der Haltefrist weiterläuft", true],
])
  test(`App-Ende beim Unterbrechen (${name}): die Antwort bricht sofort ab, der Satz kommt nach der Frist genau einmal`, async () => {
    const haltefrist = TUNING.holdSttMaxMs;
    if (laeuftWieder) TUNING.holdSttMaxMs = 5;
    const uhr = beendenFristen();
    try {
      const { g, stt, player } = await unterbrochen();
      assert.equal(player.paused, !laeuftWieder);
      const ergebnis = S().sichern();
      const abgebrochen = () => {
        assert.equal(g.engine.turn, null);
        assert.equal(player.active, false);
        assert.ok(tauri.calls.some((c) => c.cmd === "voice_call_cancel"));
      };
      abgebrochen();
      const antwort = () =>
        S()
          .lines.filter((l) => l.role === "assistant")
          .map((l) => l.text);
      const gehoert = antwort();
      await uhr.ablauf(7000);
      assert.equal(await ergebnis, false, "die Erkennung ist noch offen");
      // Die KI-Notizen brauchen länger: noch ist gesperrt.
      await stt[0].liefern("Morgen regnet es bestimmt.");
      abgebrochen();
      S().entsperren();
      await settle();
      abgebrochen();
      assert.equal(S().state, "listening");
      assert.deepEqual(antwort(), gehoert, "die Antwort bleibt, wie sie war");
      assert.deepEqual(
        g.gespeichert().filter((t) => t.includes("Morgen")),
        ["Morgen regnet es bestimmt."],
      );
      assert.equal(await gespraechSichern(), true);
    } finally {
      uhr.zurueck();
      TUNING.holdSttMaxMs = haltefrist;
      S().entsperren();
      await S().stopCall();
    }
  });

test("App-Ende beim Unterbrechen, ein Rückmeldelaut: kein Beitrag, die Antwort bleibt zu Ende", async () => {
  const { g, stt, player } = await unterbrochen();
  const ende = beenden(() => S().sichern());
  await stt[0].liefern("mhm");
  assert.equal(ende.ergebnis, true);
  S().entsperren();
  assert.equal(player.active, false);
  assert.equal(g.gespeichert().includes("mhm"), false);
  assert.deepEqual(g.gespeichert().slice(0, 1), ["Frage"]);
  await S().stopCall();
});

/** Was nach dem Entsperren geschehen kann, während der Satz noch erkannt wird. `danach`: die neuen Beiträge;
 * `legtAuf`: das Auflegen wartet auf ihn und fragt nach, wenn seine Erkennung scheitert (lva#1376). */
const NACH_DEM_ENTSPERREN = {
  "Text gesendet": {
    tun: () => void S().sendText("Getippt", "selbst"),
    danach: ["Getippt"],
    laeuft: true,
  },
  weitergesprochen: {
    tun: async (g, stt) => {
      g.ton(700, 0.1, 0.9);
      g.ton(2500, 0, 0.01);
      await settle();
      assert.equal(stt.length, 2);
      await stt[1].liefern("Neuer Satz");
    },
    danach: ["Neuer Satz"],
    laeuft: true,
  },
  "weitergesprochen, dann Text gesendet": {
    tun: async (g) => {
      g.ton(700, 0.1, 0.9);
      void S().sendText("Getippt", "selbst");
      await settle();
    },
    danach: ["Getippt"],
    laeuft: true,
  },
  Esc: { tun: (g) => g.engine.interrupt() },
  aufgelegt: { tun: () => void S().stopCall(), legtAuf: true },
  "Text gesendet, dann aufgelegt": {
    tun: async () => {
      void S().sendText("Getippt", "selbst");
      await settle();
      void S().stopCall();
    },
    danach: ["Getippt"],
    legtAuf: true,
  },
  "aufgelegt und neu angerufen": {
    tun: () => void S().stopCall().then(S().startCall),
    legtAuf: true,
  },
  "Gespräch gewechselt": {
    tun: () => void S().openConversation(`anderes${++lauf}`),
    legtAuf: true,
    anderswo: true,
  },
  "neues Gespräch": {
    tun: () => void S().newConversation(),
    legtAuf: true,
    anderswo: true,
  },
};
/** Bis zum Entsperren nach sieben Sekunden; `stt[0]` ist noch offen. */
async function entsperrtMitOffenemSatz(weg) {
  const uhr = beendenFristen();
  try {
    const g = await imAnruf();
    antwortet(g);
    await weg.vor(g);
    const stt = erkennungen();
    g.ton(700, 0.1, 0.9);
    const ergebnis = S().sichern();
    assert.equal(stt.length, 1);
    await uhr.ablauf(7000);
    assert.equal(await ergebnis, false);
    S().entsperren();
    antwortet(g);
    return { g, stt };
  } finally {
    uhr.zurueck();
  }
}
const nutzerZeilen = () =>
  S()
    .lines.filter((l) => l.role === "user")
    .map((l) => l.text);
/** Die gespeicherten Beiträge des Nutzers in `g`, in der Reihenfolge, in der sie wieder geladen werden. */
const nutzerBeitraege = (g) =>
  tauri.handlers
    .conversation_get({ id: g.id })
    .entries.filter((e) => e.role === "user")
    .map((e) => e.text);
for (const [name, weg] of Object.entries(ERKENNUNGSWEGE))
  for (const [was, fall] of Object.entries(NACH_DEM_ENTSPERREN)) {
    const vorher = weg.davor ?? [];
    const { tun, danach = [], laeuft, legtAuf, anderswo } = fall;
    test(`Offener Satz nach dem Entsperren (${name}), ${was}: er kommt genau einmal an und stört nichts`, async () => {
      const { g, stt } = await entsperrtMitOffenemSatz(weg);
      try {
        const lief = g.engine.turn;
        await tun(g, stt);
        await settle();
        const { turn } = g.engine;
        if (legtAuf) assert.equal(S().sichert, true, "es wartet auf den Satz");
        else assert.equal(!!turn, !!laeuft);
        if (laeuft) assert.notEqual(turn, lief);
        const [abbrueche, anfragen] = [
          tauri.calls.filter((c) => c.cmd === "voice_call_cancel").length,
          g.anfragen.length,
        ];
        await stt[0].liefern("Morgen regnet es.");
        if (!legtAuf) {
          assert.equal(g.engine.turn, turn, "der neue Schritt läuft weiter");
          assert.equal(turn?.cancelled ?? false, false);
        }
        if (!legtAuf)
          assert.equal(
            tauri.calls.filter((c) => c.cmd === "voice_call_cancel").length,
            abbrueche,
          );
        assert.equal(g.anfragen.length, anfragen, "ohne Antwort");
        const alle = [...vorher, "Morgen regnet es.", ...danach];
        assert.deepEqual(nutzerBeitraege(g), alle);
        assert.deepEqual(nutzerZeilen(), anderswo ? [] : alle);
        assert.equal(await gespraechSichern(), true);
      } finally {
        S().entsperren();
        await S().stopCall();
      }
    });
    test(`Offener Satz nach dem Entsperren (${name}), ${was}: scheitert die Erkennung, bleibt sein Ton`, async () => {
      const { g, stt } = await entsperrtMitOffenemSatz(weg);
      try {
        await tun(g, stt);
        await stt[0].scheitern();
        if (!legtAuf) assert.equal(await gespraechSichern(), false);
        assert.deepEqual(S().aufnahmenFrage, { anzahl: 1, laeuft: false });
        tauri.handlers.voice_call_transcribe = () => "Doch erkannt";
        await klick("aufnahmenErkennen");
        await settle();
        assert.deepEqual(nutzerBeitraege(g), [
          ...vorher,
          "Doch erkannt",
          ...danach,
        ]);
      } finally {
        allesVerwerfen();
        await S().stopCall();
      }
    });
  }

test("Offener Satz, gleich nach dem Entsperren weitergesprochen: kein Ton wird zweimal erkannt", async () => {
  const g = await imAnruf();
  const stt = erkennungen();
  g.ton(700, 0.1, 0.9);
  void S().sichern();
  const ende = g.engine.frameIndex;
  S().entsperren();
  g.ton(300, 0.1, 0.9);
  assert.equal(g.engine.utt.startFrame, ende);
  void S().stopCall();
  await stt[0].liefern("Erst");
  assert.deepEqual(nutzerBeitraege(g), ["Erst"]);
});

test("Offener Satz, Text gesendet, dann das App-Ende: es wartet auf ihn", async () => {
  const { g, stt } = await entsperrtMitOffenemSatz(
    ERKENNUNGSWEGE["freies Gespräch"],
  );
  void S().sendText("Getippt", "selbst");
  await settle();
  const ende = beenden();
  await settle();
  assert.equal(ende.ergebnis, undefined);
  await stt[0].liefern("Gesprochen");
  assert.equal(ende.ergebnis, true);
  assert.deepEqual(nutzerBeitraege(g), ["Gesprochen", "Getippt"]);
});

/** Noch ein App-Ende, dessen Frist abläuft; danach ist entsperrt. */
async function fristLaeuftAb() {
  const uhr = beendenFristen();
  try {
    const ergebnis = S().sichern();
    await uhr.ablauf(7000);
    assert.equal(await ergebnis, false);
  } finally {
    uhr.zurueck();
  }
  S().entsperren();
}
const FRAGE_OFFEN = { anzahl: 1, laeuft: false };
for (const [name, weg] of Object.entries(ERKENNUNGSWEGE))
  for (const esc of [false, true]) {
    const vorher = weg.davor ?? [];
    const fall = `Die Erkennung hängt über zwei Fristen (${name}, ${esc ? "mit" : "ohne"} Esc)`;
    const vorbereitet = async () => {
      const { g, stt } = await entsperrtMitOffenemSatz(weg);
      assert.deepEqual(S().aufnahmenFrage, FRAGE_OFFEN, "schon beim ersten");
      if (esc) g.engine.interrupt();
      await fristLaeuftAb();
      assert.deepEqual(S().aufnahmenFrage, FRAGE_OFFEN);
      const steht = async (...neu) => {
        await settle();
        assert.equal(S().aufnahmenFrage, null);
        assert.deepEqual(nutzerZeilen(), [...vorher, ...neu]);
        assert.deepEqual(nutzerBeitraege(g), [...vorher, ...neu]);
      };
      return { g, stt, steht };
    };
    test(`${fall}, dann kommt der Satz doch: er steht einmal da, die Frage ist erledigt`, async () => {
      const { stt, steht } = await vorbereitet();
      await stt[0].liefern("Morgen regnet es.");
      await steht("Morgen regnet es.");
      assert.equal(await gespraechSichern(), true);
      assert.equal(stt.length, 1);
    });
    test(`${fall}, dann kommt der Satz während der Wiederholung: nur er zählt`, async () => {
      const { stt, steht } = await vorbereitet();
      const erneut = klick("aufnahmenErkennen");
      assert.equal(stt.length, 2);
      await stt[0].liefern("Morgen regnet es.");
      await steht("Morgen regnet es.");
      await stt[1].liefern("Wiederholt");
      await erneut;
      await steht("Morgen regnet es.");
      assert.equal(await gespraechSichern(), true);
    });
    test(`${fall}, dann ist die Wiederholung schneller: nur sie zählt, nichts stört danach`, async () => {
      const { g, stt, steht } = await vorbereitet();
      const erneut = klick("aufnahmenErkennen");
      await stt[1].liefern("Wiederholt");
      await erneut;
      await steht("Wiederholt");
      assert.equal(S().state, "listening");
      const anfragen = g.anfragen.length;
      await stt[0].liefern("Morgen regnet es.");
      await steht("Wiederholt");
      assert.equal(g.anfragen.length, anfragen);
      assert.equal(S().error, null);
      assert.equal(await gespraechSichern(), true);
    });
    test(`${fall}, die Wiederholung scheitert: der Satz kommt trotzdem noch an`, async () => {
      const { stt, steht } = await vorbereitet();
      const erneut = klick("aufnahmenErkennen");
      await stt[1].scheitern();
      await erneut;
      assert.deepEqual(S().aufnahmenFrage, FRAGE_OFFEN);
      klick("aufnahmenZurueck");
      await stt[0].liefern("Morgen regnet es.");
      await steht("Morgen regnet es.");
      assert.equal(await gespraechSichern(), true);
    });
    test(`${fall}, dann scheitert sie: der Ton bleibt, einmal, und lässt sich wiederholen`, async () => {
      const { stt, steht } = await vorbereitet();
      await stt[0].scheitern();
      assert.deepEqual(S().aufnahmenFrage, FRAGE_OFFEN);
      const erneut = klick("aufnahmenErkennen");
      await stt[1].liefern("Wiederholt");
      await erneut;
      await steht("Wiederholt");
      assert.equal(await gespraechSichern(), true);
    });
    test(`${fall}, verworfen: ein spätes Ergebnis zählt nicht mehr und nichts hält das Ende auf`, async () => {
      const { stt, steht } = await vorbereitet();
      klick("aufnahmenVerwerfen");
      assert.equal(S().state, "listening");
      await stt[0].liefern("Morgen regnet es.");
      await steht();
      assert.equal(await gespraechSichern(), true);
    });
  }

test("Offener Satz, Text gesendet, dann aufgelegt, die Erkennung hängt: das Auflegen fragt nach ihm", async () => {
  const { g, stt } = await entsperrtMitOffenemSatz(
    ERKENNUNGSWEGE["freies Gespräch"],
  );
  void S().sendText("Getippt", "selbst");
  await settle();
  const uhr = beendenFristen();
  try {
    void S().stopCall();
    await uhr.ablauf(7000);
  } finally {
    uhr.zurueck();
  }
  assert.deepEqual(S().aufnahmenFrage, { anzahl: 1, laeuft: false });
  assert.equal(S().speichernFrage, null);
  tauri.handlers.voice_call_transcribe = () => "Doch erkannt";
  await klick("aufnahmenErkennen");
  await settle();
  assert.equal(S().state, "idle");
  await stt[0].liefern("Zu spät");
  assert.deepEqual(nutzerBeitraege(g), ["Doch erkannt", "Getippt"]);
});

test("Offener Satz, Text gesendet, dann aufgelegt, die Erkennung kommt erst zur Rückfrage: sie ist beantwortet, aufgelegt wird", async () => {
  const { g, stt } = await entsperrtMitOffenemSatz(
    ERKENNUNGSWEGE["freies Gespräch"],
  );
  void S().sendText("Getippt", "selbst");
  await settle();
  const uhr = beendenFristen();
  try {
    void S().stopCall();
    await uhr.ablauf(7000);
  } finally {
    uhr.zurueck();
  }
  assert.deepEqual(S().aufnahmenFrage, FRAGE_OFFEN);
  await stt[0].liefern("Gesprochen");
  await settle();
  assert.equal(S().aufnahmenFrage, null);
  assert.equal(S().state, "idle");
  assert.deepEqual(nutzerBeitraege(g), ["Gesprochen", "Getippt"]);
});

test("Offener Satz, sein Gespräch wird gelöscht: er kommt nirgends mehr an und hält nichts auf", async () => {
  const { g, stt } = await entsperrtMitOffenemSatz(
    ERKENNUNGSWEGE["freies Gespräch"],
  );
  tauri.handlers.conversation_delete = () => {};
  const uhr = beendenFristen();
  try {
    const geloescht = S().remove(g.id);
    await uhr.ablauf(7000);
    await geloescht;
  } finally {
    uhr.zurueck();
  }
  assert.equal(S().aufnahmenFrage, null);
  assert.equal(await gespraechSichern(), true);
  await stt[0].liefern("Weg");
  assert.deepEqual(nutzerBeitraege(g), []);
  assert.deepEqual(nutzerZeilen(), []);
});

for (const [was, text] of [
  ["Rauschen", ""],
  ["ein Rückmeldelaut", "mhm"],
  ["ein Stoppwort", "Stopp"],
])
  test(`Offener Satz nach dem Entsperren, Text gesendet: ${was} ist kein Beitrag und stört nichts`, async () => {
    const { g, stt } = await entsperrtMitOffenemSatz(
      ERKENNUNGSWEGE["Unterbrechen der Antwort"],
    );
    void S().sendText("Getippt", "selbst");
    await settle();
    const { turn } = g.engine;
    await stt[0].liefern(text);
    assert.equal(g.engine.turn, turn);
    assert.deepEqual(nutzerBeitraege(g), ["Frage", "Getippt"]);
    assert.equal(await gespraechSichern(), true);
  });

for (const [was, tun, erwartet] of [
  [
    "Text gesendet",
    () => void S().sendText("Getippt", "selbst"),
    ["Erst und dann", "Getippt"],
  ],
  [
    "die Zeile geändert und gewechselt",
    async () => {
      globalThis.window.__voiceCallEngine.interrupt();
      await S().editLine(S().lines[0].id, "Von Hand");
      void S().openConversation(`anderes${++lauf}`);
    },
    ["Von Hand", "Erst und dann"],
  ],
  [
    "Gespräch gewechselt",
    () => void S().openConversation(`anderes${++lauf}`),
    ["Erst und dann"],
  ],
])
  test(`Offene Ergänzung nach dem Entsperren, ${was}: sie ersetzt ihren Beitrag, statt ihn zu verdoppeln`, async () => {
    const uhr = beendenFristen();
    const g = await imAnruf();
    await g.anfang("Erst");
    const stt = erkennungen();
    g.ton(700, 0.1, 0.9);
    const ergebnis = S().sichern();
    await uhr.ablauf(7000);
    assert.equal(await ergebnis, false);
    uhr.zurueck();
    S().entsperren();
    await tun();
    await settle();
    await stt.at(-1).liefern("Erst und dann");
    assert.deepEqual(nutzerBeitraege(g), erwartet);
    assert.equal(await gespraechSichern(), true);
  });

test("App-Ende während einer Textantwort: sie bricht sofort ab, auch wenn noch auf einen Text gewartet wird", async () => {
  const g = await gespraech();
  antwortet(g);
  void S().sendText("Frage", "selbst");
  await settle();
  assert.equal(S().textBusy, true);
  const fertig = S().annehmen();
  const uhr = beendenFristen();
  try {
    const ergebnis = S().sichern();
    assert.equal(S().textBusy, false);
    assert.equal(g.engine?.textRun ?? null, null);
    await uhr.ablauf(7000);
    assert.equal(await ergebnis, false);
  } finally {
    fertig();
    uhr.zurueck();
    S().entsperren();
    await settle();
  }
});

test("App-Ende, die KI-Notizen scheitern: der Anruf läuft weiter", async () => {
  const g = await imAnruf();
  await g.sprich("Eins");
  let gut = false;
  nachlaufend({}, async () => gut);
  assert.equal(await sichernVorEnde(), "meetings.enhanced.quitBlocked");
  assert.notEqual(S().state, "idle");
  assert.equal(S().sichert, false);
  await g.sprich("Zwei");
  assert.deepEqual(g.gespeichert(), ["Eins", "Zwei"]);
  gut = true;
  assert.equal(await sichernVorEnde(), null);
  await settle();
  assert.equal(S().state, "idle");
  assert.equal(S().sichert, true, "die Sperre bleibt, bis die App endet");
  sicherungZuruecknehmen();
  assert.equal(S().sichert, false);
});

test("App-Ende, die Datenbank scheitert im Anruf: er läuft weiter, das späte Nachholen gelingt", async () => {
  const g = await imAnruf();
  const db = gestoert("conversation_append_entry");
  await g.sprich("Eins");
  assert.equal(await gespraechSichern(), false);
  assert.notEqual(S().state, "idle");
  db.heil();
  await g.sprich("Zwei");
  assert.deepEqual(g.gespeichert(), ["Eins", "Zwei"]);
  assert.equal(await gespraechSichern(), true);
});

test("Zwei Versuche: der überholte meldet nichts und hebt die Sperre des neuen nicht auf", async () => {
  const g = await imAnruf();
  const stt = erkennungen();
  g.ton(700, 0.1, 0.9);
  const erster = beenden(sichernVorEnde);
  const zweiter = beenden(sichernVorEnde);
  await stt[0].liefern("Eins");
  assert.equal(zweiter.ergebnis, null);
  assert.notEqual(erster.ergebnis, null);
  assert.equal(S().sichert, true);
  assert.deepEqual(g.gespeichert(), ["Eins"]);
});

// Beide Teilnehmer am gemeinsamen Weg. Für die KI-Notizen steht hier ein vorgemerkter Entwurf.
const N = "meetings.enhanced.quitBlocked";
const G = "voiceCall.fehler.beenden_offen";
for (const [notizen, gespraechStand, hinweis] of [
  ["gut", "gut", null],
  ["scheitert", "gut", N],
  ["gut", "scheitert", G],
  ["scheitert", "scheitert", `${N} ${G}`],
  ["hängt", "gut", N],
  ["gut", "hängt", G],
  ["hängt", "hängt", `${N} ${G}`],
])
  test(`App-Ende, beide haben Offenes: KI-Notizen ${notizen}, Gespräch ${gespraechStand}`, async () => {
    const g = await gespraech();
    const db = gestoert("conversation_append_entry");
    void S().sendText("Eins", "selbst");
    await settle();
    db.heil();
    const anhaengen = tauri.handlers.conversation_append_entry;
    let gLoesen;
    if (gespraechStand === "scheitert")
      tauri.handlers.conversation_append_entry = ablehnen("db");
    if (gespraechStand === "hängt")
      tauri.handlers.conversation_append_entry = (args) =>
        new Promise((r) => (gLoesen = () => r(anhaengen(args))));
    let nLoesen;
    const notiz = new Promise((r) => (nLoesen = r));
    let sichern = () => notiz;
    nachlaufend({}, () => sichern());
    const uhr = beendenFristen();
    try {
      const ende = beenden(sichernVorEnde);
      await settle();
      assert.equal(ende.ergebnis, undefined, "wartet auf beide");
      if (gespraechStand === "gut") assert.deepEqual(g.gespeichert(), ["Eins"]);
      if (notizen !== "hängt") nLoesen(notizen === "gut");
      await settle();
      if (gespraechStand === "hängt") await uhr.ablauf(7000);
      if (notizen === "hängt") {
        assert.equal(ende.ergebnis, undefined);
        await uhr.ablauf(8000);
      }
      assert.equal(ende.ergebnis, hinweis);
    } finally {
      uhr.zurueck();
      nLoesen(true);
      sichern = async () => true;
      gLoesen?.();
      tauri.handlers.conversation_append_entry = anhaengen;
      await settle();
    }
    // Danach geht es: das nächste Beenden sichert, was offen blieb.
    assert.equal(await sichernVorEnde(), null);
    assert.deepEqual(g.gespeichert(), ["Eins"]);
  });

/** Jeder Weg, auf dem ein Anruf ohne das Ende der App endet (lva#1376); `bleibt`: das Gespräch wechselt nicht. */
const ABGAENGE = {
  Auflegen: { tun: () => S().stopCall(), bleibt: true },
  "anderes Gespräch": { tun: () => S().openConversation(`anderes${++lauf}`) },
  "neues Gespräch": { tun: () => S().newConversation() },
  "neues Projektgespräch": {
    tun: () => S().newProjectConversation("p1", null),
  },
  "Tastenkürzel ins Hauptgespräch": { tun: () => S().toggleMainCall() },
  Archivieren: { tun: () => S().archive(S().conversationId) },
};
for (const [name, { tun, bleibt }] of Object.entries(ABGAENGE)) {
  const mittenImSatz = async () => {
    const g = await imAnruf();
    const stt = erkennungen();
    g.ton(700, 0.1, 0.9);
    const lauf = { fertig: false };
    void tun().then(() => (lauf.fertig = true));
    assert.equal(stt.length, 1, "erkannt wird sofort");
    await settle();
    assert.equal(lauf.fertig, false);
    assert.equal(S().conversationId, g.id, "noch im alten Gespräch");
    return { g, stt, lauf };
  };
  const gewechselt = async (g, lauf) => {
    await settle();
    assert.equal(lauf.fertig, true);
    assert.equal(S().sichert, false);
    assert.equal(S().conversationId === g.id, !!bleibt);
    assert.deepEqual(g.zeilen(), bleibt ? g.gespeichert() : []);
    assert.equal(g.anfragen.length, 0, "keine neue Antwort");
    await S().stopCall();
    assert.equal(S().state, "idle");
  };
  test(`${name} mitten im Satz: der Beitrag steht genau einmal im alten Gespräch, ohne Antwort`, async () => {
    const { g, stt, lauf } = await mittenImSatz();
    await stt[0].liefern("Noch schnell");
    assert.deepEqual(g.gespeichert(), ["Noch schnell"]);
    await gewechselt(g, lauf);
  });
  test(`${name}, die Erkennung scheitert: „Zurück“ lässt den Anruf laufen, Verwerfen führt zu Ende`, async () => {
    const { g, stt, lauf } = await mittenImSatz();
    await stt[0].scheitern();
    assert.deepEqual(S().aufnahmenFrage, { anzahl: 1, laeuft: false });
    assert.equal(lauf.fertig, false);
    klick("aufnahmenZurueck");
    await settle();
    assert.equal(lauf.fertig, true);
    assert.equal(S().conversationId, g.id);
    assert.equal(S().state, "listening");
    assert.equal(S().switching, false);
    assert.equal(S().sichert, false);
    assert.equal(S().aufnahmenFrage, null);
    // Das Mikrofon ist wieder offen.
    g.ton(2000, 0, 0.01);
    g.ton(700, 0.1, 0.9);
    assert.equal(S().state, "hearing");
    const zweiter = { fertig: false };
    void tun().then(() => (zweiter.fertig = true));
    await settle();
    await stt.at(-1).liefern("Danach");
    assert.equal(S().aufnahmenFrage.anzahl, 1);
    klick("aufnahmenVerwerfen");
    assert.deepEqual(g.gespeichert(), ["Danach"]);
    await gewechselt(g, zweiter);
  });
  test(`${name}, die Erkennung antwortet nicht: nach der Frist fragt die App, erneut erkannt steht der Beitrag einmal da`, async () => {
    const uhr = beendenFristen();
    try {
      const { g, stt, lauf } = await mittenImSatz();
      await uhr.ablauf(7000);
      assert.deepEqual(S().aufnahmenFrage, { anzahl: 1, laeuft: false });
      await stt[0].liefern("Zu spät");
      assert.deepEqual(g.gespeichert(), []);
      void klick("aufnahmenErkennen");
      await stt[1].liefern("Doch noch");
      assert.deepEqual(g.gespeichert(), ["Doch noch"]);
      await gewechselt(g, lauf);
    } finally {
      uhr.zurueck();
    }
  });
}

for (const [name, { tun, bleibt }] of Object.entries(ABGAENGE)) {
  /** Ein Beitrag im Anruf ist nicht gespeichert, dann der Abgang. */
  const ungespeichert = async () => {
    const g = await imAnruf();
    const db = gestoert("conversation_append_entry");
    await g.sprich("Eins");
    g.anfragen.length = 0;
    const weg = { fertig: false };
    const los = () =>
      void ((weg.fertig = false), tun().then(() => (weg.fertig = true)));
    los();
    await settle();
    assert.deepEqual(S().speichernFrage, { laeuft: false, aufgelegt: false });
    assert.equal(weg.fertig, false);
    assert.notEqual(S().state, "idle");
    return { g, db, weg, los };
  };
  const beendet = async (g, weg) => {
    await settle();
    assert.equal(weg.fertig, true);
    assert.equal(S().speichernFrage, null);
    assert.equal(S().sichert, false);
    assert.equal(S().conversationId === g.id, !!bleibt);
    assert.equal(g.anfragen.length, 0, "keine neue Antwort");
    await S().stopCall();
  };
  test(`${name}, die Datenbank ist gestört: „Zurück“ lässt den Anruf laufen, der erneute Versuch führt zu Ende`, async () => {
    const { g, db, weg, los } = await ungespeichert();
    klick("speichernZurueck");
    await settle();
    assert.equal(weg.fertig, true);
    assert.equal(S().conversationId, g.id);
    assert.equal(S().state, "listening");
    assert.equal(S().sichert, false);
    assert.equal(S().switching, false);
    assert.equal(S().speichernFrage, null);
    los();
    await settle();
    await klick("speichernErneut");
    assert.deepEqual(S().speichernFrage, { laeuft: false, aufgelegt: false });
    db.heil();
    await klick("speichernErneut");
    assert.deepEqual(g.gespeichert(), ["Eins"]);
    await beendet(g, weg);
  });
  test(`${name}, die Datenbank ist gestört: ausdrücklich ohne Sichern endet der Anruf, der Beitrag bleibt vorgemerkt`, async () => {
    const { g, db, weg } = await ungespeichert();
    klick("speichernTrotzdem");
    await beendet(g, weg);
    db.heil();
    assert.equal(await gespraechSichern(), true);
    assert.deepEqual(g.gespeichert(), ["Eins"]);
  });
}

test("Auflegen, nur ein anderes Gespräch hat Offenes: dafür fragt die App nicht", async () => {
  const g = await gespraech();
  const db = gestoert("conversation_append_entry");
  await S().sendText("Alt", "selbst");
  await settle();
  await S().openConversation(`anderes${++lauf}`);
  await S().startCall();
  await S().stopCall();
  assert.equal(S().state, "idle");
  assert.equal(S().speichernFrage, null);
  db.heil();
  assert.equal(await gespraechSichern(), true);
  assert.deepEqual(g.gespeichert(), ["Alt"]);
});

test("Verlassen der Seite, die Datenbank ist gestört: aufgelegt wird, der neue Versuch steht danach offen", async () => {
  const g = await imAnruf();
  const db = gestoert("conversation_append_entry");
  await g.sprich("Eins");
  await S().leave();
  assert.equal(S().state, "idle");
  assert.deepEqual(S().speichernFrage, { laeuft: false, aufgelegt: true });
  db.heil();
  await klick("speichernErneut");
  assert.equal(S().speichernFrage, null);
  assert.deepEqual(g.gespeichert(), ["Eins"]);
});

/** Hält das Schließen der Tonausgabe an, bis `zu()`. */
function abbauHaelt(g) {
  let zu;
  g.engine.ctx.close = () => new Promise((r) => (zu = r));
  return async () => {
    zu();
    await settle();
  };
}
for (const [name, { tun, bleibt }] of Object.entries(ABGAENGE))
  test(`${name}, der Abbau des Anrufs dauert: bis dahin bleibt gesperrt, ein Text löst keine Antwort aus`, async () => {
    const g = await imAnruf();
    const zu = abbauHaelt(g);
    let fertig = false;
    void tun().then(() => (fertig = true));
    await settle();
    assert.equal(S().sichert, true);
    assert.equal(fertig, false);
    void S().sendText("Dazwischen", "selbst");
    await S().openConversation("überholt");
    await settle();
    assert.equal(S().conversationId, g.id);
    await zu();
    assert.equal(fertig, true);
    assert.equal(S().sichert, false);
    assert.equal(S().conversationId === g.id, !!bleibt);
    assert.equal(g.anfragen.length, 0);
    assert.deepEqual(g.gespeichert(), ["Dazwischen"]);
    await S().stopCall();
  });

/** Ein Text ist abgeschickt, der Assistent lädt noch. */
async function wartenderText(weiter) {
  const g = await imAnruf();
  let geladen;
  const echt = useAssistentStore.getState().bereit;
  useAssistentStore.setState({
    bereit: () => new Promise((r) => (geladen = r)),
  });
  const uhr = beendenFristen();
  try {
    void S().sendText("Angenommen", "selbst");
    let fertig = false;
    void S()
      .stopCall()
      .then(() => (fertig = true));
    await settle();
    assert.equal(fertig, false, "gewartet wird auch auf den Text");
    await weiter(geladen, uhr);
    assert.equal(fertig, true);
    assert.equal(S().state, "idle");
    assert.deepEqual(g.zeilen(), ["Angenommen"]);
    assert.deepEqual(g.gespeichert(), ["Angenommen"]);
    assert.equal(g.anfragen.length, 0, "keine neue Antwort");
  } finally {
    uhr.zurueck();
    useAssistentStore.setState({ bereit: echt });
  }
}
test("Auflegen, während ein Text noch auf den Assistenten wartet: er wird gespeichert, ohne Antwort", () =>
  wartenderText(async (geladen) => {
    geladen();
    await settle();
  }));
test("Auflegen, der Assistent lädt zu lange: die App fragt, auch nach dem Auflegen löst der Text keine Antwort aus", () =>
  wartenderText(async (geladen, uhr) => {
    await uhr.ablauf(7000);
    assert.deepEqual(S().speichernFrage, { laeuft: false, aufgelegt: false });
    klick("speichernTrotzdem");
    await settle();
    geladen();
    await settle();
  }));

test("Frage im Projekt während eines Anrufs: das Auflegen wartet nicht auf die Frage, die es selbst auslöst", async () => {
  await imAnruf();
  const fertig = S().annehmen();
  let neu;
  void S()
    .newProjectConversation("p1", null)
    .then((r) => (neu = r));
  await settle(60);
  assert.ok(neu);
  assert.equal(S().conversationId, neu.id);
  fertig();
});

test("Löschen, das Ende der App übernimmt: das Gespräch bleibt mit allem, was offen ist", async () => {
  const g = await imAnruf();
  const stt = erkennungen();
  store.setState({ mainConversationId: g.id });
  g.ton(700, 0.1, 0.9);
  void S().remove(g.id);
  const ende = beenden();
  await stt[0].scheitern();
  assert.equal(ende.ergebnis, false);
  assert.equal(S().conversationId, g.id);
  assert.equal(S().mainConversationId, g.id);
  assert.equal(S().aufnahmenFrage.anzahl, 1);
  assert.deepEqual(
    tauri.calls.filter((c) => c.cmd === "conversation_delete"),
    [],
  );
  store.setState({ mainConversationId: null });
  klick("aufnahmenVerwerfen");
  await S().stopCall();
});

for (const [name, laeuftWieder] of [
  ["angehaltene Antwort", false],
  ["Antwort, die nach der Haltefrist weiterläuft", true],
])
  test(`Auflegen beim Unterbrechen (${name}): es ist sofort still und bleibt es, solange die Erkennung läuft`, async () => {
    const frist = TUNING.holdSttMaxMs;
    try {
      if (laeuftWieder) TUNING.holdSttMaxMs = 5;
      const g = await imAnruf();
      antwortet(g);
      await g.sprich("Frage");
      const stt = erkennungen();
      g.ton(700, 0.1, 0.9);
      g.ton(2500, 0, 0.01);
      await settle();
      const { player } = g.engine;
      assert.equal(player.active, true);
      assert.equal(player.paused, !laeuftWieder);
      let weiter = 0;
      player.resume = () => void weiter++;
      void S().stopCall();
      assert.equal(player.active, false);
      await stt[0].liefern("mhm");
      assert.equal(weiter, 0, "auch ein Rückmeldelaut setzt nichts fort");
      assert.equal(S().state, "idle");
      assert.equal(player.active, false);
    } finally {
      TUNING.holdSttMaxMs = frist;
    }
  });

/** Der Anruf startet noch: der Audiokontext ist angelegt, sein Start hängt; auch das Schließen hängt bis `zu()`. */
async function imStart() {
  const g = await gespraech();
  antwortet(g);
  const echt = globalThis.AudioContext;
  let zu;
  let angelegt = false;
  const geschlossen = new Promise((r) => (zu = r));
  globalThis.AudioContext = class extends echt {
    resume() {
      angelegt = true;
      return new Promise(() => {});
    }
    close() {
      return geschlossen;
    }
  };
  void S().startCall();
  await settle();
  globalThis.AudioContext = echt;
  assert.equal(angelegt, true);
  assert.equal(S().state, "starting");
  return { g, zu: async () => (zu(), await settle()) };
}
for (const [name, { tun, bleibt }] of Object.entries(ABGAENGE))
  test(`${name}, während der Anruf startet: gesperrt bis zum Abbau, ein wartender Text wird ohne Antwort gespeichert`, async () => {
    const { g, zu } = await imStart();
    let geladen;
    const echt = useAssistentStore.getState().bereit;
    useAssistentStore.setState({
      bereit: () => new Promise((r) => (geladen = r)),
    });
    try {
      void S().sendText("Angenommen", "selbst");
      let fertig = false;
      void tun().then(() => (fertig = true));
      assert.equal(S().sichert, true);
      geladen();
      await settle();
      useAssistentStore.setState({ bereit: echt });
      void S().openConversation("überholt");
      void S().newConversation();
      await settle();
      assert.equal(fertig, false);
      assert.equal(S().conversationId, g.id, "kein Wechsel vor dem Abbau");
      await zu();
      assert.equal(fertig, true);
      assert.equal(S().sichert, false);
      assert.equal(S().conversationId === g.id, !!bleibt);
      assert.notEqual(S().conversationId, "überholt");
      assert.deepEqual(g.gespeichert(), ["Angenommen"]);
      assert.equal(g.anfragen.length, 0, "keine Antwort");
    } finally {
      useAssistentStore.setState({ bereit: echt });
      await S().stopCall();
    }
  });

test("Auflegen, während der Anruf startet, der Assistent lädt zu lange: der Text löst auch danach keine Antwort aus", async () => {
  const { g, zu } = await imStart();
  let geladen;
  const echt = useAssistentStore.getState().bereit;
  useAssistentStore.setState({
    bereit: () => new Promise((r) => (geladen = r)),
  });
  const uhr = beendenFristen();
  try {
    void S().sendText("Angenommen", "selbst");
    void S().stopCall();
    await zu();
    assert.equal(S().sichert, true, "gewartet wird auf den Text");
    await uhr.ablauf(7000);
    assert.equal(S().sichert, false);
    geladen();
    await settle();
    assert.deepEqual(g.gespeichert(), ["Angenommen"]);
    assert.equal(g.anfragen.length, 0);
  } finally {
    uhr.zurueck();
    useAssistentStore.setState({ bereit: echt });
  }
});

/** Im Gespräch A ist eine Aufnahme nicht erkannt und bleibt offen; jetzt läuft ein Anruf in B. */
async function offenInAnderem() {
  const a = await imAnruf();
  await a.sprich(ablehnen("stt"));
  void S().leave();
  await settle();
  klick("aufnahmenZurueck");
  const b = `b${++lauf}`;
  await S().openConversation(b);
  await S().startCall();
  // Der Versatz nach dem Neustart ist lva#1354.
  a.engine.firstFrame = a.engine.frameIndex;
  a.ton(1000, 0, 0.01);
  assert.equal(S().conversationId, b);
  return { a, b };
}
test("Auflegen, nur in einem anderen Gespräch ist eine Aufnahme offen: keine Frage, sie bleibt, das App-Ende wartet auf sie", async () => {
  const { a } = await offenInAnderem();
  await S().stopCall();
  assert.equal(S().state, "idle");
  assert.equal(S().aufnahmenFrage, null);
  assert.equal(await gespraechSichern(), false);
  assert.deepEqual(S().aufnahmenFrage, { anzahl: 1, laeuft: false });
  tauri.handlers.voice_call_transcribe = () => "Aus dem ersten Gespräch";
  await klick("aufnahmenErkennen");
  await settle();
  assert.deepEqual(a.gespeichert(), ["Aus dem ersten Gespräch"]);
  assert.equal(await gespraechSichern(), true);
});

for (const [name, tun] of [
  ["Verwerfen", () => klick("aufnahmenVerwerfen")],
  ["Erneut erkennen", () => klick("aufnahmenErkennen")],
])
  test(`Auflegen, in zwei Gesprächen sind Aufnahmen offen: „${name}“ betrifft nur das eigene`, async () => {
    const { a } = await offenInAnderem();
    await a.sprich(ablehnen("stt"));
    void S().stopCall();
    await settle();
    assert.deepEqual(S().aufnahmenFrage, { anzahl: 1, laeuft: false });
    tauri.handlers.voice_call_transcribe = () => "Aus dem zweiten Gespräch";
    await tun();
    await settle();
    assert.equal(S().state, "idle");
    assert.equal(S().aufnahmenFrage, null);
    assert.deepEqual(a.gespeichert(), []);
    assert.equal(await gespraechSichern(), false);
    assert.equal(S().aufnahmenFrage.anzahl, 1);
  });

/** Aus A ist eine Aufnahme offen, beim Auflegen von B fragt die App nach dem letzten Satz; `nr` ist diese Frage. */
async function frageNachB(tun) {
  const uhr = beendenFristen();
  try {
    const { a, b } = await offenInAnderem();
    const stt = erkennungen();
    a.ton(700, 0.1, 0.9);
    // Ein App-Ende lief ab, danach Esc: der Satz aus B ist überholt, seine Erkennung läuft weiter.
    const ende = S().sichern();
    await uhr.ablauf(7000);
    assert.equal(await ende, false);
    S().entsperren();
    assert.equal(S().aufnahmenFrage.anzahl, 2);
    klick("aufnahmenZurueck");
    a.engine.interrupt();
    void S().stopCall();
    await settle();
    await uhr.ablauf(7000);
    assert.deepEqual(S().aufnahmenFrage, FRAGE_OFFEN);
    await tun({ a, b, stt, nr: S().frageNr });
  } finally {
    uhr.zurueck();
    allesVerwerfen();
  }
}
/** Die Aufnahme aus A steht beim App-Ende noch zur Klärung und kommt danach genau einmal an. */
async function aNochOffen(a) {
  assert.equal(await gespraechSichern(), false);
  assert.deepEqual(S().aufnahmenFrage, FRAGE_OFFEN);
  tauri.handlers.voice_call_transcribe = () => "Aus dem ersten Gespräch";
  await klick("aufnahmenErkennen");
  await settle();
  assert.deepEqual(a.gespeichert(), ["Aus dem ersten Gespräch"]);
  assert.equal(await gespraechSichern(), true);
}
for (const antwort of [
  "aufnahmenVerwerfen",
  "aufnahmenErkennen",
  "aufnahmenZurueck",
]) {
  test(`Auflegen, der letzte Satz kommt an, dann erst der Klick (${antwort}): er zählt nicht mehr, das andere Gespräch bleibt offen`, () =>
    frageNachB(async ({ a, b, stt, nr }) => {
      await stt[0].liefern("Letzter Satz");
      assert.equal(S().aufnahmenFrage, null);
      await klick(antwort, nr);
      await settle();
      assert.equal(S().state, "idle");
      assert.equal(stt.length, 1);
      assert.deepEqual(a.gespeichert(b), ["Letzter Satz"]);
      await aNochOffen(a);
    }));
  test(`Der Klick auf eine frühere Frage (${antwort}) beantwortet die neue nicht`, () =>
    frageNachB(async ({ a, stt, nr }) => {
      await stt[0].liefern("Letzter Satz");
      assert.equal(await gespraechSichern(), false);
      assert.deepEqual(S().aufnahmenFrage, FRAGE_OFFEN);
      await klick(antwort, nr);
      assert.deepEqual(S().aufnahmenFrage, FRAGE_OFFEN);
      assert.equal(stt.length, 1);
      await aNochOffen(a);
    }));
}
test("Auflegen, erst der Klick auf „Verwerfen“, dann kommt der letzte Satz: verworfen bleibt verworfen, das andere Gespräch bleibt offen", () =>
  frageNachB(async ({ a, b, stt, nr }) => {
    klick("aufnahmenVerwerfen", nr);
    await stt[0].liefern("Letzter Satz");
    assert.equal(S().state, "idle");
    assert.deepEqual(a.gespeichert(b), []);
    await aNochOffen(a);
  }));
test("„Erneut erkennen“ läuft, „Zurück“, die App fragt neu: kommt das Ergebnis, schließt sich auch die neue Frage", async () => {
  const g = await imAnruf();
  await g.sprich(ablehnen("stt"));
  assert.equal(await gespraechSichern(), false);
  const stt = erkennungen();
  void klick("aufnahmenErkennen");
  klick("aufnahmenZurueck");
  assert.equal(await gespraechSichern(), false);
  assert.deepEqual(S().aufnahmenFrage, FRAGE_OFFEN);
  await stt[0].liefern("Doch noch");
  assert.equal(S().aufnahmenFrage, null);
  assert.deepEqual(g.gespeichert(), ["Doch noch"]);
  await S().stopCall();
});
for (const antwort of ["speichernTrotzdem", "speichernZurueck"])
  test(`Nicht gespeichert, der Klick auf eine frühere Frage (${antwort}) beantwortet die neue nicht`, async () => {
    const g = await imAnruf();
    const db = gestoert("conversation_append_entry");
    await g.sprich("Eins");
    void S().stopCall();
    await settle();
    const nr = S().frageNr;
    klick("speichernZurueck");
    await settle();
    assert.equal(S().state, "listening");
    void S().stopCall();
    await settle();
    const offen = { laeuft: false, aufgelegt: false };
    assert.deepEqual(S().speichernFrage, offen);
    klick(antwort, nr);
    await settle();
    assert.deepEqual(S().speichernFrage, offen);
    db.heil();
    await klick("speichernErneut");
    await settle();
    assert.equal(S().state, "idle");
    assert.deepEqual(g.gespeichert(), ["Eins"]);
  });

test("Verlassen der Seite, die Erkennung antwortet nicht: aufgelegt wird, gefragt wird danach", async () => {
  const uhr = beendenFristen();
  try {
    const g = await imAnruf();
    erkennungen();
    g.ton(700, 0.1, 0.9);
    void S().leave();
    await settle();
    await uhr.ablauf(7000);
    assert.equal(S().state, "idle");
    assert.equal(S().active, false);
    assert.deepEqual(S().aufnahmenFrage, { anzahl: 1, laeuft: false });
  } finally {
    uhr.zurueck();
  }
});

test("Löschen des offenen Gesprächs fragt nicht nach seinem Ton, erst wenn das Löschen scheitert", async () => {
  for (const scheitert of [false, true]) {
    const g = await imAnruf();
    await g.sprich(ablehnen("stt"));
    tauri.handlers.conversation_delete = scheitert
      ? ablehnen("db")
      : () => null;
    await S().remove(g.id);
    assert.equal(S().state, "idle");
    assert.notEqual(S().conversationId, g.id);
    assert.equal(S().aufnahmenFrage?.anzahl, scheitert ? 1 : undefined);
    assert.equal(await gespraechSichern(), !scheitert);
  }
});

test("App-Ende, während beim Auflegen gefragt wird: das App-Ende übernimmt, der Anruf läuft weiter", async () => {
  const g = await imAnruf();
  await g.sprich(ablehnen("stt"));
  let fertig = false;
  void S()
    .stopCall()
    .then(() => (fertig = true));
  await settle();
  assert.equal(S().aufnahmenFrage.anzahl, 1);
  assert.equal(await gespraechSichern(), false);
  await settle();
  assert.equal(fertig, true);
  assert.equal(S().state, "listening");
  assert.equal(S().sichert, false);
  assert.equal(S().aufnahmenFrage.anzahl, 1, "gefragt wird weiter");
  klick("aufnahmenVerwerfen");
  await S().stopCall();
  assert.equal(S().state, "idle");
});

// Die Meldungen (sonner) schließen mit dem nächsten Bild.
globalThis.requestAnimationFrame ??= (fn) => setTimeout(fn);
/** Die Oberfläche hört auf den Kern: `fragen`, `haelt` und `frei` sind seine Ereignisse. */
function kern(t) {
  const vorher = [...tauri.listeners];
  const abbauen = installQuitGuard();
  const [fragen, haelt, frei] = tauri.listeners
    .slice(-3)
    .map((fn) => (nummer) => void fn({ payload: nummer }));
  tauri.listeners = vorher;
  t.after(abbauen);
  const gesendet = (name) => () =>
    tauri.calls.filter((c) => c.cmd === `emit:${name}`).map((c) => c.args);
  return {
    fragen,
    haelt,
    frei,
    antworten: gesendet("app-quit-ready"),
    entwertet: gesendet("app-quit-invalidated"),
  };
}

test("Der Kern fragt: genau eine Antwort, mit der Nummer der Frage und erst nach beiden Teilnehmern", async (t) => {
  await gespraech();
  const { fragen, frei, antworten } = kern(t);
  let nLoesen;
  const notiz = new Promise((r) => (nLoesen = r));
  nachlaufend({}, () => notiz);
  fragen(4);
  await settle();
  assert.deepEqual(antworten(), []);
  nLoesen(true);
  await settle();
  assert.deepEqual(antworten(), [{ nummer: 4, gesichert: true }]);
  // Bis der Kern den Versuch beendet, bleibt alles gesperrt; eine fremde Nummer ändert nichts.
  frei(3);
  assert.equal(S().sichert, true);
  frei(4);
  assert.equal(S().sichert, false);
  tauri.handlers.conversation_append_entry = ablehnen("db");
  await S().sendText("Eins", "selbst");
  await settle();
  fragen(5);
  await settle();
  assert.deepEqual(antworten().at(-1), { nummer: 5, gesichert: false });
  assert.equal(antworten().length, 2);
});

test("Der Kern nimmt den Versuch zurück, während gesichert wird: keine Antwort mehr, der Anruf läuft weiter", async (t) => {
  await imAnruf();
  const { fragen, frei, antworten } = kern(t);
  let nLoesen;
  const notiz = new Promise((r) => (nLoesen = r));
  nachlaufend({}, () => notiz);
  fragen(1);
  await settle();
  frei(1);
  nLoesen(true);
  await settle();
  assert.deepEqual(antworten(), []);
  assert.equal(S().sichert, false);
  assert.equal(S().state, "listening");
});

test("Der Kern hält: die Sperre ist weg, ein neuer Beitrag entwertet „Ohne Sichern beenden“", async (t) => {
  await gespraech();
  const { fragen, haelt, entwertet } = kern(t);
  tauri.handlers.conversation_append_entry = ablehnen("db");
  await S().sendText("Eins", "selbst");
  await settle();
  fragen(1);
  await settle();
  assert.equal(S().sichert, true);
  haelt(1);
  assert.equal(S().sichert, false);
  await settle();
  assert.deepEqual(entwertet(), []);
  await S().sendText("Zwei", "selbst");
  await settle();
  assert.deepEqual(entwertet(), [{ nummer: 1 }]);
});

test("Der Kern hält: ein abgeschickter Text, der noch auf den Assistenten wartet, entwertet den Verzicht sofort", async (t) => {
  await gespraech();
  const { fragen, haelt, entwertet } = kern(t);
  tauri.handlers.conversation_append_entry = ablehnen("db");
  await S().sendText("Eins", "selbst");
  await settle();
  fragen(1);
  await settle();
  haelt(1);
  let geladen;
  const echt = useAssistentStore.getState().bereit;
  useAssistentStore.setState({
    bereit: () => new Promise((r) => (geladen = r)),
  });
  try {
    void S().sendText("Zwei", "selbst");
    assert.deepEqual(entwertet(), [{ nummer: 1 }]);
  } finally {
    useAssistentStore.setState({ bereit: echt });
    geladen();
    await settle();
  }
});

test("Die Freigabe des Kerns geht verloren: die Nachfrage hebt die Sperre auf, vorher nicht", async (t) => {
  await gespraech();
  const { fragen } = kern(t);
  let laufend = 1;
  tauri.handlers.quit_attempt = () => laufend;
  fragen(1);
  await settle(2300);
  assert.equal(S().sichert, true);
  laufend = null;
  await settle(2100);
  assert.equal(S().sichert, false);
});

test("Speichern scheitert: der Beitrag bleibt offen und wird beim nächsten nachgeholt", async () => {
  const g = await gespraech();
  const anhaengen = tauri.handlers.conversation_append_entry;
  tauri.handlers.conversation_append_entry = ablehnen("db");
  await S().sendText("Eins", "selbst");
  await settle();
  assert.deepEqual(g.gespeichert(), []);
  tauri.handlers.conversation_append_entry = anhaengen;
  await S().sendText("Zwei", "selbst");
  await settle();
  assert.deepEqual(g.gespeichert(), ["Eins", "Zwei"]);
});

// Zusammenspiel mit lva#1324: die Netz-Stimme ist im Projekt gesperrt, die Antwort steht nur als Text da.
test("Netz-Stimme gesperrt: Frage und Antwort stehen je einmal im Gespräch, das App-Ende geht", async () => {
  const g = await imAnruf();
  g.antwort = ({ requestId }) => {
    ereignis({ request_id: requestId, kind: "sentence", text: "Ganz." });
    ereignis({ request_id: requestId, kind: "done" });
    return "Ganz.";
  };
  tauri.handlers.voice_call_synthesize = ablehnen(
    "projekt.klasse_ziel: Stimme",
  );
  await g.sprich("Frage");
  await settle(100);
  const { entries } = tauri.handlers.conversation_get({ id: g.id });
  assert.deepEqual(
    entries.map((e) => e.role),
    ["user", "assistant"],
  );
  assert.equal(await gespraechSichern(), true);
});
test("Netz-Stimme gesperrt erst während des App-Endes: keine Antwort mehr, die Frage bleibt einmal gespeichert", async () => {
  const g = await imAnruf();
  antwortet(g);
  let sperren;
  tauri.handlers.voice_call_synthesize = () =>
    new Promise(
      (_, nein) => (sperren = () => nein("projekt.klasse_ziel: Stimme")),
    );
  await g.sprich("Frage");
  await settle(100);
  assert.ok(sperren, "die Stimme rechnet");
  const ende = S().sichern();
  sperren();
  assert.equal(await ende, true);
  await settle(100);
  const { entries } = tauri.handlers.conversation_get({ id: g.id });
  assert.deepEqual(
    entries.map((e) => [e.role, e.text]),
    [["user", "Frage"]],
  );
  S().entsperren();
  await S().stopCall();
});
