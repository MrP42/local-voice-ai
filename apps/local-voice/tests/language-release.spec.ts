import { test, expect, type Page } from "@playwright/test";

// lva#1265: Vorerst sind nur Deutsch und Englisch freigegeben. Eine andere gespeicherte oder
// vom System gemeldete Sprache bleibt gespeichert (Datumsformate, fachliche Werte), die
// Oberfläche läuft auf Englisch, und ein Hinweis erscheint bis zur Bestätigung.
// Mit LVA_SHOTS entstehen Vorschaubilder (2-fache Pixeldichte).
const SHOTS = process.env.LVA_SHOTS;
if (SHOTS) test.use({ deviceScaleFactor: 2 });

// 22.09.2026 12:00 UTC: die Monatsnamen unterscheiden sich je Sprache.
const STAMP = 1790078400;

async function setup(
  page: Page,
  opts: {
    /** gespeicherte app_language ("" = keine) */
    stored: string;
    /** Sprache des Systems */
    system?: string;
    /** localStorage vor dem ersten Start */
    local?: Record<string, string>;
    /** Die Speicherung der Sprache kommt nie an (Abbruch mitten im Vorgang). */
    hangWrite?: boolean;
    /** Der Kern meldet einen Schreibfehler. */
    failWrite?: boolean;
  },
) {
  page.on("pageerror", (error) => {
    throw error;
  });
  await page.addInitScript(
    ({ STORED, SYSTEM, LOCAL, HANG, FAIL, TIME }) => {
      let callback = 0;
      const callbacks = new Map<number, (event: unknown) => void>();
      const listeners: [string, number][] = [];
      (window as any).__emit = (event: string) => {
        for (const [name, id] of listeners)
          if (name === event) callbacks.get(id)?.({ event, id, payload: null });
      };
      const writes: [string, unknown][] = [];
      (window as any).__writes = writes;
      // Der gespeicherte Wert übersteht das Neuladen wie in der Einstellungsdatei.
      const stored = () => sessionStorage.getItem("__stored") ?? STORED;
      const settings = () => ({
        onboarding_completed: true,
        app_language: stored(),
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
      });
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
          transformCallback: (handler: (event: unknown) => void) => {
            callbacks.set(++callback, handler);
            return callback;
          },
          unregisterCallback: () => {},
          convertFileSrc: (path: string) => path,
          invoke: async (cmd: string, args?: Record<string, unknown>) => {
            if (cmd === "change_app_language_setting") {
              writes.push([cmd, args]);
              // Mit __late kommt die Antwort erst, wenn der Test sie freigibt.
              if (HANG && !(window as any).__late) return new Promise(() => {});
              if (HANG) await (window as any).__late;
              if (FAIL) throw "Datenträger voll";
              sessionStorage.setItem(
                "__stored",
                (window as any).__after ?? String(args?.language),
              );
              return null;
            }
            if (cmd === "get_app_settings" || cmd === "get_default_settings") {
              const read = settings();
              const hold = (window as any).__hold;
              if (hold) {
                (window as any).__held = ((window as any).__held ?? 0) + 1;
                await hold;
                // Erst nach allen Folgeschritten des Lesers gilt die Antwort als verarbeitet.
                setTimeout(() => (window as any).__held--, 0);
              }
              return read;
            }
            if (cmd === "plugin:os|locale") return SYSTEM;
            if (cmd === "plugin:app|version") return "0.31.9";
            if (cmd === "plugin:event|listen") {
              listeners.push([String(args?.event), Number(args?.handler)]);
              return ++callback;
            }
            if (cmd === "get_history_entries")
              return {
                entries: [
                  {
                    id: 1,
                    file_name: "synthetisch.wav",
                    timestamp: TIME,
                    saved: false,
                    title: "",
                    transcription_text: "Synthetic sample entry",
                    post_processed_text: null,
                    post_process_prompt: null,
                    post_process_requested: false,
                  },
                ],
                has_more: false,
              };
            if (cmd.includes("permission")) return true;
            if (cmd === "get_selected_model") return "";
            if (cmd === "meetings_is_recording") return false;
            if (cmd === "tts_server_status")
              return { phase: "stopped", message: null };
            if (cmd === "get_custom_sounds")
              return { start: false, stop: false };
            if (cmd === "sync_status")
              return {
                connected: false,
                running: false,
                pending: 0,
                dead_letters: 0,
                key_mismatch: false,
                pages: 0,
              };
            if (
              /^(pages_list|page_files|llm_ps|llm_local_list|meetings_list|library_trash_list|library_backup_list)$/.test(
                cmd,
              ) ||
              /^tts_(list_|reading_list)|history|models|devices/.test(cmd)
            )
              return [];
            return null;
          },
        },
      });
      if (!sessionStorage.getItem("__seeded")) {
        sessionStorage.setItem("__seeded", "1");
        for (const [k, v] of Object.entries(LOCAL)) localStorage.setItem(k, v);
      }
    },
    {
      STORED: opts.stored,
      SYSTEM: opts.system ?? "de-DE",
      LOCAL: opts.local ?? {},
      HANG: !!opts.hangWrite,
      FAIL: !!opts.failWrite,
      TIME: STAMP,
    },
  );
}

const html = (page: Page) => page.locator("html");
const notice = (page: Page) => page.getByTestId("language-notice");
const nav = (page: Page, name: string) =>
  page.getByRole("navigation", { name });
const writes = (page: Page) =>
  page.evaluate(() => (window as any).__writes as [string, unknown][]);
/** Die Sprache, nach der sich Datumsformate und fachliche Werte richten. */
const preference = (page: Page) =>
  page.evaluate(
    async () =>
      (await import("/src/i18n/index.ts" as string)).default.language as string,
  );

/** Die App läuft auf Englisch, die Präferenz bleibt, nichts wird geschrieben. */
async function expectEnglishUi(page: Page, preferred: string) {
  await expect(notice(page)).toBeVisible();
  await expect(html(page)).toHaveAttribute("lang", "en");
  await expect(html(page)).toHaveAttribute("dir", "ltr");
  await expect(nav(page, "Main navigation")).toBeVisible();
  await expect.poll(() => preference(page)).toBe(preferred);
  expect(await writes(page)).toEqual([]);
}

for (const [stored, month] of [
  ["fr", "septembre"],
  ["ar", "سبتمبر"],
] as const) {
  test(`gespeichert ${stored}: Oberfläche Englisch, Datum und Präferenz bleiben`, async ({
    page,
  }) => {
    await setup(page, { stored, local: { "lva.ui.section": "history" } });
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto("/");
    await expectEnglishUi(page, stored);
    await expect(page.getByText(month, { exact: false })).toBeVisible();
    await expect(notice(page).locator('[lang="en"]').first()).toContainText(
      "Your setting stays saved.",
    );
    await expect(notice(page).locator('div[lang="de"]')).toContainText(
      "Die Oberfläche ist in Ihrer Sprache noch nicht vollständig übersetzt und wird vorerst auf Englisch angezeigt. Ihre Einstellung bleibt gespeichert.",
    );
    if (SHOTS) {
      await page.screenshot({
        path: `${SHOTS}/hinweis-gespeichert-${stored}-1280.png`,
        animations: "disabled",
      });
      await page.setViewportSize({ width: 390, height: 844 });
      await expect(notice(page)).toBeVisible();
      await page.screenshot({
        path: `${SHOTS}/hinweis-gespeichert-${stored}-390.png`,
        animations: "disabled",
      });
    }
  });
}

for (const stored of ["he", "zh-TW", "es"]) {
  test(`gespeichert ${stored}: Englisch von links nach rechts`, async ({
    page,
  }) => {
    await setup(page, { stored });
    await page.goto("/");
    await expectEnglishUi(page, stored);
  });
}

test("ohne gespeicherte Sprache gilt die Systemsprache, angezeigt wird Englisch", async ({
  page,
}) => {
  await setup(page, { stored: "", system: "he-IL" });
  await page.goto("/");
  await expectEnglishUi(page, "he");
});

for (const [stored, lang, navigation] of [
  ["de", "de", "Hauptnavigation"],
  ["de-AT", "de", "Hauptnavigation"],
  ["en-US", "en", "Main navigation"],
  ["sw-KE", "en", "Main navigation"],
] as const) {
  test(`gespeichert ${stored}: kein Hinweis`, async ({ page }) => {
    await setup(page, { stored });
    await page.goto("/");
    await expect(nav(page, navigation)).toBeVisible();
    await expect(html(page)).toHaveAttribute("lang", lang);
    await expect(notice(page)).toHaveCount(0);
  });
}

test("ohne Bestätigung kommt der Hinweis wieder, nach „Continue in English“ nicht mehr", async ({
  page,
}) => {
  await setup(page, { stored: "fr" });
  await page.goto("/");
  await expect(notice(page)).toBeVisible();
  await page.reload();
  await expect(notice(page)).toBeVisible();
  await page.getByRole("button", { name: "Continue in English" }).click();
  await expect(notice(page)).toHaveCount(0);
  await page.reload();
  await expect(nav(page, "Main navigation")).toBeVisible();
  await expect.poll(() => preference(page)).toBe("fr");
  await expect(notice(page)).toHaveCount(0);
  expect(await writes(page)).toEqual([]);
});

test("Sprachwahl im Hinweis: Deutsch wird gespeichert, der Hinweis ist erledigt", async ({
  page,
}) => {
  await setup(page, { stored: "fr" });
  await page.goto("/");
  await page.getByRole("button", { name: "Auf Deutsch umstellen" }).click();
  await expect(notice(page)).toHaveCount(0);
  await expect(html(page)).toHaveAttribute("lang", "de");
  await expect(nav(page, "Hauptnavigation")).toBeVisible();
  expect(await writes(page)).toEqual([
    ["change_app_language_setting", { language: "de" }],
  ]);
  await page.reload();
  await expect(nav(page, "Hauptnavigation")).toBeVisible();
  await expect(notice(page)).toHaveCount(0);
  expect(
    await page.evaluate(() => localStorage.getItem("lva.languageNotice.ack")),
  ).toBeNull();
});

test("Abbruch vor dem Speichern: die alte Sprache bleibt, der Hinweis kommt wieder", async ({
  page,
}) => {
  await setup(page, { stored: "fr", hangWrite: true });
  await page.goto("/");
  await page.getByRole("button", { name: "Auf Deutsch umstellen" }).click();
  await expect.poll(async () => (await writes(page)).length).toBe(1);
  // Ohne Bestätigung des Kerns bleibt alles, wie es war.
  await expect(html(page)).toHaveAttribute("lang", "en");
  await expect(notice(page)).toBeVisible();
  // Bis zur Antwort ist beides gesperrt, auch die Bestätigung.
  await expect(
    notice(page).getByRole("button", { name: "Continue in English" }),
  ).toBeDisabled();
  await expect(
    notice(page).getByRole("button", { name: "Auf Deutsch umstellen" }),
  ).toBeDisabled();
  await page.reload();
  await expect(notice(page)).toBeVisible();
  await expect.poll(() => preference(page)).toBe("fr");
});

test("ein verspätet gelesener Stand überholt die Sprachwahl nicht", async ({
  page,
}) => {
  await setup(page, { stored: "fr" });
  await page.goto("/");
  await expect(notice(page)).toBeVisible();
  // Der Abgleich liest „fr“, seine Antwort kommt erst nach der Wahl an.
  await page.evaluate(() => {
    const w = window as any;
    w.__hold = new Promise<void>((resolve) => (w.__release = resolve));
    w.__emit("sync-changed");
  });
  const held = () => page.evaluate(() => (window as any).__held);
  await expect.poll(held).toBeGreaterThan(0);
  // Nur dieser Leser hängt, spätere bekommen ihre Antwort sofort.
  await page.evaluate(() => ((window as any).__hold = null));
  await page.getByRole("button", { name: "Auf Deutsch umstellen" }).click();
  await expect(html(page)).toHaveAttribute("lang", "de");
  await page.evaluate(() => (window as any).__release());
  await expect.poll(held).toBe(0);
  await expect(html(page)).toHaveAttribute("lang", "de");
  await expect(notice(page)).toHaveCount(0);
  expect(
    await page.evaluate(
      async () =>
        (
          await import("/src/stores/settingsStore.ts" as string)
        ).useSettingsStore.getState().settings.app_language,
    ),
  ).toBe("de");
});

test("Schreibfehler: Meldung, alte Sprache, der Hinweis bleibt und kommt wieder", async ({
  page,
}) => {
  await setup(page, { stored: "fr", failWrite: true });
  await page.goto("/");
  await page.getByRole("button", { name: "Auf Deutsch umstellen" }).click();
  await expect(
    page.getByText("The language could not be saved.", { exact: false }),
  ).toBeVisible();
  await expect(html(page)).toHaveAttribute("lang", "en");
  await expect(notice(page)).toBeVisible();
  expect(
    await page.evaluate(() => localStorage.getItem("lva.languageNotice.ack")),
  ).toBeNull();
  await page.reload();
  await expect(notice(page)).toBeVisible();
  await expect.poll(() => preference(page)).toBe("fr");
});

test("Schreibfehler in den Einstellungen: Auswahl und Oberfläche bleiben", async ({
  page,
}) => {
  await setup(page, {
    stored: "de",
    failWrite: true,
    local: { "lva.ui.section": "settings", "lva.ui.settings.tab": "app" },
  });
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.goto("/");
  const select = page.getByRole("combobox", { name: "Anwendungssprache" });
  await select.click();
  await page.getByRole("option", { name: "English (English)" }).click();
  await expect(
    page.getByText("Die Sprache konnte nicht gespeichert werden.", {
      exact: false,
    }),
  ).toBeVisible();
  await expect(html(page)).toHaveAttribute("lang", "de");
  await expect(select).toContainText("Deutsch (German)");
});

test("ändert sich die gespeicherte Sprache von außen, folgen Oberfläche und Hinweis", async ({
  page,
}) => {
  await setup(page, { stored: "fr" });
  await page.goto("/");
  await expect(notice(page)).toBeVisible();
  await page.evaluate(() => {
    sessionStorage.setItem("__stored", "de");
    (window as any).__emit("sync-changed");
  });
  await expect(notice(page)).toHaveCount(0);
  await expect(html(page)).toHaveAttribute("lang", "de");
  await expect(nav(page, "Hauptnavigation")).toBeVisible();
  expect(await writes(page)).toEqual([]);
});

test("die Bestätigung gilt je Sprache und nur, bis eine andere gespeichert ist", async ({
  page,
}) => {
  await setup(page, { stored: "fr" });
  await page.goto("/");
  const keep = page.getByRole("button", { name: "Continue in English" });
  const fromOutside = (code: string) =>
    page.evaluate((language) => {
      sessionStorage.setItem("__stored", language);
      (window as any).__emit("sync-changed");
    }, code);
  await keep.click();
  await expect(notice(page)).toHaveCount(0);
  await fromOutside("ar");
  await expect(notice(page)).toBeVisible();
  await keep.click();
  await expect(notice(page)).toHaveCount(0);
  await fromOutside("de");
  await expect(html(page)).toHaveAttribute("lang", "de");
  await fromOutside("ar");
  await expect(notice(page)).toBeVisible();
  await expect(html(page)).toHaveAttribute("lang", "en");
  expect(await writes(page)).toEqual([]);
});

test("zwei Leseantworten in umgekehrter Reihenfolge: die jüngere gilt", async ({
  page,
}) => {
  await setup(page, { stored: "fr" });
  await page.goto("/");
  await expect(notice(page)).toBeVisible();
  const held = () => page.evaluate(() => (window as any).__held);
  await page.evaluate(() => {
    const w = window as any;
    w.__hold = new Promise<void>((resolve) => (w.__release = resolve));
    w.__emit("sync-changed");
  });
  await expect.poll(held).toBeGreaterThan(0);
  await page.evaluate(() => {
    (window as any).__hold = null;
    sessionStorage.setItem("__stored", "de");
    (window as any).__emit("sync-changed");
  });
  await expect(html(page)).toHaveAttribute("lang", "de");
  await page.evaluate(() => (window as any).__release());
  await expect.poll(held).toBe(0);
  await expect(html(page)).toHaveAttribute("lang", "de");
  await expect(notice(page)).toHaveCount(0);
});

test("keine Antwort: nach zehn Sekunden ist die Auswahl frei, eine späte Antwort zählt", async ({
  page,
}) => {
  await setup(page, { stored: "fr", hangWrite: true });
  await page.clock.install();
  await page.goto("/");
  await expect(notice(page)).toBeVisible();
  await page.evaluate(() => {
    const w = window as any;
    w.__late = new Promise<void>((resolve) => (w.__answer = resolve));
  });
  const german = page.getByRole("button", { name: "Auf Deutsch umstellen" });
  await german.click();
  await expect(german).toBeDisabled();
  await page.clock.runFor(10_001);
  await expect(german).toBeEnabled();
  await expect(
    page.getByText("No response while saving the language.", { exact: false }),
  ).toBeVisible();
  await expect(html(page)).toHaveAttribute("lang", "en");
  // Der Kern war nur langsam: Die Oberfläche folgt dem, was jetzt gespeichert ist.
  await page.evaluate(() => (window as any).__answer());
  await expect(html(page)).toHaveAttribute("lang", "de");
  await expect(notice(page)).toHaveCount(0);
});

test("eine hängende Wahl überschreibt die spätere nicht", async ({ page }) => {
  await setup(page, {
    stored: "de",
    hangWrite: true,
    local: { "lva.ui.section": "settings", "lva.ui.settings.tab": "app" },
  });
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.clock.install();
  await page.goto("/");
  const select = page.getByRole("combobox", { name: "Anwendungssprache" });
  await expect(select).toContainText("Deutsch (German)");
  await page.evaluate(() => {
    const w = window as any;
    w.__late = new Promise<void>((resolve) => (w.__answer = resolve));
  });
  const choose = async (name: string) => {
    await select.click();
    await page.getByRole("option", { name }).click();
    await expect(select).toBeDisabled();
  };
  await choose("English (English)");
  await page.clock.runFor(10_001);
  await expect(select).toBeEnabled();
  await choose("Deutsch (German)");
  // Die zweite Wahl wartet, bis die erste beantwortet ist.
  expect(await writes(page)).toEqual([
    ["change_app_language_setting", { language: "en" }],
  ]);
  await page.evaluate(() => (window as any).__answer());
  await expect
    .poll(() => writes(page))
    .toEqual([
      ["change_app_language_setting", { language: "en" }],
      ["change_app_language_setting", { language: "de" }],
    ]);
  await expect(select).toBeEnabled();
  await expect(html(page)).toHaveAttribute("lang", "de");
  await expect(select).toContainText("Deutsch (German)");
});

test("warten mehrere Wahlen, erreicht nur die letzte den Kern", async ({
  page,
}) => {
  await setup(page, {
    stored: "de",
    hangWrite: true,
    local: { "lva.ui.section": "settings", "lva.ui.settings.tab": "app" },
  });
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.clock.install();
  await page.goto("/");
  const select = page.getByRole("combobox", { name: "Anwendungssprache" });
  await expect(select).toContainText("Deutsch (German)");
  await page.evaluate(() => {
    const w = window as any;
    w.__late = new Promise<void>((resolve) => (w.__answer = resolve));
  });
  for (const name of [
    "English (English)",
    "Deutsch (German)",
    "English (English)",
  ]) {
    await select.click();
    await page.getByRole("option", { name }).click();
    await expect(select).toBeDisabled();
    await page.clock.runFor(10_001);
    await expect(select).toBeEnabled();
  }
  await page.evaluate(() => (window as any).__answer());
  await expect(html(page)).toHaveAttribute("lang", "en");
  expect(await writes(page)).toEqual([
    ["change_app_language_setting", { language: "en" }],
    ["change_app_language_setting", { language: "en" }],
  ]);
});

for (const first of ["Wahl", "Stimmereignis"]) {
  test(`zwei Leser nach der Wahl, zuerst antwortet: ${first}`, async ({
    page,
  }) => {
    await setup(page, {
      stored: "en",
      hangWrite: true,
      local: { "lva.ui.section": "settings", "lva.ui.settings.tab": "app" },
    });
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto("/");
    const select = page.getByRole("combobox", { name: "Application Language" });
    await expect(select).toContainText("English (English)");
    await page.evaluate(() => {
      const w = window as any;
      w.__late = new Promise<void>((resolve) => (w.__answer = resolve));
    });
    await select.click();
    await page.getByRole("option", { name: "Deutsch (German)" }).click();
    await expect.poll(async () => (await writes(page)).length).toBe(1);
    const held = () => page.evaluate(() => (window as any).__held ?? 0);
    const hold = (name: string) =>
      page.evaluate((key) => {
        const w = window as any;
        w.__hold = new Promise<void>((resolve) => (w[key] = resolve));
      }, name);
    await hold("Wahl");
    await page.evaluate(() => (window as any).__answer());
    await expect.poll(held).toBe(1);
    await hold("Stimmereignis");
    await page.evaluate(() =>
      (window as any).__emit("tts-default-voice-applied"),
    );
    await expect.poll(held).toBeGreaterThan(1);
    // Schon die erste Antwort stellt Auswahl und Oberfläche gemeinsam um.
    await page.evaluate((key) => (window as any)[key](), first);
    await expect(html(page)).toHaveAttribute("lang", "de");
    await expect(
      page.getByRole("combobox", { name: "Anwendungssprache" }),
    ).toContainText("Deutsch (German)");
    await page.evaluate(() => {
      (window as any).Wahl();
      (window as any).Stimmereignis();
    });
    await expect.poll(held).toBe(0);
    await expect(html(page)).toHaveAttribute("lang", "de");
  });
}

test("bringt der Abgleich vor der Antwort eine andere Sprache, gilt die gespeicherte", async ({
  page,
}) => {
  await setup(page, {
    stored: "en",
    hangWrite: true,
    local: {
      "lva.ui.section": "settings",
      "lva.ui.settings.tab": "app",
    },
  });
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.goto("/");
  await page.evaluate(() => {
    const w = window as any;
    // Der Kern speichert „de“, der Abgleich danach „fr“; erst dann kommt die Antwort an.
    w.__late = new Promise<void>((resolve) => (w.__answer = resolve));
    w.__after = "fr";
  });
  const select = page.getByRole("combobox", { name: "Application Language" });
  await select.click();
  await page.getByRole("option", { name: "Deutsch (German)" }).click();
  await expect.poll(async () => (await writes(page)).length).toBe(1);
  await page.evaluate(() => (window as any).__answer());
  await expect(notice(page)).toBeVisible();
  await expect(select).toContainText("Français (French)");
  await expect(html(page)).toHaveAttribute("lang", "en");
  await expect.poll(() => preference(page)).toBe("fr");
});

test("voller Speicher: die Bestätigung schließt den Hinweis ohne Fehler", async ({
  page,
}) => {
  await setup(page, { stored: "fr" });
  await page.addInitScript(() => {
    const original = Storage.prototype.setItem;
    Storage.prototype.setItem = function (key: string, value: string) {
      if (key === "lva.languageNotice.ack")
        throw new DOMException("full", "QuotaExceededError");
      original.call(this, key, value);
    };
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Continue in English" }).click();
  await expect(notice(page)).toHaveCount(0);
});

test("Sprachauswahl: nur Deutsch und Englisch, die gespeicherte bleibt sichtbar", async ({
  page,
}) => {
  await setup(page, {
    stored: "fr",
    local: {
      "lva.ui.section": "settings",
      "lva.ui.settings.tab": "app",
      "lva.languageNotice.ack": "fr",
    },
  });
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.goto("/");
  const select = page.getByRole("combobox", { name: "Application Language" });
  await expect(select).toContainText(
    "Français (French) – shown in English for now",
  );
  await select.click();
  const options = page.getByRole("option");
  await expect(options).toHaveText([
    "Français (French) – shown in English for now",
    "English (English)",
    "Deutsch (German)",
  ]);
  await expect(options.first()).toHaveAttribute("aria-disabled", "true");
  if (SHOTS)
    await page.screenshot({
      path: `${SHOTS}/sprachauswahl-gespeichert-fr-1280.png`,
      animations: "disabled",
    });
  expect(await writes(page)).toEqual([]);
  await page.getByRole("option", { name: "Deutsch (German)" }).click();
  await expect(html(page)).toHaveAttribute("lang", "de");
  expect(await writes(page)).toEqual([
    ["change_app_language_setting", { language: "de" }],
  ]);
});
