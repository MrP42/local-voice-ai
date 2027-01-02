import { test, expect, type Page } from "@playwright/test";
import { geheZu } from "./profilmenue";
import { installLiveMock } from "./recLiveMock";

// lva#1356: Alte Protokolle können getippte Diktate im Klartext enthalten. Die
// App weist darauf hin und ändert nichts daran.

const DATEIEN = [
  "C:\\Users\\test\\AppData\\Local\\de.wolffappliedai.localvoiceai\\logs\\handy.log",
  "C:\\Users\\test\\AppData\\Local\\de.wolffappliedai.sprechstift\\logs\\handy.log",
];
const TITEL = "Alte Protokolle können diktierten Text enthalten";

async function start(page: Page, dateien: string[], lesbar = true) {
  await installLiveMock(page);
  await page.addInitScript(
    ({ dateien, lesbar }) => {
      const w = window as any;
      w.__geoeffnet = 0;
      const wrap = () => {
        const inner = w.__TAURI_INTERNALS__?.invoke;
        if (!inner || inner.__altbestand) return;
        const next = (cmd: string, args: unknown) => {
          if (cmd === "protokoll_altbestand")
            return lesbar
              ? Promise.resolve({ dateien, vollstaendig: true })
              : Promise.reject("Zugriff verweigert");
          if (cmd === "get_log_dir_path") return Promise.resolve("C:\\logs");
          if (cmd === "open_log_dir") {
            w.__geoeffnet += 1;
            return Promise.resolve(null);
          }
          return inner(cmd, args);
        };
        (next as any).__altbestand = true;
        w.__TAURI_INTERNALS__.invoke = next;
      };
      wrap();
      const timer = setInterval(wrap, 5);
      setTimeout(() => clearInterval(timer), 5000);
    },
    { dateien, lesbar },
  );
  await page.goto("/");
}

const hinweis = (page: Page) =>
  page.locator("[data-sonner-toast]").filter({ hasText: TITEL });

test("Alte Protokolle: Hinweis bleibt stehen, öffnet den Ordner und kommt nur einmal", async ({
  page,
}) => {
  await start(page, DATEIEN);
  await expect(hinweis(page)).toContainText("unverändert liegen");
  await hinweis(page).getByRole("button", { name: "Ordner öffnen" }).click();
  expect(await page.evaluate(() => (window as any).__geoeffnet)).toBe(1);
  await expect(hinweis(page)).toHaveCount(0);

  await page.reload();
  await geheZu(page, "Einstellungen");
  await page.getByRole("tab", { name: "Allgemein", exact: true }).click();
  // Dort steht er weiter, mit beiden Dateien.
  const dauerhaft = page.getByTestId("protokoll-altbestand");
  await expect(dauerhaft).toContainText(TITEL);
  for (const datei of DATEIEN) await expect(dauerhaft).toContainText(datei);
  await expect(hinweis(page)).toHaveCount(0);
  if (process.env.LVA_SHOTS) {
    await dauerhaft.scrollIntoViewIfNeeded();
    await page.screenshot({ path: `${process.env.LVA_SHOTS}/altbestand.png` });
  }
});

test("Alte Protokolle: ohne alte Dateien kein Hinweis", async ({ page }) => {
  await start(page, []);
  await geheZu(page, "Einstellungen");
  await page.getByRole("tab", { name: "Allgemein", exact: true }).click();
  await expect(page.getByText("Log-Verzeichnis")).toBeVisible();
  await expect(page.getByTestId("protokoll-altbestand")).toHaveCount(0);
  await expect(hinweis(page)).toHaveCount(0);
});

test("Alte Protokolle: ein nicht lesbarer Ordner wird gemeldet, nicht verschwiegen", async ({
  page,
}) => {
  await start(page, [], false);
  await expect(hinweis(page)).toContainText(
    "Nicht jeder Protokollordner war lesbar",
  );
  await geheZu(page, "Einstellungen");
  await page.getByRole("tab", { name: "Allgemein", exact: true }).click();
  await expect(page.getByTestId("protokoll-altbestand")).toContainText(
    "Nicht jeder Protokollordner war lesbar",
  );
});
