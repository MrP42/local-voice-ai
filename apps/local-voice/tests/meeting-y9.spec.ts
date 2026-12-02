import { test, expect, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { calls, installRecMock, openRecordings, pickMeeting } from "./recLayoutMock";

const install = async (page: Page) => {
  await installRecMock(page);
  await page.addInitScript(() => {
    const w = window as any;
    w.__meetings = w.__meetings.map((m: any, i: number) => ({
      ...m, title: `Synthetische Aufnahme ${i + 1}`, source_path: null,
      mic_audio_path: null, system_audio_path: null,
    }));
  });
};
const openTrash = async (page: Page) => {
  const trigger = page.getByTestId("open-trash");
  if (!(await trigger.isVisible())) {
    const rail = page.getByTestId("sessions-expand");
    await ((await rail.count()) ? rail : page.getByTestId("sessions-open")).click();
  }
  await trigger.click();
  await expect(page.getByTestId("meeting-trash")).toBeVisible();
  await expect(page.getByTestId("meeting-trash").getByRole("heading", { level: 2 })).toBeFocused();
};
const trashM2 = async (page: Page) => {
  await pickMeeting(page, "m2");
  await page.getByTestId("meeting-menu").click();
  await page.getByTestId("menu-delete").click();
  await expect(page.getByRole("button", { name: "Rückgängig", exact: true })).toBeVisible();
  await expect(page.getByTestId("meeting-delete-confirm")).toHaveCount(0);
};

// Gegenprobe auf Y1-Y8: der Menueeintrag oeffnet eine Rueckfrage und ruft die
// zerstoerende Kaskade auf. Es gibt weder Papierkorb noch Rueckgaengig.
for (const width of [1440, 390]) {
  test(`Y9: Rueckgaengig und Wiederherstellen, Entwurf bleibt (${width})`, async ({ page }) => {
    await install(page);
    await openRecordings(page, width, 900);
    await pickMeeting(page, "m2");
    await page.getByRole("tab", { name: "Meine Notizen", exact: true }).click();
    await page.getByTestId("my-notes").locator("textarea").first().fill("Synthetischer Entwurf Y9");
    await trashM2(page);
    await expect(page.getByTestId("meeting-title")).toHaveCount(0);
    await expect(width === 390 ? page.getByTestId("sessions-open") : page.getByTestId("open-trash")).toBeFocused();
    expect(await calls(page, "meetings_delete")).toHaveLength(0);
    await page.getByRole("button", { name: "Rückgängig", exact: true }).click();
    await expect.poll(async () => (await calls(page, "meetings_restore")).length).toBe(1);
    await pickMeeting(page, "m2");
    await page.getByRole("tab", { name: "Meine Notizen", exact: true }).click();
    await expect(page.getByTestId("my-notes").locator("textarea").first()).toHaveValue("Synthetischer Entwurf Y9");
    await trashM2(page);
    await openTrash(page);
    const row = page.getByTestId("trash-row");
    await expect(row).toContainText("Synthetische Aufnahme 2");
    await row.getByRole("button", { name: "Wiederherstellen", exact: true }).click();
    await expect(row).toHaveCount(0);
    await expect(page.getByTestId("meeting-trash")).toContainText("Der Papierkorb ist leer.");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await pickMeeting(page, "m2");
    await expect(page.getByTestId("meeting-title")).toHaveText("Synthetische Aufnahme 2");
  });

  test(`Y9: endgueltig nur nach Rueckfrage, Escape und Fehler (${width})`, async ({ page }) => {
    await install(page);
    await openRecordings(page, width, 900);
    await trashM2(page);
    await openTrash(page);
    const remove = page.getByTestId("trash-row").getByRole("button", { name: "Endgültig löschen", exact: true });
    await remove.click();
    const dialog = page.getByRole("alertdialog", { name: "Endgültig löschen?" });
    await expect(dialog).toContainText("Synthetische Aufnahme 2");
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await expect(remove).toBeFocused();
    expect(await calls(page, "meetings_trash_delete")).toHaveLength(0);
    await remove.click();
    await dialog.getByRole("button", { name: "Abbrechen", exact: true }).last().click();
    expect(await calls(page, "meetings_trash_delete")).toHaveLength(0);
    await page.evaluate(() => { (window as any).__trashDeleteFail = true; });
    await remove.click();
    await page.getByTestId("trash-delete-confirm").click();
    await expect(page.getByRole("alert")).toBeVisible();
    await expect(page.getByTestId("trash-row")).toHaveCount(1);
    await page.evaluate(() => { (window as any).__trashDeleteFail = false; });
    await page.getByTestId("trash-delete-confirm").click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByTestId("trash-row")).toHaveCount(0);
    expect(await calls(page, "meetings_delete")).toHaveLength(0);
  });
}

test("Y9: fehlgeschlagenes Verschieben behaelt Auswahl, fehlgeschlagenes Wiederherstellen behaelt Eintrag", async ({ page }) => {
  await install(page);
  await openRecordings(page, 1440, 900);
  await pickMeeting(page, "m2");
  await page.evaluate(() => { (window as any).__trashFail = true; });
  await page.getByTestId("meeting-menu").click();
  await page.getByTestId("menu-delete").click();
  await expect(page.getByTestId("meeting-title")).toHaveText("Synthetische Aufnahme 2");
  await expect(page.getByRole("button", { name: "Rückgängig", exact: true })).toHaveCount(0);
  await page.evaluate(() => { (window as any).__trashFail = false; });
  await trashM2(page);
  await openTrash(page);
  await page.evaluate(() => { (window as any).__restoreFail = true; });
  await page.getByTestId("trash-row").getByRole("button", { name: "Wiederherstellen", exact: true }).click();
  await expect(page.getByRole("alert")).toBeVisible();
  await expect(page.getByTestId("trash-row")).toHaveCount(1);
});

test("Y9: Ladefehler ist kein leerer Papierkorb, erneutes Laden funktioniert", async ({ page }) => {
  await install(page);
  await openRecordings(page, 1440, 900);
  await page.evaluate(() => { (window as any).__trashListFail = true; });
  await openTrash(page);
  await expect(page.getByRole("alert")).toBeVisible();
  await expect(page.getByText("Der Papierkorb ist leer.", { exact: true })).toHaveCount(0);
  await page.evaluate(() => { (window as any).__trashListFail = false; });
  await page.getByRole("button", { name: "Erneut versuchen", exact: true }).click();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(page.getByText("Der Papierkorb ist leer.", { exact: true })).toBeVisible();
});

test("Y9: Listenkontextmenue verschiebt ohne Rueckfrage", async ({ page }) => {
  await install(page);
  await openRecordings(page, 1440, 900);
  await page.locator('[data-meeting-id="m2"]').click({ button: "right" });
  await page.getByRole("menuitem", { name: "In den Papierkorb", exact: true }).click();
  await expect.poll(async () => (await calls(page, "meetings_trash")).length).toBe(1);
  await expect(page.getByRole("button", { name: "Rückgängig", exact: true })).toBeVisible();
  expect(await calls(page, "meetings_delete")).toHaveLength(0);
});

test("Vorschau Y9", async ({ browser, baseURL }) => {
  test.skip(process.env.LV_Y9_PREVIEW !== "1", "Nur durch scripts/vorschau-y9.mjs");
  const dir = process.env.LV_SHOT_DIR!;
  mkdirSync(dir, { recursive: true });
  for (const width of [1440, 390]) {
    for (const theme of ["light", "dark"] as const) {
      const context = await browser.newContext({ baseURL });
      const page = await context.newPage();
      try {
        await install(page);
        await page.addInitScript((theme) => { (window as any).__settings.theme = theme; }, theme);
        await openRecordings(page, width, 900);
        await trashM2(page);
        const shot = (name: string) => page.screenshot({ path: join(dir, `y9-${name}-${width}-${theme === "light" ? "hell" : "dunkel"}.png`) });
        await shot("rueckgaengig");
        await openTrash(page);
        await expect(page.getByTestId("trash-row")).toBeVisible();
        await shot("papierkorb");
        await page.getByTestId("trash-row").getByRole("button", { name: "Endgültig löschen", exact: true }).click();
        await expect(page.getByTestId("trash-delete-confirm")).toBeVisible();
        await shot("endgueltig");
      } finally {
        await context.close();
      }
    }
  }
});
