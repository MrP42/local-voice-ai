import { test, expect, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { calls, installRecMock, openRecordings, pickMeeting } from "./recLayoutMock";

test.use({ timezoneId: "Europe/Berlin" });

const withUpcoming = (page: Page) => page.addInitScript(() => {
  const w = window as any;
  w.__settings.meeting_prep_enabled = true;
  const event = {
    key: "synthetic:event", source_id: "synthetic", uid: "event", title: "Synthetischer Termin",
    starts_at: Date.now() + 600_000, ends_at: Date.now() + 3_600_000,
    all_day: false, cancelled: false, location: null, join_url: "https://example.invalid/meeting", description: null, attendees: [],
  };
  w.__suggest = event;
  w.__prep = { points: [{ text: "Synthetische offene Frage?", kind: "question", source: { meeting_id: "m1", title: "Synthetische Quelle", at: 1790000000 } }], mode: "rules", meetings: 1, summarizable: false };
  const invoke = w.__TAURI_INTERNALS__.invoke;
  w.__TAURI_INTERNALS__.invoke = (cmd: string, args: unknown) => {
    if (cmd === "calendar_sources_list") return Promise.resolve([{ id: "synthetic" }]);
    if (cmd === "calendar_upcoming") return Promise.resolve([event]);
    return invoke(cmd, args);
  };
});

// Gegenprobe vor Y6: Aufnahmen stehen unter den Projekten, die Arbeitsfläche
// bleibt leer. Der Kalender und die Vorbereitung fehlen in der Übersicht.
for (const width of [1440, 390]) {
  test(`Modulleiste, Tagesübersicht und Suche (${width})`, async ({ page }) => {
    await installRecMock(page);
    await page.addInitScript(() => {
      (window as any).__folders[0].color = "#d13438";
    });
    await openRecordings(page, width, 900);
    const overview = page.getByTestId("meeting-overview");
    await expect(overview).toBeVisible();
    await expect(overview.getByTestId("meeting-day")).toHaveCount(6);
    await expect(overview.getByTestId("meeting-row")).toHaveCount(6);
    if (width === 390) await page.getByTestId("sessions-open").click();
    const rail = page.getByTestId("rec-sessions-scroll");
    await expect(rail.getByTestId("module-ask")).toBeVisible();
    await expect(rail.getByTestId("module-recent").getByTestId("recent-meeting-row")).toHaveCount(5);
    await expect(rail.getByTestId("project-color").first()).toHaveCSS("color", "rgb(209, 52, 56)");
    await expect(rail).not.toContainText("Papierkorb");
    await rail.getByTestId("command-search-open").click();
    await expect(page.getByTestId("command-input")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(rail.getByTestId("command-search-open")).toBeFocused();
    await rail.getByTestId("module-ask").click();
    await expect(page.getByTestId("rec-chat")).toBeVisible();
    if (width === 390) await page.getByTestId("sessions-open").click();
    await rail.locator('[data-project-id="all"]').click();
    await expect(overview).toBeVisible();
    await pickMeeting(page, "m2");
    if (width === 390) await page.getByTestId("sessions-open").click();
    await rail.locator('[data-project-id="f1"]').click();
    await expect(overview).toBeVisible();
    await expect(page.getByTestId("meeting-one-sheet")).toHaveCount(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  });

  // Gegenprobe Y2: Der blaue Unterstrich bleibt am vorigen Reiter stehen,
  // während bereits der nächste Reiter fett ist (siehe y2-blatt-Bilder).
  test(`genau ein visuell aktiver Blattreiter (${width})`, async ({ page }) => {
    await installRecMock(page);
    await openRecordings(page, width, 900);
    await pickMeeting(page, "m2");
    const tabs = page.getByTestId("rec-detail-head").getByRole("tab");
    for (const index of [1, 2, 0, 2]) {
      await tabs.nth(index).click();
      await expect(page.getByTestId("rec-detail-head").locator('[role="tab"][aria-selected="true"]')).toHaveCount(1);
      // Synthetischer Fluent-Zwischenzustand: Der Versatz zum vorigen Reiter
      // darf den Indikator nicht unter einem inaktiven Reiter festhalten.
      await tabs.nth(index).evaluate((el) => {
        (el as HTMLElement).style.setProperty("--fui-Tab__indicator--offset", "-100px");
        (el as HTMLElement).style.setProperty("--fui-Tab__indicator--scale", "1");
      });
      expect(await tabs.nth(index).evaluate((el) => getComputedStyle(el, "::after").transform)).toBe("none");
      const marked = await tabs.evaluateAll((elements) => elements.map((el) => {
        const after = getComputedStyle(el, "::after");
        return after.display !== "none" && after.content !== "none" && after.backgroundColor !== "rgba(0, 0, 0, 0)";
      }));
      expect(marked).toEqual([0, 1, 2].map((i) => i === index));
    }
  });
}

test("Als Nächstes: Vorbereitung bleibt in der Übersicht, Quelle öffnet Blatt", async ({ page }) => {
  await installRecMock(page);
  await withUpcoming(page);
  await openRecordings(page, 1440, 900);
  const next = page.getByTestId("meeting-overview").getByTestId("next-up");
  await expect(next.getByTestId("prep-card")).toBeVisible();
  await expect(page.getByTestId("prep-card")).toHaveCount(1);
  await expect(next.getByTestId("prep-card")).toContainText("Synthetische offene Frage?");
  expect((await calls(page, "meeting_prep_get")).every((call) => call.args.trigger === "view")).toBe(true);
  await next.getByRole("button", { name: "Beitreten", exact: true }).click();
  expect((await calls(page, "calendar_open_join_url")).at(-1)?.args.eventKey).toBe("synthetic:event");
  await next.getByTestId("prep-source").click();
  await expect(page.getByTestId("mid-panel-transcript")).toBeVisible();
});

test("Vorschau Y6", async ({ browser, baseURL }) => {
  test.skip(process.env.LV_Y6_PREVIEW !== "1", "Nur durch scripts/vorschau-y6.mjs");
  const dir = process.env.LV_SHOT_DIR!;
  mkdirSync(dir, { recursive: true });
  for (const width of [1440, 390]) for (const theme of ["light", "dark"]) {
    const context = await browser.newContext({ baseURL });
    try {
      const page = await context.newPage();
      await installRecMock(page);
      await withUpcoming(page);
      await page.addInitScript((theme) => { (window as any).__settings.theme = theme; }, theme);
      await openRecordings(page, width, 900);
      await expect(page.getByTestId("meeting-overview")).toBeVisible();
      await page.screenshot({ path: join(dir, `y6-uebersicht-${width}-${theme === "light" ? "hell" : "dunkel"}.png`) });
      if (width === 390) await page.getByTestId("sessions-open").click();
      await page.screenshot({ path: join(dir, `y6-modulleiste-${width}-${theme === "light" ? "hell" : "dunkel"}.png`) });
      await pickMeeting(page, "m2");
      await page.getByTestId("rec-detail-head").getByRole("tab", { name: "Protokoll", exact: true }).click();
      await expect(page.getByTestId("minutes-doc")).toBeVisible();
      await page.screenshot({ path: join(dir, `y6-blatt-${width}-${theme === "light" ? "hell" : "dunkel"}.png`) });
    } finally { await context.close(); }
  }
});
