import { test, expect, type Page } from "@playwright/test";

// Seit der kompakten Bedienspalte wohnen Skript pruefen, Werkstatt und
// Auto-Tagging hinter dem Menue (Hamburger): erst oeffnen, dann waehlen.
async function pickMenuItem(page: Page, testId: string) {
  await page.getByTestId("tts-action-menu").click();
  await page.getByTestId(testId).click();
}

// Skript-Pruefung im Vorlesen-Editor. Die Tauri-Bruecke ist dieselbe
// Attrappe wie in voices.spec.ts (zwei benannte Stimmen plus achtzehn
// generische); zusaetzlich merkt sie sich, ob und womit vorgelesen wurde.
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
      tts_engine: "fish",
      tts_piper_voice: null,
    };
    const voices = [
      {
        id: "erzaehlerin",
        meta: { display_name: "Erzählerin", tags: [] },
        origin: "recorded",
        avatar_path: null,
      },
      {
        id: "leo-lausemaus",
        meta: { display_name: "Leo Lausemaus", tags: [] },
        origin: "recorded",
        avatar_path: null,
      },
      // Ein realistischer Bestand: Patrick hat zwanzig Stimmen. Mit zweien
      // passt die Liste noch in jedes Fenster und beweist nichts.
      ...Array.from({ length: 18 }, (_, index) => ({
        id: `stimme-${index}`,
        meta: { display_name: `Stimme ${index}`, tags: [] },
        origin: "recorded",
        avatar_path: null,
      })),
    ];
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
          if (cmd === "get_app_settings" || cmd === "get_default_settings")
            return {
              ...settings,
              // Engine je Test: Piper setzt keine Tags um (dort sind Tags
              // Befunde), Fish nimmt jede Beschreibung.
              tts_engine:
                (window as unknown as { __lvEngine?: string }).__lvEngine ??
                settings.tts_engine,
              // Ein Test schaltet die Automatik ab (siehe unten).
              tts_script_check: !(
                window as unknown as { __lvScriptCheckOff?: boolean }
              ).__lvScriptCheckOff,
            };
          // Beleg des gespeicherten Seitenstands (lva#1242).
          if (cmd === "seite_beleg") return `beleg-${String(args?.id ?? "")}`;
          if (cmd === "plugin:os|locale") return "de-DE";
          if (cmd === "plugin:app|version") return "0.16.0";
          if (cmd.includes("permission")) return true;
          if (cmd === "plugin:event|listen") return ++callback;
          if (cmd === "get_selected_model") return "";
          if (cmd === "meetings_is_recording") return false;
          if (cmd === "tts_server_status")
            return { phase: "stopped", message: null };
          if (cmd === "tts_list_voice_infos") return voices;
          if (cmd === "tts_list_voices") return voices.map((v) => v.id);
          // Nur die eine Stimme hat eine Hoerprobe auf der Platte. Die andere
          // liefert null — genau wie das Backend, wenn noch nichts erzeugt
          // wurde.
          if (cmd === "tts_voice_demo_cached")
            return args?.voiceId === "erzaehlerin"
              ? {
                  wav_path: "C:/demo/erzaehlerin.wav",
                  transcript: "Probesatz.",
                }
              : null;
          // Ein Arbeitsblatt mit einer erzeugten Aufnahme und einer Datei,
          // die keine ist — nur die eine darf einen Abspielknopf bekommen.
          if (cmd === "pages_list") return [{ id: "p1", title: "Der Sturm" }];
          if (cmd === "books_list")
            return (window as unknown as { __books?: unknown[] }).__books ?? [];
          if (cmd === "books_templates")
            return [
              {
                id: "geschichte",
                name: "Geschichte (Vorlesen)",
                body: "Schreibe: {{prompt}}",
                builtin: true,
                modified: false,
              },
            ];
          if (cmd === "books_create") {
            const book = {
              id: "book_1",
              title: args?.title,
              created_ms: 1,
              page_ids: [],
              characters: [],
              language: "de",
            };
            (window as unknown as { __books?: unknown[] }).__books = [book];
            return book;
          }
          if (cmd === "books_memory_read")
            return ["welt", "figuren", "verlauf", "stil"].map((kind) => ({
              kind,
              text: "",
            }));
          if (cmd === "books_generate")
            return {
              title: "Der Drache lernt schwimmen",
              script: "<Erzählerin> Es war einmal ein Drache.",
              memory: {
                verlauf: "Der Drache fiel ins Wasser.",
                figuren: "",
                welt: "",
              },
            };
          if (cmd === "pages_create") {
            (window as unknown as { __created?: unknown[] }).__created = [
              ...((window as unknown as { __created?: unknown[] }).__created ??
                []),
              { cmd, from: args?.from ?? null },
            ];
            return {
              id: "p2",
              title: args?.title,
              modified_ms: 0,
              preview: "",
            };
          }
          if (cmd === "page_state_save") return null;
          if (
            cmd === "books_add_page" ||
            cmd === "books_memory_write" ||
            cmd === "books_update"
          )
            return cmd === "books_add_page"
              ? {
                  id: "book_1",
                  title: "Drachen",
                  created_ms: 1,
                  page_ids: ["p2"],
                  characters: [],
                  language: "de",
                }
              : null;
          if (cmd === "pages_export_preview")
            return {
              title: "Der Sturm",
              files: ["notizen.txt"],
              voices: [
                {
                  id: "erzaehlerin",
                  display_name: "Erzählerin",
                  present: true,
                },
                { id: "halb", display_name: "Halb", present: false },
              ],
              rights_confirmed: false,
              klasse:
                (window as unknown as { __exportKlasse?: string | null })
                  .__exportKlasse === undefined
                  ? "INTERNAL"
                  : (window as unknown as { __exportKlasse?: string | null })
                      .__exportKlasse,
            };
          if (cmd === "page_files")
            return [
              {
                name: "Der-Sturm_2026-09-08_1405.wav",
                size: 120,
                modified_ms: 0,
              },
              { name: "notizen.txt", size: 12, modified_ms: 0 },
            ];
          if (cmd === "page_dir") return "C:/projects/p1";
          // Die Herkunft der Aufnahme: Text, Stimme, Zeitpunkt.
          if (cmd === "page_audio_note")
            return args?.name === "Der-Sturm_2026-09-08_1405.wav"
              ? {
                  text: "Es war eine dunkle Nacht. Niemand sprach.",
                  voice: "erzaehlerin",
                  seed: 42,
                  created_ms: 1757333100000,
                  segments: [
                    {
                      text: "Es war eine dunkle Nacht.",
                      voice: "erzaehlerin",
                      start_ms: 0,
                      end_ms: 2000,
                    },
                    {
                      text: "Niemand sprach.",
                      voice: "leo-lausemaus",
                      start_ms: 2000,
                      end_ms: 4000,
                    },
                  ],
                }
              : null;
          if (
            cmd === "tts_list_voices" ||
            cmd === "tts_list_voices" ||
            cmd === "llm_ps" ||
            cmd === "tts_reading_list"
          )
            return [];
          if (
            cmd.includes("history") ||
            cmd.includes("models") ||
            cmd.includes("devices") ||
            cmd === "meetings_list"
          )
            return [];
          // Eine geladene Piper-Stimme und die Laufzeit; die zweite Stimme
          // ist noch nicht geladen und darf nicht zur Auswahl stehen.
          // Der Seitenstand traegt die Stimme je Reiter -- was gespeichert wird, zaehlt.
          if (cmd === "page_state_save") {
            (window as unknown as { savedPageState?: unknown }).savedPageState =
              args?.state;
            return null;
          }
          if (cmd === "tts_tidy_text")
            return "Sauberer Text ohne Seitenzahlen.";
          if (cmd === "tts_list_downloads")
            return [
              {
                id: "piper-runtime",
                kind: "runtime",
                name: "Piper",
                description: "",
                language: null,
                size_mb: 20,
                is_downloaded: true,
                is_downloading: false,
              },
              {
                id: "de_DE-thorsten-medium",
                kind: "voice",
                name: "Thorsten (Deutsch)",
                description: "",
                language: "de",
                size_mb: 60,
                is_downloaded: true,
                is_downloading: false,
              },
              {
                id: "en_US-amy-medium",
                kind: "voice",
                name: "Amy (English)",
                description: "",
                language: "en",
                size_mb: 60,
                is_downloaded: false,
                is_downloading: false,
              },
            ];
          // Was die App wirklich speichern will — sonst prueft der Test nur,
          // dass ein Auswahlfeld umspringt.
          if (cmd === "change_tts_engine_setting") {
            (window as unknown as { savedEngine?: unknown }).savedEngine =
              args?.value;
            settings.tts_engine = args?.value as string;
            return null;
          }
          if (cmd === "change_tts_piper_voice_setting") {
            (
              window as unknown as { savedPiperVoice?: unknown }
            ).savedPiperVoice = args?.value;
            return null;
          }
          if (cmd === "get_custom_sounds") return { start: false, stop: false };
          if (cmd === "tts_speak_text_from") {
            (window as unknown as { spokenFrom?: unknown[] }).spokenFrom = [
              ...((window as unknown as { spokenFrom?: unknown[] })
                .spokenFrom ?? []),
              args,
            ];
            return null;
          }
          if (cmd === "tts_prewarm") return null;
          // Was wirklich zum Vorlesen geschickt wird — der Dialog darf das
          // Vorlesen aufhalten, aber nicht verhindern.
          if (cmd === "tts_speak_text") {
            (window as unknown as { spokenTexts?: unknown[] }).spokenTexts = [
              ...((window as unknown as { spokenTexts?: unknown[] })
                .spokenTexts ?? []),
              // Seitentext reist mit der Kennung seiner Seite (lva#1242).
              (args?.text as { text?: string } | undefined)?.text,
            ];
            return null;
          }
          return null;
        },
      },
    });
  });
});

const SCRIPT =
  "<Erzählerin> Es war einmal.\n<Bob> Wer bin ich?\n[mysterious] Ein Tag, das Fish nicht kennt.\n<Bob:leise> Und nochmal Bob.";

const usePiper = (page: import("@playwright/test").Page) =>
  page.addInitScript(() => {
    (window as unknown as { __lvEngine: string }).__lvEngine = "piper";
  });

async function openEditorWithScript(
  page: import("@playwright/test").Page,
  engine: "fish" | "piper" = "piper",
) {
  if (engine === "piper") await usePiper(page);
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  const editor = page.locator("textarea").first();
  await editor.fill(SCRIPT);
  // Unterstreichung kommt von selbst (120 ms Debounce); das Korrekturpanel
  // erst per Knopf -- wie in Office.
  await pickMenuItem(page, "script-check-run");
  return editor;
}

test("findings are grouped: one problem with all its spots at a time", async ({
  page,
}) => {
  await openEditorWithScript(page);
  const panel = page.getByTestId("script-check");
  // Drei Stellen, aber nur zwei Probleme: Bob (2x) und mysterious (1x).
  await expect(panel).toContainText("2 Befunde im Skript · 1 Hinweis");
  await expect(panel).toContainText("2 Gruppen");
  await expect(panel.getByTestId("script-check-group-position")).toHaveText(
    "1 von 2",
  );
  const card = page.getByTestId("script-finding");
  await expect(card).toHaveCount(1);
  await expect(card).toContainText("Sprecher „Bob“ (2 Stellen)");
  // Kompakte Fundleiste (lva#148): "1 / 2" statt einer Zeilenliste.
  const position = card.getByTestId("script-finding-position");
  await expect(position).toHaveText("1 / 2");
  await expect(position).toHaveAttribute("aria-label", "Stelle 1 von 2");
  await expect(card.getByRole("button", { name: "Erste Stelle" })).toBeDisabled();
  await card.getByRole("button", { name: "Letzte Stelle" }).click();
  await expect(position).toHaveText("2 / 2");
  await expect(card.getByRole("button", { name: "Nächste Stelle" })).toBeDisabled();
  // Die bekannte Erzaehlerin ist kein Befund; im Text sind alle drei
  // Stellen unterstrichen plus je eine Marke am Rand.
  await expect(panel).not.toContainText("Erzählerin");
  // [mysterious] ist eine freie Beschreibung: Hinweis im Panel, aber
  // keine rote Stelle -- rot sind nur die beiden unbekannten Sprecher.
  await expect(page.locator("[data-finding]")).toHaveCount(2);
  await expect(page.locator("[data-finding-mark]")).toHaveCount(2);
  // Naechste Gruppe: das Tag.
  await panel.getByRole("button", { name: "Nächste Gruppe" }).click();
  await expect(card).toContainText("Tag „mysterious“ (1 Stelle)");
});

test("clicking a spot jumps to it and selects it", async ({ page }) => {
  const editor = await openEditorWithScript(page);
  const panel = page.getByTestId("script-check");
  await panel.getByRole("button", { name: "Nächste Gruppe" }).click();
  await page
    .getByTestId("script-finding")
    .getByTestId("script-finding-position")
    .click();
  await expect(editor).toBeFocused();
  const start = SCRIPT.indexOf("[mysterious]");
  expect(
    await editor.evaluate((el) => [
      (el as HTMLTextAreaElement).selectionStart,
      (el as HTMLTextAreaElement).selectionEnd,
    ]),
  ).toEqual([start, start + "[mysterious]".length]);
});

test("replace all swaps every spot of the group and keeps the style", async ({
  page,
}) => {
  const editor = await openEditorWithScript(page);
  const card = page.getByTestId("script-finding");
  await card.getByTestId("script-finding-more").click();
  await card.getByTestId("script-finding-replacement").click();
  await page.getByText("Leo Lausemaus", { exact: true }).click();
  await card.getByRole("button", { name: "Alle 2 ersetzen" }).click();
  await expect(editor).toHaveValue(
    "<Erzählerin> Es war einmal.\n<Leo Lausemaus> Wer bin ich?\n[mysterious] Ein Tag, das Fish nicht kennt.\n<Leo Lausemaus:leise> Und nochmal Bob.",
  );
  await expect(page.getByTestId("script-check")).toContainText("1 Hinweis");
  // Erst wenn die Karte zum Tag gewechselt hat (die Pruefung laeuft 120 ms
  // hinterher), gehoert "Nur diese entfernen" zum Tag.
  await expect(card).toContainText("mysterious");
  // Das Tag entfernen (einzige Stelle) — danach ist das Skript sauber.
  await card.getByTestId("script-finding-more").click();
  await card.getByRole("button", { name: "Nur diese entfernen" }).click();
  await expect(editor).toHaveValue(
    "<Erzählerin> Es war einmal.\n<Leo Lausemaus> Wer bin ich?\n Ein Tag, das Fish nicht kennt.\n<Leo Lausemaus:leise> Und nochmal Bob.",
  );
  // Sauber (Patrick 02.11.): das Panel schließt sich, die Fußleiste meldet es
  // kurz; keine Unterstreichung, kein Zaehler am Knopf.
  await expect(page.getByTestId("fuss-status")).toHaveText(
    "Skript geprüft: keine Befunde.",
  );
  await expect(page.getByTestId("script-check")).toHaveCount(0);
  await expect(page.locator("[data-finding]")).toHaveCount(0);
  await expect(page.getByTestId("tts-action-menu-badge")).toHaveCount(0);
});

test("a recommendation fixes all spots with one click", async ({ page }) => {
  const editor = await openEditorWithScript(page, "fish");
  // "Erzahlerin" (Tippfehler, ohne Umlaut) -> Empfehlung "Erzählerin".
  await editor.fill(
    "<Erzahlerin> Hallo.\n<Erzahlerin:leise> Psst.\n[relaxd] Ruhig.",
  );
  await pickMenuItem(page, "script-check-run");
  const card = page.getByTestId("script-finding");
  await expect(card).toContainText("Sprecher „Erzahlerin“ (2 Stellen)");
  const rec = card.getByTestId("script-finding-recommendation");
  await expect(rec.first()).toHaveText("Erzählerin");
  await rec.first().click();
  await expect(editor).toHaveValue(
    "<Erzählerin> Hallo.\n<Erzählerin:leise> Psst.\n[relaxd] Ruhig.",
  );
  // [relaxd] ist unter Fish gueltig, bekommt aber einen Hinweis mit dem
  // passenden bekannten Tag -- in deutscher Schreibweise der Beschriftung.
  await expect(card).toContainText("„relaxd“");
  await expect(
    card.getByTestId("script-finding-recommendation").first(),
  ).toContainText("[Entspannt]");
  await card.getByTestId("script-finding-recommendation").first().click();
  await expect(editor).toHaveValue(
    "<Erzählerin> Hallo.\n<Erzählerin:leise> Psst.\n[Entspannt] Ruhig.",
  );
  await expect(page.getByTestId("fuss-status")).toHaveText(
    "Skript geprüft: keine Befunde.",
  );
});

test("the check button runs even when the automatic check is off", async ({
  page,
}) => {
  await page.addInitScript(() => {
    (window as unknown as { __lvScriptCheckOff: boolean }).__lvScriptCheckOff =
      true;
  });
  await usePiper(page);
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  const editor = page.locator("textarea").first();
  await editor.fill(SCRIPT);
  // Automatik aus: keine Unterstreichung, kein Panel, obwohl Befunde da sind.
  await expect(page.getByTestId("script-check")).toHaveCount(0);
  await expect(page.locator("[data-finding]")).toHaveCount(0);
  await pickMenuItem(page, "script-check-run");
  await expect(page.getByTestId("script-check")).toContainText(
    "2 Befunde im Skript · 1 Hinweis",
  );
  await expect(page.locator("[data-finding]")).toHaveCount(2);
  await expect(editor).toBeFocused();
});

test("with automatic check on, the text is underlined before any click", async ({
  page,
}) => {
  await usePiper(page);
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  const editor = page.locator("textarea").first();
  await editor.fill(SCRIPT);
  await expect(page.locator("[data-finding]")).toHaveCount(2);
  await expect(page.getByTestId("tts-action-menu-badge")).toHaveText("2");
  // Kein Panel, bis man es anfordert; Schliessen nimmt es wieder weg.
  await expect(page.getByTestId("script-check")).toHaveCount(0);
  await pickMenuItem(page, "script-check-run");
  await expect(page.getByTestId("script-check")).toBeVisible();
  await page.getByTestId("script-check-close").click();
  await expect(page.getByTestId("script-check")).toHaveCount(0);
  await expect(page.locator("[data-finding]")).toHaveCount(2);
});

test("reading with findings asks first and then reads anyway", async ({
  page,
}) => {
  await openEditorWithScript(page);
  await page
    .getByRole("button", { name: "Vorlesen", exact: true })
    .last()
    .click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("3 Befunde – trotzdem fortfahren?");
  // Nichts wurde geschickt, solange der Dialog offen ist.
  expect(
    await page.evaluate(
      () => (window as unknown as { spokenTexts?: unknown[] }).spokenTexts,
    ),
  ).toBeUndefined();
  await page.getByTestId("script-check-proceed").click();
  await expect(dialog).toHaveCount(0);
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as unknown as { spokenTexts?: unknown[] }).spokenTexts,
      ),
    )
    .toEqual([SCRIPT]);
});

test("history: undo and redo cover typing and replace-all", async ({
  page,
}) => {
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  const editor = page.locator("textarea").first();
  await editor.fill("<Bob> Hallo Bob.\n<Bob:leise> Psst.");
  // Ueberall ersetzen aus dem Kontextmenue: Wort unter dem Caret.
  await editor.click();
  await editor.evaluate((el) => {
    const ta = el as HTMLTextAreaElement;
    const pos = ta.value.indexOf("Bob.");
    ta.setSelectionRange(pos, pos);
  });
  await editor.dispatchEvent("contextmenu", { clientX: 200, clientY: 200 });
  // Per JS klicken: Playwrights Scroll-ins-Bild loest das Scroll-Ereignis
  // aus, auf das das Menue mit Schliessen reagiert.
  await page
    .getByTestId("menu-replace-all")
    .evaluate((el) => (el as HTMLButtonElement).click());
  await expect(page.getByTestId("replace-all-count")).toContainText(
    "3 Treffer",
  );
  await page.getByTestId("replace-all-replacement").fill("Leo");
  await page.getByTestId("replace-all-run").click();
  await expect(editor).toHaveValue("<Leo> Hallo Leo.\n<Leo:leise> Psst.");
  // Historie: ein Schritt zurueck, einer vor -- per Knopf und per Tastatur.
  await page.getByTestId("history-undo").click();
  await expect(editor).toHaveValue("<Bob> Hallo Bob.\n<Bob:leise> Psst.");
  await page.getByTestId("history-redo").click();
  await expect(editor).toHaveValue("<Leo> Hallo Leo.\n<Leo:leise> Psst.");
  await editor.press("Control+z");
  await expect(editor).toHaveValue("<Bob> Hallo Bob.\n<Bob:leise> Psst.");
  await editor.press("Control+y");
  await expect(editor).toHaveValue("<Leo> Hallo Leo.\n<Leo:leise> Psst.");
});

test("auto-tagging opens its dialog first", async ({ page }) => {
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  await page.locator("textarea").first().fill("Ein Satz.");
  await pickMenuItem(page, "autotag-open");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Auto-Tagging");
  await expect(dialog.getByText("Sparsam")).toBeVisible();
  await expect(page.getByTestId("autotag-run")).toBeEnabled();
});

test("the context menu reads from here or only this sentence", async ({
  page,
}) => {
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  const editor = page.locator("textarea").first();
  await editor.fill("Erster Satz hier. Zweiter Satz da. Dritter Satz dort.");
  await editor.click();
  await editor.evaluate((el) => {
    const ta = el as HTMLTextAreaElement;
    const pos = ta.value.indexOf("Zweiter") + 3;
    ta.setSelectionRange(pos, pos);
  });
  await editor.dispatchEvent("contextmenu", { clientX: 200, clientY: 200 });
  await page
    .getByTestId("menu-speak-one")
    .evaluate((el) => (el as HTMLButtonElement).click());
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as unknown as { spokenFrom?: unknown[] }).spokenFrom,
      ),
    )
    .toEqual([
      {
        text: {
          text: "Erster Satz hier. Zweiter Satz da. Dritter Satz dort.",
          herkunft: { art: "beleg", beleg: "beleg-p1" },
        },
        charOffset: "Erster Satz hier. Zweiter Satz da.".indexOf("Zweiter") + 3,
        onlyOne: true,
      },
    ]);
  await editor.dispatchEvent("contextmenu", { clientX: 200, clientY: 200 });
  await page
    .getByTestId("menu-speak-from")
    .evaluate((el) => (el as HTMLButtonElement).click());
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (window as unknown as { spokenFrom?: { onlyOne: boolean }[] })
            .spokenFrom?.length,
      ),
    )
    .toBe(2);
});

test("under Fish every bracket tag is valid and known ones are canonicalized", async ({
  page,
}) => {
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  const editor = page.locator("textarea").first();
  // [calm] (Alias), [entspannt] (deutsch), [Relaxed] (Beschriftung) sind
  // bekannt, [flüsternd und müde] ist eine freie Beschreibung -- Fish S2
  // setzt alle um. Kein Befund, keine Unterstreichung.
  await editor.fill(
    "[calm] Eins. [entspannt] Zwei. [Relaxed] Drei. [flüsternd und müde] Vier.",
  );
  await page.waitForTimeout(300);
  await expect(page.locator("[data-finding]")).toHaveCount(0);
  await expect(page.getByTestId("tts-action-menu-badge")).toHaveCount(0);
  // Vorlesen schickt bekannte Tags in englischer Form, freie unveraendert.
  await page
    .getByRole("button", { name: "Vorlesen", exact: true })
    .last()
    .click();
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as unknown as { spokenTexts?: string[] }).spokenTexts,
      ),
    )
    .toEqual([
      "[relaxed] Eins. [relaxed] Zwei. [relaxed] Drei. [flüsternd und müde] Vier.",
    ]);
});

test("exporting a page asks for the voice rights before it packs voices", async ({
  page,
}) => {
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  // In der Seitenliste suchen: der Name steht auch in der Kopfzeile („Geöffnetes
  // Buch“), und dieser Treffer liegt unter der Ziehfläche der Titelleiste.
  const row = page
    .locator(".tts-pages__list")
    .getByText("Der Sturm", { exact: true })
    .first();
  // Am linken Rand des Titels: die Aktionen schweben rechts über der Zeile und
  // decken deren Mitte ab, sobald sie eingeblendet sind.
  await row.hover({ position: { x: 4, y: 4 } });
  await page.getByTestId("page-export-open").click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Erzählerin");
  await expect(dialog).toContainText("unvollständig");
  // Stimme vorausgewaehlt -> ohne Rechte-Haken kein Export.
  await expect(page.getByTestId("page-export-run")).toBeDisabled();
  await page.getByTestId("page-export-rights").check({ force: true });
  await expect(page.getByTestId("page-export-run")).toBeEnabled();
  // Ohne Stimmen braucht es keine Bestaetigung: Stimme abwaehlen, der
  // Rechte-Haken wird gegenstandslos, der Export bleibt moeglich.
  await dialog.getByText("Erzählerin").click();
  await expect(page.getByTestId("page-export-rights")).toBeDisabled();
  await expect(page.getByTestId("page-export-run")).toBeEnabled();
});

test("an unclassified page asks for its class before it can be packed", async ({
  page,
}) => {
  await page.addInitScript(() => {
    (window as unknown as { __exportKlasse: null }).__exportKlasse = null;
  });
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  // Die Aktion erscheint erst beim Überfahren der Zeile (wie im Rechte-Test oben).
  await page
    .locator(".tts-pages__list")
    .getByText("Der Sturm", { exact: true })
    .first()
    .hover({ position: { x: 4, y: 4 } });
  await page.getByTestId("page-export-open").click();
  const wahl = page.getByTestId("page-export-klasse");
  await expect(wahl).toContainText("noch nicht eingestuft");
  // Keine Vorauswahl: ohne gewählte Klasse kein Export.
  for (const k of ["PUBLIC", "INTERNAL", "PERSONAL", "SPECIAL", "RESTRICTED"])
    await expect(page.getByTestId(`seiten-klasse-${k}`)).not.toBeChecked();
  await dialogVoiceOff(page);
  await expect(page.getByTestId("page-export-run")).toBeDisabled();
  await page.getByTestId("seiten-klasse-PERSONAL").check();
  await expect(page.getByTestId("page-export-run")).toBeEnabled();
  if (process.env.LV_1242_SHOTS)
    await page.screenshot({
      path: `${process.env.LV_1242_SHOTS}/4-seitenpaket-klasse.png`,
    });
});

async function dialogVoiceOff(page: import("@playwright/test").Page) {
  await page.getByRole("dialog").getByText("Erzählerin").click();
}

test("the script workshop generates a part and creates a page from it", async ({
  page,
}) => {
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  await pickMenuItem(page, "workshop-open");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Skript-Werkstatt");
  await page.getByTestId("workshop-book-title").fill("Drachen");
  await page.getByTestId("workshop-book-create").click();
  // Nach dem Anlegen steht das Buch fest; weiter zum Erzeugen.
  await page.getByTestId("workshop-step-generate").click();
  await page.getByTestId("workshop-prompt").fill("Ein Drache lernt schwimmen");
  await page.getByTestId("workshop-generate").click();
  await expect(page.getByTestId("workshop-result")).toHaveValue(
    "<Erzählerin> Es war einmal ein Drache.",
  );
  await expect(dialog).toContainText("Der Drache fiel ins Wasser.");
  await page.getByTestId("workshop-apply").click();
  await expect(dialog).toHaveCount(0);
  // Das Skript entsteht aus dem gewählten Buch, nicht aus der aktiven Seite: die neue Seite erbt
  // keine Schutzklasse und bleibt nicht eingestuft (lva#1242, Codex HOCH).
  expect(
    await page.evaluate(() => (window as unknown as { __created?: unknown[] }).__created),
  ).toEqual([{ cmd: "pages_create", from: null }]);
});

test("a speaker spelled without umlaut is the same voice and gets a spelling hint", async ({
  page,
}) => {
  const editor = await openEditorWithScript(page, "fish");
  await editor.fill(
    "<Erzaehlerin> Eins." + "\n" + "<Erzaehlerin> Zwei." + "\n" + "<Bob> Drei.",
  );
  await pickMenuItem(page, "script-check-run");
  // <Erzaehlerin> trifft die Stimme "Erzählerin": kein Fehler (nur Bob ist
  // rot), aber ein Vorschlag, den Anzeigenamen einzusetzen.
  await page.waitForTimeout(300);
  await expect(page.locator("[data-finding]")).toHaveCount(1);
  const panel = page.getByTestId("script-check");
  await expect(panel).toContainText("2 Gruppen");
  // Gruppen stehen in Textreihenfolge: zuerst die Schreibweise (Zeile 1).
  const card = page.getByTestId("script-finding");
  await expect(card).toContainText("anders geschrieben als der Anzeigename");
  await card.getByTestId("script-finding-recommendation").first().click();
  await expect(editor).toHaveValue(
    "<Erzählerin> Eins." + "\n" + "<Erzählerin> Zwei." + "\n" + "<Bob> Drei.",
  );
});

test("fixing the first spot by hand keeps the other findings", async ({
  page,
}) => {
  const editor = await openEditorWithScript(page, "fish");
  await editor.fill(
    "<Bob> Eins." + "\n" + "<Bob> Zwei." + "\n" + "<Bob> Drei.",
  );
  await pickMenuItem(page, "script-check-run");
  await expect(page.getByTestId("script-finding")).toContainText("(3 Stellen)");
  // Erste Stelle von Hand auf eine bekannte Stimme aendern.
  await editor.fill(
    "<Leo Lausemaus> Eins." + "\n" + "<Bob> Zwei." + "\n" + "<Bob> Drei.",
  );
  await expect(page.getByTestId("script-finding")).toContainText("(2 Stellen)");
  await expect(page.locator("[data-finding]")).toHaveCount(2);
  await expect(page.getByTestId("tts-action-menu-badge")).toHaveText("2");
});

test("the history list jumps several steps at once", async ({ page }) => {
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  const editor = page.locator("textarea").first();
  await editor.fill("Eins.");
  await editor.fill("Eins. Zwei.");
  await editor.fill("Eins. Zwei. Drei.");
  await page.getByTestId("history-undo").click({ button: "right" });
  const list = page.getByTestId("history-list");
  await expect(list.getByRole("menuitem")).toHaveCount(3);
  // Zweiter Eintrag = zwei Schritte zurueck.
  await list.getByRole("menuitem").nth(1).click();
  await expect(editor).toHaveValue("Eins.");
  await page.getByTestId("history-redo").click({ button: "right" });
  await page.getByTestId("history-list").getByRole("menuitem").nth(1).click();
  await expect(editor).toHaveValue("Eins. Zwei. Drei.");
});

test("the voice menu offers script-with-speakers and display names", async ({
  page,
}) => {
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  await expect(page.getByTestId("voice-select")).toContainText(
    "Skript mit Sprechern",
  );
  await expect(page.getByTestId("voice-mode-hint")).toContainText(
    "Die Sprecher im Skript lesen ihre Zeilen",
  );
  await page.getByTestId("voice-select").click();
  await expect(
    page.getByText("Erzählerin", { exact: true }).first(),
  ).toBeVisible();
});

test("choosing a Piper voice does not turn tags into errors", async ({
  page,
}) => {
  const editor = await openEditorWithScript(page, "piper");
  await editor.fill("[Entspannt] Eins. [curious] Zwei. [soft tone] Drei.");
  await page.waitForTimeout(300);
  await expect(page.locator("[data-finding]")).toHaveCount(0);
  await expect(page.getByTestId("tts-action-menu-badge")).toHaveCount(0);
});

test("the replace list offers every tag, searchable, suggestions first", async ({
  page,
}) => {
  const editor = await openEditorWithScript(page, "fish");
  await editor.fill("[müde] Gute Nacht.");
  await pickMenuItem(page, "script-check-run");
  const card = page.getByTestId("script-finding");
  await expect(card).toContainText("„müde“");
  await card.getByTestId("script-finding-more").click();
  await card.getByTestId("script-finding-replacement").click();
  // Durchsuchbar ueber die ganze Liste, nicht nur Pausen.
  await page.keyboard.type("Flüst");
  await expect(page.getByText("[Flüstern]", { exact: true })).toBeVisible();
});
