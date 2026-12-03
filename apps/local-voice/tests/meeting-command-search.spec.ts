import { test, expect, type Page } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import {
  TITLE_M2,
  calls,
  installRecMock,
  openRecordings,
  pickMeeting,
} from "./recLayoutMock";
import {
  groupHits,
  highlightParts,
  matchesQuery,
  snippetParts,
  stepIndex,
} from "../src/components/settings/meetings/command/commandModel";

// lva#1029 (Y7): „Suchen und Befehle“ (Strg+K, Such-Knopf neben dem Suchfeld der Liste).
// Ein modales Feld mittig oben mit Eingabe (combobox) und gruppierten Ergebnissen
// (listbox) aus der bestehenden Listensuche (`meetings_search`) und den Aktionen des
// Moduls. Belege (1440/390 px, hell/dunkel) nach docs/vorschau/aufnahmen-ruhig/, wenn
// LV_SHOT_DIR gesetzt ist; sonst nach test-results/.

const SHOT_DIR = process.env.LV_SHOT_DIR ?? "test-results/aufnahmen-ruhig";
mkdirSync(SHOT_DIR, { recursive: true });

type Hit = { id: string; source: string | null; snippet: string | null; startMs?: number };

/**
 * Synthetische Antworten der Listensuche je Suchtext (klein geschrieben). Das
 * Transkript der Attrappe gilt für jede Aufnahme; „Lastgang“ steht darin sechsmal
 * (Zeilen 1, 11, 21 …).
 */
const RESULTS: Record<string, Hit[]> = {
  fundzeit: [
    { id: "m4", source: "transcript", snippet: "<mark>Fundzeit</mark>", startMs: 613000 },
  ],
  lastgang: [
    {
      id: "m2",
      source: "title",
      snippet: "Kundentermin Stadtwerke Kaiserslautern – <mark>Lastgang</mark>",
    },
    {
      id: "m1",
      source: "user_notes",
      snippet: "Bis Freitag den <mark>Lastgang</mark> &amp; die Spitzen prüfen",
    },
    {
      id: "m4",
      source: "transcript",
      snippet:
        "… Wir wollten uns ja den <mark>Lastgang</mark> vom letzten Quartal ansehen.",
    },
  ],
  spitzen: [
    {
      id: "m4",
      source: "transcript",
      snippet: "… Die <mark>Spitzen</mark> liegen fast immer …",
    },
  ],
  last: [
    {
      id: "m6",
      source: "transcript",
      snippet: "… zum <mark>Last</mark>management im Mittelstand …",
    },
  ],
};

const install = async (
  page: Page,
  options: {
    theme?: "light" | "dark";
    delays?: Record<string, number>;
    fail?: boolean;
  } = {},
) => {
  await installRecMock(page);
  await page.addInitScript(
    ({ theme, results, delays, fail }) => {
      const w = window as any;
      w.__settings.theme = theme;
      w.__searchFail = fail;
      const inner = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (
        cmd: string,
        args: Record<string, any> = {},
      ) => {
        if (cmd === "meetings_search" && String(args.query).trim() !== "") {
          w.__calls.push({ cmd, args });
          const q = String(args.query).trim().toLowerCase();
          await new Promise((r) => setTimeout(r, delays[q] ?? 0));
          if (w.__searchFail) throw "index_unavailable";
          const hits = (results[q] ?? []) as {
            id: string;
            source: string | null;
            snippet: string | null;
            startMs?: number;
          }[];
          const items = hits.map((h) => ({
            meeting: w.__meetings.find((m: any) => m.id === h.id),
            snippet: h.snippet,
            hit_source: h.source,
            hit_start_ms: h.startMs ?? null,
          }));
          return { items, total: items.length, truncated: false };
        }
        return inner(cmd, args);
      };
    },
    {
      theme: options.theme ?? "light",
      results: RESULTS,
      delays: options.delays ?? {},
      fail: options.fail ?? false,
    },
  );
};

const dialog = (page: Page) =>
  page.getByRole("dialog", { name: "Suchen und Befehle" });
const input = (page: Page) =>
  dialog(page).getByRole("combobox", { name: "Suchen oder Befehl eingeben" });
const listbox = (page: Page) => dialog(page).getByRole("listbox");
const options = (page: Page) => listbox(page).getByRole("option");
const option = (page: Page, name: string | RegExp) =>
  listbox(page).getByRole("option", { name });
const group = (page: Page, name: string) =>
  listbox(page).getByRole("group", { name, exact: true });
const status = (page: Page) => page.getByTestId("command-status");
const trigger = (page: Page) =>
  page.getByRole("button", { name: "Suchen und Befehle" });
const selectedOption = (page: Page) =>
  listbox(page).locator('[role="option"][aria-selected="true"]');

const open = async (page: Page, width = 1440, height = 900) => {
  await openRecordings(page, width, height);
  // Schmal liegt die Liste in der Schublade.
  await expect(page.locator('[data-meeting-id="m1"]')).toBeAttached();
};

/** Die aktive Zeile ist die per aria-activedescendant genannte. */
const expectActive = async (page: Page, name: string | RegExp) => {
  await expect(selectedOption(page)).toHaveCount(1);
  await expect(selectedOption(page)).toHaveAccessibleName(name);
  const id = await selectedOption(page).getAttribute("id");
  await expect(input(page)).toHaveAttribute("aria-activedescendant", id!);
};

const searchCalls = async (page: Page) =>
  (await calls(page, "meetings_search")).filter(
    (c) => String(c.args.query).trim() !== "",
  );

test.describe("Logik", () => {
  test("Gruppen, Filter, Hervorhebung und Blättern", () => {
    const meeting = { id: "x" } as never;
    const grouped = groupHits([
      { meeting, snippet: null, hit_source: "transcript", hit_start_ms: null },
      { meeting, snippet: null, hit_source: "title", hit_start_ms: null },
      { meeting, snippet: null, hit_source: "ai_notes", hit_start_ms: null },
      { meeting, snippet: null, hit_source: null, hit_start_ms: null },
      { meeting, snippet: null, hit_source: "slide", hit_start_ms: null },
    ]);
    expect(grouped.map((g) => [g.group, g.items.length])).toEqual([
      ["title", 2],
      ["notes", 1],
      ["transcript", 1],
      ["slides", 1],
    ]);
    expect(matchesQuery("Neue Aufnahme", "aufn")).toBe(true);
    expect(matchesQuery("Gehe zu Projekt „Geschäftlich“", "geschaft")).toBe(
      true,
    );
    expect(matchesQuery("Datei importieren", "neue")).toBe(false);
    expect(highlightParts("Pilotstart Pilot", "pilot")).toEqual([
      { text: "Pilot", marked: true },
      { text: "start ", marked: false },
      { text: "Pilot", marked: true },
    ]);
    expect(snippetParts("a <mark>b</mark> &amp; &lt;c&gt;")).toEqual([
      { text: "a ", marked: false },
      { text: "b", marked: true },
      { text: " & <c>", marked: false },
    ]);
    expect(stepIndex(-1, 1, 3)).toBe(0);
    expect(stepIndex(2, 1, 3)).toBe(0);
    expect(stepIndex(0, -1, 3)).toBe(2);
    expect(stepIndex(0, 1, 0)).toBe(-1);
  });
});

test.describe("Öffnen und Bedienung", () => {
  test("Klick auf den Such-Knopf und Strg+K öffnen; ARIA-Rollen; Esc gibt den Fokus zurück", async ({
    page,
  }) => {
    await install(page);
    await open(page);
    await expect(trigger(page)).toHaveAttribute(
      "aria-keyshortcuts",
      "Control+K",
    );
    await trigger(page).click();
    await expect(dialog(page)).toBeVisible();
    await expect(dialog(page)).toHaveAttribute("aria-modal", "true");
    await expect(input(page)).toBeFocused();
    await expect(input(page)).toHaveAttribute("aria-expanded", "true");
    const listId = await listbox(page).getAttribute("id");
    await expect(input(page)).toHaveAttribute("aria-controls", listId!);
    await expect(status(page)).toHaveAttribute("role", "status");
    await expect(status(page)).toHaveAttribute("aria-live", "polite");
    await expectActive(page, "Neue Aufnahme");
    // Esc schließt, der Fokus kehrt zum Knopf zurück.
    await page.keyboard.press("Escape");
    await expect(dialog(page)).toHaveCount(0);
    await expect(trigger(page)).toBeFocused();

    // Strg+K aus einem anderen Element (Suchfeld der Liste): Fokus kehrt dorthin zurück.
    const listSearch = page.getByTestId("meeting-search-input");
    await listSearch.click();
    await page.keyboard.press("Control+k");
    await expect(dialog(page)).toBeVisible();
    await expect(input(page)).toBeFocused();
    // Strg+K im Feld schließt es wieder.
    await page.keyboard.press("Control+k");
    await expect(dialog(page)).toHaveCount(0);
    await expect(listSearch).toBeFocused();
    // Klick neben das Feld schließt ebenfalls.
    await page.keyboard.press("Control+k");
    await expect(dialog(page)).toBeVisible();
    await page.mouse.click(5, 880);
    await expect(dialog(page)).toHaveCount(0);
    await expect(listSearch).toBeFocused();
  });

  test("ohne Eingabe: Befehle und „Zuletzt“", async ({ page }) => {
    await install(page);
    await open(page);
    await page.keyboard.press("Control+k");
    await expect(group(page, "Befehle")).toBeVisible();
    await expect(group(page, "Befehle").getByRole("option")).toHaveText([
      /Neue Aufnahme/,
      /Datei importieren/,
      /Link einfügen/,
      /Frage an alle Aufnahmen/,
      /Gehe zu Projekt …/,
    ]);
    const recent = group(page, "Zuletzt").getByRole("option");
    await expect(recent).toHaveCount(5);
    await expect(recent.first()).toContainText("Jour fixe Vertrieb KW 40");
    await expect(group(page, "Titel")).toHaveCount(0);
    // Ohne Eingabe keine Suche.
    expect(await searchCalls(page)).toEqual([]);
  });

  test("Treffergruppen mit Ausschnitt und hervorgehobenem Suchwort", async ({
    page,
  }) => {
    await install(page);
    await open(page);
    await page.keyboard.press("Control+k");
    await input(page).pressSequentially("Lastgang");
    await expect(status(page)).toHaveText("3 Treffer");
    await expect(group(page, "Titel").getByRole("option")).toHaveCount(1);
    await expect(group(page, "Titel")).toContainText(TITLE_M2);
    await expect(
      group(page, "Titel").locator("[data-command-mark]"),
    ).toHaveText("Lastgang");
    const notes = group(page, "Notizen").getByRole("option");
    await expect(notes).toContainText("Jour fixe Vertrieb KW 40");
    await expect(notes).toContainText("Meine Notizen");
    await expect(notes.getByTestId("command-option-snippet")).toHaveText(
      "„Bis Freitag den Lastgang & die Spitzen prüfen“",
    );
    const transcript = group(page, "Transkript").getByRole("option");
    await expect(transcript).toContainText("Elternabend Klasse 3b");
    await expect(transcript.locator("[data-command-mark]")).toHaveText(
      "Lastgang",
    );
    // Befehle passend zur Eingabe: „Frage an alle“ immer, „Neue Aufnahme“ nicht.
    await expect(group(page, "Befehle").getByRole("option")).toHaveText([
      /Frage an alle Aufnahmen/,
    ]);
    await expect(group(page, "Zuletzt")).toHaveCount(0);
    // Gruppen in dieser Reihenfolge, die erste Zeile ist aktiv.
    const order = await listbox(page)
      .locator('[role="group"] > [role="presentation"]')
      .allTextContents();
    expect(order).toEqual(["Titel", "Notizen", "Transkript", "Befehle"]);
    await expectActive(page, new RegExp(TITLE_M2));
    // Die Suche ging einmal (entprellt) an die bestehende Listensuche, ohne Filter.
    const sent = await searchCalls(page);
    expect(sent.map((c) => c.args.query)).toEqual(["Lastgang"]);
    expect(sent[0].args.filter).toEqual({
      folder_id: null,
      from: null,
      to: null,
      source: null,
      has_notes: null,
      person_id: null,
      unfiled: null,
    });
    // Projektnamen als Befehle.
    await input(page).fill("Stadtwerke");
    await expect(
      option(page, "Gehe zu Projekt „Kunde Stadtwerke“"),
    ).toBeVisible();
  });

  test("Pfeile laufen um, Maus wählt, Enter öffnet die Aufnahme", async ({
    page,
  }) => {
    await install(page);
    await open(page);
    await page.keyboard.press("Control+k");
    await input(page).pressSequentially("Lastgang");
    await expect(status(page)).toHaveText("3 Treffer");
    await expectActive(page, new RegExp(TITLE_M2));
    await page.keyboard.press("ArrowUp");
    await expectActive(page, /Frage an alle Aufnahmen/);
    await page.keyboard.press("ArrowDown");
    await expectActive(page, new RegExp(TITLE_M2));
    await page.keyboard.press("ArrowDown");
    await expectActive(page, /Jour fixe Vertrieb KW 40/);
    // Tab bleibt im Feld (Fokusfalle).
    await page.keyboard.press("Tab");
    await expect(input(page)).toBeFocused();
    await page.keyboard.press("Shift+Tab");
    await expect(input(page)).toBeFocused();
    // Maus über eine Zeile macht sie aktiv.
    await option(page, new RegExp(TITLE_M2)).hover();
    await expectActive(page, new RegExp(TITLE_M2));
    await page.keyboard.press("Enter");
    await expect(dialog(page)).toHaveCount(0);
    await expect(page.getByTestId("meeting-title")).toHaveText(TITLE_M2);
    await expect(page.locator('[data-meeting-id="m2"]')).toHaveAttribute(
      "aria-current",
      /true|page/,
    );
  });

  test("Fundzeit springt direkt zur späteren Transkriptzeile ohne Textsuche oder Wiedergabe", async ({ page }) => {
    await install(page);
    await open(page);
    await trigger(page).click();
    await input(page).fill("Fundzeit");
    await group(page, "Transkript").getByRole("option").click();
    await expect(dialog(page)).toHaveCount(0);
    const target = page.locator('[data-segment-index="21"]');
    await expect(target).toHaveAttribute("data-highlighted", "true");
    await expect(target).toBeInViewport();
    await expect(page.getByRole("search", { name: "Suche im Transkript" })).toHaveCount(0);
    await expect(page.locator('[data-playing="true"]')).toHaveCount(0);
    // Auch bei derselben bereits geladenen Aufnahme erneut springen.
    await page.keyboard.press("Control+k");
    await input(page).fill("Fundzeit");
    await group(page, "Transkript").getByRole("option").click();
    await expect(target).toHaveAttribute("data-highlighted", "true");
    await expect(target).toBeInViewport();
  });

  test("Transkriptstelle ohne Fundzeit öffnet die Textsuche, ohne abzuspielen", async ({
    page,
  }) => {
    await install(page);
    await open(page);
    // Vorher steht der Reiter Protokoll.
    await pickMeeting(page, "m2");
    await page
      .getByTestId("rec-detail-head")
      .getByRole("tab", { name: "Protokoll", exact: true })
      .click();
    await trigger(page).click();
    await input(page).pressSequentially("Lastgang");
    await group(page, "Transkript").getByRole("option").click();
    await expect(dialog(page)).toHaveCount(0);
    await expect(page.getByTestId("meeting-title")).toHaveText(
      "Elternabend Klasse 3b",
    );
    await expect(
      page
        .getByTestId("rec-detail-head")
        .getByRole("tab", { name: "Transkript", exact: true }),
    ).toHaveAttribute("aria-selected", "true");
    // Die Suche im Transkript (Y8) steht mit dem Suchwort offen, der erste Treffer im Blick.
    const find = page.getByRole("search", { name: "Suche im Transkript" });
    await expect(
      find.getByRole("textbox", { name: "Suchbegriff" }),
    ).toHaveValue("Lastgang");
    await expect(page.getByTestId("transcript-find-status")).toHaveText(
      "1 von 6",
    );
    await expect(page.locator('[data-find-current="true"]')).toBeInViewport();
    await expect(
      page.locator('[data-segment-index="1"] [data-find-current="true"]'),
    ).toHaveCount(1);
    // Keine Wiedergabe.
    await expect(page.locator('[data-playing="true"]')).toHaveCount(0);

    // Dieselbe Aufnahme, Suche schon offen: das neue Wort ersetzt die Eingabe.
    await page.keyboard.press("Control+k");
    await input(page).pressSequentially("Spitzen");
    await group(page, "Transkript").getByRole("option").click();
    await expect(
      find.getByRole("textbox", { name: "Suchbegriff" }),
    ).toHaveValue("Spitzen");
    await expect(page.getByTestId("transcript-find-status")).toHaveText(
      "1 von 18",
    );
    await expect(page.locator('[data-playing="true"]')).toHaveCount(0);
  });

  test("Notizen-Treffer öffnet die Aufnahme im Reiter Meine Notizen", async ({
    page,
  }) => {
    await install(page);
    await open(page);
    await page.keyboard.press("Control+k");
    await input(page).pressSequentially("Lastgang");
    await group(page, "Notizen").getByRole("option").click();
    await expect(page.getByTestId("meeting-title")).toHaveText(
      "Jour fixe Vertrieb KW 40",
    );
    await expect(
      page.getByRole("tab", { name: "Meine Notizen", exact: true }),
    ).toHaveAttribute("aria-selected", "true");
  });

  test("Befehl „Neue Aufnahme“ öffnet den bestehenden Startdialog", async ({
    page,
  }) => {
    await install(page);
    await open(page);
    await page.keyboard.press("Control+k");
    await option(page, "Neue Aufnahme").click();
    await expect(dialog(page)).toHaveCount(0);
    const start = page.getByRole("dialog", { name: "Aufnahme starten" });
    await expect(start).toBeVisible();
    // Hinter dem offenen modalen Dialog öffnet Strg+K nichts.
    await page.keyboard.press("Control+k");
    await expect(dialog(page)).toHaveCount(0);
    await expect(start).toBeVisible();
  });

  test("Befehl „Frage an alle“ öffnet das Fragen-Feld mit Umfang „Alle“", async ({
    page,
  }) => {
    await install(page);
    await open(page);
    await pickMeeting(page, "m2");
    await expect(page.locator('[data-segment-index="0"]')).toBeVisible();
    await page.keyboard.press("Control+k");
    await input(page).pressSequentially("frage");
    await expectActive(page, /Frage an alle Aufnahmen/);
    await page.keyboard.press("Enter");
    await expect(dialog(page)).toHaveCount(0);
    const ask = page.getByRole("dialog", { name: "Fragen stellen" });
    await expect(ask).toBeVisible();
    await expect(page.getByTestId("ask-scope-all")).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(
      ask.getByRole("textbox", { name: "Frage", exact: true }),
    ).toBeFocused();
  });

  test("Gehe zu Projekt …: Projektliste, Esc führt zurück, Auswahl wählt das Projekt", async ({
    page,
  }) => {
    await install(page);
    await open(page);
    await page.keyboard.press("Control+k");
    await option(page, "Gehe zu Projekt …").click();
    const projectInput = dialog(page).getByRole("combobox", {
      name: "Projekt suchen",
    });
    await expect(projectInput).toBeFocused();
    await expect(options(page)).toHaveText([
      "Privat",
      "Geschäftlich",
      "Kunde Stadtwerke",
      "Podcast",
    ]);
    await page.keyboard.press("Escape");
    await expect(dialog(page)).toBeVisible();
    await expectActive(page, "Gehe zu Projekt …");
    await page.keyboard.press("Enter");
    await projectInput.pressSequentially("pod");
    await expect(options(page)).toHaveText(["Podcast"]);
    await page.keyboard.press("Enter");
    await expect(dialog(page)).toHaveCount(0);
    await expect
      .poll(() =>
        page.evaluate(() => localStorage.getItem("lva.ui.meetings.project")),
      )
      .toBe("f4");
  });

  test("Strg+J und Strg+F greifen hinter dem offenen Feld nicht", async ({
    page,
  }) => {
    await install(page);
    await open(page);
    await pickMeeting(page, "m2");
    await expect(page.locator('[data-segment-index="0"]')).toBeVisible();
    await page.keyboard.press("Control+k");
    await page.keyboard.press("Control+j");
    await page.keyboard.press("Control+f");
    await expect(dialog(page)).toBeVisible();
    await expect(input(page)).toBeFocused();
    await expect(
      page.getByRole("dialog", { name: "Fragen stellen" }),
    ).toHaveCount(0);
    await expect(page.getByTestId("transcript-find")).toHaveCount(0);
  });

  // lva#1061: Strg+K schließt nach denselben Regeln, nach denen es öffnet.
  const fireK = (page: Page, init: KeyboardEventInit) =>
    page.evaluate((i) => {
      const event = new KeyboardEvent("keydown", {
        key: "k",
        code: "KeyK",
        ctrlKey: true,
        bubbles: true,
        cancelable: true,
        ...i,
      });
      (document.activeElement ?? document.body).dispatchEvent(event);
      return event.defaultPrevented;
    }, init);

  test("Strg+K gehalten: die Wiederholung schließt das offene Feld nicht", async ({
    page,
  }) => {
    await install(page);
    await open(page);
    await page.keyboard.press("Control+k");
    await expect(dialog(page)).toBeVisible();
    await expect(input(page)).toBeFocused();
    // Wiederholungen werden verbraucht, das Feld bleibt offen.
    expect(await fireK(page, { repeat: true })).toBe(true);
    expect(await fireK(page, { repeat: true })).toBe(true);
    await expect(dialog(page)).toBeVisible();
    await expect(input(page)).toBeFocused();
    // Ein frischer Druck schließt.
    await page.keyboard.press("Control+k");
    await expect(dialog(page)).toHaveCount(0);
    // Geschlossen und gehalten: weder öffnet es erneut, noch reagiert der Browser.
    expect(await fireK(page, { repeat: true })).toBe(true);
    await expect(dialog(page)).toHaveCount(0);
  });

  test("Strg+K schließt nicht mit Umschalt, mit weiterer Modifikatortaste oder mitten in einer IME-Eingabe", async ({
    page,
  }) => {
    await install(page);
    await open(page);
    await page.keyboard.press("Control+k");
    await expect(dialog(page)).toBeVisible();
    expect(await fireK(page, { shiftKey: true })).toBe(false);
    expect(await fireK(page, { altKey: true })).toBe(false);
    expect(await fireK(page, { metaKey: true })).toBe(false);
    expect(await fireK(page, { isComposing: true })).toBe(false);
    expect(await fireK(page, { keyCode: 229 })).toBe(false);
    await expect(dialog(page)).toBeVisible();
    await expect(input(page)).toBeFocused();
    expect(await fireK(page, {})).toBe(true);
    await expect(dialog(page)).toHaveCount(0);
  });

  test("Esc mitten in einer IME-Eingabe schließt das Feld nicht", async ({
    page,
  }) => {
    await install(page);
    await open(page);
    await page.keyboard.press("Control+k");
    await expect(dialog(page)).toBeVisible();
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
    await expect(dialog(page)).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(dialog(page)).toHaveCount(0);
  });
});

test.describe("Zustände", () => {
  test("eine veraltete Antwort wird verworfen", async ({ page }) => {
    await install(page, { delays: { last: 1500 } });
    await open(page);
    await page.keyboard.press("Control+k");
    await input(page).pressSequentially("Last");
    // Die langsame Anfrage ist unterwegs …
    await expect
      .poll(async () => (await searchCalls(page)).map((c) => c.args.query))
      .toEqual(["Last"]);
    await expect(status(page)).toHaveText("Suche läuft …");
    await expect(page.getByTestId("command-loading")).toHaveText(
      "Suche läuft …",
    );
    // … die neue Eingabe überholt sie.
    await input(page).pressSequentially("gang");
    await expect(status(page)).toHaveText("3 Treffer");
    await page.waitForTimeout(1700);
    await expect(status(page)).toHaveText("3 Treffer");
    await expect(group(page, "Titel")).toContainText(TITLE_M2);
    await expect(listbox(page)).not.toContainText("Podcast-Interview");
  });

  test("keine Treffer", async ({ page }) => {
    await install(page);
    await open(page);
    await page.keyboard.press("Control+k");
    await input(page).pressSequentially("Zebrastreifen");
    await expect(status(page)).toHaveText("Keine Treffer");
    await expect(page.getByTestId("command-none")).toHaveText(
      "Keine Treffer für „Zebrastreifen“",
    );
    await expect(group(page, "Titel")).toHaveCount(0);
    await expect(group(page, "Befehle").getByRole("option")).toHaveText([
      /Frage an alle Aufnahmen/,
    ]);
  });

  test("Fehler der Suche", async ({ page }) => {
    await install(page, { fail: true });
    await open(page);
    await page.keyboard.press("Control+k");
    await input(page).pressSequentially("Lastgang");
    const text = "Die Suche hat nicht geklappt. Bitte versuche es noch einmal.";
    await expect(page.getByTestId("command-error")).toHaveText(text);
    await expect(status(page)).toHaveText(text);
    // Befehle bleiben bedienbar.
    await expect(option(page, /Frage an alle Aufnahmen/)).toBeVisible();
  });

  test("390 px: ohne Überlauf", async ({ page }) => {
    await install(page);
    await open(page, 390, 844);
    await page.keyboard.press("Control+k");
    await expect(dialog(page)).toBeVisible();
    await input(page).pressSequentially("Lastgang");
    await expect(status(page)).toHaveText("3 Treffer");
    const box = (await dialog(page).boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(8);
    expect(box.x + box.width).toBeLessThanOrEqual(390 - 8);
    expect(
      await page.evaluate(
        () => document.scrollingElement!.scrollWidth <= window.innerWidth,
      ),
    ).toBe(true);
    // Keine Zeile ragt über den Rand des Felds.
    const overflow = await dialog(page).evaluate((el) => {
      const right = el.getBoundingClientRect().right;
      // Zeilen und ihre (gekürzten) Textblöcke; was darin abgeschnitten ist, zählt nicht.
      return Array.from(
        el.querySelectorAll('[role="option"], [role="option"] .truncate'),
      ).some((child) => child.getBoundingClientRect().right > right + 0.5);
    });
    expect(overflow).toBe(false);
    // Der Knopf ist in der Schublade erreichbar und öffnet ebenfalls.
    await page.keyboard.press("Escape");
    await page.getByTestId("sessions-open").click();
    await trigger(page).click();
    await expect(dialog(page)).toBeVisible();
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
      test(`Befehle und Suche (${suffix})`, async ({ page }) => {
        await install(page, { theme });
        await open(page, view.width, view.height);
        const contrast = async () => {
          const axe = await new AxeBuilder({ page })
            .include('[data-testid="command-search"]')
            .withRules(["color-contrast"])
            .analyze();
          expect(
            axe.violations.flatMap((v) => v.nodes.map((n) => n.html)),
          ).toEqual([]);
        };
        await page.keyboard.press("Control+k");
        await expect(group(page, "Zuletzt").getByRole("option")).toHaveCount(5);
        await page.keyboard.press("ArrowDown");
        await page.mouse.move(0, 0);
        await page.screenshot({
          path: join(SHOT_DIR, `y7-befehle-${suffix}.png`),
        });
        await contrast();
        await input(page).pressSequentially("Lastgang");
        await expect(status(page)).toHaveText("3 Treffer");
        await page.mouse.move(0, 0);
        await page.screenshot({
          path: join(SHOT_DIR, `y7-suche-${suffix}.png`),
        });
        await contrast();
      });
    }
  }
});
