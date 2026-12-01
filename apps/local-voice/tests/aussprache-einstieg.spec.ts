import { test, expect, type Page } from "@playwright/test";

// lva#988: Einstiege in das Aussprache-Lexikon (Dialog aus #984):
// Einstellungen > Ausgabe > Vorlesen (globale Liste) und Rechtsklick auf ein Wort
// im Reader. Nur erfundene Inhalte.
const TEXT =
  "Fiktivia arbeitet bei Microsoft an einem Workflow. Mu\u0308ller kommt. Cafe\u0301 offen.";

type Lex = {
  geladen: { art: string; id?: string }[];
  gespeichert: { ziel: string; eintraege: unknown[] }[];
  zwischenablage: string[];
};

async function bruecke(page: Page, tab: "output" | "tts") {
  page.on("pageerror", (error) => {
    throw error;
  });
  await page.addInitScript(
    ({ text, tab }) => {
      const callbacks = new Map<number, unknown>();
      let callback = 0;
      const geladen: unknown[] = [];
      const gespeichert: unknown[] = [];
      const lexika: Record<string, unknown[]> = {
        global: [
          { wort: "Meeting", aussprache: "Mieting", gross_klein: false },
        ],
      };
      const zwischenablage: string[] = [];
      Object.assign(window, { __lex: { geladen, gespeichert, zwischenablage } });
      Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: {
          writeText: async (t: string) => {
            zwischenablage.push(t);
          },
        },
      });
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
        tts_engine: "piper",
        tts_voice: null,
        tts_piper_voice: null,
        tts_script_check: false,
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
            switch (cmd) {
              case "lexikon_laden": {
                const ziel = args?.ziel as { art: string; id?: string };
                geladen.push(ziel);
                return structuredClone(
                  lexika[
                    ziel.art === "global" ? "global" : `${ziel.art}:${ziel.id}`
                  ] ?? [],
                );
              }
              case "lexikon_speichern": {
                const ziel = args?.ziel as { art: string; id?: string };
                const k =
                  ziel.art === "global" ? "global" : `${ziel.art}:${ziel.id}`;
                lexika[k] = structuredClone(args?.eintraege) as never;
                gespeichert.push({ ziel: k, eintraege: args?.eintraege });
                return null;
              }
              case "get_app_settings":
              case "get_default_settings":
                return JSON.parse(JSON.stringify(settings));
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
              case "pages_list":
                return [{ id: "p1", title: "Fiktivas Idee" }];
              case "page_state_load":
                return JSON.stringify({ text, tab: "original" });
              case "page_dir":
                return "C:/projects/p1";
              case "get_custom_sounds":
                return { start: false, stop: false };
              case "books_list":
              case "library_list":
              case "books_templates":
              case "page_files":
              case "tts_list_downloads":
              case "tts_list_voices":
              case "tts_list_voice_infos":
              case "llm_ps":
              case "tts_reading_list":
              case "meetings_list":
                return [];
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
      localStorage.removeItem("lva.ui.tts.view");
      if (tab === "output") localStorage.setItem("lva.ui.settings.tab", "output");
    },
    { text: TEXT, tab },
  );
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
}

const lex = (page: Page) =>
  page.evaluate(() => (window as unknown as { __lex: Lex }).__lex);

test("Einstellungen > Ausgabe: Gruppe Aussprache öffnet die globale Liste", async ({
  page,
}) => {
  await bruecke(page, "output");
  await page.getByRole("button", { name: /^Profil:/ }).click();
  await page
    .locator(".wai-konto-menue")
    .getByRole("button", { name: "Einstellungen", exact: true })
    .click();
  const gruppe = page.getByTestId("aussprache-einstellung");
  await expect(gruppe).toBeVisible();
  await expect(
    page.getByRole("heading", { name: "Aussprache", exact: true }),
  ).toBeVisible();
  await page.getByTestId("aussprache-einstellung-open").click();
  const dialog = page.getByTestId("lexikon-dialog");
  await expect(dialog).toBeVisible();
  // Ohne Buch oder Seite gibt es nur „Alle Texte“, keinen Reiter „Dieses Buch“.
  await expect(dialog.getByRole("tab", { name: /Dieses Buch|Diese Seite/ })).toHaveCount(0);
  await expect(page.getByTestId("lexikon-wort-0")).toHaveValue("Meeting");
  await page.getByTestId("lexikon-hinzu").click();
  await page.getByTestId("lexikon-wort-1").fill("GE");
  await page.getByTestId("lexikon-aussprache-1").fill("Dschi-Ie");
  await page.getByTestId("lexikon-speichern").click();
  await expect(dialog).toBeHidden();
  expect((await lex(page)).gespeichert).toEqual([
    {
      ziel: "global",
      eintraege: [
        { wort: "Meeting", aussprache: "Mieting", gross_klein: false },
        { wort: "GE", aussprache: "Dschi-Ie", gross_klein: false },
      ],
    },
  ]);
});

async function leseansicht(page: Page) {
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  const flow = page.getByTestId("reader-flow");
  await expect(flow).toBeVisible();
  return flow;
}

test("Reader: Rechtsklick auf ein Wort öffnet den Dialog mit diesem Wort", async ({
  page,
}) => {
  await bruecke(page, "tts");
  const flow = await leseansicht(page);
  await flow.getByText("Microsoft").first().click({ button: "right" });
  const eintrag = page.getByTestId("reader-menu-aussprache");
  await expect(eintrag).toBeVisible();
  await expect(eintrag).toHaveText("Aussprache festlegen …");
  await eintrag.evaluate((el) => (el as HTMLElement).click());
  await expect(page.getByTestId("lexikon-dialog")).toBeVisible();
  // Neue Zeile mit dem Wort, Fokus im Feld „Aussprache“.
  await expect(page.getByTestId("lexikon-wort-0")).toHaveValue("Microsoft");
  await expect(page.getByTestId("lexikon-aussprache-0")).toBeFocused();
  // Kein Klick-Sprung: der Rechtsklick startet kein Vorlesen.
  expect((await lex(page)).gespeichert).toEqual([]);
});

test("Reader: Rechtsklick trifft das Wort unter dem Zeiger, nicht das erste", async ({
  page,
}) => {
  await bruecke(page, "tts");
  const flow = await leseansicht(page);
  const punkt = await flow.evaluate((el) => {
    const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    for (let n = w.nextNode(); n; n = w.nextNode()) {
      const i = (n.textContent ?? "").indexOf("Workflow");
      if (i < 0) continue;
      const r = document.createRange();
      r.setStart(n, i + 2);
      r.setEnd(n, i + 5);
      const b = r.getBoundingClientRect();
      return { x: b.left + b.width / 2, y: b.top + b.height / 2 };
    }
    return null;
  });
  expect(punkt).not.toBeNull();
  await page.mouse.click(punkt!.x, punkt!.y, { button: "right" });
  // Ohne Markierung bietet das Menü nur den einen Eintrag (das Browsermenü hätte nichts zu kopieren).
  await expect(page.getByTestId("context-menu").getByRole("menuitem")).toHaveCount(1);
  await page
    .getByTestId("reader-menu-aussprache")
    .evaluate((el) => (el as HTMLElement).click());
  await expect(page.getByTestId("lexikon-wort-0")).toHaveValue("Workflow");
});

async function wortPunkt(page: Page, wort: string, von: number, bis: number) {
  const flow = page.getByTestId("reader-flow");
  const punkt = await flow.evaluate(
    (el, [wort, von, bis]) => {
      const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      for (let n = w.nextNode(); n; n = w.nextNode()) {
        const i = (n.textContent ?? "").indexOf(wort as string);
        if (i < 0) continue;
        const r = document.createRange();
        r.setStart(n, i + (von as number));
        r.setEnd(n, i + (bis as number));
        const b = r.getBoundingClientRect();
        return { x: b.left + b.width / 2, y: b.top + b.height / 2, l: b.left, r: b.right };
      }
      return null;
    },
    [wort, von, bis] as const,
  );
  expect(punkt).not.toBeNull();
  return punkt!;
}

test("Reader: zerlegtes „Müller“ (u + Trema) bleibt ein Wort", async ({ page }) => {
  await bruecke(page, "tts");
  await leseansicht(page);
  const p = await wortPunkt(page, "Mu\u0308ller", 4, 6);
  await page.mouse.click(p.x, p.y, { button: "right" });
  await page
    .getByTestId("reader-menu-aussprache")
    .evaluate((el) => (el as HTMLElement).click());
  await expect(page.getByTestId("lexikon-wort-0")).toHaveValue("Mu\u0308ller");
});

test("Reader: bei Markierung bleibt Kopieren im Menü", async ({
  page,
}) => {
  await bruecke(page, "tts");
  await leseansicht(page);
  // Der Reader-Text ist im Alltag nicht markierbar; hier wird es erzwungen.
  await page.addStyleTag({ content: ".reader-flow, .reader-flow * { user-select: text !important; }" });
  const p = await wortPunkt(page, "Workflow", 0, 8);
  await page.mouse.move(p.l + 1, p.y);
  await page.mouse.down();
  await page.mouse.move(p.r - 1, p.y, { steps: 5 });
  await page.mouse.up();
  await page.mouse.click(p.x, p.y, { button: "right" });
  await expect(page.getByTestId("reader-menu-kopieren")).toBeVisible();
  await page
    .getByTestId("reader-menu-kopieren")
    .evaluate((el) => (el as HTMLElement).click());
  await expect.poll(async () => (await lex(page)).zwischenablage).toHaveLength(1);
  expect((await lex(page)).zwischenablage[0]).toContain("Workflo");
});

test("Reader: zerlegtes „Café“ behält das Kombinationszeichen am Wortende", async ({
  page,
}) => {
  await bruecke(page, "tts");
  await leseansicht(page);
  const p = await wortPunkt(page, "Cafe\u0301", 1, 3);
  await page.mouse.click(p.x, p.y, { button: "right" });
  await page
    .getByTestId("reader-menu-aussprache")
    .evaluate((el) => (el as HTMLElement).click());
  await expect(page.getByTestId("lexikon-wort-0")).toHaveValue("Cafe\u0301");
});

test("Reader: ungültige Markierung über mehrere Wörter: kein Rückfall aufs Zeigerwort", async ({
  page,
}) => {
  await bruecke(page, "tts");
  await leseansicht(page);
  await page.addStyleTag({ content: ".reader-flow, .reader-flow * { user-select: text !important; }" });
  const a = await wortPunkt(page, "Fiktivia", 0, 8);
  const b = await wortPunkt(page, "arbeitet", 0, 8);
  await page.mouse.move(a.l + 1, a.y);
  await page.mouse.down();
  await page.mouse.move(b.r - 1, b.y, { steps: 8 });
  await page.mouse.up();
  await page.mouse.click(b.x, b.y, { button: "right" });
  await expect(page.getByTestId("reader-menu-kopieren")).toBeVisible();
  await expect(page.getByTestId("reader-menu-aussprache")).toHaveCount(0);
});
