import { test, expect } from "@playwright/test";
import { geheZu, oeffneProfilmenue } from "./profilmenue";

// Exercise the production React shell with deterministic native responses.
// Audio capture/inference require separate native tests.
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
    };
    Object.assign(window, {
      __TAURI_OS_PLUGIN_INTERNALS__: {
        platform: "macos",
        os_type: "macos",
        family: "unix",
        arch: "x86_64",
        version: "15.7.9",
        eol: "\n",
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
        invoke: async (cmd: string) => {
          if (cmd === "get_app_settings" || cmd === "get_default_settings")
            return settings;
          if (cmd === "plugin:os|locale") return "de-DE";
          if (cmd === "plugin:app|version") return "0.14.0";
          if (cmd.includes("permission")) return true;
          if (cmd === "plugin:event|listen") return ++callback;
          if (cmd === "get_selected_model") return "";
          if (cmd === "meetings_is_recording") return false;
          if (cmd === "tts_server_status")
            return { phase: "stopped", message: null };
          if (
            cmd === "pages_list" ||
            cmd === "page_files" ||
            cmd === "tts_list_voices" ||
            cmd === "tts_list_voice_infos" ||
            cmd === "llm_ps" ||
            cmd === "tts_reading_list" ||
            cmd === "tts_list_downloads" ||
            cmd === "llm_local_list"
          )
            return [];
          if (
            cmd.includes("history") ||
            cmd.includes("models") ||
            cmd.includes("devices") ||
            cmd === "meetings_list"
          )
            return [];
          if (cmd === "get_custom_sounds") return { start: false, stop: false };
          // Geraete-Sync: abgemeldet, bis der Test sich anmeldet.
          const syncState = {
            connected: false, user_email: null, device_name: null, hub_url: null,
            running: false, last_success_ms: null, last_error: null,
            pending: 0, dead_letters: 0, key_mismatch: false, pages: 0,
          };
          if (cmd === "sync_status") return (window as any).__syncState ?? syncState;
          if (cmd === "sync_default_device_name") return "Test-PC";
          if (cmd === "sync_login") {
            (window as any).__syncState = {
              ...syncState, connected: true, user_email: "p@wai.test",
              device_name: "Test-PC", hub_url: "https://portal.wolffappliedai.de",
              last_success_ms: Date.now(), pages: 2,
            };
            return (window as any).__syncState;
          }
          if (cmd === "sync_hub_status")
            return { hub_seq: 3, objects: { page: 2 }, devices: [{ device: "abcdef123456", last_push: "2026-09-14 12:00:00" }] };
          if (cmd === "sync_logout") {
            (window as any).__syncState = syncState;
            return syncState;
          }
          return null;
        },
      },
    });
    localStorage.setItem("lva.ui.settings.tab", "dictation");
  });
});

test("home is the chat (lva#394) and navigation is remembered", async ({
  page,
}) => {
  await page.goto("/");
  // Startseite = Chat: Begrüßung und Eingabefeld mittig, keine Vorschläge, kein „Chat“-Eintrag.
  await expect(page.getByTestId("chat-greeting")).toBeVisible();
  await expect(page.getByTestId("chat-input")).toBeVisible();
  await expect(
    page
      .getByRole("navigation", { name: "Hauptnavigation" })
      .getByRole("button", { name: "Chat", exact: true }),
  ).toHaveCount(0);
  const nav = page.getByRole("navigation", { name: "Hauptnavigation" });
  await nav.getByRole("button", { name: "Verlauf", exact: true }).click();
  await expect(
    nav.getByRole("button", { name: "Verlauf", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  await page.reload();
  await expect(
    nav.getByRole("button", { name: "Verlauf", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  await nav.getByRole("button", { name: "Start", exact: true }).click();
  await expect(page.getByTestId("chat-input")).toBeVisible();
  // Altes Sprungziel „voice“ (gemerkte Auswahl) landet auf Start.
  await page.evaluate(() => localStorage.setItem("lva.ui.section", "voice"));
  await page.reload();
  await expect(
    nav.getByRole("button", { name: "Start", exact: true }),
  ).toHaveAttribute("aria-current", "page");
});

test("narrow navigation keeps labels and secondary destinations reachable", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  // Fluent 2 (Leitlinie §3): schmal ist die Navigation ein Overlay-Drawer
  // hinter dem Menüknopf der Titelleiste, mit allen Zielen samt Beschriftung.
  const nav = page.getByRole("navigation", { name: "Hauptnavigation" });
  const menu = page.getByRole("button", { name: "Menü öffnen", exact: true });
  await expect(menu).toBeVisible();
  await expect(nav).toBeHidden();
  await menu.click();
  await expect(
    nav.getByRole("button", { name: "Start", exact: true }),
  ).toBeVisible();
  // Modelle und Einstellungen stehen im Profilmenü (ADR-0027), nicht mehr im Drawer.
  await expect(
    nav.getByRole("button", { name: /^Profil:/ }),
  ).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(nav).toBeHidden();
  await expect(menu).toBeFocused();
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBeTruthy();
  await page.screenshot({ path: "test-results/workspace-narrow.png" });
});

test("WAI home in light and dark at desktop size", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto("/");
  await expect(page.getByTestId("chat-greeting")).toBeVisible();
  await page.screenshot({ path: "test-results/workspace-light.png" });
  // Farbschema über das Erscheinungsbild (localStorage + storage-Ereignis,
  // wie ein Wechsel aus einem anderen Fenster).
  await page.evaluate(() => {
    const key = "local-voice.erscheinungsbild.v1";
    const s = JSON.parse(localStorage.getItem(key) ?? "{}");
    localStorage.setItem(key, JSON.stringify({ ...s, modus: "dunkel" }));
    window.dispatchEvent(new StorageEvent("storage", { key }));
  });
  // Fluent Nav: Auswahl als neutrale Fläche mit Pill (kein Markengelb mehr).
  const start = page
    .getByRole("navigation")
    .getByRole("button", { name: "Start", exact: true });
  await expect(start).toHaveAttribute("aria-current", "page");
  await expect(page.locator("html")).toHaveAttribute("data-scheme", "dark");
  await expect(start).not.toHaveCSS("background-color", "rgb(255, 221, 0)");
  await page.screenshot({
    path: "test-results/workspace-dark.png",
    animations: "disabled",
  });
});

test("settings tabs support keyboard selection without extra tab stops", async ({
  page,
}) => {
  await page.goto("/");
  await geheZu(page, "Einstellungen");
  const tabs = page.getByRole("tablist");
  const first = tabs.getByRole("tab").first();
  await first.focus();
  await page.keyboard.press("ArrowRight");
  await expect(tabs.getByRole("tab").nth(1)).toBeFocused();
  await expect(tabs.getByRole("tab").nth(1)).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await page.keyboard.press("Home");
  await expect(first).toBeFocused();
  await expect(page.getByRole("tabpanel")).toBeVisible();
});

test("Windows shell keeps the same task navigation", async ({ page }) => {
  await page.addInitScript(() => {
    Object.assign(
      (window as unknown as { __TAURI_OS_PLUGIN_INTERNALS__: object })
        .__TAURI_OS_PLUGIN_INTERNALS__,
      { platform: "windows", os_type: "windows", family: "windows" },
    );
  });
  await page.goto("/");
  await expect(page.getByTestId("chat-greeting")).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute(
    "data-platform",
    "windows",
  );
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Verlauf", exact: true })
    .click();
  await expect(page.getByRole("main")).toHaveAttribute("aria-label", "Verlauf");
});

test("read-aloud workspace preserves editor width in a narrow window", async ({
  page,
}) => {
  await page.setViewportSize({ width: 700, height: 900 });
  await page.goto("/");
  // Unter 768 px liegt die Navigation im Drawer hinter dem Menüknopf.
  await page.getByRole("button", { name: "Menü öffnen", exact: true }).click();
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  await expect(page.locator(".tts-workspace")).toBeVisible();
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBeTruthy();
  await expect(
    page.getByRole("heading", { level: 1, name: "Vorlesen", exact: true }),
  ).toBeVisible();
  // Keine Klappen mehr unter dem Editor: Stimmen wohnen auf der Modelle-Seite.
  await expect(page.getByText("Stimmen anhören & verwalten")).toHaveCount(0);
  // Hilfe an Ort und Stelle (seit ADR-0027 kein Knopf im Kopf mehr): schmal ist der
  // F1-Hörer mit dem Drawer nicht eingehängt, also über Profilmenü ▸ Hilfe.
  await oeffneProfilmenue(page);
  const menue = page.locator(".wai-konto-menue");
  await menue.getByRole("button", { name: "Hilfe", exact: true }).click();
  await menue.getByRole("button", { name: "Hilfe zu dieser Seite" }).click();
  // Der Drawer bleibt nach dem Menüklick offen und verdeckt die Seite: schließen.
  await page.keyboard.press("Escape");
  await expect(page.getByRole("navigation", { name: "Hauptnavigation" })).toBeHidden();
  await expect(page.getByTestId("help-panel")).toContainText(
    "Sprecher und Betonung im Text",
  );
  // Die Hilfe dockt am Fensterrand an; die Dateiliste bleibt, wo sie ist.
  await expect(page.getByTestId("tts-files")).toBeVisible();
  await page.getByRole("button", { name: "Hilfe schließen" }).click();
  await expect(page.getByTestId("help-panel")).toHaveCount(0);
  const editor = page.locator(".tts-workspace > .min-w-0");
  expect((await editor.boundingBox())!.width).toBeGreaterThan(600);
  await page.screenshot({
    path: "test-results/workspace-reading.png",
    animations: "disabled",
  });
});

test("all five content pages share one head", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto("/");
  const pages: [string, string][] = [
    ["Verlauf", "history"],
    ["Gespräche", "meetings"],
    ["Modelle", "models"],
    ["Vorlesen", "tts"],
    ["Einstellungen", "settings"],
  ];
  for (const [label, id] of pages) {
    if (label === "Modelle" || label === "Einstellungen") {
      await geheZu(page, label);
    } else {
      await page.getByRole("button", { name: label, exact: true }).click();
    }
    // Eine Überschrift je Seite, immer gleich gebaut: unsichtbares h1 im
    // PageShell (keine Titelzeile im Modul, Patrick 02.11.).
    const head = page.locator("h1#page-title");
    await expect(head).toHaveCount(1);
    await page.screenshot({
      path: `test-results/page-${id}.png`,
      animations: "disabled",
    });
  }
  // Vorlesen schmal: Spalten uebereinander, Seite scrollt als Ganzes.
  await page.getByRole("button", { name: "Vorlesen", exact: true }).click();
  await page.setViewportSize({ width: 900, height: 700 });
  await page.screenshot({
    path: "test-results/page-tts-narrow.png",
    animations: "disabled",
  });
  const controls = page.locator(".tts-controls");
  const editor = page.locator(".tts-editor");
  const c = (await controls.boundingBox())!;
  const e = (await editor.boundingBox())!;
  expect(c.y).toBeGreaterThanOrEqual(e.y + e.height - 1);
});

test("account & devices: sign in from the account tab, then sign out", async ({ page }) => {
  await page.goto("/");
  await geheZu(page, "Einstellungen");
  await page.getByRole("tab", { name: "Konto & Geräte" }).click();
  await expect(page.getByRole("heading", { name: "Konto & Geräte" })).toBeVisible();
  const login = page.getByTestId("sync-login");
  await expect(login).toBeVisible();
  await expect(login.getByLabel("Gerätename")).toHaveValue("Test-PC");
  await login.getByLabel("E-Mail").fill("p@wai.test");
  await login.getByLabel("Passwort").fill("geheim");
  await login.getByRole("button", { name: "Anmelden" }).click();
  const state = page.getByTestId("sync-state");
  await expect(state).toBeVisible();
  await expect(state).toContainText("2 Seiten");
  await expect(page.getByText("p@wai.test")).toBeVisible();
  await page.getByRole("button", { name: "Abmelden" }).click();
  // Abmelden fragt seit dem Abmelden-Dialog, ob die Daten bleiben
  // (anmeldung-lokale-daten.spec: „behalten“ ist vorausgewählt).
  await page.getByTestId("abmelden-bestaetigen").click();
  await expect(page.getByTestId("sync-login")).toBeVisible();
});

test("every content page opens its context help from the head", async ({ page }) => {
  await page.goto("/");
  for (const [label, heading] of [
    ["Verlauf", "Verlauf"],
    ["Gespräche", "Gespräche"],
    ["Modelle", "Modelle"],
    ["Einstellungen", "Einstellungen"],
  ] as const) {
    if (label === "Modelle" || label === "Einstellungen") {
      await geheZu(page, label);
    } else {
      await page.getByRole("button", { name: label, exact: true }).last().click();
    }
    await page.keyboard.press("F1");
    const panel = page.getByTestId("help-panel");
    await expect(panel).toBeVisible();
    await expect(panel.getByRole("heading", { level: 3, name: heading }).first()).toBeVisible();
    await page.getByRole("button", { name: "Hilfe schließen" }).click();
    await expect(panel).toHaveCount(0);
  }
});

// lva#394 (Codex): Touch-Eingabe → 44 × 44 px je Bedienelement im Chat, auch breit;
// schmal bleibt der Datenbereich als Text sichtbar.
test.describe("Chat bei Touch-Eingabe", () => {
  test.use({ hasTouch: true });
  for (const width of [1280, 390]) {
    test(`44-px-Ziele und lesbarer Datenbereich (${width})`, async ({ page }) => {
      await page.setViewportSize({ width, height: 844 });
      await page.goto("/");
      await expect(page.getByTestId("chat-greeting")).toBeVisible();
      expect(
        await page.evaluate(() => matchMedia("(any-pointer: coarse)").matches),
      ).toBe(true);
      const sizes = await page.locator(".lv-chat button:visible").evaluateAll(
        (els) =>
          els.map((el) => {
            const r = el.getBoundingClientRect();
            return {
              name: el.getAttribute("aria-label") ?? el.textContent,
              w: r.width,
              h: r.height,
            };
          }),
      );
      expect(sizes.length).toBeGreaterThan(3);
      for (const s of sizes) {
        expect(s.w, `${s.name} Breite`).toBeGreaterThanOrEqual(44);
        expect(s.h, `${s.name} Höhe`).toBeGreaterThanOrEqual(44);
      }
      const chip = page.getByTestId("permission-chip");
      await expect(chip).toBeVisible();
      await expect(chip).toContainText(/·/);
    });
  }
});
