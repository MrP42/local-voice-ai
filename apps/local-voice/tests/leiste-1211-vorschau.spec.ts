import { test, expect, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { installLiveMock } from "./recLiveMock";
import { installProjekteKontextMock } from "./projekteMock";
import { installRecMock, openRecordings, pickMeeting } from "./recLayoutMock";

// lva#1211: Bilder für die Sichtprüfung (nur mit LV_1211_SHOTS=<Ordner>).
// Vorlesen-Leiste wie „Gespräche“ und Gespräche eines Projekts in der Leiste,
// während rechts eine Besprechung offen ist. Nur synthetische Daten.

const dir = process.env.LV_1211_SHOTS ?? "";
const themes = [
  ["light", "hell"],
  ["dark", "dunkel"],
] as const;

const morePages = (page: Page) =>
  page.addInitScript(() => {
    const w = window as any;
    const now = Date.now();
    const pages = [
      {
        id: "s1",
        title: "KI-Verordnung Art. 4 Kompetenz",
        preview: "Art. 4 verlangt KI-Kompetenz …",
        modified_ms: now - 60_000,
      },
      {
        id: "s9",
        title: "Rundschreiben Posteingang",
        preview: "Neue Regeln für die Poststelle …",
        modified_ms: now - 3_600_000,
      },
      {
        id: "s2",
        title: "Die drei Feen und die Wolke",
        preview: "Mara: Aber Wünsche sind doch schön.",
        modified_ms: now - 86_400_000,
      },
      {
        id: "s3",
        title: "Case Podcast",
        preview: "Willkommen zu „Von Piloten …“",
        modified_ms: now - 3 * 86_400_000,
      },
    ];
    const wrap = () => {
      const inner = w.__TAURI_INTERNALS__?.invoke;
      if (!inner || inner.__lv1211) return;
      const next = (cmd: string, args: unknown) =>
        cmd === "pages_list" ? Promise.resolve(pages) : inner(cmd, args);
      (next as any).__lv1211 = true;
      w.__TAURI_INTERNALS__.invoke = next;
    };
    // Die Attrappen setzen `invoke` selbst; danach umhüllen.
    const timer = setInterval(wrap, 5);
    setTimeout(() => clearInterval(timer), 5000);
  });

test.describe("Vorschau lva#1211", () => {
  test.skip(!dir, "Nur mit LV_1211_SHOTS");

  for (const [theme, name] of themes) {
    for (const breite of [1440, 900])
      test(`Vorlesen-Leiste ${breite} ${name}`, async ({ page }) => {
        mkdirSync(dir, { recursive: true });
        await installLiveMock(page);
        await installProjekteKontextMock(page);
        await morePages(page);
        await page.addInitScript((t) => {
          (window as any).__settings.theme = t;
          localStorage.setItem("lva.ui.tts.folder", "projekt:p-fin");
          localStorage.setItem("lva.ui.tts.activePage", "s1");
        }, theme);
        await page.setViewportSize({ width: breite, height: 900 });
        await page.goto("/");
        await page
          .getByRole("navigation")
          .getByRole("button", { name: "Vorlesen", exact: true })
          .click();
        const leiste = page.getByTestId("reader-folders");
        await expect(leiste.locator('[data-folder^="projekt:"]')).toHaveCount(
          4,
        );
        await page.waitForTimeout(400);
        await page.screenshot({
          path: join(dir, `vorlesen-leiste-${breite}-${name}.png`),
        });
        expect(
          await page.evaluate(
            () => document.documentElement.scrollWidth <= innerWidth,
          ),
        ).toBe(true);
      });

    test(`Gespräche: Projekt mit offener Besprechung ${name}`, async ({
      page,
    }) => {
      mkdirSync(dir, { recursive: true });
      await installRecMock(page);
      await page.addInitScript((t) => {
        const w = window as any;
        w.__settings.theme = t;
        // Die Attrappe filtert nicht nach Projekt: für das Bild drei
        // Besprechungen im gewählten Projekt (wie sein Zähler).
        const inner = w.__TAURI_INTERNALS__.invoke;
        w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any) => {
          const out = await inner(cmd, args);
          if (cmd === "meetings_search" && args?.filter?.folder_id) {
            const items = out.items
              .filter((i: any) => ["m1", "m2", "m3"].includes(i.meeting.id))
              .slice(0, 3);
            return { ...out, items, total: items.length };
          }
          return out;
        };
      }, theme);
      await openRecordings(page, 1440, 900);
      const rail = page.getByTestId("rec-sessions-scroll");
      await rail.locator('[data-project-id="f2"]').click();
      await expect(
        rail.getByTestId("project-meeting-row").first(),
      ).toBeVisible();
      await pickMeeting(page, "m2");
      await expect(
        rail.getByTestId("project-meeting-row").first(),
      ).toBeVisible();
      await page.waitForTimeout(400);
      await page.screenshot({
        path: join(dir, `gespraeche-projekt-1440-${name}.png`),
      });
    });
  }
});
