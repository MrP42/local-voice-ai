import { test, expect, type Page } from "@playwright/test";
import { geheZu } from "./profilmenue";

// Fluent-2-Rahmen (Leitlinie windows-fluent.md §2, §12): Titelleiste mit
// Seitentitel, Navigationsbereich mit Einstellungen unten, Statusleiste;
// je Ansicht höchstens ein Primärbutton. Schreibt Abnahme-Screenshots der
// Hauptseiten hell/dunkel bei 1440 und 390 px nach test-results/fluent/.

// `desktop`: wie in der Tauri-App (window.isTauri), mit protokollierten
// Fensterbefehlen; `onboarding`: Einrichtung noch nicht abgeschlossen.
async function setup(
  page: Page,
  theme: "light" | "dark",
  opts: {
    desktop?: boolean;
    onboarding?: boolean;
    /** AppSettings.appearance (JSON) */
    appearance?: string;
    /** localStorage vor dem ersten Start */
    local?: Record<string, string>;
    /** App-Sprache (Standard de) */
    lang?: string;
  } = {},
) {
  page.on("pageerror", (error) => {
    throw error;
  });
  await page.addInitScript(({ THEME, DESKTOP, ONBOARDING, APPEARANCE, LOCAL, LANG }) => {
    const changes: [string, unknown][] = [];
    (window as any).__changes = changes;
    const callbacks = new Map<number, unknown>();
    const resizeHandlers: number[] = [];
    const win = { calls: [] as string[], maximized: false };
    (window as any).__win = win;
    if (DESKTOP) (window as any).isTauri = true;
    let callback = 0;
    const settings = {
      onboarding_completed: !ONBOARDING,
      app_language: LANG,
      theme: THEME,
      appearance: APPEARANCE,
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
        invoke: async (cmd: string, args?: any) => {
          if (cmd === "change_appearance_setting" || cmd === "change_theme_setting") {
            changes.push([cmd, args]);
            // Fehler gezielt einspielen: __fail[cmd] = Anzahl Fehlversuche
            const fail = (window as any).__fail ?? {};
            if (fail[cmd] > 0) {
              fail[cmd]--;
              throw "simulierter Fehler";
            }
            return null;
          }
          if (cmd.startsWith("plugin:window|")) {
            const name = cmd.slice("plugin:window|".length);
            win.calls.push(name);
            if (name === "is_maximized") return win.maximized;
            if (name === "toggle_maximize") {
              win.maximized = !win.maximized;
              for (const id of resizeHandlers)
                (callbacks.get(id) as (e: unknown) => void)?.({
                  event: "tauri://resize",
                  id: 0,
                  payload: { width: 1440, height: 900 },
                });
            }
            return null;
          }
          // Einrichtung: Berechtigungen noch offen, damit der Bildschirm
          // „Berechtigungen“ stehen bleibt (mit allen Rechten springt der
          // Assistent sofort weiter).
          if (ONBOARDING && cmd.includes("permission")) return false;
          if (cmd === "plugin:event|listen" && args?.event === "tauri://resize") {
            resizeHandlers.push(args.handler);
            return ++callback;
          }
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
          // Listen liefert der Kern immer als Liste, nie null (lva#1259).
          if (cmd === "tts_list_voices" || cmd === "library_trash_list" || cmd === "library_backup_list")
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
    if (!sessionStorage.getItem("__seeded")) {
      sessionStorage.setItem("__seeded", "1");
      for (const [k, v] of Object.entries(LOCAL)) localStorage.setItem(k, v);
    }
  }, {
    THEME: theme,
    DESKTOP: !!opts.desktop,
    ONBOARDING: !!opts.onboarding,
    APPEARANCE: opts.appearance ?? null,
    LANG: opts.lang ?? "de",
    LOCAL: opts.local ?? {},
  });
}

const PAGES: [string, string][] = [
  ["Start", "home"],
  ["Verlauf", "history"],
  ["Gespräche", "meetings"],
  ["Vorlesen", "tts"],
  ["Modelle", "models"],
  ["Integrationen", "integrations"],
  ["Einstellungen", "settings"],
];

for (const theme of ["light", "dark"] as const) {
  test(`Rahmen und Hauptseiten (${theme}, 1440)`, async ({ page }) => {
    await setup(page, theme);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
    await expect(page.locator("html")).toHaveAttribute("data-scheme", theme);
    const nav = page.getByRole("navigation", { name: "Hauptnavigation" });
    for (const [label, id] of PAGES) {
      if (id === "models" || id === "integrations" || id === "settings") {
        // ADR-0027: nicht mehr in der Navigation, sondern im Profilmenü
        await geheZu(page, label as "Modelle" | "Integrationen" | "Einstellungen");
      } else {
        await nav.getByRole("button", { name: label, exact: true }).click();
        await expect(
          nav.getByRole("button", { name: label, exact: true }),
        ).toHaveAttribute("aria-current", "page");
      }
      const bar = page.locator(".lv-titlebar");
      await expect(bar).toBeVisible();
      if (id !== "home") {
        // Seitentitel steht seit ADR-0027 im Inhalt, nicht mehr in der Titelleiste
        await expect(page.locator("#page-title")).toBeVisible();
      }
      await expect(page.locator(".lv-statusbar")).toBeVisible();
      expect(
        await page.locator(".lv-btn--primary:visible").count(),
      ).toBeLessThanOrEqual(1);
      await page.screenshot({
        path: `test-results/fluent/${theme}-1440-${id}.png`,
        animations: "disabled",
      });
    }
    // Der Profilkreis ist der letzte Eintrag des Navigationsbereichs (ADR-0027);
    // Modelle, Integrationen und Einstellungen stehen im Profilmenü.
    const labels = await nav
      .getByRole("button")
      .evaluateAll((els) => els.map((el) => el.getAttribute("aria-label") ?? el.textContent ?? ""));
    expect(labels.at(-1)).toMatch(/^Profil:/);
  });

  test(`schmal mit Navigations-Drawer (${theme}, 390)`, async ({ page }) => {
    await setup(page, theme);
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto("/");
    await page.screenshot({
      path: `test-results/fluent/${theme}-390-home.png`,
      animations: "disabled",
    });
    await page.getByRole("button", { name: "Menü öffnen" }).click();
    const nav = page.getByRole("navigation", { name: "Hauptnavigation" });
    await expect(nav).toBeVisible();
    await page.screenshot({
      path: `test-results/fluent/${theme}-390-nav.png`,
      animations: "disabled",
    });
    await nav.getByRole("button", { name: "Vorlesen", exact: true }).click();
    await expect(nav).toBeHidden();
    await page.screenshot({
      path: `test-results/fluent/${theme}-390-tts.png`,
      animations: "disabled",
    });
    const overflow = await page.evaluate(
      () =>
        document.documentElement.scrollWidth -
        document.documentElement.clientWidth,
    );
    expect(overflow).toBeLessThanOrEqual(0);
  });
}

// Statusleiste < 480 px: kompakte Einträge, nichts abgeschnitten, kein
// verdeckter Querscroll, höchstens zwei Zeilen. Start ist der Chat (lva#394):
// Eingabefeld sichtbar, keine Primärschaltfläche aus der früheren Kachelseite.
for (const width of [390, 360]) {
  test(`Statusleiste schmal ohne Abschnitt (${width})`, async ({ page }) => {
    await setup(page, "light");
    await page.setViewportSize({ width, height: 800 });
    await page.goto("/");
    const bar = page.locator(".lv-statusbar");
    await expect(bar).toBeVisible();
    await expect(page.getByTestId("chat-input")).toBeVisible();
    const m = await bar.evaluate((el) => {
      const r = el.getBoundingClientRect();
      const btns = [...el.querySelectorAll("button")].map((b) => {
        const x = b.getBoundingClientRect();
        return { l: x.left, r: x.right, t: x.top, b: x.bottom };
      });
      const scrolls = [...el.querySelectorAll("*")].filter(
        (n) => !n.classList.contains("lv-status-label") &&
          n.scrollWidth > n.clientWidth + 1 &&
          getComputedStyle(n).overflowX !== "visible",
      ).length;
      return { h: r.height, w: r.width, btns, scrolls };
    });
    // ADR-0027 E7 (Codex 01.11.): Standard nur Mikrofon und Gespräch
    expect(m.btns.length).toBeGreaterThanOrEqual(2);
    for (const b of m.btns) {
      expect(b.l).toBeGreaterThanOrEqual(0);
      expect(b.r).toBeLessThanOrEqual(width);
    }
    expect(m.scrolls).toBe(0);
    expect(m.h).toBeLessThanOrEqual(64);
  });
}

// Forced Colors (Windows-Kontrastdesigns): Fokus bleibt sichtbar, die aktive
// Navigationsseite ist ohne Farbe erkennbar. Reflow 400 % (WCAG 1.4.10): bei
// 320 px Breite scrollt die Seite nicht horizontal.
const REFLOW_PAGES: [string, string][] = [
  ["Start", "home"],
  ["Einstellungen", "settings"],
  ["Vorlesen", "tts"],
];

test("Forced Colors: Fokus sichtbar, Navigationsauswahl erkennbar", async ({ page }) => {
  await setup(page, "light");
  await page.emulateMedia({ forcedColors: "active" });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const nav = page.getByRole("navigation", { name: "Hauptnavigation" });
  for (const [label, id] of REFLOW_PAGES) {
    if (label === "Einstellungen") {
      // ADR-0027: kein Navigationseintrag mehr, die Auswahlmarkierung entfällt dort
      await geheZu(page, "Einstellungen");
      await page.screenshot({
        path: `test-results/fluent/forced-1440-${id}.png`,
        animations: "disabled",
      });
      continue;
    }
    await nav.getByRole("button", { name: label, exact: true }).click();
    // Auswahl: aktiver Eintrag unterscheidet sich vom inaktiven in Rand,
    // Kontur, Fläche oder Markierungsbalken (nicht nur in der Textfarbe).
    const marks = await nav.evaluate((el) => {
      const sig = (b: Element) => {
        const cs = getComputedStyle(b);
        const p1 = getComputedStyle(b, "::before");
        const p2 = getComputedStyle(b, "::after");
        return [
          cs.borderLeftWidth, cs.borderLeftStyle, cs.outlineStyle,
          cs.backgroundColor, cs.boxShadow,
          p1.content, p1.width, p1.backgroundColor,
          p2.content, p2.width, p2.backgroundColor,
        ].join("|");
      };
      const cur = el.querySelector('[aria-current="page"]')!;
      const other = [...el.querySelectorAll("button")].find(
        (b) => b !== cur && !b.hasAttribute("aria-current"),
      )!;
      return { cur: sig(cur), other: sig(other) };
    });
    expect(marks.cur, `Navigation ${label}`).not.toBe(marks.other);
    await page.screenshot({
      path: `test-results/fluent/forced-1440-${id}.png`,
      animations: "disabled",
    });
  }
  // Fokus: per Tab erreichte Elemente sehen fokussiert anders aus als
  // unfokussiert (Pixelvergleich des Elementbereichs), die ersten fünf Ziele.
  await page.goto("/");
  await expect(page.locator(".lv-titlebar")).toBeVisible();
  for (let i = 0; i < 5; i++) {
    await page.keyboard.press("Tab");
    const box = await page.evaluate(() => {
      const a = document.activeElement as HTMLElement;
      const r = a.getBoundingClientRect();
      return {
        tag: a.tagName,
        x: Math.max(0, r.x - 6),
        y: Math.max(0, r.y - 6),
        width: r.width + 12,
        height: r.height + 12,
      };
    });
    expect(box.tag).not.toBe("BODY");
    const { tag, ...clip } = box;
    const focused = await page.screenshot({ clip, animations: "disabled" });
    await page.evaluate(() => (document.activeElement as HTMLElement).blur());
    const plain = await page.screenshot({ clip, animations: "disabled" });
    expect(focused.equals(plain), `Fokus ${i + 1} (${tag}) sichtbar`).toBe(false);
    // Fokus zurück, damit der nächste Tab am richtigen Element weitergeht.
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Tab");
  }
});

for (const [label, id] of REFLOW_PAGES) {
  test(`Reflow 320 px ohne Querscroll: ${label}`, async ({ page }) => {
    await setup(page, "light");
    await page.setViewportSize({ width: 320, height: 640 });
    await page.goto("/");
    if (label === "Einstellungen") {
      await geheZu(page, "Einstellungen");
    } else if (id !== "home") {
      await page.getByRole("button", { name: "Menü öffnen" }).click();
      await page
        .getByRole("navigation", { name: "Hauptnavigation" })
        .getByRole("button", { name: label, exact: true })
        .click();
    }
    await expect(page.locator(".lv-titlebar")).toBeVisible();
    await page.waitForTimeout(300);
    const m = await page.evaluate(() => ({
      over:
        document.documentElement.scrollWidth -
        document.documentElement.clientWidth,
      body: document.body.scrollWidth - document.body.clientWidth,
    }));
    await page.screenshot({
      path: `test-results/fluent/reflow-320-${id}.png`,
      animations: "disabled",
    });
    // Der Hauptbereich selbst scrollt nie seitlich; Reiterleisten und
    // Chip-Reihen dürfen in sich scrollen (eigene Bedienelemente).
    const mainOver = await page.evaluate(() => {
      const el = document.querySelector(".workspace-main") as HTMLElement;
      return el.scrollWidth - el.clientWidth;
    });
    expect(mainOver).toBeLessThanOrEqual(0);
    expect(m.over).toBeLessThanOrEqual(0);
    expect(m.body).toBeLessThanOrEqual(0);
  });
}

// Rahmenloses Hauptfenster (Windows 11): die eigene Titelleiste ist die
// einzige, rechts die Fensterknöpfe. Belege hell/dunkel unter
// test-results/fluent-rahmen/ (abgenommene Fassung: docs/belege/fluent-rahmen/).
test.describe("Fensterrahmen", () => {
  test("ohne Tauri keine Fensterknöpfe", async ({ page }) => {
    await setup(page, "light");
    await page.goto("/");
    await expect(page.locator(".lv-titlebar")).toBeVisible();
    await expect(page.locator(".lv-window-controls")).toHaveCount(0);
  });

  test("Knöpfe rufen die Fenster-API, Maximieren wechselt zu Wiederherstellen", async ({ page }) => {
    await setup(page, "light", { desktop: true });
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
    const bar = page.locator(".lv-titlebar");
    await expect(bar).toHaveAttribute("data-tauri-drag-region", "deep");
    const group = bar.getByRole("group", { name: "Fenster" });
    await expect(group.getByRole("button")).toHaveCount(3);
    // bündig rechts, 46×40 (Titelleiste seit ADR-0027 40 px hoch)
    const box = await group.getByRole("button", { name: "Schließen" }).boundingBox();
    expect(box).toMatchObject({ width: 46, height: 40, y: 0 });
    expect(box!.x + box!.width).toBe(1440);
    // Produktname genau einmal sichtbar
    await expect(page.getByText("Local Voice AI", { exact: true }).filter({ visible: true })).toHaveCount(1);

    await group.getByRole("button", { name: "Minimieren" }).click();
    await group.getByRole("button", { name: "Maximieren" }).click();
    await expect(group.getByRole("button", { name: "Wiederherstellen" })).toBeVisible();
    await group.getByRole("button", { name: "Wiederherstellen" }).click();
    await expect(group.getByRole("button", { name: "Maximieren" })).toBeVisible();
    await group.getByRole("button", { name: "Schließen" }).click();
    // Die Befehle laufen asynchron (Fenster-API wird nachgeladen)
    await expect
      .poll(() =>
        page.evaluate(() =>
          ((window as any).__win.calls as string[]).filter((c) => c !== "is_maximized"),
        ),
      )
      .toEqual([
      "minimize",
      "toggle_maximize",
      "toggle_maximize",
      "close",
    ]);

    // Schließen-Hover in Systemrot
    const close = group.getByRole("button", { name: "Schließen" });
    await close.hover();
    await expect(close).toHaveCSS("background-color", "rgb(196, 43, 28)");
  });

  for (const theme of ["light", "dark"] as const) {
    test(`Beleg Titelleiste (${theme})`, async ({ page }) => {
      await setup(page, theme, { desktop: true });
      await page.setViewportSize({ width: 1440, height: 900 });
      await page.goto("/");
      await page
        .getByRole("navigation", { name: "Hauptnavigation" })
        .getByRole("button", { name: "Vorlesen", exact: true })
        .click();
      await expect(page.locator("#page-title")).toBeVisible();
      await page.locator(".lv-titlebar__app").hover();
      await page.screenshot({
        path: `test-results/fluent-rahmen/${theme}-1440-tts.png`,
        animations: "disabled",
      });
      await page.getByRole("button", { name: "Schließen" }).hover();
      await page.screenshot({
        path: `test-results/fluent-rahmen/${theme}-titelleiste-schliessen-hover.png`,
        clip: { x: 0, y: 0, width: 1440, height: 40 },
        animations: "disabled",
      });
    });

    test(`schmal ohne Querscroll mit Fensterknöpfen (${theme}, 390)`, async ({ page }) => {
      await setup(page, theme, { desktop: true });
      await page.setViewportSize({ width: 390, height: 844 });
      await page.goto("/");
      const group = page.getByRole("group", { name: "Fenster" });
      await expect(group).toBeVisible();
      const r = await group.boundingBox();
      expect(r!.x + r!.width).toBe(390);
      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
      expect(overflow).toBeLessThanOrEqual(0);
      await page.screenshot({
        path: `test-results/fluent-rahmen/${theme}-390-home.png`,
        animations: "disabled",
      });
    });
  }

  test("Einrichtung: Ziehleiste mit Fensterknöpfen", async ({ page }) => {
    await setup(page, "light", { desktop: true, onboarding: true });
    await page.setViewportSize({ width: 800, height: 600 });
    await page.goto("/");
    const bar = page.locator(".lv-titlebar--plain");
    await expect(bar).toBeVisible();
    await expect(bar).toHaveAttribute("data-tauri-drag-region", "deep");
    await expect(bar.getByRole("group", { name: "Fenster" }).getByRole("button")).toHaveCount(3);
    await page.screenshot({
      path: "test-results/fluent-rahmen/light-800-einrichtung.png",
      animations: "disabled",
    });
  });
});

// Erscheinungsbild (SDK-Standard): Migration des alten Farbschemas, Design-
// und Akzentwechsel zur Laufzeit, Speicherung in AppSettings. Belege unter
// test-results/erscheinungsbild/ (abgenommen: docs/belege/erscheinungsbild/).
const KEY = "local-voice.erscheinungsbild.v1";
const rootVar = (page: Page, name: string) =>
  page.evaluate(
    (n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim(),
    name,
  );
const changes = (page: Page) =>
  page.evaluate(() => (window as any).__changes as [string, any][]);

async function openAppSettings(page: Page) {
  await geheZu(page, "Einstellungen");
  await page.getByRole("tab", { name: "Allgemein", exact: true }).click();
  await expect(page.getByRole("radiogroup", { name: "Design" })).toBeVisible();
  // Abschnitt nach oben holen (Beleg zeigt Design und Akzent ganz)
  await page
    .getByRole("heading", { name: "Erscheinungsbild", exact: true })
    .evaluate((el) => el.scrollIntoView({ block: "start" }));
}

test.describe("Erscheinungsbild", () => {
  test("Migration: altes Farbschema wird übernommen und gespeichert", async ({ page }) => {
    await setup(page, "dark", { local: { "handy.theme": "dark" } });
    await page.goto("/");
    await expect(page.locator("html")).toHaveAttribute("data-scheme", "dark");
    await expect(page.locator("html")).toHaveAttribute("data-design", "microsoft");
    // Fluent-Design ohne Akzent = webDarkTheme unverändert
    expect(await rootVar(page, "--colorBrandBackground")).toBe("#115ea3");
    // Nur appearance wird geschrieben; theme steht schon auf „dark“.
    await expect
      .poll(async () => (await changes(page)).map(([c]) => c))
      .toEqual(["change_appearance_setting"]);
    const [[, a]] = await changes(page);
    expect(JSON.parse(a.appearance)).toMatchObject({ modus: "dunkel", designId: "microsoft" });
    const local = await page.evaluate((k) => localStorage.getItem(k), KEY);
    expect(JSON.parse(local!)).toMatchObject({ modus: "dunkel" });
  });

  test("Migration vor dem Abgleich: handy.theme gilt sofort", async ({ page }) => {
    await setup(page, "light", { local: { "handy.theme": "dark" } });
    await page.addInitScript(() => {
      // Einstellungen kommen nie an: nur der lokale Stand wirkt
      const i = (window as any).__TAURI_INTERNALS__;
      const o = i.invoke;
      i.invoke = (c: string, a: unknown) =>
        c === "get_app_settings" ? new Promise(() => {}) : o(c, a);
    });
    await page.goto("/");
    await expect
      .poll(() => page.evaluate((k) => localStorage.getItem(k), KEY))
      .toContain("\"modus\":\"dunkel\"");
    await expect(page.locator("html")).toHaveAttribute("data-scheme", "dark");
    expect(await changes(page)).toEqual([]);
  });

  test("gespeichertes WAI-Design aus AppSettings färbt die Oberfläche", async ({ page }) => {
    await setup(page, "dark", {
      appearance: JSON.stringify({ modus: "dunkel", designId: "wai" }),
    });
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
    await expect(page.locator("html")).toHaveAttribute("data-design", "wai");
    await expect.poll(() => rootVar(page, "--colorBrandBackground")).toBe("#FFDD00");
    expect(await rootVar(page, "--colorNeutralBackground3")).toBe("#0B0B0C");
    // Brücke: Tailwind-Farben folgen dem Design
    const bg = await page
      .locator(".lv-statusbar")
      .evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(bg).toBe("rgb(11, 11, 12)");
    // Bestehender Wert wird nicht überschrieben
    expect(await changes(page)).toEqual([]);
    await page.screenshot({
      path: "test-results/erscheinungsbild/wai-dunkel-start.png",
      animations: "disabled",
    });
  });

  test("Design, Akzent und Farbschema wechseln zur Laufzeit und werden gespeichert", async ({ page }) => {
    await setup(page, "light");
    await page.setViewportSize({ width: 1440, height: 1100 });
    await page.goto("/");
    await openAppSettings(page);
    await expect(page.locator("html")).toHaveAttribute("data-design", "microsoft");
    expect(await rootVar(page, "--colorBrandBackground")).toBe("#0f6cbd");
    await page.screenshot({
      path: "test-results/erscheinungsbild/einstellungen-fluent-hell.png",
      fullPage: true,
      animations: "disabled",
    });

    await page.getByRole("radio", { name: "WAI" }).click();
    await expect(page.locator("html")).toHaveAttribute("data-design", "wai");
    await expect.poll(() => rootVar(page, "--colorNeutralBackground2")).toBe("#F8F9FB");
    const navy = await rootVar(page, "--colorBrandBackground");
    expect(navy).not.toBe("#0f6cbd");

    await page.getByRole("radio", { name: "Grün" }).click();
    await expect.poll(() => rootVar(page, "--colorBrandBackground")).not.toBe(navy);

    await page.getByRole("combobox", { name: "Farbschema" }).click();
    await page.getByRole("option", { name: "Dunkel" }).click();
    await expect(page.locator("html")).toHaveAttribute("data-scheme", "dark");
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");

    await expect
      .poll(async () =>
        (await changes(page)).filter(([c]) => c === "change_theme_setting").at(-1)?.[1],
      )
      .toEqual({ theme: "dark" });
    const last = (await changes(page))
      .filter(([c]) => c === "change_appearance_setting")
      .at(-1)![1];
    expect(JSON.parse(last.appearance)).toMatchObject({
      modus: "dunkel",
      designId: "wai",
      akzent: { wai: "gruen" },
    });
    const local = await page.evaluate((k) => localStorage.getItem(k), KEY);
    expect(JSON.parse(local!)).toMatchObject({ designId: "wai", akzent: { wai: "gruen" } });
  });

  // Review #88: Backend führend, auch wenn die Antwort spät kommt
  test("späte Settings-Antwort gilt und wird nicht überschrieben", async ({ page }) => {
    await setup(page, "dark", {
      appearance: JSON.stringify({ modus: "dunkel", designId: "wai" }),
      local: { [KEY]: JSON.stringify({ modus: "hell", designId: "microsoft" }) },
    });
    await page.addInitScript(() => {
      const i = (window as any).__TAURI_INTERNALS__;
      const o = i.invoke;
      i.invoke = (c: string, a: unknown) =>
        c === "get_app_settings"
          ? new Promise((r) => setTimeout(() => r(o(c, a)), 1500))
          : o(c, a);
    });
    await page.goto("/");
    await expect(page.locator(".lv-titlebar")).toBeVisible();
    await expect(page.locator("html")).toHaveAttribute("data-design", "wai", { timeout: 15000 });
    await expect(page.locator("html")).toHaveAttribute("data-scheme", "dark");
    await page.waitForTimeout(500);
    expect(await changes(page)).toEqual([]);
  });

  test("gesperrter localStorage: Backend-Stand gilt, nichts wird überschrieben", async ({ page }) => {
    await setup(page, "dark", {
      appearance: JSON.stringify({ modus: "dunkel", designId: "wai", akzent: { wai: "gruen" } }),
    });
    await page.addInitScript((key) => {
      const set = Storage.prototype.setItem;
      Storage.prototype.setItem = function (k: string, v: string) {
        if (k === key) throw new DOMException("voll", "QuotaExceededError");
        return set.call(this, k, v);
      };
    }, KEY);
    await page.goto("/");
    await expect(page.locator("html")).toHaveAttribute("data-design", "wai");
    await page.waitForTimeout(500);
    expect(await changes(page)).toEqual([]);
    // Wechsel funktioniert weiter und landet im Backend
    await openAppSettings(page);
    await page.getByRole("radio", { name: "Fluent" }).click();
    await expect(page.locator("html")).toHaveAttribute("data-design", "microsoft");
    await expect
      .poll(async () => (await changes(page)).map(([, a]) => JSON.parse(a.appearance ?? "{}").designId))
      .toEqual(["microsoft"]);
  });

  test("fehlgeschlagenes Speichern meldet sich und wird beim nächsten Wechsel wiederholt", async ({ page }) => {
    await setup(page, "light", {
      appearance: JSON.stringify({ modus: "hell", designId: "microsoft" }),
    });
    await page.addInitScript(() => {
      (window as any).__fail = { change_appearance_setting: 1, change_theme_setting: 1 };
    });
    await page.goto("/");
    await openAppSettings(page);
    await page.getByRole("combobox", { name: "Farbschema" }).click();
    await page.getByRole("option", { name: "Dunkel" }).click();
    await expect(
      page.getByText("Erscheinungsbild konnte nicht gespeichert werden", { exact: false }),
    ).toBeVisible();
    // Nächster Wechsel schreibt Erscheinungsbild UND den Theme-Spiegel erneut
    await page.getByRole("radio", { name: "WAI" }).click();
    await expect
      .poll(async () => (await changes(page)).map(([c, a]) => [c, a.theme ?? JSON.parse(a.appearance).designId]))
      .toEqual([
        ["change_appearance_setting", "microsoft"],
        ["change_theme_setting", "dark"],
        ["change_appearance_setting", "wai"],
        ["change_theme_setting", "dark"],
      ]);
  });

  // v1.1: alle Texte der Komponente aus der App-i18n (Akzent- und Designnamen)
  test("Einstellungen auf Englisch: Akzent- und Designtexte übersetzt", async ({ page }) => {
    await setup(page, "light", { lang: "en" });
    await page.setViewportSize({ width: 1440, height: 1100 });
    await page.goto("/");
    // Profilkreis auf Englisch ("Profile: …"), daher über den Tour-Anker statt über den Namen
    await page.locator('[data-tour="nav-profile"] button').first().click();
    await page.locator(".wai-konto-menue [data-profilmenue=einstellungen]").click();
    await page.getByRole("tab", { name: "General", exact: true }).click();
    await expect(page.getByRole("radiogroup", { name: "Design" })).toBeVisible();
    await page
      .getByRole("heading", { name: "Appearance", exact: true })
      .evaluate((el) => el.scrollIntoView({ block: "start" }));
    await expect(page.getByRole("radiogroup", { name: "Accent color for Fluent" })).toBeVisible();
    await expect(page.getByRole("radio", { name: "Green" })).toBeVisible();
    await expect(page.getByText("Selected: Match design")).toBeVisible();
    await expect(page.getByText("Default: Fluent 2 with neutral gray and blue", { exact: false })).toBeVisible();
    await expect(page.getByText("Grün")).toHaveCount(0);
    await page.screenshot({
      path: "test-results/erscheinungsbild/einstellungen-englisch.png",
      fullPage: true,
      animations: "disabled",
    });
  });

  for (const [name, appearance] of [
    ["einstellungen-fluent-dunkel", { modus: "dunkel" }],
    ["einstellungen-wai-dunkel", { modus: "dunkel", designId: "wai" }],
  ] as const) {
    test(`Beleg ${name}`, async ({ page }) => {
      await setup(page, "dark", { appearance: JSON.stringify(appearance) });
      await page.setViewportSize({ width: 1440, height: 1100 });
      await page.goto("/");
      await openAppSettings(page);
      await page.screenshot({
        path: `test-results/erscheinungsbild/${name}.png`,
        fullPage: true,
        animations: "disabled",
      });
    });
  }
});

// Einrichtung mit bereits erteilten Rechten: der Assistent springt einmal
// weiter zur Modellauswahl, ohne Render-Schleife (Effekt hing an der
// wechselnden onComplete-Referenz).
test("Einrichtung mit erteilten Rechten springt ohne Schleife weiter", async ({ page }) => {
  const loops: string[] = [];
  page.on("console", (m) => {
    if (m.text().includes("Maximum update depth")) loops.push(m.text());
  });
  await setup(page, "light", { onboarding: true });
  await page.addInitScript(() => {
    const i = (window as any).__TAURI_INTERNALS__;
    const o = i.invoke;
    i.invoke = (c: string, a: unknown) => (c.includes("permission") ? Promise.resolve(true) : o(c, a));
  });
  await page.goto("/");
  await expect(page.locator(".lv-titlebar--plain")).toBeVisible();
  await expect(page.getByText("Berechtigungen erforderlich")).toHaveCount(0);
  await page.waitForTimeout(1500);
  expect(loops).toEqual([]);
});

test.describe("Navigation eingeklappt", () => {
  for (const theme of ["light", "dark"] as const) {
    test(`Klick aufs Symbol wählt, Auswahllinie am linken Rand (${theme})`, async ({ page }) => {
      await setup(page, theme);
      await page.setViewportSize({ width: 1440, height: 900 });
      await page.goto("/");
      await page.getByRole("button", { name: "Menü einklappen" }).click();
      const nav = page.locator('.workspace-nav[data-collapsed="true"]');
      await expect(nav).toBeVisible();
      const items = nav.locator(".workspace-nav__item");
      const anzahl = await items.count();
      expect(anzahl).toBeGreaterThan(3);
      // von hinten: der erste Eintrag (Start) ist schon gewählt, jeder Klick muss also wirklich umschalten
      for (let i = anzahl - 1; i >= 0; i--) {
        const item = items.nth(i);
        // genau in die Mitte des Symbols klicken – eingeklappt die typische Stelle
        const svg = item.locator("svg").first();
        const box = await svg.boundingBox();
        if (!box) throw new Error("Symbol ohne Fläche");
        await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
        await expect(item).toHaveAttribute("aria-current", "page");
        // Auswahllinie: am linken Rand des Eintrags, vertikal mittig, nicht über dem Symbol
        const linie = await item.evaluate((el) => {
          const s = getComputedStyle(el, "::after");
          const r = el.getBoundingClientRect();
          return { content: s.content, links: parseFloat(s.left), breite: parseFloat(s.width), hoehe: parseFloat(s.height), top: parseFloat(s.top) + (parseFloat(s.marginTop) || 0), itemHoehe: r.height };
        });
        expect(linie.content).not.toBe("none");
        expect(linie.links).toBeLessThanOrEqual(1);
        expect(Math.abs(linie.top + linie.hoehe / 2 - linie.itemHoehe / 2)).toBeLessThanOrEqual(2);
        const svgLinks = box.x - (await item.boundingBox())!.x;
        expect(linie.links + linie.breite).toBeLessThanOrEqual(svgLinks);
      }
      await page.screenshot({ path: `docs/belege/fluent-rahmen/nav-eingeklappt-${theme}.png`, clip: { x: 0, y: 0, width: 400, height: 500 } });
    });
  }
});

test("Navigation: Symbole bleiben beim Ein- und Ausklappen an derselben Stelle", async ({
  page,
}) => {
  await setup(page, "light");
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const positions = () =>
    page
      .locator(".workspace-nav__item svg")
      .evaluateAll((svgs) =>
        svgs.map((svg) => {
          const r = svg.getBoundingClientRect();
          return [Math.round(r.x), Math.round(r.y)];
        }),
      );
  const expanded = await positions();
  await page.getByRole("button", { name: "Menü einklappen" }).click();
  await expect(
    page.locator('.workspace-nav[data-collapsed="true"]'),
  ).toBeVisible();
  expect(await positions()).toEqual(expanded);
});
