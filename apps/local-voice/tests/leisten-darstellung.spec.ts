import { test, expect, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { installLiveMock } from "./recLiveMock";
import { installProjekteKontextMock } from "./projekteMock";
import { installRecMock, openRecordings } from "./recLayoutMock";

// lva#1419 Teil 2: Kompakt, Standard, Detailliert je Modul. Nur synthetische
// Daten. Bilder für die Sichtprüfung mit LV_1419_SHOTS=<Ordner>.

const dir = process.env.LV_1419_SHOTS ?? "";
const THEMA = process.env.LV_1419_THEMA ?? "light";
const LANG =
  "Art. 4 verlangt KI-Kompetenz bei allen, die KI-Systeme betreiben oder nutzen. Dazu gehören Schulung, Erfahrung und der Einsatzzweck.";

const bild = async (page: Page, name: string) => {
  if (!dir) return;
  mkdirSync(dir, { recursive: true });
  await page.mouse.move(900, 600);
  await page.waitForTimeout(300);
  await page.screenshot({ path: join(dir, `${name}.png`) });
};

async function vorlesen(page: Page, zeitS2?: number) {
  await installLiveMock(page);
  await installProjekteKontextMock(page);
  await page.addInitScript(
    ([text, thema, zeitS2]) => {
      const w = window as any;
      w.__settings.theme = thema;
      const now = Date.now();
      const titel = [
        "KI-Verordnung Art. 4 Kompetenz",
        "Rundschreiben Posteingang",
        "Die drei Feen und die Wolke",
        "Case Podcast",
        "Leitfaden Barrierefreiheit",
        "Protokoll Netzpuls Sprint 12",
      ];
      const pages = titel.map((title, i) => ({
        id: `s${i + 1}`,
        title,
        preview: text,
        modified_ms:
          i === 1 && zeitS2 ? zeitS2 : now - i * 1.6 * 86_400_000 - 1000,
      }));
      const wrap = () => {
        const inner = w.__TAURI_INTERNALS__?.invoke;
        if (!inner || inner.__lv1419) return;
        const next = (cmd: string, args: unknown) =>
          cmd === "pages_list" ? Promise.resolve(pages) : inner(cmd, args);
        (next as any).__lv1419 = true;
        w.__TAURI_INTERNALS__.invoke = next;
      };
      const timer = setInterval(wrap, 5);
      setTimeout(() => clearInterval(timer), 5000);
      if (!localStorage.getItem("lva.ui.tts.activePage")) {
        localStorage.setItem("lva.ui.tts.folder", "all");
        localStorage.setItem("lva.ui.tts.activePage", "s1");
      }
    },
    [LANG, THEMA, zeitS2] as const,
  );
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await zuVorlesen(page);
}
const zuVorlesen = (page: Page) =>
  page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();

const stufe = async (page: Page, name: string) => {
  await page.getByTestId("darstellung-menue").click();
  await page
    .getByRole("menuitemcheckbox", { name: new RegExp(`^${name}`) })
    .click();
};

test("Vorlesen: ein unmöglicher Zeitstempel blendet nur das Datum aus", async ({
  page,
}) => {
  await vorlesen(page, 9e15);
  const zeile = page.locator('[data-page-row="s2"]');
  await expect(zeile).toContainText("Rundschreiben Posteingang");
  await expect(zeile.locator("time")).toHaveCount(0);
  await expect(page.locator('[data-page-row="s1"] time')).toBeVisible();
  for (const name of ["Standard", "Detailliert"]) {
    await stufe(page, name);
    await expect(zeile.getByTestId("page-preview")).toHaveText(LANG);
  }
});

test("Vorlesen: beginnt kompakt, die drei Stufen zeigen mehr, der Stand bleibt", async ({
  page,
}) => {
  await vorlesen(page);
  const zeile = page.locator('[data-page-row="s1"]');
  const vorschau = zeile.getByTestId("page-preview");
  await expect(zeile).toBeVisible();
  // Kompakt: Titel und Datum in einer Zeile, kein Text.
  await expect(vorschau).toHaveCount(0);
  await expect(zeile.locator("time")).toBeVisible();
  const kompakt = (await zeile.boundingBox())!.height;
  expect(kompakt).toBeLessThan(40);
  await bild(page, "vorlesen-kompakt");

  await stufe(page, "Standard");
  await expect(vorschau).toBeVisible();
  const standard = (await zeile.boundingBox())!.height;
  expect(standard).toBeGreaterThan(kompakt);
  await bild(page, "vorlesen-standard");

  await stufe(page, "Detailliert");
  await expect
    .poll(async () => (await zeile.boundingBox())!.height)
    .toBeGreaterThan(standard);
  await bild(page, "vorlesen-detailliert");

  await page.reload();
  await zuVorlesen(page);
  await expect(vorschau).toBeVisible();
  await page.getByTestId("darstellung-menue").click();
  await expect(
    page.getByRole("menuitemcheckbox", { name: /^Detailliert/ }),
  ).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
});

test("Vorlesen schmal: kompakte Zeilen bleiben 44 px hoch", async ({
  page,
}) => {
  await vorlesen(page);
  await expect(page.locator('[data-page-row="s1"]')).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByTestId("mback-reader").click();
  const zeile = page.locator('[data-page-row="s1"]');
  await expect(zeile).toBeVisible();
  expect((await zeile.boundingBox())!.height).toBeGreaterThanOrEqual(44);
});

test("Gespräche: eigene Stufe über „Mehr“, Übersicht bleibt, Vorlesen unberührt", async ({
  page,
}) => {
  await installRecMock(page);
  await page.addInitScript(
    ([text, thema]) => {
      const w = window as any;
      w.__settings.theme = thema;
      const inner = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any) => {
        const out = await inner(cmd, args);
        if (cmd === "meetings_search" && args?.filter?.folder_id) {
          const items = out.items.slice(0, 3).map((i: any) => ({
            ...i,
            meeting: { ...i.meeting, description: text },
          }));
          return { ...out, items, total: items.length };
        }
        return out;
      };
    },
    [LANG, THEMA],
  );
  await openRecordings(page, 1440, 900);
  const rail = page.getByTestId("rec-sessions-scroll");
  await rail.locator('[data-project-id="f2"]').click();
  const zeile = rail.getByTestId("project-meeting-row").first();
  const rechts = page
    .getByTestId("meeting-overview")
    .getByTestId("meeting-row")
    .first();
  await expect(zeile).toBeVisible();
  // Vorgabe Standard: unverändert wie bisher.
  await expect(zeile.locator("time")).toHaveCount(0);
  await expect(zeile.getByTestId("row-description")).toHaveCount(0);
  const standard = (await zeile.boundingBox())!.height;
  const uebersicht = (await rechts.boundingBox())!.height;
  await bild(page, "gespraeche-standard");

  const waehle = async (name: string) => {
    await page.getByTestId("projects-more").click();
    await page
      .getByRole("menuitemcheckbox", { name: new RegExp(`^${name}`) })
      .click();
  };
  await waehle("Kompakt");
  await expect(zeile.locator("time")).toBeVisible();
  expect((await zeile.boundingBox())!.height).toBeLessThan(standard);
  expect((await rechts.boundingBox())!.height).toBe(uebersicht);
  await bild(page, "gespraeche-kompakt");

  await waehle("Detailliert");
  await expect(zeile.getByTestId("row-description")).toBeVisible();
  await expect(rechts.getByTestId("row-description")).toHaveCount(0);
  await bild(page, "gespraeche-detailliert");

  // Je Modul unabhängig.
  const gemerkt = await page.evaluate(() => [
    localStorage.getItem("lva.ui.leiste.gespraeche.darstellung"),
    localStorage.getItem("lva.ui.leiste.vorlesen.darstellung"),
  ]);
  expect(gemerkt[0]).toBe("detailliert");
  expect([null, "kompakt"]).toContain(gemerkt[1]);
});
