import { test, expect } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { installRecMock, openRecordings, pickMeeting } from "./recLayoutMock";

// lva#1024: Gegenprobe ist die bisherige Ansicht: kein Reiter Meine Notizen,
// eine rechte Bedienspalte und kein Menueeintrag zum Oeffnen der Wiedergabe.
for (const width of [1440, 390]) {
  test(`ein Blatt: Reiter, Entwurf und Tastatur (${width})`, async ({ page }) => {
    await installRecMock(page);
    await openRecordings(page, width, 900);
    await pickMeeting(page, "m2");
    await expect(page.getByTestId("meeting-one-sheet")).toBeVisible();
    await expect(page.getByTestId("rec-controls")).toHaveCount(0);
    await expect(page.getByTestId("resize-split")).toHaveCount(0);
    await expect(page.getByTestId("rec-actions")).toHaveCount(0);
    await expect(page.getByTestId("rec-player")).toBeHidden();
    const tabs = page.getByTestId("rec-detail-head").getByRole("tab");
    await expect(tabs).toHaveText(["Transkript", "Meine Notizen", "Protokoll"]);
    await tabs.nth(0).focus();
    await page.keyboard.press("ArrowRight");
    await expect(tabs.nth(1)).toBeFocused();
    await expect(tabs.nth(1)).toHaveAttribute("aria-selected", "true");
    await page.getByTestId("my-notes").locator("textarea").first().fill("Synthetischer Entwurf Y2");
    const starter = page.getByTestId("my-notes").locator("textarea").first();
    // Derselbe Editor bleibt beim Reiter- und Breitenwechsel eingehaengt.
    await starter.evaluate((el) => { el.setAttribute("data-y2-editor", "same"); });
    await tabs.nth(2).click();
    await expect(page.getByTestId("mid-panel-minutes")).toBeVisible();
    await page.getByRole("tab", { name: "KI-Notizen", exact: true }).click();
    await expect(page.getByTestId("prov-area-ai")).toBeVisible();
    await page.setViewportSize({ width: width === 390 ? 1440 : 390, height: 900 });
    await tabs.nth(1).click();
    await expect(starter).toHaveValue("Synthetischer Entwurf Y2");
    await expect(starter).toHaveAttribute("data-y2-editor", "same");
    await tabs.nth(1).focus();
    await page.keyboard.press("Home");
    await expect(tabs.nth(0)).toBeFocused();
    await page.keyboard.press("End");
    await expect(tabs.nth(2)).toBeFocused();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    const measure = await page.getByTestId("rec-detail-head").evaluate((el) => el.parentElement!.getBoundingClientRect().width);
    expect(measure).toBeLessThanOrEqual(820);
  });

  test(`Mehr: Wiedergabe oeffnen, Escape und Fragen (${width})`, async ({ page }) => {
    await installRecMock(page);
    await openRecordings(page, width, 900);
    await pickMeeting(page, "m2");
    const menu = page.getByTestId("meeting-menu");
    await menu.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("menu-playback")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(menu).toBeFocused();
    await menu.click();
    await page.getByTestId("menu-playback").click();
    await expect(page.getByTestId("play-dock")).toBeVisible();
    await expect(page.getByTestId("play-dock")).toHaveAttribute("data-playing", "false");
    await page.getByRole("button", { name: "Wiedergabe schließen" }).click();
    await expect(page.getByTestId("play-dock")).toHaveCount(0);
    await page.keyboard.press("Control+j");
    const ask = page.getByRole("dialog", { name: "Fragen stellen" });
    await expect(ask).toBeVisible();
    await ask.getByRole("textbox", { name: "Frage", exact: true }).fill("Synthetische Frage Y2");
    await page.keyboard.press("Escape");
    await expect(ask).toHaveCount(0);
    await page.getByTestId("status-ask").click();
    await expect(ask.getByRole("textbox", { name: "Frage", exact: true })).toHaveValue("Synthetische Frage Y2");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  });
}

test("Mehr: Wiedergabe ohne Audio gesperrt", async ({ page }) => {
  await installRecMock(page);
  await openRecordings(page, 1440, 900);
  await pickMeeting(page, "m4");
  await page.getByTestId("meeting-menu").click();
  await expect(page.getByTestId("menu-playback")).toBeDisabled();
});

test("Vorschau Y2", async ({ browser, baseURL }) => {
  test.skip(process.env.LV_Y2_PREVIEW !== "1", "Nur durch scripts/vorschau-y2.mjs");
  const dir = process.env.LV_SHOT_DIR!;
  mkdirSync(dir, { recursive: true });
  for (const width of [1440, 390]) {
    for (const theme of ["light", "dark"] as const) {
      const context = await browser.newContext({ baseURL });
      const page = await context.newPage();
      try {
      await installRecMock(page);
      await page.addInitScript((theme) => { (window as any).__settings.theme = theme; }, theme);
      await openRecordings(page, width, 900);
      await pickMeeting(page, "m2");
      await page.getByTestId("rec-detail-head").getByRole("tab", { name: "Protokoll", exact: true }).click();
      await expect(page.getByTestId("minutes-doc")).toBeVisible();
      await page.screenshot({ path: join(dir, `y2-blatt-${width}-${theme === "light" ? "hell" : "dunkel"}.png`) });
      } finally {
        await context.close();
      }
    }
  }
});
