import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { test, expect, type Page } from "@playwright/test";
import { installLibraryTranscriptionMock } from "./libraryTranscriptionMock";

// lva#943: Dialog „Aussprache“ (Lexikon je Buch und global). Nur erfundene Inhalte.
const TEXT =
  "Fiktivia arbeitet bei GE an einem Workflow. Das Meeting mit Microsoft beginnt um 9 Uhr.";
const SHOTS = process.env.LEXIKON_SHOTS === "1";
const SHOT_DIR = process.env.LV_SHOT_DIR ?? "docs/vorschau/aussprache-lexikon";
type Theme = "light" | "dark";
type Lex = {
  sitzungen: number[];
  kontexte: { buch_id: string | null; seite_id: string | null }[];
  eingang: string[];
  wartend: string[];
  abgelehnt: { buch_id: string | null; seite_id: string | null }[];
  startKontext: ({ buch_id: string | null; seite_id: string | null } | null)[];
  gespeichert: { ziel: string; eintraege: unknown[] }[];
  vorschlagTexte: number[];
};

async function bruecke(page: Page, theme: Theme = "light") {
  await installLibraryTranscriptionMock(page);
  page.on("pageerror", (error) => {
    throw error;
  });
  await page.emulateMedia({ colorScheme: theme });
  await page.addInitScript(
    ({ theme }) => {
      const callbacks = new Map<number, unknown>();
      let callback = 0;
      const calls: string[] = [];
      const kontexte: unknown[] = [];
      const sitzungen: number[] = [];
      let sitzung = 0;
      // Künstliche Wartezeit (ms) für Vorschläge und Speichern, je Test setzbar.
      const verzoegerung = { vorschlaege: 0, speichern: 0 };
      // true: lexikon_kontext schlägt fehl (Kontext lässt sich nicht einstellen).
      // haengt: lexikon_kontext antwortet nie. erstes: nur der erste Aufruf mit Buch schlaegt fehl.
      // rueckfallVerz: Antwortzeit (ms) des globalen Rueckfalls (buch_id und seite_id null).
      // zweiteSeite: pages_list/library_list kennen zusaetzlich Seite p2 (zweite Fassung von Buch b1).
      const stoerung = {
        kontext: false,
        haengt: false,
        erstes: false,
        rueckfallVerz: 0,
        // Antwortzeit (ms) je seite_id fuer Kontext-Aufrufe mit Buch.
        seiteVerz: {} as Record<string, number>,
        // Antwortzeit (ms) von library_list (Buchbezug der Seite steht noch aus).
        bibliothekVerz: 0,
        zweiteSeite: false,
        // Diese Kontexte erst durch kontextFreigeben abschließen.
        kontextHalten: [] as string[],
      };
      let kontextAufrufe = 0;
      let kern = { sitzung: 0, epoche: 0 };
      const wartend: string[] = [];
      const freigaben = new Map<string, (() => void)[]>();
      const kontextFreigeben = (key: string) => {
        stoerung.kontextHalten = stoerung.kontextHalten.filter((k) => k !== key);
        for (const freigeben of freigaben.get(key) ?? []) freigeben();
        freigaben.delete(key);
      };
      const abgelehnt: unknown[] = [];
      const startKontext: unknown[] = [];
      let erstesGescheitert = false;
      const eingang: string[] = [];
      const gespeichert: unknown[] = [];
      const vorschlagTexte: number[] = [];
      const lexika: Record<string, unknown[]> = {
        "buch:b1": [
          { wort: "Microsoft", aussprache: "Maikrosoft", gross_klein: false },
        ],
        global: [
          { wort: "Meeting", aussprache: "Mieting", gross_klein: false },
          { wort: "Team", aussprache: "Tiem", gross_klein: false },
        ],
      };
      // 0,05 s Stille, 8 kHz, 8 Bit: ein gültiges WAV für die Probe.
      const n = 400;
      const wav = new Uint8Array(44 + n);
      const dv = new DataView(wav.buffer);
      const str = (o: number, s: string) =>
        [...s].forEach((c, i) => dv.setUint8(o + i, c.charCodeAt(0)));
      str(0, "RIFF");
      dv.setUint32(4, 36 + n, true);
      str(8, "WAVEfmt ");
      dv.setUint32(16, 16, true);
      dv.setUint16(20, 1, true);
      dv.setUint16(22, 1, true);
      dv.setUint32(24, 8000, true);
      dv.setUint32(28, 8000, true);
      dv.setUint16(32, 1, true);
      dv.setUint16(34, 8, true);
      str(36, "data");
      dv.setUint32(40, n, true);
      wav.fill(128, 44);
      const buch = {
        id: "b1",
        title: "Fiktivas Idee",
        subtitle: null,
        authors: ["Fiktiva Muster"],
        language: "de",
        isbn: null,
        publisher: null,
        publish_date: null,
        pages: null,
        description: null,
        metadata_source: "manual",
        cover_source: "generated",
        text: { page_id: "p1", origin: "document", source_name: null },
        audio: null,
        added_ms: 0,
        finished: false,
        cover_path: null,
        audio_path: null,
        schema: 2,
        editions: [],
        edition_tombstones: [],
        alignments: [],
        aussprache_lexikon: [],
        audio_paths: [],
      };
      Object.assign(window, {
        __lexikon: {
          sitzungen,
          kontexte,
          wartend,
          kontextFreigeben,
          abgelehnt,
          startKontext,
          eingang,
          gespeichert,
          vorschlagTexte,
          lexika,
          verzoegerung,
          stoerung,
          calls,
        },
      });
      const settings = {
        onboarding_completed: true,
        app_language: "de",
        theme,
        show_whats_new_on_update: false,
        debug_mode: false,
        selected_model: "",
        bindings: {
          transcribe: {
            id: "transcribe",
            name: "Diktat",
            description: "",
            current_binding: "Ctrl+Space",
            default_binding: "Ctrl+Space",
          },
        },
        post_process_providers: [],
        post_process_prompts: [],
        custom_words: [],
        post_process_models: {},
        post_process_api_keys: {},
        push_to_talk: true,
        tts_voice: null,
        tts_engine: "piper",
        tts_piper_voice: null,
        tts_script_check: true,
      };
      Object.assign(window, {
        __TAURI_OS_PLUGIN_INTERNALS__: {
          platform: "windows",
          os_type: "windows",
          family: "windows",
          arch: "x86_64",
          version: "10.0.26200",
          eol: "\r\n",
        },
        __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
        __TAURI_INTERNALS__: {
          metadata: {
            currentWindow: { label: "main" },
            currentWebview: { label: "main" },
          },
          transformCallback: (fn: unknown) => {
            callbacks.set(++callback, fn);
            return callback;
          },
          unregisterCallback: (id: number) => callbacks.delete(id),
          convertFileSrc: (path: string) => path,
          invoke: async (cmd: string, args?: Record<string, unknown>) => {
            if (cmd.startsWith("library_transcription_"))
              return (window as any).__libraryTranscriptionMock(cmd, args);
            calls.push(cmd);
            if (cmd.startsWith("tts_speak"))
              startKontext.push(kontexte.at(-1) ?? null);
            switch (cmd) {
              case "lexikon_sitzung":
                return ++sitzung;
              case "lexikon_kontext":
                kontextAufrufe += 1;
                {
                  const k0 = args?.kontext as {
                    buch_id: string | null;
                    seite_id: string | null;
                  };
                  eingang.push(`${k0.buch_id}|${k0.seite_id}`);
                }
                if (stoerung.haengt) return new Promise(() => {});
                if (stoerung.kontext) throw "kontext_gestoert";
                if (
                  stoerung.erstes &&
                  (args?.kontext as { buch_id: string | null }).buch_id &&
                  !erstesGescheitert
                ) {
                  erstesGescheitert = true;
                  throw "kontext_gestoert";
                }
                {
                  const k = args?.kontext as {
                    buch_id: string | null;
                    seite_id: string | null;
                  };
                  const key = `${k.buch_id}|${k.seite_id}`;
                  if (stoerung.kontextHalten.includes(key)) {
                    await new Promise<void>((resolve) => {
                      const offen = freigaben.get(key) ?? [];
                      offen.push(resolve);
                      freigaben.set(key, offen);
                      wartend.push(key);
                    });
                  }
                  if (!k.buch_id && !k.seite_id && stoerung.rueckfallVerz)
                    await new Promise((r) =>
                      setTimeout(r, stoerung.rueckfallVerz),
                    );
                  const sv = k.seite_id ? stoerung.seiteVerz[k.seite_id] : 0;
                  if (k.buch_id && sv)
                    await new Promise((r) => setTimeout(r, sv));
                }
                {
                  // Wie der Kern: kleinere Ladezählungen und kleinere Epochen
                  // derselben Sitzung werden verworfen.
                  const k = args?.kontext as {
                    buch_id: string | null;
                    seite_id: string | null;
                    sitzung?: number;
                    epoche?: number;
                  };
                  const sitzung = k.sitzung ?? 0;
                  sitzungen.push(sitzung);
                  const epoche = k.epoche ?? 0;
                  if (
                    sitzung < kern.sitzung ||
                    (sitzung === kern.sitzung && epoche < kern.epoche)
                  ) {
                    abgelehnt.push({ buch_id: k.buch_id, seite_id: k.seite_id });
                    return null;
                  }
                  kern = { sitzung, epoche };
                  kontexte.push({ buch_id: k.buch_id, seite_id: k.seite_id });
                }
                return null;
              case "lexikon_laden": {
                const ziel = args?.ziel as { art: string; id?: string };
                return structuredClone(
                  lexika[
                    ziel.art === "global" ? "global" : `${ziel.art}:${ziel.id}`
                  ] ?? [],
                );
              }
              case "lexikon_speichern": {
                await new Promise((r) => setTimeout(r, verzoegerung.speichern));
                const ziel = args?.ziel as { art: string; id?: string };
                const k =
                  ziel.art === "global" ? "global" : `${ziel.art}:${ziel.id}`;
                lexika[k] = structuredClone(args?.eintraege) as never;
                gespeichert.push({ ziel: k, eintraege: args?.eintraege });
                return null;
              }
              case "lexikon_vorschlaege":
                vorschlagTexte.push(String(args?.dokument).length);
                await new Promise((r) =>
                  setTimeout(r, verzoegerung.vorschlaege),
                );
                return {
                  vorschlaege: [
                    {
                      wort: "Workflow",
                      aussprache: "Wörkflo",
                      gross_klein: false,
                    },
                    { wort: "GE", aussprache: "Dschi-Ie", gross_klein: true },
                    {
                      wort: "Fiktivia",
                      aussprache: "Fiktiwia",
                      gross_klein: false,
                    },
                  ],
                  woerterbuch_verfuegbar: false,
                };
              case "tts_wort_probe":
                return Array.from(wav);
              case "page_state_save":
                sessionStorage.setItem(`__ps_${args?.id}`, String(args?.state));
                return null;
              case "page_state_load":
                return sessionStorage.getItem(`__ps_${args?.id}`);
              case "get_app_settings":
              case "get_default_settings":
                return settings;
              case "plugin:os|locale":
                return "de-DE";
              case "plugin:app|version":
                return "0.16.0";
              case "plugin:event|listen":
                return ++callback;
              case "get_selected_model":
                return "";
              case "meetings_is_recording":
                return false;
              case "tts_server_status":
                return { phase: "stopped", message: null };
              case "library_list":
                if (stoerung.bibliothekVerz)
                  await new Promise((r) =>
                    setTimeout(r, stoerung.bibliothekVerz),
                  );
                return stoerung.zweiteSeite
                  ? [
                      {
                        ...buch,
                        editions: [
                          {
                            id: "e2",
                            lang: "en",
                            title: "Fiktivas Idee (zweite Fassung)",
                            text: { ...buch.text, page_id: "p2" },
                            audio_paths: [],
                          },
                          {
                            id: "e3",
                            lang: "fr",
                            title: "Fiktivas Idee (dritte Fassung)",
                            text: { ...buch.text, page_id: "p3" },
                            audio_paths: [],
                          },
                        ],
                      },
                    ]
                  : [buch];
              case "pages_list":
                return stoerung.zweiteSeite
                  ? [
                      { id: "p1", title: "Fiktivas Idee" },
                      { id: "p2", title: "Zweite Fassung" },
                      { id: "p3", title: "Dritte Fassung" },
                    ]
                  : [{ id: "p1", title: "Fiktivas Idee" }];
              case "plugin:dialog|save":
                return "C:/projects/p1/export.wav";
              case "books_list":
              case "books_templates":
              case "books_memory_read":
              case "page_files":
              case "tts_list_downloads":
              case "tts_list_voices":
              case "tts_list_voice_infos":
              case "llm_ps":
              case "tts_reading_list":
              case "meetings_list":
                return [];
              case "page_dir":
                return "C:/projects/p1";
              case "get_custom_sounds":
                return { start: false, stop: false };
            }
            if (cmd.includes("permission")) return true;
            if (
              cmd.includes("history") ||
              cmd.includes("models") ||
              cmd.includes("devices")
            )
              return [];
            return null;
          },
        },
      });
    },
    { theme },
  );
}

async function openEditor(page: Page, theme: Theme = "light") {
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
  if ((page.viewportSize()?.width ?? 1280) < 768) {
    await page.getByRole("button", { name: "Menü öffnen" }).click();
  }
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  const editor = page.locator("textarea").first();
  await editor.fill(TEXT);
  return editor;
}

const lex = (page: Page) =>
  page.evaluate(() => (window as unknown as { __lexikon: Lex }).__lexikon);

async function oeffnen(page: Page) {
  await page.getByTestId("tts-action-menu").first().click();
  await page.getByTestId("lexikon-open").click();
  const dialog = page.getByTestId("lexikon-dialog");
  await expect(dialog).toBeVisible();
  await expect(page.getByTestId("lexikon-wort-0")).toBeVisible();
  return dialog;
}

for (const methode of ["getItem", "setItem"] as const) {
  test(`App startet bei QuotaExceededError in localStorage.${methode}`, async ({
    page,
  }) => {
    await bruecke(page);
    await page.addInitScript((methode) => {
      const original = localStorage[methode].bind(localStorage);
      Object.defineProperty(localStorage, methode, {
        value(key: string, value: string) {
          if (key === "lexikon-sitzung") {
            throw new DOMException(
              "Speicherquote überschritten",
              "QuotaExceededError",
            );
          }
          return original(key, value);
        },
      });
    }, methode);
    const editor = await openEditor(page);
    await expect(editor).toBeVisible();
    await expect
      .poll(async () => (await lex(page)).sitzungen.length)
      .toBeGreaterThan(0);
    for (const sitzung of (await lex(page)).sitzungen) {
      expect(Number.isInteger(sitzung)).toBe(true);
      expect(sitzung).toBeGreaterThan(0);
      expect(sitzung).toBeLessThanOrEqual(0xffffffff);
    }
  });
}

test("Kontext: Buch der Seite geht vor dem Vorlesen an den Kern", async ({
  page,
}) => {
  await bruecke(page);
  await openEditor(page);
  await expect
    .poll(async () => (await lex(page)).kontexte.at(-1))
    .toEqual({ buch_id: "b1", seite_id: "p1" });
});

test("Menü öffnet Buchliste, Wechsel zu „Alle Texte“ zeigt die globale Liste", async ({
  page,
}) => {
  await bruecke(page);
  await openEditor(page);
  const dialog = await oeffnen(page);
  await expect(page.getByTestId("lexikon-wort-0")).toHaveValue("Microsoft");
  await dialog.getByRole("tab", { name: /Alle Texte/ }).click();
  await expect(page.getByTestId("lexikon-wort-0")).toHaveValue("Meeting");
  await expect(page.getByTestId("lexikon-wort-1")).toHaveValue("Team");
  await expect(page.getByTestId("lexikon-speichern")).toBeDisabled();
});

test("Ungültige Zeile blockiert, gültige wird ins Buch gespeichert", async ({
  page,
}) => {
  await bruecke(page);
  await openEditor(page);
  await oeffnen(page);
  await page.getByTestId("lexikon-hinzu").click();
  await page.getByTestId("lexikon-wort-1").fill("zwei Wörter");
  await expect(page.getByText("Nur ein einzelnes Wort")).toBeVisible();
  await page.getByTestId("lexikon-speichern").click();
  expect((await lex(page)).gespeichert).toEqual([]);
  await page.getByTestId("lexikon-wort-1").fill("GE");
  await page.getByTestId("lexikon-aussprache-1").fill("Dschi-Ie");
  await page.getByTestId("lexikon-gross-klein-1").check();
  await page.getByTestId("lexikon-speichern").click();
  await expect(page.getByTestId("lexikon-dialog")).toBeHidden();
  expect((await lex(page)).gespeichert).toEqual([
    {
      ziel: "buch:b1",
      eintraege: [
        { wort: "Microsoft", aussprache: "Maikrosoft", gross_klein: false },
        { wort: "GE", aussprache: "Dschi-Ie", gross_klein: true },
      ],
    },
  ]);
});

test("KI-Vorschläge: nur gewählte werden übernommen, erst Speichern schreibt", async ({
  page,
}) => {
  await bruecke(page);
  await openEditor(page);
  await oeffnen(page);
  await page.getByTestId("lexikon-vorschlagen").click();
  const box = page.getByTestId("lexikon-vorschlaege");
  await expect(box).toContainText("Workflow");
  await expect(box).toContainText("nicht der Text");
  // Nichts ist vorausgewählt: ohne Wahl lässt sich nichts übernehmen.
  await expect(page.getByTestId("lexikon-vorschlag-0")).not.toBeChecked();
  await expect(page.getByTestId("lexikon-uebernehmen")).toBeDisabled();
  await page.getByTestId("lexikon-vorschlag-0").check();
  await page.getByTestId("lexikon-vorschlag-1").check();
  await page.getByTestId("lexikon-uebernehmen").click();
  await expect(page.getByTestId("lexikon-wort-2")).toHaveValue("GE");
  expect((await lex(page)).gespeichert).toEqual([]);
  await page.getByTestId("lexikon-speichern").click();
  await expect(page.getByTestId("lexikon-dialog")).toBeHidden();
  const g = (await lex(page)).gespeichert;
  expect(g).toHaveLength(1);
  expect((g[0].eintraege as { wort: string }[]).map((e) => e.wort)).toEqual([
    "Microsoft",
    "Workflow",
    "GE",
  ]);
});

test("Markiertes Wort wird als neue Zeile vorbelegt", async ({ page }) => {
  await bruecke(page);
  const editor = await openEditor(page);
  await editor.evaluate((el: HTMLTextAreaElement) => {
    const i = el.value.indexOf("Workflow");
    el.focus();
    el.setSelectionRange(i, i + "Workflow".length);
  });
  // Textarea-Auswahl liefert getSelection() nicht: Markierung im Dokument nachbilden.
  await page.evaluate(() => {
    const span = document.createElement("span");
    span.textContent = "Workflow";
    document.body.appendChild(span);
    const r = document.createRange();
    r.selectNodeContents(span);
    const s = window.getSelection();
    s?.removeAllRanges();
    s?.addRange(r);
  });
  await oeffnen(page);
  await expect(page.getByTestId("lexikon-wort-1")).toHaveValue("Workflow");
  await expect(page.getByTestId("lexikon-aussprache-1")).toBeFocused();
});

async function verzoegern(
  page: Page,
  werte: { vorschlaege?: number; speichern?: number },
) {
  await page.evaluate((werte) => {
    const w = window as unknown as {
      __lexikon: { verzoegerung: Record<string, number> };
    };
    Object.assign(w.__lexikon.verzoegerung, werte);
  }, werte);
}

test("Verspätete Vorschläge nach Schließen erscheinen nicht", async ({
  page,
}) => {
  await bruecke(page);
  await openEditor(page);
  await oeffnen(page);
  await verzoegern(page, { vorschlaege: 1500 });
  await page.getByTestId("lexikon-vorschlagen").click();
  await page.getByTestId("lexikon-abbrechen").click();
  await expect(page.getByTestId("lexikon-dialog")).toBeHidden();
  await oeffnen(page);
  await page.waitForTimeout(2000);
  await expect(page.getByTestId("lexikon-vorschlaege")).toHaveCount(0);
  await expect(page.getByTestId("lexikon-vorschlagen")).toBeEnabled();
});

test("Während des Speicherns sind die Felder gesperrt", async ({ page }) => {
  await bruecke(page);
  await openEditor(page);
  await oeffnen(page);
  await verzoegern(page, { speichern: 1500 });
  await page.getByTestId("lexikon-aussprache-0").fill("Maikrosoft-Korp");
  await page.getByTestId("lexikon-speichern").click();
  await expect(page.getByTestId("lexikon-wort-0")).toBeDisabled();
  await expect(page.getByTestId("lexikon-dialog")).toBeHidden();
  expect((await lex(page)).gespeichert).toHaveLength(1);
});

test("Kontext lässt sich nicht einstellen: Vorlesen startet nicht", async ({
  page,
}) => {
  await bruecke(page);
  await page.addInitScript(() => {
    (
      window as unknown as { __lexikon: { stoerung: { kontext: boolean } } }
    ).__lexikon.stoerung.kontext = true;
  });
  await openEditor(page);
  await page.getByTestId("reader-play").click();
  await expect(page.getByText(/Vorlesen nicht gestartet/)).toBeVisible({
    timeout: 6000,
  });
  const calls = await page.evaluate(
    () => (window as unknown as { __lexikon: { calls: string[] } }).__lexikon.calls,
  );
  expect(calls.filter((c) => c.startsWith("tts_speak"))).toEqual([]);
});

test("Rückfall gegen späteren Seitenwechsel: der neue Buchkontext gewinnt", async ({
  page,
}) => {
  await bruecke(page);
  await page.addInitScript(() => {
    const st = (
      window as unknown as { __lexikon: { stoerung: Record<string, unknown> } }
    ).__lexikon.stoerung;
    st.erstes = true;
    st.zweiteSeite = true;
  });
  await openEditor(page);
  await expect
    .poll(async () => (await lex(page)).eingang.includes("b1|p1"))
    .toBe(true);
  const vorher = (await lex(page)).eingang.filter((e) => e === "null|null")
    .length;
  await page.evaluate(() => {
    (
      window as unknown as { __lexikon: { stoerung: Record<string, unknown> } }
    ).__lexikon.stoerung.rueckfallVerz = 2000;
  });
  await page.getByTestId("reader-play").click();
  // Der Rückfall ist unterwegs (antwortet erst nach 2 s); jetzt Seite wechseln.
  await expect
    .poll(
      async () =>
        (await lex(page)).eingang.filter((e) => e === "null|null").length,
      { timeout: 8000 },
    )
    .toBeGreaterThan(vorher);
  await page.getByText("Zweite Fassung", { exact: true }).first().click();
  await expect
    .poll(async () => (await lex(page)).kontexte.at(-1), { timeout: 8000 })
    .toEqual({ buch_id: "b1", seite_id: "p2" });
  await page.waitForTimeout(2500);
  expect((await lex(page)).kontexte.at(-1)).toEqual({
    buch_id: "b1",
    seite_id: "p2",
  });
});

test("Später antwortender alter Rückfall setzt den Buchkontext nicht wieder global", async ({
  page,
}) => {
  await bruecke(page);
  await page.addInitScript(() => {
    const st = (
      window as unknown as { __lexikon: { stoerung: Record<string, unknown> } }
    ).__lexikon.stoerung;
    st.erstes = true;
    st.zweiteSeite = true;
  });
  await openEditor(page);
  await expect
    .poll(async () => (await lex(page)).eingang.includes("b1|p1"))
    .toBe(true);
  const vorher = (await lex(page)).eingang.filter((e) => e === "null|null")
    .length;
  await page.evaluate(() => {
    (
      window as unknown as { __lexikon: { stoerung: Record<string, unknown> } }
    ).__lexikon.stoerung.rueckfallVerz = 5000;
  });
  await page.getByTestId("reader-play").click();
  await expect
    .poll(
      async () =>
        (await lex(page)).eingang.filter((e) => e === "null|null").length,
      { timeout: 8000 },
    )
    .toBeGreaterThan(vorher);
  await page.getByText("Zweite Fassung", { exact: true }).first().click();
  // Der Rückfall antwortet erst nach 5 s, also nach Ablauf seines Zeitlimits.
  await page.waitForTimeout(6500);
  const l = await lex(page);
  expect(l.kontexte.at(-1)).toEqual({ buch_id: "b1", seite_id: "p2" });
  expect(l.kontexte.some((k) => !k.buch_id && !k.seite_id)).toBe(true);
});

test("Spät eintreffende ältere Kontexte (Rückfall, p2) verwirft der Kern: p3 gewinnt", async ({
  page,
}) => {
  await bruecke(page);
  await page.addInitScript(() => {
    const st = (
      window as unknown as { __lexikon: { stoerung: Record<string, unknown> } }
    ).__lexikon.stoerung;
    st.erstes = true;
    st.zweiteSeite = true;
  });
  await openEditor(page);
  await expect
    .poll(async () => (await lex(page)).eingang.includes("b1|p1"))
    .toBe(true);
  await page.evaluate(() => {
    const st = (
      window as unknown as {
        __lexikon: { stoerung: { kontextHalten: string[] } };
      }
    ).__lexikon.stoerung;
    st.kontextHalten = ["null|null", "b1|p2"];
  });
  await page.getByTestId("reader-play").click();
  await expect
    .poll(async () => (await lex(page)).wartend)
    .toContain("null|null");
  await page.getByText("Zweite Fassung", { exact: true }).first().click();
  await expect
    .poll(async () => (await lex(page)).wartend)
    .toContain("b1|p2");
  await page.getByText("Dritte Fassung", { exact: true }).first().click();
  const p3 = { buch_id: "b1", seite_id: "p3" };
  await expect
    .poll(async () => (await lex(page)).kontexte.at(-1))
    .toEqual(p3);
  const angenommen = (await lex(page)).kontexte.length;
  // Erst nach bestätigtem p3 die alten Aufrufe freigeben, einzeln prüfen.
  for (const [key, kontext] of [
    ["b1|p2", { buch_id: "b1", seite_id: "p2" }],
    ["null|null", { buch_id: null, seite_id: null }],
  ] as const) {
    await page.evaluate((key) => {
      (
        window as unknown as {
          __lexikon: { kontextFreigeben: (key: string) => void };
        }
      ).__lexikon.kontextFreigeben(key);
    }, key);
    await expect
      .poll(async () => (await lex(page)).abgelehnt)
      .toContainEqual(kontext);
    const l = await lex(page);
    expect(l.kontexte).toHaveLength(angenommen);
    expect(l.kontexte.at(-1)).toEqual(p3);
  }
});

test("Hängender alter Kontext trifft nach dem neuen ein: der Kern verwirft ihn", async ({
  page,
}) => {
  await bruecke(page);
  await page.addInitScript(() => {
    const st = (
      window as unknown as { __lexikon: { stoerung: Record<string, unknown> } }
    ).__lexikon.stoerung;
    st.zweiteSeite = true;
    st.seiteVerz = { p1: 6000 };
  });
  await openEditor(page);
  await expect
    .poll(async () => (await lex(page)).eingang.includes("b1|p1"))
    .toBe(true);
  await page.getByText("Zweite Fassung", { exact: true }).first().click();
  await expect
    .poll(async () => (await lex(page)).kontexte.at(-1), { timeout: 8000 })
    .toEqual({ buch_id: "b1", seite_id: "p2" });
  // p1 antwortet erst nach 6 s: er kommt nach dem neuen Kontext an.
  await page.waitForTimeout(7000);
  const l = await lex(page);
  expect(l.kontexte.at(-1)).toEqual({ buch_id: "b1", seite_id: "p2" });
  expect(l.kontexte.some((k) => k.seite_id === "p1")).toBe(false);
  expect(l.abgelehnt).toContainEqual({ buch_id: "b1", seite_id: "p1" });
});

test("Vorlesen startet nur mit dem Kontext, den der Kern behält", async ({
  page,
}) => {
  await bruecke(page);
  await page.addInitScript(() => {
    const st = (
      window as unknown as { __lexikon: { stoerung: Record<string, unknown> } }
    ).__lexikon.stoerung;
    st.zweiteSeite = true;
  });
  await openEditor(page);
  await expect
    .poll(async () => (await lex(page)).eingang.includes("b1|p1"))
    .toBe(true);
  await page.evaluate(() => {
    (
      window as unknown as { __lexikon: { stoerung: Record<string, unknown> } }
    ).__lexikon.stoerung.seiteVerz = { p2: 4500 };
  });
  await page.getByText("Zweite Fassung", { exact: true }).first().click();
  await page.locator("textarea").first().fill(TEXT);
  await page.getByTestId("reader-play").click();
  await expect
    .poll(
      async () =>
        (await lex(page)).calls.filter((c) => c.startsWith("tts_speak")).length,
      { timeout: 10000 },
    )
    .toBeGreaterThan(0);
  // Der Kontext für p2 (4,5 s) kam zu spät: Vorlesen läuft im „nur global“-Kontext
  // des Rückfalls, und der späte p2-Aufruf darf diesen nicht mehr ändern.
  await page.waitForTimeout(5500);
  const l = await lex(page);
  expect(l.startKontext[0]).toEqual({ buch_id: null, seite_id: null });
  expect(l.kontexte.at(-1)).toEqual({ buch_id: null, seite_id: null });
  expect(l.abgelehnt).toContainEqual({ buch_id: "b1", seite_id: "p2" });
});

test("Export wartet auf den Buchbezug von Seite A, Wechsel auf B: nichts wird exportiert", async ({
  page,
}) => {
  await bruecke(page);
  await page.addInitScript(() => {
    const st = (
      window as unknown as { __lexikon: { stoerung: Record<string, unknown> } }
    ).__lexikon.stoerung;
    st.zweiteSeite = true;
    st.bibliothekVerz = 2500;
  });
  await openEditor(page);
  const speichern = page.getByTestId("tts-action-save");
  await speichern.click();
  // Der Export für Seite A wartet auf den Buchbezug; jetzt auf Seite B wechseln.
  await page.evaluate(() => {
    (
      window as unknown as { __lexikon: { stoerung: Record<string, unknown> } }
    ).__lexikon.stoerung.bibliothekVerz = 0;
  });
  await page.getByText("Zweite Fassung", { exact: true }).first().click();
  await expect
    .poll(async () => (await lex(page)).kontexte.at(-1), { timeout: 8000 })
    .toEqual({ buch_id: "b1", seite_id: "p2" });
  await page.waitForTimeout(1500);
  const calls = (await lex(page)).calls;
  expect(calls.filter((c) => c === "tts_speak_to_file")).toEqual([]);
  await expect(page.getByText(/Vorlesen nicht gestartet/).first()).toBeVisible();
});

test("Seitenwechsel während des Wartens: überholter Rückfall wird gar nicht gesendet", async ({
  page,
}) => {
  await bruecke(page);
  await page.addInitScript(() => {
    const st = (
      window as unknown as { __lexikon: { stoerung: Record<string, unknown> } }
    ).__lexikon.stoerung;
    st.haengt = true;
    st.zweiteSeite = true;
  });
  await openEditor(page);
  await expect
    .poll(async () => (await lex(page)).eingang.includes("b1|p1"))
    .toBe(true);
  const vorher = (await lex(page)).eingang.length;
  await page.getByTestId("reader-play").click();
  await page.evaluate(() => {
    (
      window as unknown as { __lexikon: { stoerung: Record<string, unknown> } }
    ).__lexikon.stoerung.haengt = false;
  });
  await page.getByText("Zweite Fassung", { exact: true }).first().click();
  await expect
    .poll(async () => (await lex(page)).kontexte.at(-1), { timeout: 8000 })
    .toEqual({ buch_id: "b1", seite_id: "p2" });
  // Das Warten (3 s) läuft ab; der überholte Rückfall darf nichts mehr setzen.
  await page.waitForTimeout(4500);
  const l = await lex(page);
  expect(l.kontexte.at(-1)).toEqual({ buch_id: "b1", seite_id: "p2" });
  expect(l.eingang.slice(vorher)).not.toContain("null|null");
});

test("Kontext hängt: Export endet mit Meldung und Speichern-Zustand ist zurückgesetzt", async ({
  page,
}) => {
  await bruecke(page);
  await page.addInitScript(() => {
    (
      window as unknown as { __lexikon: { stoerung: { haengt: boolean } } }
    ).__lexikon.stoerung.haengt = true;
  });
  await openEditor(page);
  const speichern = page.getByTestId("tts-action-save");
  await speichern.click();
  await expect(page.getByText(/Vorlesen nicht gestartet/).first()).toBeVisible({
    timeout: 12000,
  });
  await expect(speichern).toBeEnabled();
  const calls = await page.evaluate(
    () => (window as unknown as { __lexikon: { calls: string[] } }).__lexikon.calls,
  );
  expect(calls.filter((c) => c === "tts_speak_to_file")).toEqual([]);
});

async function aufnahme(
  page: Page,
  zustand: string,
  breite: number,
  theme: Theme,
) {
  if (!SHOTS) return;
  mkdirSync(SHOT_DIR, { recursive: true });
  const name = theme === "light" ? "hell" : "dunkel";
  await page.screenshot({
    path: join(SHOT_DIR, `${zustand}-${breite}-${name}.png`),
  });
}

if (SHOTS) {
  for (const theme of ["light", "dark"] as const) {
    for (const breite of [1440, 768, 390]) {
      const name = theme === "light" ? "hell" : "dunkel";
      test(`Vorschau Aussprache ${breite} ${name}`, async ({ page }) => {
        await bruecke(page, theme);
        await page.setViewportSize({
          width: breite,
          height: breite === 1440 ? 900 : breite === 768 ? 1024 : 844,
        });
        await openEditor(page, theme);
        await page.addStyleTag({
          content:
            "*,*::before,*::after{animation-duration:0s!important;" +
            "animation-delay:0s!important;transition-duration:0s!important;" +
            "transition-delay:0s!important}",
        });
        await oeffnen(page);
        await aufnahme(page, "1-buch", breite, theme);
        await page.getByTestId("lexikon-vorschlagen").click();
        await expect(page.getByTestId("lexikon-vorschlaege")).toBeVisible();
        await page.getByTestId("lexikon-vorschlag-0").check();
        await page.getByTestId("lexikon-vorschlag-1").check();
        await aufnahme(page, "2-vorschlaege", breite, theme);
        await page.getByTestId("lexikon-uebernehmen").click();
        await page.getByTestId("lexikon-hinzu").click();
        await page.getByTestId("lexikon-wort-3").fill("zwei Wörter");
        await page.getByTestId("lexikon-aussprache-3").click();
        await aufnahme(page, "3-bearbeiten-fehler", breite, theme);
        await page.getByRole("tab", { name: /Alle Texte/ }).click();
        await aufnahme(page, "4-alle-texte", breite, theme);
      });
    }
  }
}
