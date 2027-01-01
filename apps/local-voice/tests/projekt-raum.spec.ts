import { test, expect, type Page } from "@playwright/test";
import * as fs from "node:fs";
import * as path from "node:path";
import { installLiveMock } from "./recLiveMock";
import {
  installGespraechMock,
  installProjekteKontextMock,
} from "./projekteMock";
import { chatSeitenleiste, raumOeffnen } from "./projektRaumHelfer";

// lva#826: Projekte als Räume im Chat (Start). Seitenleiste „Projekte“ über dem Verlauf, Projektraum
// mit Frage, Gesprächen und Quellen; der Menüpunkt „Projekte“ entfällt.

test.use({ timezoneId: "Europe/Berlin", locale: "de-DE" });

const SHOT_DIR = path.resolve(
  process.cwd(),
  "docs/vorschau/projekt-raeume/umsetzung",
);

const jetzt = new Date("2026-11-25T09:00:00+01:00").getTime();
const iso = (minuten: number) =>
  new Date(jetzt - minuten * 60000).toISOString();

const setup = async (page: Page, width = 1440, height = 900, dark = false) => {
  await page.addInitScript(
    ([a, b, c, d]) => {
      (window as any).__seedConvs = [
        {
          id: "conv_a",
          title: "Haushalt 2027 grob planen",
          updated_at: a,
          last_text: "Die Rücklage reicht für drei Jahre.",
          scope: { project_id: "p-fin" },
        },
        {
          id: "conv_b",
          title: "Kennzahlen Kämmerei",
          updated_at: b,
          last_text: "Liquidität 1. Grades liegt bei 1,4.",
          scope: { project_id: "p-fin" },
        },
        {
          id: "conv_c",
          title: "Wetter am Wochenende",
          updated_at: c,
          last_text: "",
          scope: null,
        },
        {
          id: "conv_d",
          title: "Use Cases priorisieren",
          updated_at: d,
          last_text: "",
          scope: { project_id: "p-ki" },
        },
      ];
    },
    [iso(30), iso(60 * 26), iso(10), iso(60 * 50)],
  );
  await installLiveMock(page);
  await installProjekteKontextMock(page);
  await installGespraechMock(page);
  if (dark)
    await page.addInitScript(() => {
      (window as any).__settings.theme = "dark";
    });
  await page.setViewportSize({ width, height });
  await page.goto("/");
};

/** Schmal liegt die Seitenleiste des Chats in einer Schublade. */
const seitenleiste = async (page: Page) => {
  // Das Symbol „Gesprächsverlauf“ steht nur da, solange die Spalte zu ist (schmal: Schublade).
  await expect(page.getByTestId("chat-input")).toBeVisible();
  const auf = page.locator(
    'button[aria-label="Gesprächsverlauf"][aria-expanded="false"]',
  );
  if ((await auf.count()) > 0) await auf.first().click();
  await expect(page.getByTestId("projekt-zeile").first()).toBeVisible();
};

const raum = (page: Page) => page.getByTestId("projekt-raum");

const aufnehmen = async (page: Page, name: string) => {
  fs.mkdirSync(SHOT_DIR, { recursive: true });
  await page.addStyleTag({
    content:
      "*,*::before,*::after{transition:none!important;animation:none!important}",
  });
  await page.waitForTimeout(300);
  await page.screenshot({ path: path.join(SHOT_DIR, `${name}.png`) });
};

test.describe("Projekte als Räume im Chat", () => {
  test("Menüpunkt Projekte entfällt, Projekte stehen im Chat", async ({
    page,
  }) => {
    await setup(page);
    await expect(
      page.getByRole("button", { name: "Projekte", exact: true }),
    ).toHaveCount(0);
    await seitenleiste(page);
    const zeilen = page.getByTestId("projekt-zeile");
    await expect(zeilen).toHaveCount(4);
    await expect(zeilen.first()).toContainText("Finanzwissen");
    await expect(zeilen.first().getByTestId("projekt-zahl")).toHaveText("9");
    // Projektgespräche stehen nicht im allgemeinen Verlauf.
    await expect(page.getByText("Wetter am Wochenende")).toBeVisible();
    await expect(page.getByText("Kennzahlen Kämmerei")).toHaveCount(0);
    // Aufklappen zeigt die Gespräche des Projekts.
    await page
      .getByRole("button", { name: "Gespräche von Finanzwissen zeigen" })
      .click();
    await expect(page.getByTestId("projekt-raum-gespraech")).toHaveCount(2);
  });

  test("Projektraum: Kopf, Gespräche, Quellen; erste Frage beginnt das Gespräch im Projekt", async ({
    page,
  }) => {
    await setup(page);
    await seitenleiste(page);
    await page.getByTestId("projekt-zeile").first().click();
    await expect(raum(page)).toBeVisible();
    await expect(page.getByTestId("projekt-raum-titel")).toHaveText(
      "Finanzwissen",
    );
    await expect(page.getByTestId("projekt-raum-eintrag")).toHaveCount(2);
    await expect(page.getByTestId("projekte-bereich")).toBeVisible();
    await expect(page.getByTestId("projekt-eintrag")).toHaveCount(9);
    // Genau ein h1 auf der Seite, keins im Raum.
    await expect(page.locator("h1")).toHaveCount(1);
    await expect(raum(page).locator("h1")).toHaveCount(0);

    await page
      .getByTestId("projekt-raum-eingabe")
      .fill("Wie hoch ist die Rücklage?");
    await page.getByTestId("projekt-raum-eingabe").press("Enter");
    await expect(raum(page)).toHaveCount(0);
    await expect(page.getByTestId("projekt-chip")).toBeVisible();
    const angelegt = await page.evaluate(() =>
      (window as any).__calls.filter(
        (c: any) => c.cmd === "conversation_create",
      ),
    );
    expect(angelegt.at(-1).args.projectId).toBe("p-fin");
    await expect
      .poll(() =>
        page.evaluate(() =>
          (window as any).__calls.some((c: any) => c.cmd === "voice_call_chat"),
        ),
      )
      .toBe(true);
  });

  // Composer, Geschichte und Wiederholung stehen in voice-call.spec.ts unter demselben Namen.
  test("sendText_alle_vier_aufrufer_mit_umbenannten_stimmen_und_wiederholung: Projektfrage", async ({
    page,
  }) => {
    await setup(page);
    await seitenleiste(page);
    await page.getByTestId("projekt-zeile").first().click();
    await page
      .getByTestId("projekt-raum-eingabe")
      .fill("Wie hoch ist die Rücklage?");
    await page.getByTestId("projekt-raum-eingabe").press("Enter");
    const chats = () =>
      page.evaluate(() =>
        (window as any).__calls
          .filter((c: any) => c.cmd === "voice_call_chat")
          .map((c: any) => c.args),
      );
    await expect.poll(async () => (await chats()).length).toBe(1);
    const [chat] = await chats();
    // Sie geht den Projektweg und beansprucht nicht, frei Getipptes zu sein.
    expect(chat.conversationId).toBeTruthy();
    expect(chat.expectedStand).toBeTruthy();
    expect(JSON.stringify(chat.messages)).toContain("Rücklage");
    expect(chat.messages.some((m: any) => m.selbst)).toBe(false);
  });

  test("Chip im Projektgespräch öffnet den Raum, Schließen kehrt zum Chat zurück", async ({
    page,
  }) => {
    await setup(page);
    await seitenleiste(page);
    await page
      .getByRole("button", { name: "Gespräche von Finanzwissen zeigen" })
      .click();
    await page.getByTestId("projekt-raum-gespraech").first().click();
    await expect(page.getByTestId("projekt-chip")).toBeVisible();
    await page.getByTestId("projekt-chip").click();
    await expect(raum(page)).toBeVisible();
    await page.getByTestId("projekt-raum-schliessen").click();
    await expect(raum(page)).toHaveCount(0);
    await expect(page.getByTestId("projekt-chip")).toBeVisible();
  });

  test("Neues Projekt aus der Seitenleiste öffnet seinen Raum", async ({
    page,
  }) => {
    await setup(page);
    await seitenleiste(page);
    await page.getByTestId("projekt-neu").click();
    await page.getByRole("textbox", { name: "Name" }).fill("Bauamt");
    await page.getByTestId("projekt-anlegen").click();
    await expect(
      page.evaluate(() =>
        (window as any).__calls.some((c: any) => c.cmd === "projekt_anlegen"),
      ),
    ).resolves.toBe(true);
  });

  test("Entwurf bleibt im Raum: nach Wechsel zu B ist das Feld leer, gesendet wird in B", async ({
    page,
  }) => {
    await setup(page);
    await raumOeffnen(page, "Finanzwissen");
    await page.getByTestId("projekt-raum-eingabe").fill("Frage für A");
    await raumOeffnen(page, "KI-Strategie LRA");
    await expect(page.getByTestId("projekt-raum-titel")).toHaveText(
      "KI-Strategie LRA",
    );
    await expect(page.getByTestId("projekt-raum-eingabe")).toHaveValue("");
    await page.getByTestId("projekt-raum-eingabe").fill("Frage für B");
    await page.getByTestId("projekt-raum-eingabe").press("Enter");
    await expect(page.getByTestId("projekt-chip")).toBeVisible();
    const angelegt = await page.evaluate(() =>
      (window as any).__calls.filter(
        (c: any) => c.cmd === "conversation_create",
      ),
    );
    expect(angelegt.map((c: any) => c.args.projectId)).toEqual(["p-ki"]);
  });

  test("Überholt: Neues Gespräch während der ersten Frage legt nichts im Projekt an", async ({
    page,
  }) => {
    await setup(page);
    await raumOeffnen(page, "Finanzwissen");
    await page.evaluate(() => {
      const w = window as any;
      w.__uebersichtHalt = new Promise<void>((r) => (w.__weiter = r));
    });
    await page.getByTestId("projekt-raum-eingabe").fill("Späte Frage");
    await page.getByTestId("projekt-raum-eingabe").press("Enter");
    await page.getByRole("button", { name: "Neues Gespräch" }).first().click();
    await expect(page.getByTestId("projekt-raum")).toHaveCount(0);
    await page.evaluate(() => (window as any).__weiter());
    await page.waitForTimeout(500);
    const calls = await page.evaluate(() =>
      (window as any).__calls.map((c: any) => c.cmd),
    );
    expect(calls).not.toContain("conversation_create");
    expect(calls).not.toContain("voice_call_chat");
  });

  test("Überholt: Seite verlassen, während die Übersicht lädt, legt nichts an", async ({
    page,
  }) => {
    await setup(page);
    await raumOeffnen(page, "Finanzwissen");
    await page.evaluate(() => {
      const w = window as any;
      w.__uebersichtHalt = new Promise<void>((r) => (w.__weiter = r));
    });
    await page.getByTestId("projekt-raum-eingabe").fill("Späte Frage");
    await page.getByTestId("projekt-raum-eingabe").press("Enter");
    await page.getByRole("button", { name: "Gespräche", exact: true }).click();
    await page.evaluate(() => (window as any).__weiter());
    await page.waitForTimeout(500);
    const calls = await page.evaluate(() =>
      (window as any).__calls.map((c: any) => c.cmd),
    );
    expect(calls).not.toContain("conversation_create");
    expect(calls).not.toContain("voice_call_chat");
  });

  test("Überholt: Raum B öffnen, während das Gespräch in A angelegt wird", async ({
    page,
  }) => {
    await setup(page);
    await raumOeffnen(page, "Finanzwissen");
    await page.evaluate(() => {
      const w = window as any;
      w.__createHalt = new Promise<void>((r) => (w.__weiter = r));
    });
    await page.getByTestId("projekt-raum-eingabe").fill("Frage für A");
    await page.getByTestId("projekt-raum-eingabe").press("Enter");
    await expect
      .poll(() =>
        page.evaluate(() =>
          (window as any).__calls.some(
            (c: any) => c.cmd === "conversation_create",
          ),
        ),
      )
      .toBe(true);
    await raumOeffnen(page, "KI-Strategie LRA");
    await page.getByTestId("projekt-raum-eingabe").fill("Entwurf für B");
    await page.evaluate(() => (window as any).__weiter());
    await page.waitForTimeout(500);
    // B bleibt offen mit seinem Entwurf; A wird nicht gesendet und das leere A-Gespräch gelöscht.
    await expect(page.getByTestId("projekt-raum-titel")).toHaveText(
      "KI-Strategie LRA",
    );
    await expect(page.getByTestId("projekt-raum-eingabe")).toHaveValue(
      "Entwurf für B",
    );
    const calls = await page.evaluate(() => (window as any).__calls);
    expect(calls.map((c: any) => c.cmd)).not.toContain("voice_call_chat");
    expect(
      calls.filter((c: any) => c.cmd === "conversation_delete"),
    ).toHaveLength(1);
  });

  test("Überholt: Seite verlassen und zurückkehren, während die Übersicht lädt, sendet nichts", async ({
    page,
  }) => {
    await setup(page);
    await raumOeffnen(page, "Finanzwissen");
    await page.evaluate(() => {
      const w = window as any;
      w.__uebersichtHalt = new Promise<void>((r) => (w.__weiter = r));
    });
    await page.getByTestId("projekt-raum-eingabe").fill("Späte Frage");
    await page.getByTestId("projekt-raum-eingabe").press("Enter");
    await page.getByRole("button", { name: "Gespräche", exact: true }).click();
    await page.getByRole("button", { name: "Start", exact: true }).click();
    await expect(page.getByTestId("projekt-raum")).toBeVisible();
    await page.evaluate(() => (window as any).__weiter());
    await page.waitForTimeout(500);
    const calls = await page.evaluate(() =>
      (window as any).__calls.map((c: any) => c.cmd),
    );
    expect(calls).not.toContain("conversation_create");
    expect(calls).not.toContain("voice_call_chat");
  });

  test("Die erste Frage wartet nicht auf die Verlaufsliste; ein danach geöffneter Raum sendet nichts nach", async ({
    page,
  }) => {
    await setup(page);
    await raumOeffnen(page, "Finanzwissen");
    await page.evaluate(() => {
      const w = window as any;
      w.__listHalt = new Promise<void>((r) => (w.__weiter = r));
    });
    await page.getByTestId("projekt-raum-eingabe").fill("Frage für A");
    await page.getByTestId("projekt-raum-eingabe").press("Enter");
    // Gesendet wird, solange die Liste noch hängt, genau einmal in das neue Gespräch von A.
    await expect
      .poll(() =>
        page.evaluate(
          () =>
            (window as any).__calls.filter(
              (c: any) => c.cmd === "voice_call_chat",
            ).length,
        ),
      )
      .toBe(1);
    await raumOeffnen(page, "KI-Strategie LRA");
    await page.getByTestId("projekt-raum-eingabe").fill("Entwurf für B");
    await page.evaluate(() => (window as any).__weiter());
    await page.waitForTimeout(500);
    await expect(page.getByTestId("projekt-raum-eingabe")).toHaveValue(
      "Entwurf für B",
    );
    const calls = await page.evaluate(() => (window as any).__calls);
    expect(calls.filter((c: any) => c.cmd === "voice_call_chat")).toHaveLength(
      1,
    );
    expect(
      calls
        .filter((c: any) => c.cmd === "conversation_create")
        .map((c: any) => c.args.projectId),
    ).toEqual(["p-fin"]);
  });

  test("Anlegen scheitert: Meldung im Raum, die Frage geht nirgendwo hin", async ({
    page,
  }) => {
    await setup(page);
    await raumOeffnen(page, "Finanzwissen");
    await page.evaluate(() => {
      (window as any).__createFehler = "Das Projekt ist archiviert.";
    });
    await page.getByTestId("projekt-raum-eingabe").fill("Frage");
    await page.getByTestId("projekt-raum-eingabe").press("Enter");
    await expect(
      page.getByTestId("projekt-raum").getByRole("alert"),
    ).toBeVisible();
    await expect(page.getByTestId("projekt-raum-eingabe")).toHaveValue("Frage");
    const calls = await page.evaluate(() =>
      (window as any).__calls.map((c: any) => c.cmd),
    );
    expect(calls).not.toContain("voice_call_chat");
  });

  for (const [wann, halt, fehler] of [
    ["während die Übersicht lädt", "__uebersichtHalt", false],
    ["während das Gespräch angelegt wird", "__createHalt", false],
    ["und die Übersicht scheitert", "__uebersichtHalt", true],
  ] as const)
    test(`App-Ende nach der ersten Frage, ${wann}: sie steht genau einmal im Projekt, ohne Antwort (lva#1367)`, async ({
      page,
    }) => {
      await setup(page);
      await raumOeffnen(page, "Finanzwissen");
      await page.evaluate((halt) => {
        const w = window as any;
        // Die Attrappe merkt sich keine gesendeten Ereignisse.
        const tauri = w.__TAURI_INTERNALS__;
        const invoke = tauri.invoke;
        tauri.invoke = (cmd: string, args: any, ...rest: any[]) => {
          if (cmd === "plugin:event|emit") w.__calls.push({ cmd, args });
          return invoke(cmd, args, ...rest);
        };
        w[halt] = new Promise<void>((gut, schlecht) => {
          w.__weiter = gut;
          w.__scheitern = schlecht;
        });
      }, halt);
      await page.getByTestId("projekt-raum-eingabe").fill("Letzte Frage");
      await page.getByTestId("projekt-raum-eingabe").press("Enter");
      const calls = () => page.evaluate(() => (window as any).__calls as any[]);
      const befehl =
        halt === "__createHalt"
          ? "conversation_create"
          : "projekt_kontext_uebersicht";
      await expect
        .poll(async () => (await calls()).some((c) => c.cmd === befehl))
        .toBe(true);
      const antworten = async () =>
        (await calls())
          .filter((c) => c.args?.event === "app-quit-ready")
          .map((c) => c.args.payload);
      await page.evaluate(() =>
        (window as any).__emit("app-quit-requested", 1),
      );
      await page.waitForTimeout(300);
      expect(await antworten()).toEqual([]);
      await page.evaluate((fehler) => {
        const w = window as any;
        if (fehler) w.__scheitern(new Error("db"));
        else w.__weiter();
      }, fehler);
      await expect.poll(antworten).toEqual([{ nummer: 1, gesichert: true }]);
      const alle = await calls();
      const von = (cmd: string) => alle.filter((c) => c.cmd === cmd);
      expect(
        von("conversation_append_entry").map((c) => c.args.entry.text),
      ).toEqual(["Letzte Frage"]);
      expect(von("conversation_create").map((c) => c.args.projectId)).toEqual([
        "p-fin",
      ]);
      expect(von("voice_call_chat")).toEqual([]);
    });

  test("Altes Sprungziel mit Projekt öffnet den Raum genau dieses Projekts", async ({
    page,
  }) => {
    await setup(page);
    await chatSeitenleiste(page);
    await page.evaluate(() =>
      window.dispatchEvent(
        new CustomEvent("lv-navigate", {
          detail: { section: "projekte", projektId: "p-post" },
        }),
      ),
    );
    await expect(page.getByTestId("projekt-raum-titel")).toHaveText(
      "Digitaler Posteingang",
    );
  });

  test("Raum-Einstellungen: Name und Anweisungen speichern, zu lange Anweisungen sperren (lva#1242)", async ({
    page,
  }) => {
    await setup(page);
    await seitenleiste(page);
    await page.getByTestId("projekt-zeile").first().click();
    await page.getByTestId("projekt-raum-einstellungen").click();
    const dlg = page.getByTestId("raum-einstellungen");
    await expect(dlg).toBeVisible();
    await expect(page.getByTestId("raum-einstellungen-name")).toHaveValue(
      "Finanzwissen",
    );
    await expect(page.getByTestId("raum-einstellungen-klasse")).toContainText(
      "Schutzklasse",
    );
    const feld = page.getByTestId("raum-einstellungen-anweisungen");
    await feld.fill("x".repeat(4001));
    await expect(page.getByTestId("raum-einstellungen-zeichen")).toHaveText(
      "4001 von 4000 Zeichen",
    );
    await expect(
      page.getByTestId("raum-einstellungen-speichern"),
    ).toBeDisabled();
    await feld.fill("Antworte knapp und nenne die Quelle.");
    await page.getByTestId("raum-einstellungen-name").fill("Finanzwissen 2027");
    await page.getByTestId("raum-einstellungen-speichern").click();
    await expect(dlg).toHaveCount(0);
    await expect(page.getByTestId("projekt-raum-titel")).toHaveText(
      "Finanzwissen 2027",
    );
    const aufruf = await page.evaluate(() =>
      (window as any).__calls.find(
        (c: any) => c.cmd === "projekt_einstellungen",
      ),
    );
    expect(aufruf.args).toMatchObject({
      id: "p-fin",
      titel: "Finanzwissen 2027",
      anweisungen: "Antworte knapp und nenne die Quelle.",
      web: false,
      revision: "1",
    });
    // Die Web-Freigabe reist im selben Schreibvorgang mit, nie als zweiter Aufruf.
    expect(
      await page.evaluate(() =>
        (window as any).__calls.some(
          (c: any) => c.cmd === "projekt_web_freigabe",
        ),
      ),
    ).toBe(false);
    // Erneut geöffnet zeigt der Dialog den gespeicherten Stand.
    await page.getByTestId("projekt-raum-einstellungen").click();
    await expect(feld).toHaveValue("Antworte knapp und nenne die Quelle.");
  });

  test("Raum-Einstellungen: unbestätigte Anweisungen werden als nicht wirksam gezeigt", async ({
    page,
  }) => {
    await setup(page);
    await page.evaluate(() => {
      const p = (window as any).__kontext.projekte.find(
        (x: any) => x.id === "p-fin",
      );
      p.instructions = "Aus einem Import.";
      p.bestaetigt = false;
    });
    await seitenleiste(page);
    await page.getByTestId("projekt-zeile").first().click();
    await page.getByTestId("projekt-raum-einstellungen").click();
    await expect(
      page.getByTestId("raum-einstellungen-unbestaetigt"),
    ).toBeVisible();
    await page.getByTestId("raum-einstellungen-speichern").click();
    await page.getByTestId("projekt-raum-einstellungen").click();
    await expect(
      page.getByTestId("raum-einstellungen-unbestaetigt"),
    ).toHaveCount(0);
  });

  test("Raum-Einstellungen: Teilerfolg bleibt sichtbar und erneutes Speichern bestätigt (lva#1242)", async ({
    page,
  }) => {
    await setup(page);
    await page.evaluate(() => ((window as any).__bestaetigungScheitert = 1));
    await seitenleiste(page);
    await page.getByTestId("projekt-zeile").first().click();
    await page.getByTestId("projekt-raum-einstellungen").click();
    await page
      .getByTestId("raum-einstellungen-anweisungen")
      .fill("Antworte knapp.");
    await page.getByTestId("raum-einstellungen-speichern").click();
    const dlg = page.getByTestId("raum-einstellungen");
    await expect(page.getByRole("alert")).toContainText(
      "Bestätigung auf diesem Gerät aber nicht",
    );
    await expect(dlg).toBeVisible();
    await page.getByTestId("raum-einstellungen-speichern").click();
    await expect(dlg).toHaveCount(0);
    const staende = await page.evaluate(() =>
      (window as any).__calls
        .filter((c: any) => c.cmd === "projekt_einstellungen")
        .map((c: any) => c.args.revision),
    );
    expect(staende).toEqual(["1", "2"]);
  });

  test("Raum-Einstellungen: geänderter Stand wird gemeldet, nichts überschrieben", async ({
    page,
  }) => {
    await setup(page);
    await seitenleiste(page);
    await page.getByTestId("projekt-zeile").first().click();
    await page.getByTestId("projekt-raum-einstellungen").click();
    // Inzwischen ändert jemand das Projekt.
    await page.evaluate(() => {
      const p = (window as any).__kontext.projekte.find(
        (x: any) => x.id === "p-fin",
      );
      p.rev = 5;
    });
    await page.getByTestId("raum-einstellungen-name").fill("Anders");
    await page.getByTestId("raum-einstellungen-speichern").click();
    await expect(page.getByRole("alert")).toContainText("zwischenzeitlich");
    await expect(page.getByTestId("raum-einstellungen")).toBeVisible();
  });

  for (const [w, h] of [
    [1440, 900],
    [390, 844],
  ] as const)
    for (const dark of [false, true])
      test(`Vorschau ${w} ${dark ? "dunkel" : "hell"}`, async ({ page }) => {
        const art = dark ? "dunkel" : "hell";
        await setup(page, w, h, dark);
        await seitenleiste(page);
        await page
          .getByRole("button", { name: "Gespräche von Finanzwissen zeigen" })
          .click();
        await aufnehmen(page, `1-seitenleiste-${w}-${art}`);
        await page.getByTestId("projekt-zeile").first().click();
        await expect(raum(page)).toBeVisible();
        await aufnehmen(page, `2-raum-${w}-${art}`);
        await page.getByTestId("projekt-raum-einstellungen").click();
        await page
          .getByTestId("raum-einstellungen-anweisungen")
          .fill("Antworte knapp, in einfacher Sprache, und nenne die Quelle.");
        await aufnehmen(page, `3-einstellungen-${w}-${art}`);
      });
});
