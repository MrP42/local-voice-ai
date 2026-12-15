import { test, expect, type Page } from "@playwright/test";
import { installMock } from "./planungMock";
import { ergaenztVon } from "./planungMock";

test.use({ locale: "en-US", timezoneId: "Europe/Berlin" });

const aufrufe = (page: Page): Promise<[string, any][]> =>
  page.evaluate(() => (window as any).__calls);

const laufPerson = (page: Page, adresse: string) =>
  page.getByTestId("planung-lauf-person").filter({ hasText: adresse });

const einwilligung = (page: Page, adresse: string) =>
  page.getByTestId("planung-einw-person").filter({ hasText: adresse });

/** lva#844: Die Einwilligungskarte ist eine Aufklappkarte im Register „Planen“. */
async function zurEinwilligung(page: Page) {
  await page.getByRole("tab", { name: /^Planen/ }).click();
  const knopf = page.getByRole("button", { name: /Einwilligungen/ });
  if ((await knopf.getAttribute("aria-expanded")) !== "true")
    await knopf.click();
}

/** lva#844: Der Lauf steht im Register „Durchführen“. */
const zumLauf = (page: Page) =>
  page.getByRole("tab", { name: /^Durchführen/ }).click();

const modus = (page: Page) => page.getByTestId("planung-lauf-modus");
const sperre = (page: Page) => page.getByTestId("planung-lauf-gesperrt");
const aufnahme = (page: Page) =>
  page.evaluate(
    () => (window as unknown as { __aufnahme: string | null }).__aufnahme,
  );
const aufnahmeGestoppt = (page: Page) =>
  page.evaluate(() =>
    (
      window as unknown as { __aufnahmeGestoppt: () => void }
    ).__aufnahmeGestoppt(),
  );

async function anzahlPruefungen(page: Page) {
  return (await aufrufe(page)).filter(
    ([cmd]) => cmd === "besprechungsplanung_start_modus",
  ).length;
}

async function oeffnen(page: Page, spaetererNachweis = false) {
  await installMock(page);
  await page.goto("/");
  await page.addStyleTag({
    content:
      "*,*::before,*::after{animation-duration:0s!important;transition-duration:0s!important}",
  });
  if (spaetererNachweis) {
    // Die Karte kann nur bestehende Personen bearbeiten; D ist noch nicht anwesend.
    await page.evaluate(() => {
      (window as any).__daten.consents.p_verknuepft.push({
        plan_id: "p_verknuepft",
        person: "d@example.org",
        state: "offen",
        channel: null,
        recorded_at: null,
      });
    });
  }
  await page
    .getByTestId("planung-zeile")
    .filter({ hasText: "Planung Quartal 1" })
    .click();
  await expect(page.getByTestId("planung-durchfuehren-start")).toBeEnabled();
  await expect
    .poll(async () =>
      (await aufrufe(page)).some(([cmd]) => cmd === "calendar_upcoming"),
    )
    .toBe(true);
}

async function startVorbereiten(page: Page) {
  await page.getByTestId("planung-durchfuehren-start").click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(page.getByTestId("planung-start-person")).toHaveCount(3);
  for (const adresse of ["b@example.org", "c@example.org"]) {
    const knopf = page
      .getByTestId("planung-start-person")
      .filter({ hasText: adresse })
      .getByTestId("planung-start-zustimmen");
    await knopf.click();
    await expect(knopf).toHaveCount(0);
  }
  await expect(page.getByTestId("planung-start-los")).toBeEnabled();
}

async function startMitTranskription(page: Page) {
  await oeffnen(page);
  await startVorbereiten(page);
  await page.getByTestId("planung-start-los").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(modus(page)).toHaveAttribute("data-modus", "transkription");
  await expect(page.getByTestId("planung-verlauf-eintrag")).toHaveCount(4);
}

async function hinzufuegen(page: Page, adresse = "d@example.org") {
  await page.getByTestId("planung-lauf-hinzu-eingabe").fill(adresse);
  await page.getByTestId("planung-lauf-hinzu").click();
}

test("Zeitboxen bleiben im Lauf einmal sichtbar und bedienbar", async ({
  page,
}) => {
  await startMitTranskription(page);
  const zeitboxen = page.getByTestId("planung-zeitboxen");
  await expect(zeitboxen).toHaveCount(1);
  await expect(zeitboxen).toBeVisible();
  await expect(
    page.getByTestId("planung-durchfuehren").getByTestId("planung-zeitboxen"),
  ).toHaveCount(1);
  await zeitboxen.getByTestId("planung-zeitbox-start").click();
  const aktuell = zeitboxen.locator('[aria-current="step"]');
  await expect(aktuell).toHaveCount(1);
  await expect(aktuell).toContainText("Stand");
  await zeitboxen.getByTestId("planung-zeitbox-weiter").click();
  await expect(aktuell).toHaveCount(1);
  await expect(aktuell).toContainText("Optionen");
  await zeitboxen.getByRole("button", { name: /zurück/i }).click();
  await expect(aktuell).toContainText("Stand");
});

test("Widerruf sperrt Transkription und erhält frühere Nachweise", async ({
  page,
}) => {
  await startMitTranskription(page);
  const verlauf = page.getByTestId("planung-verlauf-eintrag");
  const vorher = await verlauf.allTextContents();
  const pruefungen = await anzahlPruefungen(page);
  await zurEinwilligung(page);
  await einwilligung(page, "b@example.org")
    .getByTestId("planung-einw-offen")
    .click();
  await zumLauf(page);
  await expect(modus(page)).toHaveAttribute("data-modus", "notizen");
  expect(await aufnahme(page)).toBeNull();
  await expect(sperre(page)).toBeVisible();
  await expect(sperre(page)).toContainText("b@example.org");
  await expect(sperre(page)).toContainText(/Zustimmung fehlt/i);
  await sperre(page).getByRole("button", { name: "Ton löschen" }).click();
  expect(await aufrufe(page)).toContainEqual([
    "meetings_delete_audio",
    { meetingId: "m_aufnahme" },
  ]);
  await expect.poll(() => anzahlPruefungen(page)).toBeGreaterThan(pruefungen);
  await expect(verlauf).toHaveCount(vorher.length + 1);
  await expect(verlauf.first()).toContainText("b@example.org");
  await expect(verlauf.first()).toContainText(/offen/i);
  await expect(
    verlauf
      .filter({ hasText: "b@example.org" })
      .filter({ hasText: /zugestimmt/i }),
  ).toHaveCount(1);
  // Auch die übrigen Nachweise müssen unverändert hinter dem Widerruf stehen.
  expect((await verlauf.allTextContents()).slice(1)).toEqual(vorher);
});

test("Ohne WAV-Position bleibt die laufende Aufnahme beim Einhängen sichtbar", async ({
  page,
}) => {
  await oeffnen(page);
  await startVorbereiten(page);
  await page.evaluate(() => {
    const { __steuerung } = window as unknown as {
      __steuerung: Record<string, unknown>;
    };
    __steuerung.meetings_recording_position = { fehlt: true };
  });
  await page.getByTestId("planung-start-los").click();
  await expect(modus(page)).toHaveAttribute("data-modus", "transkription");
  expect(await aufnahme(page)).toBe("m_aufnahme");
});

for (const fehler of [false, true]) {
  test(`Recorderabfrage ${fehler ? "gescheitert" : "ausstehend"} meldet keinen Stopp`, async ({
    page,
  }) => {
    await oeffnen(page);
    await startVorbereiten(page);
    await page.evaluate((fehler) => {
      const { __steuerung } = window as unknown as {
        __steuerung: Record<string, unknown>;
      };
      __steuerung.meetings_recording_id = { pause: !fehler, fehler };
    }, fehler);
    await page.getByTestId("planung-start-los").click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(page.getByTestId("planung-verlauf-eintrag")).toHaveCount(4);
    if (!fehler) {
      await page.waitForFunction(() => {
        const { __freigaben } = window as unknown as {
          __freigaben: Record<string, unknown[]>;
        };
        return __freigaben.meetings_recording_id?.length;
      });
    }
    await expect(modus(page)).toHaveAttribute(
      "data-modus",
      fehler ? "nicht_pruefbar" : "pruefung",
    );
    await expect(modus(page)).not.toContainText(/nur.*Notizen/i);
    const insel = page.getByTestId("planung-insel-lauf");
    if (fehler) {
      await expect(insel).toHaveText("Läuft, Modus nicht prüfbar");
      await aufnahmeGestoppt(page);
      await expect(modus(page)).toHaveAttribute("data-modus", "notizen");
    } else {
      await expect(insel).not.toContainText("nur Notizen");
      await page.evaluate(() => {
        const { __freigaben } = window as unknown as {
          __freigaben: Record<string, (() => void)[]>;
        };
        for (const weiter of __freigaben.meetings_recording_id) weiter();
      });
      await expect(modus(page)).toHaveAttribute("data-modus", "transkription");
    }
  });
}

test("Der Recorderstopp aktualisiert Lauf und Insel auch ohne neue Prüfung", async ({
  page,
}) => {
  await startMitTranskription(page);
  await aufnahmeGestoppt(page);
  await expect(modus(page)).toHaveAttribute("data-modus", "notizen");
  await expect(page.getByTestId("planung-insel-lauf")).toHaveText(
    "Läuft, nur Notizen",
  );
});

test("Späte Zustimmung startet die gestoppte Aufnahme nicht neu", async ({
  page,
}) => {
  await startMitTranskription(page);
  const verlauf = page.getByTestId("planung-verlauf-eintrag");
  const vorher = await verlauf.count();
  await hinzufuegen(page);
  await expect(page.getByTestId("planung-lauf-anwesende")).toContainText(
    "d@example.org",
  );
  await expect(modus(page)).toHaveAttribute("data-modus", "notizen");
  await expect(sperre(page)).toBeVisible();
  await expect(sperre(page)).toContainText("d@example.org");
  expect(await aufnahme(page)).toBeNull();
  await laufPerson(page, "d@example.org")
    .getByTestId("planung-lauf-zustimmen")
    .click();
  await expect(sperre(page)).toHaveCount(0);
  await expect(modus(page)).toHaveAttribute("data-modus", "notizen");
  const schreiben = (await aufrufe(page)).filter(
    ([cmd, args]) =>
      cmd === "besprechungsplanung_einwilligung_setzen" &&
      args.einwilligung.person === "d@example.org",
  );
  expect(schreiben).toHaveLength(1);
  expect(schreiben[0][1].einwilligung).toMatchObject({
    plan_id: "p_verknuepft",
    person: "d@example.org",
    state: "zugestimmt",
    channel: "muendlich_bei_start",
  });
  await expect(verlauf).toHaveCount(vorher + 1);
  await expect(verlauf.first()).toContainText("d@example.org");
  await expect(verlauf.first()).toContainText(/zugestimmt/i);
});

test("Ungültige und doppelte Personen verändern die Liste nicht", async ({
  page,
}) => {
  await startMitTranskription(page);
  const personen = page.getByTestId("planung-lauf-person");
  const vorher = await personen.allTextContents();
  const meldung = page.getByTestId("planung-lauf").getByRole("alert");
  await hinzufuegen(page, "kein-at");
  await expect(meldung).toBeVisible();
  await expect(page.getByTestId("planung-lauf-hinzu-eingabe")).toHaveAttribute(
    "aria-invalid",
    "true",
  );
  await expect(personen).toHaveCount(vorher.length);
  expect(await personen.allTextContents()).toEqual(vorher);
  await hinzufuegen(page, "a@example.org");
  await expect(meldung).toContainText(/bereits anwesend/i);
  await expect(personen).toHaveCount(vorher.length);
  expect(await personen.allTextContents()).toEqual(vorher);
});

test("Notizlauf bleibt trotz vollständiger Zustimmung ein Notizlauf", async ({
  page,
}) => {
  await oeffnen(page, true);
  // Auch B und C stimmen zu: Das Starttor könnte anschließend Transkription freigeben.
  await startVorbereiten(page);
  await page.getByTestId("planung-start-notizen").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(modus(page)).toHaveAttribute("data-modus", "notizen");
  await expect(sperre(page)).toHaveCount(0);
  await expect(page.getByTestId("planung-lauf-zustimmen")).toHaveCount(0);
  await zurEinwilligung(page);
  const zustimmung = einwilligung(page, "d@example.org").getByTestId(
    "planung-einw-zugestimmt",
  );
  await zustimmung.click();
  await expect(zustimmung).toBeDisabled();
  await zumLauf(page);
  const pruefungen = await anzahlPruefungen(page);
  await hinzufuegen(page);
  await expect(laufPerson(page, "d@example.org")).toContainText(/zugestimmt/i);
  await expect.poll(() => anzahlPruefungen(page)).toBeGreaterThan(pruefungen);
  await expect(modus(page)).toHaveAttribute("data-modus", "notizen");
  await expect(modus(page)).toContainText(/nur mit Notizen/i);
  await expect(sperre(page)).toHaveCount(0);
  await expect(page.getByTestId("planung-lauf-zustimmen")).toHaveCount(0);
});

test("Entfernen der letzten Person stoppt die Aufnahme dauerhaft", async ({
  page,
}) => {
  await startMitTranskription(page);
  const entfernen = page.getByTestId("planung-lauf-entfernen");
  await entfernen.first().click();
  await entfernen.first().click();
  await expect(entfernen).toHaveCount(1);
  expect(await aufnahme(page)).toBe("m_aufnahme");
  await entfernen.click();
  await expect(entfernen).toHaveCount(0);
  await expect(modus(page)).toHaveAttribute("data-modus", "notizen");
  expect(await aufnahme(page)).toBeNull();
  expect(
    (await aufrufe(page)).filter(([cmd]) => cmd === "meetings_stop_erwartet"),
  ).toEqual([["meetings_stop_erwartet", { meetingId: "m_aufnahme" }]]);
  await hinzufuegen(page, "a@example.org");
  await expect(entfernen).toHaveCount(1);
  await expect(sperre(page)).toHaveCount(0);
  await expect(modus(page)).toHaveAttribute("data-modus", "notizen");
  expect(await aufnahme(page)).toBeNull();
});

test("Bei fehlgeschlagenem Stopp bleibt die letzte Person im laufenden Termin", async ({
  page,
}) => {
  await startMitTranskription(page);
  const entfernen = page.getByTestId("planung-lauf-entfernen");
  await entfernen.first().click();
  await entfernen.first().click();
  await page.evaluate(() => {
    const { __steuerung } = window as unknown as {
      __steuerung: Record<string, unknown>;
    };
    __steuerung.meetings_stop_erwartet = { fehler: true };
  });
  await entfernen.click();
  await expect(
    page.getByTestId("planung-lauf").getByRole("alert"),
  ).toBeVisible();
  await expect(entfernen).toHaveCount(1);
  await expect(modus(page)).toHaveAttribute("data-modus", "transkription");
  expect(await aufnahme(page)).toBe("m_aufnahme");
});

test("Entfernen der späten Person startet keine Aufnahme", async ({ page }) => {
  await startMitTranskription(page);
  await hinzufuegen(page);
  await expect(sperre(page)).toContainText("d@example.org");
  await expect(modus(page)).toHaveAttribute("data-modus", "notizen");
  await laufPerson(page, "d@example.org")
    .getByTestId("planung-lauf-entfernen")
    .click();
  await expect(laufPerson(page, "d@example.org")).toHaveCount(0);
  await expect(page.getByTestId("planung-lauf-person")).toHaveCount(3);
  await expect(sperre(page)).toHaveCount(0);
  await expect(modus(page)).toHaveAttribute("data-modus", "notizen");
  expect(await aufnahme(page)).toBeNull();
});

test("Anzeige schließen zeigt wieder den Start", async ({ page }) => {
  await startMitTranskription(page);
  await page.getByTestId("planung-durchfuehren-schliessen").click();
  await expect(page.getByTestId("planung-durchfuehren-start")).toBeVisible();
  await expect(page.getByTestId("planung-durchfuehren-start")).toBeEnabled();
  await expect(modus(page)).toHaveCount(0);
});

test("Späte Person wird vor der Anzeige gemeldet", async ({ page }) => {
  await startMitTranskription(page);
  await page.evaluate(() => {
    (window as any).__steuerung.besprechungsplanung_anwesende_ergaenzen = {
      pause: true,
    };
  });
  await hinzufuegen(page);
  await expect
    .poll(
      async () =>
        (await aufrufe(page)).filter(
          ([cmd]) => cmd === "besprechungsplanung_anwesende_ergaenzen",
        ).length,
    )
    .toBe(1);
  expect(
    (await aufrufe(page)).filter(
      ([cmd]) => cmd === "besprechungsplanung_anwesende_ergaenzen",
    )[0][1],
  ).toEqual({
    meetingId: "m_aufnahme",
    id: "p_verknuepft",
    personen: ["d@example.org"],
  });
  await expect(page.getByTestId("planung-lauf-anwesende")).not.toContainText(
    "d@example.org",
  );
  expect(await ergaenztVon(page, "m_aufnahme")).toEqual([]);
  await page.evaluate(() => {
    (
      window as any
    ).__freigaben.besprechungsplanung_anwesende_ergaenzen.shift()();
  });
  await expect(page.getByTestId("planung-lauf-anwesende")).toContainText(
    "d@example.org",
  );
  expect(await ergaenztVon(page, "m_aufnahme")).toEqual(["d@example.org"]);
});

test("Scheiternde Meldung übernimmt die späte Person nicht", async ({
  page,
}) => {
  await startMitTranskription(page);
  await page.evaluate(() => {
    (window as any).__steuerung.besprechungsplanung_anwesende_ergaenzen = {
      fehler: true,
    };
  });
  await hinzufuegen(page);
  await expect(page.getByTestId("planung-lauf-ergaenzen-fehler")).toBeVisible();
  await expect(page.getByTestId("planung-lauf-anwesende")).not.toContainText(
    "d@example.org",
  );
  await expect(page.getByTestId("planung-lauf-person")).toHaveCount(3);
  await expect(modus(page)).toHaveAttribute("data-modus", "transkription");
  expect(await ergaenztVon(page, "m_aufnahme")).toEqual([]);
  await page.evaluate(() => {
    (window as any).__steuerung.besprechungsplanung_anwesende_ergaenzen = {};
  });
  await hinzufuegen(page);
  await expect(page.getByTestId("planung-lauf-anwesende")).toContainText(
    "d@example.org",
  );
  await expect(page.getByTestId("planung-lauf-ergaenzen-fehler")).toHaveCount(
    0,
  );
  expect(await ergaenztVon(page, "m_aufnahme")).toEqual(["d@example.org"]);
});

test("Personen-Ids behalten ihre Groß- und Kleinschreibung", async ({
  page,
}) => {
  await startMitTranskription(page);
  await hinzufuegen(page, "id:ABC");
  const genau = (wert: RegExp) =>
    page.getByTestId("planung-lauf-person").filter({ hasText: wert });
  await expect(genau(/id:ABC/)).toHaveCount(1);
  await hinzufuegen(page, "id:abc");
  await expect(genau(/id:abc/)).toHaveCount(1);
  await expect(genau(/id:ABC/)).toHaveCount(1);
  await expect(page.getByTestId("planung-lauf-person")).toHaveCount(5);
  expect(
    (await aufrufe(page))
      .filter(([cmd]) => cmd === "besprechungsplanung_anwesende_ergaenzen")
      .map(([, args]) => args),
  ).toEqual([
    { meetingId: "m_aufnahme", id: "p_verknuepft", personen: ["id:ABC"] },
    { meetingId: "m_aufnahme", id: "p_verknuepft", personen: ["id:abc"] },
  ]);
  expect(await ergaenztVon(page, "m_aufnahme")).toEqual(["id:ABC", "id:abc"]);
});

// lva#1217: Die Planungsseite hat keine RecorderCard. Beendet das Tor die Aufnahme,
// meldet das Panel es selbst und zeigt nur noch Notizen.
test("Sperre durch das Einwilligungs-Tor erscheint im laufenden Termin", async ({
  page,
}) => {
  await startMitTranskription(page);
  expect(await aufnahme(page)).toBe("m_aufnahme");
  await page.evaluate(() => (window as any).__torSperre());
  await expect(modus(page)).toHaveAttribute("data-modus", "notizen");
  const meldung = page.getByTestId("planung-lauf").getByRole("alert");
  await expect(meldung).toContainText("Aufnahme wurde beendet");
  await expect(meldung).not.toContainText("nur_notizen");
});
