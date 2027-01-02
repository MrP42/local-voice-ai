import { test, expect, type Page } from "@playwright/test";
import { titleId } from "../src/lib/kurzbuch/kurzbuch";
import { geheZu } from "./profilmenue";

// Vorlesen: Übersetzung und Zusammenfassung zeigen Fortschritt und lassen sich
// abbrechen, haben ein Menü (Skript prüfen …), und die Sprecher der Übersetzung
// lassen sich gegen Stimmen der Zielsprache tauschen.
test.beforeEach(async ({ page }) => {
  page.on("pageerror", (error) => {
    throw error;
  });
  await page.addInitScript(() => {
    const callbacks = new Map<number, unknown>();
    let callback = 0;
    const settings = {
      onboarding_completed: true,
      app_language: "de",
      theme: "light",
      show_whats_new_on_update: false,
      debug_mode: false,
      selected_model: "",
      bindings: {
        transcribe: { id: "transcribe", name: "Diktat", description: "", current_binding: "Ctrl+Space", default_binding: "Ctrl+Space" },
      },
      post_process_providers: [],
      post_process_prompts: [],
      custom_words: [],
      post_process_models: {},
      post_process_api_keys: {},
      push_to_talk: true,
      tts_engine: "fish",
      tts_voice: null,
      tts_piper_voice: null,
      tts_translate_lang: "English",
      tts_script_check: false,
    };
    const voice = (id: string, name: string, language: string) => ({
      id,
      meta: { display_name: name, color: "teal", language, tags: [] },
      origin: "recorded",
      avatar_path: null,
    });
    const voices = [
      voice("erzaehlerin", "Erzählerin", "de-DE"),
      voice("erzaehler", "Erzähler", "de-DE"),
      voice("emma", "Emma", "en-US"),
      voice("brian", "Brian", "en-GB"),
    ];
    const w = window as unknown as Record<string, unknown>;
    const listeners: Record<string, number[]> = {};
    w.__calls = [] as unknown[];
    w.__emit = (name: string, payload: unknown) =>
      (listeners[name] ?? []).forEach((id) =>
        (callbacks.get(id) as (e: unknown) => void)?.({ event: name, id: 0, payload }),
      );
    // Übersetzung/Zusammenfassung warten, bis der Test sie aufloest.
    const pending: Record<string, { resolve: (v: unknown) => void; reject: (e: unknown) => void }> = {};
    w.__finish = (cmd: string, value: unknown, error?: string) => {
      const p = pending[cmd];
      if (!p) return;
      if (error) p.reject(error);
      else p.resolve(value);
      delete pending[cmd];
    };
    Object.assign(window, {
      __TAURI_OS_PLUGIN_INTERNALS__: { platform: "windows", os_type: "windows", family: "windows", arch: "x86_64", version: "10.0.26200", eol: "\r\n" },
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
        transformCallback: (fn: unknown) => {
          callbacks.set(++callback, fn);
          return callback;
        },
        unregisterCallback: (id: number) => callbacks.delete(id),
        convertFileSrc: (path: string) => path,
        invoke: async (cmd: string, args?: Record<string, unknown>) => {
          (w.__calls as unknown[]).push([cmd, args]);
          if (cmd === "get_app_settings" || cmd === "get_default_settings")
            // window.__theme: dunkle Belegbilder (lva#217).
            return JSON.parse(JSON.stringify({ ...settings, ...(w.__theme ? { theme: w.__theme } : {}) }));
          if (cmd === "plugin:os|locale") return "de-DE";
          if (cmd === "plugin:app|version") return "0.21.14";
          if (cmd.includes("permission")) return true;
          if (cmd === "plugin:event|listen") {
            const name = String(args?.event);
            (listeners[name] ??= []).push(Number(args?.handler));
            return ++callback;
          }
          if (cmd === "get_selected_model") return "";
          if (cmd === "meetings_is_recording") return false;
          if (cmd === "tts_server_status") return { phase: "stopped", message: null };
          if (cmd === "tts_list_voice_infos") return JSON.parse(JSON.stringify(voices));
          if (cmd === "tts_list_voices") return voices.map((v) => v.id);
          if (cmd === "pages_list")
            return (w.__pages as unknown[] | undefined) ?? [{ id: "p1", title: "Podcast" }];
          if (cmd === "page_dir") return "C:\\projects\\p1";
          // KI-Dokumente (lva#183): zwei Vorlagen, Liste aus window.__kidocs.
          if (cmd === "book_ai_templates" && w.__templates) return w.__templates;
          if (cmd === "book_ai_templates")
            return [
              { id: "builtin:eine_seite", title: "Eine Seite", category: "ueberblick", description: "Das Buch auf einer Seite.", context: "", sections: [], target_words: 450, form: "Prose", audience: "allgemein", builtin: true },
              { id: "builtin:lernzettel", title: "Lernzettel", category: "lernen", description: "Zum Wiederholen.", context: "", sections: [], target_words: 600, form: "List", audience: "lernende", builtin: true },
            ];
          if (cmd === "book_ai_documents") return (w.__kidocs as unknown[] | undefined) ?? [];
          // Token-Prognose: Trockenlauf im Kern, hier fest.
          if (cmd === "book_ai_estimate")
            return (
              w.__estimate ?? {
                figures: { input_tokens: 41_850, output_tokens: 6_320, calls: 14, cost_micro: 0 },
                local: true,
                measured: false,
                cached_steps: 3,
                model: "qwen3-8b",
              }
            );
          if (cmd === "page_state_save" && w.__keepSaves) {
            // Geschriebenes bleibt, damit ein erneutes Laden es zeigt (lva#1250).
            const a = args as { id: string; state: string };
            (w.__pageStates as Record<string, string>)[a.id] = a.state;
            return null;
          }
          if (cmd === "page_state_load") {
            // window.__loadFails: so viele Ladeversuche scheitern zuerst (lva#1250).
            const fails = (w.__loadFails as number | undefined) ?? 0;
            const id = (args as { id?: string } | undefined)?.id ?? "";
            const failsFor = (w.__loadFailsFor as Record<string, number> | undefined) ?? {};
            if (fails > 0 || (failsFor[id] ?? 0) > 0) {
              if (fails > 0) w.__loadFails = fails - 1;
              else failsFor[id] -= 1;
              throw "Seitenzustand nicht lesbar";
            }
            const delay = (w.__loadDelayFor as Record<string, number> | undefined)?.[id];
            if (delay) await new Promise((r) => setTimeout(r, delay));
            const states = w.__pageStates as Record<string, string> | undefined;
            if (states && id in states) return states[id];
            return (w.__pageState as string | undefined) ?? null;
          }
          if (cmd === "book_ai_document_text") return (w.__docText as string | undefined) ?? "Kurz gesagt: alles gut.";
          // Begriffe (lva#185): Liste und Fundstellen aus window.__terms / __hits.
          if (cmd === "book_ai_terms") return (w.__terms as unknown[] | undefined) ?? [];
          if (cmd === "book_ai_term_hits") return (w.__hits as unknown[] | undefined) ?? [];
          if (cmd === "book_ai_terms_extract")
            return new Promise((resolve, reject) => {
              pending[cmd] = { resolve, reject };
            });
          if (cmd === "tts_translate" || cmd === "tts_summarize_text" || cmd === "book_ai_summarize")
            return new Promise((resolve, reject) => {
              pending[cmd] = { resolve, reject };
            });
          if (cmd === "tts_translate_job" && w.__jobs) {
            // Laufende Übersetzung im Kern; die zweite Abfrage für den Text
            // mit `__holdJobFor` wartet, bis der Test sie auflöst (lva#1250).
            const a = args as { text: string };
            const hold = w.__holdJobFor as string | undefined;
            if (hold && a.text.includes(hold)) {
              w.__jobSeen = ((w.__jobSeen as number | undefined) ?? 0) + 1;
              if ((w.__jobSeen as number) > 1)
                return new Promise((resolve, reject) => {
                  pending[cmd] = { resolve, reject };
                });
            }
            return {
              lang: "en",
              textKey: "k",
              done: 1,
              total: 4,
              chapters: 1,
              workers: [],
              partial: "",
              error: null,
              running: true,
              warnings: [],
            };
          }
          if (cmd === "tts_cached_translation") return (w.__cached as string | undefined) ?? null;
          // Seitenwechsel während laufender Aufträge (lva#1250).
          if (cmd === "tts_text_assist" || cmd === "tts_dictate_stop" || cmd === "tts_extract_url")
            return new Promise((resolve, reject) => {
              pending[cmd] = { resolve, reject };
            });
          if (cmd === "pages_create") {
            const neu = { id: "pn", title: String((args as { title?: string })?.title ?? "Neu") };
            w.__pages = [...((w.__pages as unknown[] | undefined) ?? []), neu];
            return neu;
          }
          if (cmd === "tts_prep_target") return { local: true, label: "Lokal", key: "lokal" };
          if (cmd === "tts_prep_begin") return 7;
          if (cmd === "tts_prep_tidy") return "Sauberer Text.";
          if (cmd === "tts_prep_spelling") return (w.__assist as string | undefined) ?? "";
          if (cmd === "tts_list_downloads") return [];
          if (cmd === "llm_ps" || cmd === "tts_reading_list" || cmd === "page_files" || cmd.includes("history") || cmd.includes("models") || cmd.includes("devices") || cmd === "meetings_list") return [];
          if (cmd === "get_custom_sounds") return { start: false, stop: false };
          return null;
        },
      },
    });
  });
});

const ORIGINAL = "<Erzählerin> Guten Tag.\n<Erzähler> Hallo zusammen.";

const open = async (page: Page) => {
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  await page.locator("textarea").first().fill(ORIGINAL);
};

const emit = (page: Page, name: string, payload: unknown) =>
  page.evaluate(
    ([name, payload]) => (window as unknown as { __emit: (n: string, p: unknown) => void }).__emit(name as string, payload),
    [name, payload] as const,
  );
const finish = (page: Page, cmd: string, value: unknown, error?: string) =>
  page.evaluate(
    ([cmd, value, error]) =>
      (window as unknown as { __finish: (c: string, v: unknown, e?: string) => void }).__finish(cmd as string, value, error as string | undefined),
    [cmd, value, error] as const,
  );
const calls = (page: Page) => page.evaluate(() => (window as unknown as { __calls: [string, unknown][] }).__calls);

test("Übersetzung zeigt den Fortschritt in Abschnitten und lässt sich abbrechen", async ({ page }) => {
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await page.getByTestId("tts-action-translate").click();
  const fortschritt = page.getByTestId("tts-translate-progress");
  await expect(fortschritt.getByText("Übersetze …", { exact: true })).toBeVisible();
  await emit(page, "tts-transform-progress", { kind: "translation", done: 1, total: 4 });
  // Heutige Anzeige: Balken mit Prozent und „Abschnitt x von y fertig“.
  await expect(fortschritt.getByRole("progressbar")).toBeVisible();
  await expect(fortschritt.getByText("25 % des Buchtexts", { exact: true })).toBeVisible();
  await expect(fortschritt.getByText("Abschnitt 1 von 4 fertig")).toBeVisible();
  await page.getByRole("button", { name: "Abbrechen" }).first().click();
  expect((await calls(page)).filter(([c]) => c === "tts_transform_cancel")).toEqual([
    ["tts_transform_cancel", { kind: "translation" }],
  ]);
  await finish(page, "tts_translate", null, "transform_cancelled");
  await expect(page.getByText("Abgebrochen.")).toBeVisible();
  await expect(fortschritt).toHaveCount(0);
});

// Unter einem Regelwerk gesperrte Cloudmodelle: ein Satz mit Ausweg statt des rohen Codes (#1485).
const SPERRE =
  "Übersetzung bei Kapitel 1, Abschnitt 1 von 1 abgebrochen: Übersetzung fehlgeschlagen: compliance_blocked: Ollama";
const EIGENE_TEXTE =
  "Beim Vorlesen können wir eigene und automatisch ergänzte Texte nicht sicher unterscheiden. Wähle zum Übersetzen ein Modell auf diesem Gerät.";
const REGELWERK =
  "Für diesen Text ist die Übersetzung mit dem gewählten Modell gesperrt. Wähle zum Übersetzen ein Modell auf diesem Gerät.";
for (const [fall, fehler, satz] of [
  ["EU", `${SPERRE} (cloud_processing, facts_unknown, own_input_only)`, EIGENE_TEXTE],
  ["nur lokal", `${SPERRE} (cloud_not_allowed)`, REGELWERK],
  ["späte Sperre beim Aliasnamen", "besprechung_cloud_gesperrt:nur_lokal", REGELWERK],
  ["Quelle nicht lesbar", "besprechung_cloud_gesperrt:lesefehler", REGELWERK],
]) {
  test(`gesperrte Übersetzung nennt den Ausweg: ${fall}`, async ({ page }) => {
    await open(page);
    await page.getByRole("tab", { name: "Übersetzung" }).click();
    await page.getByTestId("tts-action-translate").click();
    await finish(page, "tts_translate", null, fehler);
    await expect(page.getByText(satz, { exact: true })).toBeVisible();
    await expect(page.getByText(/compliance_blocked|cloud_gesperrt/)).toHaveCount(0);
  });
}

test("gesperrte Übersetzung: nach einem Teilergebnis ohne Rohtext, auch nach „Fortsetzen“", async ({ page }) => {
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await page.getByTestId("tts-action-translate").click();
  const teilDannSperre = async () => {
    await emit(page, "tts-translate-start", { total: 2, chapters: 1, totalChars: 100 });
    await emit(page, "tts-translate-chunk", {
      index: 0, total: 2, chapter: 0, chapters: 1, chapterTitle: null, text: "Good day.", cached: false,
    });
    await finish(page, "tts_translate", null, `${SPERRE} (cloud_processing, facts_unknown, own_input_only)`);
    const kasten = page.getByTestId("tts-translate-partial");
    await expect(kasten).toContainText(EIGENE_TEXTE);
    await expect(kasten).toContainText("Das bisherige Teilergebnis bleibt erhalten.");
    await expect(kasten.getByText("Technische Details")).toHaveCount(0);
    await expect(page.getByText(/compliance_blocked/)).toHaveCount(0);
  };
  await teilDannSperre();
  await page.getByTestId("tts-translate-resume").click();
  await expect(page.getByTestId("tts-translate-partial")).toHaveCount(0);
  await teilDannSperre();
});

test("wieder geöffneter Auftrag: Scheitert er vor dem ersten Abschnitt, steht der Grund da", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__jobs = true;
    w.__holdJobFor = "Seite A";
    // Die erste Abfrage nach dem Laden soll schon warten, damit kein Teilergebnis da ist.
    w.__jobSeen = 1;
    w.__pages = [{ id: "pa", title: "Seite A" }];
    w.__pageStates = { pa: JSON.stringify({ text: "Text auf Seite A.", tab: "original" }) };
  });
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  await expect
    .poll(async () => (await calls(page)).filter(([c]) => c === "tts_translate_job").length)
    .toBeGreaterThan(0);
  await finish(page, "tts_translate_job", { running: true, partial: null });
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await emit(page, "tts-translate-done", { ok: false, error: `${SPERRE} (cloud_not_allowed)`, warnings: [] });
  await expect(page.getByText(REGELWERK, { exact: true })).toBeVisible();
  await expect(page.getByTestId("tts-translate-progress")).toHaveCount(0);
  expect((await calls(page)).filter(([c]) => c === "tts_translate")).toEqual([]);
});

// lva#1487: Die Meldung gehört zu der Seite, auf der die Übersetzung begann.
const seitenMitAuftrag = async (page: Page, halten?: string) => {
  await page.addInitScript((halten) => {
    const w = window as unknown as Record<string, unknown>;
    if (halten) {
      w.__jobs = true;
      w.__holdJobFor = halten;
      w.__jobSeen = 1;
    }
    w.__pages = [
      { id: "pa", title: "Seite A" },
      { id: "pb", title: "Seite B" },
    ];
    w.__pageStates = {
      pa: JSON.stringify({ text: "Text auf Seite A.", tab: "translation" }),
      pb: JSON.stringify({ text: "Text auf Seite B.", tab: "translation" }),
    };
  }, halten);
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  if (halten) await abfrageLaeuft(page);
  else await expect(page.getByTestId("tts-action-translate")).toBeVisible();
};
const abfrageLaeuft = (page: Page) =>
  expect
    .poll(() => page.evaluate(() => (window as unknown as { __jobSeen?: number }).__jobSeen ?? 0))
    .toBeGreaterThan(1);
const zuSeite = async (page: Page, id: "pa" | "pb") => {
  const geladen = async () =>
    (await calls(page)).filter(
      ([c, a]) => c === "page_state_load" && (a as { id?: string }).id === id,
    ).length;
  const vorher = await geladen();
  await page
    .locator(".tts-pages__list")
    .getByText(id === "pa" ? "Seite A" : "Seite B", { exact: true })
    .first()
    .click();
  await expect.poll(geladen).toBeGreaterThan(vorher);
  await expect(page.getByTestId("page-content")).toBeVisible();
};
const GESPERRT = `${SPERRE} (cloud_not_allowed)`;
const auftrag = (running: boolean, error: string | null = null, partial = "") => ({
  lang: "English", textKey: "k", done: 0, total: 2, chapters: 1, workers: [], partial, error, running, warnings: [],
});
const ende = { textKey: "k", ok: false, lang: "English", error: GESPERRT, warnings: [] };

for (const wann of ["vor", "nach"]) {
  test(`Seitenwechsel ${wann} dem Fehlschlag: Die Meldung steht nur auf ihrer Seite (#1487)`, async ({ page }) => {
    await seitenMitAuftrag(page);
    const meldung = page.getByText(REGELWERK, { exact: true });
    await page.getByTestId("tts-action-translate").click();
    if (wann === "vor") {
      await zuSeite(page, "pb");
      await finish(page, "tts_translate", null, GESPERRT);
    } else {
      await finish(page, "tts_translate", null, GESPERRT);
      await expect(meldung).toBeVisible();
      await zuSeite(page, "pb");
    }
    await page.waitForTimeout(300);
    await expect(meldung).toHaveCount(0);
    await zuSeite(page, "pa");
    await expect(meldung).toBeVisible();
    // Ein neuer Versuch räumt sie weg.
    await page.getByTestId("tts-action-translate").click();
    await expect(meldung).toHaveCount(0);
  });
}

test("wieder geöffneter Auftrag: Nach einem Seitenwechsel wartet die Meldung auf seiner Seite (#1487)", async ({ page }) => {
  await seitenMitAuftrag(page, "Seite A");
  await finish(page, "tts_translate_job", auftrag(true));
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await page.evaluate(() => ((window as unknown as { __jobs: boolean }).__jobs = false));
  await zuSeite(page, "pb");
  await emit(page, "tts-translate-done", ende);
  await page.waitForTimeout(300);
  await expect(page.getByText(REGELWERK, { exact: true })).toHaveCount(0);
  await zuSeite(page, "pa");
  await expect(page.getByText(REGELWERK, { exact: true })).toBeVisible();
});

for (const [fall, zuerstEnde] of [
  ["während der Nachfrage", true],
  ["direkt nach der Antwort", false],
] as const) {
  test(`wieder geöffneter Auftrag endet ${fall}: Die Meldung fehlt nicht (#1487)`, async ({ page }) => {
    await seitenMitAuftrag(page, "Seite A");
    if (zuerstEnde) {
      await emit(page, "tts-translate-done", ende);
      await finish(page, "tts_translate_job", auftrag(true));
    } else {
      await finish(page, "tts_translate_job", auftrag(false, GESPERRT));
      await page.waitForTimeout(100);
      await emit(page, "tts-translate-done", ende);
    }
    await expect(page.getByText(REGELWERK, { exact: true })).toBeVisible();
    await expect(page.getByTestId("tts-translate-progress")).toHaveCount(0);
  });
}

test("Das Ende eines Auftrags für einen anderen Text gehört nicht auf die geöffnete Seite (#1487)", async ({ page }) => {
  await seitenMitAuftrag(page, "Seite A");
  await finish(page, "tts_translate_job", auftrag(false, GESPERRT, "Good day."));
  await page.waitForTimeout(100);
  await emit(page, "tts-translate-done", { ...ende, textKey: "anderer" });
  await page.waitForTimeout(300);
  await expect(page.getByText(REGELWERK, { exact: true })).toHaveCount(0);
  await expect(page.getByTestId("tts-translate-partial")).toHaveCount(0);
});

test("wieder geöffneter Auftrag endet während der Nachfrage: Ein Teilergebnis bietet „Fortsetzen“ an (#1487)", async ({ page }) => {
  await seitenMitAuftrag(page, "Seite A");
  await emit(page, "tts-translate-done", ende);
  await finish(page, "tts_translate_job", auftrag(true, null, "Good day."));
  await expect(page.getByTestId("tts-translate-partial")).toContainText(REGELWERK);
  await expect(page.getByTestId("tts-translate-resume")).toBeVisible();
});

test("wieder geöffneter Auftrag: Abschnitte einer früheren Übersetzung sind kein Teilergebnis (#1487)", async ({ page }) => {
  await seitenMitAuftrag(page);
  await page.getByTestId("tts-action-translate").click();
  await emit(page, "tts-translate-start", { total: 2, chapters: 1, totalChars: 100 });
  await emit(page, "tts-translate-chunk", {
    index: 0, total: 2, chapter: 0, chapters: 1, chapterTitle: null, text: "Good day.", cached: false,
  });
  await finish(page, "tts_translate", null, GESPERRT);
  await expect(page.getByTestId("tts-translate-partial")).toBeVisible();
  await page.evaluate(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__jobs = true;
    w.__holdJobFor = "Seite B";
    w.__jobSeen = 1;
  });
  await zuSeite(page, "pb");
  await abfrageLaeuft(page);
  await finish(page, "tts_translate_job", auftrag(true));
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await emit(page, "tts-translate-done", ende);
  await expect(page.getByText(REGELWERK, { exact: true })).toBeVisible();
  await expect(page.getByTestId("tts-translate-partial")).toHaveCount(0);
});

test("gesperrte Übersetzung auf Englisch", async ({ page }) => {
  await open(page);
  await page.evaluate(async () => {
    const laden = (datei: string) => import(`/src/${datei}`);
    await (await laden("i18n/index.ts")).default.changeLanguage("en");
  });
  await page.getByRole("tab", { name: "Translation" }).click();
  for (const [gruende, satz] of [
    [
      "cloud_processing, facts_unknown, own_input_only",
      "When reading aloud, we can't reliably tell your own text from automatically added text. Choose a model on this device to translate.",
    ],
    [
      "cloud_not_allowed",
      "Translation with the selected model is blocked for this text. Choose a model on this device to translate.",
    ],
  ]) {
    await page.getByTestId("tts-action-translate").click();
    await finish(page, "tts_translate", null, `${SPERRE} (${gruende})`);
    await expect(page.getByText(satz, { exact: true })).toBeVisible();
  }
});

test("andere Übersetzungsfehler stehen weiter im Wortlaut da", async ({ page }) => {
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await page.getByTestId("tts-action-translate").click();
  await finish(page, "tts_translate", null, "Übersetzung fehlgeschlagen: HTTP 500");
  await expect(page.getByText("Übersetzung fehlgeschlagen: HTTP 500", { exact: true })).toBeVisible();
});

for (const theme of ["light", "dark"]) {
  for (const width of [1280, 390]) {
    test(`Bild: gesperrte Übersetzung (${theme}, ${width})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: theme === "dark" ? "dark" : "light" });
      await page.addInitScript((t) => {
        (window as unknown as { __theme: string }).__theme = t;
      }, theme);
      await page.setViewportSize({ width, height: 800 });
      await page.goto("/");
      if (width < 600) await page.getByRole("button", { name: "Menü öffnen" }).click();
      await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
      await page.locator("textarea").first().fill(ORIGINAL);
      await page.getByRole("tab", { name: "Übersetzung" }).click();
      await page.getByTestId("tts-action-translate").click();
      await finish(page, "tts_translate", null, `${SPERRE} (cloud_processing, facts_unknown, own_input_only)`);
      const meldung = page.getByText(EIGENE_TEXTE, { exact: true });
      await meldung.scrollIntoViewIfNeeded();
      await expect(meldung).toBeInViewport({ ratio: 1 });
      await page.screenshot({ path: `docs/vorschau/uebersetzung-gesperrt/${width}-${theme}.png` });
    });
  }
}

test("nach der Übersetzung werden die Sprecher gegen Stimmen der Zielsprache getauscht", async ({ page }) => {
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await page.getByTestId("tts-action-translate").click();
  // Das Backend hat die Marken geschützt: sie kommen unverändert zurück.
  await finish(page, "tts_translate", "<Erzählerin> Good day.\n<Erzähler> Hello everyone.");
  const list = page.getByTestId("speaker-swap-list");
  await expect(list).toBeVisible();
  await expect(page.getByTestId("speaker-swap-erzaehlerin")).toHaveValue("emma");
  await expect(page.getByTestId("speaker-swap-erzaehler")).toHaveValue("brian");
  await page.getByTestId("speaker-swap-apply").click();
  await expect(page.locator("textarea").first()).toHaveValue("<Emma> Good day.\n<Brian> Hello everyone.");
});

test("im Reiter Übersetzung gibt es das Menü mit Skript prüfen und Sprecher tauschen", async ({ page }) => {
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await page.getByTestId("tts-action-menu-translation").click();
  await expect(page.getByTestId("script-check-run")).toBeVisible();
  await expect(page.getByTestId("speaker-swap-open")).toBeVisible();
  await expect(page.getByTestId("autotag-open")).toHaveCount(0);
});

test("im Reiter KI-Dokumente gibt es das Menü, den Erstellen-Dialog und den Fortschritt", async ({ page }) => {
  await open(page);
  await page.getByRole("tab", { name: "KI-Dokumente" }).click();
  await page.getByTestId("tts-action-menu-summary").click();
  await expect(page.getByTestId("script-check-run")).toBeVisible();
  await expect(page.getByTestId("speaker-swap-open")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("kidocs-empty")).toBeVisible();

  // Neu erstellen: Quelle und Vorlage wählen, Laufzeit nur als Schätzung.
  await page.getByTestId("tts-action-summarize").click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Neues KI-Dokument");
  await expect(page.getByTestId("kidoc-src-book")).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByTestId("kidoc-src-selection")).toBeDisabled();
  await page.getByTestId("kidoc-tpl-search").fill("lern");
  await expect(page.getByTestId("kidoc-tpl-builtin:eine_seite")).toHaveCount(0);
  await page.getByTestId("kidoc-tpl-search").fill("");
  await page.getByTestId("kidoc-tpl-builtin:eine_seite").click();
  await expect(page.getByTestId("kidoc-estimate")).toContainText("Schätzung");
  await page.getByTestId("kidoc-create").click();
  await expect(dialog).toHaveCount(0);

  // Erstellung läuft: als eigene Karte mit Schritten, getrennt vom Hörfortschritt.
  await emit(page, "book-ai-progress", { page_id: "p1", kind: "summary", done: 1, total: 3 });
  await expect(page.getByTestId("kidocs-running")).toContainText("1 von 3 Schritten");
  const call = (await calls(page)).filter(([c]) => c === "book_ai_summarize").at(-1)!;
  expect(call[1]).toMatchObject({
    pageId: "p1",
    source: { kind: "book" },
    templateId: "builtin:eine_seite",
    // lva#217: vorbelegt mit der App-Sprache.
    targetLang: "de",
  });

  const doc = {
    id: "01JAAAAAAAAAAAAAAAAAAAAAAA",
    title: "Eine Seite – Ganzes Buch",
    template_id: "builtin:eine_seite",
    template_title: "Eine Seite",
    source: { kind: "book" },
    source_label: "Ganzes Buch",
    created_ms: 1,
    modified_ms: 1,
    words: 4,
    model: "ollama/x",
  };
  await page.evaluate((d) => {
    (window as unknown as { __kidocs: unknown[] }).__kidocs = [d];
  }, doc);
  await finish(page, "book_ai_summarize", doc);

  // Fertig: das Dokument öffnet sich im selben Reader, der Weg zurück ist sichtbar.
  await expect(page.getByTestId("kidoc-head")).toContainText("Eine Seite – Ganzes Buch");
  await expect(page.getByText("Kurz gesagt: alles gut.").first()).toBeVisible();
  await page.getByTestId("kidoc-back").click();
  const card = page.getByTestId(`kidocs-card-${doc.id}`);
  await expect(card).toContainText("noch nicht gehört");
  await expect(card).toContainText("Überblick · Ganzes Buch");
});

test("ein Lesefehler zeigt die Seite nicht leer und speichert nichts, bis sie wieder geladen ist (lva#1250)", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__loadFails = 1;
    w.__pageState = JSON.stringify({ text: "Gespeicherter Text der Seite.", tab: "original" });
  });
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  const fehler = page.getByTestId("page-load-error");
  await expect(fehler).toContainText("nicht gelesen");
  // Weder Editor noch Leseansicht, solange die Seite nicht geladen ist.
  // Editor und Leseansicht bleiben eingehängt, aber verborgen und gesperrt.
  await expect(page.getByTestId("page-content")).toBeHidden();
  await expect(page.locator("textarea:visible")).toHaveCount(0);
  await page.waitForTimeout(900);
  expect((await calls(page)).filter(([c]) => c === "page_state_save")).toHaveLength(0);
  await page.getByTestId("page-load-retry").click();
  // Wieder geladen: der gespeicherte Text erscheint (eine Seite mit Text öffnet zum Lesen).
  await expect(page.getByText("Gespeicherter Text der Seite.").first()).toBeVisible();
  await expect(fehler).toHaveCount(0);
});

test("Wechsel zu einer Seite mit Lesefehler: kein Text der vorigen Seite, nichts für sie gespeichert (lva#1250)", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__pages = [
      { id: "pa", title: "Seite A" },
      { id: "pb", title: "Seite B" },
    ];
    w.__pageStates = {
      pa: JSON.stringify({ text: "Nur auf Seite A.", tab: "original" }),
      pb: JSON.stringify({ text: "Text von B.", tab: "original" }),
    };
    w.__loadFailsFor = { pb: 100 };
  });
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  await expect(page.getByText("Nur auf Seite A.").first()).toBeVisible();
  await page.locator(".tts-pages__list").getByText("Seite B", { exact: true }).first().click();
  await expect(page.getByTestId("page-load-error")).toBeVisible();
  await expect(page.getByText("Nur auf Seite A.").filter({ visible: true })).toHaveCount(0);
  // Editor und Leseansicht bleiben eingehängt, aber verborgen und gesperrt.
  await expect(page.getByTestId("page-content")).toBeHidden();
  await expect(page.locator("textarea:visible")).toHaveCount(0);
  await page.waitForTimeout(900);
  const saves = (await calls(page)).filter(
    ([c, a]) => c === "page_state_save" && (a as { id?: string }).id === "pb",
  );
  expect(saves).toHaveLength(0);
  // Auch „Zusammenfassen“ und Übersetzen sind gesperrt.
  await page.getByRole("tab", { name: "KI-Dokumente" }).click().catch(() => undefined);
  await page.waitForTimeout(300);
  expect(
    (await calls(page)).filter(
      ([c, a]) => c === "page_state_save" && (a as { id?: string }).id === "pb",
    ),
  ).toHaveLength(0);
});

// lva#1250 (Codex zu #1251): Ein Auftrag, der auf Seite A beginnt, ändert Seite B
// nicht, auch wenn deren Text gleich ist. A ist anfangs leer, damit der Editor
// offen ist; B wird mit `textB` geladen.
const zweiSeiten = async (page: Page, textB: string) => {
  await page.addInitScript((b) => {
    const w = window as unknown as Record<string, unknown>;
    w.__pages = [
      { id: "pa", title: "Seite A" },
      { id: "pb", title: "Seite B" },
    ];
    w.__pageStates = {
      pa: JSON.stringify({ text: "", tab: "original" }),
      pb: JSON.stringify({ text: b, tab: "original" }),
    };
  }, textB);
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  return page.locator("textarea").first();
};
const zuB = async (page: Page) => {
  await page.locator(".tts-pages__list").getByText("Seite B", { exact: true }).first().click();
  await expect
    .poll(async () =>
      (await calls(page)).some(
        ([c, a]) => c === "page_state_load" && (a as { id?: string }).id === "pb",
      ),
    )
    .toBe(true);
  await page.waitForTimeout(300);
};
const gespeichertFuerB = async (page: Page, teil: string) =>
  (await calls(page)).filter(
    ([c, a]) =>
      c === "page_state_save" &&
      (a as { id?: string }).id === "pb" &&
      JSON.stringify(a).includes(teil),
  );

test("eine verspätete Fortschrittsabfrage der Übersetzung von Seite A ändert Seite B nicht (lva#1250)", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__jobs = true;
    w.__holdJobFor = "Seite A";
    w.__pages = [
      { id: "pa", title: "Seite A" },
      { id: "pb", title: "Seite B" },
    ];
    w.__pageStates = {
      pa: JSON.stringify({ text: "Text auf Seite A.", tab: "original" }),
      pb: JSON.stringify({ text: "Text auf Seite B.", tab: "original" }),
    };
  });
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  await expect
    .poll(async () => (await calls(page)).filter(([c]) => c === "tts_translate_job").length)
    .toBeGreaterThan(0);
  await page.waitForTimeout(300);
  await emit(page, "tts-transform-progress", { kind: "translation", done: 1, total: 4 });
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { __jobSeen?: number }).__jobSeen ?? 0))
    .toBeGreaterThan(1);
  await zuB(page);
  await finish(page, "tts_translate_job", {
    lang: "en",
    textKey: "k",
    done: 2,
    total: 4,
    chapters: 1,
    workers: [],
    partial: "Teilübersetzung von A",
    error: null,
    running: true,
    warnings: [],
  });
  await page.waitForTimeout(900);
  const reiter = page.getByRole("tab", { name: "Übersetzung" });
  if (await reiter.count()) await reiter.first().click();
  await page.waitForTimeout(300);
  await expect(page.getByText("Teilübersetzung von A")).toHaveCount(0);
  await expect(page.locator("textarea:visible")).not.toHaveValue(/Teilübersetzung von A/);
  expect(await gespeichertFuerB(page, "Teilübersetzung von A")).toHaveLength(0);
});

test("eine verspätete Grammatikantwort von Seite A ändert Seite B nicht (lva#1250)", async ({ page }) => {
  const editor = await zweiSeiten(page, "Das sind ein Fehler.");
  await editor.fill("Das sind ein Fehler.");
  await page.getByTestId("editor-menu-ai").click();
  await page.getByTestId("editor-ai-grammar").click();
  await expect.poll(async () => (await calls(page)).some(([c]) => c === "tts_text_assist")).toBe(true);
  await zuB(page);
  await finish(page, "tts_text_assist", "1|Das ist ein Fehler.");
  await page.waitForTimeout(900);
  await expect(page.getByText("Das ist ein Fehler.")).toHaveCount(0);
  expect(await gespeichertFuerB(page, "Das ist ein Fehler.")).toHaveLength(0);
});

test("ein verspätetes Diktat landet nicht auf Seite B, sondern auf einer neuen Seite (lva#1250)", async ({ page }) => {
  await zweiSeiten(page, "Text von B.");
  await page.getByTestId("tts-action-dictate").click();
  await expect.poll(async () => (await calls(page)).some(([c]) => c === "tts_dictate_start")).toBe(true);
  await zuB(page);
  await page.getByTestId("tts-action-dictate").click();
  await finish(page, "tts_dictate_stop", "Diktierter Satz.");
  await expect.poll(async () => (await calls(page)).some(([c]) => c === "pages_create")).toBe(true);
  await page.waitForTimeout(900);
  expect(await gespeichertFuerB(page, "Diktierter Satz.")).toHaveLength(0);
  const neu = (await calls(page)).filter(
    ([c, a]) => c === "page_state_save" && (a as { id?: string }).id === "pn",
  );
  expect(JSON.stringify(neu)).toContain("Diktierter Satz.");
});

test("ein Diktat, das endet, während Seite B noch lädt, landet auf einer neuen Seite (lva#1250)", async ({ page }) => {
  await page.addInitScript(() => {
    (window as unknown as { __loadDelayFor: Record<string, number> }).__loadDelayFor = { pb: 2500 };
  });
  await zweiSeiten(page, "Text von B.");
  await page.getByTestId("tts-action-dictate").click();
  await expect.poll(async () => (await calls(page)).some(([c]) => c === "tts_dictate_start")).toBe(true);
  await page.locator(".tts-pages__list").getByText("Seite B", { exact: true }).first().click();
  await page.getByTestId("tts-action-dictate").click();
  await finish(page, "tts_dictate_stop", "Diktierter Satz.");
  await expect.poll(async () => (await calls(page)).some(([c]) => c === "pages_create")).toBe(true);
  await page.waitForTimeout(3000);
  expect(await gespeichertFuerB(page, "Diktierter Satz.")).toHaveLength(0);
});

test("Rückgängig nach A, B, A setzt nicht den Text von B in A (lva#1250)", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__keepSaves = true;
    w.__pages = [
      { id: "pa", title: "Seite A" },
      { id: "pb", title: "Seite B" },
    ];
    w.__pageStates = {
      pa: JSON.stringify({ text: "Erster Absatz der Seite A, etwas länger.", tab: "original" }),
      pb: JSON.stringify({ text: "Ganz anderer Inhalt auf Seite B.", tab: "original" }),
    };
  });
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  const liste = page.locator(".tts-pages__list");
  await expect(page.getByText("Erster Absatz der Seite A").first()).toBeVisible();
  await page.getByTestId("reader-mode-edit").click();
  await liste.getByText("Seite B", { exact: true }).first().click();
  await expect(page.getByText("Ganz anderer Inhalt auf Seite B.").first()).toBeVisible();
  await liste.getByText("Seite A", { exact: true }).first().click();
  await expect(page.getByText("Erster Absatz der Seite A").first()).toBeVisible();
  if (!(await page.locator("textarea:visible").count()))
    await page.getByTestId("reader-mode-edit").click();
  const editor = page.locator("textarea:visible").first();
  await editor.focus();
  await editor.press("Control+z");
  await page.waitForTimeout(900);
  await expect(editor).not.toHaveValue(/Seite B/);
  // Neu laden: A enthält weiterhin den eigenen Text.
  await page.reload();
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  const gespeichert = await page.evaluate(
    () => (window as unknown as { __pageStates: Record<string, string> }).__pageStates.pa,
  );
  expect(gespeichert).not.toContain("Seite B");
});

test("Grammatik auf A, Wechsel zur Leseansicht und zu B: B bleibt unverändert (lva#1250)", async ({ page }) => {
  await page.addInitScript(() => {
    (window as unknown as { __keepSaves: boolean }).__keepSaves = true;
  });
  const editor = await zweiSeiten(page, "Das sind ein Fehler.");
  await editor.fill("Das sind ein Fehler.");
  await page.getByTestId("editor-menu-ai").click();
  await page.getByTestId("editor-ai-grammar").click();
  await expect.poll(async () => (await calls(page)).some(([c]) => c === "tts_text_assist")).toBe(true);
  await page.getByTestId("reader-mode-read").click();
  await zuB(page);
  await finish(page, "tts_text_assist", "1|Das ist ein Fehler.");
  await page.waitForTimeout(900);
  const b = await page.evaluate(
    () => (window as unknown as { __pageStates: Record<string, string> }).__pageStates.pb,
  );
  expect(b).not.toContain("Das ist ein Fehler.");
  expect(await gespeichertFuerB(page, "Das ist ein Fehler.")).toHaveLength(0);
});

test("ein verspäteter Webimport landet nicht auf Seite B, sondern auf einer neuen Seite (lva#1250)", async ({ page }) => {
  await zweiSeiten(page, "Text von B.");
  await page.getByTestId("tts-action-add").click();
  await page.getByRole("menuitem", { name: /Webseite laden/ }).click();
  await page.getByPlaceholder("https://beispiel.de/artikel").fill("https://example.org/artikel");
  await page.getByPlaceholder("https://beispiel.de/artikel").press("Enter");
  await expect.poll(async () => (await calls(page)).some(([c]) => c === "tts_extract_url")).toBe(true);
  await zuB(page);
  await finish(page, "tts_extract_url", "# Artikel\n\nInhalt aus dem Netz.");
  await expect.poll(async () => (await calls(page)).some(([c]) => c === "pages_create")).toBe(true);
  await page.waitForTimeout(900);
  expect(await gespeichertFuerB(page, "Inhalt aus dem Netz.")).toHaveLength(0);
});

test("Rückgängig nach dem Seitenwechsel ändert Seite B nicht (lva#1250)", async ({ page }) => {
  await page.addInitScript(() => {
    (window as unknown as { __assist: string }).__assist = "1|Sauberer Text!";
  });
  const editor = await zweiSeiten(page, "Sauberer Text!");
  await editor.fill("Roher Text.");
  await page.getByTestId("tts-action-tidy").click();
  await page.getByTestId("tts-prep-run").click();
  await expect(editor).toHaveValue("Sauberer Text!");
  await zuB(page);
  await page.getByRole("button", { name: "Rückgängig" }).last().click();
  await expect(page.getByText("Inzwischen ist eine andere Seite offen").first()).toBeVisible();
  await page.waitForTimeout(900);
  expect(await gespeichertFuerB(page, "Roher Text.")).toHaveLength(0);
});

test("eine korrigierte Übersetzung wird abgelegt und beim Neuladen nicht überschrieben", async ({ page }) => {
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await page.getByTestId("tts-action-translate").click();
  await finish(page, "tts_translate", "<Erzählerin> Good day.");
  // Das Tausch-Fenster schliessen, dann korrigieren.
  await page.getByRole("button", { name: "Abbrechen" }).last().click();
  const editor = page.locator("textarea").first();
  await editor.fill("<Erzählerin> Good morning, everyone.");
  await expect
    .poll(async () => (await calls(page)).filter(([c]) => c === "tts_store_translation").length)
    .toBeGreaterThan(0);
  const stored = (await calls(page)).filter(([c]) => c === "tts_store_translation").at(-1)!;
  expect(stored[1]).toMatchObject({
    text: ORIGINAL,
    targetLang: "English",
    translation: "<Erzählerin> Good morning, everyone.",
  });
});

test("eine unveränderte maschinelle Übersetzung wird nicht noch einmal abgelegt", async ({ page }) => {
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await page.getByTestId("tts-action-translate").click();
  await finish(page, "tts_translate", "Hello there.");
  await page.waitForTimeout(900);
  const before = (await calls(page)).filter(([c]) => c === "tts_store_translation").length;
  // Unveraenderte maschinelle Uebersetzung: nichts abzulegen.
  expect(before).toBe(0);
});

test("nach dem Übersetzen steht die Sprache als Reiter über dem Feld", async ({ page }) => {
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await expect(page.getByTestId("translation-lang-tabs")).toHaveCount(0);
  await page.getByTestId("tts-action-translate").click();
  await finish(page, "tts_translate", "<Erzählerin> Good day.");
  const tab = page.getByTestId("lang-tab-English");
  await expect(tab).toBeVisible();
  await expect(tab).toHaveAttribute("aria-selected", "true");
});

test("Rückgängig und Wiederherstellen gelten auch in der Übersetzung, mehrere Schritte", async ({ page }) => {
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await page.getByTestId("tts-action-translate").click();
  await finish(page, "tts_translate", "Good day.");
  const editor = page.locator("textarea").first();
  await editor.fill("Good day, everyone.");
  await editor.fill("Good day, everyone. Welcome.");
  await editor.press("Control+z");
  await expect(editor).toHaveValue("Good day, everyone.");
  await editor.press("Control+z");
  await expect(editor).toHaveValue("Good day.");
  await editor.press("Control+y");
  await expect(editor).toHaveValue("Good day, everyone.");
});

test("eine aus dem Speicher geladene Übersetzung lässt sich nicht wegundo-n", async ({ page }) => {
  await page.addInitScript(() => {
    (window as unknown as { __cached: string }).__cached = "Hello there.";
  });
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea").first();
  await expect(editor).toHaveValue("Hello there.");
  await editor.press("Control+z");
  await expect(editor).toHaveValue("Hello there.");
});

const kiDoc = (n: number, tpl: string) => ({
  id: `01JKIDOC${String(n).padStart(18, "0")}`,
  title: `Dokument ${n}`,
  template_id: tpl,
  template_title: tpl.endsWith("lernzettel") ? "Lernzettel" : "Eine Seite",
  source: { kind: "book" },
  source_label: "Ganzes Buch",
  created_ms: 100 - n,
  modified_ms: 1,
  words: 10,
  model: "ollama/x",
});
const manyKiDocs = Array.from({ length: 14 }, (_, i) =>
  kiDoc(i + 1, i % 2 ? "builtin:eine_seite" : "builtin:lernzettel"),
);

test("zurück zu allen KI-Dokumenten behält Filter und Scrollstand", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 640 });
  await page.addInitScript((docs) => {
    (window as unknown as { __kidocs: unknown[] }).__kidocs = docs;
  }, manyKiDocs);
  await open(page);
  await page.getByRole("tab", { name: "KI-Dokumente" }).click();
  await page.getByTestId("kidocs-filter-lernen").click();
  await expect(page.getByTestId("kidocs-filter-lernen")).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator('[data-testid^="kidocs-card-"]')).toHaveCount(7);
  const list = page.getByTestId("kidocs-list");
  await list.evaluate((el) => {
    el.scrollTop = 180;
    el.dispatchEvent(new Event("scroll"));
  });
  const before = await list.evaluate((el) => el.scrollTop);
  expect(before).toBeGreaterThan(0);

  // Ohne Playwrights Hineinscrollen klicken: das verschöbe die Liste vor dem
  // Öffnen, und die Liste merkte sich zu Recht diesen neuen Stand.
  await page.getByTestId(`kidocs-card-${manyKiDocs[6].id}`).locator("button").first().dispatchEvent("click");
  await expect(page.getByTestId("kidoc-head")).toContainText("Dokument 7");
  await page.getByTestId("kidoc-back").click();

  await expect(page.getByTestId("kidocs-filter-lernen")).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator('[data-testid^="kidocs-card-"]')).toHaveCount(7);
  await expect.poll(() => page.getByTestId("kidocs-list").evaluate((el) => el.scrollTop)).toBe(before);
});

test("das vorgelesene KI-Dokument ist in Kopfzeile und Liste gekennzeichnet", async ({ page }) => {
  await page.addInitScript((docs) => {
    (window as unknown as { __kidocs: unknown[] }).__kidocs = docs;
  }, manyKiDocs.slice(0, 2));
  await open(page);
  await page.getByRole("tab", { name: "KI-Dokumente" }).click();
  const id = manyKiDocs[0].id;
  await page.getByTestId(`kidocs-play-${id}`).click();
  await expect(page.getByTestId("kidoc-head")).toContainText("Dokument 1");
  await emit(page, "tts-state-changed", { phase: "speaking", owns_server: false, message: null, server_up: true });
  await expect(page.getByTestId("kidoc-playing")).toHaveText("Wird vorgelesen");
  await page.getByTestId("kidoc-back").click();
  await expect(page.getByTestId(`kidocs-card-${id}`).getByTestId("kidocs-playing")).toBeVisible();
  await expect(page.getByTestId(`kidocs-card-${manyKiDocs[1].id}`).getByTestId("kidocs-playing")).toHaveCount(0);
});

// Begriffe (lva#185): Hervorhebung, Erklärfenster, Erkennungslauf.
const TERM = {
  id: "hallo",
  term: "Hallo",
  variants: [],
  kind: "konzept",
  from_book: "Ein Gruß im Buch.",
  general: "Gängige Begrüßung im Deutschen.",
  chapter: "Kapitel 1",
  user_edited: false,
  hidden: false,
};
const withTerms = async (page: Page, hits: { start: number; end: number }[]) => {
  await page.addInitScript(
    ([term, hits]) => {
      const w = window as unknown as Record<string, unknown>;
      w.__terms = [term];
      w.__hits = (hits as { start: number; end: number }[]).map((h) => ({ term_id: "hallo", page: 12, ...h }));
    },
    [TERM, hits] as const,
  );
};
const HALLO = { start: ORIGINAL.indexOf("Hallo"), end: ORIGINAL.indexOf("Hallo") + 5 };

test("Begriffe sind gepunktet unterstrichen, das Erklärfenster pausiert, liest vor und setzt fort", async ({ page }) => {
  // Eine veraltete Fundstelle (Text passt nicht mehr) wird nicht markiert.
  await withTerms(page, [HALLO, { start: 0, end: 5 }]);
  await open(page);
  await page.getByTestId("reader-mode-read").click();
  const mark = page.locator(".reader-term[role=button]");
  await expect(mark).toHaveCount(1);
  await expect(mark).toHaveText("Hallo");
  await expect(mark).toHaveCSS("text-decoration-style", "dotted");

  // Vorlesen läuft: Klick hält an und liest die Erklärung.
  await emit(page, "tts-state-changed", { phase: "speaking", owns_server: false, message: null, server_up: true });
  await mark.click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Hallo");
  await expect(page.getByTestId("term-from-book")).toHaveText("Ein Gruß im Buch.");
  await expect(page.getByTestId("term-general")).toHaveText("Gängige Begrüßung im Deutschen.");
  await expect(dialog).toContainText("nicht geprüft");
  await expect(dialog).toContainText("Buchseite 12");
  await expect(dialog).toContainText("Aus dem Buch, zusammengefasst");
  await expect(page.getByTestId("term-continue")).toBeFocused();
  let log = await calls(page);
  expect(log.some(([c]) => c === "tts_cancel")).toBe(true);
  const spoken = log.filter(([c]) => c === "tts_speak_text").at(-1)!;
  expect(JSON.stringify(spoken[1])).toContain("Allgemeines Modellwissen, nicht geprüft");
  expect(log.some(([c]) => c === "tts_speak_text_from")).toBe(false);

  // „Mehr erfahren“: Wikipedia in der Sprache der Oberfläche.
  await page.getByTestId("term-more").click();
  log = await calls(page);
  const opened = log.filter(([c]) => c === "plugin:opener|open_url").at(-1)!;
  expect(JSON.stringify(opened[1])).toContain("https://de.wikipedia.org/w/index.php?search=Hallo");
  // „In Notizen“ kommt erst mit B5 (Codex: bis dahin ausblenden).
  await expect(page.getByTestId("term-notes")).toHaveCount(0);

  // Eigene Suchadresse: aufklappbar, mit konkreter Fehlermeldung.
  await page.getByTestId("term-search-toggle").click();
  await expect(page.getByTestId("term-search-toggle")).toHaveAttribute("aria-expanded", "true");
  await page.getByTestId("term-search-custom").check();
  await expect(page.getByTestId("term-search-error")).toHaveText("Bitte eine Adresse eingeben.");
  await expect(page.getByTestId("term-more")).toBeDisabled();
  await page.getByTestId("term-search-url").fill("https://{q}.example.org/");
  await expect(page.getByTestId("term-search-error")).toContainText("Servernamen");
  await page.getByTestId("term-search-url").fill("https://example.org/suche?q={q}");
  await expect(page.getByTestId("term-search-error")).toHaveCount(0);
  await page.getByTestId("term-search-wikipedia").check();

  // Weiterlesen: an der unterbrochenen Stelle.
  await expect(page.getByTestId("term-continue")).toHaveText("Weiterlesen");
  await page.getByTestId("term-continue").click();
  await expect(dialog).toHaveCount(0);
  log = await calls(page);
  expect(log.some(([c]) => c === "tts_speak_text_from")).toBe(true);
});

test("Erklärfenster per Tastatur: Enter öffnet, Escape schließt; Vorlesen abschaltbar", async ({ page }) => {
  await withTerms(page, [HALLO]);
  await open(page);
  await page.getByTestId("reader-mode-read").click();
  const mark = page.locator(".reader-term[role=button]");
  await expect(mark).toHaveCount(1);
  await mark.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toBeVisible();
  // Nichts lief: der Knopf liest ab dem Begriff.
  await expect(page.getByTestId("term-continue")).toHaveText("Hier vorlesen");
  await page.getByTestId("term-autoread").uncheck();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const before = (await calls(page)).filter(([c]) => c === "tts_speak_text").length;
  await mark.click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.waitForTimeout(200);
  const after = (await calls(page)).filter(([c]) => c === "tts_speak_text").length;
  expect(after).toBe(before);
});

test("die Hervorhebung lässt sich ausblenden, die Erkennung läuft auf Knopfdruck", async ({ page }) => {
  await withTerms(page, [HALLO]);
  await open(page);
  await page.getByTestId("reader-mode-read").click();
  await expect(page.locator(".reader-term")).toHaveCount(1);
  await page.getByTestId("reader-terms").click();
  await expect(page.getByTestId("reader-terms-status")).toHaveText("1 Begriff in diesem Buch");
  await page.getByTestId("reader-terms-highlight").click();
  await expect(page.locator(".reader-term")).toHaveCount(0);

  await page.getByTestId("reader-terms-extract").click();
  await emit(page, "book-ai-progress", { page_id: "p1", kind: "terms", done: 2, total: 5 });
  await page.getByTestId("reader-terms").click();
  await expect(page.getByTestId("reader-terms-status")).toHaveText("Erkenne Begriffe: Kapitel 2 von 5");
  await page.getByTestId("reader-terms-cancel").click();
  expect((await calls(page)).some(([c]) => c === "book_ai_cancel")).toBe(true);
  await finish(page, "book_ai_terms_extract", null, "book_ai:cancelled");
  await expect(page.getByTestId("reader-terms-running")).toHaveCount(0);
});

// Codex-Hinweise zu B2: alle 20 Vorlagen im Dialog, mobile Ziele mindestens 44 px.
test("Erstellen-Dialog zeigt alle 20 Vorlagen; mobil sind alle Ziele mindestens 44 px hoch", async ({ page }) => {
  const cats = ["ueberblick", "lernen", "analyse", "anwenden"];
  const templates = Array.from({ length: 20 }, (_, i) => ({
    id: `builtin:v${i}`,
    title: `Vorlage ${i + 1}`,
    category: cats[i % 4],
    description: "Beschreibung.",
    context: "",
    sections: [],
    target_words: 400,
    form: "Prose",
    audience: "allgemein",
    builtin: true,
  }));
  await page.addInitScript((t) => {
    (window as unknown as { __templates: unknown[] }).__templates = t;
  }, templates);
  await open(page);
  await page.getByRole("tab", { name: "KI-Dokumente" }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByTestId("kidocs-new").click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Neues KI-Dokument");
  await expect(page.locator("[data-testid^=kidoc-tpl-builtin]")).toHaveCount(20);
  const targets = dialog.locator("button:visible, input:visible");
  const n = await targets.count();
  expect(n).toBeGreaterThan(20);
  for (let i = 0; i < n; i++) {
    const box = await targets.nth(i).boundingBox();
    if (!box) continue;
    expect(box.height, `Ziel ${i}`).toBeGreaterThanOrEqual(44);
  }
});

test("Erklärfenster und Lese-Werkzeugleiste: mobil alle Ziele mindestens 44 × 44 px", async ({ page }) => {
  await withTerms(page, [HALLO]);
  await open(page);
  await page.getByTestId("reader-mode-read").click();
  await page.setViewportSize({ width: 390, height: 844 });
  const toolbar = page.getByTestId("reader-toolbar").locator("button:visible");
  const nt = await toolbar.count();
  expect(nt).toBeGreaterThan(4);
  for (let i = 0; i < nt; i++) {
    const box = await toolbar.nth(i).boundingBox();
    if (!box) continue;
    expect(box.height, `Leiste ${i}`).toBeGreaterThanOrEqual(44);
    expect(box.width, `Leiste ${i}`).toBeGreaterThanOrEqual(44);
  }
  await page.locator(".reader-term[role=button]").first().click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeVisible();
  await page.getByTestId("term-search-toggle").click();
  const targets = dialog.locator("button:visible, label:visible, input[type=text]:visible");
  const n = await targets.count();
  expect(n).toBeGreaterThan(6);
  for (let i = 0; i < n; i++) {
    const box = await targets.nth(i).boundingBox();
    if (!box) continue;
    expect(box.height, `Ziel ${i}`).toBeGreaterThanOrEqual(44);
    expect(box.width, `Ziel ${i}`).toBeGreaterThanOrEqual(44);
  }
});

// Kurzbuch (lva#205): Überblick neben dem Text, Vorlesen ab einer Kernaussage.
const KURZBUCH = [
  "## Worum es geht",
  "",
  "Ein Buch über Routinen und wie sie entstehen.",
  "",
  "## Für wen",
  "",
  "- Menschen mit guten Vorsätzen",
  "- Teams",
  "- Lernende",
  "",
  "## Kleiner Anfang: Eine Routine beginnt mit zwei Minuten.",
  "",
  "Wie fängt man an? Klein. ".repeat(20),
  "",
  "## Rückfall: Ein verpasster Tag ist kein Scheitern.",
  "",
  "Was tun nach einem schlechten Tag? Weitermachen. ".repeat(20),
  "",
  "## Fazit",
  "",
  "Kleine Schritte tragen weit.",
].join("\n");

test("ein Kurzbuch zeigt Überblick und Kernaussagen und liest ab einer Kernaussage vor", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1920, height: 1000 });
  const doc = {
    ...kiDoc(1, "builtin:kurzbuch"),
    title: "Kurzbuch – Ganzes Buch",
    template_title: "Kurzbuch",
  };
  await page.addInitScript(
    ([docs, text]) => {
      const w = window as unknown as Record<string, unknown>;
      w.__kidocs = docs;
      w.__docText = text;
    },
    [[doc], KURZBUCH] as const,
  );
  await open(page);
  await page.getByRole("tab", { name: "KI-Dokumente" }).click();
  await page
    .getByTestId(`kidocs-card-${doc.id}`)
    .locator("button")
    .first()
    .click();
  await page
    .getByRole("group", { name: "Ansicht" })
    .getByRole("button", { name: "Lesen" })
    .click();
  const panel = page.getByRole("complementary", {
    name: "Überblick des Kurzbuchs",
  });
  await expect(panel).toBeVisible();
  await expect(panel).toContainText("2 Kernaussagen");
  await expect(panel).toContainText("Für wen");
  await expect(panel.getByRole("listitem")).toHaveCount(
    2 + 3 /* Für wen */ + 1 /* Fazit */,
  );
  await page.screenshot({
    path: "docs/vorschau/buch-ki-b7/03-app-kurzbuch.png",
  });
  // Schmaler Bereich (Seiten- und Werkzeugspalte offen): Überblick darüber,
  // zugeklappt, damit der Lesetext Platz behält.
  await page.setViewportSize({ width: 1280, height: 800 });
  await expect(panel).toBeVisible();
  const toggle = panel.getByRole("button", {
    name: "Kernaussagen und Details zeigen",
  });
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(panel.getByRole("list", { name: "Kernaussagen" })).toBeHidden();
  await page.screenshot({
    path: "docs/vorschau/buch-ki-b7/04-app-kurzbuch-schmal.png",
  });
  await toggle.click();
  await expect(panel.getByRole("list", { name: "Kernaussagen" })).toBeVisible();
  const before = (await calls(page)).length;
  await panel
    .getByRole("button", { name: "Kernaussage 2 von 2 vorlesen" })
    .click();
  await expect
    .poll(async () =>
      (await calls(page)).slice(before).some(([c]) => c.startsWith("tts_")),
    )
    .toBe(true);
});

// Rahmen bleibt stehen (Patrick 02.11.): Gehörte Kernaussagen tragen ein
// unsichtbares „Gehört.“ (sr-only, absolut). Tief unten in der Liste ragte es
// aus dem Scrollbereich und machte das Dokument scrollbar – eine zweite
// Scrollleiste ganz rechts schob Titelleiste und Navigation mit; mit
// „Wach halten“ wanderte derselbe Überhang in die Lesespalte. Nur die
// Inhaltsbereiche dürfen scrollen.
const KURZBUCH_LANG = [
  "## Worum es geht",
  "",
  "Ein Buch über Geld und Vermögen. ".repeat(6),
  "",
  "## Für wen",
  "",
  "- Angestellte",
  "- Selbständige",
  "",
  ...Array.from({ length: 12 }, (_, i) => [
    `## Schlagwort ${i + 1}: Eine lange Kernaussage, die in der schmalen Spalte über mehrere Zeilen umbricht.`,
    "",
    "Ein Absatz, der vorgelesen wird und die Seite füllt. ".repeat(12),
    "",
  ]).flat(),
  "## Fazit",
  "",
  "Kleine Schritte tragen weit.",
].join("\n");

const shellStill = async (page: Page, label: string) => {
  // Abnahmebilder nur auf Wunsch (LVA_SHOTS=Ordner).
  if (process.env.LVA_SHOTS)
    await page.screenshot({
      path: `${process.env.LVA_SHOTS}/${label.replace(/\s+/g, "-")}.png`,
    });
  const m = await page.evaluate(() => {
    const doc = document.scrollingElement as HTMLElement;
    const frame = document.querySelector<HTMLElement>(".reader-frame");
    const fill = document.querySelector<HTMLElement>(".workspace-main--fill");
    return {
      docOver: doc.scrollHeight - doc.clientHeight,
      docTop: doc.scrollTop,
      titlebarTop: document.querySelector(".lv-titlebar")!.getBoundingClientRect().top,
      // Breit füllt die Lesespalte ihren Bereich und scrollt nicht als Ganzes;
      // schmal (≤ 1100 px) scrollt der Hauptbereich, die Spalte wächst mit.
      frameOver:
        frame && fill && getComputedStyle(fill).overflowY === "hidden"
          ? frame.scrollHeight - frame.clientHeight
          : 0,
      frameTop: frame?.scrollTop ?? 0,
    };
  });
  expect(m.docOver, `${label}: Dokument ragt über das Fenster`).toBeLessThanOrEqual(0);
  expect(m.docTop, `${label}: Dokument gescrollt`).toBe(0);
  expect(m.titlebarTop, `${label}: Titelleiste verschoben`).toBe(0);
  expect(m.frameOver, `${label}: Lesespalte scrollbar`).toBeLessThanOrEqual(1);
  expect(m.frameTop, `${label}: Lesespalte gescrollt`).toBe(0);
};

test("Kurzbuch mit gehörten Kernaussagen: Dokument und Rahmen scrollen nie (1440 und 390 px)", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const doc = {
    ...kiDoc(1, "builtin:kurzbuch"),
    title: "Kurzbuch – Ganzes Buch",
    template_title: "Kurzbuch",
  };
  const heard = Array.from({ length: 12 }, (_, i) =>
    titleId(
      `Schlagwort ${i + 1}: Eine lange Kernaussage, die in der schmalen Spalte über mehrere Zeilen umbricht.`,
    ),
  );
  await page.addInitScript(
    ([docs, text, key, heard]) => {
      const w = window as unknown as Record<string, unknown>;
      w.__kidocs = docs;
      w.__docText = text;
      window.localStorage.setItem(
        key as string,
        JSON.stringify({ heard, updated: Date.now() }),
      );
    },
    [[doc], KURZBUCH_LANG, `lva.ui.progress.kurzbuch:p1:${doc.id}`, heard] as const,
  );
  await open(page);
  await page.getByRole("tab", { name: "KI-Dokumente" }).click();
  await page.getByTestId(`kidocs-card-${doc.id}`).locator("button").first().click();
  await page
    .getByRole("group", { name: "Ansicht" })
    .getByRole("button", { name: "Lesen" })
    .click();
  const panel = page.getByRole("complementary", { name: "Überblick des Kurzbuchs" });
  await expect(panel).toBeVisible();
  await expect(panel.locator(".kurzbuch__text .sr-only")).toHaveCount(12);
  await shellStill(page, "1440");
  // „Wach halten“ verschiebt die Lesespalte; der Rahmen bleibt trotzdem stehen.
  await page.getByTestId("reader-keep-awake").click();
  await shellStill(page, "1440 wach");
  // Fokus und scrollIntoView ganz unten in der Liste dürfen nur die Liste bewegen.
  const toggle = panel.getByRole("button", { name: "Kernaussagen und Details zeigen" });
  if (await toggle.isVisible()) await toggle.click();
  await panel.getByRole("button", { name: "Kernaussage 12 von 12 vorlesen" }).focus();
  await page.evaluate(() =>
    document.querySelector(".kurzbuch__item:last-child")?.scrollIntoView({ block: "end" }),
  );
  await shellStill(page, "1440 Fokus unten");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(panel).toBeVisible();
  await page.evaluate(() =>
    document.querySelector(".kurzbuch__item:last-child")?.scrollIntoView({ block: "end" }),
  );
  await shellStill(page, "390");
});

// Patrick 02.11.2026: das Kurzbuch öffnete immer im Bearbeiten-Modus. Ein
// geöffnetes Dokument zeigt die gemerkte Ansicht (Standard: Lesen).
const kurzbuchDoc = {
  ...kiDoc(1, "builtin:kurzbuch"),
  title: "Kurzbuch – Ganzes Buch",
  template_title: "Kurzbuch",
};
const kurzbuchPanel = (page: Page) =>
  page.getByRole("complementary", { name: "Überblick des Kurzbuchs" });
const viewButton = (page: Page, name: "Lesen" | "Bearbeiten") =>
  page.getByRole("group", { name: "Ansicht" }).getByRole("button", { name });
const openKurzbuchCard = (page: Page) =>
  page.getByTestId(`kidocs-card-${kurzbuchDoc.id}`).locator("button").first().click();

test("das Kurzbuch öffnet in der gemerkten Ansicht, auch nach Zurück und Wiederöffnen", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1920, height: 1000 });
  await page.addInitScript(
    ([docs, text]) => {
      const w = window as unknown as Record<string, unknown>;
      w.__kidocs = docs;
      w.__docText = text;
    },
    [[kurzbuchDoc], KURZBUCH] as const,
  );
  await open(page);
  await page.getByRole("tab", { name: "KI-Dokumente" }).click();
  await openKurzbuchCard(page);
  // Ohne Klick auf „Lesen“: die Standardansicht gilt.
  await expect(kurzbuchPanel(page)).toBeVisible();
  await expect(viewButton(page, "Lesen")).toHaveAttribute("aria-pressed", "true");
  // Bearbeiten wählen, zurück zur Liste, wieder öffnen: bleibt Bearbeiten.
  await viewButton(page, "Bearbeiten").click();
  await expect(kurzbuchPanel(page)).toHaveCount(0);
  await page.getByTestId("kidoc-head").getByRole("button").first().click();
  await openKurzbuchCard(page);
  await expect(page.getByTestId("kidoc-head")).toBeVisible();
  await expect(viewButton(page, "Bearbeiten")).toHaveAttribute("aria-pressed", "true");
  await expect(kurzbuchPanel(page)).toHaveCount(0);
  // Und Lesen wieder gewählt: bleibt Lesen.
  await viewButton(page, "Lesen").click();
  await page.getByTestId("kidoc-head").getByRole("button").first().click();
  await openKurzbuchCard(page);
  await expect(kurzbuchPanel(page)).toBeVisible();
});

test("ein beim Start offenes Kurzbuch steht im Lesemodus", async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 1000 });
  await page.addInitScript(
    ([docs, text, state]) => {
      const w = window as unknown as Record<string, unknown>;
      w.__kidocs = docs;
      w.__docText = text;
      w.__pageState = state;
    },
    [
      [kurzbuchDoc],
      KURZBUCH,
      JSON.stringify({ text: ORIGINAL, tab: "summary", kiDoc: kurzbuchDoc.id }),
    ] as const,
  );
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  await expect(kurzbuchPanel(page)).toBeVisible();
  await expect(viewButton(page, "Lesen")).toHaveAttribute("aria-pressed", "true");
});

test("ein umgeschriebenes Kurzbuch ohne Gliederung bleibt eine normale Dokumentansicht", async ({
  page,
}) => {
  const doc = {
    ...kiDoc(1, "builtin:kurzbuch"),
    title: "Kurzbuch – Ganzes Buch",
  };
  await page.addInitScript(
    ([docs]) => {
      const w = window as unknown as Record<string, unknown>;
      w.__kidocs = docs;
      w.__docText = "Nur noch Fließtext ohne Überschriften.";
    },
    [[doc]] as const,
  );
  await open(page);
  await page.getByRole("tab", { name: "KI-Dokumente" }).click();
  await page
    .getByTestId(`kidocs-card-${doc.id}`)
    .locator("button")
    .first()
    .click();
  await expect(page.getByTestId("kidoc-head")).toContainText(
    "Kurzbuch – Ganzes Buch",
  );
  await page
    .getByRole("group", { name: "Ansicht" })
    .getByRole("button", { name: "Lesen" })
    .click();
  await expect(
    page.getByRole("complementary", { name: "Überblick des Kurzbuchs" }),
  ).toHaveCount(0);
});

// lva#217: Sprache des Ergebnisses wählbar, z. B. ein deutsches Kurzbuch zu
// einem englischen Buch; die Sprache steht am Ergebnis.
const KURZBUCH_EN = [
  "## What it is about",
  "",
  "A book about habits and how they form.",
  "",
  "## Who it is for",
  "",
  "- People with good intentions",
  "- Teams",
  "- Learners",
  "",
  "## Small start: A habit begins with two minutes.",
  "",
  "How do you start? Small. ".repeat(20),
  "",
  "## Relapse: One missed day is not failure.",
  "",
  "What to do after a bad day? Keep going. ".repeat(20),
  "",
  "## Conclusion",
  "",
  "Small steps carry far.",
].join("\n");

test("im Erstellen-Dialog ist die Sprache des Ergebnisses wählbar (lva#217)", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await open(page);
  await page.getByRole("tab", { name: "KI-Dokumente" }).click();
  await page.getByTestId("tts-action-summarize").click();
  const dialog = page.getByRole("dialog");
  const lang = dialog.getByRole("combobox", { name: "Sprache" });
  await expect(page.getByTestId("kidoc-lang")).toContainText("Deutsch");
  await lang.click();
  await expect(page.getByRole("option", { name: "Wie das Buch" })).toBeVisible();
  await page.getByRole("option", { name: "English" }).click();
  await expect(page.getByTestId("kidoc-lang")).toContainText("English");
  await page.screenshot({
    path: "docs/vorschau/kurzbuch-sprache/01-dialog-1440.png",
  });
  await page.getByTestId("kidoc-create").click();
  const call = (await calls(page))
    .filter(([c]) => c === "book_ai_summarize")
    .at(-1)!;
  expect(call[1]).toMatchObject({ targetLang: "en" });
  // Fertigmeldung bei 390 px (Codex): Belegbild mit sichtbarer Meldung.
  await page.setViewportSize({ width: 390, height: 844 });
  await finish(page, "book_ai_summarize", kiDoc(1, "builtin:eine_seite"));
  const toast = page.locator("[data-sonner-toast]");
  await expect(toast).toBeVisible();
  await expect(toast).toContainText("ist fertig");
  // Einblendung abwarten, damit das Belegbild die fertige Meldung zeigt.
  await page.waitForTimeout(600);
  // Die Meldung darf den Knopf zum Erstellen nicht verdecken (Codex): beide
  // sichtbar, Rechtecke ueberlappen nicht.
  const createBtn = page.getByTestId("tts-action-summarize");
  await createBtn.scrollIntoViewIfNeeded();
  await expect(createBtn).toBeVisible();
  await expect(toast).toBeVisible();
  const b = (await createBtn.boundingBox())!;
  const m = (await toast.boundingBox())!;
  expect(b.y + b.height <= m.y || m.y + m.height <= b.y || b.x + b.width <= m.x || m.x + m.width <= b.x).toBe(true);
  expect(b.y + b.height).toBeLessThanOrEqual(844);
  // Unverdeckt anklickbar: an der Knopfmitte liegt der Knopf selbst oben,
  // weder Meldung noch Spielerleiste (Codex).
  expect(
    await createBtn.evaluate((el) => {
      const r = el.getBoundingClientRect();
      const top = document.elementFromPoint(
        r.x + r.width / 2,
        r.y + r.height / 2,
      );
      return !!top && (top === el || el.contains(top));
    }),
  ).toBe(true);
  await page.screenshot({
    path: "docs/vorschau/kurzbuch-sprache/08-fertigmeldung-390.png",
  });

  // Die Wahl gilt als Vorbelegung für das nächste Mal. Der Dialog räumt
  // alte Meldungen ab, damit sie seine Knöpfe nicht verdecken (Codex).
  await page.getByTestId("tts-action-summarize").click();
  await expect(toast).toHaveCount(0);
  await expect(page.getByTestId("kidoc-lang")).toContainText("English");
  await page.screenshot({
    path: "docs/vorschau/kurzbuch-sprache/02-dialog-390.png",
  });
  await lang.click();
  await page.getByRole("option", { name: "Wie das Buch" }).click();
  await page.getByTestId("kidoc-create").click();
  const again = (await calls(page))
    .filter(([c]) => c === "book_ai_summarize")
    .at(-1)!;
  expect(again[1]).toMatchObject({ targetLang: null });
});

test("ein englisches Kurzbuch wird erkannt und zeigt seine Sprache (lva#217)", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const doc = {
    ...kiDoc(1, "builtin:kurzbuch"),
    title: "Kurzbuch – Ganzes Buch",
    template_title: "Kurzbuch",
    language: "en",
  };
  await page.addInitScript(
    ([docs, text]) => {
      const w = window as unknown as Record<string, unknown>;
      w.__kidocs = docs;
      w.__docText = text;
    },
    [[doc], KURZBUCH_EN] as const,
  );
  await open(page);
  await page.getByRole("tab", { name: "KI-Dokumente" }).click();
  const card = page.getByTestId(`kidocs-card-${doc.id}`);
  await expect(card).toContainText("Ganzes Buch · English");
  await card.locator("button").first().click();
  await expect(page.getByTestId("kidoc-head")).toContainText(
    "Kurzbuch · Ganzes Buch · English",
  );
  await page
    .getByRole("group", { name: "Ansicht" })
    .getByRole("button", { name: "Lesen" })
    .click();
  const panel = page.getByRole("complementary", {
    name: "Überblick des Kurzbuchs",
  });
  await expect(panel).toContainText("2 Kernaussagen");
  await expect(page.getByTestId("kurzbuch-lang")).toHaveText(
    "Sprache: English",
  );
  await page.screenshot({
    path: "docs/vorschau/kurzbuch-sprache/03-kurzbuch-englisch-1440.png",
  });
});

// lva#217 (Codex): lange Titel brechen in Leiste und Überlaufmenü um, hell
// und dunkel, statt mit „…“ zu enden.
const LONG_TITLE =
  "Obstacles and action: Fear, cynicism, laziness, bad habits and arrogance hold people back, and a strong reason helps";
const KURZBUCH_LONG = KURZBUCH_EN.replace(
  "Relapse: One missed day is not failure.",
  LONG_TITLE,
);

for (const theme of ["light", "dark"] as const) {
  test(`ein langer Kernaussagen-Titel bricht in der Wiedergabe um (${theme}, lva#217)`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1920, height: 1000 });
    const doc = {
      ...kiDoc(1, "builtin:kurzbuch"),
      title: "Kurzbuch – Ganzes Buch",
      template_title: "Kurzbuch",
      language: "en",
    };
    await page.addInitScript(
      ([docs, text, theme]) => {
        const w = window as unknown as Record<string, unknown>;
        w.__kidocs = docs;
        w.__docText = text;
        w.__theme = theme;
      },
      [[doc], KURZBUCH_LONG, theme] as const,
    );
    await open(page);
    await page.getByRole("tab", { name: "KI-Dokumente" }).click();
    await page.getByTestId(`kidocs-card-${doc.id}`).locator("button").first().click();
    await page
      .getByRole("group", { name: "Ansicht" })
      .getByRole("button", { name: "Lesen" })
      .click();
    const panel = page.getByRole("complementary", { name: "Überblick des Kurzbuchs" });
    await expect(panel).toContainText(LONG_TITLE.split(": ")[1]);
    await panel.getByRole("button", { name: "Kernaussage 2 von 2 vorlesen" }).click();
    await expect
      .poll(async () => (await calls(page)).some(([c]) => c.startsWith("tts_speak")))
      .toBe(true);
    await emit(page, "tts-speak-progress", { position: 9, total: 30 });
    await emit(page, "tts-current-sentence", {
      context: "speak",
      index: 9,
      text: "What to do after a bad day? Keep going.",
    });
    const chapter = page.getByTestId("reader-chapter");
    await expect(chapter).toHaveText(LONG_TITLE);
    // Vollständig sichtbar: kein Abschneiden in der Leiste.
    const cut = await chapter
      .locator(".reader-player__chapter-text")
      .evaluate((el) => el.scrollWidth > el.clientWidth + 1);
    expect(cut).toBe(false);
    await page.screenshot({
      path: `docs/vorschau/kurzbuch-sprache/06-wiedergabe-langer-titel-1920-${theme === "dark" ? "dunkel" : "hell"}.png`,
    });
    await page.setViewportSize({ width: 390, height: 844 });
    // Lesebereich ohne Menü (Codex): Überschrift und Text vollständig in
    // der Seite; Nachbarseiten liegen außerhalb des sichtbaren Rahmens.
    const book = page.getByTestId("reader-book");
    // Nach dem Umbruch auf 390 px paginiert der Reader neu: abwarten.
    const clipped = () => book.evaluate((root) => {
      const frame = root.getBoundingClientRect();
      const out: string[] = [];
      for (const el of root.querySelectorAll("h1, h2, h3, p")) {
        for (const r of el.getClientRects()) {
          const visible = r.right > frame.left && r.left < frame.right;
          const inside = r.left >= frame.left - 1 && r.right <= frame.right + 1;
          if (visible && !inside) out.push((el.textContent ?? "").slice(0, 40));
        }
      }
      return out;
    });
    await expect.poll(clipped, { message: "angeschnittene Zeilen" }).toEqual([]);
    await book.scrollIntoViewIfNeeded();
    await page.screenshot({
      path: `docs/vorschau/kurzbuch-sprache/09-lesebereich-390-${theme === "dark" ? "dunkel" : "hell"}.png`,
    });
    await page.getByTestId("reader-more").click();
    const where = page.getByTestId("reader-more-where");
    await expect(where).toContainText(LONG_TITLE);
    const cutMenu = await where
      .locator("div")
      .first()
      .evaluate((el) => el.scrollWidth > el.clientWidth + 1);
    expect(cutMenu).toBe(false);
    await page.screenshot({
      path: `docs/vorschau/kurzbuch-sprache/07-wiedergabe-langer-titel-390-${theme === "dark" ? "dunkel" : "hell"}.png`,
    });
  });
}
for (const width of [1440, 390]) test(`KI-Dokument zeigt vorher die Token-Prognose und danach den Verbrauch (${width} px)`, async ({ page }) => {
  const shots = "docs/vorschau/token-anzeige";
  const wide = width >= 1000;
  const suffix = String(width);
  // Erst breit öffnen (schmal liegt die Navigation im Menü), dann auf die Zielbreite.
  await page.setViewportSize({ width: 1440, height: 900 });
  await open(page);
  if (!wide) await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("tab", { name: "KI-Dokumente" }).click();
  await page.getByTestId("tts-action-summarize").click();
  await page.getByTestId("kidoc-tpl-builtin:eine_seite").click();
  const line = page.getByTestId("kidoc-token-estimate");
  await expect(line).toContainText("Geschätzter Bedarf: ca. 48.200 Tokens");
  await expect(line).toContainText("41.900 Eingabe, 6.320 Ausgabe");
  await expect(line).toContainText("lokal, keine Kosten");
  await expect(line).toContainText("ca. 3 Schritte schon zwischengespeichert");
  await expect(line).toHaveAttribute("title", /14 Modellaufrufe/);
  const est = (await calls(page)).filter(([c]) => c === "book_ai_estimate").at(-1)!;
  expect(est[1]).toMatchObject({ pageId: "p1", source: { kind: "book" }, templateId: "builtin:eine_seite" });
  await line.scrollIntoViewIfNeeded();
  await page.screenshot({ path: `${shots}/01-dialog-prognose-${suffix}.png` });

  // Cloud-Anbieter mit Preis: Kosten statt „lokal“.
  await page.evaluate(() => {
    (window as unknown as { __estimate: unknown }).__estimate = {
      figures: { input_tokens: 41_850, output_tokens: 6_320, calls: 14, cost_micro: 220_350 },
      local: false,
      measured: false,
      cached_steps: 0,
      model: "claude-sonnet-5-5",
    };
  });
  await page.getByTestId("kidoc-tpl-builtin:lernzettel").click();
  await expect(line).toContainText("ca. 0,22 USD (Preis für claude-sonnet-5-5)");
  await line.scrollIntoViewIfNeeded();
  await page.screenshot({ path: `${shots}/02-dialog-prognose-kosten-${suffix}.png` });
  await page.getByTestId("kidoc-create").click();

  const doc = {
    id: "01JAAAAAAAAAAAAAAAAAAAAAAB",
    title: "Lernzettel – Ganzes Buch",
    template_id: "builtin:lernzettel",
    template_title: "Lernzettel",
    source: { kind: "book" },
    source_label: "Ganzes Buch",
    created_ms: 1,
    modified_ms: 1,
    words: 612,
    model: "anthropic/claude-sonnet-5-5",
    usage: {
      estimate: { input_tokens: 41_850, output_tokens: 6_320, calls: 14, cost_micro: 220_350 },
      actual: { input_tokens: 44_120, output_tokens: 7_045, calls: 14, cost_micro: 238_035 },
      local: false,
    },
  };
  await page.evaluate((d) => {
    (window as unknown as { __kidocs: unknown[] }).__kidocs = [d];
  }, doc);
  await finish(page, "book_ai_summarize", doc);

  const used = page.getByTestId("kidoc-token-usage");
  await expect(used).toContainText("Tatsächlicher Verbrauch: 51.200 Tokens");
  await expect(used).toContainText("Schätzung vorher 48.200 (+6 % gegenüber Schätzung)");
  await expect(used).toContainText("ca. 0,238 USD (Preis für claude-sonnet-5-5)");
  await expect(used).toHaveAttribute("title", /Geschätzter Bedarf: 41.900 Tokens Eingabe/);
  // Den Fertig-Hinweis abwarten, damit er im Bild nichts überdeckt.
  await expect(page.locator("[data-sonner-toast]")).toHaveCount(0, { timeout: 15_000 });
  const head = page.getByTestId("kidoc-head");
  await head.scrollIntoViewIfNeeded();
  if (wide) await page.screenshot({ path: `${shots}/03-dokument-verbrauch-${suffix}.png` });
  else {
    // Schmal: genau der Kopf samt Verbrauchszeile, nicht ein angeschnittener Ausschnitt.
    const box = (await head.boundingBox())!;
    await page.screenshot({
      path: `${shots}/03-dokument-verbrauch-${suffix}.png`,
      clip: { x: 0, y: Math.max(0, box.y - 4), width: 390, height: Math.min(844 - Math.max(0, box.y - 4), box.height + 220) },
    });
  }
  await page.getByTestId("kidoc-back").click();
  await expect(page.getByTestId(`kidocs-card-${doc.id}`)).toContainText("612 Wörter · 51.200 Tokens · noch nicht gehört");
  const card = page.getByTestId(`kidocs-card-${doc.id}`);
  await card.scrollIntoViewIfNeeded();
  if (wide) await page.screenshot({ path: `${shots}/04-liste-verbrauch-${suffix}.png` });
  else await card.screenshot({ path: `${shots}/04-liste-verbrauch-${suffix}.png` });
});

// ---------------------------------------------------------------------------
// Beenden über den Infobereich (lva#1449): was im Vorlesen und im
// Stimmen-Baukasten eben getippt wurde, ist gespeichert, bevor die App endet.
// ---------------------------------------------------------------------------
test.describe("Beenden sichert Vorlesen und Stimmen-Baukasten (lva#1449)", () => {
  type Fenster = Window & {
    __bestaetigt: Record<string, unknown>;
    __stoerung: Record<string, string | null>;
    __loesen?: () => void;
    __entwuerfe: Record<string, unknown>[];
    __TAURI_INTERNALS__: { invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> };
  };
  const entwurf = {
    id: "01E",
    display_name: "Drache",
    description: "Tief und rau",
    probe_text: "Hallo.",
    tags: [],
    depth: 1,
    candidates: [] as unknown[],
    selected: null,
    created_at: 1,
    updated_at: 1,
  };

  /** Der Kern: hält den Versuch 1 oder 2 offen und führt die Entwürfe; je Befehl störbar. */
  const kernAnschliessen = (page: Page, mehr: Record<string, unknown> = {}) =>
    page.evaluate((e) => {
      const w = window as unknown as Fenster;
      w.__stoerung = {};
      w.__bestaetigt = {};
      w.__entwuerfe = [e];
      const echt = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
        if (w.__stoerung[cmd] === "haengt") await new Promise<void>((r) => (w.__loesen = r));
        if (w.__stoerung[cmd] === "scheitert") throw "store_failed";
        // Der Kern hat gelesen, seine Antwort bleibt unterwegs.
        if (w.__stoerung[cmd] === "verspätet") {
          const damals = structuredClone(w.__entwuerfe);
          await new Promise<void>((r) => (w.__loesen = r));
          return damals;
        }
        const antwort = await echt(cmd, args);
        w.__bestaetigt[cmd] = args;
        if (cmd === "quit_attempt") return 1;
        if (cmd === "tts_builder_list_drafts") return structuredClone(w.__entwuerfe);
        if (cmd === "tts_builder_update_draft") {
          w.__entwuerfe = [structuredClone(args!.draft) as Record<string, unknown>];
          return null;
        }
        if (cmd === "tts_builder_generate") {
          // Wie der Kern: er arbeitet auf seinem Stand vom Anfang und schreibt ihn am Ende.
          const stand = structuredClone(w.__entwuerfe[0]);
          await new Promise<void>((r) => (w.__loesen = r));
          stand.candidates = [{ seed: 7, file: "cand_7.wav", created_at: 1, source: "Seed" }];
          w.__entwuerfe = [stand];
          return structuredClone(stand);
        }
        return antwort;
      };
    }, { ...entwurf, ...mehr });
  const stoeren = (page: Page, cmd: string, art: string | null) =>
    page.evaluate(([c, a]) => void ((window as unknown as Fenster).__stoerung[c!] = a), [cmd, art] as const);
  const loesen = async (page: Page) => {
    await expect.poll(() => page.evaluate(() => !!(window as unknown as Fenster).__loesen)).toBe(true);
    await page.evaluate(() => (window as unknown as Fenster).__loesen!());
  };
  const antworten = async (page: Page, event = "app-quit-ready") =>
    (await calls(page))
      .filter(([c, a]) => c === "plugin:event|emit" && (a as { event: string }).event === event)
      .map(([, a]) => (a as { payload: unknown }).payload);
  const geschrieben = async (page: Page, cmd: string) =>
    JSON.stringify((await calls(page)).filter(([c]) => c === cmd).at(-1)?.[1] ?? null);

  /** Der Stand aus `open` ist gesichert; danach läuft kein Speichern aus der Vorbereitung mehr. */
  const vorbereitet = (page: Page) =>
    expect.poll(() => geschrieben(page, "page_state_save")).toContain("Hallo zusammen");
  /** Der Kern hat den Befehl ausgeführt und geantwortet, nicht nur erhalten. */
  const bestaetigt = async (page: Page, cmd: string) =>
    JSON.stringify(await page.evaluate((c) => (window as unknown as Fenster).__bestaetigt[c] ?? null, cmd));

  const baukasten = async (page: Page, mehr: Record<string, unknown> = {}) => {
    await page.goto("/");
    await geheZu(page, "Einstellungen");
    await page.getByRole("tab", { name: "Ausgabe", exact: true }).click();
    await kernAnschliessen(page, mehr);
    await page.getByRole("button", { name: "Neue Stimme erschaffen" }).click();
    await page.getByRole("button", { name: /Drache/ }).last().click();
    return page.locator("#builder-desc");
  };
  const dokument = async (page: Page) => {
    await page.addInitScript((docs) => {
      (window as unknown as { __kidocs: unknown[] }).__kidocs = docs;
    }, manyKiDocs.slice(0, 2));
    await open(page);
    await page.getByRole("tab", { name: "KI-Dokumente" }).click();
    await page.getByTestId(`kidocs-card-${manyKiDocs[0].id}`).locator("button").first().click();
    await expect(page.getByText("Kurz gesagt: alles gut.").first()).toBeVisible();
    const bearbeiten = page.getByTestId("reader-mode-edit");
    if (await bearbeiten.count()) await bearbeiten.click();
    await kernAnschliessen(page);
    return page.locator("textarea").first();
  };
  const faelle = [
    {
      name: "Seitentext",
      cmd: "page_state_save",
      meldung: "Deine Änderungen in „Vorlesen“ ließen sich nicht sichern",
      feld: async (page: Page) => {
        await open(page);
        await vorbereitet(page);
        await kernAnschliessen(page);
        return page.locator("textarea").first();
      },
    },
    {
      name: "KI-Dokument",
      cmd: "book_ai_document_update",
      meldung: "Deine Änderungen in „Vorlesen“ ließen sich nicht sichern",
      feld: dokument,
    },
    {
      name: "korrigierte Übersetzung",
      cmd: "tts_store_translation",
      meldung: "Deine Änderungen in „Vorlesen“ ließen sich nicht sichern",
      feld: async (page: Page) => {
        await open(page);
        await page.getByRole("tab", { name: "Übersetzung" }).click();
        await page.getByTestId("tts-action-translate").click();
        await finish(page, "tts_translate", "Good day.");
        await expect(page.locator("textarea").first()).toHaveValue("Good day.");
        await vorbereitet(page);
        await kernAnschliessen(page);
        return page.locator("textarea").first();
      },
    },
    {
      name: "Stimmen-Baukasten",
      cmd: "tts_builder_update_draft",
      meldung: "Der Entwurf im Stimmen-Baukasten ließ sich nicht sichern",
      feld: baukasten,
    },
  ];

  for (const { name, cmd, meldung, feld } of faelle) {
    test(`${name}: eben Getipptes ist gespeichert, bevor die App antwortet`, async ({ page }) => {
      const f = await feld(page);
      await stoeren(page, cmd, "haengt");
      await f.fill("Letzter Satz vor dem Ende");
      await emit(page, "app-quit-requested", 1);
      await page.waitForTimeout(200);
      expect(await antworten(page)).toEqual([]);
      await loesen(page);
      await expect.poll(() => antworten(page)).toEqual([{ nummer: 1, gesichert: true }]);
      expect(await geschrieben(page, cmd)).toContain("Letzter Satz vor dem Ende");
    });

    test(`${name}: scheitert das Speichern, bleibt die App offen und der Text erhalten`, async ({ page }) => {
      const f = await feld(page);
      await stoeren(page, cmd, "scheitert");
      await f.fill("Bleibt hier");
      // Der erste Versuch ist schon gescheitert, bevor beendet wird.
      await page.waitForTimeout(900);
      await emit(page, "app-quit-requested", 1);
      await expect.poll(() => antworten(page)).toEqual([{ nummer: 1, gesichert: false }]);
      await emit(page, "app-quit-held", 1);
      await expect(page.getByText(meldung, { exact: false })).toBeVisible();
      await f.fill("Bleibt hier, und mehr");
      await expect.poll(() => antworten(page, "app-quit-invalidated")).toEqual([{ nummer: 1 }]);
      await stoeren(page, cmd, null);
      await emit(page, "app-quit-requested", 2);
      await expect.poll(() => antworten(page)).toContainEqual({ nummer: 2, gesichert: true });
      expect(await geschrieben(page, cmd)).toContain("Bleibt hier, und mehr");
    });
  }

  test("Hängt das Speichern, antwortet die App trotzdem vor der Frist des Kerns", async ({ page }) => {
    const f = await faelle[0].feld(page);
    await stoeren(page, "page_state_save", "haengt");
    await f.fill("Hängt");
    await emit(page, "app-quit-requested", 1);
    await expect.poll(() => antworten(page), { timeout: 6000 }).toEqual([{ nummer: 1, gesichert: false }]);
  });

  test("Ohne neue Eingabe hält ein hängender Kern das Beenden nicht auf", async ({ page }) => {
    await faelle[0].feld(page);
    await stoeren(page, "page_state_save", "haengt");
    await emit(page, "app-quit-requested", 1);
    await expect.poll(() => antworten(page), { timeout: 1500 }).toEqual([{ nummer: 1, gesichert: true }]);
  });

  test("Ein nicht gesichertes KI-Dokument zeigt beim erneuten Öffnen die eigene Fassung", async ({ page }) => {
    const f = await dokument(page);
    await stoeren(page, "book_ai_document_update", "scheitert");
    await f.fill("Meine Fassung");
    await page.waitForTimeout(900);
    await page.getByTestId("kidoc-back").click();
    await page.getByTestId(`kidocs-card-${manyKiDocs[0].id}`).locator("button").first().click();
    await expect(page.getByText("Meine Fassung").first()).toBeVisible();
  });

  test("Stimmen-Baukasten: Schließen sofort nach dem Tippen speichert", async ({ page }) => {
    const f = await baukasten(page);
    await f.fill("Gerade noch getippt");
    await page.keyboard.press("Escape");
    await expect(f).toHaveCount(0);
    await expect.poll(() => geschrieben(page, "tts_builder_update_draft")).toContain("Gerade noch getippt");
  });

  test("Stimmen-Baukasten: Eingaben während des Erzeugens bleiben, die Kandidaten auch", async ({ page }) => {
    const f = await baukasten(page);
    await f.fill("Vor dem Erzeugen");
    await page.getByRole("button", { name: "Kandidaten erzeugen" }).click();
    await expect.poll(() => page.evaluate(() => !!(window as unknown as Fenster).__loesen)).toBe(true);
    await f.fill("Während des Erzeugens");
    await page.waitForTimeout(800);
    await loesen(page);
    await expect
      .poll(() => page.evaluate(() => (window as unknown as Fenster).__entwuerfe[0]))
      .toMatchObject({ description: "Während des Erzeugens", candidates: [{ seed: 7 }] });
    await expect(f).toHaveValue("Während des Erzeugens");
  });

  test("Stimmen-Baukasten: während eine Stimme übernommen wird, sind die Felder gesperrt", async ({ page }) => {
    const f = await baukasten(page, {
      selected: 7,
      candidates: [{ seed: 7, file: "cand_7.wav", created_at: 1, source: "Seed" }],
    });
    await f.fill("Kommt in die Stimme");
    await stoeren(page, "tts_builder_commit", "haengt");
    await page.getByLabel("Stimme erschaffen").getByRole("button", { name: "Stimme speichern" }).click();
    await expect.poll(() => geschrieben(page, "tts_builder_update_draft")).toContain("Kommt in die Stimme");
    await expect(f).toBeDisabled();
    await expect(page.locator("#builder-name")).toBeDisabled();
    await expect(page.locator("#builder-probe")).toBeDisabled();
    // Auch ein zweites Fenster des Baukastens kann den Entwurf solange nicht öffnen.
    await page.keyboard.press("Escape");
    await expect(f).toHaveCount(0);
    await page.getByRole("button", { name: "Neue Stimme erschaffen" }).click();
    await expect(page.getByRole("button", { name: /Drache/ }).last()).toBeDisabled();
    // Scheitert die Übernahme, geht es mit dem Entwurf weiter.
    await stoeren(page, "tts_builder_commit", "scheitert");
    await loesen(page);
    await expect(page.getByRole("button", { name: /Drache/ }).last()).toBeEnabled();
  });

  test("Stimmen-Baukasten: eine verspätete Fortschrittsabfrage überschreibt Neueres nicht", async ({ page }) => {
    const f = await baukasten(page);
    await stoeren(page, "tts_builder_list_drafts", "verspätet");
    await emit(page, "tts-builder-progress", { done: 1, total: 4 });
    await expect.poll(() => page.evaluate(() => !!(window as unknown as Fenster).__loesen)).toBe(true);
    await stoeren(page, "tts_builder_list_drafts", null);
    await f.fill("Neuer Text");
    await expect.poll(() => geschrieben(page, "tts_builder_update_draft")).toContain("Neuer Text");
    const gelesen = async () => (await calls(page)).filter(([c]) => c === "tts_builder_list_drafts").length;
    const vorher = await gelesen();
    await loesen(page);
    // Die verspätete Antwort ist verworfen, sobald neu gelesen wird.
    await expect.poll(gelesen).toBeGreaterThan(vorher);
    await expect(f).toHaveValue("Neuer Text");
  });

  test("Übersetzung: Texte, die sich nur im Leerraum unterscheiden, schreiben nacheinander", async ({ page }) => {
    await open(page);
    await page.getByRole("tab", { name: "Übersetzung" }).click();
    await page.getByTestId("tts-action-translate").click();
    await finish(page, "tts_translate", "Good day.");
    const f = page.locator("textarea").first();
    await expect(f).toHaveValue("Good day.");
    await vorbereitet(page);
    await kernAnschliessen(page);
    const anzahl = async () => (await calls(page)).filter(([c]) => c === "tts_store_translation").length;
    const vorher = await anzahl();
    await page.evaluate(() => {
      const w = window as unknown as Fenster & { __offen: number; __zugleich: number };
      w.__offen = 0;
      w.__zugleich = 0;
      const davor = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
        if (cmd !== "tts_store_translation") return davor(cmd, args);
        w.__offen += 1;
        w.__zugleich = Math.max(w.__zugleich, w.__offen);
        try {
          return await davor(cmd, args);
        } finally {
          w.__offen -= 1;
        }
      };
    });
    await stoeren(page, "tts_store_translation", "haengt");
    await f.fill("Ältere Korrektur");
    await expect.poll(() => page.evaluate(() => !!(window as unknown as Fenster).__loesen)).toBe(true);
    await page.getByRole("tab", { name: "Original" }).click();
    await page.locator("textarea").first().fill(`${ORIGINAL} `);
    await page.getByRole("tab", { name: "Übersetzung" }).click();
    await expect(f).toHaveValue("Ältere Korrektur");
    await page.clock.install();
    await f.fill("Neuere Korrektur");
    await page.clock.runFor(900);
    expect(await page.evaluate(() => (window as unknown as { __zugleich: number }).__zugleich)).toBe(1);
    await stoeren(page, "tts_store_translation", null);
    await loesen(page);
    await expect.poll(() => geschrieben(page, "tts_store_translation")).toContain("Neuere Korrektur");
    expect(await anzahl()).toBe(vorher + 2);
  });

  test("Stimmen-Baukasten: nach bestätigtem Speichern öffnet der Listeneintrag sofort den neuen Stand", async ({
    page,
  }) => {
    const f = await baukasten(page);
    await stoeren(page, "tts_builder_update_draft", "haengt");
    await f.fill("Neue Beschreibung");
    await page.keyboard.press("Escape");
    await expect(f).toHaveCount(0);
    await expect.poll(() => page.evaluate(() => !!(window as unknown as Fenster).__loesen)).toBe(true);
    const speichernFertig = await page.evaluateHandle(() => (window as unknown as Fenster).__loesen!);
    await page.evaluate((e) => {
      const w = window as unknown as Fenster & { __frei?: boolean };
      // Neu geöffnet zeigt die Liste den alten Stand; danach antwortet sie nicht mehr.
      const davor = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = (cmd, args) =>
        cmd === "tts_builder_list_drafts"
          ? w.__frei
            ? new Promise(() => undefined)
            : Promise.resolve([structuredClone(e)])
          : davor(cmd, args);
    }, entwurf);
    // Das Öffnen wartet auf das Offene; der Fortschritt liest die Liste sofort.
    await page.getByRole("button", { name: "Neue Stimme erschaffen" }).click();
    await emit(page, "tts-builder-progress", { done: 1, total: 4 });
    const eintrag = page.getByRole("button", { name: /Drache/ }).last();
    await expect(page.getByText("Entwürfe", { exact: false }).first()).toBeVisible();
    await page.evaluate(() => void ((window as unknown as { __frei: boolean }).__frei = true));
    await speichernFertig.evaluate((frei) => frei());
    await expect.poll(() => bestaetigt(page, "tts_builder_update_draft")).toContain("Neue Beschreibung");
    await eintrag.click();
    await expect(f).toHaveValue("Neue Beschreibung");
  });

  test("Stimmen-Baukasten: ein verworfener Entwurf ist sofort aus der Liste", async ({ page }) => {
    await baukasten(page);
    await page.evaluate(() => {
      const w = window as unknown as Fenster;
      const davor = w.__TAURI_INTERNALS__.invoke;
      let weg = false;
      w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
        if (weg && cmd === "tts_builder_list_drafts") return new Promise(() => undefined);
        if (cmd === "tts_builder_delete_draft") weg = true;
        return davor(cmd, args);
      };
    });
    await page.getByLabel("Stimme erschaffen").getByRole("button", { name: "Verwerfen" }).click();
    await expect(page.locator("#builder-desc")).toHaveCount(0);
    await expect(page.getByTitle("Entwurf fortsetzen")).toHaveCount(0);
  });

  /** Übersetzung „Good day.“ liegt ab; der Kern antwortet danach aus seinem Speicher. */
  const uebersetzt = async (page: Page) => {
    await open(page);
    await page.getByRole("tab", { name: "Übersetzung" }).click();
    await page.getByTestId("tts-action-translate").click();
    await finish(page, "tts_translate", "Good day.");
    const f = page.locator("textarea").first();
    await expect(f).toHaveValue("Good day.");
    await vorbereitet(page);
    await kernAnschliessen(page);
    await page.evaluate(() => {
      const w = window as unknown as Fenster;
      let abgelegt = "Good day.";
      const davor = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
        if (cmd === "tts_translate") {
          void davor("gezaehlt_translate", args).catch(() => undefined);
          // Wie der Kern: Geleertes ersetzt nur der ausdrückliche Auftrag.
          if (abgelegt === "" && args!.leerErsetzen) abgelegt = "Frisch übersetzt";
          return abgelegt;
        }
        const antwort = await davor(cmd, args);
        if (cmd === "tts_store_translation") abgelegt = args!.translation as string;
        return antwort;
      };
    });
    return f;
  };
  const uebersetzungen = async (page: Page) =>
    (await calls(page)).filter(([c]) => c === "gezaehlt_translate").length;

  test("Übersetzung: sofort nach einer Korrektur erneut übersetzen behält sie", async ({ page }) => {
    const f = await uebersetzt(page);
    await page.clock.install();
    await f.fill("Meine Korrektur");
    await page.getByTestId("tts-action-translate").click();
    await expect.poll(() => uebersetzungen(page)).toBe(1);
    await page.clock.runFor(900);
    await expect(f).toHaveValue("Meine Korrektur");
    expect(await geschrieben(page, "tts_store_translation")).toContain("Meine Korrektur");
  });

  test("Übersetzung: lässt sich die Korrektur nicht sichern, wird nicht neu übersetzt", async ({ page }) => {
    const f = await uebersetzt(page);
    await stoeren(page, "tts_store_translation", "scheitert");
    await f.fill("Meine Korrektur");
    await page.getByTestId("tts-action-translate").click();
    await expect(page.getByText("Es wurde nicht neu übersetzt", { exact: false }).first()).toBeVisible();
    await expect(f).toHaveValue("Meine Korrektur");
    expect(await uebersetzungen(page)).toBe(0);
    // Wiederholung beim Beenden, ohne neue Eingabe.
    await stoeren(page, "tts_store_translation", null);
    await emit(page, "app-quit-requested", 1);
    await expect.poll(() => antworten(page)).toEqual([{ nummer: 1, gesichert: true }]);
    expect(await geschrieben(page, "tts_store_translation")).toContain("Meine Korrektur");
  });

  test("Übersetzung: geleert bleibt sie leer, bis ausdrücklich neu übersetzt wird", async ({ page }) => {
    // Ohne Seitenmarken liegt eine ältere Übersetzung ab, mit Marken die aktuelle.
    await page.addInitScript(() => {
      const w = window as unknown as Record<string, unknown>;
      const text = "Guten Tag.\n\n{{S. 2}}\n\nHallo zusammen.";
      w.__pages = [{ id: "a", title: "Blatt A" }, { id: "b", title: "Blatt B" }];
      w.__pageStates = { a: JSON.stringify({ text }), b: JSON.stringify({ text: "Text B" }) };
      w.__keepSaves = true;
      const ablage: Record<string, string> = JSON.parse(sessionStorage.getItem("ablage") ?? "null") ?? {
        [`${text}|English`]: "Good day.",
        "ohne|English": "Alt, ohne Marken",
      };
      const t = (w.__TAURI_INTERNALS__ as Fenster["__TAURI_INTERNALS__"]);
      const davor = t.invoke;
      t.invoke = async (cmd, args) => {
        if (!["tts_cached_translation", "tts_store_translation", "tts_translate"].includes(cmd)) return davor(cmd, args);
        void davor(`gezaehlt_${cmd}`, args).catch(() => undefined);
        const roh = args!.text as string;
        const key = `${!roh.includes("Hallo zusammen") || roh === text ? roh : "ohne"}|${args!.targetLang as string}`;
        if (cmd === "tts_store_translation") ablage[key] = args!.translation as string;
        if (cmd === "tts_translate" && !(ablage[key] || (ablage[key] === "" && !args!.leerErsetzen)))
          ablage[key] = "Frisch übersetzt";
        sessionStorage.setItem("ablage", JSON.stringify(ablage));
        return cmd === "tts_store_translation" ? null : (ablage[key] ?? null);
      };
    });
    const bearbeiten = async () => {
      await page.getByRole("tab", { name: "Übersetzung" }).click();
      const knopf = page.getByTestId("reader-mode-edit");
      if (await knopf.count()) await knopf.click();
    };
    const oeffnen = async () => {
      await page.goto("/");
      await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
      await expect(page.getByText("Hallo zusammen").first()).toBeVisible();
      await bearbeiten();
    };
    const abgelegt = () =>
      page.evaluate(() => Object.values(JSON.parse(sessionStorage.getItem("ablage")!) as Record<string, string>));
    /** Der Stand zur gezeigten Sprache ist gelesen, nicht nur angefragt. */
    const gelesen = async (lang: string, tun: () => Promise<unknown>) => {
      const n = async () =>
        (await calls(page)).filter(
          ([c, a]) => c === "gezaehlt_tts_cached_translation" && (a as { targetLang: string }).targetLang === lang,
        ).length;
      const vorher = await n();
      await tun();
      await expect.poll(n).toBeGreaterThan(vorher);
    };
    await oeffnen();
    const f = page.locator("textarea").first();
    await expect(f).toHaveValue("Good day.");
    await f.fill("");
    await expect.poll(abgelegt).toEqual(["", "Alt, ohne Marken"]);
    const sprache = async (name: string) => {
      await page.getByRole("group", { name: "Zielsprache" }).getByRole("combobox").click();
      await page.getByRole("option", { name, exact: true }).click();
    };
    await gelesen("French", () => sprache("Français"));
    await gelesen("English", () => sprache("English"));
    await expect(f).toHaveValue("");
    await page.getByText("Blatt B").first().click();
    await gelesen("English", () => page.getByText("Blatt A").first().click());
    await bearbeiten();
    await expect(f).toHaveValue("");
    await oeffnen();
    await expect(f).toHaveValue("");
    expect(await abgelegt()).toEqual(["", "Alt, ohne Marken"]);
    await page.getByTestId("tts-action-translate").click();
    await expect(f).toHaveValue("Frisch übersetzt");
    expect(await abgelegt()).toEqual(["Frisch übersetzt", "Alt, ohne Marken"]);
  });

  for (const entfernt of [true, false])
    test(`Seite löschen: ${entfernt ? "endgültig gelöscht entfällt ihr ungesicherter Text" : "ohne entfernten Ordner (Papierkorb) bleibt er und wird nachgeholt"}`, async ({ page }) => {
      const f = await zweiSeiten(page, "Text B");
      await f.fill("Text A");
      await expect.poll(() => geschrieben(page, "page_state_save")).toContain("Text A");
      await kernAnschliessen(page);
      await page.evaluate((weg) => {
        const w = window as unknown as Fenster;
        const davor = w.__TAURI_INTERNALS__.invoke;
        w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
          const antwort = await davor(cmd, args);
          return cmd === "pages_delete" ? weg : antwort;
        };
      }, entfernt);
      await stoeren(page, "page_state_save", "scheitert");
      await f.fill("Nur im Speicher");
      await page.locator("[data-page-row='pa']").hover();
      await page.getByRole("button", { name: "Seite löschen", exact: true }).first().click();
      await page.getByRole("dialog").getByRole("button", { name: "Seite löschen", exact: true }).click();
      await expect.poll(() => bestaetigt(page, "pages_delete")).toBe(JSON.stringify({ id: "pa" }));
      await expect(page.getByText("Text B").first()).toBeVisible();
      await emit(page, "app-quit-requested", 1);
      await expect.poll(() => antworten(page)).toEqual([{ nummer: 1, gesichert: entfernt }]);
      if (entfernt) return;
      // Das Buch ist wiederhergestellt: der nächste Versuch sichert den Text.
      await emit(page, "app-quit-held", 1);
      await stoeren(page, "page_state_save", null);
      await emit(page, "app-quit-requested", 2);
      await expect.poll(() => antworten(page)).toContainEqual({ nummer: 2, gesichert: true });
      expect(
        (await calls(page)).some(
          ([c, a]) =>
            c === "page_state_save" &&
            (a as { id: string }).id === "pa" &&
            JSON.stringify(a).includes("Nur im Speicher"),
        ),
      ).toBe(true);
    });

  test("Seitentext: ohne neue Eingabe gilt der Verzicht, der nächste Versuch sichert", async ({ page }) => {
    const f = await faelle[0].feld(page);
    await stoeren(page, "page_state_save", "scheitert");
    await f.fill("Bleibt hier");
    await emit(page, "app-quit-requested", 1);
    await expect.poll(() => antworten(page)).toEqual([{ nummer: 1, gesichert: false }]);
    await emit(page, "app-quit-held", 1);
    await page.getByRole("button", { name: "Ohne Sichern beenden" }).click();
    await expect.poll(() => antworten(page, "app-quit-discard")).toEqual([{ nummer: 1 }]);
    await stoeren(page, "page_state_save", null);
    await emit(page, "app-quit-requested", 2);
    await expect.poll(() => antworten(page)).toContainEqual({ nummer: 2, gesichert: true });
    expect(await geschrieben(page, "page_state_save")).toContain("Bleibt hier");
  });

  test("Ein Teilergebnis der Übersetzung ist nicht bearbeitbar", async ({ page }) => {
    await open(page);
    await page.getByRole("tab", { name: "Übersetzung" }).click();
    await page.getByTestId("tts-action-translate").click();
    await emit(page, "tts-translate-chunk", { index: 0, total: 2, text: "Good " });
    await finish(page, "tts_translate", null, "Modell weg");
    const f = page.locator("textarea").first();
    await expect(f).toHaveJSProperty("readOnly", true);
    await expect(f).toHaveValue("Good ");
    // Auch nicht über Rückgängig, weder Knopf noch Taste.
    await expect(page.getByRole("button", { name: "Rückgängig" })).toHaveCount(0);
    await f.focus();
    await page.keyboard.press("Control+z");
    await page.getByRole("tab", { name: "Original" }).click();
    await page.getByRole("tab", { name: "Übersetzung" }).click();
    await expect(f).toHaveValue("Good ");
  });
});
