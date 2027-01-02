import { test, expect, type Page } from "@playwright/test";
import { titleId } from "../src/lib/kurzbuch/kurzbuch";
import { mitKennung, stromKennung } from "./kernEreignisse";
import { KernFake } from "./kernFake";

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
          // Gegenläufe über das Neuladen: ein Kern, der in Node lebt (kernFake.ts).
          if (typeof w.__kern === "function") {
            const kern = w.__kern as (
              c: string,
              a: unknown,
            ) => Promise<{ nicht?: true; ok?: unknown; err?: string }>;
            const r = await kern(cmd, args ?? {});
            if (!r.nicht) {
              if (r.err !== undefined) throw r.err;
              return r.ok;
            }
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
          // lva#1256: die Auftragsabfrage scheitert.
          if (cmd === "tts_translate_job" && w.__failJob) throw new Error("Abfrage gestört");
          // lva#1256: Startkennungen wie im Kern (`window.__starts`). Unbekannte
          // Kennung: `null`; `__startSpaet`: der Aufruf ist noch nicht angekommen.
          const starts = (w.__starts ??= {}) as Record<string, { running: boolean; error: string | null }>;
          // lva#1256: der Aufruf selbst scheitert mit `Error` (bindings werfen weiter).
          if (cmd === "tts_translate" && w.__throwTranslate) throw new Error("Brücke gestört");
          if (cmd === "tts_store_translation" && w.__failStore) throw "Datenträger voll";
          // lva#1256: Nachbau der Übernahme im Kern. `__v2` ist die Datei der
          // Fassung v2; `__ablage` hält die Korrekturen je Seite und Sprache.
          if (w.__v2 && (cmd === "tts_adopt_earlier_translation" || cmd === "tts_earlier_translation")) {
            const a = args as { pageId?: string; targetLang: string };
            const key = `${a.pageId}|${a.targetLang}`;
            const ablage = w.__ablage as Record<string, string>;
            if (cmd === "tts_earlier_translation") return key in ablage ? null : w.__v2;
            if (w.__v2Fehler) throw "Übersetzung nicht lesbar: E/A";
            ablage[key] ??= String(w.__v2);
            return ablage[key];
          }
          // lva#1256: Wie der Kern gehört Abgelegtes zum Original: ist unter
          // einem Schlüssel abgelegt worden, liefert ein anderes Original nichts.
          const jeOriginal = (w.__jeOriginal ??= {}) as Record<string, string>;
          const lege = (schluessel: string, wert: string) => {
            jeOriginal[`${schluessel}\u0000${(args as { text?: string }).text}`] = wert;
          };
          const liesOriginal = (schluessel: string, sonst: string | undefined) => {
            const genau = `${schluessel}\u0000${(args as { text?: string }).text}`;
            if (genau in jeOriginal) return jeOriginal[genau];
            const anderes = Object.keys(jeOriginal).some((k) => k.startsWith(`${schluessel}\u0000`));
            return anderes ? null : (sonst ?? null);
          };
          // lva#1256: Ablage je Seite und Sprache (window.__ablage). `__leseFehler`
          // und `__halt` treffen eine Lesung, `__haltSpeichern` das nächste
          // Ablegen; beide warten auf __finish("ablage:<Seite>|<Sprache>" bzw.
          // "speichern").
          if (w.__ablage && (cmd === "tts_cached_translation" || cmd === "tts_store_translation")) {
            const a = args as { pageId?: string; targetLang: string; translation?: string };
            const key = `${a.pageId}|${a.targetLang}`;
            const ablage = w.__ablage as Record<string, string>;
            if (cmd === "tts_store_translation") {
              if (w.__haltSpeichern) {
                w.__haltSpeichern = false;
                await new Promise((resolve, reject) => {
                  pending.speichern = { resolve, reject };
                });
              }
              ablage[key] = String(a.translation);
              lege(key, String(a.translation));
              return null;
            }
            if (w.__leseFehler === key) throw "Zwischenspeicher nicht lesbar";
            if (w.__halt === key) {
              w.__halt = null;
              await new Promise((resolve, reject) => {
                pending[`ablage:${key}`] = { resolve, reject };
              });
            }
            return liesOriginal(key, ablage[key]);
          }
          if (cmd === "pages_delete" && w.__pages) {
            // `__haltLoeschen`: die Antwort wartet auf __finish("loeschen").
            if (w.__haltLoeschen) {
              w.__haltLoeschen = false;
              await new Promise((resolve, reject) => {
                pending.loeschen = { resolve, reject };
              });
            }
            const id = (args as { id: string }).id;
            w.__pages = (w.__pages as { id: string }[]).filter((x) => x.id !== id);
            return null;
          }
          // Auftragsabfragen, die der Test einzeln beantwortet (in beliebiger Folge).
          if (cmd === "tts_translate_job" && w.__jobQueue)
            return new Promise((resolve) =>
              (w.__jobQueue as ((v: unknown) => void)[]).push(resolve),
            );
          if (cmd === "tts_translate") {
            const kennung = String((args as { jobId?: string }).jobId ?? "");
            if (starts[kennung]?.error === "transform_cancelled") throw "transform_cancelled";
            if (kennung && !w.__startSpaet) starts[kennung] = { running: true, error: null };
            const ende = (error: string | null) => {
              if (starts[kennung]) starts[kennung] = { running: false, error };
            };
            return new Promise((resolve, reject) => {
              pending[cmd] = {
                resolve: (v) => (ende(null), resolve(v)),
                reject: (e) => (ende(String(e)), reject(e)),
              };
            });
          }
          if (cmd === "tts_summarize_text" || cmd === "book_ai_summarize")
            return new Promise((resolve, reject) => {
              pending[cmd] = { resolve, reject };
            });
          if (cmd === "tts_store_translation" && w.__holdStore) {
            // Das erste Ablegen hängt, bis der Test es freigibt; `__stored` ist
            // der zuletzt fertig abgelegte Text (lva#1249).
            const a = args as { translation: string };
            if (!w.__storeHeld) {
              w.__storeHeld = true;
              return new Promise((resolve) => {
                w.__releaseStore = () => {
                  w.__stored = a.translation;
                  resolve(null);
                };
              });
            }
            w.__stored = a.translation;
            return null;
          }
          if (cmd === "tts_earlier_translation") return (w.__earlier as string | undefined) ?? null;
          if (cmd === "tts_translate_job") {
            // Abfrage je Kennung: nur genau dieser Start. `__jobs` überstimmt
            // das (ältere Nachbauten mit fester Antwort).
            const a = args as { jobId?: string | null; targetLang: string };
            const start = a.jobId && !w.__jobs ? starts[a.jobId] : undefined;
            const fest = (jobId: string, running: boolean, error: string | null) => ({
              jobId,
              pageId: "p1",
              lang: a.targetLang,
              textKey: "k",
              done: running ? 1 : 4,
              total: 4,
              chapters: 1,
              workers: [],
              partial: "",
              error,
              running,
              warnings: [],
            });
            if (start) return fest(a.jobId!, start.running, start.error);
            // `__altAuftrag`: ein früherer, beendeter Auftrag desselben Texts.
            if (w.__altAuftrag && !a.jobId) return fest("auftrag-alt", false, null);
          }
          if (cmd === "tts_translate_job" && w.__jobs) {
            // Laufende Übersetzung im Kern; die zweite Abfrage für den Text
            // mit `__holdJobFor` wartet, bis der Test sie auflöst (lva#1250).
            const a = args as { text: string; targetLang: string };
            // `__jobLang`: nur diese Sprache hat einen Auftrag; `__hangJob`:
            // die Abfrage antwortet nie; `__jobDone`: er läuft nicht mehr.
            if (w.__jobLang && a.targetLang !== w.__jobLang) return null;
            if (w.__hangJob) return new Promise(() => {});
            const hold = w.__holdJobFor as string | undefined;
            if (hold && a.text.includes(hold)) {
              w.__jobSeen = ((w.__jobSeen as number | undefined) ?? 0) + 1;
              if ((w.__jobSeen as number) > 1)
                return new Promise((resolve, reject) => {
                  pending[cmd] = { resolve, reject };
                });
            }
            // lva#1256: Der Kern nennt Kennung und Seite des Auftrags
            // (`__jobPageId`: ein Auftrag einer anderen Seite).
            return {
              jobId: "auftrag-1",
              pageId: (w.__jobPageId as string | undefined) ?? "p1",
              lang: "en",
              textKey: "k",
              done: 1,
              total: 4,
              chapters: 1,
              workers: [],
              partial: "",
              error: null,
              running: !w.__jobDone,
              warnings: [],
            };
          }
          // window.__langStore: Ablage je Sprache; Ablegen hält __storeDelay ms
          // (lva#1249, Sprachwechsel innerhalb der 600 ms).
          if (cmd === "tts_store_translation" && w.__langStore) {
            const a = args as { targetLang: string; translation: string };
            const d = (w.__storeDelay as number | undefined) ?? 0;
            if (d) await new Promise((res) => setTimeout(res, d));
            (w.__langStore as Record<string, string>)[a.targetLang] = a.translation;
            lege(`sprache:${a.targetLang}`, a.translation);
            return null;
          }
          if (cmd === "tts_cached_translation" && w.__langStore) {
            const lang = (args as { targetLang: string }).targetLang;
            // window.__failLang: Nachschlagen dieser Sprache scheitert.
            if (w.__failLang === lang) throw "Zwischenspeicher nicht lesbar";
            // window.__holdLang: Nachschlagen dieser Sprache wartet auf
            // __finish("lang:<Sprache>").
            if (w.__holdLang === lang) {
              w.__holdLang = null;
              await new Promise((resolve, reject) => {
                pending[`lang:${lang}`] = { resolve, reject };
              });
            }
            return liesOriginal(`sprache:${lang}`, (w.__langStore as Record<string, string>)[lang]);
          }
          if (cmd === "tts_cached_translation") {
            // window.__cachedHold: das Nachschlagen dieser Seite wartet auf
            // __finish("cached:<Seite>", …) (lva#1249).
            const seite = String((args as { pageId?: unknown } | undefined)?.pageId ?? "");
            const hold = (w.__cachedHold as Record<string, boolean> | undefined) ?? {};
            if (hold[seite])
              return new Promise((resolve, reject) => {
                pending[`cached:${seite}`] = { resolve, reject };
              });
            return (w.__cached as string | undefined) ?? null;
          }
          // Seitenwechsel während laufender Aufträge (lva#1250).
          if (cmd === "tts_text_assist" || cmd === "tts_dictate_stop" || cmd === "tts_extract_url")
            return new Promise((resolve, reject) => {
              pending[cmd] = { resolve, reject };
            });
          if (cmd === "tts_transform_cancel" && w.__cancelError)
            throw w.__cancelError as string;
          if (cmd === "tts_transform_cancel" && !w.__jobs) {
            // Wie der Kern: eine noch unbekannte Kennung wird gesperrt.
            const kennung = String((args as { jobId?: string }).jobId ?? "");
            if (kennung && !starts[kennung])
              starts[kennung] = { running: false, error: "transform_cancelled" };
            return null;
          }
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

const emit = async (page: Page, name: string, payload: unknown) => {
  const mit = await mitKennung(page, name, payload);
  return page.evaluate(
    ([name, payload]) =>
      (window as unknown as { __emit: (n: string, p: unknown) => void }).__emit(
        name as string,
        payload,
      ),
    [name, mit] as const,
  );
};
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
  await expect(fortschritt.getByText("Abschnitt 1 von 4 fertig")).toBeVisible();
  // lva#1256: Den Knopf gibt es erst mit bestätigter Auftragskennung.
  await expect(fortschritt.getByRole("button", { name: "Abbrechen" })).toHaveCount(0);
  await setze(page, "__jobs", true);
  await fortschritt.getByRole("button", { name: "Abbrechen" }).click();
  expect((await calls(page)).filter(([c]) => c === "tts_transform_cancel")).toEqual([
    ["tts_transform_cancel", { kind: "translation", jobId: "auftrag-1" }],
  ]);
  await finish(page, "tts_translate", null, "transform_cancelled");
  await expect(page.getByText("Abgebrochen.")).toBeVisible();
  await expect(fortschritt).toHaveCount(0);
});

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

test("ein verspätetes Nachschlagen für Seite A landet nicht auf Seite B mit gleichem Original (lva#1249)", async ({ page }) => {
  await page.addInitScript((original) => {
    const w = window as unknown as Record<string, unknown>;
    w.__pages = [
      { id: "pa", title: "Seite A" },
      { id: "pb", title: "Seite B" },
    ];
    w.__pageStates = {
      pa: JSON.stringify({ text: original, tab: "translation" }),
      pb: JSON.stringify({ text: original, tab: "translation" }),
    };
    w.__cachedHold = { pa: true };
  }, ORIGINAL);
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  await expect
    .poll(async () =>
      (await calls(page)).some(
        ([c, a]) => c === "tts_cached_translation" && (a as { pageId?: string }).pageId === "pa",
      ),
    )
    .toBe(true);
  await page.locator(".tts-pages__list").getByText("Seite B", { exact: true }).first().click();
  await expect
    .poll(async () =>
      (await calls(page)).some(
        ([c, a]) => c === "tts_cached_translation" && (a as { pageId?: string }).pageId === "pb",
      ),
    )
    .toBe(true);
  await finish(page, "cached:pa", "<Erzählerin> Nur die Korrektur von A.");
  await page.waitForTimeout(900);
  await expect(page.getByText("Nur die Korrektur von A.")).toHaveCount(0);
  await expect(page.locator("textarea").first()).not.toHaveValue(/Korrektur von A/);
  const fuerB = (await calls(page)).filter(
    ([c, a]) =>
      (c === "tts_store_translation" || c === "page_state_save") &&
      ((a as { pageId?: string; id?: string }).pageId ?? (a as { id?: string }).id) === "pb" &&
      JSON.stringify(a).includes("Korrektur von A"),
  );
  expect(fuerB).toHaveLength(0);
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
    // Die Korrektur gehört der Seite (lva#1242): eine andere Seite mit gleichem
    // Original sieht sie nicht.
    pageId: expect.stringMatching(/\S/),
    text: ORIGINAL,
    targetLang: "English",
    translation: "<Erzählerin> Good morning, everyone.",
  });
  // Auch das Nachschlagen fragt mit der Seite.
  const lookups = (await calls(page)).filter(([c]) => c === "tts_cached_translation");
  expect(lookups.length).toBeGreaterThan(0);
  const seite = (stored[1] as { pageId?: unknown }).pageId;
  for (const [, args] of lookups) expect((args as { pageId?: unknown }).pageId).toBe(seite);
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

test("eine frühere Korrektur wird auch neben einer maschinellen Übersetzung angeboten und entfällt nach Bearbeitung (lva#1249)", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__cached = "Good day.";
    w.__earlier = "Hi there, my corrected text.";
  });
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await expect(page.getByTestId("earlier-translation")).toBeVisible();
  const frage = (await calls(page)).filter(([c]) => c === "tts_earlier_translation");
  expect((frage[0]?.[1] as { pageId?: string | null })?.pageId).toBeTruthy();
  // Neue Bearbeitung: das Angebot entfällt, ein späterer Klick kann nichts überschreiben.
  await editor.fill("Good day, edited.");
  await expect(page.getByTestId("earlier-translation")).toHaveCount(0);
  await expect(editor).toHaveValue("Good day, edited.");
});

test("frühere Korrektur übernehmen und sofort weitertippen: die neue Bearbeitung bleibt (lva#1249)", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__cached = "Good day.";
    w.__earlier = "Hi there, my corrected text.";
    w.__holdStore = true;
  });
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(page.getByTestId("earlier-translation")).toBeVisible();
  await page.getByTestId("earlier-translation-take").click();
  await editor.focus();
  await editor.press("Control+End");
  await page.keyboard.type(" Plus.");
  await page.waitForTimeout(1500);
  await page.evaluate(() => (window as unknown as { __releaseStore?: () => void }).__releaseStore?.());
  await page.waitForTimeout(1200);
  const stored = await page.evaluate(() => (window as unknown as { __stored?: string }).__stored);
  expect(stored).toContain("Plus.");
  expect(stored).toBe(await editor.inputValue());
});

test("tippen und binnen 600 ms Sprache wechseln und zurück: die Bearbeitung bleibt (lva#1249)", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__langStore = { English: "Good day.", French: "Bonjour." };
    w.__storeDelay = 400;
    w.__pageState = JSON.stringify({ translatedLangs: ["English", "French"] });
  });
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await editor.focus();
  await editor.press("Control+End");
  await page.keyboard.type(" Plus.");
  await page.getByTestId("lang-tab-French").click();
  await expect(editor).toHaveValue("Bonjour.");
  await page.getByTestId("lang-tab-English").click();
  await expect(editor).toHaveValue("Good day. Plus.");
  // Abgelegt wird nach der Ruhezeit unter der Sprache, in der getippt wurde.
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as unknown as { __langStore: Record<string, string> }).__langStore,
      ),
    )
    .toEqual({ English: "Good day. Plus.", French: "Bonjour." });
});

test("nach dem Sprachwechsel nimmt das Feld bis zum Treffer keine Eingaben an (lva#1249)", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__langStore = { English: "Good day.", French: "Bonjour." };
    w.__holdLang = "French";
    w.__pageState = JSON.stringify({ translatedLangs: ["English", "French"] });
  });
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await editor.focus();
  await editor.press("Control+End");
  await page.keyboard.type(" Plus.");
  await page.getByTestId("lang-tab-French").click();
  // Gesperrt und ohne fremden Text (lva#1256, Codex issuecomment-8095829959
  // Auflage 1: „fremden Text ausblenden“): Eingaben gehen nicht verloren,
  // weil keine angenommen werden.
  await expect(editor).toHaveAttribute("readonly", "");
  await editor.focus();
  await page.keyboard.type(" Weg.");
  await expect(editor).toHaveValue("");
  await page.evaluate(() =>
    (window as unknown as { __finish: (c: string, v: unknown) => void }).__finish("lang:French", null),
  );
  await expect(editor).toHaveValue("Bonjour.");
  await expect(editor).not.toHaveAttribute("readonly", "");
  await page.getByTestId("lang-tab-English").click();
  await expect(editor).toHaveValue("Good day. Plus.");
});

const zweiSprachen = () => {
  const w = window as unknown as Record<string, unknown>;
  w.__langStore = { English: "Good day.", French: "Bonjour." };
  w.__pageState = JSON.stringify({ translatedLangs: ["English", "French"] });
};
const langStore = (page: Page) =>
  page.evaluate(() => (window as unknown as { __langStore: Record<string, string> }).__langStore);

test("ändern und binnen 600 ms zurückändern: der Zwischenstand kommt nie zurück (lva#1249)", async ({
  page,
}) => {
  await page.addInitScript(zweiSprachen);
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await editor.focus();
  await editor.press("Control+End");
  await page.keyboard.type(" X");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  await expect(editor).toHaveValue("Good day.");
  await page.getByTestId("lang-tab-French").click();
  await expect(editor).toHaveValue("Bonjour.");
  await page.getByTestId("lang-tab-English").click();
  await expect(editor).toHaveValue("Good day.");
  await page.waitForTimeout(1200);
  expect((await langStore(page)).English).toBe("Good day.");
  await page.getByTestId("lang-tab-French").click();
  await page.getByTestId("lang-tab-English").click();
  await expect(editor).toHaveValue("Good day.");
});

test("korrigieren und sofort neu übersetzen: die offene Korrektur geht vor (lva#1249)", async ({ page }) => {
  await page.addInitScript(zweiSprachen);
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await editor.focus();
  await editor.press("Control+End");
  await page.keyboard.type(" Plus.");
  await page.getByTestId("tts-action-translate").click();
  await finish(page, "tts_translate", "Good day.");
  await expect(editor).toHaveValue("Good day. Plus.");
  await expect.poll(async () => (await langStore(page)).English).toBe("Good day. Plus.");
});

test("Original ändern und rückgängig machen: Schritte zum alten Original bleiben dort (lva#1249)", async ({
  page,
}) => {
  await page.addInitScript(zweiSprachen);
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await editor.fill("Good day. Eins.");
  await editor.fill("Good day. Zwei.");
  await page.getByRole("tab", { name: "Original" }).click();
  await page.locator("textarea:visible").first().fill("<Erzählerin> Ein anderes Original.");
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await expect(editor).toHaveValue("Good day.");
  await editor.focus();
  await editor.press("Control+z");
  await page.waitForTimeout(300);
  await expect(editor).toHaveValue("Good day.");
});

test("nicht lesbare Übersetzung: Feld bleibt gesperrt, nimmt nichts an, „Erneut laden“ lädt (lva#1249)", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__langStore = { English: "Good day.", French: "Bonjour." };
    w.__pageState = JSON.stringify({ translatedLangs: ["English", "French"] });
    w.__failLang = "French";
  });
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await page.getByTestId("lang-tab-French").click();
  await expect(page.getByTestId("translation-load-error")).toContainText(
    "Die Übersetzung ließ sich nicht laden",
  );
  await expect(editor).toHaveAttribute("readonly", "");
  await editor.focus();
  await page.keyboard.type(" Weg.");
  await page.waitForTimeout(1200);
  expect(await editor.inputValue()).not.toContain("Weg.");
  expect((await calls(page)).filter(([c]) => c === "tts_store_translation")).toEqual([]);
  await page.evaluate(() => {
    (window as unknown as Record<string, unknown>).__failLang = null;
  });
  await page.getByTestId("translation-load-retry").click();
  await expect(editor).toHaveValue("Bonjour.");
  await expect(editor).not.toHaveAttribute("readonly", "");
  await expect(page.getByTestId("translation-load-error")).toHaveCount(0);
  expect(await langStore(page)).toEqual({ English: "Good day.", French: "Bonjour." });
});

test("neu übersetzen mit Start und Abschnitt vor dem Ende legt nichts ab (lva#1249)", async ({ page }) => {
  await page.addInitScript(zweiSprachen);
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await page.getByTestId("tts-action-translate").click();
  await emit(page, "tts-translate-start", { total: 2, chapters: 1, totalChars: 40 });
  await emit(page, "tts-translate-chunk", {
    index: 0,
    total: 2,
    chapter: 0,
    chapters: 1,
    chapterTitle: "",
    text: "<Erzählerin> Hello.",
    cached: false,
  });
  // Während des Streamens steht der Text als Ansicht, nicht als Feld.
  await expect(page.getByText("Hello.", { exact: true })).toBeVisible();
  await page.waitForTimeout(1200);
  await finish(page, "tts_translate", "<Erzählerin> Hello.\n<Erzähler> Hi all.");
  // Die abgelegte Korrektur der Seite geht der neuen Fassung vor.
  await expect(editor).toHaveValue("Good day.");
  await page.waitForTimeout(1200);
  // Nur der Kern legt die maschinelle Fassung ab; die Oberfläche nie.
  expect((await calls(page)).filter(([c]) => c === "tts_store_translation")).toEqual([]);
  expect((await langStore(page)).English).toBe("Good day.");
});

test("Verlauf je Original: „Af“ und „FA“ teilen keine Schritte (lva#1249)", async ({ page }) => {
  await page.addInitScript(zweiSprachen);
  await open(page);
  await page.locator("textarea:visible").first().fill("Af");
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await editor.fill("Good day. Eins.");
  await editor.fill("Good day. Zwei.");
  await page.getByRole("tab", { name: "Original" }).click();
  await page.locator("textarea:visible").first().fill("FA");
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await expect(editor).not.toHaveAttribute("readonly", "");
  const geladen = await editor.inputValue();
  await editor.focus();
  await editor.press("Control+z");
  await page.waitForTimeout(300);
  await expect(editor).toHaveValue(geladen);
});

const abschnitt = (text: string, extra: Record<string, unknown> = {}) => ({
  index: 0,
  total: 2,
  chapter: 0,
  chapters: 1,
  chapterTitle: "",
  text,
  cached: false,
  ...extra,
});
const einfuegen = (page: Page, text: string) =>
  page.evaluate((text) => {
    const ta = [...document.querySelectorAll("textarea")].find(
      (t) => t.offsetParent !== null,
    )!;
    const dt = new DataTransfer();
    dt.setData("text/plain", text);
    ta.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
  }, text);

test("Treffer mit Korrektur: Start, Abschnitt, Ende und Strg+Z behalten die Korrektur (lva#1256)", async ({
  page,
}) => {
  await page.addInitScript(zweiSprachen);
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await page.getByTestId("tts-action-translate").click();
  await emit(page, "tts-translate-start", { total: 2, chapters: 1, totalChars: 40 });
  await emit(page, "tts-translate-chunk", abschnitt("<Erzählerin> Hello.", { cached: true }));
  await finish(page, "tts_translate", "<Erzählerin> Hello.\n<Erzähler> Hi all.");
  await expect(editor).toHaveValue("Good day.");
  await expect(editor).not.toHaveAttribute("readonly", "");
  await editor.focus();
  await editor.press("Control+z");
  await page.waitForTimeout(1200);
  await expect(editor).toHaveValue("Good day.");
  expect((await langStore(page)).English).toBe("Good day.");
  expect((await calls(page)).filter(([c]) => c === "tts_store_translation")).toEqual([]);
});

test("beide Lesungen gehalten: Tippen und Einfügen gesperrt, danach kommt die Korrektur (lva#1256)", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__langStore = { English: "Good day.", French: "Bonjour." };
    w.__holdLang = "English";
    w.__pageState = JSON.stringify({ translatedLangs: ["English", "French"] });
  });
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveAttribute("readonly", "");
  await expect(editor).toHaveValue("");
  await editor.focus();
  await page.keyboard.type("Weg.");
  await einfuegen(page, "Eingefügt.");
  await expect(editor).toHaveValue("");
  await page.evaluate(() =>
    (window as unknown as { __finish: (c: string, v: unknown) => void }).__finish("lang:English", null),
  );
  await expect(editor).toHaveValue("Good day.");
  await expect(editor).not.toHaveAttribute("readonly", "");

  // Zweite Lesung nach dem Auftragsende hält ebenfalls.
  await page.evaluate(() => {
    (window as unknown as Record<string, unknown>).__holdLang = "English";
  });
  await page.getByTestId("tts-action-translate").click();
  await emit(page, "tts-translate-start", { total: 2, chapters: 1, totalChars: 40 });
  await finish(page, "tts_translate", "<Erzählerin> Hello.");
  await expect(editor).toHaveAttribute("readonly", "");
  await editor.focus();
  await page.keyboard.type("Weg.");
  await einfuegen(page, "Eingefügt.");
  await page.evaluate(() =>
    (window as unknown as { __finish: (c: string, v: unknown) => void }).__finish("lang:English", null),
  );
  await expect(editor).toHaveValue("Good day.");
  await page.waitForTimeout(1200);
  expect(await editor.inputValue()).not.toContain("Weg.");
  expect(await editor.inputValue()).not.toContain("Eingefügt.");
  expect((await calls(page)).filter(([c]) => c === "tts_store_translation")).toEqual([]);
});

test("Sprachwechsel mit Lesefehler: Abspielen und Speichern gesperrt, keine Kernaufrufe (lva#1256)", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__langStore = { English: "Good day.", French: "Bonjour." };
    w.__failLang = "French";
    w.__pageState = JSON.stringify({ translatedLangs: ["English", "French"] });
  });
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await page.getByTestId("lang-tab-French").click();
  await expect(page.getByTestId("translation-load-error")).toBeVisible();
  const vorher = (await calls(page)).length;
  await expect(page.getByTestId("reader-play")).toBeDisabled();
  await page.getByTestId("reader-play").click({ force: true });
  await page.getByTestId("tts-action-save").click({ force: true });
  await page.waitForTimeout(800);
  const danach = (await calls(page)).slice(vorher).map(([c]) => c);
  expect(
    danach.filter((c) => /^tts_(speak|save|translate$|store_translation)/.test(c)),
  ).toEqual([]);
});

test("fremde Übersetzungsereignisse erreichen das Feld nicht (lva#1256)", async ({ page }) => {
  await page.addInitScript(zweiSprachen);
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await page.getByTestId("tts-action-translate").click();
  // Fremd in beiden Formen: andere Vorlage und anderer Auftrag.
  const fremd = {
    kennung: stromKennung("Ein ganz anderer Text.", "English"),
    auftrag: "fremder-auftrag",
    tickets: ["fremder-auftrag"],
  };
  await emit(page, "tts-translate-start", {
    total: 2,
    chapters: 1,
    totalChars: 40,
    ...fremd,
  });
  await emit(
    page,
    "tts-translate-chunk",
    abschnitt("<Erzählerin> Fremd.", fremd),
  );
  await emit(page, "tts-translate-done", {
    ...fremd,
    text: "<Erzählerin> Fremd.",
  });
  await page.waitForTimeout(500);
  await expect(page.getByText("Fremd.", { exact: true })).toHaveCount(0);
  await emit(page, "tts-translate-chunk", abschnitt("<Erzählerin> Eigen."));
  await expect(page.getByText("Eigen.", { exact: true })).toBeVisible();
  await finish(page, "tts_translate", "<Erzählerin> Eigen.");
  await expect(editor).toHaveValue("Good day.");
  expect(await editor.inputValue()).not.toContain("Fremd.");
});

const loese = (page: Page, key: string) =>
  page.evaluate(
    (key) => (window as unknown as { __finish: (c: string, v: unknown) => void }).__finish(key, null),
    key,
  );

test("A→B→A: die verspätete Antwort für B erreicht das Feld von A nicht (lva#1256)", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__langStore = { English: "Good day.", French: "Bonjour." };
    w.__pageState = JSON.stringify({ translatedLangs: ["English", "French"] });
  });
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await page.evaluate(() => {
    (window as unknown as Record<string, unknown>).__holdLang = "French";
  });
  await page.getByTestId("lang-tab-French").click();
  await expect(editor).toHaveAttribute("readonly", "");
  await page.getByTestId("lang-tab-English").click();
  await expect(editor).toHaveValue("Good day.");
  await loese(page, "lang:French");
  await page.waitForTimeout(800);
  await expect(editor).toHaveValue("Good day.");
  await expect(editor).not.toHaveAttribute("readonly", "");
});

test("A dann B: die verspätete Antwort für A überschreibt B nicht (lva#1256)", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__langStore = { English: "Good day.", French: "Bonjour." };
    w.__holdLang = "English";
    w.__pageState = JSON.stringify({ translatedLangs: ["English", "French"] });
  });
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveAttribute("readonly", "");
  await page.getByTestId("lang-tab-French").click();
  await expect(editor).toHaveValue("Bonjour.");
  await loese(page, "lang:English");
  await page.waitForTimeout(800);
  await expect(editor).toHaveValue("Bonjour.");
  await expect(editor).not.toHaveAttribute("readonly", "");
});

for (const mitAbschnitt of [false, true]) {
  test(`Abbruch ${mitAbschnitt ? "mit" : "ohne"} Abschnitt liest neu und gibt die Korrektur frei (lva#1256)`, async ({
    page,
  }) => {
    await page.addInitScript(zweiSprachen);
    await open(page);
    await page.getByRole("tab", { name: "Übersetzung" }).click();
    const editor = page.locator("textarea:visible").first();
    await expect(editor).toHaveValue("Good day.");
    const lesungen = async () =>
      (await calls(page)).filter(([c]) => c === "tts_cached_translation").length;
    const vorher = await lesungen();
    await page.getByTestId("tts-action-translate").click();
    await emit(page, "tts-translate-start", { total: 2, chapters: 1, totalChars: 40 });
    if (mitAbschnitt) await emit(page, "tts-translate-chunk", abschnitt("<Erzählerin> Hello."));
    await finish(page, "tts_translate", null, "transform_cancelled");
    await expect(editor).toHaveValue("Good day.");
    await expect(editor).not.toHaveAttribute("readonly", "");
    expect(await lesungen()).toBeGreaterThan(vorher);
    expect((await calls(page)).filter(([c]) => c === "tts_store_translation")).toEqual([]);
  });
}

test("leere Korrektur bleibt leer und fällt nicht auf die Maschine zurück (lva#1256)", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__langStore = { English: "" };
    w.__pageState = JSON.stringify({ translatedLangs: ["English"] });
  });
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).not.toHaveAttribute("readonly", "");
  await expect(editor).toHaveValue("");
  await expect(page.getByTestId("translation-load-error")).toHaveCount(0);
  expect((await calls(page)).filter(([c]) => c === "tts_translate")).toEqual([]);
});

test("pausiertes Englisch wird bei bereitem Französisch nicht fortgesetzt (lva#1256)", async ({ page }) => {
  await page.addInitScript(zweiSprachen);
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = page.locator("textarea:visible").first();
  await expect(editor).toHaveValue("Good day.");
  await page.getByTestId("reader-play").click();
  await expect
    .poll(async () => (await calls(page)).some(([c]) => c === "tts_speak_text"))
    .toBe(true);
  await emit(page, "tts-speak-progress", { position: 1, total: 3 });
  await emit(page, "tts-state-changed", { phase: "idle", owns_server: false, message: null, server_up: true });
  await page.getByTestId("lang-tab-French").click();
  await expect(editor).toHaveValue("Bonjour.");
  const vorher = (await calls(page)).length;
  await page.getByTestId("reader-play").click();
  await expect
    .poll(async () => (await calls(page)).slice(vorher).some(([c]) => c.startsWith("tts_speak")))
    .toBe(true);
  const neu = (await calls(page)).slice(vorher);
  expect(neu.some(([c]) => c === "tts_speak_resume")).toBe(false);
  const gesprochen = neu.filter(([c]) => c.startsWith("tts_speak_text")).at(-1)!;
  expect(JSON.stringify(gesprochen[1])).toContain("Bonjour");
  expect(JSON.stringify(gesprochen[1])).not.toContain("Good day");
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

// lva#1256, Codex zu #1256 (5 HOCH, 3 MITTEL): ein Abschluss je Auftrag.
/** Kennung des letzten Startaufrufs. */
const kennungDesStarts = async (page: Page) =>
  String(((await namen(page, "tts_translate")).at(-1) as { jobId?: string }).jobId ?? "");
/** Was der Kern über den letzten Start weiß: läuft bzw. beendet. */
const kernStart = async (page: Page, running: boolean) =>
  page.evaluate(
    ([kennung, running]) => {
      const w = window as unknown as { __starts: Record<string, unknown> };
      w.__starts[kennung as string] = { running, error: null };
    },
    [await kennungDesStarts(page), running] as const,
  );

const uebersetzungOeffnen = async (page: Page) => {
  await open(page);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  return page.locator("textarea:visible").first();
};
const setze = (page: Page, name: string, wert: unknown) =>
  page.evaluate(
    ([name, wert]) => {
      (window as unknown as Record<string, unknown>)[name as string] = wert;
    },
    [name, wert] as const,
  );
const namen = async (page: Page, cmd: string) =>
  (await calls(page)).filter(([c]) => c === cmd).map(([, a]) => a);
/** Steht die Übersetzung in der Leseansicht, zum Feld wechseln. */
const zumFeld = async (page: Page) => {
  await page
    .getByRole("group", { name: "Ansicht" })
    .getByRole("button", { name: "Bearbeiten" })
    .click();
  return page.locator("textarea:visible").first();
};

test("Abbruch nach Teilstand mit bestätigter Korrektur: Teilstatus weg, jede Änderung wird abgelegt (lva#1256)", async ({ page }) => {
  await page.addInitScript(zweiSprachen);
  const editor = await uebersetzungOeffnen(page);
  await expect(editor).toHaveValue("Good day.");
  await page.getByTestId("tts-action-translate").click();
  await emit(page, "tts-translate-start", { total: 2, chapters: 1, totalChars: 40 });
  await emit(page, "tts-translate-chunk", abschnitt("<Erzählerin> Hello."));
  await finish(page, "tts_translate", null, "transform_cancelled");
  await expect(editor).toHaveValue("Good day.");
  await expect(editor).not.toHaveAttribute("readonly", "");
  await expect(page.getByTestId("tts-translate-partial")).toHaveCount(0);
  await editor.focus();
  await editor.press("Control+End");
  await page.keyboard.type(" Plus.");
  await expect.poll(async () => (await langStore(page)).English).toBe("Good day. Plus.");
});

test("wiederaufgenommener Auftrag endet nach Sprachwechsel: die aktuelle Auswahl wird neu gelesen (lva#1256)", async ({ page }) => {
  await page.addInitScript(zweiSprachen);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__jobs = true;
    w.__jobLang = "English";
  });
  await open(page);
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await page.getByTestId("lang-tab-French").click();
  // Während ein Auftrag läuft, zeigt die Übersetzung die Leseansicht.
  const seite = page.getByRole("document", { name: "Buchseiten" });
  await expect(seite).toHaveText("Bonjour.");
  const franzoesisch = async () =>
    (await namen(page, "tts_cached_translation")).filter(
      (a) => (a as { targetLang: string }).targetLang === "French",
    ).length;
  const vorher = await franzoesisch();
  await setze(page, "__jobDone", true);
  await expect.poll(franzoesisch).toBeGreaterThan(vorher);
  await expect(page.getByTestId("tts-translate-progress")).toHaveCount(0);
  const editor = await zumFeld(page);
  await expect(editor).toHaveValue("Bonjour.");
  await expect(editor).not.toHaveAttribute("readonly", "");
});

for (const zurueck of [false, true]) {
  test(`Ende nach Seitenwechsel ${zurueck ? "A→B→A" : "A→B"} mit gleichem Original: neu gelesen und frei (lva#1256)`, async ({ page }) => {
    await page.addInitScript(() => {
      const w = window as unknown as Record<string, unknown>;
      w.__pages = [
        { id: "pa", title: "Seite A" },
        { id: "pb", title: "Seite B" },
      ];
      const stand = JSON.stringify({ text: "Guten Tag.", tab: "translation", translatedLangs: ["English"] });
      w.__pageStates = { pa: stand, pb: stand };
      w.__langStore = { English: "Alte Fassung." };
    });
    await page.goto("/");
    await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
    const reiter = page.getByRole("tab", { name: "Übersetzung" });
    await reiter.click();
    let editor = await zumFeld(page);
    await expect(editor).toHaveValue("Alte Fassung.");
    await page.getByTestId("tts-action-translate").click();
    await emit(page, "tts-translate-start", { total: 2, chapters: 1, totalChars: 12 });
    await zuB(page);
    if (zurueck) {
      await page.locator(".tts-pages__list").getByText("Seite A", { exact: true }).first().click();
      await page.waitForTimeout(500);
    }
    await reiter.click();
    await page.evaluate(() => {
      (window as unknown as { __langStore: Record<string, string> }).__langStore.English = "Neue Fassung.";
    });
    await finish(page, "tts_translate", "Neue Fassung.");
    await expect(page.getByTestId("tts-translate-progress")).toHaveCount(0);
    editor = await zumFeld(page);
    await expect(editor).toHaveValue("Neue Fassung.");
    await expect(editor).not.toHaveAttribute("readonly", "");
    await expect(page.getByTestId("tts-translate-progress")).toHaveCount(0);
  });
}

test("geworfenes Error aus dem Übersetzungsaufruf: Abschluss läuft, Feld frei (lva#1256)", async ({ page }) => {
  await page.addInitScript(zweiSprachen);
  await page.addInitScript(() => {
    (window as unknown as Record<string, unknown>).__throwTranslate = true;
  });
  const editor = await uebersetzungOeffnen(page);
  await expect(editor).toHaveValue("Good day.");
  await page.getByTestId("tts-action-translate").click();
  await expect(page.getByText("Brücke gestört").first()).toBeVisible();
  await expect(page.getByTestId("tts-translate-progress")).toHaveCount(0);
  await expect(editor).toHaveValue("Good day.");
  await expect(editor).not.toHaveAttribute("readonly", "");
  // Frei erst, weil der Kern die Kennung als nie gestartet bestätigt hat.
  expect(await namen(page, "tts_transform_cancel")).toEqual([
    { kind: "translation", jobId: await kennungDesStarts(page) },
  ]);
});

test("Antwort des Übersetzungsaufrufs geht verloren: der Kern meldet die Kennung als beendet, abgeschlossen und frei (lva#1256)", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript(zweiSprachen);
  const editor = await uebersetzungOeffnen(page);
  await expect(editor).toHaveValue("Good day.");
  await page.getByTestId("tts-action-translate").click();
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await kernStart(page, false);
  await page.clock.runFor(75_000);
  await expect(page.getByTestId("tts-translate-progress")).toHaveCount(0);
  await zumFeld(page);
  await expect(editor).toHaveValue("Good day.");
  await expect(editor).not.toHaveAttribute("readonly", "");
});

test("hängende Auftragsabfrage nach der Wiederaufnahme: gesperrt, bis der Kern das Ende bestätigt (lva#1256)", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript(zweiSprachen);
  await page.addInitScript(() => {
    (window as unknown as Record<string, unknown>).__jobs = true;
  });
  await open(page);
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await setze(page, "__hangJob", true);
  await page.clock.runFor(120_000);
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await setze(page, "__hangJob", false);
  await setze(page, "__jobDone", true);
  await page.clock.runFor(60_000);
  await expect(page.getByTestId("tts-translate-progress")).toHaveCount(0);
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = await zumFeld(page);
  await expect(editor).toHaveValue("Good day.");
  await expect(editor).not.toHaveAttribute("readonly", "");
});

test("gescheiterte Auftragsabfragen lösen den Abschluss nicht aus und werden seltener (lva#1256)", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript(zweiSprachen);
  // Die Störung beginnt erst nach dem Laden: ohne bestätigten Stand bliebe das
  // Feld schon beim Laden gesperrt (eigene Tests unten).
  const editor = await uebersetzungOeffnen(page);
  await expect(editor).toHaveValue("Good day.");
  await setze(page, "__failJob", true);
  await page.getByTestId("tts-action-translate").click();
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  const abfragen = async () => (await namen(page, "tts_translate_job")).length;
  const vorher = await abfragen();
  await page.clock.runFor(120_000);
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  // Wachsender Abstand (bis 30 s), auch für Wache und Wiederaufnahme zusammen:
  // bei festen 2 s wären es rund 60 Abfragen.
  const inZweiMinuten = (await abfragen()) - vorher;
  expect(inZweiMinuten).toBeGreaterThan(3);
  expect(inZweiMinuten).toBeLessThan(20);
  await setze(page, "__failJob", false);
  await setze(page, "__jobs", true);
  await setze(page, "__jobDone", true);
  await page.clock.runFor(60_000);
  await expect(page.getByTestId("tts-translate-progress")).toHaveCount(0);
  await zumFeld(page);
  await expect(editor).toHaveValue("Good day.");
  await expect(editor).not.toHaveAttribute("readonly", "");
});

test("Wiederaufnahme: scheitert die erste Abfrage, wird erneut gefragt und dann gesperrt (lva#1256)", async ({ page }) => {
  await page.addInitScript(zweiSprachen);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__jobs = true;
    w.__failJob = true;
  });
  await open(page);
  await expect.poll(async () => (await namen(page, "tts_translate_job")).length).toBeGreaterThan(0);
  await expect(page.getByTestId("tts-translate-progress")).toHaveCount(0);
  await setze(page, "__failJob", false);
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible({ timeout: 20_000 });
});

test("Einfügen aus dem Menü, das erst nach dem Sprachwechsel ankommt, trifft die andere Sprache nicht (lva#1256)", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    // Gleicher Wortlaut in beiden Sprachen: nur das Feld unterscheidet sie.
    w.__langStore = { English: "Good day.", French: "Good day." };
    w.__pageState = JSON.stringify({ translatedLangs: ["English", "French"] });
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: {
        readText: () =>
          new Promise((resolve) => {
            w.__paste = () => resolve("Eingefügt.");
          }),
        writeText: async () => {},
      },
    });
  });
  const editor = await uebersetzungOeffnen(page);
  await expect(editor).toHaveValue("Good day.");
  await editor.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Einfügen", exact: true }).click();
  await page.getByTestId("lang-tab-French").click();
  await expect(editor).not.toHaveAttribute("readonly", "");
  await page.evaluate(() => (window as unknown as { __paste: () => void }).__paste());
  await expect(page.getByText("Einfügen abgebrochen: Seite gewechselt.")).toBeVisible();
  await page.waitForTimeout(900);
  await expect(editor).toHaveValue("Good day.");
  expect(await namen(page, "tts_store_translation")).toEqual([]);
});

test("eine überholte Fortschrittsantwort setzt den Teiltext nicht zurück (lva#1256)", async ({ page }) => {
  await page.addInitScript(() => {
    (window as unknown as Record<string, unknown>).__jobQueue = [];
  });
  await open(page);
  const offen = () =>
    page.evaluate(() => (window as unknown as { __jobQueue: unknown[] }).__jobQueue.length);
  const antworte = (nr: number, partial: string) =>
    page.evaluate(
      ([nr, partial]) =>
        (window as unknown as { __jobQueue: ((v: unknown) => void)[] }).__jobQueue[nr as number]({
          jobId: "auftrag-1",
          lang: "English",
          textKey: "k",
          done: 1,
          total: 4,
          chapters: 1,
          workers: [],
          partial,
          error: null,
          running: true,
          warnings: [],
        }),
      [nr, partial] as const,
    );
  await expect.poll(offen).toBe(1);
  await antworte(0, "Eins.");
  const seite = page.getByRole("document", { name: "Buchseiten" });
  await expect(seite).toHaveText("Eins.");
  const fortschritt = () =>
    // Wie der Kern: jedes Ereignis nennt seinen Auftrag.
    emit(page, "tts-transform-progress", {
      kind: "translation",
      done: 1,
      total: 4,
      auftrag: "auftrag-1",
      tickets: ["auftrag-1"],
    });
  await fortschritt();
  await expect.poll(offen).toBeGreaterThan(1);
  const aelter = await offen();
  await page.waitForTimeout(1100);
  await fortschritt();
  await expect.poll(offen).toBeGreaterThan(aelter);
  const alle = await offen();
  // Erst die neueren Antworten, dann die überholten.
  for (let nr = aelter; nr < alle; nr++) await antworte(nr, "Eins. Zwei.");
  for (let nr = 1; nr < aelter; nr++) await antworte(nr, "Eins.");
  await page.waitForTimeout(500);
  await expect(seite).toHaveText("Eins. Zwei.");
});

// lva#1256, Fixrunde 3: zwei Regeln. (1) Freigegeben wird nur, was bestätigt
// ist. (2) Nichts Laufendes wird beim Sichern vergessen.
const statusHinweis = (page: Page) =>
  page.getByTestId("translation-status-unknown");

test("unbekannter Erststand: das Feld bleibt gesperrt, ein inzwischen fertiger Auftrag wird übernommen (lva#1256)", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__langStore = {};
    w.__pageState = JSON.stringify({ translatedLangs: ["English"] });
    w.__failJob = true;
  });
  const editor = await uebersetzungOeffnen(page);
  await expect(statusHinweis(page)).toBeVisible();
  await expect(editor).toHaveAttribute("readonly", "");
  // Der Auftrag endet, bevor die Abfrage wieder gelingt: Ergebnis in der Ablage.
  await setze(page, "__langStore", { English: "Good day." });
  await setze(page, "__failJob", false);
  await expect(statusHinweis(page)).toHaveCount(0, { timeout: 20_000 });
  const feld = (await page.getByRole("group", { name: "Ansicht" }).count())
    ? await zumFeld(page)
    : editor;
  await expect(feld).toHaveValue("Good day.");
  await expect(feld).not.toHaveAttribute("readonly", "");
});

// Codex-Regel 1 (Prüfbefund zu 9295a0c4): Ein angenommener Abbruch setzt nur
// den Merker, der Auftrag endet erst nach dem Block. Solange der Stand nicht
// bestätigt ist, bleibt das Feld zu. Die beiden folgenden Tests verlangten
// vorher die Freigabe direkt nach dem Abbruch.
const unbestaetigtHinweis = (page: Page) =>
  page.getByTestId("translation-status-unconfirmed");

test("Status bleibt aus: der angenommene Abbruch allein gibt nicht frei, erst ein bestätigtes Ende (lva#1256)", async ({
  page,
}) => {
  await page.clock.install();
  await page.addInitScript(zweiSprachen);
  await page.addInitScript(() => {
    (window as unknown as Record<string, unknown>).__jobs = true;
  });
  // lva#1256: Erst nennt der Kern Kennung und Seite des Auftrags, dann bleibt
  // er stumm. Ohne bestätigte Kennung gäbe es keinen Abbruchknopf.
  const editor = await uebersetzungOeffnen(page);
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await setze(page, "__failJob", true);
  await page.clock.runFor(30_000);
  await expect(statusHinweis(page)).toContainText(
    "Der Stand des Übersetzungsauftrags ist nicht abrufbar.",
  );
  await expect(editor).toHaveAttribute("readonly", "");
  expect(await namen(page, "tts_transform_cancel")).toEqual([]);
  // Der Ausweg erscheint erst nach dem angenommenen Abbruch.
  await expect(page.getByTestId("translation-status-unlock")).toHaveCount(0);
  await page.getByTestId("translation-status-cancel").click();
  await expect(statusHinweis(page)).toContainText("Abbruch angefordert");
  expect(await namen(page, "tts_transform_cancel")).toEqual([
    { kind: "translation", jobId: "auftrag-1" },
  ]);
  // Die Abfrage bleibt gestört: gesperrt, es wird weiter abgefragt.
  const vorher = (await namen(page, "tts_translate_job")).length;
  await page.clock.runFor(60_000);
  expect((await namen(page, "tts_translate_job")).length).toBeGreaterThan(vorher);
  await expect(statusHinweis(page)).toBeVisible();
  await expect(editor).toHaveAttribute("readonly", "");
  // Jetzt bestätigt „läuft nicht“: neu lesen, frei.
  await setze(page, "__jobDone", true);
  await setze(page, "__failJob", false);
  await page.clock.runFor(60_000);
  await expect(statusHinweis(page)).toHaveCount(0);
  await expect(unbestaetigtHinweis(page)).toHaveCount(0);
  const feld = (await page.getByRole("group", { name: "Ansicht" }).count())
    ? await zumFeld(page)
    : editor;
  await expect(feld).toHaveValue("Good day.");
  await expect(feld).not.toHaveAttribute("readonly", "");
});

test("Status, Rückgabe und Ende-Ereignis bleiben aus: der Ausweg beendet nur das Warten, gekennzeichnet und gesperrt bis zur bestätigten Neulesung (lva#1256)", async ({
  page,
}) => {
  await page.clock.install();
  await page.addInitScript(zweiSprachen);
  const editor = await uebersetzungOeffnen(page);
  await expect(editor).toHaveValue("Good day.");
  await setze(page, "__jobs", true);
  await page.getByTestId("tts-action-translate").click();
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await page.clock.runFor(1_000);
  await setze(page, "__failJob", true);
  await page.clock.runFor(30_000);
  await expect(statusHinweis(page)).toBeVisible();
  await expect(page.getByTestId("translation-status-unlock")).toHaveCount(0);
  await page.getByTestId("translation-status-cancel").click();
  await page.clock.runFor(60_000);
  // Weiter gestört: gesperrt, keine Freigabe von selbst.
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  // Vorlesen und Export hängen am freigegebenen Feld.
  const speichern = page.getByRole("button", { name: "Als Audio speichern…" });
  await expect(speichern).toBeDisabled();
  await expect(statusHinweis(page)).toContainText(
    "Das Feld bleibt aber gesperrt, bis der Stand bestätigt ist.",
  );
  await page.getByTestId("translation-status-unlock").click();
  await expect(page.getByTestId("tts-translate-progress")).toHaveCount(0);
  const gesperrt = async () => {
    await expect(unbestaetigtHinweis(page)).toContainText(
      "Ohne bestätigten Stand freigegeben",
    );
    await expect(speichern).toBeDisabled();
    await expect(page.locator("textarea:visible:not([readonly])")).toHaveCount(0);
  };
  await page.clock.runFor(1_000);
  await gesperrt();
  await zumFeld(page);
  await expect(editor).toHaveValue("Good day.");
  // Die Folgeabfrage scheitert weiter: nichts ändert sich.
  await page.clock.runFor(60_000);
  await gesperrt();
  // Sprachwechsel und zurück: die Kennzeichnung bleibt.
  await page.getByTestId("lang-tab-French").click();
  await page.clock.runFor(2_000);
  await page.getByTestId("lang-tab-English").click();
  await page.clock.runFor(2_000);
  await gesperrt();
  // Ein neuer Übersetzungsstart löscht sie nicht.
  await page.getByTestId("tts-action-translate").click();
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await expect(unbestaetigtHinweis(page)).toBeVisible();
  await finish(page, "tts_translate", null, "transform_cancelled");
  await page.clock.runFor(5_000);
  await gesperrt();
  // „läuft“: dem Auftrag folgen, weiter gekennzeichnet und gesperrt.
  await setze(page, "__failJob", false);
  await page.clock.runFor(60_000);
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await expect(unbestaetigtHinweis(page)).toBeVisible();
  // Bestätigtes Ende: neu gelesen, frei.
  await setze(page, "__jobDone", true);
  await page.clock.runFor(60_000);
  await expect(unbestaetigtHinweis(page)).toHaveCount(0);
  await expect(statusHinweis(page)).toHaveCount(0);
  const feld = (await page.getByRole("group", { name: "Ansicht" }).count())
    ? await zumFeld(page)
    : editor;
  await expect(feld).toHaveValue("Good day.");
  await expect(feld).not.toHaveAttribute("readonly", "");
});

test("Auftrag einer anderen Sprache: hier gibt es keinen Abbruch, nur dort (lva#1256)", async ({
  page,
}) => {
  await page.clock.install();
  await page.addInitScript(zweiSprachen);
  const editor = await uebersetzungOeffnen(page);
  await expect(editor).toHaveValue("Good day.");
  await setze(page, "__jobs", true);
  await page.getByTestId("tts-action-translate").click();
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  // lva#1256: Kennung und Seite bestätigen, danach bleibt der Kern stumm.
  await page.clock.runFor(1_000);
  await setze(page, "__failJob", true);
  await page.getByTestId("lang-tab-French").click();
  await page.clock.runFor(30_000);
  await expect(statusHinweis(page)).toContainText(
    "gehört zu einer anderen Seite oder Sprache",
  );
  await expect(page.getByTestId("translation-status-cancel")).toHaveCount(0);
  await expect(page.getByTestId("translation-status-unlock")).toHaveCount(0);
  // Auch der Stopp am Fortschritt träfe den fremden Auftrag.
  const stopp = page
    .getByTestId("tts-translate-progress")
    .getByRole("button", { name: "Abbrechen" });
  await expect(stopp).toBeDisabled();
  expect(await namen(page, "tts_transform_cancel")).toEqual([]);
  // Zurück zum Auftrag: dort lässt er sich abbrechen.
  await page.getByTestId("lang-tab-English").click();
  await expect(page.getByTestId("translation-status-cancel")).toBeVisible();
  await expect(stopp).toBeEnabled();
  await expect(statusHinweis(page)).not.toContainText(
    "gehört zu einer anderen Seite oder Sprache",
  );
});

test("scheitert nur der Aufruf, während der Auftrag läuft, wird er verfolgt statt freigegeben (lva#1256)", async ({
  page,
}) => {
  await page.addInitScript(zweiSprachen);
  const editor = await uebersetzungOeffnen(page);
  await expect(editor).toHaveValue("Good day.");
  await setze(page, "__throwTranslate", true);
  await setze(page, "__jobs", true);
  await page.getByTestId("tts-action-translate").click();
  await expect
    .poll(async () => (await namen(page, "tts_translate_job")).length)
    .toBeGreaterThan(1);
  await page.waitForTimeout(500);
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await expect(page.locator("textarea:visible[readonly]")).not.toHaveCount(0);
});

test("Abbruch: nach dem Neuladen ist der Auftrag einer anderen Seite nicht abbrechbar (lva#1256)", async ({
  page,
}) => {
  await page.addInitScript(zweiSprachen);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__jobs = true;
    // Gleicher Text, gleiche Sprache, andere Seite.
    w.__jobPageId = "p9";
  });
  await open(page);
  const stopp = page
    .getByTestId("tts-translate-progress")
    .getByRole("button", { name: "Abbrechen" });
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await page.waitForTimeout(500);
  await expect(stopp).toBeDisabled();
  expect(await namen(page, "tts_transform_cancel")).toEqual([]);
});

test("Abbruch: ohne bestätigte Kennung gibt es keinen Abbruchknopf (lva#1256)", async ({
  page,
}) => {
  await page.addInitScript(zweiSprachen);
  await page.addInitScript(() => {
    (window as unknown as Record<string, unknown>).__failJob = true;
  });
  await uebersetzungOeffnen(page);
  await expect(statusHinweis(page)).toBeVisible();
  await expect(page.getByTestId("translation-status-cancel")).toHaveCount(0);
  await expect(page.getByTestId("translation-status-unlock")).toHaveCount(0);
});

test("Abbruch: passt die Kennung nicht mehr, wird nichts als abgebrochen gemeldet (lva#1256)", async ({
  page,
}) => {
  await page.addInitScript(zweiSprachen);
  await uebersetzungOeffnen(page);
  await setze(page, "__jobs", true);
  await setze(page, "__cancelError", "job_mismatch");
  await page.getByTestId("tts-action-translate").click();
  await page
    .getByTestId("tts-translate-progress")
    .getByRole("button", { name: "Abbrechen" })
    .click();
  await expect(
    page.getByText("Dieser Übersetzungsauftrag läuft nicht mehr."),
  ).toBeVisible();
  expect(await namen(page, "tts_transform_cancel")).toEqual([
    { kind: "translation", jobId: "auftrag-1" },
  ]);
});

// ---------------------------------------------------------------------------
// lva#1256 (PR A), Nachweis 1: gleicher Text auf zwei Seiten; bearbeitbar ist
// das Feld nur im Zustand „bereit“.

const zweiSeitenGleich = () => {
  const w = window as unknown as Record<string, unknown>;
  w.__pages = [
    { id: "pa", title: "Seite A" },
    { id: "pb", title: "Seite B" },
  ];
  const stand = JSON.stringify({
    text: "Guten Morgen zusammen.",
    tab: "translation",
    translatedLangs: ["English", "French"],
  });
  w.__pageStates = { pa: stand, pb: stand };
  w.__ablage = {
    "pa|English": "Good morning A.",
    "pb|English": "Good morning B.",
    "pa|French": "Bonjour A.",
  };
};
/** Das Feld, das Eingaben annimmt (nur im Zustand „bereit“). */
const offen = (page: Page) => page.locator("textarea:visible:not([readonly])");
const seite = (page: Page, name: "Seite A" | "Seite B") =>
  page.locator(".tts-pages__list").getByText(name, { exact: true }).first().click();
const ablageInhalt = (page: Page) =>
  page.evaluate(
    () => (window as unknown as { __ablage: Record<string, string> }).__ablage,
  );
const warteschlangeLaenge = (page: Page) =>
  page.evaluate(() => (window as unknown as { __jobQueue: unknown[] }).__jobQueue.length);
const beantworte = (page: Page, nr: number, wert: unknown) =>
  page.evaluate(
    ([nr, wert]) =>
      (window as unknown as { __jobQueue: ((v: unknown) => void)[] }).__jobQueue[nr as number](wert),
    [nr, wert] as const,
  );

const beginn = async (page: Page) => {
  await page.addInitScript(zweiSeitenGleich);
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = await zumFeld(page);
  await expect(editor).toHaveValue("Good morning A.");
  await expect(offen(page)).toHaveCount(1);
  return editor;
};

type Stoerung = { name: string; lauf: (page: Page) => Promise<void> };
const stoerungen: Stoerung[] = [
  {
    name: "Seitenwechsel bei gleichem Text",
    lauf: async (page) => {
      await setze(page, "__halt", "pb|English");
      await seite(page, "Seite B");
      await expect
        .poll(async () =>
          (await namen(page, "tts_cached_translation")).some(
            (a) => (a as { pageId?: string }).pageId === "pb",
          ),
        )
        .toBe(true);
      await expect(offen(page)).toHaveCount(0);
      await expect(page.locator("textarea:visible").first()).not.toHaveValue("Good morning A.");
      await finish(page, "ablage:pb|English", null);
      await expect(page.locator("textarea:visible").first()).toHaveValue("Good morning B.");
    },
  },
  {
    name: "Sprachwechsel",
    lauf: async (page) => {
      await setze(page, "__halt", "pa|French");
      await page.getByTestId("lang-tab-French").click();
      await expect(offen(page)).toHaveCount(0);
      await finish(page, "ablage:pa|French", null);
      await expect(page.locator("textarea:visible").first()).toHaveValue("Bonjour A.");
    },
  },
  {
    name: "verspäteter Stillstand für die vorige Seite",
    lauf: async (page) => {
      await setze(page, "__jobQueue", []);
      await seite(page, "Seite B");
      await expect.poll(() => warteschlangeLaenge(page)).toBeGreaterThan(0);
      await seite(page, "Seite A");
      await expect.poll(() => warteschlangeLaenge(page)).toBeGreaterThan(1);
      // „Läuft nicht“ für B kommt erst jetzt: A bleibt gesperrt.
      await beantworte(page, 0, null);
      await page.waitForTimeout(300);
      await expect(offen(page)).toHaveCount(0);
      const letzte = (await warteschlangeLaenge(page)) - 1;
      await beantworte(page, letzte, null);
      await setze(page, "__jobQueue", null);
      await expect(page.locator("textarea:visible").first()).toHaveValue("Good morning A.");
    },
  },
  {
    name: "Auftrag einer anderen Seite (fremder Abbruch)",
    lauf: async (page) => {
      await setze(page, "__jobs", true);
      await setze(page, "__jobPageId", "pb");
      await page.getByTestId("lang-tab-French").click();
      await page.getByTestId("lang-tab-English").click();
      const fortschritt = page.getByTestId("tts-translate-progress");
      await expect(fortschritt).toBeVisible();
      await expect(offen(page)).toHaveCount(0);
      await page.waitForTimeout(500);
      await expect(fortschritt.getByRole("button", { name: "Abbrechen" })).toBeDisabled();
      expect(await namen(page, "tts_transform_cancel")).toEqual([]);
      await setze(page, "__jobDone", true);
      await page.clock.runFor(60_000);
      await expect(fortschritt).toHaveCount(0);
    },
  },
  {
    name: "fehlgeschlagene Neulesung nach einem Abbruch",
    lauf: async (page) => {
      await page.getByTestId("tts-action-translate").click();
      await expect(offen(page)).toHaveCount(0);
      await setze(page, "__leseFehler", "pa|English");
      await finish(page, "tts_translate", null, "transform_cancelled");
      await expect(page.getByTestId("translation-load-error")).toBeVisible();
      await expect(offen(page)).toHaveCount(0);
      // Zeit allein gibt nichts frei.
      await page.clock.runFor(60_000);
      await expect(offen(page)).toHaveCount(0);
      await setze(page, "__leseFehler", null);
      await page.getByTestId("translation-load-retry").click();
    },
  },
];

for (const { name, lauf } of stoerungen) {
  test(`nur „bereit“ ist bearbeitbar: ${name} (lva#1256)`, async ({ page }) => {
    await page.clock.install();
    await beginn(page);
    await lauf(page);
    await expect(offen(page)).toHaveCount(1);
    // Die Korrekturen und Fassungen der anderen Seite blieben unberührt.
    expect(await ablageInhalt(page)).toEqual({
      "pa|English": "Good morning A.",
      "pb|English": "Good morning B.",
      "pa|French": "Bonjour A.",
    });
  });
}

// ---------------------------------------------------------------------------
// lva#1256 (PR A), Nachweis 2: die Korrekturkette. Neuerer Text während des
// Schreibens, Fehler, Start, Abbruch, Löschung: am Ende zählt die letzte Fassung.

test("neuerer Text während eines hängenden Schreibens: die letzte Fassung gewinnt (lva#1256)", async ({ page }) => {
  await page.clock.install();
  const editor = await beginn(page);
  await setze(page, "__haltSpeichern", true);
  await editor.fill("Eins.");
  await page.clock.runFor(1_000);
  await editor.fill("Zwei.");
  await page.clock.runFor(1_000);
  expect((await ablageInhalt(page))["pa|English"]).toBe("Good morning A.");
  await finish(page, "speichern", null);
  await expect.poll(async () => (await ablageInhalt(page))["pa|English"]).toBe("Zwei.");
});

test("Seitenwechsel innerhalb der Ruhezeit: die Korrektur wird für die alte Seite gespeichert (lva#1256)", async ({ page }) => {
  await page.clock.install();
  const editor = await beginn(page);
  await editor.fill("Meine Fassung A.");
  await seite(page, "Seite B");
  await expect(page.locator("textarea:visible").first()).toHaveValue("Good morning B.");
  await page.clock.runFor(1_000);
  await expect.poll(async () => (await ablageInhalt(page))["pa|English"]).toBe("Meine Fassung A.");
  expect((await ablageInhalt(page))["pb|English"]).toBe("Good morning B.");
});

test("Start mit nicht speicherbarer Korrektur wird verweigert, danach gelingt er (lva#1256)", async ({ page }) => {
  await page.clock.install();
  const editor = await beginn(page);
  await setze(page, "__failStore", true);
  await editor.fill("Ungespeichert.");
  await page.getByTestId("tts-action-translate").click();
  await expect(
    page.getByText("Die letzten Korrekturen dieser Seite sind noch nicht gespeichert."),
  ).toBeVisible();
  expect(await namen(page, "tts_translate")).toEqual([]);
  await expect(editor).toHaveValue("Ungespeichert.");
  await expect(offen(page)).toHaveCount(1);
  await setze(page, "__failStore", false);
  await page.getByTestId("tts-action-translate").click();
  await expect.poll(async () => (await namen(page, "tts_translate")).length).toBe(1);
  // Vor dem Start war die Korrektur gespeichert.
  expect((await ablageInhalt(page))["pa|English"]).toBe("Ungespeichert.");
  await finish(page, "tts_translate", null, "transform_cancelled");
  await expect(page.locator("textarea:visible").first()).toHaveValue("Ungespeichert.");
  await expect(offen(page)).toHaveCount(1);
});

test("Start während eines laufenden Schreibens wartet, sperrt das Feld und startet erst danach (lva#1256)", async ({ page }) => {
  await page.clock.install();
  const editor = await beginn(page);
  await setze(page, "__haltSpeichern", true);
  await editor.fill("Fast fertig.");
  await page.getByTestId("tts-action-translate").click();
  await expect(offen(page)).toHaveCount(0);
  await page.getByTestId("tts-action-translate").click();
  expect(await namen(page, "tts_translate")).toEqual([]);
  await finish(page, "speichern", null);
  await expect.poll(async () => (await namen(page, "tts_translate")).length).toBe(1);
  expect((await ablageInhalt(page))["pa|English"]).toBe("Fast fertig.");
  await finish(page, "tts_translate", null, "transform_cancelled");
  await expect(page.locator("textarea:visible").first()).toHaveValue("Fast fertig.");
});

test("Seite löschen mit offener Korrektur: nicht mehr schreiben, Text mit Kopieren und Verwerfen erreichbar (lva#1256)", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: async (s: string) => void (w.__kopiert = s), readText: async () => "" },
    });
  });
  const editor = await beginn(page);
  await setze(page, "__failStore", true);
  await editor.fill("Nur hier erhalten.");
  await page.locator("[data-page-row='pa']").hover();
  await page.locator("[data-page-row='pa']").getByRole("button", { name: "Seite löschen" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Seite löschen" }).click();
  const hinweis = page.getByTestId("correction-orphan");
  await expect(hinweis).toContainText("Nur hier erhalten.");
  await setze(page, "__failStore", false);
  const vorher = (await namen(page, "tts_store_translation")).length;
  await page.waitForTimeout(1_500);
  expect((await namen(page, "tts_store_translation")).length).toBe(vorher);
  await page.getByTestId("correction-orphan-copy").click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __kopiert?: string }).__kopiert)).toBe("Nur hier erhalten.");
  await expect(hinweis).toBeVisible();
  await page.getByTestId("correction-orphan-discard").click();
  await expect(hinweis).toHaveCount(0);
});

// ---------------------------------------------------------------------------
// lva#1256 (PR A), Prüferbefunde.

// Ein verweigerter Start darf eine laufende Lesung oder Statusabfrage nicht
// entwerten, sonst bleibt das Feld ohne Ausweg gesperrt.
for (const offenes of ["Lesung", "Statusabfrage"] as const)
  test(`verweigerter Start, während die ${offenes} läuft: das Feld wird wieder bearbeitbar (lva#1256)`, async ({ page }) => {
    const editor = await beginn(page);
    await setze(page, "__failStore", true);
    await editor.fill("Ungespeichert.");
    if (offenes === "Lesung") await setze(page, "__halt", "pa|French");
    else await setze(page, "__jobQueue", []);
    await page.getByTestId("lang-tab-French").click();
    if (offenes === "Statusabfrage")
      await expect.poll(() => warteschlangeLaenge(page)).toBeGreaterThan(0);
    await expect(offen(page)).toHaveCount(0);
    await page.getByTestId("tts-action-translate").click();
    await expect(
      page.getByText("Die letzten Korrekturen dieser Seite sind noch nicht gespeichert."),
    ).toBeVisible();
    if (offenes === "Lesung") await finish(page, "ablage:pa|French", null);
    else {
      await beantworte(page, (await warteschlangeLaenge(page)) - 1, null);
      await setze(page, "__jobQueue", null);
    }
    await expect(page.locator("textarea:visible").first()).toHaveValue("Bonjour A.");
    await expect(offen(page)).toHaveCount(1);
    expect(await namen(page, "tts_translate")).toEqual([]);
  });

test("Lesung endet, während der Start auf ein hängendes Ablegen wartet: danach bearbeitbar (lva#1256)", async ({ page }) => {
  await page.clock.install();
  const editor = await beginn(page);
  await setze(page, "__haltSpeichern", true);
  await editor.fill("Nie bestätigt.");
  await setze(page, "__halt", "pa|French");
  await page.getByTestId("lang-tab-French").click();
  await expect(offen(page)).toHaveCount(0);
  await page.getByTestId("tts-action-translate").click();
  await finish(page, "ablage:pa|French", null);
  // Solange der Start angefragt ist, bleibt das Feld zu.
  await expect(offen(page)).toHaveCount(0);
  await page.clock.runFor(11_000);
  await expect(
    page.getByText("Die letzten Korrekturen dieser Seite sind noch nicht gespeichert."),
  ).toBeVisible();
  await expect(page.locator("textarea:visible").first()).toHaveValue("Bonjour A.");
  await expect(offen(page)).toHaveCount(1);
  expect(await namen(page, "tts_translate")).toEqual([]);
});

// ---------------------------------------------------------------------------
// lva#1256: Die Startkennung entsteht vor dem Aufruf; frei wird das Feld erst,
// wenn der Kern genau sie als beendet oder als nie gestartet bestätigt.

test("Startkennung: solange der Kern sie nicht kennt, gibt kein „null“ frei; der späte Start wird verfolgt (lva#1256)", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript(zweiSprachen);
  const editor = await uebersetzungOeffnen(page);
  await expect(editor).toHaveValue("Good day.");
  await setze(page, "__startSpaet", true);
  await page.getByTestId("tts-action-translate").click();
  const fortschritt = page.getByTestId("tts-translate-progress");
  await expect(fortschritt).toBeVisible();
  await page.clock.runFor(5 * 60_000);
  await expect(fortschritt).toBeVisible();
  await expect(offen(page)).toHaveCount(0);
  await expect(statusHinweis(page)).toBeVisible();
  const kennung = await kennungDesStarts(page);
  expect(kennung.length).toBeGreaterThan(10);
  expect(
    (await namen(page, "tts_translate_job")).filter(
      (a) => (a as { jobId?: string | null }).jobId === kennung,
    ).length,
  ).toBeGreaterThan(3);
  // Jetzt kommt der Start im Kern an und läuft.
  await kernStart(page, true);
  await page.clock.runFor(60_000);
  await expect(statusHinweis(page)).toHaveCount(0);
  await expect(fortschritt).toBeVisible();
  await setze(page, "__langStore", { English: "Neu vom Kern." });
  await kernStart(page, false);
  await page.clock.runFor(60_000);
  await expect(fortschritt).toHaveCount(0);
  await zumFeld(page);
  await expect(editor).toHaveValue("Neu vom Kern.");
  await expect(offen(page)).toHaveCount(1);
});

test("Startkennung: ein früherer, beendeter Auftrag desselben Texts beendet den neuen Start nicht (lva#1256)", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript(zweiSprachen);
  await page.addInitScript(() => {
    (window as unknown as Record<string, unknown>).__altAuftrag = true;
  });
  const editor = await uebersetzungOeffnen(page);
  await expect(editor).toHaveValue("Good day.");
  await setze(page, "__startSpaet", true);
  await page.getByTestId("tts-action-translate").click();
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await page.clock.runFor(30_000);
  await expect(page.getByTestId("tts-translate-progress")).toBeVisible();
  await expect(offen(page)).toHaveCount(0);
});

test("Startkennung: Abbruch eines unbestätigten Starts sperrt sie im Kern, erst dann frei (lva#1256)", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript(zweiSprachen);
  const editor = await uebersetzungOeffnen(page);
  await expect(editor).toHaveValue("Good day.");
  await setze(page, "__startSpaet", true);
  await page.getByTestId("tts-action-translate").click();
  await page.clock.runFor(60_000);
  await expect(offen(page)).toHaveCount(0);
  await page.getByTestId("translation-status-cancel").click();
  expect(await namen(page, "tts_transform_cancel")).toEqual([
    { kind: "translation", jobId: await kennungDesStarts(page) },
  ]);
  await page.clock.runFor(30_000);
  await expect(page.getByTestId("tts-translate-progress")).toHaveCount(0);
  await expect(statusHinweis(page)).toHaveCount(0);
  await zumFeld(page);
  await expect(editor).toHaveValue("Good day.");
  await expect(offen(page)).toHaveCount(1);
});

// ---------------------------------------------------------------------------
// lva#1256: Die Bestätigung eines Schreibens darf beim Löschen nichts vergessen,
// und das Neuladen nichts Vorgemerktes verlieren.

test("Seite löschen: bestätigt sich das Schreiben vor der Löschantwort, bleibt der Text erreichbar (lva#1256)", async ({ page }) => {
  await page.clock.install();
  const editor = await beginn(page);
  await setze(page, "__haltSpeichern", true);
  await editor.fill("Gerade noch getippt.");
  await page.clock.runFor(1_000);
  await expect.poll(async () => (await namen(page, "tts_store_translation")).length).toBe(1);
  await setze(page, "__haltLoeschen", true);
  await page.locator("[data-page-row='pa']").hover();
  await page.locator("[data-page-row='pa']").getByRole("button", { name: "Seite löschen" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Seite löschen" }).click();
  await expect.poll(async () => (await namen(page, "pages_delete")).length).toBe(1);
  await finish(page, "speichern", null);
  await finish(page, "loeschen", null);
  await expect(page.getByTestId("correction-orphan")).toContainText("Gerade noch getippt.");
});

const neuOeffnen = async (page: Page) => {
  await page.reload();
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  await page.getByRole("tab", { name: "Übersetzung" }).click();
};

test("Neuladen, während ein Schreiben läuft: der neuere Text wird nach dem Start geschrieben (lva#1256)", async ({ page }) => {
  const editor = await beginn(page);
  await setze(page, "__haltSpeichern", true);
  await editor.fill("Älterer Text.");
  await expect.poll(async () => (await namen(page, "tts_store_translation")).length).toBe(1);
  await editor.fill("Neuerer Text.");
  await neuOeffnen(page);
  await expect.poll(async () => (await ablageInhalt(page))["pa|English"]).toBe("Neuerer Text.");
  await expect(await zumFeld(page)).toHaveValue("Neuerer Text.");
  // Bestätigt ist bestätigt: beim nächsten Start wird nichts erneut geschrieben.
  await neuOeffnen(page);
  await expect(await zumFeld(page)).toHaveValue("Good morning A.");
  expect(await namen(page, "tts_store_translation")).toEqual([]);
});

test("Neuladen, Seite inzwischen weg: der vorgemerkte Text wird angeboten statt geschrieben (lva#1256)", async ({ page }) => {
  await page.addInitScript(zweiSeitenGleich);
  await page.addInitScript(() => {
    if (sessionStorage.getItem("ohneA"))
      (window as unknown as Record<string, unknown>).__pages = [{ id: "pb", title: "Seite B" }];
  });
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  const editor = await zumFeld(page);
  await expect(editor).toHaveValue("Good morning A.");
  await setze(page, "__failStore", true);
  await editor.fill("Ohne Seite erhalten.");
  await page.evaluate(() => sessionStorage.setItem("ohneA", "1"));
  await page.reload();
  const hinweis = page.getByTestId("correction-orphan");
  await expect(hinweis).toContainText("Ohne Seite erhalten.");
  expect(await namen(page, "tts_store_translation")).toEqual([]);
  // Verwerfen gilt auch über das Neuladen hinweg.
  await page.getByTestId("correction-orphan-discard").click();
  await page.reload();
  await expect(page.getByRole("navigation", { name: "Hauptnavigation" })).toBeVisible();
  await page.waitForTimeout(800);
  await expect(hinweis).toHaveCount(0);
});

// Übernahme der Fassung v2 (main legte Korrekturen ohne Seite ab).
const bestand = (sprachen: string[]) => {
  const w = window as unknown as Record<string, unknown>;
  w.__pages = [{ id: "pa", title: "Seite A" }];
  w.__pageStates = {
    pa: JSON.stringify({
      text: "Guten Morgen zusammen.",
      tab: "translation",
      translatedLangs: sprachen,
    }),
  };
  w.__ablage = {};
  w.__v2 = "Good morning, old correction.";
};
const bestandOeffnen = async (page: Page, sprachen: string[]) => {
  await page.addInitScript(bestand, sprachen);
  await page.goto("/");
  await page.getByRole("navigation").getByRole("button", { name: "Vorlesen", exact: true }).click();
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  return page.locator("textarea:visible").first();
};

test("Bestand aus main: die Seite kennt die Sprache, die Fassung v2 wird als ihre Korrektur gezeigt (lva#1256)", async ({ page }) => {
  const editor = await bestandOeffnen(page, ["English"]);
  await zumFeld(page);
  await expect(editor).toHaveValue("Good morning, old correction.");
  await expect(offen(page)).toHaveCount(1);
  await expect(page.getByTestId("earlier-translation")).toHaveCount(0);
  expect(await namen(page, "tts_adopt_earlier_translation")).toEqual([
    { pageId: "pa", texts: ["Guten Morgen zusammen."], targetLang: "English" },
  ]);
  // Danach ist sie eine gewöhnliche Korrektur dieser Seite.
  await editor.fill("Good morning, edited.");
  await expect
    .poll(async () => (await ablageInhalt(page))["pa|English"])
    .toBe("Good morning, edited.");
  await expect(page.getByTestId("earlier-translation")).toHaveCount(0);
});

test("ohne Beleg in der Seite wird die Fassung v2 nur angeboten, nicht übernommen (lva#1256)", async ({ page }) => {
  const editor = await bestandOeffnen(page, []);
  await expect(page.getByTestId("earlier-translation")).toBeVisible();
  await expect(editor).toHaveValue("");
  expect(await namen(page, "tts_adopt_earlier_translation")).toEqual([]);
  expect(await ablageInhalt(page)).toEqual({});
});

test("Fassung v2 nicht lesbar: Fehler statt leerem Feld, „Erneut laden“ übernimmt sie (lva#1256)", async ({ page }) => {
  await page.addInitScript(() => {
    (window as unknown as Record<string, unknown>).__v2Fehler = true;
  });
  const editor = await bestandOeffnen(page, ["English"]);
  await expect(page.getByTestId("translation-load-error")).toContainText(
    "Übersetzung nicht lesbar",
  );
  await expect(offen(page)).toHaveCount(0);
  expect(await namen(page, "tts_store_translation")).toEqual([]);
  await setze(page, "__v2Fehler", false);
  await page.getByTestId("translation-load-retry").click();
  await expect(page.getByTestId("translation-load-error")).toHaveCount(0);
  await zumFeld(page);
  await expect(editor).toHaveValue("Good morning, old correction.");
});

// ---------------------------------------------------------------------------
// lva#1256 (PR A, Abnahmeliste): Gegenläufe mit einem Kern, der das Neuladen
// übersteht (kernFake.ts). Die Kennung A<n> nennt den Abnahmepunkt.

const ALT = "Meine alte Fassung.";
const NEUERE = "Neuere Fassung von anderswo.";

const mitKern = async (page: Page, maschinell: string | null = "Good day.") => {
  const kern = new KernFake({ p1: ORIGINAL });
  await kern.verbinde(page);
  if (maschinell !== null)
    kern.maschinell.set(
      JSON.stringify(["p1", ORIGINAL, "English"]),
      maschinell,
    );
  return kern;
};
const oeffneUebersetzung = async (page: Page) => {
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  return zumFeld(page);
};
const karte = (page: Page) => page.getByTestId("correction-orphan");
const fortschritt = (page: Page) => page.getByTestId("tts-translate-progress");
/** Getippt, aber die Ablage hat vor dem Neuladen nicht geantwortet. */
const tippeOhneBestaetigung = async (
  page: Page,
  kern: KernFake,
  wert: string,
) => {
  const editor = page.locator("textarea:visible").first();
  await expect(offen(page)).toHaveCount(1);
  kern.halteAblage = true;
  await editor.fill(wert);
  await expect
    .poll(
      () => kern.aufrufe.filter(([c]) => c === "tts_store_translation").length,
    )
    .toBe(1);
  // Die hängende Ablage kommt nie mehr an.
  kern.verwerfeAblagen();
};

test("A1: verspäteter Start nach Abbruch und über 1.024 weiteren Starts beginnt nicht", async ({
  page,
}) => {
  await page.clock.install();
  const kern = await mitKern(page);
  const editor = await oeffneUebersetzung(page);
  await expect(editor).toHaveValue("Good day.");
  kern.halteStarts = true;
  await page.getByTestId("tts-action-translate").click();
  await expect.poll(() => kern.angekommen).toBe(1);
  await page.clock.runFor(60_000);
  await page.getByTestId("translation-status-cancel").click();
  await page.clock.runFor(30_000);
  await expect(fortschritt(page)).toHaveCount(0);
  kern.weitereStarts("p1", 1025);
  await kern.liefere();
  await page.clock.runFor(30_000);
  expect(kern.auftrag).toBeNull();
});

test("A1: verlorene Antwort und über 1.024 weitere Starts lassen das Feld nicht dauerhaft gesperrt", async ({
  page,
}) => {
  await page.clock.install();
  const kern = await mitKern(page);
  const editor = await oeffneUebersetzung(page);
  await expect(editor).toHaveValue("Good day.");
  kern.verschluckeAntwort = true;
  kern.statusGestoert = true;
  await page.getByTestId("tts-action-translate").click();
  await expect.poll(() => kern.auftrag?.running ?? false).toBe(true);
  kern.beende("Fertig übersetzt.");
  kern.weitereStarts("p1", 1025);
  kern.auftrag = null;
  kern.auftraege = [];
  kern.statusGestoert = false;
  await page.clock.runFor(5 * 60_000);
  await expect(fortschritt(page)).toHaveCount(0);
  await zumFeld(page);
  await expect(offen(page)).toHaveValue("Fertig übersetzt.");
});

test("A1: Neuladen vor Kernankunft entwertet den Start, er beginnt auch später nicht", async ({
  page,
}) => {
  const kern = await mitKern(page);
  const editor = await oeffneUebersetzung(page);
  await expect(editor).toHaveValue("Good day.");
  kern.halteStarts = true;
  await page.getByTestId("tts-action-translate").click();
  await expect.poll(() => kern.angekommen).toBe(1);
  await neuOeffnen(page);
  await zumFeld(page);
  await expect(offen(page)).toHaveValue("Good day.");
  await kern.liefere();
  await page.waitForTimeout(500);
  expect(kern.auftrag).toBeNull();
});

test("A1: Neuladen nach Kernankunft folgt dem laufenden Auftrag, das Feld bleibt gesperrt", async ({
  page,
}) => {
  const kern = await mitKern(page);
  const editor = await oeffneUebersetzung(page);
  await expect(editor).toHaveValue("Good day.");
  await page.getByTestId("tts-action-translate").click();
  await expect.poll(() => kern.auftrag?.running ?? false).toBe(true);
  await neuOeffnen(page);
  await expect(fortschritt(page)).toBeVisible();
  await expect(offen(page)).toHaveCount(0);
});

/** Auftrag A läuft, wird im Kern abgebrochen und beendet; dann läuft B mit
 *  derselben Vorlage. */
const aDannB = async (page: Page, kern: KernFake) => {
  await page.getByTestId("tts-action-translate").click();
  await expect.poll(() => kern.auftrag?.running ?? false).toBe(true);
  const a = kern.auftrag!;
  kern.beende(null, "transform_cancelled");
  await expect(fortschritt(page)).toHaveCount(0);
  await page.getByTestId("tts-action-translate").click();
  await expect
    .poll(() => kern.auftrag !== a && !!kern.auftrag?.running)
    .toBe(true);
  await expect(fortschritt(page)).toBeVisible();
  return a;
};

test("A2: verspäteter Teiltext von A erscheint nicht in B (gleiche Vorlage)", async ({
  page,
}) => {
  const kern = await mitKern(page);
  const editor = await oeffneUebersetzung(page);
  await expect(editor).toHaveValue("Good day.");
  const a = await aDannB(page, kern);
  await kern.ereignis(
    page,
    "tts-translate-chunk",
    a,
    abschnitt("Teiltext von A."),
  );
  await page.waitForTimeout(500);
  await expect(page.getByText("Teiltext von A.")).toHaveCount(0);
  expect(
    await page
      .locator("textarea")
      .evaluateAll((alle) =>
        alle.map((t) => (t as HTMLTextAreaElement).value).join("\n"),
      ),
  ).not.toContain("Teiltext von A.");
});

test("A2: spätes Ende von A beendet B nicht, auch bei gescheiterter Statusabfrage", async ({
  page,
}) => {
  await page.clock.install();
  const kern = await mitKern(page);
  const editor = await oeffneUebersetzung(page);
  await expect(editor).toHaveValue("Good day.");
  const a = await aDannB(page, kern);
  kern.statusGestoert = true;
  await kern.ereignis(page, "tts-translate-done", a, {
    ok: true,
    lang: "English",
  });
  await page.clock.runFor(2 * 60_000);
  await expect(fortschritt(page)).toBeVisible();
  await expect(offen(page)).toHaveCount(0);
});

test("A2: nach dem Neuladen beendet das späte Ende von A den verfolgten Auftrag B nicht", async ({
  page,
}) => {
  const kern = await mitKern(page);
  const editor = await oeffneUebersetzung(page);
  await expect(editor).toHaveValue("Good day.");
  const a = await aDannB(page, kern);
  await neuOeffnen(page);
  await expect(fortschritt(page)).toBeVisible();
  await page.waitForTimeout(300);
  await kern.ereignis(page, "tts-translate-done", a, {
    ok: true,
    lang: "English",
  });
  await page.waitForTimeout(800);
  await expect(fortschritt(page)).toBeVisible();
  await expect(offen(page)).toHaveCount(0);
  // B selbst endet: dann wird frei.
  const b = kern.auftrag!;
  kern.beende("Ergebnis B.");
  await kern.ereignis(page, "tts-translate-done", b, {
    ok: true,
    lang: "English",
  });
  await expect(fortschritt(page)).toHaveCount(0);
});

test("A2: Teiltext und Ende von A auf einer anderen Seite erreichen B nicht", async ({
  page,
}) => {
  const kern = await mitKern(page);
  kern.seiten.set("p2", {
    titel: "Seite p2",
    text: "Guten Abend.",
    tab: "translation",
  });
  const editor = await oeffneUebersetzung(page);
  await expect(editor).toHaveValue("Good day.");
  await page.getByTestId("tts-action-translate").click();
  await expect.poll(() => kern.auftrag?.running ?? false).toBe(true);
  const a = kern.auftrag!;
  kern.beende(null, "transform_cancelled");
  await expect(fortschritt(page)).toHaveCount(0);
  await page
    .locator(".tts-pages__list")
    .getByText("Seite p2", { exact: true })
    .first()
    .click();
  await page.getByTestId("tts-action-translate").click();
  await expect
    .poll(() => kern.auftrag !== a && !!kern.auftrag?.running)
    .toBe(true);
  await expect(fortschritt(page)).toBeVisible();
  await kern.ereignis(
    page,
    "tts-translate-chunk",
    a,
    abschnitt("Teiltext von A."),
  );
  await kern.ereignis(page, "tts-translate-done", a, {
    ok: true,
    lang: "English",
  });
  await page.waitForTimeout(800);
  await expect(page.getByText("Teiltext von A.")).toHaveCount(0);
  await expect(fortschritt(page)).toBeVisible();
});

test("A2: gemeinsamer Auftrag: nur sein eigenes Ende gibt das Feld frei", async ({
  page,
}) => {
  await page.clock.install();
  const kern = await mitKern(page, null);
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  await page.getByRole("tab", { name: "Übersetzung" }).click();
  await page.getByTestId("tts-action-translate").click();
  await expect.poll(() => kern.auftrag?.running ?? false).toBe(true);
  const a = kern.auftrag!;
  kern.beende(null, "transform_cancelled");
  await expect(fortschritt(page)).toHaveCount(0);
  // Die Bibliothek bestellt denselben Text, die Ansicht schließt sich an.
  const gemeinsam = kern.fremderAuftrag("p1", "bibliothek-1");
  await page.getByTestId("tts-action-translate").click();
  await expect.poll(() => gemeinsam.tickets.length).toBe(2);
  await expect(fortschritt(page)).toBeVisible();
  kern.statusGestoert = true;
  await kern.ereignis(page, "tts-translate-done", a, {
    ok: true,
    lang: "English",
  });
  await page.clock.runFor(2 * 60_000);
  await expect(fortschritt(page)).toBeVisible();
  kern.statusGestoert = false;
  kern.beende("Gemeinsames Ergebnis.");
  await kern.ereignis(page, "tts-translate-done", gemeinsam, {
    ok: true,
    lang: "English",
  });
  await page.clock.runFor(10_000);
  await expect(fortschritt(page)).toHaveCount(0);
  await zumFeld(page);
  await expect(offen(page)).toHaveValue("Gemeinsames Ergebnis.");
});

test("A3: veraltete Vormerkung überschreibt keine neuere Korrektur, beide Fassungen bleiben erreichbar", async ({
  page,
}) => {
  const kern = await mitKern(page);
  await oeffneUebersetzung(page);
  await tippeOhneBestaetigung(page, kern, ALT);
  kern.schreibeFremd("p1", NEUERE);
  await neuOeffnen(page);
  await expect(karte(page)).toContainText(ALT);
  await expect(karte(page)).toContainText(NEUERE);
  expect(kern.feld("p1").wert).toBe(NEUERE);
  await zumFeld(page);
  await expect(offen(page)).toHaveValue(NEUERE);
  // Bewusst übernehmen: erst jetzt ersetzt der eigene Text den gespeicherten.
  await page.getByTestId("correction-orphan-takeover").click();
  await expect.poll(() => kern.feld("p1").wert).toBe(ALT);
  await expect(karte(page)).toHaveCount(0);
  await expect(offen(page)).toHaveValue(ALT);
});

test("A3: nach einem Originalwechsel wird der offene Text angeboten statt geschrieben", async ({
  page,
}) => {
  const kern = await mitKern(page);
  await oeffneUebersetzung(page);
  await tippeOhneBestaetigung(page, kern, ALT);
  kern.aendereOriginal("p1", "Ganz neues Original.");
  await neuOeffnen(page);
  await expect(karte(page)).toContainText(ALT);
  expect(
    kern.satz({ pageId: "p1", text: ORIGINAL, targetLang: "English" }).wert,
  ).toBeNull();
});

test("A3: Originalwechsel und Rückwechsel entwerten den alten Stand", async ({
  page,
}) => {
  const kern = await mitKern(page);
  await oeffneUebersetzung(page);
  await tippeOhneBestaetigung(page, kern, ALT);
  kern.aendereOriginal("p1", "Zwischendurch anders.");
  kern.aendereOriginal("p1", ORIGINAL);
  await neuOeffnen(page);
  await expect(karte(page)).toContainText(ALT);
  expect(kern.feld("p1").wert).toBeNull();
});

test("A3: eine unter derselben Kennung neu angelegte Seite bekommt den alten Text nicht", async ({
  page,
}) => {
  const kern = await mitKern(page);
  await oeffneUebersetzung(page);
  await tippeOhneBestaetigung(page, kern, ALT);
  await kern.rufe("pages_delete", { id: "p1" });
  kern.seiten.set("p1", {
    titel: "Seite p1",
    text: ORIGINAL,
    tab: "translation",
  });
  kern.saetze.clear();
  await neuOeffnen(page);
  await expect(karte(page)).toContainText(ALT);
  expect(kern.feld("p1").wert).toBeNull();
});

test("A3: eine Vormerkung ohne Stand (früheres Format) wird angeboten statt geschrieben", async ({
  page,
}) => {
  const kern = await mitKern(page);
  kern.schreibeFremd("p1", NEUERE);
  await page.addInitScript(
    ([original, wert]) => {
      if (localStorage.getItem("altbestand-gesetzt")) return;
      localStorage.setItem("altbestand-gesetzt", "1");
      localStorage.setItem(
        "lv.korrektur.alt",
        JSON.stringify({
          schluessel: { seite: "p1", text: original, lang: "English" },
          wert,
          verwaist: false,
        }),
      );
    },
    [ORIGINAL, ALT] as const,
  );
  await oeffneUebersetzung(page);
  await expect(karte(page)).toContainText(ALT);
  expect(kern.feld("p1").wert).toBe(NEUERE);
});

test("A3: während eines Schreibens Getipptes behält seine Basis und wird ohne Konflikt abgelegt", async ({
  page,
}) => {
  const kern = await mitKern(page);
  const editor = await oeffneUebersetzung(page);
  await expect(editor).toHaveValue("Good day.");
  kern.halteAblage = true;
  await editor.fill("Erste Fassung.");
  await expect
    .poll(
      () => kern.aufrufe.filter(([c]) => c === "tts_store_translation").length,
    )
    .toBe(1);
  await editor.fill("Zweite Fassung.");
  kern.gibAblageFrei();
  await expect.poll(() => kern.feld("p1").wert).toBe("Zweite Fassung.");
  await expect(karte(page)).toHaveCount(0);
});
