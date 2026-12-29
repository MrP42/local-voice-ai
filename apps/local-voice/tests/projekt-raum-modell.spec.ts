import { test, expect, type Page } from "@playwright/test";
import { installLiveMock } from "./recLiveMock";
import {
  installGespraechMock,
  installProjekteKontextMock,
} from "./projekteMock";
import { raumOeffnen } from "./projektRaumHelfer";

// lva#1242 X3: Modell je Raum. Vorauswahl, Wechsel (gespeichert am Projekt), nicht zulässig
// (sichtbarer Hinweis, nie still ersetzt), nicht mehr vorhanden (gesperrt, lokales Modell vorschlagen).

test.use({ timezoneId: "Europe/Berlin", locale: "de-DE" });

const setup = async (page: Page) => {
  await installLiveMock(page);
  await installProjekteKontextMock(page);
  await installGespraechMock(page);
  await page.addInitScript(() => {
    const w = window as any;
    w.__settings.llm_connections = [
      { id: "c1", kind: "openai", enabled: true, label: "OpenAI" },
      { id: "c2", kind: "claude_cli", enabled: true, label: "Claude-Abo" },
      { id: "c3", kind: "local", enabled: true, label: "Lokal" },
    ];
    w.__settings.llm_models = [
      {
        id: "m-terra",
        connection_id: "c1",
        remote_id: "gpt-6.1-terra",
        label: "GPT-6.1-Terra",
        enabled: true,
        context_limit: 128000,
      },
      {
        id: "m-sonnet",
        connection_id: "c2",
        remote_id: "sonnet",
        label: "Claude Sonnet",
        enabled: true,
      },
      {
        id: "m-gemma",
        connection_id: "c3",
        remote_id: "gemma-4-e2b",
        label: "Gemma 4 E2B",
        enabled: true,
      },
    ];
    w.__settings.llm_active_model_id = "m-terra";
  });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
};

// Wortlaut aus lva#1242 (Entscheid zu Frage b).
const GESPERRT =
  "Das gewählte Modell ist nicht verfügbar oder für diesen Raum nicht zulässig. Bitte wählen Sie ein lokales Modell. Es wurde nichts gesendet.";

const picker = (page: Page) => page.getByTestId("model-picker");
const hinweis = (page: Page) => page.getByTestId("raum-modell-hinweis");
const option = (page: Page, id: string) =>
  page.locator(`[data-testid="model-option"][data-model="${id}"]`);

const aufrufe = (page: Page, cmd: string) =>
  page.evaluate(
    (c) =>
      (window as any).__calls
        .filter((x: any) => x.cmd === c)
        .map((x: any) => x.args),
    cmd,
  );

const speichere = (page: Page, projekt: string, wahl: object) =>
  page.evaluate(
    ([p, w]) => ((window as any).__kontext.raumModell[p as string] = w),
    [projekt, wahl],
  );

const klasse = (page: Page, k: string) =>
  page.evaluate((v) => ((window as any).__kontext.modellKlasse = v), k);

test.describe("Modell je Raum (lva#1242 X3)", () => {
  test("Das gespeicherte Modell ist im Raum und im Projektgespräch vorausgewählt", async ({
    page,
  }) => {
    await setup(page);
    await speichere(page, "p-fin", {
      modell: "m-sonnet",
      effort: null,
      remote: "sonnet",
      label: "Claude Sonnet",
    });
    await expect(picker(page)).toContainText("GPT-6.1-Terra");
    await raumOeffnen(page, "Finanzwissen");
    await expect(picker(page)).toHaveAttribute("data-raum", "p-fin");
    await expect(picker(page)).toContainText("Claude Sonnet");
    await picker(page).click();
    await expect(option(page, "m-sonnet")).toHaveAttribute(
      "aria-checked",
      "true",
    );
    await expect(page.getByTestId("model-standard")).toHaveAttribute(
      "aria-checked",
      "false",
    );
    await page.keyboard.press("Escape");
    await expect(hinweis(page)).toHaveCount(0);

    await page.getByTestId("projekt-raum-eingabe").fill("Frage zum Haushalt");
    await page.getByTestId("projekt-raum-eingabe").press("Enter");
    await expect(page.getByTestId("projekt-chip")).toBeVisible();
    await expect(picker(page)).toHaveAttribute("data-raum", "p-fin");
    await expect(picker(page)).toContainText("Claude Sonnet");

    // Außerhalb des Projekts gilt wieder der Standard der App; er wurde nie überschrieben.
    await page.getByRole("button", { name: "Neues Gespräch" }).first().click();
    await expect(picker(page)).not.toHaveAttribute("data-raum", /.+/);
    await expect(picker(page)).toContainText("GPT-6.1-Terra");
    expect(await aufrufe(page, "llm_set_function_model")).toEqual([]);
    expect(await aufrufe(page, "projekt_modell_setzen")).toEqual([]);
  });

  test("Ein Wechsel im Raum wird am Projekt gespeichert, nicht in den App-Einstellungen", async ({
    page,
  }) => {
    await setup(page);
    await raumOeffnen(page, "Finanzwissen");
    await picker(page).click();
    await option(page, "m-gemma").click();
    await page.keyboard.press("Escape");
    await expect(picker(page)).toContainText("Gemma 4 E2B");
    expect(await aufrufe(page, "projekt_modell_setzen")).toEqual([
      { id: "p-fin", modell: "m-gemma", effort: null },
    ]);

    await raumOeffnen(page, "KI-Strategie LRA");
    await expect(picker(page)).toContainText("GPT-6.1-Terra");
    await raumOeffnen(page, "Finanzwissen");
    await expect(picker(page)).toContainText("Gemma 4 E2B");

    await picker(page).click();
    await page.getByTestId("model-standard").click();
    await page.keyboard.press("Escape");
    await expect(picker(page)).toContainText("GPT-6.1-Terra");
    expect((await aufrufe(page, "projekt_modell_setzen")).at(-1)).toEqual({
      id: "p-fin",
      modell: null,
      effort: null,
    });
    expect(await aufrufe(page, "llm_set_function_model")).toEqual([]);
  });

  test("Nicht zulässig: Hinweis mit Wahl eines zulässigen Modells, nichts wird still ersetzt", async ({
    page,
  }) => {
    await setup(page);
    await klasse(page, "PERSONAL");
    await raumOeffnen(page, "Finanzwissen");
    await expect(hinweis(page)).toHaveAttribute("data-lage", "unzulaessig");
    await expect(hinweis(page)).toContainText(
      "Modell für diesen Raum nicht zulässig",
    );
    await expect(hinweis(page)).toContainText("GPT-6.1-Terra");
    await expect(picker(page)).toContainText("GPT-6.1-Terra");
    await expect(page.getByTestId("model-picker-warnung")).toBeVisible();
    await picker(page).click();
    await expect(option(page, "m-terra")).toHaveAttribute(
      "aria-disabled",
      "true",
    );
    await expect(option(page, "m-sonnet")).toContainText("nicht zulässig");
    await expect(option(page, "m-gemma")).not.toHaveAttribute(
      "aria-disabled",
      "true",
    );
    await page.keyboard.press("Escape");
    expect(await aufrufe(page, "projekt_modell_setzen")).toEqual([]);

    const vorschlaege = page.getByTestId("raum-modell-waehlen");
    await expect(vorschlaege).toHaveCount(1);
    await expect(vorschlaege).toHaveText("Gemma 4 E2B verwenden");
    await vorschlaege.click();
    await expect(hinweis(page)).toHaveCount(0);
    await expect(picker(page)).toContainText("Gemma 4 E2B");
    expect(await aufrufe(page, "projekt_modell_setzen")).toEqual([
      { id: "p-fin", modell: "m-gemma", effort: null },
    ]);
  });

  test("Ohne Raumwahl wird ein Cloud-Modell erst bestätigt, ein lokales nicht", async ({
    page,
  }) => {
    await setup(page);
    await raumOeffnen(page, "Finanzwissen");
    await expect(hinweis(page)).toHaveAttribute("data-lage", "bestaetigen");
    await expect(hinweis(page)).toContainText(
      "GPT-6.1-Terra (OpenAI, Cloud). Bis du es für dieses Gespräch erlaubst oder als Modell des Raums festlegst, wird nichts gesendet.",
    );
    await expect(page.getByTestId("raum-modell-waehlen")).toHaveText([
      "Gemma 4 E2B verwenden",
    ]);
    expect(await aufrufe(page, "projekt_modell_setzen")).toEqual([]);
    // Codex 1336: Erlauben gilt nur für dieses Gespräch und speichert keine Raumwahl.
    await expect(page.getByTestId("raum-modell-erlauben")).toHaveText(
      "Für dieses Gespräch erlauben",
    );
    await expect(page.getByTestId("raum-modell-festlegen")).toHaveText(
      "Als Modell des Raums festlegen…",
    );
    await page.getByTestId("raum-modell-erlauben").click();
    await expect(hinweis(page)).toHaveCount(0);
    expect(await aufrufe(page, "projekt_modell_erlauben")).toEqual([
      { id: "p-fin", gespraech: null, zweck: "chat", modell: "m-terra" },
    ]);
    expect(await aufrufe(page, "projekt_modell_setzen")).toEqual([]);

    // Ein lokaler Standard braucht keine Bestätigung.
    await page.evaluate(() => {
      const w = window as any;
      w.__settings.llm_active_model_id = "m-gemma";
    });
    await raumOeffnen(page, "KI-Strategie LRA");
    await expect(picker(page)).toContainText("Gemma 4 E2B");
    await expect(hinweis(page)).toHaveCount(0);
  });

  test("Im Gespräch gilt Erlauben für dieses Gespräch; scheitert es, wird nichts gespeichert (Codex 1336)", async ({
    page,
  }) => {
    await setup(page);
    await raumOeffnen(page, "Finanzwissen");
    // Ein lokales Modell beginnt das Gespräch, danach gilt wieder der Cloud-Standard.
    await page.getByTestId("raum-modell-waehlen").click();
    await page.getByTestId("projekt-raum-eingabe").fill("Frage");
    await page.getByTestId("projekt-raum-eingabe").press("Enter");
    await expect(page.getByTestId("projekt-chip")).toBeVisible();
    await page.evaluate(() => {
      const k = (window as any).__kontext;
      delete k.raumModell["p-fin"];
      k.erlaubenFehler = new Error(
        "projekt.ungueltig: Das Projekt ist nicht verfügbar.",
      );
      window.dispatchEvent(
        new CustomEvent("lva:projekte", { detail: { art: "projekte" } }),
      );
    });
    const leiste = page.getByTestId("projekt-leiste");
    await expect(leiste.getByTestId("raum-modell-hinweis")).toHaveAttribute(
      "data-lage",
      "bestaetigen",
    );
    await leiste.getByTestId("raum-modell-erlauben").click();
    await expect(leiste.getByTestId("raum-modell-fehler")).toBeVisible();
    await expect(leiste.getByTestId("raum-modell-hinweis")).toBeVisible();
    await page.evaluate(() => {
      delete (window as any).__kontext.erlaubenFehler;
    });
    await leiste.getByTestId("raum-modell-erlauben").click();
    await expect(leiste.getByTestId("raum-modell-hinweis")).toHaveCount(0);
    const erlaubt = await aufrufe(page, "projekt_modell_erlauben");
    expect(erlaubt).toHaveLength(2);
    expect(erlaubt[1].gespraech).toMatch(/^conv_/);
    expect(erlaubt[1]).toMatchObject({
      id: "p-fin",
      zweck: "chat",
      modell: "m-terra",
    });
    // Die Raumwahl schrieb nur das lokale Modell vom Anfang, sonst nichts.
    expect(await aufrufe(page, "projekt_modell_setzen")).toEqual([
      { id: "p-fin", modell: "m-gemma", effort: null },
    ]);
  });

  test("Als Modell des Raums festlegen: nur in den Projekt-Einstellungen, mit eigenem Knopf (Codex 1336)", async ({
    page,
  }) => {
    await setup(page);
    await raumOeffnen(page, "Finanzwissen");
    await page.getByTestId("raum-modell-festlegen").click();
    const dialog = page.getByTestId("raum-einstellungen");
    const gruppe = dialog.getByTestId("raum-einstellungen-modell");
    await expect(gruppe).toBeVisible();
    await expect(gruppe.locator("[tabindex='-1']")).toBeFocused();
    const option = (id: string) =>
      gruppe.locator(
        `[data-testid="raum-einstellungen-modell-option"][data-modell="${id}"]`,
      );
    await expect(option("").getByRole("radio")).toBeChecked();
    await expect(
      dialog.getByTestId("raum-einstellungen-modell-festlegen"),
    ).toBeDisabled();
    await option("m-terra").click();
    expect(await aufrufe(page, "projekt_modell_setzen")).toEqual([]);
    await dialog.getByTestId("raum-einstellungen-modell-festlegen").click();
    await expect(
      dialog.getByTestId("raum-einstellungen-modell-erledigt"),
    ).toHaveText("Festgelegt.");
    expect(await aufrufe(page, "projekt_modell_setzen")).toEqual([
      { id: "p-fin", modell: "m-terra", effort: null },
    ]);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await expect(hinweis(page)).toHaveCount(0);
    // Höhere Schutzklasse: Cloud-Modelle stehen gesperrt mit Grund da.
    await klasse(page, "PERSONAL");
    await page.evaluate(() =>
      window.dispatchEvent(
        new CustomEvent("lva:projekte", { detail: { art: "projekte" } }),
      ),
    );
    await page.getByTestId("projekt-raum-einstellungen").click();
    await expect(option("m-sonnet").getByRole("radio")).toBeDisabled();
    await expect(option("m-sonnet")).toContainText("nicht zulässig");
    await expect(option("m-gemma").getByRole("radio")).toBeEnabled();
  });

  test("390 px: der Modellname in der Kopfzeile bleibt lesbar", async ({
    page,
  }) => {
    await setup(page);
    await page.setViewportSize({ width: 390, height: 844 });
    await raumOeffnen(page, "Finanzwissen");
    await expect(hinweis(page)).toHaveAttribute("data-lage", "bestaetigen");
    const name = picker(page).locator("span.truncate");
    await expect(name).toHaveText("GPT-6.1-Terra");
    const fehlt = await name.evaluate((e) => e.scrollWidth - e.clientWidth);
    expect(fehlt).toBeLessThanOrEqual(0);
  });

  test("Nicht zulässig steht auch im Projektgespräch", async ({ page }) => {
    await setup(page);
    await raumOeffnen(page, "Finanzwissen");
    await page.getByTestId("raum-modell-erlauben").click();
    await page.getByTestId("projekt-raum-eingabe").fill("Frage");
    await page.getByTestId("projekt-raum-eingabe").press("Enter");
    await expect(page.getByTestId("projekt-chip")).toBeVisible();
    await expect(hinweis(page)).toHaveCount(0);
    // Die Klasse des Raums steigt (z. B. durch einen Abgleich): Der nächste Stand zeigt es.
    await klasse(page, "PERSONAL");
    await page.evaluate(() =>
      window.dispatchEvent(
        new CustomEvent("lva:projekte", { detail: { art: "projekte" } }),
      ),
    );
    await expect(page.getByTestId("projekt-leiste")).toContainText(
      "Modell für diesen Raum nicht zulässig",
    );
  });

  test("Modell nicht mehr vorhanden: gesperrt, der Standard tritt nicht an seine Stelle", async ({
    page,
  }) => {
    await setup(page);
    await speichere(page, "p-fin", {
      modell: "m-weg",
      effort: null,
      remote: "claude-opus-4-8",
      label: "Claude Opus 4.8",
    });
    await raumOeffnen(page, "Finanzwissen");
    await expect(hinweis(page)).toHaveAttribute("data-lage", "fehlt");
    await expect(hinweis(page)).toContainText("Modell nicht mehr vorhanden");
    await expect(hinweis(page)).toContainText("Claude Opus 4.8");
    await expect(hinweis(page)).toContainText(GESPERRT);
    await expect(picker(page)).toContainText("Modell wählen");
    await expect(picker(page)).not.toContainText("GPT-6.1-Terra");
    // Vorgeschlagen wird nur ein lokales Modell, gewählt wird nichts von selbst.
    await expect(page.getByTestId("raum-modell-waehlen")).toHaveText([
      "Gemma 4 E2B verwenden",
    ]);
    expect(await aufrufe(page, "projekt_modell_setzen")).toEqual([]);

    await page.getByTestId("raum-modell-standard").click();
    // Der Standard ist ein Cloud-Modell: Er will noch bestätigt werden.
    await expect(hinweis(page)).toHaveAttribute("data-lage", "bestaetigen");
    expect(await aufrufe(page, "projekt_modell_setzen")).toEqual([
      { id: "p-fin", modell: null, effort: null },
    ]);
    await expect(picker(page)).toContainText("GPT-6.1-Terra");
    await expect(page.getByTestId("projekt-eintrag")).toHaveCount(9);
    expect(await aufrufe(page, "llm_set_function_model")).toEqual([]);
  });

  test("Nicht lesbare Wahl: Hinweis; neue Wahl hebt ihn auf", async ({
    page,
  }) => {
    await setup(page);
    await page.evaluate(
      () => ((window as any).__kontext.modellUnlesbar = true),
    );
    await raumOeffnen(page, "Finanzwissen");
    await expect(hinweis(page)).toHaveAttribute("data-lage", "unlesbar");
    await expect(picker(page)).toContainText("Modell wählen");
    await page.getByTestId("raum-modell-standard").click();
    await expect(hinweis(page)).toHaveAttribute("data-lage", "bestaetigen");
    await expect(picker(page)).toContainText("GPT-6.1-Terra");
  });

  test("Speichern scheitert: Meldung, der bisherige Stand bleibt", async ({
    page,
  }) => {
    await setup(page);
    await page.evaluate(
      () =>
        ((window as any).__kontext.modellSchreibFehler =
          "projekte.storage: Die Modellwahl ließ sich nicht speichern."),
    );
    await raumOeffnen(page, "Finanzwissen");
    await picker(page).click();
    await option(page, "m-gemma").click();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("raum-modell-fehler")).toBeVisible();
    await expect(picker(page)).toContainText("GPT-6.1-Terra");
  });
});
