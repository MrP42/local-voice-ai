import { test, expect, type Page } from "@playwright/test";
import { installMock, setzeTermin } from "./planungMock";

// lva#844 U1: Insel und Register der Planung gegen die Tauri-Attrappe. Nur synthetische Daten
// (example.org). Die App-Sprache setzt die Attrappe auf Deutsch.
test.use({ locale: "en-US", timezoneId: "Europe/Berlin" });

const REGISTER = [
  ["planen", /Planen/],
  ["termin", /Termin & Zusagen/],
  ["durchfuehren", /Durchführen/],
  ["protokoll", /Protokoll/],
] as const;

async function oeffne(page: Page, titel: string, breite = 1440, hoehe = 900) {
  await page.setViewportSize({ width: breite, height: hoehe });
  await page.goto("/");
  await expect(page.getByTestId("planung-seite")).toBeVisible();
  await page.addStyleTag({
    content:
      "*,*::before,*::after{animation-duration:0s!important;transition-duration:0s!important}",
  });
  await page.getByTestId("planung-zeile").filter({ hasText: titel }).click();
  await expect(page.getByTestId("planung-insel")).toBeVisible();
}

const tab = (page: Page, name: RegExp) => page.getByRole("tab", { name });
const panel = (page: Page, id: string) =>
  page.getByTestId(`planung-panel-${id}`);

test("Register wechseln per Klick und per Tastatur, Panels bleiben gemountet", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  // Vor dem Start öffnet die Planung in „Planen“.
  await expect(tab(page, /Planen/)).toHaveAttribute("aria-selected", "true");
  await expect(panel(page, "planen")).toBeVisible();

  await tab(page, /Durchführen/).click();
  await expect(tab(page, /Durchführen/)).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await expect(panel(page, "durchfuehren")).toBeVisible();
  await expect(panel(page, "durchfuehren")).toHaveAttribute(
    "aria-labelledby",
    "plg-register-durchfuehren",
  );
  // R1: die anderen Panels sind nur verborgen, nicht ausgehängt.
  for (const [id] of REGISTER) await expect(panel(page, id)).toHaveCount(1);
  await expect(panel(page, "planen")).toBeHidden();
  await expect(page.getByTestId("planung-titel")).toHaveCount(1);
  await expect(page.getByTestId("planung-termin")).toHaveCount(1);

  // Tastatur: Pfeile, Pos1, Ende; der Fokus folgt der Auswahl und bleibt sichtbar.
  await tab(page, /Planen/).click();
  await tab(page, /Planen/).focus();
  await page.keyboard.press("ArrowRight");
  await expect(tab(page, /Termin & Zusagen/)).toBeFocused();
  await expect(tab(page, /Termin & Zusagen/)).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await expect(panel(page, "termin")).toBeVisible();
  // Fluent markiert den per Tastatur fokussierten Reiter (sichtbarer Fokusring).
  await expect(tab(page, /Termin & Zusagen/)).toHaveAttribute(
    "data-fui-focus-visible",
    "",
  );
  await page.keyboard.press("End");
  await expect(tab(page, /Protokoll/)).toBeFocused();
  await expect(panel(page, "protokoll")).toBeVisible();
  // Vor der Besprechung: genau ein Leerzustand, der Hinweis der Protokollkarte aus P5.
  await expect(page.getByTestId("protokoll-ohne-besprechung")).toHaveCount(1);
  await expect(page.getByTestId("planung-protokoll-leer")).toHaveCount(0);
  await expect(
    panel(page, "protokoll").getByTestId("planung-protokoll"),
  ).toBeVisible();
  await page.keyboard.press("Home");
  await expect(tab(page, /Planen/)).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(tab(page, /Protokoll/)).toHaveAttribute("aria-selected", "true");
});

test("Neue Planung: Termin, Durchführen und Protokoll erst nach dem Speichern", async ({
  page,
}) => {
  await installMock(page);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByTestId("planung-neu").click();
  await expect(tab(page, /Termin & Zusagen/)).toBeDisabled();
  await expect(tab(page, /Durchführen/)).toBeDisabled();
  await expect(tab(page, /Protokoll/)).toBeDisabled();
  await expect(page.getByTestId("planung-durchfuehren-start")).toHaveCount(0);
  await expect(page.getByTestId("planung-mehr")).toHaveCount(0);
  // Kopfbefehle der Seite sind sekundär, die Primäre steht in der Insel.
  await expect(page.getByTestId("planung-neu")).toHaveAttribute(
    "data-variant",
    "secondary",
  );
});

test("Registerinfo folgt dem Datenstand, nicht der Ansicht", async ({
  page,
}) => {
  await installMock(page);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await setzeTermin(
    page,
    "src1:p_verknuepft",
    (
      [
        ["a@example.org", "ACCEPTED"],
        ["b@example.org", "TENTATIVE"],
        ["c@example.org", null],
      ] as const
    ).map(([email, partstat]) => ({
      email,
      name: null,
      organizer: false,
      is_self: false,
      partstat,
    })),
  );
  await page
    .getByTestId("planung-zeile")
    .filter({ hasText: "Planung Quartal 1" })
    .click();
  const info = (id: string) => page.getByTestId(`planung-register-info-${id}`);
  await expect(info("planen")).toHaveText("Vollständig, 2 Punkte");
  await expect(info("termin")).toHaveText("1 von 3 zugesagt");
  await expect(info("durchfuehren")).toHaveText(
    /^\S+ \d{2}\.\d{2}\., \d{2}:\d{2}$/,
  );
  await expect(info("protokoll")).toHaveText("nach der Besprechung");
  await expect(page.getByTestId("planung-insel")).toContainText(
    "3 Teilnehmende",
  );

  // Ein Registerwechsel ändert nichts am Stand.
  await tab(page, /Durchführen/).click();
  await expect(info("planen")).toHaveText("Vollständig, 2 Punkte");
  await expect(info("termin")).toHaveText("1 von 3 zugesagt");

  // Eine ungespeicherte Änderung sagt die Insel sofort.
  await tab(page, /Planen/).click();
  await page.getByTestId("planung-titel").fill("Planung Quartal 1 (neu)");
  await expect(info("planen")).toHaveText("Ungespeichert, 2 Punkte");
  await expect(page.getByTestId("planung-register-planen")).toHaveAttribute(
    "data-stand",
    "offen",
  );

  // Eine Kalendermeldung öffnet die Planung in „Termin & Zusagen“ mit Warnung.
  await page
    .getByTestId("planung-zeile")
    .filter({ hasText: "Workshop Rollen" })
    .click();
  await expect(tab(page, /Termin & Zusagen/)).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await expect(page.getByTestId("planung-register-termin")).toHaveAttribute(
    "data-stand",
    "achtung",
  );
  await expect(info("termin")).toHaveText("Konflikt");
});

test("Chip „Verschoben“ springt zur Meldung unter „Termin & Zusagen“", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Review Datenschutz");
  await tab(page, /Planen/).click();
  await expect(panel(page, "termin")).toBeHidden();
  const chip = page.getByTestId("planung-insel-verschoben");
  await expect(chip).toHaveRole("button");
  await chip.click();
  await expect(tab(page, /Termin & Zusagen/)).toHaveAttribute(
    "aria-selected",
    "true",
  );
  const meldung = page.getByTestId("planung-verschiebung-meldung");
  await expect(meldung).toBeVisible();
  await expect(meldung).toBeFocused();
  await expect(meldung).toContainText("Beitrittslink im Outlook-Termin");
  await expect(meldung).not.toContainText(/Webex|Teams/);
  await expect(
    meldung.getByTestId("planung-verschiebung-bestaetigen"),
  ).toHaveAttribute("data-variant", "primary");
  // Genau eine Bestätigung (nicht zusätzlich in der Termin-Karte).
  await expect(
    page.getByTestId("planung-verschiebung-bestaetigen"),
  ).toHaveCount(1);
});

test("„Besprechung starten …“ steht in jedem Register, primär nur in „Durchführen“", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  const start = page.getByTestId("planung-durchfuehren-start");
  for (const [id, name] of REGISTER) {
    await tab(page, name).click();
    await expect(start).toBeVisible();
    await expect(start).toBeEnabled();
    await expect(start).toHaveAttribute(
      "data-variant",
      id === "durchfuehren" ? "primary" : "secondary",
    );
    // Höchstens eine Primäraktion je Ansicht.
    expect(
      await page
        .getByTestId("planung-insel")
        .locator('[data-variant="primary"]')
        .count(),
    ).toBeLessThanOrEqual(1);
  }
  await tab(page, /Protokoll/).click();
  await start.click();
  await expect(page.getByRole("dialog")).toBeVisible();
  for (const adresse of ["b@example.org", "c@example.org"]) {
    const knopf = page
      .getByTestId("planung-start-person")
      .filter({ hasText: adresse })
      .getByTestId("planung-start-zustimmen");
    await knopf.click();
    await expect(knopf).toHaveCount(0);
  }
  await page.getByTestId("planung-start-los").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  // Nach dem Start: einmal nach „Durchführen“, der Startknopf entfällt, die Insel meldet den Lauf.
  await expect(tab(page, /Durchführen/)).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await expect(start).toHaveCount(0);
  await expect(page.getByTestId("planung-insel-lauf")).toContainText(
    "Läuft mit Transkription",
  );
  await expect(
    page.getByTestId("planung-register-info-durchfuehren"),
  ).toHaveText("Läuft mit Transkription");

  // R1: der Lauf überlebt den Registerwechsel samt aktuellem Punkt.
  const zeitboxen = page.getByTestId("planung-zeitboxen");
  await zeitboxen.getByTestId("planung-zeitbox-start").click();
  await zeitboxen.getByTestId("planung-zeitbox-weiter").click();
  const aktuell = zeitboxen.locator('[aria-current="step"]');
  await expect(aktuell).toContainText("Optionen");
  await tab(page, /Planen/).click();
  await expect(page.getByTestId("planung-lauf-modus")).toHaveCount(1);
  await expect(page.getByTestId("planung-insel-lauf")).toBeVisible();
  await tab(page, /Durchführen/).click();
  await expect(aktuell).toContainText("Optionen");
  await expect(page.getByTestId("planung-lauf-modus")).toHaveAttribute(
    "data-modus",
    "transkription",
  );
});

test("Einwilligungen: zugeklappt bleibt der Verlauf im DOM (R2)", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  const knopf = page.getByRole("button", { name: /Einwilligungen/ });
  await expect(knopf).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByTestId("planung-einwilligungen")).toContainText(
    "1 zugestimmt, 1 offen, 1 abgelehnt",
  );
  await expect(page.getByTestId("planung-verlauf-eintrag")).toHaveCount(2);
  await expect(page.getByTestId("planung-einw-verlauf")).toBeHidden();
  await knopf.click();
  await expect(knopf).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByTestId("planung-einw-verlauf")).toBeVisible();
  await expect(page.getByTestId("planung-einw-person")).toHaveCount(3);
});

test("Menü „Weitere Aktionen“ per Tastatur: Pfeile und Esc", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Abstimmung Pilotstart");
  const mehr = page.getByRole("button", {
    name: "Weitere Aktionen zur Planung",
  });
  await mehr.focus();
  await page.keyboard.press("Enter");
  const eintraege = page.getByRole("menuitem");
  await expect(eintraege.first()).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("menuitem", { name: /Löschen/ })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(mehr).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("menu")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(mehr).toBeFocused();
});

test("Insel lässt sich per Klasse abschalten", async ({ page }) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  const insel = page.getByTestId("planung-insel");
  const flaeche = () =>
    insel.evaluate((el) => {
      const cs = getComputedStyle(el);
      return { bild: cs.backgroundImage, farbe: cs.backgroundColor };
    });
  expect((await flaeche()).bild).toContain("linear-gradient");
  await insel.evaluate((el) => el.classList.add("plg-insel--aus"));
  const aus = await flaeche();
  expect(aus.bild).toBe("none");
  // Normaler Fluent-Kopf: Background1 (hell weiß), Titel in Foreground1.
  expect(aus.farbe).toBe("rgb(255, 255, 255)");
  const titel = await insel
    .locator(".plg-insel__name")
    .evaluate((el) => getComputedStyle(el).color);
  expect(titel).not.toBe("rgb(255, 255, 255)");
});

test("Unter 900 px wird die Registerleiste kompakt", async ({ page }) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1", 1440, 900);
  for (const [id] of REGISTER)
    await expect(
      page.getByTestId(`planung-register-${id}`).locator(".plg-phase__name"),
    ).toBeVisible();
  await page.setViewportSize({ width: 900, height: 800 });
  await expect(
    page.getByTestId("planung-register-planen").locator(".plg-phase__name"),
  ).toBeVisible();
  // Name und Stand der übrigen Register sind nur optisch ausgeblendet (1 px, abgeschnitten).
  const textBreite = (id: string) =>
    page
      .getByTestId(`planung-register-${id}`)
      .locator(".plg-phase__text")
      .evaluate((el) => el.getBoundingClientRect().width);
  for (const id of ["termin", "durchfuehren", "protokoll"]) {
    await expect.poll(() => textBreite(id)).toBeLessThanOrEqual(1);
    await expect(
      page.getByTestId(`planung-register-${id}`).locator(".plg-phase__punkt"),
    ).toBeVisible();
  }
  // Der Name bleibt der zugängliche Name des Registers.
  await expect(tab(page, /^Termin & Zusagen/)).toHaveCount(1);
  await expect(tab(page, /^Durchführen/)).toHaveCount(1);
  const breit = await page.evaluate(() => ({
    scroll: document.documentElement.scrollWidth,
    fenster: window.innerWidth,
  }));
  expect(breit.scroll).toBeLessThanOrEqual(breit.fenster);
});

test("Insel verdichtet sich beim Scrollen auf eine Zeile", async ({ page }) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1", 1440, 700);
  const insel = page.getByTestId("planung-insel");
  await expect(insel).toHaveAttribute("data-kompakt", "false");
  const hoeheVorher = (await insel.boundingBox())!.height;
  await page.locator("main.workspace-main").evaluate((el) => {
    el.scrollTop = 400;
  });
  await expect(insel).toHaveAttribute("data-kompakt", "true");
  await expect(insel).toBeInViewport();
  await expect(tab(page, /^Durchführen/)).toHaveCount(1);
  expect((await insel.boundingBox())!.height).toBeLessThan(hoeheVorher);
  // Eine Zeile: Titel, Register und Befehle (nur Symbol, Name bleibt zugänglich).
  expect((await insel.boundingBox())!.height).toBeLessThanOrEqual(48);
  await expect(
    page.getByRole("button", { name: /Besprechung starten/ }),
  ).toHaveCount(1);
  await page.locator("main.workspace-main").evaluate((el) => {
    el.scrollTop = 0;
  });
  await expect(insel).toHaveAttribute("data-kompakt", "false");
});

test("Protokoll-Registerinfo folgt dem Protokollstand aus P5", async ({
  page,
}) => {
  await installMock(page, { protokoll: true });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.addStyleTag({
    content:
      "*,*::before,*::after{animation-duration:0s!important;transition-duration:0s!important}",
  });
  const info = page.getByTestId("planung-register-info-protokoll");

  // Ohne Besprechung: Leerzustand, die Karte bleibt mit ihrem Hinweis darunter.
  await page
    .getByTestId("planung-zeile")
    .filter({ hasText: "Workshop Ablage" })
    .click();
  await expect(info).toHaveText("nach der Besprechung");
  await tab(page, /Protokoll/).click();
  await expect(page.getByTestId("protokoll-ohne-besprechung")).toBeVisible();
  await expect(panel(page, "protokoll").getByRole("status")).toHaveCount(1);

  // Besprechung gehalten: noch offen, dann Version 1 mit offener Freigabe, dann freigegeben.
  await page.getByRole("tab", { name: /^(Alle|All)( \d+)?$/ }).click();
  await page
    .getByTestId("planung-zeile")
    .filter({ hasText: "Abstimmung Posteingang" })
    .click();
  await expect(info).toHaveText("Noch offen");
  await tab(page, /Protokoll/).click();
  await expect(page.getByTestId("protokoll-ohne-besprechung")).toHaveCount(0);
  await page.getByTestId("protokoll-erzeugen").click();
  await expect(info).toHaveText("Version 1, Freigabe offen");
  await page.getByTestId("protokoll-freigeben").click();
  await expect(info).toHaveText("Freigegeben");
  await expect(page.getByTestId("planung-register-protokoll")).toHaveAttribute(
    "data-stand",
    "fertig",
  );
  // Nach der Freigabe geändert: Achtung.
  await page.getByTestId("protokoll-erreicht-ja").click();
  await expect(info).toHaveText("Seit der Freigabe geändert");
  await expect(page.getByTestId("planung-register-protokoll")).toHaveAttribute(
    "data-stand",
    "achtung",
  );
});

const aufrufeVon = async (page: Page, name: string) =>
  (
    await page.evaluate(
      () => (window as unknown as { __calls: [string, unknown][] }).__calls,
    )
  ).filter(([cmd]) => cmd === name).length;

/** Startet einen Lauf mit Transkription (B und C stimmen im Startdialog zu). */
async function startMitTranskription(page: Page) {
  await page.getByTestId("planung-durchfuehren-start").click();
  await expect(page.getByRole("dialog")).toBeVisible();
  for (const adresse of ["b@example.org", "c@example.org"]) {
    const knopf = page
      .getByTestId("planung-start-person")
      .filter({ hasText: adresse })
      .getByTestId("planung-start-zustimmen");
    await knopf.click();
    await expect(knopf).toHaveCount(0);
  }
  await page.getByTestId("planung-start-los").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByTestId("planung-lauf")).toHaveCount(1);
}

/** Startet einen Lauf nur mit Notizen (ohne Aufnahme). */
async function startMitNotizen(page: Page) {
  await page.getByTestId("planung-durchfuehren-start").click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.getByTestId("planung-start-notizen").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByTestId("planung-lauf")).toHaveCount(1);
}

test("„Besprechung beenden …“ steht in jedem Register; Abbrechen ändert nichts", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  const beenden = page.getByTestId("planung-beenden");
  await expect(beenden).toHaveCount(0);
  for (const [, name] of REGISTER) {
    await startMitNotizen(page);
    await tab(page, name).click();
    await expect(beenden).toBeVisible();
    await expect(page.getByTestId("planung-durchfuehren-start")).toHaveCount(0);

    // Abbrechen (Knopf und Esc): der Lauf bleibt, nichts wird beendet.
    await beenden.click();
    const dialog = page.getByRole("alertdialog");
    await expect(dialog).toBeVisible();
    await expect(page.getByTestId("planung-beenden-abbrechen")).toBeFocused();
    await page.getByTestId("planung-beenden-abbrechen").click();
    await expect(dialog).toHaveCount(0);
    await beenden.click();
    await expect(dialog).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await expect(beenden).toBeFocused();
    await expect(page.getByTestId("planung-lauf")).toHaveCount(1);
    await expect(page.getByTestId("planung-insel-lauf")).toBeVisible();

    // Bestätigen beendet den Lauf; „Besprechung starten …“ ist wieder da.
    await beenden.click();
    await page.getByTestId("planung-beenden-ja").click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByTestId("planung-lauf")).toHaveCount(0);
    await expect(page.getByTestId("planung-insel-lauf")).toHaveCount(0);
    await expect(beenden).toHaveCount(0);
    await expect(page.getByTestId("planung-durchfuehren-start")).toBeVisible();
  }
  // Ohne Aufnahme wird nichts gestoppt.
  expect(await aufrufeVon(page, "meetings_stop_erwartet")).toBe(0);
});

test("Beenden stoppt die Aufnahme über den vorhandenen Weg; Laufchip in der Kompaktinsel", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1", 1440, 700);
  await startMitTranskription(page);
  const insel = page.getByTestId("planung-insel");
  await page.locator("main.workspace-main").evaluate((el) => {
    el.scrollTop = 400;
  });
  await expect(insel).toHaveAttribute("data-kompakt", "true");
  await expect(page.getByTestId("planung-insel-lauf")).toBeVisible();
  await expect(page.getByTestId("planung-insel-lauf")).toBeInViewport();

  // Abbrechen stoppt nichts.
  await page.getByTestId("planung-beenden").click();
  await page.getByTestId("planung-beenden-abbrechen").click();
  expect(await aufrufeVon(page, "meetings_stop_erwartet")).toBe(0);

  await page.getByTestId("planung-beenden").click();
  await page.getByTestId("planung-beenden-ja").click();
  await expect(page.getByTestId("planung-lauf")).toHaveCount(0);
  expect(await aufrufeVon(page, "meetings_stop_erwartet")).toBe(1);
  expect(
    await page.evaluate(
      () => (window as unknown as { __aufnahme: string | null }).__aufnahme,
    ),
  ).toBeNull();
});

test("Laufart und Anwesenheit folgen dem Stand nach Widerruf und später Person", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  await startMitTranskription(page);
  const chip = page.getByTestId("planung-insel-lauf");
  const infoDurchfuehren = page.getByTestId(
    "planung-register-info-durchfuehren",
  );
  const infoTermin = page.getByTestId("planung-register-info-termin");
  await expect(chip).toHaveText("Läuft mit Transkription");
  await expect(infoTermin).toHaveText("3 anwesend");

  // Widerruf von B: der Lauf läuft nur noch mit Notizen.
  await tab(page, /Planen/).click();
  const aufklappen = page.getByRole("button", { name: /Einwilligungen/ });
  if ((await aufklappen.getAttribute("aria-expanded")) !== "true")
    await aufklappen.click();
  await page
    .getByTestId("planung-einw-person")
    .filter({ hasText: "b@example.org" })
    .getByTestId("planung-einw-offen")
    .click();
  await expect(chip).toHaveText("Läuft, nur Notizen");
  await expect(infoDurchfuehren).toHaveText("Läuft, nur Notizen");

  // Späte Person: die Anwesenheit zählt mit.
  await tab(page, /Durchführen/).click();
  await page.getByTestId("planung-lauf-hinzu-eingabe").fill("d@example.org");
  await page.getByTestId("planung-lauf-hinzu").click();
  await expect(infoTermin).toHaveText("4 anwesend");
});

test("Bei 390 px liegen nach dem Scrollen alle Befehle der Insel im Bild", async ({
  page,
}) => {
  await installMock(page);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  await expect(page.getByTestId("planung-seite")).toBeVisible();
  await page.addStyleTag({
    content:
      "*,*::before,*::after{animation-duration:0s!important;transition-duration:0s!important}",
  });
  await page.getByRole("button", { name: /Men(?:ü|ue) (?:ö|oe)ffnen/ }).click();
  await page.keyboard.press("Escape");
  await page
    .getByTestId("planung-zeile")
    .filter({ hasText: "Planung Quartal 1" })
    .click();
  const insel = page.getByTestId("planung-insel");
  await expect(insel).toBeVisible();
  // Gescrollt wird der Inhaltsbereich der App, nicht das Fenster.
  const scroller = page.locator("main.workspace-main");
  await scroller.evaluate((el) => {
    el.scrollTop = 600;
  });
  expect(await scroller.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  await expect(insel).toHaveAttribute("data-kompakt", "true");
  const pruefeImBild = async () => {
    const befehle = insel.locator(".plg-insel__aktionen button");
    const anzahl = await befehle.count();
    expect(anzahl).toBeGreaterThanOrEqual(4);
    for (let i = 0; i < anzahl; i++) {
      const box = (await befehle.nth(i).boundingBox())!;
      expect(box.x).toBeGreaterThanOrEqual(0);
      expect(box.y).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width).toBeLessThanOrEqual(390);
      expect(box.y + box.height).toBeLessThanOrEqual(844);
    }
    for (const [, name] of REGISTER) {
      const box = (await tab(page, name).boundingBox())!;
      expect(box.x + box.width).toBeLessThanOrEqual(390);
    }
  };
  await pruefeImBild();
  // Register und Befehle stehen in getrennten Zeilen.
  const zeileBefehle = (await insel
    .locator(".plg-insel__aktionen")
    .boundingBox())!;
  const zeileRegister = (await insel.locator(".plg-phasen").boundingBox())!;
  expect(zeileRegister.y).toBeGreaterThanOrEqual(
    zeileBefehle.y + zeileBefehle.height - 1,
  );
  // Befehle nur mit Symbol haben einen Tooltip mit ihrem Text.
  await insel.getByTestId("planung-durchfuehren-start").hover();
  await expect(page.getByRole("tooltip")).toContainText("Besprechung starten");
  await expect(
    insel.getByRole("button", { name: "Besprechung starten …" }),
  ).toHaveCount(1);
});

test("Druckansicht: ohne App-Rahmen, ganze Planung, alle Register", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1", 1440, 700);
  await page.emulateMedia({ media: "print" });
  for (const sel of [".lv-titlebar", ".lv-statusbar", ".workspace-nav"])
    await expect(page.locator(sel).first()).toBeHidden();
  await expect(page.getByTestId("planung-liste")).toBeHidden();
  const rahmen = await page.locator("main.workspace-main").evaluate((el) => {
    const cs = getComputedStyle(el);
    return { overflow: cs.overflowY, hoehe: el.scrollHeight - el.clientHeight };
  });
  expect(rahmen.overflow).toBe("visible");
  expect(rahmen.hoehe).toBeLessThanOrEqual(1);
  for (const [id] of REGISTER) await expect(panel(page, id)).toBeVisible();
  // Zugeklappte Einwilligungen und der Verlauf werden mitgedruckt.
  await expect(page.getByTestId("planung-einw-person").first()).toBeVisible();
  await expect(page.getByTestId("planung-einw-verlauf")).toBeVisible();
  await expect(page.locator(".plg-phasen")).toBeHidden();
  await expect(page.locator(".plg-insel__aktionen")).toBeHidden();
});

/**
 * Hängt einen Notizblock der Besprechung `meetingId` ans Sicherungsregister, der Erfolg oder Fehler
 * meldet (wie der echte Block). `schluessel` benennt den Schalter (`window[schluessel]`, true = ok);
 * die Zahl der Sicherungsversuche zählt `window.__sicherungen_<schluessel>`.
 */
async function notizblockAnmelden(
  page: Page,
  meetingId: string,
  schluessel = "__notizenOk",
) {
  await page.evaluate(
    async ([id, key]) => {
      const pfad =
        "/src/components/settings/meetings/notes/useNotesAutosave.ts";
      const modul = (await import(/* @vite-ignore */ pfad)) as {
        registerNotesFlusher: (
          f: () => Promise<boolean>,
          meetingId?: string,
        ) => () => void;
      };
      const w = window as unknown as Record<string, unknown>;
      w[key] = true;
      w[`__sicherungen_${key}`] = 0;
      modul.registerNotesFlusher(async () => {
        w[`__sicherungen_${key}`] = (w[`__sicherungen_${key}`] as number) + 1;
        return w[key] as boolean;
      }, id);
    },
    [meetingId, schluessel] as const,
  );
}

const sicherungen = (page: Page, schluessel = "__notizenOk") =>
  page.evaluate(
    (key) => (window as unknown as Record<string, number>)[`__sicherungen_${key}`],
    schluessel,
  );

const setze = (page: Page, schluessel: string, wert: unknown) =>
  page.evaluate(
    ([k, v]) => {
      (window as unknown as Record<string, unknown>)[k as string] = v;
    },
    [schluessel, wert] as const,
  );

test("Notizen nicht gesichert: kein Stopp, Meldung im Dialog, erneuter Versuch", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  await notizblockAnmelden(page, "m_aufnahme");
  await startMitTranskription(page);
  await setze(page, "__notizenOk", false);
  await page.getByTestId("planung-beenden").click();
  await page.getByTestId("planung-beenden-ja").click();
  await expect(page.getByTestId("planung-beenden-fehler")).toContainText(
    "Die Notizen konnten nicht gesichert werden",
  );
  await expect(page.getByRole("alertdialog")).toBeVisible();
  await expect(page.getByTestId("planung-lauf")).toHaveCount(1);
  expect(await aufrufeVon(page, "meetings_stop_erwartet")).toBe(0);
  // Erneuter Versuch, jetzt gelingt das Sichern: erst dann wird gestoppt.
  await setze(page, "__notizenOk", true);
  await page.getByTestId("planung-beenden-ja").click();
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(page.getByTestId("planung-lauf")).toHaveCount(0);
  expect(await aufrufeVon(page, "meetings_stop_erwartet")).toBe(1);
});

test("Auch der reine Notizenlauf sichert vor dem Beenden", async ({ page }) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  await notizblockAnmelden(page, "m_notizen");
  await startMitNotizen(page);
  await setze(page, "__notizenOk", false);
  await page.getByTestId("planung-beenden").click();
  await page.getByTestId("planung-beenden-ja").click();
  await expect(page.getByTestId("planung-beenden-fehler")).toBeVisible();
  await expect(page.getByTestId("planung-lauf")).toHaveCount(1);
  expect(await sicherungen(page)).toBe(1);
});

test("Notizen einer anderen Besprechung blockieren den Stopp nicht (lva#871)", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  // Eigene Notizen sind gesichert; der Speicherfehler liegt nur bei einer anderen Besprechung.
  await notizblockAnmelden(page, "m_aufnahme");
  await notizblockAnmelden(page, "m_andere", "__fremdOk");
  await startMitTranskription(page);
  await setze(page, "__fremdOk", false);
  await page.getByTestId("planung-beenden").click();
  await page.getByTestId("planung-beenden-ja").click();
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(page.getByTestId("planung-lauf")).toHaveCount(0);
  expect(await aufrufeVon(page, "meetings_stop_erwartet")).toBe(1);
  expect(await sicherungen(page)).toBe(1);
  // Die fremden Notizen wurden dafür nicht angefasst.
  expect(await sicherungen(page, "__fremdOk")).toBe(0);
});

test("Beenden sichert nur den eigenen von zwei echten Notiz-Entwürfen mit Debounce und Unmount (lva#1090)", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  await startMitTranskription(page);
  await page.clock.install();
  await page.clock.pauseAt(Date.now() + 1000);

  // Nur die IPC-Grenze ist ersetzt: Entwürfe, Debounce, Register und Unmount
  // laufen über zwei echte Instanzen von useNotesAutosave.
  await page.evaluate(async () => {
    // Dieselbe React-Instanz wie die App: Vite hängt an vorgebündelte
    // Pakete eine Fassung (?v=…); ohne sie lädt der Test nach einem
    // Neubündeln eine zweite Kopie („Invalid hook call“). Die Fassung steht
    // im umgeschriebenen Einstieg der App, die Ladeliste des Browsers ist
    // dafür zu kurz.
    const einstieg = await (await fetch("/src/main.tsx")).text();
    const wieDieApp = (pfad: string) =>
      einstieg.match(
        new RegExp(pfad.replace(/[.*+?^${}()|[\]\\]/g, "\\$&") + "\\?v=[\\w]+"),
      )?.[0] ?? pfad;
    const reactPath = wieDieApp("/node_modules/.vite/deps/react.js");
    const domPath = wieDieApp("/node_modules/.vite/deps/react-dom_client.js");
    const notesPath =
      "/src/components/settings/meetings/notes/useNotesAutosave.ts";
    const { default: React } = (await import(/* @vite-ignore */ reactPath)) as {
      default: typeof import("react");
    };
    const { default: ReactDOM } = (await import(
      /* @vite-ignore */ domPath
    )) as { default: typeof import("react-dom/client") };
    const { useNotesAutosave } = (await import(
      /* @vite-ignore */ notesPath
    )) as typeof import("../src/components/settings/meetings/notes/useNotesAutosave");
    const w = window as unknown as {
      __TAURI_INTERNALS__: {
        invoke: (
          cmd: string,
          args?: Record<string, unknown>,
        ) => Promise<unknown>;
      };
      __calls: [string, unknown][];
      __notizSaves: Record<string, unknown>[];
      __fremdeNotizFehler: boolean;
      __notizUnmount: () => void;
    };
    w.__notizSaves = [];
    w.__fremdeNotizFehler = true;
    const invoke = w.__TAURI_INTERNALS__.invoke;
    w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
      if (cmd === "meeting_notes_get") return { blocks: [], revision: 0 };
      if (cmd === "meeting_notes_save") {
        w.__calls.push([cmd, args]);
        w.__notizSaves.push(args!);
        if (args?.meetingId === "m_andere" && w.__fremdeNotizFehler)
          throw new Error("store_failed");
        return 1;
      }
      // Der verwaiste Entwurf gehört weiterhin einer existierenden Besprechung.
      if (cmd === "meetings_get" && args?.meetingId === "m_andere")
        return { id: "m_andere" };
      return invoke(cmd, args);
    };
    const Editor = ({ id }: { id: string }) => {
      const notes = useNotesAutosave(id);
      return React.createElement("textarea", {
        "data-testid": `entwurf-${id}`,
        "data-loaded": String(notes.loaded),
        "data-status": notes.status,
        value: notes.blocks[0]?.text ?? "",
        onChange: (event: import("react").ChangeEvent<HTMLTextAreaElement>) =>
          notes.setBlocks([
            {
              id: `block-${id}`,
              kind: "paragraph",
              text: event.target.value,
              at_ms: null,
              checked: false,
            },
          ]),
      });
    };
    for (const id of ["m_aufnahme", "m_andere"]) {
      const host = document.createElement("div");
      host.style.cssText = `position:fixed;bottom:8px;left:${id === "m_aufnahme" ? 8 : 240}px;z-index:10000`;
      document.body.append(host);
      const root = ReactDOM.createRoot(host);
      root.render(React.createElement(Editor, { id }));
      if (id === "m_andere")
        w.__notizUnmount = () => {
          root.unmount();
          host.remove();
        };
    }
  });
  const eigene = page.getByTestId("entwurf-m_aufnahme");
  const fremde = page.getByTestId("entwurf-m_andere");
  for (const editor of [eigene, fremde])
    await expect(editor).toHaveAttribute("data-loaded", "true");
  const saves = () =>
    page.evaluate(
      () =>
        (window as unknown as { __notizSaves: Record<string, unknown>[] })
          .__notizSaves,
    );
  await fremde.fill("Fremder Entwurf bleibt erhalten");
  await page.clock.runFor(699);
  expect(await saves()).toHaveLength(0);
  await page.clock.runFor(1);
  await expect(fremde).toHaveAttribute("data-status", "error");
  await page.evaluate(() =>
    (window as unknown as { __notizUnmount: () => void }).__notizUnmount(),
  );
  await expect(fremde).toHaveCount(0);
  // Unmount versucht sofort zu sichern, der fehlgeschlagene Entwurf bleibt registriert.
  await expect.poll(async () => (await saves()).length).toBe(2);
  await eigene.fill("Eigene Notiz vor dem Beenden");
  expect(await saves()).toHaveLength(2);
  await page.getByTestId("planung-beenden").click();
  await page.getByTestId("planung-beenden-ja").click();
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(page.getByTestId("planung-lauf")).toHaveCount(0);
  await expect(eigene).toHaveAttribute("data-status", "saved");
  expect(await saves()).toEqual([
    expect.objectContaining({ meetingId: "m_andere" }),
    expect.objectContaining({ meetingId: "m_andere" }),
    {
      meetingId: "m_aufnahme",
      baseRevision: 0,
      blocks: [
        {
          id: "block-m_aufnahme",
          kind: "paragraph",
          text: "Eigene Notiz vor dem Beenden",
          at_ms: null,
          checked: false,
        },
      ],
    },
  ]);
  const reihenfolge = await page.evaluate(() =>
    (window as unknown as { __calls: [string, unknown][] }).__calls
      .map(([cmd]) => cmd)
      .filter(
        (cmd) =>
          cmd === "meeting_notes_save" || cmd === "meetings_stop_erwartet",
      ),
  );
  expect(reihenfolge).toEqual([
    "meeting_notes_save",
    "meeting_notes_save",
    "meeting_notes_save",
    "meetings_stop_erwartet",
  ]);
  // Der eigene Debounce darf nicht nachschreiben; der fremde Retry bleibt unabhängig aktiv.
  await page.clock.runFor(700);
  expect(await saves()).toHaveLength(3);
  await setze(page, "__fremdeNotizFehler", false);
  await page.clock.runFor(9300);
  await expect.poll(async () => (await saves()).length).toBe(4);
  expect((await saves())[3]).toEqual({
    meetingId: "m_andere",
    baseRevision: 0,
    blocks: [
      {
        id: "block-m_andere",
        kind: "paragraph",
        text: "Fremder Entwurf bleibt erhalten",
        at_ms: null,
        checked: false,
      },
    ],
  });
  expect(await aufrufeVon(page, "meetings_stop_erwartet")).toBe(1);
});

test("Fehler beim Stopp: Meldung sichtbar, der Lauf bleibt", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  await startMitTranskription(page);
  await page.evaluate(() => {
    (
      window as unknown as { __steuerung: Record<string, unknown> }
    ).__steuerung.meetings_stop_erwartet = { fehlerText: "stop_failed" };
  });
  await page.getByTestId("planung-beenden").click();
  await page.getByTestId("planung-beenden-ja").click();
  await expect(page.getByTestId("planung-beenden-fehler")).toContainText(
    "konnte nicht beendet werden",
  );
  await expect(page.getByTestId("planung-lauf")).toHaveCount(1);
  await expect(page.getByTestId("planung-insel-lauf")).toBeVisible();
  // Abbrechen schließt den Dialog, die Besprechung läuft weiter.
  await page.getByTestId("planung-beenden-abbrechen").click();
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(page.getByTestId("planung-beenden")).toBeVisible();
});

test("Andere Aufnahme läuft (anderer_lauf): nicht stoppen, Meldung, Planung bleibt im Lauf", async ({
  page,
}) => {
  // meetings_stop_erwartet (lva#868) meldet anderer_lauf und stoppt dabei nichts.
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  await startMitTranskription(page);
  await setze(page, "__aufnahme", "m_fremd");
  await page.getByTestId("planung-beenden").click();
  await page.getByTestId("planung-beenden-ja").click();
  await expect(page.getByTestId("planung-beenden-fehler")).toContainText(
    "Aufnahme einer anderen Besprechung",
  );
  await expect(page.getByTestId("planung-lauf")).toHaveCount(1);
  expect(await aufrufeVon(page, "meetings_stop_erwartet")).toBe(1);
  expect(await aufrufeVon(page, "meetings_stop")).toBe(0);
  expect(
    await page.evaluate(
      () => (window as unknown as { __aufnahme: string | null }).__aufnahme,
    ),
  ).toBe("m_fremd");
});

test("Doppelklick auf „Beenden“ und „Bestätigen“ stoppt nur einmal", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  await startMitTranskription(page);
  await page.getByTestId("planung-beenden").dblclick();
  await expect(page.getByRole("alertdialog")).toHaveCount(1);
  // Der Stopp hängt, bis der Test ihn freigibt: währenddessen ist alles gesperrt.
  await page.evaluate(() => {
    (
      window as unknown as { __steuerung: Record<string, unknown> }
    ).__steuerung.meetings_stop_erwartet = { pause: true };
  });
  const ja = page.getByTestId("planung-beenden-ja");
  await ja.dblclick();
  await expect(ja).toBeDisabled();
  await expect(page.getByTestId("planung-beenden-abbrechen")).toBeDisabled();
  await page.evaluate(() => {
    const w = window as unknown as {
      __freigaben: Record<string, (() => void)[]>;
    };
    for (const f of w.__freigaben.meetings_stop_erwartet ?? []) f();
    w.__freigaben.meetings_stop_erwartet = [];
  });
  await expect(page.getByTestId("planung-lauf")).toHaveCount(0);
  expect(await aufrufeVon(page, "meetings_stop_erwartet")).toBe(1);
});

test("Prüffehler im Lauf erscheint als „nicht prüfbar“, nicht als „nur Notizen“", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  await startMitTranskription(page);
  await expect(page.getByTestId("planung-insel-lauf")).toHaveText(
    "Läuft mit Transkription",
  );
  await page.evaluate(() => {
    (
      window as unknown as { __steuerung: Record<string, unknown> }
    ).__steuerung.besprechungsplanung_start_modus = { fehler: true };
  });
  await page.getByTestId("planung-lauf-hinzu-eingabe").fill("d@example.org");
  await page.getByTestId("planung-lauf-hinzu").click();
  await expect(page.getByTestId("planung-insel-lauf")).toHaveText(
    "Läuft, Modus nicht prüfbar",
  );
  await expect(
    page.getByTestId("planung-register-info-durchfuehren"),
  ).toHaveText("Läuft, Modus nicht prüfbar");
});

test("LaufPanel zeigt bei einem Prüffehler „nicht prüfbar“, nicht „nur Notizen“", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  await startMitTranskription(page);
  const modus = page.getByTestId("planung-lauf-modus");
  await expect(modus).toHaveAttribute("data-modus", "transkription");
  // Die nächste Prüfung (eine Person kommt hinzu) schlägt fehl.
  await setze(page, "__steuerung", {
    besprechungsplanung_start_modus: { fehler: true },
  });
  await page.getByTestId("planung-lauf-hinzu-eingabe").fill("d@example.org");
  await page.getByTestId("planung-lauf-hinzu").click();
  await expect(modus).toHaveAttribute("data-modus", "nicht_pruefbar");
  await expect(modus).toHaveText(/nicht geprüft werden/);
  await expect(modus).not.toHaveText(/läuft nur mit Notizen\./);
  await expect(page.getByTestId("planung-insel-lauf")).toHaveText(
    "Läuft, Modus nicht prüfbar",
  );
});

test("Aufnahme schon beendet (kein_lauf): Beenden gilt als erfolgreich", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  await startMitTranskription(page);
  // Die Aufnahme endete schon anderswo: meetings_stop_erwartet meldet kein_lauf.
  await setze(page, "__aufnahme", null);
  await page.getByTestId("planung-beenden").click();
  await page.getByTestId("planung-beenden-ja").click();
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(page.getByTestId("planung-beenden-fehler")).toHaveCount(0);
  await expect(page.getByTestId("planung-lauf")).toHaveCount(0);
  await expect(page.getByTestId("planung-insel-lauf")).toHaveCount(0);
  expect(await aufrufeVon(page, "meetings_stop_erwartet")).toBe(1);
});

test("Aufnahme startet noch (start_busy): Meldung, der Lauf bleibt", async ({
  page,
}) => {
  await installMock(page);
  await oeffne(page, "Planung Quartal 1");
  await startMitTranskription(page);
  await page.evaluate(() => {
    const s = (window as unknown as { __steuerung: Record<string, unknown> })
      .__steuerung;
    s.meetings_stop_erwartet = { fehlerText: "start_busy" };
  });
  await page.getByTestId("planung-beenden").click();
  await page.getByTestId("planung-beenden-ja").click();
  await expect(page.getByTestId("planung-beenden-fehler")).toContainText(
    "wird gerade noch gestartet",
  );
  await expect(page.getByTestId("planung-lauf")).toHaveCount(1);
});
