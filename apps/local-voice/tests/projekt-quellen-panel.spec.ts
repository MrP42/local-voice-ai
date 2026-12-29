import { test, expect, type Page } from "@playwright/test";
import { installLiveMock } from "./recLiveMock";
import {
  installGespraechMock,
  installProjekteKontextMock,
} from "./projekteMock";
import { chatSeitenleiste } from "./projektRaumHelfer";

// lva#1242 X6 (lva#826 R2): Quellen-Panel im laufenden Projektgespräch und Gespräche aus dem Verlauf in
// ein Projekt ziehen (Tastatur: Kontextmenü „In Projekt verschieben…“).

test.use({ timezoneId: "Europe/Berlin", locale: "de-DE" });

const setup = async (
  page: Page,
  width = 1440,
  height = 900,
  ohneProjekte = false,
  zweites = false,
) => {
  await page.addInitScript((zweites) => {
    const jetzt = new Date().toISOString();
    (window as any).__seedConvs = [
      ...(zweites
        ? [
            {
              id: "conv_projekt_b",
              title: "Rücklagen prüfen",
              updated_at: jetzt,
              scope: { project_id: "p-fin" },
            },
          ]
        : []),
      {
        id: "conv_projekt",
        title: "Haushalt 2027 grob planen",
        updated_at: jetzt,
        scope: { project_id: "p-fin" },
      },
      {
        id: "conv_frei",
        title: "Wetter am Wochenende",
        updated_at: jetzt,
        scope: null,
      },
    ];
  }, zweites);
  await installLiveMock(page);
  await installProjekteKontextMock(page);
  await installGespraechMock(page);
  await page.setViewportSize({ width, height });
  if (ohneProjekte)
    await page.addInitScript(() => {
      (window as any).__kontext.projekte = [];
    });
  await page.goto("/");
  // Den zuletzt ausgelieferten Stand der Auswahl mitschreiben (er geht beim Senden als Erwartung mit).
  await page.evaluate(() => {
    const w = window as any;
    const inner = w.__TAURI_INTERNALS__.invoke;
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any) => {
      const r = await inner(cmd, args);
      if (
        cmd === "projekt_kontext_uebersicht" ||
        cmd === "projekt_kontext_schalten"
      )
        w.__stand = r.stand;
      return r;
    };
  });
};

const aufrufe = (page: Page, cmd: string) =>
  page.evaluate(
    (c) =>
      ((window as any).__calls ?? [])
        .filter((x: any) => x.cmd === c)
        .map((x: any) => x.args),
    cmd,
  );

const projektgespraech = async (page: Page) => {
  await chatSeitenleiste(page);
  await page
    .getByRole("button", { name: "Gespräche von Finanzwissen zeigen" })
    .click();
  await page.getByTestId("projekt-raum-gespraech").first().click();
  await expect(page.getByTestId("projekt-chip")).toBeVisible();
};

const panel = (page: Page) => page.getByTestId("projekt-quellen-panel");
const knopf = (page: Page) => page.getByTestId("projekt-quellen-knopf");

const verlaufZeile = (page: Page, titel: string) =>
  page
    .getByRole("navigation", { name: "Gesprächsverlauf" })
    .getByRole("button", { name: new RegExp(`^${titel}`) });

const projektZeile = (page: Page, titel: string) =>
  page.getByTestId("projekt-zeile").filter({ hasText: titel });

const hoehe = async (page: Page, testId: string) =>
  (await page.getByTestId(testId).boundingBox())?.height ?? 0;

test.describe("Quellen-Panel im Projektgespräch", () => {
  test("Knopf blendet die Quellen neben dem Gespräch ein und wieder aus", async ({
    page,
  }) => {
    await setup(page);
    await projektgespraech(page);
    await expect(panel(page)).toHaveCount(0);
    await expect(knopf(page)).toHaveAttribute("aria-expanded", "false");
    await knopf(page).click();
    await expect(panel(page)).toBeVisible();
    await expect(knopf(page)).toHaveAttribute("aria-expanded", "true");
    // Kein Seitenwechsel: das Gespräch bleibt, keine Startansicht.
    await expect(page.getByTestId("chat-input")).toBeVisible();
    await expect(page.getByTestId("projekt-raum")).toHaveCount(0);
    await expect(panel(page).getByTestId("projekt-eintrag")).toHaveCount(9);
    await expect(panel(page).getByTestId("hinzufuegen")).toBeVisible();
    await expect(page.locator("h1")).toHaveCount(1);
    await expect(page.getByTestId("projekt-quellen-zu")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(panel(page)).toHaveCount(0);
    await expect(knopf(page)).toBeFocused();
    await knopf(page).click();
    await page.getByTestId("projekt-quellen-zu").click();
    await expect(panel(page)).toHaveCount(0);
    await expect(knopf(page)).toBeFocused();
  });

  test("Schalten im Panel: die nächste Frage trägt den gesehenen Stand", async ({
    page,
  }) => {
    await setup(page);
    await projektgespraech(page);
    await knopf(page).click();
    const schalter = panel(page).getByRole("switch").first();
    await expect(schalter).toBeVisible();
    const vorher = await schalter.getAttribute("aria-checked");
    await schalter.click();
    await expect(schalter).not.toHaveAttribute("aria-checked", vorher ?? "");
    await expect
      .poll(() => aufrufe(page, "projekt_kontext_schalten"))
      .toHaveLength(1);
    await page.getByTestId("chat-input").fill("Wie hoch ist die Rücklage?");
    await page.getByTestId("chat-input").press("Enter");
    await expect.poll(() => aufrufe(page, "voice_call_chat")).toHaveLength(1);
    const stand = await page.evaluate(() => (window as any).__stand);
    const [gesendet] = await aufrufe(page, "voice_call_chat");
    expect(stand).toMatch(/^s\d+$/);
    expect(gesendet.expectedStand).toBe(stand);
  });

  test("Wechsel im selben Raum: Panel lädt neu, Senden wartet bis dahin (Codex 1338)", async ({
    page,
  }) => {
    await setup(page, 1440, 900, false, true);
    await projektgespraech(page);
    const gespraech = (titel: string) =>
      page.getByTestId("projekt-raum-gespraech").filter({ hasText: titel });
    await gespraech("Haushalt 2027").click();
    await expect(gespraech("Haushalt 2027")).toHaveAttribute(
      "aria-current",
      "true",
    );
    await knopf(page).click();
    await expect(panel(page).getByTestId("projekt-eintrag")).toHaveCount(9);
    const vorher = (await aufrufe(page, "projekt_kontext_uebersicht")).length;
    await page.evaluate(() => {
      const w = window as any;
      w.__uebersichtHalt = new Promise((r) => (w.__weiter = r));
    });
    const anderes = page
      .getByTestId("projekt-raum-gespraech")
      .filter({ hasText: "Rücklagen prüfen" });
    await anderes.click();
    await expect(page.getByTestId("projekt-chip")).toBeVisible();
    // Das Panel fragt den Stand für dieses Gespräch neu ab.
    await expect
      .poll(
        async () => (await aufrufe(page, "projekt_kontext_uebersicht")).length,
      )
      .toBeGreaterThan(vorher);
    const eingabe = page.getByTestId("chat-input");
    await eingabe.fill("Wie hoch ist die Rücklage?");
    await eingabe.press("Enter");
    await expect(page.getByTestId("composer-sendesperre")).toContainText(
      "Quellen werden für dieses Gespräch geladen",
    );
    await page.waitForTimeout(300);
    expect(await aufrufe(page, "voice_call_chat")).toEqual([]);
    // Der Entwurf bleibt stehen.
    await expect(eingabe).toHaveValue("Wie hoch ist die Rücklage?");
    await page.evaluate(() => {
      const w = window as any;
      w.__uebersichtHalt = null;
      w.__weiter();
    });
    await expect(page.getByTestId("composer-sendesperre")).toHaveCount(0);
    await eingabe.press("Enter");
    await expect.poll(() => aufrufe(page, "voice_call_chat")).toHaveLength(1);
    const stand = await page.evaluate(() => (window as any).__stand);
    const [gesendet] = await aufrufe(page, "voice_call_chat");
    expect(gesendet.expectedStand).toBe(stand);
    // Geschlossenes Panel zeigt keinen Stand und sperrt nichts.
    await page.evaluate(() => {
      const w = window as any;
      w.__uebersichtHalt = new Promise(() => {});
    });
    await page
      .getByTestId("projekt-raum-gespraech")
      .filter({ hasText: "Haushalt 2027" })
      .click();
    await expect(page.getByTestId("composer-sendesperre")).toBeVisible();
    await page.getByTestId("projekt-quellen-zu").click();
    await expect(page.getByTestId("composer-sendesperre")).toHaveCount(0);
  });

  test("Hinzufügen-Dialog im Panel: Esc schließt nur den Dialog", async ({
    page,
  }) => {
    await setup(page);
    await projektgespraech(page);
    await knopf(page).click();
    await panel(page).getByTestId("hinzufuegen").click();
    await expect(page.getByRole("dialog")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(panel(page)).toBeVisible();
  });

  test("Bei offenen Gesprächseinstellungen zeigt der Knopf trotzdem die Quellen", async ({
    page,
  }) => {
    await setup(page);
    await projektgespraech(page);
    await knopf(page).click();
    await expect(panel(page)).toBeVisible();
    await page.getByRole("button", { name: "Gesprächsoptionen" }).click();
    await page
      .getByRole("menuitem", { name: "Gesprächseinstellungen", exact: true })
      .click();
    await expect(panel(page)).toHaveCount(0);
    await expect(knopf(page)).toHaveAttribute("aria-expanded", "false");
    await knopf(page).click();
    await expect(panel(page)).toBeVisible();
    await expect(knopf(page)).toHaveAttribute("aria-expanded", "true");
  });

  test("Ohne Projekt gibt es weder Knopf noch Panel", async ({ page }) => {
    await setup(page);
    await projektgespraech(page);
    await knopf(page).click();
    await expect(panel(page)).toBeVisible();
    await verlaufZeile(page, "Wetter am Wochenende").click();
    await expect(page.getByTestId("projekt-chip")).toHaveCount(0);
    await expect(panel(page)).toHaveCount(0);
    await expect(knopf(page)).toHaveCount(0);
  });

  test("390 px: Panel als Schublade, Ziele mindestens 44 px", async ({
    page,
  }) => {
    await setup(page, 390, 800);
    await projektgespraech(page);
    expect(await hoehe(page, "projekt-quellen-knopf")).toBeGreaterThanOrEqual(
      44,
    );
    await knopf(page).click();
    await expect(panel(page)).toHaveAttribute("role", "dialog");
    await expect(panel(page)).toHaveAttribute("aria-modal", "true");
    expect(await hoehe(page, "projekt-quellen-zu")).toBeGreaterThanOrEqual(44);
    const box = await panel(page).boundingBox();
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(390);
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= window.innerWidth,
      ),
    ).toBe(true);
    await page.getByTestId("projekt-quellen-zu").click();
    await expect(panel(page)).toHaveCount(0);
  });
});

test.describe("Gespräche in ein Projekt", () => {
  const ziehen = async (page: Page, von: string, nach: string) => {
    const q = (await verlaufZeile(page, von).boundingBox())!;
    const z = (await projektZeile(page, nach).boundingBox())!;
    await page.mouse.move(q.x + 40, q.y + q.height / 2);
    await page.mouse.down();
    await page.mouse.move(z.x + 40, z.y + z.height / 2, { steps: 12 });
  };
  const dialog = (page: Page) => page.getByTestId("verschieben-dialog");

  test("Ziehen auf ein Projekt hebt das Ziel hervor und ordnet nach Bestätigung zu", async ({
    page,
  }) => {
    await setup(page);
    await chatSeitenleiste(page);
    await ziehen(page, "Wetter am Wochenende", "Finanzwissen");
    await expect(page.getByTestId("gespraech-ziehen")).toContainText(
      "Wetter am Wochenende",
    );
    await expect(page.locator('[data-ablage-projekt="p-fin"]')).toHaveAttribute(
      "data-ablage",
      "aktiv",
    );
    await page.mouse.up();
    await expect(page.getByTestId("gespraech-ziehen")).toHaveCount(0);
    await expect(dialog(page)).toBeVisible();
    await expect(
      dialog(page).getByRole("radio", { name: /Finanzwissen/ }),
    ).toBeChecked();
    // Ohne Bestätigung geschieht nichts.
    expect(await aufrufe(page, "conversation_move_to_project")).toEqual([]);
    await page.getByTestId("verschieben-bestaetigen").click();
    await expect(dialog(page)).toHaveCount(0);
    expect(await aufrufe(page, "conversation_move_to_project")).toEqual([
      { id: "conv_frei", projectId: "p-fin" },
    ]);
    // Weg aus dem Verlauf, jetzt unter dem Projekt.
    await expect(verlaufZeile(page, "Wetter am Wochenende")).toHaveCount(0);
    await page
      .getByRole("button", { name: "Gespräche von Finanzwissen zeigen" })
      .click();
    await expect(
      page
        .getByTestId("projekt-raum-gespraech")
        .filter({ hasText: "Wetter am Wochenende" }),
    ).toBeVisible();
  });

  test("Ziehen ins Leere oder Esc ordnet nichts zu; ein Klick öffnet weiter", async ({
    page,
  }) => {
    await setup(page);
    await chatSeitenleiste(page);
    await ziehen(page, "Wetter am Wochenende", "Finanzwissen");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("gespraech-ziehen")).toHaveCount(0);
    await page.mouse.up();
    await expect(dialog(page)).toHaveCount(0);
    // Loslassen außerhalb eines Projekts.
    const q = (await verlaufZeile(page, "Wetter am Wochenende").boundingBox())!;
    await page.mouse.move(q.x + 40, q.y + q.height / 2);
    await page.mouse.down();
    await page.mouse.move(900, 400, { steps: 8 });
    await page.mouse.up();
    await expect(dialog(page)).toHaveCount(0);
    expect(await aufrufe(page, "conversation_move_to_project")).toEqual([]);
    // Das Ziehen hat das Gespräch nicht geöffnet; der nächste Klick tut es.
    const zeile = verlaufZeile(page, "Wetter am Wochenende");
    await expect(zeile).not.toHaveAttribute("aria-current", "true");
    await zeile.click();
    await expect(zeile).toHaveAttribute("aria-current", "true");
  });

  test("Ziehen fängt den Zeiger ein; Fangverlust bricht ab (Codex 1338)", async ({
    page,
  }) => {
    await setup(page);
    await chatSeitenleiste(page);
    await ziehen(page, "Wetter am Wochenende", "Finanzwissen");
    await expect(page.getByTestId("gespraech-ziehen")).toBeVisible();
    const zeile = verlaufZeile(page, "Wetter am Wochenende");
    expect(await zeile.evaluate((el) => el.hasPointerCapture(1))).toBe(true);
    // Die WebView verliert den Zeiger, ohne dass ein Loslassen kommt.
    await zeile.evaluate((el) =>
      el.dispatchEvent(
        new PointerEvent("lostpointercapture", { pointerId: 1 }),
      ),
    );
    await expect(page.getByTestId("gespraech-ziehen")).toHaveCount(0);
    await page.mouse.up();
    await expect(dialog(page)).toHaveCount(0);
    expect(await aufrufe(page, "conversation_move_to_project")).toEqual([]);
    // Ein echtes Loslassen gibt den Zeiger frei und legt ab.
    await ziehen(page, "Wetter am Wochenende", "Finanzwissen");
    await page.mouse.up();
    await expect(dialog(page)).toBeVisible();
    expect(await zeile.evaluate((el) => el.hasPointerCapture(1))).toBe(false);
  });

  test("Bestätigen ist sofort gesperrt: zweimal klicken verschiebt einmal (Codex 1338)", async ({
    page,
  }) => {
    await setup(page);
    await chatSeitenleiste(page);
    await page.evaluate(() => {
      const w = window as any;
      w.__moveHalt = new Promise((r) => (w.__moveWeiter = r));
    });
    await page
      .getByRole("button", {
        name: "Optionen für „Wetter am Wochenende“",
      })
      .click();
    await page
      .getByRole("menuitem", { name: "In Projekt verschieben…" })
      .click();
    await dialog(page).getByTestId("verschieben-projekt").first().click();
    // Zwei Klicks in derselben Aufgabe, vor jedem Neuzeichnen.
    await page.getByTestId("verschieben-bestaetigen").evaluate((b) => {
      (b as HTMLButtonElement).click();
      (b as HTMLButtonElement).click();
    });
    await expect(page.getByTestId("verschieben-bestaetigen")).toBeDisabled();
    // Während es läuft, schließt Esc den Dialog nicht.
    await dialog(page).press("Escape");
    await expect(dialog(page)).toBeVisible();
    await page.evaluate(() => (window as any).__moveWeiter());
    await expect(dialog(page)).toHaveCount(0);
    expect(await aufrufe(page, "conversation_move_to_project")).toEqual([
      { id: "conv_frei", projectId: "p-fin" },
    ]);
  });

  test("Fehler des Verschiebens: Codes übersetzt, sonst ein eigener Satz mit Grund (Codex 1338)", async ({
    page,
  }) => {
    await setup(page);
    await chatSeitenleiste(page);
    const versuchen = async (fehler: string) => {
      await page.evaluate((f) => {
        (window as any).__moveFehler = f;
      }, fehler);
      await page
        .getByRole("button", {
          name: "Optionen für „Wetter am Wochenende“",
        })
        .click();
      await page
        .getByRole("menuitem", { name: "In Projekt verschieben…" })
        .click();
      await dialog(page).getByTestId("verschieben-projekt").first().click();
      await page.getByTestId("verschieben-bestaetigen").click();
      const meldung = dialog(page).getByRole("alert");
      await expect(meldung).toBeVisible();
      const text = await meldung.innerText();
      await dialog(page).press("Escape");
      await expect(dialog(page)).toHaveCount(0);
      return text;
    };
    expect(
      await versuchen(
        "gespraech.nicht_gespeichert: Die letzte Frage ist nicht gespeichert.",
      ),
    ).toBe(
      "Die letzte Frage ist noch nicht gespeichert. Das Gespräch bleibt, wo es war; bitte gleich noch einmal versuchen.",
    );
    expect(
      await versuchen("projekt.ungueltig: Das Projekt ist nicht verfügbar."),
    ).toBe(
      "Das Projekt ist nicht mehr verfügbar. Das Gespräch bleibt, wo es war.",
    );
    expect(await versuchen("Datenbank gesperrt")).toBe(
      "Das Gespräch wurde nicht verschoben. Grund: Datenbank gesperrt",
    );
    await expect(verlaufZeile(page, "Wetter am Wochenende")).toBeVisible();
  });

  test("Tastatur: Kontextmenü „In Projekt verschieben…“; das offene Gespräch bleibt offen", async ({
    page,
  }) => {
    await setup(page);
    await chatSeitenleiste(page);
    const zeile = verlaufZeile(page, "Wetter am Wochenende");
    await zeile.click();
    await zeile.focus();
    await page.keyboard.press("Shift+F10");
    const eintrag = page.getByRole("menuitem", {
      name: "In Projekt verschieben…",
    });
    await eintrag.focus();
    await page.keyboard.press("Enter");
    await expect(dialog(page)).toBeVisible();
    // Ohne Wahl ist nichts vorbelegt und nicht bestätigbar.
    await expect(page.getByTestId("verschieben-bestaetigen")).toBeDisabled();
    await dialog(page)
      .getByRole("radio", { name: /KI-Strategie/ })
      .focus();
    await page.keyboard.press("Space");
    await page.getByTestId("verschieben-bestaetigen").press("Enter");
    await expect(dialog(page)).toHaveCount(0);
    await expect(page.getByTestId("projekt-chip")).toContainText(
      "KI-Strategie",
    );
    const [verschoben] = await aufrufe(page, "conversation_move_to_project");
    expect(verschoben).toEqual({ id: "conv_frei", projectId: "p-ki" });
  });

  test("390 px: Verschieben über das Menü, Ziele mindestens 44 px", async ({
    page,
  }) => {
    await setup(page, 390, 800);
    await chatSeitenleiste(page);
    await page
      .getByRole("button", {
        name: "Optionen für „Wetter am Wochenende“",
      })
      .click();
    await page
      .getByRole("menuitem", { name: "In Projekt verschieben…" })
      .click();
    const radio = dialog(page).getByTestId("verschieben-projekt").first();
    expect((await radio.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    await radio.click();
    await page.getByTestId("verschieben-bestaetigen").click();
    await expect(dialog(page)).toHaveCount(0);
    expect(await aufrufe(page, "conversation_move_to_project")).toEqual([
      { id: "conv_frei", projectId: "p-fin" },
    ]);
  });

  test("Scheitert das Verschieben, bleibt das Gespräch und die Meldung erscheint", async ({
    page,
  }) => {
    await setup(page);
    await chatSeitenleiste(page);
    await page.evaluate(() => {
      (window as any).__moveFehler =
        "projekt.ungueltig: Das Projekt ist nicht verfügbar.";
    });
    await page
      .getByRole("button", {
        name: "Optionen für „Wetter am Wochenende“",
      })
      .click();
    await page
      .getByRole("menuitem", { name: "In Projekt verschieben…" })
      .click();
    await dialog(page).getByTestId("verschieben-projekt").first().click();
    await page.getByTestId("verschieben-bestaetigen").click();
    const meldung = dialog(page).getByRole("alert");
    await expect(meldung).toContainText("verfügbar");
    // Der Code des Backends gehört nicht in die Oberfläche.
    await expect(meldung).not.toContainText("projekt.ungueltig");
    await dialog(page).press("Escape");
    await expect(dialog(page)).toHaveCount(0);
    await expect(verlaufZeile(page, "Wetter am Wochenende")).toBeVisible();
  });

  test("Ohne Projekt gibt es den Menüpunkt nicht", async ({ page }) => {
    await setup(page, 1440, 900, true);
    await page
      .getByRole("button", {
        name: "Optionen für „Wetter am Wochenende“",
      })
      .click();
    await expect(
      page.getByRole("menuitem", { name: "Archivieren" }),
    ).toBeVisible();
    await expect(
      page.getByRole("menuitem", { name: "In Projekt verschieben…" }),
    ).toHaveCount(0);
  });
});
