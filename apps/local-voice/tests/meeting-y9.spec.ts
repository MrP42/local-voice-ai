import { test, expect, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { calls, installRecMock, openRecordings, pickMeeting } from "./recLayoutMock";

// Gegenprobe: vor Y9 ruft menu-delete den destruktiven Befehl erst nach einem
// Dialog auf; Papierkorbeintrag, Wiederherstellen und Rueckgaengig fehlen.
async function move(page: Page) {
  await pickMeeting(page, "m2");
  await page.getByTestId("meeting-menu").click();
  await page.getByTestId("menu-delete").click();
  await expect(page.getByRole("button", { name: "Rückgängig", exact: true })).toBeVisible();
}

async function openTrash(page: Page) {
  const entry = page.getByTestId("meeting-trash-open");
  if (!(await entry.isVisible())) {
    const rail = page.locator('[data-project-id="__trash"]');
    if (await rail.isVisible()) {
      await rail.click();
      return;
    }
    const expand = page.getByTestId("sessions-expand");
    await ((await expand.isVisible()) ? expand : page.getByTestId("sessions-open")).click();
  }
  await entry.click();
  await expect(page.getByTestId("meeting-trash")).toBeVisible();
}

for (const width of [1440, 390]) {
  test(`Y9: direkt verschieben und per Rueckgaengig wiederherstellen (${width})`, async ({ page }) => {
    await installRecMock(page);
    await openRecordings(page, width, 900);
    await move(page);
    await expect(page.getByTestId("rec-detail-head")).toHaveCount(0);
    await expect(page.getByRole("dialog", { name: "Besprechung löschen?" })).toHaveCount(0);
    expect(await calls(page, "meetings_delete")).toHaveLength(0);
    expect((await calls(page, "meetings_trash"))[0].args).toEqual({ meetingId: "m2" });
    await page.getByRole("button", { name: "Rückgängig", exact: true }).click();
    await expect.poll(async () => (await calls(page, "meetings_restore")).length).toBe(1);
    await pickMeeting(page, "m2");
    await expect(page.getByTestId("rec-detail-head")).toBeVisible();
    expect(await page.evaluate(() => (window as any).__folderMap.m2)).toEqual(["f2", "f3"]);
  });

  test(`Y9: Papierkorbliste, Wiederherstellen und endgueltig nur nach Rueckfrage (${width})`, async ({ page }) => {
    await installRecMock(page);
    await openRecordings(page, width, 900);
    await move(page);
    await openTrash(page);
    const row = page.getByTestId("trash-row");
    await expect(page.getByTestId("trash-workspace")).toBeVisible();
    await expect(page.getByTestId("rec-lower")).toBeHidden();
    await expect(row).toHaveCount(1);
    await row.getByRole("button", { name: "Wiederherstellen", exact: true }).click();
    await expect(row).toHaveCount(0);
    await expect(page.getByRole("heading", { name: "Papierkorb", exact: true })).toBeFocused();
    await page.getByTestId("meeting-trash").getByRole("button", { name: "Alle Aufnahmen", exact: true }).click();
    await move(page);
    await openTrash(page);
    await row.getByRole("button", { name: "Endgültig löschen", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Endgültig löschen?", exact: true });
    await expect(dialog).toBeVisible();
    expect(await calls(page, "meetings_purge")).toHaveLength(0);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await expect(row).toHaveCount(1);
    await row.getByRole("button", { name: "Endgültig löschen", exact: true }).click();
    await dialog.getByRole("button", { name: "Abbrechen", exact: true }).last().click();
    expect(await calls(page, "meetings_purge")).toHaveLength(0);
    await row.getByRole("button", { name: "Endgültig löschen", exact: true }).click();
    // Der Dialog setzt seinen Anfangsfokus im nächsten Frame. Erst danach
    // bestätigen, damit dieser Fokuswechsel die Enter-Taste nicht abfängt.
    await expect(dialog).toBeFocused();
    await page.getByTestId("trash-purge-confirm").press("Enter");
    await expect.poll(async () => (await calls(page, "meetings_purge")).length).toBe(1);
    await expect(row).toHaveCount(0);
    expect((await calls(page, "meetings_purge"))[0].args).toEqual({ meetingId: "m2" });
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  });
}

test("Y9: Kontextmenue der Liste nutzt den gleichen Papierkorbpfad", async ({ page }) => {
  await installRecMock(page);
  await openRecordings(page, 1440, 900);
  await page.locator('[data-meeting-id="m2"]').click({ button: "right" });
  await page.getByRole("menuitem", { name: "In den Papierkorb", exact: true }).click();
  await expect.poll(async () => (await calls(page, "meetings_trash")).length).toBe(1);
  expect(await calls(page, "meetings_delete")).toHaveLength(0);
  await openTrash(page);
  await expect(page.getByTestId("trash-row")).toHaveCount(1);
});

test("Y9: Fehler behalten Aufnahme und Papierkorbeintrag, erneuter Versuch bleibt moeglich", async ({ page }) => {
  await installRecMock(page);
  await page.addInitScript(() => { (window as any).__trashFail = "move"; });
  await openRecordings(page, 1440, 900);
  await pickMeeting(page, "m2");
  await page.getByTestId("meeting-menu").click();
  await page.getByTestId("menu-delete").click();
  await expect(page.getByText(/Die Aufnahme konnte nicht in den Papierkorb/)).toBeVisible();
  await expect(page.getByTestId("rec-detail-head")).toBeVisible();
  await page.evaluate(() => { (window as any).__trashFail = null; });
  await move(page);
  await openTrash(page);
  const row = page.getByTestId("trash-row");
  await page.evaluate(() => { (window as any).__trashFail = "restore"; });
  await row.getByRole("button", { name: "Wiederherstellen", exact: true }).click();
  await expect(page.getByRole("alert").first()).toContainText("nicht wiederhergestellt");
  await expect(row).toHaveCount(1);
  await page.evaluate(() => { (window as any).__trashFail = "purge"; });
  await row.getByRole("button", { name: "Endgültig löschen", exact: true }).click();
  await page.getByTestId("trash-purge-confirm").click();
  const dialog = page.getByRole("dialog", { name: "Endgültig löschen?", exact: true });
  await expect(dialog).toContainText("nicht endgültig gelöscht");
  await expect(page.getByTestId("trash-purge-confirm")).toBeEnabled();
  await page.evaluate(() => { (window as any).__trashFail = null; });
  await page.getByTestId("trash-purge-confirm").click();
  await expect(dialog).toHaveCount(0);
  await expect(row).toHaveCount(0);
});

test("Y9: leerer Papierkorb, Ladefehler und Rueckkehr in die Modulleiste", async ({ page }) => {
  await installRecMock(page);
  await page.addInitScript(() => { (window as any).__trashFail = "list"; });
  await openRecordings(page, 1440, 900);
  await openTrash(page);
  await expect(page.getByRole("alert")).toContainText("nicht geladen");
  await page.evaluate(() => { (window as any).__trashFail = null; });
  await page.getByRole("button", { name: "Erneut versuchen", exact: true }).click();
  await expect(page.getByText("Der Papierkorb ist leer.")).toBeVisible();
  await page.locator('[data-project-id="all"]').first().click();
  await expect(page.getByTestId("meeting-trash")).toHaveCount(0);
});

test("Vorschau Y9", async ({ browser, baseURL }) => {
  test.skip(process.env.LV_Y9_PREVIEW !== "1", "Nur durch scripts/vorschau-y9.mjs");
  const dir = process.env.LV_SHOT_DIR!;
  mkdirSync(dir, { recursive: true });
  for (const width of [1440, 390]) {
    for (const theme of ["light", "dark"] as const) {
      const context = await browser.newContext({ baseURL });
      try {
        const page = await context.newPage();
        await installRecMock(page);
        await page.addInitScript((theme) => {
          const w = window as any;
          w.__settings.theme = theme;
          w.__meetings.find((m: any) => m.id === "m2").title = "Synthetische Aufnahme Y9";
        }, theme);
        await openRecordings(page, width, 900);
        await move(page);
        const mode = theme === "light" ? "hell" : "dunkel";
        await page.screenshot({ path: join(dir, `y9-rueckgaengig-${width}-${mode}.png`) });
        await openTrash(page);
        await expect(page.getByTestId("trash-row")).toHaveCount(1);
        await page.screenshot({ path: join(dir, `y9-liste-${width}-${mode}.png`) });
        await page.getByTestId("trash-row").getByRole("button", { name: "Endgültig löschen", exact: true }).click();
        await expect(page.getByTestId("trash-purge-confirm")).toBeVisible();
        await page.screenshot({ path: join(dir, `y9-rueckfrage-${width}-${mode}.png`) });
      } finally {
        await context.close();
      }
    }
  }
});
