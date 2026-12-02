import { test, expect, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import {
  MEETINGS,
  TITLE_M2,
  calls,
  installRecMock,
  openRecordings,
  pickMeeting,
} from "./recLayoutMock";

// lva#1023 (Y1, „ruhiger Kopf“): großer Titel, rechts nur „Kopieren ▾“ und „Mehr“,
// darunter Marken (Datum, Teilnehmende, Projekt, Sprache), die ihr Feld bzw. ihren
// Dialog öffnen. Jeder Menüeintrag löst den Handler aus, den es vorher schon gab.
// Belege (1440/390 px, hell/dunkel) nach docs/vorschau/aufnahmen-ruhig/, wenn
// LV_SHOT_DIR gesetzt ist; sonst nach test-results/.

const SHOT_DIR = process.env.LV_SHOT_DIR ?? "test-results/aufnahmen-ruhig";
mkdirSync(SHOT_DIR, { recursive: true });

const PARTICIPANTS = ["Anna Berg", "Bernd Alt", "Clara Neu", "Dirk Voss"].map(
  (name, i) => ({
    human_id: `h${i}`,
    name,
    email: null,
    company: null,
    role: i === 0 ? "organizer" : "attendee",
    source: "calendar",
    is_self: false,
    meeting_count: 1,
  }),
);

/** Aufnahmen-Attrappe plus Sprache des Transkripts, Teilnehmende und Thema. */
const install = async (page: Page, theme: "light" | "dark" = "light") => {
  await installRecMock(page);
  await page.addInitScript(
    ({ theme, participants }) => {
      const w = window as any;
      w.__settings.theme = theme;
      w.__participants = { m2: participants };
      const inner = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (
        cmd: string,
        args: Record<string, any> = {},
      ) => {
        if (cmd === "meetings_language_info") {
          w.__calls.push({ cmd, args });
          return {
            code: "de",
            source: "probe",
            confidence: 0.97,
            forced: null,
            mismatch: null,
            model_id: null,
            model_name: null,
            model_covers: true,
            suggestion: null,
          };
        }
        // Der Entwurf bleibt offen: der Dialog zeigt, dass er entsteht.
        if (cmd === "meeting_followup_draft") {
          w.__calls.push({ cmd, args });
          return new Promise(() => {});
        }
        return inner(cmd, args);
      };
    },
    { theme, participants: PARTICIPANTS },
  );
};

const head = (page: Page) => page.getByTestId("rec-detail-head");

const openM2 = async (page: Page, width = 1440, height = 900) => {
  await openRecordings(page, width, height);
  await pickMeeting(page, "m2");
  await expect(page.locator('[data-segment-index="0"]')).toBeVisible();
};

/** Menüeintrag per JS-Klick (das Menü schließt bei Scroll). */
const choose = async (page: Page, menu: string, item: string) => {
  await page.getByTestId(menu).click();
  await expect(page.getByRole("menu")).toBeVisible();
  await page.getByTestId(item).evaluate((el) => (el as HTMLElement).click());
};

test.describe("Ruhiger Kopf", () => {
  test("Titel groß, rechts genau zwei Aktionen, darunter die Marken mit Symbol und Text", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    const title = head(page).getByRole("heading", { name: TITLE_M2 });
    await expect(title).toBeVisible();
    const size = await title.evaluate((el) =>
      parseFloat(getComputedStyle(el).fontSize),
    );
    expect(size).toBeGreaterThanOrEqual(26);
    expect(size).toBeLessThanOrEqual(30);

    // Genau zwei Aktionen: „Kopieren ▾“ (beschriftet) und „Mehr“; keine Symbolreihe.
    const actions = page.getByTestId("rec-detail-actions");
    await expect(actions.getByRole("button")).toHaveCount(2);
    const copy = actions.getByTestId("meeting-copy-menu");
    await expect(copy).toHaveAccessibleName("Kopieren");
    await expect(copy).toContainText("Kopieren");
    await expect(copy).toHaveAttribute("aria-haspopup", "menu");
    await expect(actions.getByTestId("meeting-menu")).toHaveAccessibleName(
      "Mehr",
    );
    await expect(head(page).getByTestId("meeting-details-open")).toHaveCount(0);
    await expect(head(page).getByTestId("source-chip")).toHaveCount(0);

    // Marken: Datum mit Dauer, Teilnehmende, Projekt, Sprache.
    const marks = page.getByTestId("rec-detail-chips");
    const date = marks.getByTestId("date-chip");
    await expect(date).toContainText("2026");
    await expect(date.getByTestId("duration-chip")).toHaveText("59 Min.");
    await expect(marks.getByTestId("participants-chip")).toContainText(
      "4 Teilnehmende",
    );
    await expect(marks.getByTestId("project-chip")).toContainText(
      "Geschäftlich",
    );
    await expect(marks.getByTestId("language-chip")).toContainText("Deutsch");
    for (const id of [
      "date-chip",
      "participants-chip",
      "project-chip",
      "language-chip",
    ]) {
      const mark = marks.getByTestId(id);
      // Symbol und Text, 30 px hoch, 1 px Rand, Radius 6.
      await expect(mark.locator("svg").first()).toBeVisible();
      const style = await mark.evaluate((el) => {
        const cs = getComputedStyle(el);
        return {
          height: el.getBoundingClientRect().height,
          border: cs.borderTopWidth,
          radius: cs.borderTopLeftRadius,
        };
      });
      expect(style.height, id).toBeCloseTo(30, 0);
      expect(style.border, id).toBe("1px");
      expect(style.radius, id).toBe("6px");
    }
  });

  test("jede Marke öffnet, was es dafür schon gibt", async ({ page }) => {
    await install(page);
    await openM2(page);
    await page.getByTestId("date-chip").click();
    const details = page.getByRole("dialog", { name: "Details" });
    await expect(details).toBeVisible();
    await expect(details.getByTestId("details-source")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(details).toHaveCount(0);

    await page.getByTestId("participants-chip").click();
    await expect(page.getByTestId("participants-popover")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("participants-popover")).toHaveCount(0);

    await page.getByTestId("project-chip").click();
    await expect(
      page.getByRole("dialog", { name: "In Projekt verschieben …" }),
    ).toBeVisible();
    await page.keyboard.press("Escape");

    await page.getByTestId("language-chip").click();
    await expect(page.getByRole("dialog", { name: /Sprache/ })).toBeVisible();
  });

  test("Menü „Kopieren“: Einträge und die bisherigen Handler", async ({
    page,
    context,
    baseURL,
  }) => {
    await context.grantPermissions(["clipboard-read", "clipboard-write"], {
      origin: baseURL,
    });
    await install(page);
    await openM2(page);
    await page.getByTestId("meeting-copy-menu").click();
    const menu = page.getByRole("menu", { name: "Kopieren und weitergeben" });
    await expect(menu).toBeVisible();
    await expect(menu.getByRole("menuitem")).toHaveText([
      "Protokoll kopieren",
      /^Transkript kopieren/,
      "Nur Text kopieren",
      /^Protokoll speichern …/,
      /^Transkript speichern …/,
      /^Exportieren …/,
      /^Per E-Mail …/,
    ]);
    // Transkript kopieren = bisheriger Knopf „Kopieren“ (mit Sprechern und Zeitmarken).
    await page
      .getByTestId("copy-menu-transcript")
      .evaluate((el) => (el as HTMLElement).click());
    await expect(menu).toHaveCount(0);
    const text = await page.evaluate(() => navigator.clipboard.readText());
    expect(text).toMatch(/\[0:\d\d\]: /);

    // Exportieren … = bisheriger Exportdialog, Per E-Mail … = Follow-up-Dialog.
    await choose(page, "meeting-copy-menu", "copy-menu-export");
    await expect(
      page.getByRole("dialog", { name: "Besprechung exportieren" }),
    ).toBeVisible();
    await page.keyboard.press("Escape");
    await choose(page, "meeting-copy-menu", "copy-menu-email");
    await expect(page.getByRole("dialog", { name: /Follow-up/ })).toBeVisible();
    expect((await calls(page, "meeting_followup_draft"))[0].args).toEqual({
      meetingId: "m2",
    });
  });

  for (const nativeFails of [false, true]) {
    test(`„Protokoll kopieren“ aus geschlossenem Reiter ohne Clipboard-Berechtigung: ${nativeFails ? "Fehler sichtbar" : "nativer Rückfall"}`, async ({
      page,
      context,
    }) => {
      await context.clearPermissions();
      await install(page);
      const body = "# Testprotokoll\n\nSynthetischer Beschluss: Probe bestanden.";
      await page.addInitScript(
        ({ body, nativeFails }) => {
          const w = window as any;
          w.__documents[0].body = body;
          w.__nativeClipboard = "vorher";
          // WebKit lehnt den Aufruf nach Laden und Effect mangels Geste ab.
          // Keine Browser-Freigabe soll diesen Pfad verdecken.
          const denied = async () => {
            throw new DOMException("Clipboard denied", "NotAllowedError");
          };
          Object.defineProperty(navigator, "clipboard", {
            configurable: true,
            value: { write: denied, writeText: denied },
          });
          const inner = w.__TAURI_INTERNALS__.invoke;
          w.__TAURI_INTERNALS__.invoke = async (
            cmd: string,
            args: Record<string, any> = {},
          ) => {
            if (cmd === "plugin:clipboard-manager|write_text") {
              w.__calls.push({ cmd, args });
              if (nativeFails) throw new Error("Native clipboard unavailable");
              w.__nativeClipboard = args.text;
              return;
            }
            return inner(cmd, args);
          };
        },
        { body, nativeFails },
      );
      await openM2(page);
      await expect(
        head(page).getByRole("tab", { name: "Transkript", exact: true }),
      ).toHaveAttribute("aria-selected", "true");
      await expect(page.getByTestId("minutes-doc")).toHaveCount(0);
      await page.getByTestId("meeting-copy-menu").click();
      // Echte Nutzergeste, kein HTMLElement.click() nach evaluate.
      await page.getByTestId("copy-menu-minutes").click();
      await expect(
        head(page).getByRole("tab", { name: "Protokoll", exact: true }),
      ).toHaveAttribute("aria-selected", "true");
      await expect(page.getByTestId("minutes-doc")).toBeVisible();
      // Gegenprobe ohne Rückfall: kein nativer Schreibaufruf, Inhalt bleibt „vorher“.
      await expect
        .poll(
          async () =>
            (await calls(page, "plugin:clipboard-manager|write_text")).length,
        )
        .toBe(1);
      expect(
        (await calls(page, "plugin:clipboard-manager|write_text"))[0].args.text,
      ).toBe(body);
      const error = page
        .getByTestId("minutes-view")
        .getByText(/Das Protokoll konnte nicht kopiert werden/);
      if (nativeFails) {
        await expect(error).toBeVisible();
        expect(
          await page.evaluate(() => (window as any).__nativeClipboard),
        ).toBe("vorher");
      } else {
        await expect
          .poll(() => page.evaluate(() => (window as any).__nativeClipboard))
          .toBe(body);
        await expect(error).toHaveCount(0);
        // Im offenen Reiter bleibt Speichern erreichbar.
        await choose(page, "meeting-copy-menu", "copy-menu-minutes-save");
        await expect
          .poll(async () => (await calls(page, "plugin:dialog|save")).length)
          .toBe(1);
      }
    });
  }

  test("Menü „Mehr“: alle übrigen Aktionen beschriftet, Dokument-Einträge im Reiter Protokoll", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    await page.getByTestId("meeting-menu").click();
    const menu = page.getByRole("menu", { name: "Weitere Aktionen" });
    await expect(menu).toBeVisible();
    const names = await menu.getByRole("menuitem").allInnerTexts();
    for (const name of [
      "Neu transkribieren …",
      "Aufnahme zuschneiden …",
      "Übersetzen nach …",
      "Umbenennen",
      "Details …",
      "Besprechung löschen …",
    ])
      expect(names.join("\n")).toContain(name);
    // Im Transkript gibt es keine Dokument-Einträge.
    await expect(page.getByTestId("menu-doc-readaloud")).toHaveCount(0);
    await page.keyboard.press("Escape");

    // Ein Eintrag löst den bisherigen Handler aus: Neu transkribieren öffnet den Dialog.
    await choose(page, "meeting-menu", "menu-retranscribe");
    await expect(page.getByTestId("retranscribe-dialog")).toBeVisible();
    await page.keyboard.press("Escape");

    // Im Reiter Protokoll: Vorlesen startet die Sprachausgabe wie der bisherige Knopf.
    await head(page)
      .getByRole("tab", { name: "Protokoll", exact: true })
      .click();
    await expect(page.getByTestId("minutes-doc")).toBeVisible();
    await page.getByTestId("meeting-menu").click();
    await expect(page.getByTestId("menu-doc-readaloud")).toHaveText(
      "Protokoll vorlesen",
    );
    await expect(page.getByTestId("menu-doc-edit")).toBeEnabled();
    await page
      .getByTestId("menu-doc-readaloud")
      .evaluate((el) => (el as HTMLElement).click());
    await expect
      .poll(async () => (await calls(page, "tts_speak_text")).length)
      .toBe(1);

    // Bearbeiten öffnet den Editor wie der bisherige Stift.
    await choose(page, "meeting-menu", "menu-doc-edit");
    await expect(page.getByTestId("minutes-editor")).toBeVisible();
  });

  test("Tastatur: Enter, Leertaste und Pfeiltasten öffnen, Esc schließt, der Fokus kehrt zurück", async ({
    page,
  }) => {
    await install(page);
    await openM2(page);
    const copy = page.getByTestId("meeting-copy-menu");
    await copy.focus();
    await page.keyboard.press("Enter");
    const items = page.getByRole("menu").getByRole("menuitem");
    await expect(items.first()).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(items.nth(1)).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("menu")).toHaveCount(0);
    await expect(copy).toBeFocused();

    await page.keyboard.press("Space");
    await expect(items.first()).toBeFocused();
    await page.keyboard.press("End");
    await expect(items.last()).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(copy).toBeFocused();

    // Tab zum Menü „Mehr“; Pfeil nach unten öffnet, Enter wählt.
    await page.keyboard.press("Tab");
    const more = page.getByTestId("meeting-menu");
    await expect(more).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(items.first()).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(more).toBeFocused();
    await page.keyboard.press("ArrowUp");
    await expect(items.last()).toBeFocused();
    // Y9: Enter verschiebt direkt, Rueckgaengig ersetzt die Rueckfrage.
    await expect(items.last()).toHaveAttribute("data-testid", "menu-delete");
    await page.keyboard.press("Enter");
    await expect(page.getByRole("button", { name: "Rückgängig", exact: true })).toBeVisible();
    await expect(page.getByTestId("meeting-delete-confirm")).toHaveCount(0);
  });

  test("schmal (390): Aktionen nur als Symbol mit Namen, Marken brechen um, nichts ragt hinaus", async ({
    page,
  }) => {
    await install(page);
    await openM2(page, 390, 844);
    const copy = page.getByTestId("meeting-copy-menu");
    await expect(copy).toHaveAccessibleName("Kopieren");
    await expect(copy.getByText("Kopieren")).toBeHidden();
    const headBox = (await head(page).boundingBox())!;
    for (const id of [
      "meeting-copy-menu",
      "meeting-menu",
      "date-chip",
      "participants-chip",
      "project-chip",
      "language-chip",
    ]) {
      const box = (await page.getByTestId(id).boundingBox())!;
      expect(box.x, id).toBeGreaterThanOrEqual(headBox.x);
      expect(box.x + box.width, id).toBeLessThanOrEqual(
        headBox.x + headBox.width + 0.5,
      );
    }
    const overflow = await page.evaluate(
      () =>
        document.documentElement.scrollWidth >
        document.documentElement.clientWidth,
    );
    expect(overflow).toBe(false);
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
      test(`Kopf mit Protokoll (${suffix})`, async ({ page }) => {
        const m2 = MEETINGS.find((m) => m.id === "m2") as Record<
          string,
          unknown
        >;
        expect(m2).toBeTruthy();
        await install(page, theme);
        await openM2(page, view.width, view.height);
        await head(page)
          .getByRole("tab", { name: "Protokoll", exact: true })
          .click();
        await expect(page.getByTestId("minutes-doc")).toBeVisible();
        await page.mouse.move(0, 0);
        await page.screenshot({
          path: join(SHOT_DIR, `y1-kopf-${suffix}.png`),
        });
        await page.getByTestId("meeting-copy-menu").click();
        await expect(page.getByRole("menu")).toBeVisible();
        await page.screenshot({
          path: join(SHOT_DIR, `y1-kopieren-${suffix}.png`),
        });
        await page.keyboard.press("Escape");
        await page.getByTestId("meeting-menu").click();
        await expect(page.getByRole("menu")).toBeVisible();
        await page.screenshot({
          path: join(SHOT_DIR, `y1-mehr-${suffix}.png`),
        });
      });
    }
  }
});
