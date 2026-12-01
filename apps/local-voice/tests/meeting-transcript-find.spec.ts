import { test, expect, type Page } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { installRecMock, openRecordings, pickMeeting } from "./recLayoutMock";

// lva#1030 (Y8): Suche im Transkript einer geöffneten Aufnahme. Strg+F (macOS ⌘F) und das
// Suchsymbol rechts im Reiterband öffnen eine Suchzeile über dem Transkript; Treffer
// werden im Text markiert (nicht gefiltert), Enter/Umschalt+Enter springen umlaufend,
// Esc schließt. Belege (1440/390 px, hell/dunkel) nach docs/vorschau/aufnahmen-ruhig/,
// wenn LV_SHOT_DIR gesetzt ist; sonst nach test-results/.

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

/** Füllzeilen ohne Suchwort (synthetisch). */
const FILLER = [
  "Wir sehen uns die Zahlen vom letzten Quartal noch einmal an.",
  "Die Termine stehen im Kalender, die Räume sind reserviert.",
  "Bis Montag kläre ich die offenen Fragen mit dem Team.",
  "Das Budget reicht für zwei weitere Monate.",
  "Die Rückmeldungen kommen gesammelt per E-Mail.",
  "Danach entscheiden wir über den nächsten Schritt.",
];
/** Zeilen mit Treffern für „Schulung“ (fünf), dazu Umlaute und ß. */
const HITS: Record<number, string> = {
  2: "Ich brauche vorher die Liste der Teilnehmenden für die Schulung.",
  15: "Die SCHULUNG legen wir in die Woche davor, zwei Termine mit je neunzig Minuten.",
  31: "Sollen die Führungskräfte eine eigene schulung bekommen?",
  44: "Die Straße vor dem Schulungsraum ist am Dienstag gesperrt.",
  58: "Zum Schluss: die Schulung dauert neunzig Minuten.",
};
const LINE_COUNT = 60;
const segments = (count: number, text?: (i: number) => string) =>
  Array.from({ length: count }, (_, i) => ({
    segment_index: i,
    text: text ? text(i) : (HITS[i] ?? FILLER[i % FILLER.length]),
    start_ms: i * 29_000 + 4_000,
    end_ms: i * 29_000 + 28_000,
    channel: i % 2,
    speaker_index: null,
  }));

/**
 * Attrappe mit zwei Spuren an m2 (Mikrofon und Gegenseite, Audio mit Range-Antworten,
 * sonst lässt Chromium nicht springen) und einem Transkript mit bekannten Treffern.
 */
const install = async (
  page: Page,
  options: { theme?: "light" | "dark"; lines?: unknown[] } = {},
) => {
  await page.route("**/y8-audio/*", (r) => {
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
    ({ theme, lines }) => {
      const w = window as any;
      w.__settings.theme = theme;
      w.__segments = lines;
      const m2 = w.__meetings.find((m: { id: string }) => m.id === "m2");
      Object.assign(m2, {
        source: "recording",
        mic_audio_path: "/y8-audio/mic.wav",
        system_audio_path: "/y8-audio/system.wav",
      });
    },
    {
      theme: options.theme ?? "light",
      lines: options.lines ?? segments(LINE_COUNT),
    },
  );
};

const openM2 = async (page: Page, width = 1440, height = 900) => {
  await openRecordings(page, width, height);
  await pickMeeting(page, "m2");
  await expect(page.locator('[data-segment-index="0"]')).toBeVisible();
};

const bar = (page: Page) =>
  page.getByRole("search", { name: "Suche im Transkript" });
const input = (page: Page) =>
  bar(page).getByRole("textbox", { name: "Suchbegriff" });
const status = (page: Page) => page.getByTestId("transcript-find-status");
const toggle = (page: Page) =>
  page.getByRole("button", { name: "Im Transkript suchen" });
const marks = (page: Page) => page.locator("[data-find-hit]");
const currentMark = (page: Page) => page.locator('[data-find-current="true"]');
const row = (page: Page, index: number) =>
  page.locator(`[data-segment-index="${index}"]`);
const centerTab = (page: Page, name: string) =>
  page.getByTestId("rec-detail-head").getByRole("tab", { name, exact: true });
const dock = (page: Page) => page.getByTestId("play-dock");

type Box = { x: number; y: number; width: number; height: number };
const overlaps = (a: Box, b: Box) =>
  a.x < b.x + b.width &&
  b.x < a.x + a.width &&
  a.y < b.y + b.height &&
  b.y < a.y + a.height;

/** Der aktuelle Treffer steht ganz im sichtbaren Teil des Transkripts, frei von Leiste und Statuszeile. */
const expectCurrentInView = async (page: Page) => {
  const mark = (await currentMark(page).boundingBox())!;
  const scroller = (await page.getByTestId("transcript-scroll").boundingBox())!;
  expect(mark.y).toBeGreaterThanOrEqual(scroller.y - 1);
  expect(mark.y + mark.height).toBeLessThanOrEqual(
    scroller.y + scroller.height + 1,
  );
  const view = page.viewportSize()!;
  expect(mark.y).toBeGreaterThanOrEqual(0);
  expect(mark.y + mark.height).toBeLessThanOrEqual(view.height);
  const line = await page.getByTestId("rec-status-line").boundingBox();
  if (line) expect(overlaps(mark, line)).toBe(false);
  if ((await dock(page).count()) > 0) {
    const d = (await dock(page).boundingBox())!;
    expect(overlaps(mark, d)).toBe(false);
  }
  // Auch der feste Kopf (Titel, Reiter) und die Suchzeile verdecken ihn nicht.
  const head = (await page.getByTestId("rec-detail-head").boundingBox())!;
  expect(overlaps(mark, head)).toBe(false);
  const b = (await page.getByTestId("transcript-find").boundingBox())!;
  expect(overlaps(mark, b)).toBe(false);
};

test.describe("Suche im Transkript (1440 px)", () => {
  test("Strg+F öffnet, zählt, Enter und Umschalt+Enter laufen um, Esc schließt und gibt den Fokus zurück", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await expect(bar(page)).toHaveCount(0);
    // Auslöser: der Fokus steht auf dem Reiter Transkript.
    await centerTab(page, "Transkript").focus();
    await page.keyboard.press("Control+f");
    await expect(bar(page)).toBeVisible();
    await expect(input(page)).toBeFocused();
    // Die Suchzeile steht über dem Transkript, unter dem Reiterband.
    const head = (await page.getByTestId("rec-detail-head").boundingBox())!;
    const b = (await bar(page).boundingBox())!;
    const scroller = (await page
      .getByTestId("transcript-scroll")
      .boundingBox())!;
    expect(b.y).toBeGreaterThanOrEqual(head.y + head.height - 1);
    expect(b.y + b.height).toBeLessThanOrEqual(scroller.y + 1);

    await page.keyboard.type("Schulung");
    await expect(status(page)).toHaveText("1 von 5");
    await expect(status(page)).toHaveAttribute("aria-live", "polite");
    await expect(marks(page)).toHaveCount(5);
    await expect(currentMark(page)).toHaveCount(1);
    await expect(row(page, 2).locator('[data-find-current="true"]')).toHaveText(
      "Schulung",
    );
    // Markiert, nicht gefiltert: alle Zeilen bleiben.
    await expect(page.locator("[data-segment-index]")).toHaveCount(LINE_COUNT);

    // Umschalt+Enter vom ersten Treffer: zum letzten (umlaufend), er rollt in den Blick.
    await page.keyboard.press("Shift+Enter");
    await expect(status(page)).toHaveText("5 von 5");
    await expect(row(page, 58).locator("[data-find-current]")).toHaveCount(1);
    await expectCurrentInView(page);
    // Enter vom letzten: zurück zum ersten.
    await page.keyboard.press("Enter");
    await expect(status(page)).toHaveText("1 von 5");
    await expectCurrentInView(page);
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await expect(status(page)).toHaveText("3 von 5");
    await expect(row(page, 31).locator("[data-find-current]")).toHaveText(
      "schulung",
    );
    await expectCurrentInView(page);
    // Die Knöpfe tun dasselbe.
    await bar(page).getByRole("button", { name: "Nächster Treffer" }).click();
    await expect(status(page)).toHaveText("4 von 5");
    await expect(row(page, 44).locator("[data-find-current]")).toHaveText(
      "Schulung",
    );
    await expectCurrentInView(page);
    await bar(page).getByRole("button", { name: "Vorheriger Treffer" }).click();
    await bar(page).getByRole("button", { name: "Vorheriger Treffer" }).click();
    await bar(page).getByRole("button", { name: "Vorheriger Treffer" }).click();
    await bar(page).getByRole("button", { name: "Vorheriger Treffer" }).click();
    await expect(status(page)).toHaveText("5 von 5");
    await expectCurrentInView(page);

    // Esc schließt, nimmt die Markierungen weg und gibt den Fokus zurück.
    await input(page).press("Escape");
    await expect(bar(page)).toHaveCount(0);
    await expect(marks(page)).toHaveCount(0);
    await expect(centerTab(page, "Transkript")).toBeFocused();
    // Text der Zeile unverändert.
    await expect(row(page, 15).locator("p")).toHaveText(HITS[15]);
  });

  test("Symbol im Reiterband öffnet und schließt; Esc gibt den Fokus ans Symbol zurück", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    const button = toggle(page);
    await expect(button).toHaveAttribute("aria-expanded", "false");
    await expect(button).toHaveAttribute("aria-keyshortcuts", "Control+F");
    // Rechts im Reiterband, auf Höhe der Reiter.
    const tabs = (await page
      .getByTestId("rec-detail-head")
      .getByRole("tablist")
      .boundingBox())!;
    const icon = (await button.boundingBox())!;
    expect(icon.x).toBeGreaterThan(tabs.x + tabs.width - 1);
    expect(icon.y + icon.height / 2).toBeGreaterThan(tabs.y);
    expect(icon.y + icon.height / 2).toBeLessThan(tabs.y + tabs.height);

    await button.click();
    await expect(bar(page)).toBeVisible();
    await expect(input(page)).toBeFocused();
    await expect(button).toHaveAttribute("aria-expanded", "true");
    await input(page).fill("schulung");
    await expect(status(page)).toHaveText("1 von 5");
    await page.keyboard.press("Escape");
    await expect(bar(page)).toHaveCount(0);
    await expect(button).toBeFocused();
    await expect(button).toHaveAttribute("aria-expanded", "false");

    // Wieder öffnen: die letzte Anfrage steht ausgewählt im Feld, die Treffer sind da.
    await button.click();
    await expect(input(page)).toHaveValue("schulung");
    await expect(status(page)).toHaveText("1 von 5");
    expect(
      await input(page).evaluate(
        (el: HTMLInputElement) => el.selectionEnd! - el.selectionStart!,
      ),
    ).toBe("schulung".length);
    // Ein zweiter Klick schließt; der Schließen-Knopf ebenso.
    await button.click();
    await expect(bar(page)).toHaveCount(0);
    await expect(marks(page)).toHaveCount(0);
    await button.click();
    await bar(page).getByRole("button", { name: "Suche schließen" }).click();
    await expect(bar(page)).toHaveCount(0);
    await expect(button).toBeFocused();
  });

  test("Groß/Klein und Umlaute egal; nur gesprochener Text, keine Zeitmarken und Sprecher", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await page.keyboard.press("Control+f");
    await input(page).fill("SCHULUNG");
    await expect(status(page)).toHaveText("1 von 5");
    // Ohne Umlaute getippt findet die Schreibweise mit Umlauten (und umgekehrt).
    await input(page).fill("fuhrungskrafte");
    await expect(status(page)).toHaveText("1 von 1");
    await expect(currentMark(page)).toHaveText("Führungskräfte");
    await input(page).fill("STRASSE");
    await expect(status(page)).toHaveText("1 von 1");
    await expect(currentMark(page)).toHaveText("Straße");
    await input(page).fill("Rückmeldüngen");
    await expect(status(page)).toHaveText(/^1 von \d+$/);
    await expect(currentMark(page)).toHaveText("Rückmeldungen");

    // Keine Treffer: Ansage, keine Markierung, Sprungknöpfe aus.
    await input(page).fill("Zwiebelkuchen");
    await expect(status(page)).toHaveText("Keine Treffer");
    await expect(marks(page)).toHaveCount(0);
    await expect(
      bar(page).getByRole("button", { name: "Nächster Treffer" }),
    ).toBeDisabled();
    await page.keyboard.press("Enter");
    await expect(status(page)).toHaveText("Keine Treffer");

    // Sprecher („Gegenseite“ steht sichtbar in jeder zweiten Zeile) und Zeitmarken
    // werden nicht durchsucht.
    await expect(row(page, 1)).toContainText("Gegenseite");
    await input(page).fill("Gegenseite");
    await expect(status(page)).toHaveText("Keine Treffer");
    await expect(row(page, 1)).toContainText("0:33");
    await input(page).fill("0:33");
    await expect(status(page)).toHaveText("Keine Treffer");

    // Alle Markierungen liegen im Zeilentext.
    await input(page).fill("die");
    await expect(status(page)).toHaveText(/^1 von \d+$/);
    const all = await marks(page).count();
    expect(all).toBeGreaterThan(5);
    expect(await page.locator("[data-segment-index] > p mark").count()).toBe(
      all,
    );
    // Ein Zeichen ist zu wenig: keine Anzeige, keine Markierung.
    await input(page).fill("d");
    await expect(status(page)).toHaveText("");
    await expect(marks(page)).toHaveCount(0);
  });

  test("Strg+F aus einem anderen Reiter wechselt zum Transkript", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await centerTab(page, "Protokoll").click();
    await expect(page.getByTestId("mid-panel-minutes")).toBeVisible();
    await page.keyboard.press("Control+f");
    await expect(centerTab(page, "Transkript")).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await expect(bar(page)).toBeVisible();
    await expect(input(page)).toBeFocused();
    await page.keyboard.type("Schulung");
    await expect(status(page)).toHaveText("1 von 5");
    // Das Symbol tut aus dem Protokoll dasselbe.
    await page.keyboard.press("Escape");
    await centerTab(page, "Protokoll").click();
    await toggle(page).click();
    await expect(centerTab(page, "Transkript")).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await expect(input(page)).toBeFocused();
    await expect(status(page)).toHaveText("1 von 5");
  });

  test("Protokoll im Bearbeiten-Modus: Strg+F gehört der Suchleiste des Editors", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await centerTab(page, "Protokoll").click();
    await expect(page.getByTestId("minutes-doc")).toBeVisible();
    await page.getByTestId("meeting-menu").click();
    await expect(page.getByRole("menu")).toBeVisible();
    await page
      .getByTestId("menu-doc-edit")
      .evaluate((el) => (el as HTMLElement).click());
    const editor = page.getByTestId("minutes-editor");
    await expect(editor).toBeVisible();
    await editor.locator("textarea").first().focus();
    await page.keyboard.press("Control+f");
    await expect(editor.getByTestId("find-bar")).toBeVisible();
    // Kein Reiterwechsel, keine Transkriptsuche, der Editor bleibt offen.
    await expect(bar(page)).toHaveCount(0);
    await expect(centerTab(page, "Protokoll")).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await expect(editor).toBeVisible();
  });

  test("gesperrt bei offenem modalem Dialog, bei IME-Eingabe und Tastenwiederholung", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await page.getByTestId("date-chip").click();
    const details = page.getByRole("dialog", { name: "Details" });
    await expect(details).toBeVisible();
    await expect(page.locator('[aria-modal="true"]')).not.toHaveCount(0);
    await page.keyboard.press("Control+f");
    await expect(bar(page)).toHaveCount(0);
    // Auch wenn der Fokus kurz auf <body> liegt.
    await page.evaluate(() => (document.activeElement as HTMLElement)?.blur());
    await page.keyboard.press("Control+f");
    await expect(bar(page)).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(details).toHaveCount(0);

    // Mitten in einer IME-Eingabe und beim Halten der Taste: nichts.
    const fire = (init: KeyboardEventInit) =>
      page.evaluate((i) => {
        const event = new KeyboardEvent("keydown", {
          key: "f",
          code: "KeyF",
          ctrlKey: true,
          bubbles: true,
          cancelable: true,
          ...i,
        });
        document.body.dispatchEvent(event);
        return event.defaultPrevented;
      }, init);
    expect(await fire({ isComposing: true })).toBe(false);
    expect(await fire({ shiftKey: true })).toBe(false);
    // lva#1061: beim Halten wird die Taste verbraucht (die Browser-Suche reagiert nicht),
    // die Suche öffnet dabei aber nicht noch einmal.
    expect(await fire({ repeat: true })).toBe(true);
    await expect(bar(page)).toHaveCount(0);
    expect(await fire({})).toBe(true);
    await expect(bar(page)).toBeVisible();
  });

  test("lva#1061: Strg+F gehalten verbraucht die Wiederholungen, ohne Fokus und Eingabe anzutasten", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await page.keyboard.press("Control+f");
    await expect(bar(page)).toBeVisible();
    await input(page).fill("schulung");
    await expect(status(page)).toHaveText("1 von 5");
    // Den Fokus aus dem Feld nehmen: eine Wiederholung darf ihn nicht zurückholen
    // (das täte ein erneutes Öffnen) und muss trotzdem verbraucht werden.
    await centerTab(page, "Transkript").focus();
    const prevented = await page.evaluate(() => {
      const event = new KeyboardEvent("keydown", {
        key: "f",
        code: "KeyF",
        ctrlKey: true,
        repeat: true,
        bubbles: true,
        cancelable: true,
      });
      document.activeElement!.dispatchEvent(event);
      return event.defaultPrevented;
    });
    expect(prevented).toBe(true);
    await expect(centerTab(page, "Transkript")).toBeFocused();
    await expect(input(page)).toHaveValue("schulung");
  });

  test("lva#1061: Esc schließt die Suche auch nach einem Fokuswechsel aus der Suchzeile", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await page.keyboard.press("Control+f");
    await input(page).fill("schulung");
    await expect(status(page)).toHaveText("1 von 5");
    // Fokus auf den Reiter: Esc gilt für die Transkriptansicht, nicht für das Feld.
    await centerTab(page, "Transkript").focus();
    await page.keyboard.press("Escape");
    await expect(bar(page)).toHaveCount(0);
    await expect(marks(page)).toHaveCount(0);
    await expect(centerTab(page, "Transkript")).toBeFocused();

    // Auch mit dem Fokus auf <body>.
    await page.keyboard.press("Control+f");
    await expect(bar(page)).toBeVisible();
    await page.evaluate(() => (document.activeElement as HTMLElement)?.blur());
    await page.keyboard.press("Escape");
    await expect(bar(page)).toHaveCount(0);

    // Mitten in einer IME-Eingabe schließt Esc nichts (er bricht die Komposition ab).
    await page.keyboard.press("Control+f");
    await expect(bar(page)).toBeVisible();
    await centerTab(page, "Transkript").focus();
    const prevented = await page.evaluate(() => {
      const event = new KeyboardEvent("keydown", {
        key: "Escape",
        isComposing: true,
        bubbles: true,
        cancelable: true,
      });
      document.activeElement!.dispatchEvent(event);
      return event.defaultPrevented;
    });
    expect(prevented).toBe(false);
    await expect(bar(page)).toBeVisible();
  });

  test("lva#1061: Esc gehört einem offenen Dialog zuerst; die Suche bleibt dahinter offen", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await page.keyboard.press("Control+f");
    await input(page).fill("schulung");
    await expect(status(page)).toHaveText("1 von 5");
    await page.getByTestId("date-chip").click();
    const details = page.getByRole("dialog", { name: "Details" });
    await expect(details).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(details).toHaveCount(0);
    await expect(bar(page)).toBeVisible();
    await expect(input(page)).toHaveValue("schulung");
    // Danach gilt Esc wieder der Suche.
    await centerTab(page, "Transkript").focus();
    await page.keyboard.press("Escape");
    await expect(bar(page)).toHaveCount(0);
  });

  test("lva#1061: Esc gehört einem offenen Popover zuerst, auch wenn der Fokus aus ihm herausgetabbt wurde", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await page.keyboard.press("Control+f");
    await input(page).fill("schulung");
    await expect(status(page)).toHaveText("1 von 5");
    await page.getByTestId("participants-chip").click();
    const popover = page.getByTestId("participants-popover");
    await expect(popover).toBeVisible();
    // Fokus aus dem Popover heraus auf einen Reiter: es bleibt offen.
    await centerTab(page, "Transkript").focus();
    await expect(popover).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(popover).toHaveCount(0);
    await expect(bar(page)).toBeVisible();
    await expect(input(page)).toHaveValue("schulung");
    // Das zweite Esc gilt der Suche.
    await centerTab(page, "Transkript").focus();
    await page.keyboard.press("Escape");
    await expect(bar(page)).toHaveCount(0);
  });

  test("lva#1061: Esc im Suchfeld gehört einem offenen Popover zuerst", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await page.keyboard.press("Control+f");
    await input(page).fill("schulung");
    await expect(status(page)).toHaveText("1 von 5");
    await page.getByTestId("participants-chip").click();
    const popover = page.getByTestId("participants-popover");
    await expect(popover).toBeVisible();
    // Strg+F holt den Fokus ins Suchfeld zurück, das Popover bleibt offen.
    await page.keyboard.press("Control+f");
    await expect(input(page)).toBeFocused();
    await expect(popover).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(popover).toHaveCount(0);
    await expect(bar(page)).toBeVisible();
    await expect(input(page)).toHaveValue("schulung");
    // Das zweite Esc gilt der Suche.
    await centerTab(page, "Transkript").focus();
    await page.keyboard.press("Escape");
    await expect(bar(page)).toHaveCount(0);
  });

  test("lva#1061: Esc in einem anderen Eingabefeld gehört diesem, nicht der Suche", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await page.keyboard.press("Control+f");
    await expect(bar(page)).toBeVisible();
    await page.evaluate(() => {
      const field = document.createElement("input");
      field.id = "y1061-field";
      document.body.appendChild(field);
      field.focus();
    });
    await page.keyboard.press("Escape");
    await expect(bar(page)).toBeVisible();
  });

  test("Tippen löst keine anderen Kürzel aus; Strg+J bleibt", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await page.keyboard.press("Control+f");
    // Buchstaben, Leertaste, F2: alles landet im Feld, kein Umbenennen, kein Fragen-Feld.
    await page.keyboard.type("j k Schulung");
    await page.keyboard.press("F2");
    await expect(input(page)).toHaveValue("j k Schulung");
    await expect(page.getByTestId("meeting-title-input")).toHaveCount(0);
    await expect(
      page.getByRole("dialog", { name: "Fragen stellen" }),
    ).toHaveCount(0);
    // Strg+J öffnet das Fragen-Feld auch aus der Suchzeile; die Suche bleibt stehen.
    await input(page).fill("Schulung");
    await expect(status(page)).toHaveText("1 von 5");
    await input(page).press("Control+j");
    await expect(
      page.getByRole("dialog", { name: "Fragen stellen" }),
    ).toBeVisible();
    await expect(bar(page)).toBeVisible();
    await expect(input(page)).toHaveValue("Schulung");
    await expect(marks(page)).toHaveCount(5);
  });

  test("Zeilenklick spielt weiter ab; laufende Zeile und Treffer überlagern sich erkennbar", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await page.keyboard.press("Control+f");
    await page.keyboard.type("Schulung");
    await expect(status(page)).toHaveText("1 von 5");
    await page.keyboard.press("Enter");
    await expect(status(page)).toHaveText("2 von 5");
    // Klick in die Zeile mit dem aktuellen Treffer (auf den Treffer selbst): spielt ab dort.
    await row(page, 15).locator("[data-find-current]").click();
    await expect(dock(page)).toBeVisible();
    await expect(dock(page)).toHaveAttribute("data-playing", "true");
    await expect(row(page, 15)).toHaveAttribute("data-playing", "true");
    // Beide Zustände bleiben: Zeile läuft, Treffer ist aktuell.
    await expect(row(page, 15).locator("[data-find-current]")).toHaveCount(1);
    await expect(bar(page)).toBeVisible();
    // Die Markierung unterscheidet sich von der Zeilentönung.
    const colors = await row(page, 15).evaluate((el) => {
      const mark = el.querySelector("[data-find-current]")!;
      return {
        row: getComputedStyle(el).backgroundColor,
        mark: getComputedStyle(mark).backgroundColor,
        outline: getComputedStyle(mark).outlineStyle,
      };
    });
    expect(colors.mark).not.toBe(colors.row);
    expect(colors.outline).toBe("solid");
    // Pause, damit die Zeile stehen bleibt; der Sprung zum nächsten Treffer rollt hin,
    // ohne unter der Wiedergabe-Leiste zu landen.
    await page.getByTestId("play-dock-toggle").click();
    await expect(dock(page)).toHaveAttribute("data-playing", "false");
    await input(page).press("Enter");
    await input(page).press("Enter");
    await input(page).press("Enter");
    await expect(status(page)).toHaveText("5 von 5");
    await expectCurrentInView(page);
  });

  test("großes Transkript: Markieren hängt nicht, Sprung rollt zum Treffer", async ({
    page,
  }) => {
    const COUNT = 3000;
    await install(page, {
      lines: segments(COUNT, (i) =>
        i % 3 === 0
          ? `Zeile ${i}: Die Schulung für Führungskräfte beginnt um neun Uhr.`
          : FILLER[i % FILLER.length],
      ),
    });
    await openM2(page);
    await expect(page.locator("[data-segment-index]")).toHaveCount(COUNT);
    await page.keyboard.press("Control+f");
    // Gemessen wird in der Seite (letzte Eingabe bis Anzeige), nicht um `expect` herum:
    // Playwright baut bei einem noch roten `expect` einen Barrierefreiheitsbaum über alle
    // Zeilen, das kostet hier Sekunden und gehört nicht zur App. Die Locatoren dieses
    // Tests gehen deshalb über Testkennungen.
    const field = page.getByTestId("transcript-find-input");
    await expect(field).toBeFocused();
    await page.evaluate(() => {
      const w = window as any;
      w.__y8 = { input: 0, shown: new Map<string, number>() };
      document.addEventListener(
        "input",
        () => (w.__y8.input = performance.now()),
        true,
      );
      new MutationObserver(() => {
        const text = document.querySelector(
          '[data-testid="transcript-find-status"]',
        )?.textContent;
        if (text && !w.__y8.shown.has(text))
          w.__y8.shown.set(text, performance.now());
      }).observe(document.body, {
        subtree: true,
        childList: true,
        characterData: true,
      });
    });
    const shownAfter = (text: string, from: "input" | "now") =>
      page
        .waitForFunction(
          ([t, f]) => {
            const y8 = (window as any).__y8;
            const at = y8.shown.get(t);
            return at === undefined
              ? false
              : at - (f === "input" ? y8.input : y8.mark);
          },
          [text, from] as const,
        )
        .then((handle) => handle.jsonValue() as Promise<number>);
    await field.pressSequentially("schulung");
    // Acht Tastendrücke, entprellt eine Suche über 3000 Zeilen: angezeigt kurz nach der
    // letzten Eingabe (Entprellung 120 ms; Grenze großzügig gegen langsame Rechner).
    const typed = await shownAfter(`1 von ${COUNT / 3}`, "input");
    expect(typed).toBeLessThan(1500);
    await expect(marks(page)).toHaveCount(COUNT / 3);
    await page.evaluate(() => ((window as any).__y8.mark = performance.now()));
    await field.press("Shift+Enter");
    const jumped = await shownAfter(`${COUNT / 3} von ${COUNT / 3}`, "now");
    expect(jumped).toBeLessThan(1000);
    await expect(
      row(page, COUNT - 3).locator("[data-find-current]"),
    ).toHaveCount(1);
    await expectCurrentInView(page);
  });
});

test.describe("Schmal (390 px)", () => {
  test("Suchzeile ohne Überlauf, alle Knöpfe sichtbar", async ({ page }) => {
    await install(page);
    await openM2(page, 390, 844);
    await toggle(page).click();
    await expect(bar(page)).toBeVisible();
    await input(page).fill("Schulung");
    await expect(status(page)).toHaveText("1 von 5");
    const view = page.viewportSize()!;
    const b = (await bar(page).boundingBox())!;
    expect(b.x).toBeGreaterThanOrEqual(0);
    expect(b.x + b.width).toBeLessThanOrEqual(view.width);
    for (const name of [
      "Vorheriger Treffer",
      "Nächster Treffer",
      "Suche schließen",
    ]) {
      const button = bar(page).getByRole("button", { name });
      await expect(button).toBeVisible();
      const box = (await button.boundingBox())!;
      expect(box.x + box.width).toBeLessThanOrEqual(view.width);
    }
    expect(
      await page.evaluate(
        () =>
          document.scrollingElement!.scrollWidth <= window.innerWidth &&
          Array.from(
            document.querySelectorAll<HTMLElement>(
              '[data-testid="transcript-find"] *',
            ),
          ).every(
            (el) => el.getBoundingClientRect().right <= window.innerWidth,
          ),
      ),
    ).toBe(true);
    await input(page).press("Shift+Enter");
    await expect(status(page)).toHaveText("5 von 5");
    await expectCurrentInView(page);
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
      test(`Suche mit Treffern und laufender Zeile (${suffix})`, async ({
        page,
      }) => {
        await install(page, { theme });
        await openM2(page, view.width, view.height);
        // „Termine“ steht in mehreren nahen Zeilen (1, 7, 13, 15 …): Treffer, aktueller
        // Treffer und laufende Zeile auf einem Bild.
        await page.keyboard.press("Control+f");
        await page.keyboard.type("Termine");
        await expect(status(page)).toHaveText("1 von 10");
        await row(page, 7).locator("[data-find-hit]").click();
        await expect(row(page, 7)).toHaveAttribute("data-playing", "true");
        await page.getByTestId("play-dock-toggle").click();
        await expect(dock(page)).toHaveAttribute("data-playing", "false");
        await input(page).press("Enter");
        await expect(status(page)).toHaveText("2 von 10");
        await expect(row(page, 7).locator("[data-find-current]")).toHaveCount(
          1,
        );
        await expectCurrentInView(page);
        // Fürs Bild: breit ab Zeile 1, damit auch gewöhnliche Treffer zu sehen sind.
        if (view.width > 390)
          await row(page, 1).evaluate((el) =>
            el.scrollIntoView({ block: "start" }),
          );
        await expect(
          row(page, 7).locator("[data-find-current]"),
        ).toBeInViewport();
        await page.mouse.move(0, 0);
        await page.screenshot({
          path: join(SHOT_DIR, `y8-suche-${suffix}.png`),
        });
        // Kontrast: Suchzeile, Symbol, Treffer, aktueller Treffer auf der laufenden Zeile …
        const contrast = async (rows: number[]) => {
          let builder = new AxeBuilder({ page })
            .include('[data-testid="transcript-find"]')
            .include('[data-testid="rec-tabs-end"]');
          for (const r of rows)
            builder = builder.include(`[data-segment-index="${r}"]`);
          const axe = await builder.withRules(["color-contrast"]).analyze();
          expect(
            axe.violations.flatMap((v) => v.nodes.map((n) => n.html)),
          ).toEqual([]);
        };
        await contrast([1, 7, 13]);
        // … und ein gewöhnlicher Treffer auf der laufenden Zeile.
        await input(page).press("Enter");
        await expect(status(page)).toHaveText("3 von 10");
        await expect(row(page, 7).locator("[data-find-current]")).toHaveCount(
          0,
        );
        await contrast([7, 13]);
      });
    }
  }
});
