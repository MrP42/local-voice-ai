import { test, expect, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";

// Projektordner auf der Seite „Dateien“ (Paket A1, Oberfläche). Der Kern liefert das Feld `projekt` noch
// nicht; die Attrappe nimmt die vereinbarte Schnittstelle vorweg. Nur synthetische Daten.
// Aufnahmen nur mit LV_SHOT_DIR.
const SHOT_DIR = process.env.LV_SHOT_DIR;

type Theme = "light" | "dark";

const ki = { zustand: "aus", von: null, von_name: null, vorgabe: true };
const ordner = (
  id: string,
  name: string,
  eltern: string | null,
  dateien: number,
  extra: Record<string, unknown> = {},
) => ({
  id,
  name,
  eltern,
  wiederhergestellt: false,
  datenklasse: "erbt",
  klasse: "internal",
  nur_geraet: false,
  nur_geraet_wirksam: false,
  zielordner_ki: false,
  ki,
  dateien,
  verknuepft: false,
  ...extra,
});
const fest = { nur_geraet: true, nur_geraet_wirksam: true };
const datei = (id: string, name: string, ord: string, typ: string) => ({
  id,
  name,
  ordner: ord,
  typ,
  groesse: 48_200,
  geaendert: 1_793_000_000_000,
  fassungen: 1,
  konflikt: false,
  klasse: "personal",
  ki,
  nur_geraet: true,
  text: "ok",
  text_code: null,
});

const SICHT = {
  lage: null,
  freigabe_unklar: null,
  ordner: [
    ordner("o_bruecke", "Brücke Nord", null, 2, {
      ...fest,
      klasse: "personal",
      datenklasse: "personal",
      projekt: {
        id: "p1",
        titel: "Brücke Nord",
        archiviert: false,
        revision: "r1",
      },
    }),
    ordner("o_plaene", "Pläne", "o_bruecke", 0, {
      nur_geraet_wirksam: true,
      klasse: "personal",
    }),
    ordner("o_wissen", "Wissensportal", null, 0, {
      ...fest,
      projekt: {
        id: "p2",
        titel: "Wissensportal",
        archiviert: false,
        revision: "r1",
      },
    }),
    ordner("o_alt", "Umzug 2025", null, 0, {
      ...fest,
      projekt: {
        id: "p3",
        titel: "Umzug 2025",
        archiviert: true,
        revision: "r1",
      },
    }),
    ordner("o_allg", "Allgemein", null, 1),
  ],
  dateien: [
    datei("d1", "Statikgutachten.pdf", "o_bruecke", "pdf"),
    datei("d2", "Protokoll Baustelle.docx", "o_bruecke", "docx"),
    { ...datei("d3", "Notizen.md", "o_allg", "md"), klasse: "internal" },
  ],
  papierkorb: [],
  gefunden: [],
  belegt: 144_600,
};

async function offne(
  page: Page,
  breite: number,
  theme: Theme,
  streng = true,
  extra: Record<string, unknown> = {},
) {
  if (streng)
    page.on("pageerror", (e) => {
      throw e;
    });
  await page.addInitScript(
    ({ sicht, theme }) => {
      let nr = 0;
      const w = window as any;
      w.__calls = [];
      window.localStorage.setItem("lva.ui.section", "ablage");
      w.__TAURI_OS_PLUGIN_INTERNALS__ = {
        platform: "windows",
        os_type: "windows",
        family: "windows",
        arch: "x86_64",
        version: "10.0.26200",
        eol: "\r\n",
      };
      w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
      w.__TAURI_INTERNALS__ = {
        metadata: {
          currentWindow: { label: "main" },
          currentWebview: { label: "main" },
        },
        transformCallback: (fn: unknown) => {
          nr += 1;
          w[`_${nr}`] = fn;
          return nr;
        },
        unregisterCallback: () => {},
        convertFileSrc: (p: string) => `asset://${p}`,
        invoke: async (cmd: string, args?: any) => {
          w.__calls.push([cmd, args]);
          if (cmd === "get_app_settings" || cmd === "get_default_settings")
            return {
              onboarding_completed: true,
              app_language: "de",
              theme,
              show_whats_new_on_update: false,
              debug_mode: false,
              selected_model: "",
              bindings: {},
              post_process_providers: [],
              post_process_prompts: [],
              custom_words: [],
              post_process_models: {},
              post_process_api_keys: {},
              push_to_talk: true,
              tts_engine: "piper",
            };
          if (cmd === "plugin:os|locale") return "de-DE";
          if (cmd === "plugin:app|version") return "0.31.0";
          if (cmd.includes("permission")) return true;
          if (cmd === "ablage_stand") return JSON.parse(JSON.stringify(sicht));
          if (cmd === "ablage_sync_stand")
            return { verbunden: false, eintraege: [], kontingent_voll: false };
          if (cmd === "ablage_ordner_umbenennen") {
            const o: any = sicht.ordner.find((x) => x.id === args.id);
            o.name = args.name;
            if (o.projekt) o.projekt.titel = args.name;
            return null;
          }
          if (/^(list|get)_|_(list|liste)$/.test(cmd)) return [];
          return null;
        },
      };
    },
    { sicht: { ...SICHT, ...extra }, theme },
  );
  await page.setViewportSize({
    width: breite,
    height: breite < 1024 ? 844 : 900,
  });
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
  await expect(page.getByTestId("ablage-seite")).toBeVisible();
}

async function waehle(page: Page, id: string) {
  const knopf = page.getByTestId("ablage-ordner-waehlen");
  if (await knopf.isVisible()) {
    await knopf.click();
    await page.getByRole("dialog").getByTestId(`ablage-ordner-${id}`).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
  } else await page.getByTestId(`ablage-ordner-${id}`).click();
}

async function bild(page: Page, name: string, breite: number, theme: Theme) {
  expect(
    await page.evaluate(() => document.documentElement.scrollWidth),
  ).toBeLessThanOrEqual(breite);
  if (!SHOT_DIR) return;
  mkdirSync(SHOT_DIR, { recursive: true });
  await page.screenshot({
    path: join(SHOT_DIR, `${name}-${breite}-${theme}.png`),
    animations: "disabled",
  });
}

for (const breite of [390, 1440])
  for (const theme of ["light", "dark"] as const)
    test(`${breite} px ${theme}: Projektordner mit Schutz und Rückweg ins Projekt`, async ({
      page,
    }) => {
      await offne(page, breite, theme);
      // Start im eigenen Ordner, nicht in einem Projekt.
      await expect(page.getByTestId("ablage-projektzeile")).toHaveCount(0);
      await waehle(page, "o_bruecke");
      const zeile = page.getByTestId("ablage-projektzeile");
      await expect(zeile).toContainText("Ordner des Projekts");
      await expect(zeile).toContainText("Schutz: Personenbezogen");
      const knopf = page.getByTestId("ablage-projekt-oeffnen");
      expect((await knopf.boundingBox())!.height).toBeGreaterThanOrEqual(
        breite < 1024 ? 44 : 32,
      );
      await expect(page.getByTestId("ablage-ordner-papierkorb")).toHaveCount(0);
      await bild(page, "projektordner", breite, theme);
      if (breite < 1024) {
        await page.getByTestId("ablage-ordner-waehlen").click();
        await expect(
          page.getByRole("dialog").getByTestId("ablage-projekte"),
        ).toBeVisible();
        await bild(page, "projektordner-baum", breite, theme);
      }
    });

test("Baum: Projekte, Archiv zugeklappt, eigene Ordner getrennt", async ({
  page,
}) => {
  await offne(page, 1440, "light");
  const projekte = page.getByTestId("ablage-projekte");
  await expect(projekte.getByTestId("ablage-ordner-o_bruecke")).toBeVisible();
  await expect(projekte.getByTestId("ablage-ordner-o_allg")).toHaveCount(0);
  await expect(page.getByTestId("ablage-ordner-o_alt")).toBeHidden();
  await page.getByText("Archivierte Projekte").click();
  await page.getByTestId("ablage-ordner-o_alt").click();
  await expect(page.getByTestId("ablage-projektzeile")).toContainText(
    "Ordner eines archivierten Projekts",
  );
  await expect(page.getByTestId("ablage-projekt-oeffnen")).toHaveCount(0);
  // Auch der offene Zweig lässt sich schließen.
  await page.getByText("Archivierte Projekte").click();
  await expect(page.getByTestId("ablage-ordner-o_alt")).toBeHidden();
});

test("Umbenennen benennt das Projekt um, Unterordner bleiben gewöhnlich", async ({
  page,
}) => {
  await offne(page, 1440, "light");
  await waehle(page, "o_bruecke");
  await page.getByTestId("ablage-ordner-umbenennen").click();
  const dlg = page.getByRole("dialog");
  await expect(dlg).toContainText("Projekt umbenennen");
  await expect(dlg).toContainText("Der Ordner bekommt denselben Namen.");
  await bild(page, "projekt-umbenennen", 1440, "light");
  await page.getByTestId("ablage-name-feld").fill("Brücke Süd");
  await dlg.getByRole("button", { name: "Speichern" }).click();
  await expect(page.getByTestId("ablage-ordner-o_bruecke")).toContainText(
    "Brücke Süd",
  );
  expect(
    await page.evaluate(
      () =>
        (window as any).__calls.find(
          (c: any) => c[0] === "ablage_ordner_umbenennen",
        )[1],
    ),
  ).toEqual({ id: "o_bruecke", name: "Brücke Süd", revision: "r1" });
  await waehle(page, "o_plaene");
  await expect(page.getByTestId("ablage-projektzeile")).toHaveCount(0);
  await expect(page.getByTestId("ablage-ordner-papierkorb")).toBeVisible();
});

test("Einstellungen: „Nur auf diesem Gerät“ ist fest an", async ({ page }) => {
  await offne(page, 1440, "light");
  await waehle(page, "o_wissen");
  await page.getByTestId("ablage-ordner-einstellungen").click();
  const dlg = page.getByRole("dialog");
  await expect(dlg).toContainText(
    "Projektordner bleiben vorerst auf diesem Gerät.",
  );
  const schalter = dlg.getByRole("switch", { name: /Nur auf diesem/ });
  await expect(schalter).toBeChecked();
  await expect(schalter).toBeDisabled();
  await bild(page, "projekt-einstellungen", 1440, "light");
});

test("„Projekt öffnen“ führt in den Projektraum", async ({ page }) => {
  // Die Zielseite (Chat) ist hier nicht nachgebaut; geprüft wird nur der Sprung.
  await offne(page, 1440, "light", false);
  await waehle(page, "o_bruecke");
  await page.evaluate(() =>
    window.addEventListener("lv-navigate", (e) => {
      (window as any).__ziel = (e as CustomEvent).detail;
    }),
  );
  await page.getByTestId("ablage-projekt-oeffnen").click();
  expect(await page.evaluate(() => (window as any).__ziel)).toEqual({
    section: "projekte",
    projektId: "p1",
  });
  await expect(page.getByTestId("ablage-seite")).toHaveCount(0);
});

test("Unklare Zuordnung: Hinweis statt stiller Lücke", async ({ page }) => {
  await offne(page, 1440, "light", true, { projektordner_unklar: true });
  await expect(page.getByTestId("ablage-projektordner-unklar")).toContainText(
    "Die Zuordnung der Projektordner ist unklar.",
  );
});
