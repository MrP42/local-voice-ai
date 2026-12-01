import { test, expect, type Locator, type Page } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { installRecMock, openRecordings, pickMeeting } from "./recLayoutMock";

// lva#1026 (Y4): schwebende Wiedergabe-Leiste. Sie erscheint erst beim Abspielen, zeigt
// dieselben <audio> wie die Spur-Player der Spalte „Bedienung“ (ein Zustand, keine
// zweite Quelle), Klick auf eine Transkriptzeile oder eine Zeitmarke im Protokoll spielt
// ab dort, die laufende Zeile ist hervorgehoben. Belege (1440/390 px, hell/dunkel) nach
// docs/vorschau/aufnahmen-ruhig/, wenn LV_SHOT_DIR gesetzt ist; sonst nach test-results/.

const SHOT_DIR = process.env.LV_SHOT_DIR ?? "test-results/aufnahmen-ruhig";
mkdirSync(SHOT_DIR, { recursive: true });

/** Stille WAV (8 kHz, 8 bit, mono). */
const wav = (seconds: number) => {
  const rate = 8000;
  const n = rate * seconds;
  const b = Buffer.alloc(44 + n, 128);
  b.write("RIFF", 0);
  b.writeUInt32LE(36 + n, 4);
  b.write("WAVE", 8);
  b.write("fmt ", 12);
  b.writeUInt32LE(16, 16);
  b.writeUInt16LE(1, 20);
  b.writeUInt16LE(1, 22);
  b.writeUInt32LE(rate, 24);
  b.writeUInt32LE(rate, 28);
  b.writeUInt16LE(1, 32);
  b.writeUInt16LE(8, 34);
  b.write("data", 36);
  b.writeUInt32LE(n, 40);
  return b;
};
/** 35:14, beide Spuren gleich lang. */
const AUDIO = wav(2114);

const MINUTES = [
  "# Protokoll: Kundentermin Stadtwerke",
  "",
  "## Ergebnisse",
  "- Lastspitzen liegen werktags zwischen 07:30 und 09:00 Uhr [2:00].",
  "- Ein Speicher mit 400 kWh kappt rund ein Drittel der Spitzen [5:52].",
].join("\n");

/**
 * Attrappe mit zwei Spuren an m2 (Mikrofon und Gegenseite), Audio mit Range-Antworten
 * (sonst lässt Chromium nicht springen) und einem Protokoll mit Zeitmarken.
 */
const install = async (page: Page, theme: "light" | "dark" = "light") => {
  await page.route("**/y4-audio/*", (r) => {
    const range = r.request().headers()["range"];
    if (range) {
      const m = /bytes=(\d+)-(\d*)/.exec(range)!;
      const s = +m[1];
      const e = m[2] ? +m[2] : AUDIO.length - 1;
      return r.fulfill({
        status: 206,
        body: AUDIO.subarray(s, e + 1),
        headers: {
          "Content-Type": "audio/wav",
          "Accept-Ranges": "bytes",
          "Content-Range": `bytes ${s}-${e}/${AUDIO.length}`,
        },
      });
    }
    return r.fulfill({
      body: AUDIO,
      headers: { "Content-Type": "audio/wav", "Accept-Ranges": "bytes" },
    });
  });
  await installRecMock(page);
  await page.addInitScript(
    ({ theme, minutes }) => {
      const w = window as any;
      w.__settings.theme = theme;
      const m2 = w.__meetings.find((m: { id: string }) => m.id === "m2");
      Object.assign(m2, {
        source: "recording",
        mic_audio_path: "/y4-audio/mic.wav",
        system_audio_path: "/y4-audio/system.wav",
      });
      w.__documents[0].body = minutes;
      w.__minutesMeta = null;
    },
    { theme, minutes: MINUTES },
  );
};

const openM2 = async (page: Page, width = 1440, height = 900) => {
  await openRecordings(page, width, height);
  await pickMeeting(page, "m2");
  await expect(page.locator('[data-segment-index="0"]')).toBeVisible();
  // Beide Spuren haben ihre Länge gelesen (Metadaten).
  await expect(
    page.getByTestId("rec-player-system").getByRole("slider", { includeHidden: true }),
  ).toHaveAttribute("aria-valuetext", "0:00 von 35:14");
};

const dock = (page: Page) => page.getByTestId("play-dock");
const dockRegion = (page: Page) =>
  page.getByRole("region", { name: "Wiedergabe", exact: true });
const dockSlider = (page: Page) =>
  dockRegion(page).getByRole("slider", { name: "Wiedergabeposition" });
const dockToggle = (page: Page) => page.getByTestId("play-dock-toggle");
const row = (page: Page, index: number) =>
  page.locator(`[data-segment-index="${index}"]`);
const columnPlayer = (page: Page, track: "mic" | "system") =>
  page.getByTestId(track === "mic" ? "rec-player" : "rec-player-system");
const askButton = (page: Page) => page.getByTestId("status-ask");
const askFloat = (page: Page) =>
  page.getByRole("dialog", { name: "Fragen stellen" });

/** Haben zwei Rechtecke eine gemeinsame Fläche? */
const overlaps = (
  a: { x: number; y: number; width: number; height: number },
  b: { x: number; y: number; width: number; height: number },
) =>
  a.x < b.x + b.width &&
  b.x < a.x + a.width &&
  a.y < b.y + b.height &&
  b.y < a.y + a.height;

const noHorizontalOverflow = (page: Page) =>
  page.evaluate(
    () =>
      document.scrollingElement!.scrollWidth <= window.innerWidth &&
      Array.from(
        document.querySelectorAll<HTMLElement>('[data-testid="play-dock"] *'),
      ).every((el) => el.getBoundingClientRect().right <= window.innerWidth),
  );

/** Text der Zeile (ohne Zeitmarke und Sprecher). */
const rowText = (page: Page, index: number): Locator =>
  row(page, index).locator("p");

test.describe("Wiedergabe-Leiste (1440 px)", () => {
  test("erscheint beim Klick auf eine Zeile, zeigt denselben Zustand wie die Spalte und hält beim Schließen an", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    // Anfangs keine Leiste und keine hervorgehobene Zeile.
    await expect(dock(page)).toHaveCount(0);
    await expect(page.locator("[data-playing]")).toHaveCount(0);

    // Zeile 4 (2:00, Gegenseite) anklicken: spielt dort, Leiste offen.
    await rowText(page, 4).click();
    await expect(dock(page)).toBeVisible();
    await expect(dock(page)).toHaveAttribute("data-playing", "true");
    await expect(dock(page)).toHaveAttribute("data-track", "system");
    await expect(dockSlider(page)).toHaveAttribute(
      "aria-valuetext",
      /^2:0\d von 35:14$/,
    );
    await expect(row(page, 4)).toHaveAttribute("data-playing", "true");
    await expect(
      page.locator("[data-playing='true'][data-segment-index]"),
    ).toHaveCount(1);
    // Spurumschalter zeigt „Gegenseite“ gewählt.
    const tracks = page.getByRole("group", { name: "Tonspur" });
    await expect(
      tracks.getByRole("button", { name: "Gegenseite" }),
    ).toHaveAttribute("aria-pressed", "true");
    await expect(tracks.getByRole("button", { name: "Ich" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
    // Die Spalte „Bedienung“ zeigt dasselbe: die Gegenseite spielt, das Mikrofon nicht.
    await expect(
      columnPlayer(page, "system").getByRole("button", { name: "Pause", includeHidden: true }),
    ).toBeHidden();
    await expect(
      columnPlayer(page, "mic").getByRole("button", { name: "Wiedergabe", includeHidden: true }),
    ).toBeHidden();

    // Pause und Weiter über die Leiste; die Spalte folgt.
    await dockToggle(page).click();
    await expect(dock(page)).toHaveAttribute("data-playing", "false");
    await expect(dockToggle(page)).toHaveAccessibleName("Abspielen");
    await expect(
      columnPlayer(page, "system").getByRole("button", { name: "Wiedergabe", includeHidden: true }),
    ).toBeHidden();
    await dockToggle(page).click();
    await expect(dock(page)).toHaveAttribute("data-playing", "true");
    await expect(
      columnPlayer(page, "system").getByRole("button", { name: "Pause", includeHidden: true }),
    ).toBeHidden();
    // Bedient wird nur noch die Leiste; die Audioquelle folgt.
    await dockToggle(page).click();
    await expect(dock(page)).toHaveAttribute("data-playing", "false");

    // Zeitstrahl per Tastatur (wie am Spur-Player, lva#293); die Spalte zeigt dieselbe Zeit.
    const slider = dockSlider(page);
    await slider.focus();
    await page.keyboard.press("Home");
    await expect(slider).toHaveAttribute("aria-valuetext", "0:00 von 35:14");
    await page.keyboard.press("PageUp");
    await page.keyboard.press("ArrowRight");
    await expect(slider).toHaveAttribute("aria-valuetext", "0:35 von 35:14");
    await expect(
      columnPlayer(page, "system").getByRole("slider", { includeHidden: true }),
    ).toHaveAttribute("aria-valuetext", "0:35 von 35:14");
    await page.keyboard.press("ArrowLeft");
    await expect(slider).toHaveAttribute("aria-valuetext", "0:30 von 35:14");
    // Alt+Pfeil gehört dem System.
    await page.keyboard.press("Alt+ArrowRight");
    await expect(slider).toHaveAttribute("aria-valuetext", "0:30 von 35:14");
    await page.keyboard.press("End");
    await expect(slider).toHaveAttribute("aria-valuetext", "35:14 von 35:14");
    await page.keyboard.press("PageDown");
    await expect(slider).toHaveAttribute("aria-valuetext", "34:44 von 35:14");
    // Die hervorgehobene Zeile folgt der Zeit (letzte Zeile ab 28:35).
    await expect(row(page, 59)).toHaveAttribute("data-playing", "true");

    // Zeitstrahl per Maus: Klick in die Mitte springt dorthin.
    const box = (await slider.boundingBox())!;
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
    await expect(slider).toHaveAttribute(
      "aria-valuetext",
      /^1[78]:\d\d von 35:14$/,
    );

    // ±10/30 s.
    await page.keyboard.press("Home");
    await dockRegion(page)
      .getByRole("button", { name: "30 Sekunden vor" })
      .click();
    await expect(slider).toHaveAttribute("aria-valuetext", "0:30 von 35:14");
    await dockRegion(page)
      .getByRole("button", { name: "10 Sekunden zurück" })
      .click();
    await expect(slider).toHaveAttribute("aria-valuetext", "0:20 von 35:14");

    // Tempo (Menü, per Tastatur): gilt für beide Spuren, die Spalte zeigt es.
    const rateButton = dockRegion(page).getByRole("button", {
      name: "Wiedergabetempo 1×",
    });
    await rateButton.focus();
    await page.keyboard.press("ArrowUp");
    const rates = page.getByRole("menu", { name: "Wiedergabetempo" });
    await expect(
      rates.getByRole("menuitemradio", { name: "1×" }),
    ).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("ArrowDown");
    await expect(
      rates.getByRole("menuitemradio", { name: "1.5×" }),
    ).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(rates).toHaveCount(0);
    await expect(
      dockRegion(page).getByRole("button", { name: "Wiedergabetempo 1.5×" }),
    ).toBeFocused();
    await expect(
      columnPlayer(page, "system").getByRole("button", {
        name: "Playback speed", includeHidden: true,
      }),
    ).toHaveText("1.5×");
    await expect(
      columnPlayer(page, "mic").getByRole("button", { name: "Playback speed", includeHidden: true }),
    ).toHaveText("1.5×");
    // Per Maus zurück auf 1×.
    await dockRegion(page)
      .getByRole("button", { name: "Wiedergabetempo 1.5×" })
      .click();
    await rates.getByRole("menuitemradio", { name: "1×" }).click();
    await expect(
      columnPlayer(page, "mic").getByRole("button", { name: "Playback speed", includeHidden: true }),
    ).toHaveText("1×");
    await dockRegion(page)
      .getByRole("button", { name: "Wiedergabetempo 1×" })
      .click();
    await rates.getByRole("menuitemradio", { name: "1.5×" }).click();

    // Spurwechsel: dieselbe Stelle auf der anderen Spur; beim Abspielen läuft nur eine.
    await dockToggle(page).click();
    await expect(dock(page)).toHaveAttribute("data-playing", "true");
    await tracks.getByRole("button", { name: "Ich" }).click();
    await expect(dock(page)).toHaveAttribute("data-track", "mic");
    await expect(tracks.getByRole("button", { name: "Ich" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(dock(page)).toHaveAttribute("data-playing", "true");
    await expect(
      columnPlayer(page, "mic").getByRole("button", { name: "Pause", includeHidden: true }),
    ).toBeHidden();
    await expect(
      columnPlayer(page, "system").getByRole("button", { name: "Wiedergabe", includeHidden: true }),
    ).toBeHidden();
    await expect(dockSlider(page)).toHaveAttribute(
      "aria-valuetext",
      /^0:2\d von 35:14$/,
    );
    const playing = await page.evaluate(
      () =>
        Array.from(document.querySelectorAll("audio")).filter((a) => !a.paused)
          .length,
    );
    expect(playing).toBe(1);

    // Schließen hält an und blendet aus.
    await page.getByRole("button", { name: "Wiedergabe schließen" }).click();
    await expect(dock(page)).toHaveCount(0);
    await expect(page.locator("[data-playing]")).toHaveCount(0);
    await expect(
      columnPlayer(page, "mic").getByRole("button", { name: "Wiedergabe", includeHidden: true }),
    ).toBeHidden();
    const stillPlaying = await page.evaluate(
      () =>
        Array.from(document.querySelectorAll("audio")).filter((a) => !a.paused)
          .length,
    );
    expect(stillPlaying).toBe(0);

    // Mehr oeffnet dieselbe Leiste wieder, ohne automatisch abzuspielen.
    await page.getByTestId("meeting-menu").click();
    await page.getByTestId("menu-playback").click();
    await expect(dock(page)).toBeVisible();
    await expect(dock(page)).toHaveAttribute("data-track", "mic");
  });

  test("Textauswahl springt nicht; Zeitmarke und Protokoll-Zeitmarke spielen ab", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);

    // Ziehen über den Text einer Zeile wählt aus und spielt nicht.
    const text = rowText(page, 6);
    const tb = (await text.boundingBox())!;
    await page.mouse.move(tb.x + 4, tb.y + 8);
    await page.mouse.down();
    await page.mouse.move(tb.x + Math.min(160, tb.width - 4), tb.y + 8, {
      steps: 6,
    });
    await page.mouse.up();
    expect(
      await page.evaluate(() => window.getSelection()!.toString().length),
    ).toBeGreaterThan(0);
    await page.waitForTimeout(500);
    await expect(dock(page)).toHaveCount(0);

    // Doppelklick (Wort auswählen) springt ebenso nicht.
    await text.dblclick({ position: { x: 20, y: 6 } });
    await page.waitForTimeout(500);
    await expect(dock(page)).toHaveCount(0);

    // Die Zeitmarke der Zeile (Tastatur: Enter) spielt sofort ab.
    await row(page, 2).locator('[data-act="seek"]').focus();
    await page.keyboard.press("Enter");
    await expect(dock(page)).toBeVisible();
    await expect(dockSlider(page)).toHaveAttribute(
      "aria-valuetext",
      /^1:0\d von 35:14$/,
    );
    await expect(row(page, 2)).toHaveAttribute("data-playing", "true");
    await page.getByRole("button", { name: "Wiedergabe schließen" }).click();
    await expect(dock(page)).toHaveCount(0);

    // Zeitmarke im Protokoll: spielt ab dort und öffnet die Leiste.
    await page
      .getByTestId("rec-detail-head")
      .getByRole("tab", { name: "Protokoll", exact: true })
      .click();
    const mark = page.getByRole("button", { name: "Ab 5:52 abspielen" });
    await expect(mark).toBeVisible();
    await mark.click();
    await expect(dock(page)).toBeVisible();
    await expect(dockSlider(page)).toHaveAttribute(
      "aria-valuetext",
      /^5:5\d von 35:14$/,
    );
  });

  // lva#1058: Tempo im Spur-Player der Spalte gilt auch nach dem Wechsel zur Gegenseite.
  test("Tempo im Spur-Player der Spalte gilt auch für die andere Spur", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    const micRate = columnPlayer(page, "mic").getByRole("button", {
      name: "Playback speed",
    });
    await micRate.click();
    await page
      .getByRole("option", { name: "1.5×" })
      .evaluate((el: HTMLElement) => el.click());
    await expect(micRate).toHaveText("1.5×");
    // Gegenseite und die Audio-Elemente beider Spuren ziehen nach.
    await expect(
      columnPlayer(page, "system").getByRole("button", {
        name: "Playback speed",
      }),
    ).toHaveText("1.5×");
    await expect
      .poll(() =>
        page.evaluate(() =>
          Array.from(document.querySelectorAll("audio")).map(
            (a) => a.playbackRate,
          ),
        ),
      )
      .toEqual([1.5, 1.5]);
    // Über die Leiste zur Gegenseite wechseln: sie spielt mit 1.5×.
    await rowText(page, 0).click();
    await expect(dock(page)).toBeVisible();
    await dockRegion(page)
      .getByRole("group", { name: "Tonspur" })
      .getByRole("button", { name: "Gegenseite" })
      .click();
    await expect(
      dockRegion(page).getByRole("button", { name: "Wiedergabetempo 1.5×" }),
    ).toBeVisible();
  });

  // lva#1058: ein langsamer Doppelklick (zweiter Klick nach 250 ms, innerhalb der
  // Doppelklickzeit) wählt aus und springt nicht.
  test("langsamer Doppelklick auf eine Zeile springt nicht", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    const box = (await rowText(page, 6).boundingBox())!;
    const x = box.x + 20;
    const y = box.y + 6;
    await page.mouse.move(x, y);
    await page.mouse.down({ clickCount: 1 });
    await page.mouse.up({ clickCount: 1 });
    await page.waitForTimeout(400);
    await page.mouse.down({ clickCount: 2 });
    await page.mouse.up({ clickCount: 2 });
    await page.waitForTimeout(800);
    await expect(dock(page)).toHaveCount(0);
    // Ein einzelner Klick spielt weiterhin ab.
    await rowText(page, 6).click();
    await expect(dock(page)).toBeVisible();
  });

  test("gleichzeitig mit dem Fragen-Feld bedienbar, ohne Überdeckung", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await askButton(page).click();
    await expect(askFloat(page)).toBeVisible();
    await rowText(page, 4).click();
    await expect(dock(page)).toBeVisible();
    const d = (await dock(page).boundingBox())!;
    const a = (await askFloat(page).boundingBox())!;
    expect(overlaps(d, a)).toBe(false);
    // Die Leiste steht über der Statuszeile.
    const status = (await page.getByTestId("rec-status-line").boundingBox())!;
    expect(d.y + d.height).toBeLessThanOrEqual(status.y);
    // Beide bedienbar: Pause in der Leiste, Text ins Fragen-Feld.
    await dockToggle(page).click();
    await expect(dock(page)).toHaveAttribute("data-playing", "false");
    const question = askFloat(page).getByRole("textbox", {
      name: "Frage",
      exact: true,
    });
    await question.fill("Wann liegen die Lastspitzen?");
    await expect(question).toHaveValue("Wann liegen die Lastspitzen?");
    // Schließen der Leiste gibt dem Feld den Platz zurück.
    await page.getByRole("button", { name: "Wiedergabe schließen" }).click();
    await expect(dock(page)).toHaveCount(0);
    const a2 = (await askFloat(page).boundingBox())!;
    expect(a2.y + a2.height).toBeGreaterThan(a.y + a.height);
  });
});

test.describe("Schmal (390 px)", () => {
  test("Leiste ohne Überlauf, über der Statuszeile, neben dem Fragen-Feld", async ({
    page,
  }) => {
    await install(page);
    await openM2(page, 390, 844);
    await expect(dock(page)).toHaveCount(0);
    await rowText(page, 1).click();
    await expect(dock(page)).toBeVisible();
    await expect(row(page, 1)).toHaveAttribute("data-playing", "true");
    const view = page.viewportSize()!;
    const d = (await dock(page).boundingBox())!;
    expect(d.x).toBeGreaterThanOrEqual(0);
    expect(d.x + d.width).toBeLessThanOrEqual(view.width);
    expect(await noHorizontalOverflow(page)).toBe(true);
    const status = (await page.getByTestId("rec-status-line").boundingBox())!;
    expect(d.y + d.height).toBeLessThanOrEqual(status.y);
    // Alle Bedienelemente sichtbar (zwei Zeilen bei zwei Spuren).
    for (const name of [
      "Ich",
      "Gegenseite",
      "10 Sekunden zurück",
      "Pause",
      "30 Sekunden vor",
      "Wiedergabe schließen",
    ]) {
      await expect(
        dockRegion(page).getByRole("button", { name }),
      ).toBeVisible();
    }
    await expect(dockSlider(page)).toBeVisible();

    await askButton(page).click();
    await expect(askFloat(page)).toBeVisible();
    const a = (await askFloat(page).boundingBox())!;
    const d2 = (await dock(page).boundingBox())!;
    expect(overlaps(d2, a)).toBe(false);
    expect(a.x + a.width).toBeLessThanOrEqual(view.width);
    expect(await noHorizontalOverflow(page)).toBe(true);
    await dockToggle(page).click();
    await expect(dock(page)).toHaveAttribute("data-playing", "false");
    await askFloat(page)
      .getByRole("textbox", { name: "Frage", exact: true })
      .fill("Und der Leistungspreis?");
  });
});

test.describe("Belege für die Abnahme", () => {
  const VIEWS = [
    { label: "1440", width: 1440, height: 900 },
    { label: "390", width: 390, height: 844 },
  ] as const;
  for (const theme of ["light", "dark"] as const) {
    for (const view of VIEWS) {
      const suffix = `${view.label}-${theme === "light" ? "hell" : "dunkel"}`;
      test(`Wiedergabe-Leiste und laufende Zeile (${suffix})`, async ({
        page,
      }) => {
        await install(page, theme);
        await openM2(page, view.width, view.height);
        await rowText(page, 4).click();
        await expect(dock(page)).toBeVisible();
        await dockToggle(page).click();
        await expect(dock(page)).toHaveAttribute("data-playing", "false");
        await dockSlider(page).focus();
        await page.keyboard.press("Home");
        for (let i = 0; i < 4; i++) await page.keyboard.press("PageUp");
        await expect(dockSlider(page)).toHaveAttribute(
          "aria-valuetext",
          "2:00 von 35:14",
        );
        await expect(row(page, 4)).toHaveAttribute("data-playing", "true");
        await row(page, 4).scrollIntoViewIfNeeded();
        await dockSlider(page).blur();
        await page.mouse.move(0, 0);
        await page.screenshot({
          path: join(SHOT_DIR, `y4-zeile-${suffix}.png`),
        });
        // Kontrast der Leiste und der hervorgehobenen Zeile (hell und dunkel).
        const axe = await new AxeBuilder({ page })
          .include('[data-testid="play-dock"]')
          .include('[data-playing="true"][data-segment-index]')
          .withRules(["color-contrast"])
          .analyze();
        expect(
          axe.violations.flatMap((v) => v.nodes.map((n) => n.html)),
        ).toEqual([]);

        await askButton(page).click();
        await expect(askFloat(page)).toBeVisible();
        await page.mouse.move(0, 0);
        await page.screenshot({
          path: join(SHOT_DIR, `y4-leiste-${suffix}.png`),
        });
      });
    }
  }
});
