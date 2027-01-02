import { test, expect, type Page } from "@playwright/test";
import { calls, installTauriMock } from "./calendarMock";
import { geheZu } from "./profilmenue";

// G4 (#499): Karte "Vorbereitet aus deinen letzten Notizen" an der Aufnahme zum
// Termin und die beiden Schalter unter Einstellungen > Eingabe > Besprechungen,
// gegen die Tauri-Attrappe (`window.__prep` ist die Antwort von `meeting_prep_get`).
// Erfundene Daten.

test.use({ timezoneId: "Europe/Berlin", locale: "de-DE" });

/** 29.09.2026 09:00 Ortszeit. */
const NOW = Date.parse("2026-09-29T09:00:00+02:00");
const secs = (iso: string) => Math.floor(Date.parse(iso) / 1000);

const point = (
  text: string,
  kind: string,
  meetingId: string,
  title: string,
  at: number,
) => ({ text, kind, source: { meeting_id: meetingId, title, at } });

const PREP = {
  points: [
    point(
      "Anna: Preisliste an Meyer zusenden",
      "delivery",
      "m-okt",
      "Vertrieb Oktober",
      secs("2026-09-12T10:00:00+02:00"),
    ),
    point(
      "Wer zahlt die Schulung?",
      "question",
      "m-sep",
      "Vertrieb September",
      secs("2026-09-05T10:00:00+02:00"),
    ),
  ],
  mode: "rules",
  meetings: 2,
  summarizable: false,
};

type Init = {
  /** Es gibt einen laufenden Termin (Titelvorschlag). */
  event?: boolean;
  prep?: unknown;
  /** Antwort auf den Klick "Mit KI zusammenfassen". */
  prepClick?: unknown;
  /** Verzögerung der Antwort von `meeting_prep_get` in ms. */
  prepDelay?: number;
  settings?: Record<string, unknown>;
};

const setup = async (page: Page, init: Init = {}) => {
  await page.clock.setFixedTime(NOW);
  await installTauriMock(page, "main");
  await page.addInitScript(
    ({ event, prep, prepClick, prepDelay, settings }) => {
      const w = window as any;
      if (event) {
        w.__suggest = {
          key: "ics-1:uid-1:1790589600000",
          source_id: "ics-1",
          uid: "uid-1",
          title: "Jour fixe Vertrieb",
          starts_at: Date.now() + 600_000,
          ends_at: Date.now() + 3_600_000,
          all_day: false,
          cancelled: false,
          location: null,
          join_url: null,
          description: null,
          attendees: [
            {
              email: "anna@example.org",
              name: "Anna Berg",
              organizer: true,
              is_self: false,
              partstat: null,
            },
          ],
        };
        // Y6 zeigt den Termin samt Vorbereitung unter „Als Nächstes“.
        w.__upcoming = [w.__suggest];
      }
      w.__prep = prep ?? null;
      w.__prepClick = prepClick ?? null;
      w.__prepDelay = prepDelay ?? 0;
      Object.assign(w.__settings, settings ?? {});
    },
    init,
  );
  await page.setViewportSize({ width: 1280, height: 1000 });
  await page.goto("/");
};

const openRecordings = async (page: Page) => {
  await page.getByRole("button", { name: "Gespräche", exact: true }).click();
};

test.describe("Terminvorbereitung: Karte", () => {
  const setupEnabled = (page: Page, init: Init = {}) =>
    setup(page, {
      ...init,
      settings: { meeting_prep_enabled: true, ...init.settings },
    });

  test("zeigt die Punkte mit Quelle, fragt den Termin ab und springt zur Besprechung", async ({
    page,
  }) => {
    await setupEnabled(page, { event: true, prep: PREP });
    await openRecordings(page);

    const card = page.getByTestId("prep-card");
    await expect(card).toBeVisible();
    await expect(card).toContainText("Vorbereitet aus deinen letzten Notizen");
    await expect(page.getByTestId("prep-point")).toHaveCount(2);
    await expect(page.getByTestId("prep-point").first()).toContainText(
      "Anna: Preisliste an Meyer zusenden",
    );
    await expect(page.getByTestId("prep-source").first()).toHaveText(
      "Vertrieb Oktober · 12.09.2026",
    );
    await expect(page.getByTestId("prep-mode")).toHaveText(
      "Aus deinen Notizen übernommen, wie sie dort stehen.",
    );
    // Das bloße Anzeigen meldet "view" (nie "click": das sendet der Nutzer).
    expect((await calls(page, "meeting_prep_get"))[0].args).toEqual({
      eventKey: "ics-1:uid-1:1790589600000",
      trigger: "view",
    });
    await expect(page.getByTestId("prep-summarize")).toHaveCount(0);

    // Der Sprung wechselt zu den Aufnahmen und meldet die Besprechung.
    await page.evaluate(() => {
      (window as any).__navigated = [];
      window.addEventListener("lv-navigate", (e) =>
        (window as any).__navigated.push((e as CustomEvent).detail),
      );
    });
    await page
      .getByRole("button", {
        name: "Besprechung „Vertrieb Oktober“ vom 12.09.2026 öffnen",
      })
      .click();
    expect(await page.evaluate(() => (window as any).__navigated)).toEqual([
      { section: "meetings" },
    ]);
  });

  test("mit Modell steht der Hinweis auf die Auswahl durch das Modell", async ({
    page,
  }) => {
    await setupEnabled(page, { event: true, prep: { ...PREP, mode: "model" } });
    await openRecordings(page);
    await expect(page.getByTestId("prep-mode")).toHaveText(
      "Vom gewählten Modell aus deinen Notizen ausgewählt und gekürzt.",
    );
  });

  test("klappt ein und wieder auf; Schreiben in ein Notizfeld klappt sie ein", async ({
    page,
  }) => {
    await setupEnabled(page, { event: true, prep: PREP });
    await openRecordings(page);
    const card = page.getByTestId("prep-card");
    await expect(card).toHaveAttribute("data-expanded", "true");

    await page.getByTestId("prep-toggle").click();
    await expect(card).toHaveAttribute("data-expanded", "false");
    await expect(page.getByTestId("prep-point").first()).toBeHidden();
    await page.getByTestId("prep-toggle").click();
    await expect(card).toHaveAttribute("data-expanded", "true");

    // Ein Notizfeld ausserhalb der Karte: Tippen klappt die Karte ein.
    await page.evaluate(() => {
      const area = document.createElement("textarea");
      area.setAttribute("data-testid", "fake-notes");
      document.body.appendChild(area);
    });
    await page.getByTestId("fake-notes").click();
    await page.keyboard.type("Meine erste Notiz");
    await expect(card).toHaveAttribute("data-expanded", "false");
    // Die Karte bleibt da und laesst sich wieder aufklappen.
    await page.getByTestId("prep-toggle").click();
    await expect(card).toHaveAttribute("data-expanded", "true");
  });

  test("mit Cloud-Modell: beim Anzeigen nur Regeln und ein Knopf, erst der Klick fragt das Modell", async ({
    page,
  }) => {
    await setupEnabled(page, {
      event: true,
      prep: { ...PREP, summarizable: true },
      prepClick: { ...PREP, mode: "model", summarizable: false },
    });
    await openRecordings(page);

    const button = page.getByTestId("prep-summarize");
    await expect(button).toBeVisible();
    await expect(button).toHaveText("Mit KI zusammenfassen");
    await expect(page.getByTestId("prep-mode")).toHaveText(
      "Aus deinen Notizen übernommen, wie sie dort stehen.",
    );
    // Bis hierher nur "view": es ging nichts an ein Cloud-Modell.
    const before = await calls(page, "meeting_prep_get");
    expect(before.length).toBeGreaterThan(0);
    expect(before.every((c) => (c.args as any).trigger === "view")).toBe(true);

    await button.click();
    await expect(page.getByTestId("prep-mode")).toHaveText(
      "Vom gewählten Modell aus deinen Notizen ausgewählt und gekürzt.",
    );
    await expect(page.getByTestId("prep-summarize")).toHaveCount(0);
    const all = await calls(page, "meeting_prep_get");
    expect(all.filter((c) => (c.args as any).trigger === "click")).toHaveLength(
      1,
    );
    expect(all[all.length - 1].args).toEqual({
      eventKey: "ics-1:uid-1:1790589600000",
      trigger: "click",
    });
  });

  test("Klick ohne brauchbare Zusammenfassung: die Punkte bleiben, ein Hinweis erscheint", async ({
    page,
  }) => {
    await setupEnabled(page, {
      event: true,
      prep: { ...PREP, summarizable: true },
      prepClick: { ...PREP, summarizable: false },
    });
    await openRecordings(page);
    await page.getByTestId("prep-summarize").click();
    await expect(page.getByTestId("prep-unavailable")).toHaveText(
      "Die Zusammenfassung ist gerade nicht verfügbar. Die Punkte stehen so da, wie sie in deinen Notizen stehen.",
    );
    await expect(page.getByTestId("prep-point")).toHaveCount(2);
    await expect(page.getByTestId("prep-summarize")).toHaveCount(0);
  });

  test("Y6: Vorbereitung unter Als Nächstes; Modulleiste bleibt stehen, Zugänglichkeit", async ({
    page,
  }) => {
    await setupEnabled(page, { event: true, prep: PREP, prepDelay: 800 });
    await openRecordings(page);
    const lower = page.getByTestId("rec-sessions");
    const notes = page.getByTestId("module-recent");
    await expect(lower).toBeVisible();
    const before = {
      lower: await lower.boundingBox(),
      notes: await notes.boundingBox(),
    };
    expect(before.lower).not.toBeNull();
    // Die Karte ist noch nicht da.
    await expect(page.getByTestId("prep-card")).toHaveCount(0);

    const card = page.getByTestId("prep-card");
    await expect(card).toBeVisible();
    const after = {
      lower: await lower.boundingBox(),
      notes: await notes.boundingBox(),
    };
    expect(after).toEqual(before);

    // Einklappen und Aufklappen verschieben ebenfalls nichts.
    await page.getByTestId("prep-toggle").click();
    await expect(card).toHaveAttribute("data-expanded", "false");
    expect(await notes.boundingBox()).toEqual(before.notes);
    await page.getByTestId("prep-toggle").click();
    expect(await notes.boundingBox()).toEqual(before.notes);

    // Y6: Die Karte liegt vor den Aufnahmen in „Als Nächstes“.
    const box = (await card.boundingBox())!;
    const next = (await page.getByTestId("next-up").boundingBox())!;
    expect(box.y).toBeGreaterThanOrEqual(next.y);
    expect(box.y + box.height).toBeLessThanOrEqual(next.y + next.height);

    // Zugänglichkeit: höfliche Ansage, Umschalter steuert den Inhalt.
    await expect(page.getByTestId("overview-prep-slot")).toHaveAttribute(
      "aria-live",
      "polite",
    );
    const toggle = page.getByTestId("prep-toggle");
    const controls = await toggle.getAttribute("aria-controls");
    expect(controls).toBeTruthy();
    await expect(page.locator(`[id="${controls}"]`)).toBeVisible();
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-expanded", "false");
    await expect(page.locator(`[id="${controls}"]`)).toBeHidden();
  });

  test("ohne frühere Notiz (leere Liste oder keine Antwort) erscheint nichts", async ({
    page,
  }) => {
    await setupEnabled(page, {
      event: true,
      prep: { points: [], mode: "rules", meetings: 0, summarizable: false },
    });
    await openRecordings(page);
    await expect
      .poll(async () => (await calls(page, "meeting_prep_get")).length)
      .toBeGreaterThan(0);
    await expect(page.getByTestId("prep-card")).toHaveCount(0);
  });

  test("ohne Termin gibt es keine Anfrage und keine Karte", async ({
    page,
  }) => {
    await setupEnabled(page, {
      prep: { ...PREP, meetings: 1 },
    });
    await openRecordings(page);
    await expect(
      page.getByRole("button", { name: "Aufnahme starten" }).first(),
    ).toBeVisible();
    expect(await calls(page, "meeting_prep_get")).toHaveLength(0);
    await expect(page.getByTestId("prep-card")).toHaveCount(0);
  });

  for (const enabled of [undefined, false]) {
    test(`G4 ${enabled === undefined ? "ohne Einstellung" : "ausgeschaltet"}: keine Anfrage, keine Karte`, async ({
      page,
    }) => {
      await setup(page, {
        event: true,
        prep: PREP,
        settings:
          enabled === undefined ? {} : { meeting_prep_enabled: enabled },
      });
      await openRecordings(page);
      await expect(
        page.getByRole("button", { name: "Aufnahme starten" }).first(),
      ).toBeVisible();
      expect(await calls(page, "meeting_prep_get")).toHaveLength(0);
      await expect(page.getByTestId("prep-card")).toHaveCount(0);
    });
  }
});

test.describe("Terminvorbereitung: Einstellungen", () => {
  const toggleOf = (page: Page, label: string) =>
    page
      .getByText(label, { exact: true })
      .locator("xpath=ancestor::div[.//input[@type='checkbox']][1]")
      .locator("input[type=checkbox]");

  test("Funktion und Vorab stehen auf aus; beide Schalter gehen ans Backend", async ({
    page,
  }) => {
    await setup(page);
    await geheZu(page, "Einstellungen");
    await expect(page.getByTestId("meeting-prep-settings")).toBeVisible();

    const enabled = toggleOf(page, "Vorbereitung vor dem Termin");
    const prefetch = toggleOf(page, "Termine des Tages vorab vorbereiten");
    await expect(enabled).not.toBeChecked();
    await expect(prefetch).not.toBeChecked();
    await expect(prefetch).toBeDisabled();

    await enabled.evaluate((el) => (el as HTMLInputElement).click());
    await expect(enabled).toBeChecked();
    await expect(prefetch).toBeEnabled();
    expect(
      (await calls(page, "change_meeting_prep_enabled_setting"))[0].args,
    ).toEqual({ enabled: true });

    await prefetch.evaluate((el) => (el as HTMLInputElement).click());
    await expect
      .poll(
        async () =>
          (await calls(page, "change_meeting_prep_prefetch_setting")).length,
      )
      .toBe(1);
    expect(
      (await calls(page, "change_meeting_prep_prefetch_setting"))[0].args,
    ).toEqual({ enabled: true });

    await enabled.evaluate((el) => (el as HTMLInputElement).click());
    await expect
      .poll(
        async () =>
          (await calls(page, "change_meeting_prep_enabled_setting")).length,
      )
      .toBe(2);
    expect(
      (await calls(page, "change_meeting_prep_enabled_setting"))[1].args,
    ).toEqual({ enabled: false });
    // Ohne Funktion gibt es nichts vorab zu erzeugen.
    await expect(prefetch).toBeDisabled();
  });
});

// lva#1476: Steht „vorab“ aus dem Altbestand auf an, pausiert der Kern, bis die Person antwortet.
test.describe("Terminvorbereitung: einmalige Frage zur Vorab-Erzeugung", () => {
  const CMD = "change_meeting_prep_prefetch_setting";
  const ALT = { meeting_prep_enabled: true, meeting_prep_prefetch: true };
  const band = (page: Page) => page.getByTestId("prefetch-ask");
  const stand = (page: Page) =>
    page.evaluate(() => {
      const s = (window as any).__settings;
      return [s.meeting_prep_prefetch, s.meeting_prep_prefetch_bestaetigt];
    });

  for (const [knopf, enabled] of [
    ["Ja, erlauben", true],
    ["Nein, ausschalten", false],
  ] as const) {
    test(`„${knopf}“ geht einmal an den Kern, danach ist die Frage weg`, async ({
      page,
    }) => {
      await setup(page, { settings: ALT });
      await expect(band(page)).toContainText(
        "Darf das lokale Modell offene Notizen automatisch vorab verarbeiten?",
      );
      expect(await calls(page, CMD)).toHaveLength(0);
      await band(page).getByRole("button", { name: knopf }).click();
      await expect(band(page)).toHaveCount(0);
      expect((await calls(page, CMD)).map((c) => c.args)).toEqual([
        { enabled },
      ]);
      expect(await stand(page)).toEqual([enabled, true]);
    });
  }

  for (const [fall, settings] of [
    ["bestätigt", { ...ALT, meeting_prep_prefetch_bestaetigt: true }],
    ["Vorab aus", { ...ALT, meeting_prep_prefetch: false }],
    ["Vorbereitung aus", { ...ALT, meeting_prep_enabled: false }],
  ] as const) {
    test(`keine Frage: ${fall}`, async ({ page }) => {
      await setup(page, { settings });
      await expect(
        page.getByRole("button", { name: "Gespräche", exact: true }),
      ).toBeVisible();
      await expect(band(page)).toHaveCount(0);
    });
  }

  test("Schließen ruft nichts auf; der nächste Start fragt wieder", async ({
    page,
  }) => {
    await setup(page, { settings: ALT });
    await band(page)
      .getByRole("button", { name: "Später entscheiden" })
      .click();
    await expect(band(page)).toHaveCount(0);
    expect(await calls(page, CMD)).toHaveLength(0);
    await page.reload();
    await expect(band(page)).toBeVisible();
  });

  test("Scheitert das Speichern, bleibt die Frage stehen und es gibt eine Meldung", async ({
    page,
  }) => {
    await setup(page, { settings: ALT });
    await page.evaluate(() => {
      (window as any).__prefetchError = "voll";
    });
    await band(page).getByRole("button", { name: "Ja, erlauben" }).click();
    await expect(
      page.getByText("Deine Antwort wurde nicht gespeichert."),
    ).toBeVisible();
    await expect(
      band(page).getByRole("button", { name: "Ja, erlauben" }),
    ).toBeEnabled();
  });

  test("Gespeichert, aber das Neulesen scheitert: Frage weg, keine Fehlermeldung", async ({
    page,
  }) => {
    await setup(page, { settings: ALT });
    await expect(band(page)).toBeVisible();
    await page.evaluate(() => {
      (window as any).__settingsError = "voll";
    });
    await band(page).getByRole("button", { name: "Ja, erlauben" }).click();
    await expect(band(page)).toHaveCount(0);
    await expect(
      page.getByText("Deine Antwort wurde nicht gespeichert."),
    ).toHaveCount(0);
    expect(await stand(page)).toEqual([true, true]);
  });

  test("Doppelklick antwortet nur einmal", async ({ page }) => {
    await setup(page, { settings: ALT });
    await band(page).getByRole("button", { name: "Ja, erlauben" }).dblclick();
    await expect(band(page)).toHaveCount(0);
    expect(await calls(page, CMD)).toHaveLength(1);
  });

  test("Nach „Nein“ wieder eingeschaltet: keine zweite Frage", async ({
    page,
  }) => {
    await setup(page, { settings: ALT });
    await band(page).getByRole("button", { name: "Nein, ausschalten" }).click();
    await expect(band(page)).toHaveCount(0);
    await geheZu(page, "Einstellungen");
    await page
      .getByText("Termine des Tages vorab vorbereiten", { exact: true })
      .locator("xpath=ancestor::div[.//input[@type='checkbox']][1]")
      .locator("input[type=checkbox]")
      .evaluate((el) => (el as HTMLInputElement).click());
    await expect.poll(() => stand(page)).toEqual([true, true]);
    await page.waitForTimeout(200);
    await expect(band(page)).toHaveCount(0);
  });

  test("Einschalten in den Einstellungen ist schon die Antwort", async ({
    page,
  }) => {
    await setup(page, {
      settings: { ...ALT, meeting_prep_prefetch: false },
    });
    // Merkt sich auch ein kurzes Aufblitzen der Frage.
    await page.evaluate(() => {
      const w = window as any;
      w.__gefragt = false;
      new MutationObserver(() => {
        if (document.querySelector("[data-testid=prefetch-ask]"))
          w.__gefragt = true;
      }).observe(document.body, { childList: true, subtree: true });
    });
    await geheZu(page, "Einstellungen");
    await page
      .getByText("Termine des Tages vorab vorbereiten", { exact: true })
      .locator("xpath=ancestor::div[.//input[@type='checkbox']][1]")
      .locator("input[type=checkbox]")
      .evaluate((el) => (el as HTMLInputElement).click());
    await expect.poll(() => stand(page)).toEqual([true, true]);
    await page.waitForTimeout(200);
    expect(await page.evaluate(() => (window as any).__gefragt)).toBe(false);
  });
});
