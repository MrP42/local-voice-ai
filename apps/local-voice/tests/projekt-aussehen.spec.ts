import { test, expect, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import {
  installProjekteKontextMock,
  installProjekteMock,
} from "./projekteMock";
import { raumOeffnen, chatSeitenleiste } from "./projektRaumHelfer";
import { installLiveMock } from "./recLiveMock";

// lva#1418: Symbol und Farbe je Projekt, in Start, Gespräche und Vorlesen gleich.
// Nur synthetische Daten. Bilder für die Sichtprüfung mit LV_1418_SHOTS=<Ordner>.

const dir = process.env.LV_1418_SHOTS ?? "";
const THEMA = process.env.LV_1418_THEMA ?? "light";

const bild = async (page: Page, name: string) => {
  if (!dir) return;
  mkdirSync(dir, { recursive: true });
  await page.waitForTimeout(300);
  await page.screenshot({ path: join(dir, `${name}.png`) });
};

/**
 * Kern nach dem Vertrag aus #1418: `projekt_aussehen_setzen` merkt sich die
 * Schlüssel und liefert sie mit Projekten und Ordnern aus. `__aussehenFehler`
 * lässt das Speichern scheitern.
 */
async function oeffnen(
  page: Page,
  mock: (page: Page) => Promise<void> = installProjekteMock,
) {
  await installLiveMock(page);
  await mock(page);
  await page.addInitScript((thema) => {
    const w = window as any;
    w.__settings.theme = thema;
    w.__aussehen = JSON.parse(sessionStorage.getItem("aussehen") ?? "{}");
    w.__aussehenAufrufe = [];
    w.__projektListen = 0;
    const innen = w.__TAURI_INTERNALS__.invoke;
    const dazu = (p: any, id: string | null) => ({
      ...p,
      symbol: w.__aussehen[id ?? ""]?.symbol ?? null,
      farbe: w.__aussehen[id ?? ""]?.farbe ?? null,
    });
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any) => {
      if (cmd === "projekt_aussehen_setzen") {
        w.__aussehenAufrufe.push(args);
        const f = w.__aussehenFehler;
        if (f && !f.startsWith("projekte.aussehen.sicherung")) throw f;
        w.__aussehen[args.id] = { symbol: args.symbol, farbe: args.farbe };
        sessionStorage.setItem("aussehen", JSON.stringify(w.__aussehen));
        if (f) throw f;
        return null;
      }
      const r = await innen(cmd, args);
      if (cmd === "projekte_liste") {
        w.__projektListen++;
        return r.map((p: any) => dazu(p, p.id));
      }
      if (cmd === "meeting_folders_list")
        return r.map((f: any) => dazu(f, f.projekt_id));
      return r;
    };
  }, THEMA);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
}

const gehe = (page: Page, name: string) =>
  page
    .getByRole("navigation")
    .getByRole("button", { name, exact: true })
    .click();

const startZeile = (page: Page, id: string) =>
  page.locator(`[data-testid="projekt-zeile"][data-projekt="${id}"]`);
const dialog = (page: Page) => page.getByTestId("aussehen-dialog");
const waehle = (page: Page, gruppe: string, wert: string) =>
  page.getByTestId(gruppe).locator(`[data-wert="${wert}"]`).click();
const farbeVon = (page: Page, schluessel: string) =>
  page.evaluate((k) => {
    const e = document.createElement("i");
    e.style.color = `var(--projekt-farbe-${k})`;
    document.body.append(e);
    const c = getComputedStyle(e).color;
    e.remove();
    return c;
  }, schluessel);

test("Im Projektraum gewählt, in Start, Gespräche und Vorlesen gleich, auch nach Neustart", async ({
  page,
}) => {
  await oeffnen(page);
  await raumOeffnen(page, "Kunde Stadtwerke");
  const listen = await page.evaluate(() => (window as any).__projektListen);
  await page.getByTestId("projekt-raum-aussehen").click();
  await expect(dialog(page)).toContainText("Kunde Stadtwerke");
  await waehle(page, "aussehen-symbole", "energie");
  await waehle(page, "aussehen-farben", "orange");
  await bild(page, "dialog");
  await page.getByTestId("aussehen-speichern").click();
  await expect(dialog(page)).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__aussehenAufrufe)).toEqual([
    { id: "sp2", symbol: "energie", farbe: "orange" },
  ]);
  // Kein Neuladen der Projektliste nach dem Speichern (Auflage aus #1418).
  expect(await page.evaluate(() => (window as any).__projektListen)).toBe(
    listen,
  );

  const orange = await farbeVon(page, "orange");
  const pruefe = async () => {
    await gehe(page, "Start");
    await chatSeitenleiste(page);
    const start = startZeile(page, "sp2").getByTestId("project-color");
    await expect(start).toHaveClass(/lucide-zap/);
    await expect(start).toHaveCSS("color", orange);
    await bild(page, "start");
    await gehe(page, "Gespräche");
    const gespraech = page
      .getByTestId("project-row")
      .filter({ hasText: "Kunde Stadtwerke" })
      .filter({ visible: true })
      .getByTestId("project-color");
    await expect(gespraech).toHaveClass(/lucide-zap/);
    await expect(gespraech).toHaveCSS("color", orange);
    await bild(page, "gespraeche");
    await gehe(page, "Vorlesen");
    const vorlesen = page
      .locator('[data-folder="projekt:sp2"]')
      .getByTestId("project-color");
    await expect(vorlesen).toHaveClass(/lucide-zap/);
    await expect(vorlesen).toHaveCSS("color", orange);
    await bild(page, "vorlesen");
  };
  await pruefe();
  await page.reload();
  await pruefe();
});

test("Aus dem Menü jedes Moduls erreichbar; Standard setzt zurück", async ({
  page,
}) => {
  await oeffnen(page);
  await chatSeitenleiste(page);
  const punkt = page.getByRole("menuitem", { name: "Symbol und Farbe …" });
  await startZeile(page, "sp1").click({ button: "right" });
  await punkt.click();
  await waehle(page, "aussehen-symbole", "haus");
  await page.getByTestId("aussehen-speichern").click();
  await expect(
    startZeile(page, "sp1").getByTestId("project-color"),
  ).toHaveClass(/lucide-house/);

  await gehe(page, "Gespräche");
  const zeile = page
    .getByTestId("project-row")
    .filter({ hasText: "Geschäftlich" })
    .filter({ visible: true });
  await zeile.click({ button: "right" });
  await punkt.click();
  await expect(
    page.getByTestId("aussehen-symbole").getByRole("radio", { name: "Haus" }),
  ).toBeChecked();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);

  await gehe(page, "Vorlesen");
  const ordner = page.locator('[data-folder="projekt:sp1"]');
  await ordner.click({ button: "right" });
  await punkt.click();
  await waehle(page, "aussehen-symbole", "standard");
  await page.getByTestId("aussehen-speichern").click();
  await expect(ordner.getByTestId("project-color")).toHaveClass(
    /lucide-folder/,
  );
  expect(
    await page.evaluate(() => (window as any).__aussehenAufrufe.at(-1)),
  ).toEqual({ id: "sp1", symbol: null, farbe: null });
});

test("Tastatur: ein Tabstopp je Gruppe, Pfeile wählen", async ({ page }) => {
  await oeffnen(page);
  await raumOeffnen(page, "Privat");
  const knopf = page.getByTestId("projekt-raum-aussehen");
  await knopf.focus();
  await page.keyboard.press("Enter");
  const symbole = page.getByTestId("aussehen-symbole");
  await symbole.getByRole("radio", { checked: true }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(symbole.getByRole("radio", { name: "Koffer" })).toBeChecked();
  await expect(symbole.getByRole("radio", { name: "Koffer" })).toBeFocused();
  await page.keyboard.press("Tab");
  const farben = page.getByTestId("aussehen-farben");
  await expect(
    farben.getByRole("radio", { name: "Automatisch" }),
  ).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(farben.getByRole("radio", { name: "Grau" })).toBeChecked();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(knopf).toBeFocused();
  expect(
    await page.evaluate(() => (window as any).__aussehenAufrufe),
  ).toHaveLength(0);
});

test("Fehler bleibt im Dialog stehen; fehlende Sicherungskopie gilt als gespeichert", async ({
  page,
}) => {
  await oeffnen(page);
  await raumOeffnen(page, "Privat");
  const symbol = page
    .getByTestId("projekt-raum-aussehen")
    .getByTestId("project-color");
  await page.getByTestId("projekt-raum-aussehen").click();
  await waehle(page, "aussehen-symbole", "stern");
  await page.evaluate(() => {
    (window as any).__aussehenFehler =
      "projekte.aussehen.unlesbar: Roher Kerntext";
  });
  await page.getByTestId("aussehen-speichern").click();
  await expect(dialog(page).getByRole("alert")).toContainText(
    "Die Datei mit Symbolen und Farben ist nicht lesbar.",
  );
  await expect(symbol).toHaveClass(/lucide-folder/);
  await page.evaluate(() => {
    (window as any).__aussehenFehler =
      "projekte.aussehen.sicherung: Roher Kerntext";
  });
  await page.getByTestId("aussehen-speichern").click();
  await expect(dialog(page)).toHaveCount(0);
  await expect(symbol).toHaveClass(/lucide-star/);
  await expect(page.getByText("nur die Sicherungskopie fehlt")).toBeVisible();
});

test("Unbekannte Schlüssel zeigen den Standard, das Ereignis des Kerns wirkt sofort", async ({
  page,
}) => {
  await page.addInitScript(() => {
    if (!sessionStorage.getItem("aussehen"))
      sessionStorage.setItem(
        "aussehen",
        JSON.stringify({ sp1: { symbol: "constructor", farbe: "neon" } }),
      );
  });
  await oeffnen(page);
  await chatSeitenleiste(page);
  const symbol = startZeile(page, "sp1").getByTestId("project-color");
  await expect(symbol).toHaveClass(/lucide-folder/);
  const auto = await symbol.evaluate((e) => getComputedStyle(e).color);
  expect(auto).not.toBe("rgba(0, 0, 0, 0)");
  await page.evaluate(() =>
    (window as any).__emit("projekt-aussehen-geaendert", {
      id: "sp1",
      symbol: "buch",
      farbe: "rot",
    }),
  );
  await expect(symbol).toHaveClass(/lucide-book-open/);
  await expect(symbol).toHaveCSS("color", await farbeVon(page, "rot"));
});

test("Schmal: Dialog passt ohne waagerechten Rollbalken, Ziele 44 px", async ({
  page,
}) => {
  await oeffnen(page, installProjekteKontextMock);
  await page.setViewportSize({ width: 390, height: 844 });
  await chatSeitenleiste(page);
  await page.getByTestId("projekt-zeile").first().click();
  await page.getByTestId("projekt-raum-aussehen").click();
  for (const knopf of await dialog(page).getByRole("radio").all()) {
    const b = (await knopf.boundingBox())!;
    expect(b.width).toBeGreaterThanOrEqual(44);
    expect(b.height).toBeGreaterThanOrEqual(44);
    expect(b.x + b.width).toBeLessThanOrEqual(390);
  }
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= window.innerWidth,
    ),
  ).toBe(true);
  await bild(page, "dialog-390");
});
