import { test, expect, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import {
  installProjekteKontextMock,
  installProjekteMock,
} from "./projekteMock";
import { raumOeffnen, chatSeitenleiste } from "./projektRaumHelfer";
import { installLiveMock } from "./recLiveMock";
import { pickMeeting } from "./recLayoutMock";
import { ABGLEICH_TAKT_MS, PROJEKT_FARBEN } from "../src/lib/projektAussehen";
import {
  AKZENTE,
  EINGEBAUTE_DESIGNS,
  WAI,
} from "../src/erscheinungsbild/designs";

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
    w.__abgleiche = 0;
    w.__abgemeldet = 0;
    w.__anmeldung = sessionStorage.getItem("anmeldung");
    w.__leseFehler = sessionStorage.getItem("leseFehler");
    // „listeAlt“: Listen tragen einen veralteten Stand, das Ereignis ging verloren.
    const alt = sessionStorage.getItem("listeAlt");
    const dazu = (p: any, id: string | null) => ({
      ...p,
      ...(alt && { symbol: null, farbe: null }),
      ...(!alt && merkmale(id)),
    });
    const merkmale = (id: string | null) => ({
      symbol: w.__aussehen[id ?? ""]?.symbol ?? null,
      farbe: w.__aussehen[id ?? ""]?.farbe ?? null,
    });
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any) => {
      if (
        cmd === "plugin:event|listen" &&
        args.event === "projekt-aussehen-geaendert"
      ) {
        if (w.__anmeldung === "nein") throw "Anmeldung abgelehnt";
        await w.__anmeldung;
      }
      if (
        cmd === "plugin:event|unlisten" &&
        args.event === "projekt-aussehen-geaendert"
      )
        w.__abgemeldet++;
      if (cmd === "projekte_aussehen_lesen") {
        w.__abgleiche++;
        const einmal = w.__leseFehlerEinmal;
        w.__leseFehlerEinmal = null;
        if (einmal || w.__leseFehler) throw einmal || w.__leseFehler;
        const stand = structuredClone(w.__aussehen);
        await w.__aussehenLesenWartet;
        return stand;
      }
      if (cmd === "projekt_aussehen_setzen") {
        w.__aussehenAufrufe.push(args);
        const f = w.__aussehenFehler;
        if (f && !f.startsWith("projekte.aussehen.sicherung")) throw f;
        w.__aussehen[args.id] = { symbol: args.symbol, farbe: args.farbe };
        sessionStorage.setItem("aussehen", JSON.stringify(w.__aussehen));
        // Wie der Kern: erst das Ereignis, dann die Antwort (auch bei Teilerfolg).
        if (!w.__aussehenStumm)
          w.__emit("projekt-aussehen-geaendert", { ...args });
        // Fremdes Speichern, das vor unserer Antwort eintrifft.
        const danach = w.__aussehenDanach;
        if (danach) {
          w.__aussehen[danach.id] = danach;
          w.__emit("projekt-aussehen-geaendert", danach);
        }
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
  await waehle(page, "aussehen-symbole", ":standard");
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

test("Zwei Fenster: die eigene Antwort überschreibt keinen neueren Stand", async ({
  page,
}) => {
  await oeffnen(page);
  await raumOeffnen(page, "Privat");
  const knopf = page.getByTestId("projekt-raum-aussehen");
  const symbol = knopf.getByTestId("project-color");
  for (const fehler of [null, "projekte.aussehen.sicherung: Roher Kerntext"]) {
    await page.evaluate((f) => {
      const w = window as any;
      w.__aussehenFehler = f;
      w.__aussehenDanach = { id: "sp3", symbol: "haus", farbe: "blau" };
    }, fehler);
    await knopf.click();
    await waehle(page, "aussehen-symbole", "stern");
    await page.getByTestId("aussehen-speichern").click();
    await expect(dialog(page)).toHaveCount(0);
    await expect(symbol).toHaveClass(/lucide-house/);
    await expect(symbol).toHaveCSS("color", await farbeVon(page, "blau"));
  }
});

const abgleiche = (page: Page) =>
  page.evaluate(() => (window as any).__abgleiche as number);
const kernHat = (page: Page, symbol: string | null) =>
  page.evaluate((symbol) => {
    (window as any).__aussehen.sp3 = { symbol, farbe: null };
  }, symbol);
const sendeEreignis = (page: Page, symbol: string) =>
  page.evaluate(
    (symbol) =>
      (window as any).__emit("projekt-aussehen-geaendert", {
        id: "sp3",
        symbol,
        farbe: null,
      }),
    symbol,
  );

test("Verlorenes Ereignis nach dem Speichern wird nachgelesen, ein neueres hat Vorrang", async ({
  page,
}) => {
  await oeffnen(page);
  await raumOeffnen(page, "Privat");
  const knopf = page.getByTestId("projekt-raum-aussehen");
  const symbol = knopf.getByTestId("project-color");
  await page.evaluate(() => void ((window as any).__aussehenStumm = true));
  await knopf.click();
  await waehle(page, "aussehen-symbole", "stern");
  await page.getByTestId("aussehen-speichern").click();
  await expect(symbol).toHaveClass(/lucide-star/);

  // Ein Ereignis während des Lesens gilt vor dem gelesenen Stand.
  await page.evaluate(() => {
    const w = window as any;
    w.__aussehenLesenWartet = new Promise((f) => (w.__lesenFertig = f));
  });
  const vorher = await abgleiche(page);
  await knopf.click();
  await waehle(page, "aussehen-symbole", "rakete");
  await page.getByTestId("aussehen-speichern").click();
  await expect.poll(() => abgleiche(page)).toBe(vorher + 1);
  await sendeEreignis(page, "haus");
  await page.evaluate(async () => {
    (window as any).__lesenFertig();
    await new Promise((f) => setTimeout(f, 50));
  });
  await expect(symbol).toHaveClass(/lucide-house/);
});

test("Änderung vor dem Anmelden auf Ereignisse erscheint trotzdem", async ({
  page,
}) => {
  await page.addInitScript(() => {
    sessionStorage.setItem("listeAlt", "1");
    sessionStorage.setItem(
      "aussehen",
      JSON.stringify({ sp3: { symbol: "stern", farbe: "rot" } }),
    );
  });
  await oeffnen(page);
  await chatSeitenleiste(page);
  const symbol = startZeile(page, "sp3").getByTestId("project-color");
  await expect(symbol).toHaveClass(/lucide-star/);
  await expect(symbol).toHaveCSS("color", await farbeVon(page, "rot"));
});

test("Fokus und ruhiger Takt holen verlorene Ereignisse nach", async ({
  page,
}) => {
  await page.clock.install();
  await oeffnen(page);
  await chatSeitenleiste(page);
  const symbol = startZeile(page, "sp3").getByTestId("project-color");
  await expect(symbol).toHaveClass(/lucide-folder/);

  await kernHat(page, "haus");
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(symbol).toHaveClass(/lucide-house/);

  // Zurück auf den Standard: das Projekt fehlt dann in der Antwort.
  await page.evaluate(() => delete (window as any).__aussehen.sp3);
  const vorher = await abgleiche(page);
  await page.clock.fastForward(ABGLEICH_TAKT_MS);
  await expect(symbol).toHaveClass(/lucide-folder/);
  expect(await abgleiche(page)).toBe(vorher + 1);
});

test("Gleichzeitige Abgleiche werden gebündelt, der letzte liest frisch", async ({
  page,
}) => {
  await oeffnen(page);
  await chatSeitenleiste(page);
  const symbol = startZeile(page, "sp3").getByTestId("project-color");
  await expect.poll(() => abgleiche(page)).toBe(1);
  await page.evaluate(() => {
    const w = window as any;
    w.__aussehenLesenWartet = new Promise((f) => (w.__lesenFertig = f));
    for (let i = 0; i < 5; i++) window.dispatchEvent(new Event("focus"));
  });
  await kernHat(page, "stern");
  await page.evaluate(() => (window as any).__lesenFertig());
  await expect(symbol).toHaveClass(/lucide-star/);
  expect(await abgleiche(page)).toBe(3);

  // Ein vorübergehender Lesefehler lässt den Stand stehen, ohne Meldung.
  await page.evaluate(() => {
    (window as any).__leseFehler = "Zeitüberschreitung";
    window.dispatchEvent(new Event("focus"));
  });
  await expect.poll(() => abgleiche(page)).toBe(4);
  await expect(symbol).toHaveClass(/lucide-star/);
  await expect(page.locator("[data-sonner-toast]")).toHaveCount(0);
});

test("Unlesbare Datei: Standard und eine verständliche Meldung", async ({
  page,
}) => {
  await page.addInitScript(() => {
    sessionStorage.setItem(
      "aussehen",
      JSON.stringify({ sp3: { symbol: "stern", farbe: "rot" } }),
    );
    sessionStorage.setItem(
      "leseFehler",
      "projekte.aussehen.unlesbar: Roher Kerntext",
    );
  });
  await oeffnen(page);
  await chatSeitenleiste(page);
  const meldung = page.locator("[data-sonner-toast]", {
    hasText: "Die Datei mit Symbolen und Farben ist nicht lesbar",
  });
  await expect(meldung).toHaveCount(1);
  await expect(meldung).not.toContainText("Roher Kerntext");
  await expect(
    startZeile(page, "sp3").getByTestId("project-color"),
  ).toHaveClass(/lucide-folder/);
});

test("Meldung zur unlesbaren Datei bleibt, auch wenn der nächste Abgleich sofort gelingt", async ({
  page,
}) => {
  await oeffnen(page);
  await chatSeitenleiste(page);
  await expect.poll(() => abgleiche(page)).toBe(1);
  await kernHat(page, "stern");
  const symbol = startZeile(page, "sp3").getByTestId("project-color");
  // Zwei Wünsche zugleich: der erste Abgleich scheitert, der zweite folgt ohne
  // Pause und gelingt.
  await page.evaluate(() => {
    const w = window as any;
    w.__leseFehlerEinmal = "projekte.aussehen.unlesbar: Roher Kerntext";
    window.dispatchEvent(new Event("focus"));
    window.dispatchEvent(new Event("focus"));
  });
  await expect(symbol).toHaveClass(/lucide-star/);
  await expect(
    page.locator("[data-sonner-toast]", {
      hasText: "Die Datei mit Symbolen und Farben ist nicht lesbar",
    }),
  ).toHaveCount(1);
  expect(await abgleiche(page)).toBe(3);
});

test("Fehler, Erfolg und derselbe Fehler ergeben zwei Meldungen, ein anhaltender nur eine", async ({
  page,
}) => {
  await oeffnen(page);
  await chatSeitenleiste(page);
  await expect.poll(() => abgleiche(page)).toBe(1);
  const meldungen = page.locator("[data-sonner-toast]", {
    hasText: "Die Datei mit Symbolen und Farben ist nicht lesbar",
  });
  const fehler = "projekte.aussehen.unlesbar: Roher Kerntext";
  // Direkt hintereinander, ohne dass die Anzeige dazwischen an die Reihe kommt.
  await page.evaluate(async (f) => {
    const w = window as any;
    const { gleicheAussehenAb } = await import(
      "/src/lib/projektAussehen.ts" as string
    );
    for (const einmal of [f, f, null, f]) {
      w.__leseFehlerEinmal = einmal;
      await gleicheAussehenAb();
    }
  }, fehler);
  // Gleiche Meldungen fasst die App zu einer mit Zähler zusammen (lva#654).
  await expect(meldungen).toHaveText(/\(2×\)/);
  expect(await abgleiche(page)).toBe(5);
});

test("Abgelehnte Anmeldung: Änderung in der Lücke erscheint nach der Neuanmeldung", async ({
  page,
}) => {
  await page.addInitScript(() => sessionStorage.setItem("anmeldung", "nein"));
  await oeffnen(page);
  await chatSeitenleiste(page);
  const symbol = startZeile(page, "sp3").getByTestId("project-color");
  await expect(symbol).toHaveClass(/lucide-folder/);
  const vorher = await abgleiche(page);

  // Ohne Anmeldung kommt das Ereignis nicht an.
  await kernHat(page, "haus");
  await sendeEreignis(page, "haus");
  await expect(symbol).toHaveClass(/lucide-folder/);

  // Der Abgleich durch den Fokus scheitert hier; nur der nach der erfolgreichen
  // Neuanmeldung kann die Änderung bringen.
  await page.evaluate(() => {
    const w = window as any;
    w.__anmeldung = null;
    w.__leseFehlerEinmal = "Zeitüberschreitung";
    window.dispatchEvent(new Event("focus"));
  });
  await expect(symbol).toHaveClass(/lucide-house/);
  expect(await abgleiche(page)).toBe(vorher + 2);
  await sendeEreignis(page, "stern");
  await expect(symbol).toHaveClass(/lucide-star/);
});

test("Verspäteter Erfolg einer alten Anmeldung zählt nicht, die neue gleicht sofort ab", async ({
  page,
}) => {
  await oeffnen(page);
  await chatSeitenleiste(page);
  const symbol = startZeile(page, "sp3").getByTestId("project-color");
  await expect.poll(() => abgleiche(page)).toBe(1);
  const ergebnis = await page.evaluate(async () => {
    const w = window as any;
    const pause = () => new Promise((f) => setTimeout(f, 30));
    const { hoereAufAussehen } = await import(
      "/src/lib/projektAussehen.ts" as string
    );
    // Alte Anmeldung hängt, wird abgemeldet und gelingt erst danach.
    w.__anmeldung = new Promise((f) => (w.__anmeldungFertig = f));
    const alteEnde = hoereAufAussehen();
    alteEnde();
    w.__aussehen.sp3 = { symbol: "haus", farbe: null };
    const abgemeldet = w.__abgemeldet;
    w.__anmeldungFertig();
    await pause();
    const nachAlt = {
      abgleiche: w.__abgleiche,
      abgemeldet: w.__abgemeldet - abgemeldet,
    };
    w.__anmeldung = null;
    hoereAufAussehen();
    await pause();
    return { nachAlt, abgleiche: w.__abgleiche };
  });
  expect(ergebnis).toEqual({
    nachAlt: { abgleiche: 1, abgemeldet: 1 },
    abgleiche: 2,
  });
  // Ohne Fokus oder Takt: die Änderung aus der Lücke ist da.
  await expect(symbol).toHaveClass(/lucide-house/);
});

test("Unbekannte Schlüssel bleiben beim Speichern erhalten und lassen sich zurücksetzen", async ({
  page,
}) => {
  await page.addInitScript(() =>
    sessionStorage.setItem(
      "aussehen",
      JSON.stringify({ sp3: { symbol: "standard", farbe: "neon" } }),
    ),
  );
  await oeffnen(page);
  await raumOeffnen(page, "Privat");
  const letzter = () =>
    page.evaluate(() => (window as any).__aussehenAufrufe.at(-1));
  await page.getByTestId("projekt-raum-aussehen").click();
  for (const gruppe of ["aussehen-symbole", "aussehen-farben"])
    await expect(
      page.getByTestId(gruppe).getByRole("radio", { checked: true }),
    ).toHaveAccessibleName("Unbekannt (aus einer neueren Version)");
  await waehle(page, "aussehen-farben", "rot");
  await page.getByTestId("aussehen-speichern").click();
  await expect(dialog(page)).toHaveCount(0);
  expect(await letzter()).toEqual({
    id: "sp3",
    symbol: "standard",
    farbe: "rot",
  });
  await page.getByTestId("projekt-raum-aussehen").click();
  await waehle(page, "aussehen-symbole", ":standard");
  await page.getByTestId("aussehen-speichern").click();
  await expect(dialog(page)).toHaveCount(0);
  expect(await letzter()).toEqual({ id: "sp3", symbol: null, farbe: "rot" });
});

test("Auch im Kopf der Besprechung und in der eingeklappten Leiste", async ({
  page,
}) => {
  await page.addInitScript(() =>
    sessionStorage.setItem(
      "aussehen",
      JSON.stringify({
        sp1: { symbol: "stern", farbe: "rot" },
        sp2: { symbol: null, farbe: "violett" },
      }),
    ),
  );
  await oeffnen(page);
  await page.evaluate(() => {
    (window as any).__folderMap.m1 = ["f2"];
  });
  await gehe(page, "Gespräche");
  await pickMeeting(page, "m1");
  const kopf = page.getByTestId("project-chip").getByTestId("project-color");
  await expect(kopf).toHaveClass(/lucide-star/);
  await expect(kopf).toHaveCSS("color", await farbeVon(page, "rot"));
  await page.getByTestId("sessions-collapse").click();
  const leiste = page.getByTestId("rail-project");
  await expect(
    leiste.and(page.getByLabel("Geschäftlich")).getByTestId("project-color"),
  ).toHaveClass(/lucide-star/);
  await expect(
    leiste.and(page.getByLabel("Kunde Stadtwerke")).locator("span"),
  ).toHaveCSS("color", await farbeVon(page, "violett"));
});

/** Kontrast nach WCAG; `akzent` liegt mit 20 % auf der Fläche (gewählte Zeile). */
const rgb = (hex: string) =>
  [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
const leuchte = (c: number[]) => {
  const [r, g, b] = c.map((x) => {
    const v = x / 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const kontrast = (a: number[], b: number[]) => {
  const [h, d] = [leuchte(a), leuchte(b)].sort((x, y) => y - x);
  return (h + 0.05) / (d + 0.05);
};

test("Jede Farbe hat ihren Namen und 4,5:1 auch auf der gewählten Zeile", async ({
  page,
}) => {
  await oeffnen(page);
  await raumOeffnen(page, "Privat");
  await page.getByTestId("projekt-raum-aussehen").click();
  for (const name of ["Automatisch", "Blau", "Petrol", "Grün", "Ocker"])
    await expect(
      page.getByTestId("aussehen-farben").getByText(name, { exact: true }),
    ).toBeVisible();
  const akzente = [
    ...AKZENTE.flatMap((a) => (a.basis ? [a.basis] : [])),
    ...EINGEBAUTE_DESIGNS.map((d) => d.marke.hell),
  ];
  const flaechen = ["#F5F5F5", ...Object.values(WAI.flaechen!.hell)];
  for (const schluessel of PROJEKT_FARBEN) {
    const farbe = await page.evaluate((k) => {
      const wurzel = document.documentElement;
      const vorher = wurzel.dataset.theme;
      wurzel.dataset.theme = "light";
      const wert = getComputedStyle(wurzel)
        .getPropertyValue(`--projekt-farbe-${k}`)
        .trim();
      wurzel.dataset.theme = vorher;
      return wert;
    }, schluessel);
    for (const flaeche of flaechen)
      for (const akzent of akzente) {
        const grund = rgb(flaeche).map(
          (x, i) => x * 0.8 + rgb(akzent)[i] * 0.2,
        );
        expect(
          kontrast(rgb(farbe), grund),
          `${schluessel} auf ${flaeche} mit ${akzent}`,
        ).toBeGreaterThanOrEqual(4.5);
      }
  }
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
