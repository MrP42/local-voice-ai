import { test, expect, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import {
  PROGRESS,
  calls,
  emitMeeting,
  installRecMock,
  openRecordings,
  pickMeeting,
} from "./recLayoutMock";
import {
  askFilterFor,
  askProjectOf,
  askScopeOf,
} from "../src/components/settings/meetings/ask/askScopeModel";

// lva#1025 (Y3): Statuszeile am Fuß der Arbeitsfläche, schwebendes Fragen-Feld
// (Knopf und Strg+J, derselbe Chat wie im Reiter „Fragen“) und die Fortschrittszeile
// unter dem Reiterband mit den bisherigen Befehlen (Pause, Stopp, Vorziehen,
// Entfernen). Belege (1440/390 px, hell/dunkel) nach docs/vorschau/aufnahmen-ruhig/,
// wenn LV_SHOT_DIR gesetzt ist; sonst nach test-results/.

const SHOT_DIR = process.env.LV_SHOT_DIR ?? "test-results/aufnahmen-ruhig";
mkdirSync(SHOT_DIR, { recursive: true });

const EMPTY_FILTER = {
  meeting_ids: null,
  folder_id: null,
  person: null,
  person_id: null,
  from: null,
  to: null,
  event_uid: null,
};

/**
 * Aufnahmen-Attrappe plus Chat (`meeting_chat_ask` bleibt offen, bis der Test ihn
 * beendet), Warteschlange und Auftragsbefehle. Hörer je Ereignis werden gezählt,
 * damit ein Ereignis erst ausgelöst wird, wenn jemand zuhört.
 */
const install = async (page: Page, theme: "light" | "dark" = "light") => {
  await installRecMock(page);
  await page.addInitScript(
    ({ theme }) => {
      const w = window as any;
      w.__settings.theme = theme;
      w.__pending = null;
      w.__listened = {};
      w.__queue = {
        waiting: [],
        running: [],
        held: [],
        limit: 1,
        blocked: null,
        deferred: [],
      };
      const inner = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (
        cmd: string,
        args: Record<string, any> = {},
      ) => {
        if (cmd === "plugin:event|listen") {
          const name = args.event as string;
          w.__listened[name] = (w.__listened[name] ?? 0) + 1;
        }
        switch (cmd) {
          case "meeting_chat_ask":
            w.__calls.push({ cmd, args });
            return new Promise((resolve, reject) => {
              w.__pending = { req: args.req, resolve, reject };
            });
          case "meeting_chat_cancel": {
            w.__calls.push({ cmd, args });
            const pending = w.__pending;
            w.__pending = null;
            if (pending) setTimeout(() => pending.reject("cancelled"), 10);
            return true;
          }
          case "meetings_queue_list":
            w.__calls.push({ cmd, args });
            return w.__queue;
        }
        return inner(cmd, args);
      };
    },
    { theme },
  );
};

const openM2 = async (page: Page, width = 1440, height = 900) => {
  await openRecordings(page, width, height);
  await pickMeeting(page, "m2");
  await expect(page.locator('[data-segment-index="0"]')).toBeVisible();
};

const statusLine = (page: Page) => page.getByTestId("rec-status-line");
const askButton = (page: Page) => page.getByTestId("status-ask");
const float = (page: Page) =>
  page.getByRole("dialog", { name: "Fragen stellen" });
const questionBox = (page: Page) =>
  float(page).getByRole("textbox", { name: "Frage", exact: true });
const progressLine = (page: Page) => page.getByTestId("progress-line");

const pendingRequest = async (page: Page) => {
  await expect
    .poll(() => page.evaluate(() => (window as any).__pending !== null))
    .toBe(true);
  return page.evaluate(() => (window as any).__pending.req);
};

const resolveAsk = (page: Page, value: unknown) =>
  page.evaluate((v) => {
    const w = window as any;
    const pending = w.__pending;
    w.__pending = null;
    pending.resolve(v);
  }, value);

const emit = async (page: Page, event: string, payload: unknown) => {
  await page.waitForFunction(
    (name) => ((window as any).__listened[name] ?? 0) > 0,
    event,
  );
  await page.evaluate(
    ({ event, payload }) => (window as any).__emit(event, payload),
    { event, payload },
  );
};

const setQueue = (page: Page, waiting: string[]) =>
  emit(page, "import-queue-event", {
    snapshot: {
      waiting,
      running: [],
      held: [],
      limit: 1,
      blocked: null,
      deferred: [],
    },
  });

const answer = {
  thread_id: "t1",
  message_id: "msg1",
  text: "Die Spitzen liegen montags zwischen halb acht und neun [1].",
  citations: [
    {
      n: 1,
      meeting_id: "m2",
      meeting_title: "Kundentermin",
      started_at: 1790000000,
      source: "transcript",
      epoch: 1,
      segment_index: 2,
      start_ms: 18_000,
      ref_key: null,
      quote: "Die Spitzen liegen fast immer zwischen halb acht und neun.",
    },
  ],
  coverage: {
    meetings_in_scope: 1,
    meetings_with_hits: 1,
    meetings_read: 1,
    excerpts_read: 3,
    lexical_only: false,
    rounds: 1,
    truncated: false,
    live: false,
    dropped_citations: 0,
    cpu_limited: false,
  },
  not_found: false,
  uncited: false,
  provider_local: true,
};

const noHorizontalOverflow = (page: Page) =>
  page.evaluate(
    () =>
      document.documentElement.scrollWidth <=
      document.documentElement.clientWidth,
  );

test.describe("askScopeModel.ts (rein)", () => {
  test("Umfang aus der Eingrenzung und zurück", () => {
    expect(askScopeOf(null, "f2")).toBe("meeting");
    expect(askScopeOf(EMPTY_FILTER, "f2")).toBe("all");
    expect(askScopeOf({ ...EMPTY_FILTER, folder_id: "f2" }, "f2")).toBe(
      "project",
    );
    // Ein fremdes Projekt oder eine Person ist keiner der drei Knöpfe.
    expect(askScopeOf({ ...EMPTY_FILTER, folder_id: "f9" }, "f2")).toBeNull();
    expect(askScopeOf({ ...EMPTY_FILTER, person_id: "h1" }, "f2")).toBeNull();
    expect(askScopeOf({ ...EMPTY_FILTER, folder_id: "f2" }, null)).toBeNull();
    expect(askFilterFor("meeting", "f2")).toBeNull();
    expect(askFilterFor("project", "f2")).toEqual({
      ...EMPTY_FILTER,
      folder_id: "f2",
    });
    expect(askFilterFor("all", "f2")).toEqual(EMPTY_FILTER);
    expect(askProjectOf([], "f2")).toBeNull();
    expect(askProjectOf(["f2", "f3"], "f3")).toBe("f3");
    expect(askProjectOf(["f2", "f3"], "all")).toBe("f2");
  });
});

test.describe("Statuszeile", () => {
  test("zeigt Speicherort, Dauer und KI-Hinweis, rechts „Fragen“ mit Strg+J", async ({
    page,
  }) => {
    await install(page);
    await openRecordings(page, 1440, 900);
    // Ohne geöffnete Aufnahme keine Statuszeile.
    await expect(statusLine(page)).toHaveCount(0);
    await pickMeeting(page, "m2");
    await expect(statusLine(page)).toBeVisible();
    await expect(statusLine(page)).toContainText(
      "Auf diesem Gerät gespeichert",
    );
    await expect(statusLine(page).getByTestId("status-duration")).toHaveText(
      "59 Min.",
    );
    await expect(statusLine(page)).toContainText(
      "KI-Texte können Fehler enthalten",
    );
    await expect(askButton(page)).toHaveAccessibleName("Fragen Strg+J");
    await expect(askButton(page).locator("kbd")).toHaveText("Strg+J");
    await expect(askButton(page)).toHaveAttribute(
      "aria-keyshortcuts",
      "Control+J",
    );
    await expect(askButton(page)).toHaveAttribute("aria-expanded", "false");

    // Am Fuß der mittleren Arbeitsfläche, über die ganze Breite, kleine Schrift.
    const content = (await page.getByTestId("rec-content").boundingBox())!;
    const box = (await statusLine(page).boundingBox())!;
    expect(content.y + content.height - (box.y + box.height)).toBeLessThan(3);
    expect(box.width).toBeGreaterThan(content.width - 4);
    const size = await statusLine(page)
      .getByTestId("status-local")
      .evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    expect(size).toBeLessThanOrEqual(12);
  });
});

test.describe("Fragen als schwebendes Feld", () => {
  test("Tastatur: Enter am Knopf öffnet, Fokus im Eingabefeld, Esc schließt, Fokus zurück", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await expect(float(page)).toHaveCount(0);
    await askButton(page).focus();
    await page.keyboard.press("Enter");
    await expect(float(page)).toBeVisible();
    await expect(questionBox(page)).toBeFocused();
    await expect(askButton(page)).toHaveAttribute("aria-expanded", "true");
    // Nicht modal: Inhalt und Statuszeile bleiben bedienbar.
    await expect(float(page)).not.toHaveAttribute("aria-modal", "true");

    // Unten rechts über dem Inhalt, innerhalb der Arbeitsfläche und über der Statuszeile.
    const content = (await page.getByTestId("rec-content").boundingBox())!;
    const box = (await float(page).boundingBox())!;
    const status = (await statusLine(page).boundingBox())!;
    expect(box.x + box.width).toBeLessThanOrEqual(content.x + content.width);
    expect(box.x + box.width).toBeGreaterThan(content.x + content.width - 20);
    expect(box.y + box.height).toBeLessThanOrEqual(status.y);
    expect(box.y + box.height).toBeGreaterThan(status.y - 20);
    expect(box.x).toBeGreaterThanOrEqual(content.x);

    // Vergrößern ist per Umschalt+Tab erreichbar und per Enter bedienbar.
    const grow = float(page).getByTestId("ask-size");
    for (let i = 0; i < 20; i++) {
      if (await grow.evaluate((el) => el === document.activeElement)) break;
      await page.keyboard.press("Shift+Tab");
    }
    await expect(grow).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(float(page)).toHaveAttribute("data-size", "large");
    await expect(grow).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(float(page)).toHaveAttribute("data-size", "compact");

    await page.keyboard.press("Escape");
    await expect(float(page)).toHaveCount(0);
    await expect(askButton(page)).toBeFocused();
    await expect(askButton(page)).toHaveAttribute("aria-expanded", "false");
  });

  test("Knopf (echter Klick) und Strg+J öffnen; Verlauf und laufende Antwort bleiben nach Schließen und Öffnen", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await askButton(page).click();
    await expect(float(page)).toBeVisible();
    await expect(float(page).getByTestId("chat-panel")).toBeVisible();
    // Genau EIN Chat auf der Seite (er wandert, es entsteht kein zweiter).
    await expect(page.getByTestId("chat-panel")).toHaveCount(1);
    await expect(
      float(page).getByRole("button", { name: "Diese Aufnahme" }),
    ).toHaveAttribute("aria-pressed", "true");

    await questionBox(page).fill("Wann sind die Spitzen?");
    await questionBox(page).press("Enter");
    const req = await pendingRequest(page);
    expect(req.scope).toEqual({ kind: "meeting", meeting_id: "m2" });
    await emit(page, "meeting-chat-event", {
      kind: "delta",
      request_id: req.request_id,
      text: "Die Spitzen liegen ",
    });
    await expect(float(page).getByTestId("chat-streaming")).toHaveText(
      "Die Spitzen liegen",
    );

    // Schließen mit der Schaltfläche des Felds, dann Strg+J: alles ist noch da.
    await float(page).getByRole("button", { name: "Chat schließen" }).click();
    await expect(float(page)).toHaveCount(0);
    await expect(page.getByTestId("chat-panel")).toHaveCount(1);
    await page
      .getByTestId("rec-content-scroll")
      .click({ position: { x: 5, y: 5 } });
    await page.keyboard.press("Control+j");
    await expect(float(page)).toBeVisible();
    await expect(questionBox(page)).toBeFocused();
    await expect(float(page).getByText("Wann sind die Spitzen?")).toBeVisible();
    await expect(float(page).getByTestId("chat-streaming")).toHaveText(
      "Die Spitzen liegen",
    );
    expect(await calls(page, "meeting_chat_cancel")).toHaveLength(0);

    // Die Antwort kommt an, während das Feld wieder zu ist.
    await page.keyboard.press("Control+j");
    await expect(float(page)).toHaveCount(0);
    await resolveAsk(page, answer);
    await page.keyboard.press("Control+j");
    const reply = float(page).getByTestId("chat-answer").last();
    await expect(reply).toContainText("Die Spitzen liegen montags");
    // Quellenangabe mit Zeitmarke, wie der Chat sie liefert.
    await expect(reply.getByTestId("citation-chip")).toHaveCount(1);
    await expect(reply.getByTestId("coverage-note")).toBeVisible();

    // Der Reiter „Fragen“ der Bedienspalte bleibt: solange das Feld offen ist,
    // zeigt er einen Hinweis; „Hier anzeigen“ holt den Chat in den Reiter.
    await page.getByRole("tab", { name: "Fragen", exact: true }).click();
    await expect(page.getByTestId("rec-chat-floating")).toContainText(
      "schwebendes Feld",
    );
    await page.getByRole("button", { name: "Hier anzeigen" }).click();
    await expect(float(page)).toHaveCount(0);
    const inTab = page.getByTestId("rec-chat").getByTestId("chat-panel");
    await expect(inTab).toBeVisible();
    await expect(inTab.getByText("Wann sind die Spitzen?")).toBeVisible();
    await expect(inTab.getByTestId("chat-answer")).toHaveCount(1);
  });

  test("„Fragen“ aus dem Menü „Mehr“ und aus der Bedienspalte öffnen dasselbe Feld", async ({
    page,
  }) => {
    await install(page);
    // „Fragen“ steht nur im schmalen Fenster vorn in „Mehr“ (lva#1023).
    await openM2(page, 480, 800);
    const more = page.getByTestId("meeting-menu");
    await more.click();
    await page.getByTestId("menu-chat").click();
    await expect(float(page)).toBeVisible();
    await expect(questionBox(page)).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(float(page)).toHaveCount(0);
    await expect(more).toBeFocused();

    // Breit: der Schalter in der Symbolzeile der Bedienspalte.
    await page.setViewportSize({ width: 1440, height: 900 });
    const toggle = page.getByTestId("rec-actions").getByTestId("chat-toggle");
    await toggle.click();
    await expect(float(page)).toBeVisible();
    await expect(toggle).toHaveAttribute("aria-pressed", "true");
    await toggle.click();
    await expect(float(page)).toHaveCount(0);
    await expect(toggle).toHaveAttribute("aria-pressed", "false");
    await expect(page.getByTestId("chat-panel")).toHaveCount(1);
  });

  test("Vergrößern und wieder verkleinern", async ({ page }) => {
    await install(page);
    await openM2(page);
    // Ohne Bedienspalte hat die Arbeitsfläche die Breite, die „groß“ nutzt.
    await page.getByTestId("right-collapse").click();
    await page.keyboard.press("Control+j");
    await expect(float(page)).toHaveAttribute("data-size", "compact");
    const small = (await float(page).boundingBox())!;
    const grow = float(page).getByTestId("ask-size");
    await expect(grow).toHaveAccessibleName("Vergrößern");
    await grow.click();
    await expect(float(page)).toHaveAttribute("data-size", "large");
    await expect(grow).toHaveAttribute("aria-pressed", "true");
    await expect(grow).toHaveAccessibleName("Verkleinern");
    const big = (await float(page).boundingBox())!;
    expect(big.width).toBeGreaterThan(small.width + 100);
    expect(big.height).toBeGreaterThan(small.height);
    await grow.click();
    await expect(float(page)).toHaveAttribute("data-size", "compact");
  });

  test("Umfang: Diese Aufnahme · Projekt · Alle nutzen die bestehenden Chat-Umfänge", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await askButton(page).click();
    const scope = float(page).getByRole("group", { name: "Umfang" });
    const project = scope.getByRole("button", { name: "Projekt" });
    await expect(project).toHaveAttribute("title", "Geschäftlich");

    await project.click();
    await expect(project).toHaveAttribute("aria-pressed", "true");
    await questionBox(page).fill("Was ist im Projekt offen?");
    await questionBox(page).press("Enter");
    let req = await pendingRequest(page);
    expect(req.scope).toEqual({
      kind: "global",
      filter: { ...EMPTY_FILTER, folder_id: "f2" },
    });
    await resolveAsk(page, { ...answer, thread_id: "t2" });

    await scope.getByRole("button", { name: "Alle" }).click();
    await questionBox(page).fill("Und insgesamt?");
    await questionBox(page).press("Enter");
    req = await pendingRequest(page);
    expect(req.scope).toEqual({ kind: "global", filter: EMPTY_FILTER });
    await resolveAsk(page, { ...answer, thread_id: "t3" });

    await scope.getByRole("button", { name: "Diese Aufnahme" }).click();
    await questionBox(page).fill("Und hier?");
    await questionBox(page).press("Enter");
    req = await pendingRequest(page);
    expect(req.scope).toEqual({ kind: "meeting", meeting_id: "m2" });
    // Das Feld blieb dabei offen, der Reiter rechts wurde nicht umgeschaltet.
    await expect(float(page)).toBeVisible();
    await expect(
      page.getByRole("tab", { name: "Fragen", exact: true }),
    ).toHaveAttribute("aria-selected", "false");
  });

  test("Strg+J stört Textfelder nicht und wirkt nur bei geöffneter Aufnahme", async ({
    page,
  }) => {
    await install(page);
    await openRecordings(page, 1440, 900);
    await page.keyboard.press("Control+j");
    await expect(float(page)).toHaveCount(0);

    await pickMeeting(page, "m2");
    await expect(statusLine(page)).toBeVisible();
    // Strg+J in einem fremden Textfeld: der Inhalt bleibt, nichts wird eingefügt.
    const search = page.getByRole("searchbox").first();
    await search.fill("Lastgang");
    await search.press("Control+j");
    await expect(search).toHaveValue("Lastgang");
    await expect(float(page)).toBeVisible();
    // Ein angefangener Satz im Fragen-Feld überlebt Schließen und Öffnen.
    await questionBox(page).fill("Halber Sa");
    await questionBox(page).press("Control+j");
    await expect(float(page)).toHaveCount(0);
    await expect(search).toBeFocused();
    await page.keyboard.press("Control+j");
    await expect(questionBox(page)).toHaveValue("Halber Sa");
  });
});

test.describe("Fortschrittszeile", () => {
  test("erscheint nur bei laufendem Auftrag; Pause, Fortsetzen und Stopp rufen die bisherigen Befehle", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await expect(progressLine(page)).toHaveCount(0);

    await emitMeeting(page, { ...PROGRESS, meeting_id: "m2" });
    await expect(progressLine(page)).toBeVisible();
    await expect(progressLine(page)).toContainText("Transkription");
    await expect(
      progressLine(page).getByTestId("progress-line-percent"),
    ).toHaveText("42 %");
    // Unter dem Reiterband (im festen Kopf).
    const tabs = (await page
      .getByTestId("rec-detail-head")
      .getByRole("tablist")
      .boundingBox())!;
    const line = (await progressLine(page).boundingBox())!;
    expect(line.y).toBeGreaterThanOrEqual(tabs.y + tabs.height - 1);
    expect(line.y).toBeLessThan(tabs.y + tabs.height + 20);

    await progressLine(page).getByRole("button", { name: "Pausieren" }).click();
    await expect
      .poll(async () => (await calls(page, "meetings_job_pause")).length)
      .toBe(1);
    expect((await calls(page, "meetings_job_pause"))[0].args).toEqual({
      meetingId: "m2",
    });

    await emitMeeting(page, {
      ...PROGRESS,
      meeting_id: "m2",
      state: "paused",
    });
    // Keine widersprüchlichen Zustände: Zeile und Bedienspalte zeigen dasselbe.
    await expect(progressLine(page)).toHaveAttribute("data-state", "paused");
    await expect(page.getByTestId("job-panel")).toHaveAttribute(
      "data-state",
      "paused",
    );
    await progressLine(page)
      .getByRole("button", { name: "Fortsetzen" })
      .click();
    await expect
      .poll(async () => (await calls(page, "meetings_job_resume")).length)
      .toBe(1);

    await progressLine(page).getByRole("button", { name: "Stoppen" }).click();
    const confirm = page.getByRole("dialog", { name: "Verarbeitung stoppen?" });
    await expect(confirm).toBeVisible();
    await confirm.getByRole("button", { name: "Stoppen" }).click();
    await expect
      .poll(async () => (await calls(page, "meetings_job_stop")).length)
      .toBe(1);
    expect((await calls(page, "meetings_job_stop"))[0].args).toEqual({
      meetingId: "m2",
    });

    await emitMeeting(page, { kind: "job_ended", meeting_id: "m2" });
    await expect(progressLine(page)).toHaveCount(0);
  });

  test("„Warteschlange (n)“ öffnet die Liste; Vorziehen und Entfernen rufen die bisherigen Befehle", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await setQueue(page, ["m4", "m5"]);
    const toggle = progressLine(page).getByRole("button", {
      name: "Warteschlange (2)",
    });
    await expect(toggle).toHaveAttribute("aria-expanded", "false");
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-expanded", "true");
    const list = page.getByRole("region", { name: "Wartende Dateien" });
    const items = list.getByTestId("progress-line-queue-item");
    await expect(items).toHaveCount(2);
    await expect(items.nth(0)).toContainText("Elternabend Klasse 3b");
    await expect(items.nth(1)).toContainText(
      "Steuerberatung Jahresabschluss 2025",
    );
    // Die erste wartet schon vorn.
    await expect(
      items.nth(0).getByRole("button", { name: /vorziehen/ }),
    ).toBeDisabled();
    await items
      .nth(1)
      .getByRole("button", {
        name: "„Steuerberatung Jahresabschluss 2025“ vorziehen",
      })
      .click();
    await expect
      .poll(async () => (await calls(page, "meetings_queue_to_front")).length)
      .toBe(1);
    expect((await calls(page, "meetings_queue_to_front"))[0].args).toEqual({
      meetingId: "m5",
    });
    await items
      .nth(0)
      .getByRole("button", { name: /Elternabend.*entfernen/ })
      .click();
    await expect
      .poll(async () => (await calls(page, "meetings_queue_remove")).length)
      .toBe(1);
    expect((await calls(page, "meetings_queue_remove"))[0].args).toEqual({
      meetingId: "m4",
    });

    // Esc in der Liste klappt sie zu, der Fokus geht an den Knopf zurück.
    await items
      .nth(0)
      .getByRole("button", { name: /entfernen/ })
      .focus();
    await page.keyboard.press("Escape");
    await expect(list).toHaveCount(0);
    await expect(toggle).toBeFocused();

    await setQueue(page, ["m5"]);
    await expect(
      progressLine(page).getByRole("button", { name: "Warteschlange (1)" }),
    ).toBeVisible();
    await setQueue(page, []);
    await expect(progressLine(page)).toHaveCount(0);
  });
});

test.describe("Schmal (390 px)", () => {
  test("Statuszeile bricht um, Feld und Fortschrittszeile ragen nicht hinaus", async ({
    page,
  }) => {
    await install(page);
    await openM2(page, 390, 844);
    await expect(statusLine(page)).toBeVisible();
    // Schmal steht sie am Fuß des unteren Bereichs; die geteilte Inhaltskarte behält ihre Höhe.
    await expect(
      page.getByTestId("rec-controls").getByTestId("rec-status-line"),
    ).toBeVisible();
    const view = page.viewportSize()!;
    const status = (await statusLine(page).boundingBox())!;
    expect(status.x).toBeGreaterThanOrEqual(0);
    expect(status.x + status.width).toBeLessThanOrEqual(view.width);
    const ask = (await askButton(page).boundingBox())!;
    expect(ask.x + ask.width).toBeLessThanOrEqual(status.x + status.width);
    // Umgebrochen: die Zeile ist höher als eine Textzeile, aber nichts läuft über.
    const overflowing = await statusLine(page).evaluate(
      (el) => el.scrollWidth > el.clientWidth + 1,
    );
    expect(overflowing).toBe(false);
    expect(await noHorizontalOverflow(page)).toBe(true);

    await emitMeeting(page, { ...PROGRESS, meeting_id: "m2" });
    await setQueue(page, ["m4", "m5"]);
    await expect(progressLine(page)).toBeVisible();
    const line = (await progressLine(page).boundingBox())!;
    expect(line.x + line.width).toBeLessThanOrEqual(view.width);
    expect(await noHorizontalOverflow(page)).toBe(true);

    await askButton(page).click();
    await expect(float(page)).toBeVisible();
    await expect(questionBox(page)).toBeFocused();
    const box = (await float(page).boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(view.width);
    expect(box.y + box.height).toBeLessThanOrEqual(view.height);
    expect(await noHorizontalOverflow(page)).toBe(true);
    await page.keyboard.press("Escape");
    await expect(float(page)).toHaveCount(0);
    await expect(askButton(page)).toBeFocused();
  });
});

test.describe("Belege für die Abnahme", () => {
  const VIEWS = [
    { label: "1440", width: 1440, height: 900 },
    { label: "390", width: 390, height: 844 },
  ] as const;
  for (const theme of ["light", "dark"] as const) {
    for (const view of VIEWS) {
      const suffix = `${view.label}-${theme === "light" ? "hell" : "dunkel"}`;
      test(`Statuszeile, Fragen, Fortschritt (${suffix})`, async ({ page }) => {
        await install(page, theme);
        await openM2(page, view.width, view.height);
        await page
          .getByTestId("rec-detail-head")
          .getByRole("tab", { name: "Protokoll", exact: true })
          .click();
        await expect(page.getByTestId("minutes-doc")).toBeVisible();
        await page.mouse.move(0, 0);
        await page.screenshot({
          path: join(SHOT_DIR, `y3-status-${suffix}.png`),
        });

        await askButton(page).click();
        await questionBox(page).fill("Wann liegen die Lastspitzen?");
        await questionBox(page).press("Enter");
        await pendingRequest(page);
        await resolveAsk(page, answer);
        await expect(float(page).getByTestId("chat-answer")).toHaveCount(1);
        await page.mouse.move(0, 0);
        await page.screenshot({
          path: join(SHOT_DIR, `y3-fragen-${suffix}.png`),
        });
        await page.keyboard.press("Escape");

        await emitMeeting(page, { ...PROGRESS, meeting_id: "m2" });
        await setQueue(page, ["m4", "m5"]);
        await progressLine(page)
          .getByRole("button", { name: "Warteschlange (2)" })
          .click();
        await expect(
          page.getByTestId("progress-line-queue-item").nth(1),
        ).toContainText("Steuerberatung");
        await page.mouse.move(0, 0);
        await page.screenshot({
          path: join(SHOT_DIR, `y3-fortschritt-${suffix}.png`),
        });
      });
    }
  }
});
