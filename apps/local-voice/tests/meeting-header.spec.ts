import { test, expect, type Page } from "@playwright/test";
import {
  PROGRESS,
  TITLE_M2,
  TITLE_M3,
  VIEWPORTS,
  calls,
  emitMeeting,
  installRecMock,
  openRecordings,
  pickMeeting,
} from "./recLayoutMock";

// Aufnahmen-Oberflaeche (Goal aufnahmen-ui, M4): kompakter Detailkopf, Symbolzeile
// mit Tooltips, Menue "☰", Details-Dialog, Neu-transkribieren-Dialog und der
// Startdialog der Aufnahme. AK5 (Kopf <= 120 px, Vollinfo im Dialog,
// Neu-Transkription im Menue, Tooltips mit Maus und Tastatur), Teil von AK9.

test.beforeEach(async ({ page }) => {
  await installRecMock(page);
});

const head = (page: Page) => page.getByTestId("rec-detail-head");

const openM2 = async (page: Page, width = 1366, height = 768) => {
  await openRecordings(page, width, height);
  await pickMeeting(page, "m2");
  await expect(page.locator('[data-segment-index="0"]')).toBeVisible();
};

/** Menue "☰" oeffnen und einen Eintrag waehlen (per JS-Klick: das Menue schliesst bei Scroll). */
const chooseMenu = async (page: Page, testId: string) => {
  await page.getByTestId("meeting-menu").click();
  await expect(page.getByRole("menu")).toBeVisible();
  await page.getByTestId(testId).evaluate((el) => (el as HTMLElement).click());
};

const PARTICIPANTS = [
  "Anna Berg",
  "Bernd Alt",
  "Clara Neu",
  "Dirk Voss",
  "Eva Holm",
].map((name, i) => ({
  human_id: `h${i}`,
  name,
  email: null,
  company: null,
  role: i === 0 ? "organizer" : "attendee",
  source: "calendar",
  is_self: false,
  meeting_count: 1,
}));

// ---------------------------------------------------------------------------
// AK5: Kopf
// ---------------------------------------------------------------------------

// lva#1023 („ruhiger Kopf“): der Titel ist groß (28 px, schmal 24 px, höchstens zwei
// Zeilen), die Marken haben 30 px und brechen um. Die frühere Grenze von 120 px galt für
// die kleine Chipzeile; die neue Obergrenze deckt zwei Titelzeilen und zwei Markenzeilen
// ab (in der dreispaltigen Ansicht ist die Mitte bis Y2 schmal).
const HEAD_MAX = { "1920": 200, "1366": 200, "480": 200 } as const;

test.describe("Detailkopf", () => {
  for (const label of ["1920", "1366", "480"] as const) {
    test(`AK5: Kopf vom Anfang bis zur Unterkante der Reiter <= ${HEAD_MAX[label]} px (${label})`, async ({
      page,
    }) => {
      const vp = VIEWPORTS[label];
      await openM2(page, vp.width, vp.height);
      const box = (await head(page).boundingBox())!;
      const tabs = (await head(page).getByRole("tablist").boundingBox())!;
      expect(tabs.y + tabs.height - box.y, label).toBeLessThanOrEqual(
        HEAD_MAX[label],
      );
      expect(box.height, label).toBeLessThanOrEqual(HEAD_MAX[label]);
    });
  }

  // lva#1023: bei 1366 ist die Mitte neben Liste und Bedienspalte nur ~400 px breit, die
  // 30-px-Marken (Status, Datum, Teilnehmende, Projekt) stehen dort je in einer Zeile.
  // Mit Y2 (Bedienspalte entfaellt) wird die Mitte breit und die Marken ruecken zusammen.
  test("AK5: auch mit Teilnehmenden, Projekten und laufender Verarbeitung bleibt der Kopf begrenzt (1366: <= 270 px)", async ({
    page,
  }) => {
    await page.addInitScript((list) => {
      (window as any).__participants = { m2: list };
    }, PARTICIPANTS);
    await openM2(page);
    await emitMeeting(page, { ...PROGRESS, meeting_id: "m2" });
    await expect(page.getByTestId("status-chip")).toHaveAttribute(
      "data-state",
      "processing",
    );
    // G4: ein Chip "5 Teilnehmende: Anna Berg, Bernd Alt, Clara Neu, +2"; der
    // Rest und die volle Liste stehen im Tooltip bzw. im Popover.
    const chip = page.getByTestId("participants-chip");
    await expect(chip).toContainText("5 Teilnehmende");
    await expect(head(page)).toContainText("+2");
    const box = (await head(page).boundingBox())!;
    expect(box.height).toBeLessThanOrEqual(270);
    await chip.click();
    const rows = page.getByTestId("participant-row");
    await expect(rows).toHaveCount(5);
    await expect(rows.first().getByTestId("participant-name")).toHaveText(
      "Anna Berg",
    );
  });

  test("AK5: mit eingeklappter Bedienung bleibt der vollständige Kopf <= 200 px", async ({
    page,
  }) => {
    await page.addInitScript((list) => {
      (window as any).__participants = { m2: list };
    }, PARTICIPANTS);
    await openM2(page);
    await emitMeeting(page, { ...PROGRESS, meeting_id: "m2" });
    await expect(page.getByTestId("status-chip")).toHaveAttribute(
      "data-state",
      "processing",
    );
    await expect(page.getByTestId("participants-chip")).toContainText(
      "5 Teilnehmende",
    );
    await expect(page.getByTestId("project-chip")).toBeVisible();
    await expect(page.getByTestId("right-collapse")).toHaveCount(0);
    await expect(page.getByTestId("rec-controls")).toHaveCount(0);
    const box = (await head(page).boundingBox())!;
    const tabs = (await head(page).getByRole("tablist").boundingBox())!;
    expect(box.height).toBeLessThanOrEqual(200);
    expect(tabs.y + tabs.height - box.y).toBeLessThanOrEqual(200);
  });

  test("Kopf: Titel, Chips und Reiter; der grosse Statusblock und der Neu-transkribieren-Kasten entfallen", async ({
    page,
  }) => {
    await openM2(page);
    const content = page.getByTestId("rec-content");
    await expect(
      content.getByRole("heading", { name: TITLE_M2 }),
    ).toBeVisible();
    // Fertig ist der Normalfall: kein Status-Chip im Kopf.
    await expect(page.getByTestId("status-chip")).toHaveCount(0);
    // lva#1023: die Quelle steht nicht mehr als eigene Marke, sondern im Tooltip
    // der Datumsmarke (und im Details-Dialog).
    await expect(page.getByTestId("source-chip")).toHaveCount(0);
    await expect(page.getByTestId("date-chip")).toHaveAttribute(
      "data-source",
      "import",
    );
    await page.getByTestId("date-chip").hover();
    await expect(page.getByRole("tooltip")).toContainText("Datei-Import");
    await expect(page.getByTestId("duration-chip")).toHaveText("59 Min.");
    await expect(page.getByTestId("project-chip")).toContainText(
      "Geschäftlich",
    );
    await expect(page.getByTestId("project-chip")).toContainText("+1");
    // G4: Mitte = Transkript und Protokoll; Notizen und KI-Notizen rechts unten.
    for (const name of ["Transkript", "Protokoll"]) {
      await expect(
        head(page).getByRole("tab", { name, exact: true }),
      ).toBeVisible();
    }
    await expect(head(page).getByRole("tab", { name: "Meine Notizen", exact: true })).toBeVisible();
    await expect(page.getByTestId("status-ask")).toBeVisible();
    // Die Rastertabelle und der Kasten sind weg; beides steht im Dialog bzw. Menue.
    await expect(content.getByText("Einwilligung bestätigt")).toHaveCount(0);
    await expect(
      content.getByRole("button", { name: "Neu transkribieren" }),
    ).toHaveCount(0);
    // Die Vorlagenwahl steht nicht als Auswahl in den Reitern Notizen / KI-Notizen
    // und Protokoll (sie steht im Menue).
    const lower = page.getByTestId("rec-content");
    await expect(lower.locator(".app-select__control")).toHaveCount(0);
    await head(page).getByRole("tab", { name: "Protokoll", exact: true }).click();
    await lower.getByRole("tab", { name: "KI-Notizen" }).click();
    await expect(lower.locator(".app-select__control")).toHaveCount(0);
    await head(page).getByRole("tab", { name: "Protokoll" }).click();
    await expect(content.locator(".app-select__control")).toHaveCount(0);
  });

  test("Titel: Klick benennt um, Enter speichert, Escape verwirft", async ({
    page,
  }) => {
    await openM2(page);
    await page.getByTestId("meeting-title").click();
    const input = page.getByTestId("meeting-title-input");
    await expect(input).toBeFocused();
    await input.fill("Neuer Titel");
    await input.press("Escape");
    await expect(input).toHaveCount(0);
    expect(await calls(page, "meetings_rename")).toHaveLength(0);
    await expect(page.getByTestId("meeting-title")).toHaveText(TITLE_M2);

    await page.getByTestId("meeting-title").click();
    await input.fill("Neuer Titel");
    await input.press("Enter");
    await expect(page.getByTestId("meeting-title")).toHaveText("Neuer Titel");
    expect((await calls(page, "meetings_rename"))[0].args).toEqual({
      meetingId: "m2",
      title: "Neuer Titel",
    });
    // Die Liste zieht nach.
    await expect(page.locator('[data-meeting-id="m2"]')).toContainText(
      "Neuer Titel",
    );
  });

  test("Titel: F2 benennt um (Titel fokussiert und global)", async ({
    page,
  }) => {
    await openM2(page);
    await page.getByTestId("meeting-title").focus();
    await page.keyboard.press("F2");
    await expect(page.getByTestId("meeting-title-input")).toBeFocused();
    await page.keyboard.press("Escape");
    // Ohne Fokus im Titel, aber auch nicht in einem Eingabefeld.
    await page
      .getByTestId("rec-detail-chips")
      .click({ position: { x: 3, y: 1 } });
    await page.keyboard.press("F2");
    await expect(page.getByTestId("meeting-title-input")).toBeFocused();
  });

  test("Details-Dialog: Status, Quelle, Datei, Spuren, Beginn, Dauer, Sprache, Modell, Einwilligung, Audio-Loeschdatum, Segmente", async ({
    page,
  }) => {
    await openM2(page);
    await page.getByTestId("date-chip").click();
    const dialog = page.getByRole("dialog", { name: "Details" });
    await expect(dialog).toBeVisible();
    const row = (key: string) => dialog.getByTestId(`details-${key}`);
    await expect(row("title")).toHaveText(TITLE_M2);
    await expect(row("status")).toHaveText("Fertig");
    await expect(row("source")).toHaveText("Datei-Import");
    await expect(row("file")).toHaveText("SWK-Lastgang-2026-09-28.m4a");
    await expect(row("tracks")).toHaveText("Datei (ein Kanal)");
    await expect(row("projects")).toHaveText("Geschäftlich, Kunde Stadtwerke");
    await expect(row("started")).toContainText("2026");
    await expect(row("duration")).toHaveText("59:00");
    await expect(row("language")).toHaveText("Deutsch");
    await expect(row("model")).toContainText("Besprechungsmodell");
    await expect(row("consent")).toContainText("2026");
    await expect(row("retention")).toContainText("2026");
    await expect(row("segments")).toHaveText("60");
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    // Auch das Menue fuehrt zum Dialog.
    await chooseMenu(page, "menu-details");
    await expect(page.getByRole("dialog", { name: "Details" })).toBeVisible();
  });

  test("Ton löschen gibt die Player frei und behält die Besprechung", async ({
    page,
  }) => {
    await openM2(page);
    await page.getByTestId("date-chip").click();
    const dialog = page.getByRole("dialog", { name: "Details" });
    await dialog.getByRole("button", { name: "Ton löschen" }).click();
    await expect
      .poll(() => calls(page, "meetings_delete_audio"))
      .toEqual([{ cmd: "meetings_delete_audio", args: { meetingId: "m2" } }]);
    await expect(page.locator("audio[src]")).toHaveCount(0);
    await expect(dialog.getByTestId("details-title")).toHaveText(TITLE_M2);
    expect(await calls(page, "meetings_delete")).toEqual([]);
  });

  test("Ausstehende Tonlöschung bleibt sichtbar und lässt sich wiederholen", async ({
    page,
  }) => {
    await openM2(page);
    await page.evaluate(() => {
      const w = window as any;
      const meeting = w.__meetings.find((m: { id: string }) => m.id === "m2");
      meeting.mic_audio_path = null;
      meeting.audio_retention_until = 0;
      w.__segments = [];
      w.__documents = [];
      w.__emit("meeting-audio-removed", ["m2", true]);
    });
    await expect(page.getByText(/Ton konnte nicht vollständig/)).toBeVisible();
    await expect(page.locator("audio[src]")).toHaveCount(0);
    await page.getByTestId("date-chip").click();
    const dialog = page.getByRole("dialog", { name: "Details" });
    await expect(dialog.getByTestId("details-segments")).toHaveText("0");
    await dialog.getByRole("button", { name: "Ton löschen" }).click();
    await expect(page.getByText(/Ton konnte nicht vollständig/)).toHaveCount(0);
  });

  test("Projekt-Chip und Menue: In Projekt verschieben oeffnet die Auswahl mit den aktuellen Projekten", async ({
    page,
  }) => {
    await openM2(page);
    await page.getByTestId("project-chip").click();
    const dialog = page.getByRole("dialog", {
      name: "In Projekt verschieben …",
    });
    await expect(dialog).toBeVisible();
    const box = (name: string) => dialog.getByRole("checkbox", { name });
    await expect(box("Geschäftlich")).toHaveAttribute("aria-checked", "true");
    await expect(box("Kunde Stadtwerke")).toHaveAttribute(
      "aria-checked",
      "true",
    );
    await expect(box("Privat")).toHaveAttribute("aria-checked", "false");
    await box("Privat").click();
    await dialog.getByRole("button", { name: "Speichern" }).click();
    await expect(dialog).toHaveCount(0);
    expect((await calls(page, "meetings_set_folders")).at(-1)!.args).toEqual({
      meetingId: "m2",
      folderIds: ["f2", "f3", "f1"],
    });
    await expect(page.getByTestId("project-chip")).toContainText("Privat");
    // Ueber das Menue derselbe Dialog.
    await chooseMenu(page, "menu-move");
    await expect(
      page.getByRole("dialog", { name: "In Projekt verschieben …" }),
    ).toBeVisible();
  });
});

// ---------------------------------------------------------------------------
// AK5 / AK9: Symbolzeile, Menue, Tooltips
// ---------------------------------------------------------------------------

test.describe("Symbolzeile und Menue", () => {
  test("Kopfmenues ersetzen die Symbolzeile, Fragen hat ein Tastaturkuerzel", async ({ page }) => {
    await openM2(page);
    await expect(page.getByTestId("rec-actions")).toHaveCount(0);
    for (const id of ["meeting-copy-menu", "meeting-menu"]) {
      await expect(head(page).getByTestId(id)).toHaveAttribute("aria-haspopup", "menu");
    }
    await expect(page.getByTestId("status-ask")).toHaveAttribute("aria-keyshortcuts", "Control+J");
    await page.getByTestId("meeting-menu").click();
    for (const id of ["menu-people", "menu-chat", "menu-playback"]) {
      await expect(page.getByTestId(id)).toBeVisible();
    }
  });

  test("AK5: Tooltips mit Maus - Name und Kurzerklaerung, verbunden per aria-describedby", async ({
    page,
  }) => {
    await openM2(page);
    for (const [id, name] of [
      ["meeting-copy-menu", "Kopieren"] as const,
      ["meeting-menu", "Mehr"] as const,
    ]) {
      const button = page.getByTestId(id);
      await button.hover();
      const tip = page.getByRole("tooltip");
      await expect(tip, id).toBeVisible();
      await expect(tip.locator("strong")).toHaveText(name);
      // Zweite Zeile: die Kurzerklaerung.
      await expect(tip.locator("div.text-xs")).not.toHaveText("");
      const tipId = await tip.getAttribute("id");
      await expect(button).toHaveAttribute("aria-describedby", tipId!);
      await page.mouse.move(5, 5);
      await expect(tip).toHaveCount(0);
    }
  });

  test("AK5/AK9: Kopfmenues sind per Tab erreichbar und zeigen Tooltips", async ({ page }) => {
    await openM2(page);
    await page.getByTestId("meeting-copy-menu").focus();
    await expect(page.getByRole("tooltip").locator("strong")).toHaveText("Kopieren");
    await page.keyboard.press("Tab");
    await expect(page.getByTestId("meeting-menu")).toBeFocused();
    await expect(page.getByRole("tooltip").locator("strong")).toHaveText("Mehr");
    await page.keyboard.press("Escape");
    await expect(page.getByRole("tooltip")).toHaveCount(0);
  });

  test("Titel, Menüs und Datumsmarke haben ebenfalls ein Tooltip (Maus und Tastatur)", async ({
    page,
  }) => {
    await openM2(page);
    // lva#1023: „Kopieren“ und „Mehr“ statt Info-Symbol und Menü.
    await page.getByTestId("meeting-copy-menu").focus();
    await expect(page.getByRole("tooltip").locator("strong")).toHaveText(
      "Kopieren",
    );
    await page.keyboard.press("Tab");
    await expect(page.getByTestId("meeting-menu")).toBeFocused();
    await expect(page.getByRole("tooltip").locator("strong")).toHaveText(
      "Mehr",
    );
    // Tab: weiter zur Datumsmarke, die die Details öffnet.
    await page.keyboard.press("Tab");
    await expect(page.getByTestId("date-chip")).toBeFocused();
    await expect(page.getByRole("tooltip").locator("strong")).toHaveText(
      "Datum und Uhrzeit",
    );
    await page.keyboard.press("Escape");
    await page.getByTestId("meeting-title").hover();
    await expect(page.getByRole("tooltip").locator("strong")).toHaveText(
      "Umbenennen",
    );
    await expect(page.getByTestId("meeting-title")).toHaveAttribute(
      "aria-describedby",
      (await page.getByRole("tooltip").getAttribute("id"))!,
    );
  });

  test("Menue: alle Eintraege in der vorgesehenen Reihenfolge, Pfeiltasten und Esc", async ({
    page,
  }) => {
    await openM2(page);
    await page.getByTestId("meeting-menu").click();
    const items = page.getByRole("menuitem");
    // lva#1023: „Nur Text kopieren“ und „Transkript als Datei …“ stehen jetzt unter
    // „Kopieren“ (Test „Kopieren-Menü“ in meeting-quiet-header.spec.ts).
    await expect(items).toHaveCount(17);
    const labels = (await items.allTextContents()).map((t) => t.trim());
    expect(labels).toEqual([
      "Personen",
      "Fragen",
      "Wiedergabe öffnen",
      "Neu transkribieren …",
      "Aufnahme zuschneiden …",
      "Audiodatei anhängen …",
      "Übersetzen nach …",
      "KI-Notizen neu erzeugen",
      "Protokoll neu erzeugen",
      "Neu erzeugen mit Vorlage …",
      "Vorlage wählen …",
      "Vorlagen verwalten …",
      "Sprecher benennen …",
      "UmbenennenF2",
      "In Projekt verschieben …",
      "Details …",
      "Besprechung löschen …",
    ]);
    await expect(items.first()).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(items.nth(1)).toBeFocused();
    await page.keyboard.press("End");
    await expect(items.last()).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("menu")).toHaveCount(0);
    await expect(page.getByTestId("meeting-menu")).toBeFocused();
  });

  test("Menue: Umbenennen startet die Bearbeitung des Titels", async ({
    page,
  }) => {
    await openM2(page);
    await chooseMenu(page, "menu-rename");
    await expect(page.getByTestId("meeting-title-input")).toBeFocused();
  });

  test("Menue: Vorlage waehlen oeffnet einen Dialog mit der Vorlagenwahl (nicht doppelt als Karte)", async ({
    page,
  }) => {
    await openM2(page);
    await chooseMenu(page, "menu-template");
    const dialog = page.getByRole("dialog", { name: "Vorlage wählen" });
    await expect(dialog.locator(".app-select__control")).toHaveCount(1);
    await expect(
      dialog.getByRole("button", { name: "Vorlagen verwalten …" }),
    ).toBeVisible();
    // Die Aufnahmezeile rechts traegt keine Vorlagenwahl mehr.
    await expect(
      page.getByTestId("rec-controls").getByTestId("record-template"),
    ).toHaveCount(0);
  });

  test("Menue: KI-Notizen und Protokoll neu erzeugen starten den Lauf und zeigen den Reiter", async ({
    page,
  }) => {
    await openM2(page);
    await chooseMenu(page, "menu-regen-notes");
    await expect
      .poll(async () => (await calls(page, "meeting_notes_enhance")).length)
      .toBe(1);
    expect((await calls(page, "meeting_notes_enhance"))[0].args).toEqual({
      meetingId: "m2",
      templateId: null,
      // G5: aktive Fassung, Ausgabesprache = Sprache der App
      basis: { variant_id: null, output_language: "de" },
    });
    await expect(
      page.getByTestId("rec-content").getByRole("tab", { name: "KI-Notizen" }),
    ).toHaveAttribute("aria-selected", "true");
    await chooseMenu(page, "menu-regen-minutes");
    await expect
      .poll(async () => (await calls(page, "meetings_generate_minutes")).length)
      .toBe(1);
    expect((await calls(page, "meetings_generate_minutes"))[0].args).toEqual({
      meetingId: "m2",
      templateId: null,
      // G5: aktive Fassung, Ausgabesprache = Sprache der App
      basis: { variant_id: null, output_language: "de" },
    });
    await expect(
      head(page).getByRole("tab", { name: "Protokoll" }),
    ).toHaveAttribute("aria-selected", "true");
  });

  test("Menue: Nur Text kopieren legt das Transkript ohne Zeitmarken in die Zwischenablage", async ({
    page,
    baseURL,
  }) => {
    await page
      .context()
      .grantPermissions(["clipboard-read", "clipboard-write"], {
        origin: baseURL,
      });
    await openM2(page);
    // Seit Y1 (#1023) liegt "Nur Text kopieren" im Menue "Kopieren".
    await page.getByTestId("meeting-copy-menu").click();
    await expect(page.getByRole("menu")).toBeVisible();
    await page
      .getByTestId("menu-copy-plain")
      .evaluate((el) => (el as HTMLElement).click());
    const text = await page.evaluate(() => navigator.clipboard.readText());
    expect(text.startsWith("Guten Morgen zusammen")).toBe(true);
    expect(text).not.toContain("[0:04]");
    // Y2: auch die Fassung mit Zeitmarken steht im Kopieren-Menue.
    await page.getByTestId("meeting-copy-menu").click();
    await page.getByTestId("copy-menu-transcript").click();
    await expect.poll(() => page.evaluate(() => navigator.clipboard.readText()))
      .toContain("[0:04]: Guten Morgen zusammen");
  });

  test("Menue: Loeschen fragt nach, Abbrechen loescht nichts, Bestaetigen loescht und schliesst die Ansicht", async ({
    page,
  }) => {
    await openM2(page);
    await chooseMenu(page, "menu-delete");
    const dialog = page.getByRole("dialog", { name: "Besprechung löschen?" });
    await expect(dialog).toBeVisible();
    // Fusszeile (das Kreuz oben traegt denselben Namen).
    await dialog.getByRole("button", { name: "Abbrechen" }).last().click();
    expect(await calls(page, "meetings_delete")).toHaveLength(0);
    await expect(head(page)).toBeVisible();

    await chooseMenu(page, "menu-delete");
    await page.getByTestId("meeting-delete-confirm").click();
    await expect
      .poll(async () => (await calls(page, "meetings_delete")).length)
      .toBe(1);
    expect((await calls(page, "meetings_delete"))[0].args).toEqual({
      meetingId: "m2",
    });
    await expect(head(page)).toHaveCount(0);
  });
});

// ---------------------------------------------------------------------------
// Neu transkribieren (Dialog, B17-Hinweis)
// ---------------------------------------------------------------------------

test.describe("Neu transkribieren", () => {
  test("Dialog mit Modellwahl und dem korrekten Hinweis; Start ruft den Befehl und schliesst", async ({
    page,
  }) => {
    await openM2(page);
    await chooseMenu(page, "menu-retranscribe");
    const dialog = page.getByRole("dialog", { name: "Neu transkribieren" });
    await expect(dialog).toBeVisible();
    await expect(
      dialog.getByText("Eingestelltes Besprechungsmodell"),
    ).toBeVisible();
    // B17: das Transkript wird waehrend des Laufs ersetzt, bei einem Stopp bleibt der neue Teil.
    await expect(dialog.getByTestId("retranscribe-hint")).toHaveText(
      "Das bisherige Transkript bleibt als Fassung erhalten. Während der Lauf fortschreitet, zeigt die Ansicht den neuen Text; erst am Ende wird er die aktive Fassung. Stoppst du vorher, bleibt das bisherige Transkript aktiv. Bei langen Aufzeichnungen dauert das eine Weile.",
    );
    expect(await calls(page, "meetings_retranscribe")).toHaveLength(0);
    await dialog.getByTestId("retranscribe-start").click();
    await expect(dialog).toHaveCount(0);
    expect((await calls(page, "meetings_retranscribe"))[0].args).toEqual({
      meetingId: "m2",
      modelId: null,
      // G5: Sprache automatisch erkennen
      language: null,
      range: null,
    });
  });

  test("Abbrechen startet nichts", async ({ page }) => {
    await openM2(page);
    await chooseMenu(page, "menu-retranscribe");
    await page
      .getByRole("dialog", { name: "Neu transkribieren" })
      .getByRole("button", { name: "Abbrechen" })
      .click();
    expect(await calls(page, "meetings_retranscribe")).toHaveLength(0);
  });

  test("der Eintrag ist gesperrt, solange eine Verarbeitung laeuft, und ohne Audio", async ({
    page,
  }) => {
    await openM2(page);
    await emitMeeting(page, { ...PROGRESS, meeting_id: "m2" });
    await expect(page.getByTestId("progress-line")).toBeVisible();
    await page.getByTestId("meeting-menu").click();
    await expect(page.getByTestId("menu-retranscribe")).toBeDisabled();
    await expect(page.getByTestId("menu-regen-notes")).toBeDisabled();
    await page.keyboard.press("Escape");

    // m3 hat keine Audiodatei.
    await pickMeeting(page, "m3");
    await expect(
      page.getByTestId("rec-content").getByRole("heading", { name: TITLE_M3 }),
    ).toBeVisible();
    await page.getByTestId("meeting-menu").click();
    await expect(page.getByTestId("menu-retranscribe")).toBeDisabled();
  });
});

// ---------------------------------------------------------------------------
// Bedienung: Aufnahme starten, Import, Link, laufende Aufnahme
// ---------------------------------------------------------------------------

test.describe("Bedienung oben rechts", () => {
  test("Zeile: Aufnahme starten (primaer), Import, Link einfuegen (aktiv seit A2, mit Tooltip)", async ({
    page,
  }) => {
    await openRecordings(page, 1366, 768);
    const row = page.getByTestId("rec-start");
    await expect(
      row.getByRole("button", { name: /Aufnahme starten/ }),
    ).toBeVisible();
    await expect(row.getByTestId("import-open")).toHaveAttribute(
      "aria-label",
      "Datei importieren",
    );
    const link = row.getByTestId("link-open");
    // A2 (#65): der Link-Knopf ist aktiv und oeffnet den YouTube-Dialog.
    await expect(link).toBeEnabled();
    const b = (await link.boundingBox())!;
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    const tip = page.getByRole("tooltip");
    await expect(tip.locator("strong")).toHaveText("Link einfügen");
    await expect(tip).toContainText("YouTube-Link als Quelle anlegen");
    // Keine Formularfelder mehr in der Bedienspalte.
    await expect(
      page
        .getByTestId("rec-controls")
        .getByPlaceholder("Titel der Besprechung"),
    ).toHaveCount(0);
    await expect(
      page.getByTestId("rec-controls").getByTestId("capture-system"),
    ).toHaveCount(0);
  });

  test("Startdialog: Titel, Projekt, Vorlage, System-Audio, mehrere Personen und Einwilligung; gestartet wird erst nach der Bestaetigung", async ({
    page,
  }) => {
    await page.addInitScript(() => {
      (window as any).__settings.meeting_notice = { enabled: true };
    });
    await openRecordings(page, 1366, 768);
    await page.getByRole("button", { name: /Aufnahme starten/ }).click();
    const dialog = page.getByRole("dialog", { name: "Aufnahme starten" });
    await expect(dialog).toBeVisible();
    // Einwilligung (§ 201 StGB) und der Hinweis an Teilnehmende (G2) stehen im Dialog.
    await expect(dialog).toContainText("Einwilligung erforderlich");
    await expect(dialog).toContainText("201 StGB");
    await expect(dialog.getByTestId("consent-notice")).toBeVisible();
    await expect(dialog.getByTestId("record-template")).toBeVisible();
    await expect(dialog.getByTestId("capture-system")).toBeChecked();
    await expect(dialog.getByTestId("diarize-mic")).not.toBeChecked();
    expect(await calls(page, "meetings_start")).toHaveLength(0);

    await dialog
      .getByPlaceholder("Titel der Besprechung")
      .fill("Kick-off Sommerfest");
    await dialog
      .getByTestId("start-project")
      .locator(".app-select__control")
      .click();
    await page.getByRole("option", { name: "Privat", exact: true }).click();
    await dialog
      .getByTestId("record-template")
      .locator(".app-select__control")
      .click();
    await page
      .getByRole("option", { name: "Kundengespräch / Vertrieb", exact: true })
      .click();
    // ToggleSwitch: das Eingabefeld ist unsichtbar (sr-only), der sichtbare Schalter
    // liegt darueber; wie in script-check.spec.ts mit force bedient.
    await dialog.getByTestId("diarize-mic").check({ force: true });
    // Bis hierher nichts gestartet.
    expect(await calls(page, "meetings_start")).toHaveLength(0);

    await dialog
      .getByRole("button", { name: "Alle Beteiligten haben zugestimmt" })
      .click();
    await expect(dialog).toHaveCount(0);
    await expect
      .poll(async () => (await calls(page, "meetings_start")).length)
      .toBe(1);
    expect((await calls(page, "meetings_start"))[0].args).toEqual({
      title: "Kick-off Sommerfest",
      consentConfirmed: true,
      captureSystem: true,
      targetMeetingId: null,
      noticeToken: null,
    });
    await expect
      .poll(async () => (await calls(page, "meetings_set_folders")).length)
      .toBe(1);
    expect((await calls(page, "meetings_set_folders"))[0].args).toEqual({
      meetingId: "m-neu",
      folderIds: ["f1"],
    });
    expect((await calls(page, "meetings_set_template"))[0].args).toEqual({
      meetingId: "m-neu",
      templateId: "builtin:vertrieb",
    });
    expect((await calls(page, "meetings_set_diarize_mic"))[0].args).toEqual({
      meetingId: "m-neu",
      enabled: true,
    });
    await expect(page.getByTestId("rec-live")).toBeVisible();
  });

  test("Startdialog: Abbrechen und Esc starten nichts", async ({ page }) => {
    await openRecordings(page, 1366, 768);
    await page.getByRole("button", { name: /Aufnahme starten/ }).click();
    const dialog = page.getByRole("dialog", { name: "Aufnahme starten" });
    await dialog.getByRole("button", { name: "Abbrechen" }).last().click();
    await expect(dialog).toHaveCount(0);
    await page.getByRole("button", { name: /Aufnahme starten/ }).click();
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    expect(await calls(page, "meetings_start")).toHaveLength(0);
  });

  test("Import: das Symbol oeffnet die Dateiwahl, danach die Einwilligung; erst die Bestaetigung importiert", async ({
    page,
  }) => {
    await openRecordings(page, 1366, 768);
    await page.evaluate(() => ((window as any).__pick = "C:/Audio/Kunde.m4a"));
    await page.getByTestId("import-open").click();
    const dialog = page.getByRole("dialog", {
      name: "Einwilligung erforderlich",
    });
    await expect(dialog).toContainText("Kunde.m4a");
    expect(await calls(page, "meetings_import_file")).toHaveLength(0);
    await dialog
      .getByRole("button", { name: "Alle Beteiligten haben zugestimmt" })
      .click();
    await expect
      .poll(async () => (await calls(page, "meetings_import_file")).length)
      .toBe(1);
    expect((await calls(page, "meetings_import_file"))[0].args).toEqual({
      path: "C:/Audio/Kunde.m4a",
      consentConfirmed: true,
      targetMeetingId: null,
    });
  });

  test("laufende Aufnahme: Zeile mit rotem Punkt, Uhr, Pegel, Pause und Stopp; Hinweis im Blatt - der Chip zeigt den Laufzustand, nicht 'Besprechungen'", async ({
    page,
  }) => {
    await installRecMock(page, { recording: true });
    await page.addInitScript(() => {
      (window as any).__settings.meeting_notice = { enabled: true };
    });
    await openRecordings(page, 1366, 768);
    const live = page.getByTestId("rec-live");
    await expect(live).toBeVisible();
    const chip = live.getByTestId("rec-state-chip");
    await expect(chip).toHaveText("Aufnahme läuft");
    await expect(live).toHaveAttribute("data-state", "recording");
    await expect(live).not.toContainText("Besprechungen");
    // Die Uhr startet bei der Aufnahmeposition (12:34) und zaehlt weiter.
    await expect(live.getByTestId("rec-clock")).toHaveText(/^12:3[4-9]$/);
    await expect(live.getByTestId("rec-levels")).toBeVisible();
    await expect(live.getByTestId("rec-pause")).toHaveAttribute(
      "aria-label",
      "Pause",
    );
    await expect(live.getByTestId("rec-stop")).toHaveAttribute(
      "aria-label",
      "Beenden",
    );
    // Y5: der Hinweis steht in der Kapsel; sein Zustand bleibt im Namen.
    await expect(page.getByTestId("recording-notice-open")).toHaveCount(1);
    await expect(live.getByTestId("recording-notice-open")).toHaveAttribute(
      "aria-label",
      "Hinweis an Teilnehmende, noch nicht bereitgestellt",
    );
    // Kein zweiter Start waehrend der Aufnahme.
    await expect(page.getByTestId("rec-start")).toHaveCount(0);

    await emitMeeting(page, {
      kind: "state",
      meeting_id: "m1",
      status: "recording",
      paused: true,
    });
    await expect(chip).toHaveText("Pausiert");
    await expect(live).toHaveAttribute("data-state", "paused");
    await expect(live.getByTestId("rec-resume")).toHaveAttribute(
      "aria-label",
      "Weiter",
    );
  });

  test("laufende Aufnahme: Pegel kommen aus den Ereignissen, Stopp ruft den Befehl", async ({
    page,
  }) => {
    await installRecMock(page, { recording: true });
    await openRecordings(page, 1366, 768);
    await emitMeeting(page, { kind: "levels", mic: 0.5, system: 0.25 });
    const bars = page.getByTestId("rec-levels").locator("> div > div");
    await expect(bars.first()).toHaveAttribute("style", /width: 50%/);
    await expect(bars.nth(1)).toHaveAttribute("style", /width: 25%/);
    await page.getByTestId("rec-stop").click();
    await expect
      .poll(async () => (await calls(page, "meetings_stop")).length)
      .toBe(1);
  });

  test("laufende Aufnahme: die Kapsel passt in das Dock (480)", async ({
    page,
  }) => {
    await installRecMock(page, { recording: true });
    await openRecordings(page, 480, 800);
    const live = (await page.getByTestId("rec-live").boundingBox())!;
    const controls = (await page.getByTestId("meeting-one-sheet").boundingBox())!;
    expect(live.x + live.width).toBeLessThanOrEqual(
      controls.x + controls.width + 1,
    );
    expect(live.x).toBeGreaterThanOrEqual(controls.x - 1);
    // Y5: die Optionen und der Teilnehmerhinweis duerfen schmal auf eine
    // zweite Zeile umbrechen; die Kapsel bleibt vollstaendig im Dock.
    const dock = (await page.getByTestId("play-dock-area").boundingBox())!;
    expect(live.y).toBeGreaterThanOrEqual(dock.y - 1);
    expect(live.y + live.height).toBeLessThanOrEqual(dock.y + dock.height + 1);
  });
});

// ---------------------------------------------------------------------------
// Wiedergabe und Fortschritt in der Spalte
// ---------------------------------------------------------------------------

test.describe("Wiedergabe und Fortschritt", () => {
  for (const label of ["1366", "480"] as const) {
    test(`der Player passt in die Spaltenbreite und zeigt das Tempo (${label})`, async ({
      page,
    }) => {
      const vp = VIEWPORTS[label];
      await openM2(page, vp.width, vp.height);
      await page.getByTestId("meeting-menu").click();
      await page.getByTestId("menu-playback").click();
      const player = page.getByTestId("play-dock");
      const pb = (await player.boundingBox())!;
      const controls = (await page.getByTestId("meeting-one-sheet").boundingBox())!;
      expect(pb.x + pb.width).toBeLessThanOrEqual(
        controls.x + controls.width + 1,
      );
      const rate = player.getByTestId("play-dock-rate");
      await expect(rate).toBeVisible();
      const rb = (await rate.boundingBox())!;
      expect(rb.x + rb.width).toBeLessThanOrEqual(
        controls.x + controls.width + 1,
      );
      // Der Dateiname steht nicht mehr doppelt ueber dem Player.
      await expect(player).not.toContainText("SWK-Lastgang");
      // Einzeiler: Play, Zeitstrahl und Tempo auf einer Linie, Ziele >= 24 px.
      const play = (await player
        .getByRole("button", { name: "Abspielen" })
        .boundingBox())!;
      const seek = (await player
        .getByRole("slider", { name: "Wiedergabeposition" })
        .boundingBox())!;
      const mid = (b: { y: number; height: number }) => b.y + b.height / 2;
      expect(Math.abs(mid(seek) - mid(play))).toBeLessThanOrEqual(2);
      expect(Math.abs(mid(rb) - mid(play))).toBeLessThanOrEqual(2);
      for (const b of [play, seek, rb]) {
        expect(b.height).toBeGreaterThanOrEqual(24);
      }
    });
  }

  test("Fortschritt: eine Zeile mit Phase, Balken, Prozent und Symbolknoepfen fuer Pause und Stopp; Chip im Kopf zeigt denselben Stand", async ({
    page,
  }) => {
    await openRecordings(page, 1366, 768);
    await pickMeeting(page, "m3");
    await emitMeeting(page, PROGRESS);
    const panel = page.getByTestId("progress-line");
    await expect(panel).toBeVisible();
    await expect(panel.getByTestId("progress-line-phase")).toHaveText("Transkription");
    await expect(panel.getByTestId("progress-line-percent")).toHaveText("42 %");
    const pause = panel.getByTestId("progress-line-pause");
    await expect(pause).toHaveAccessibleName("Pausieren");
    const stop = panel.getByTestId("progress-line-stop");
    await expect(stop).toHaveAccessibleName("Stoppen");
    const [pb, sb, bar] = await Promise.all([
      pause.boundingBox(),
      stop.boundingBox(),
      panel.getByRole("progressbar").boundingBox(),
    ]);
    // Alles auf einer Zeile (gleiche Mitte), hoechstens ~70 px Gesamthoehe.
    expect(Math.abs(pb!.y - sb!.y)).toBeLessThanOrEqual(1);
    expect(bar!.y).toBeGreaterThan(pb!.y - 2);
    expect(bar!.y + bar!.height).toBeLessThan(pb!.y + pb!.height + 2);
    expect((await panel.boundingBox())!.height).toBeLessThanOrEqual(80);
    // Chip im Kopf: Phase, Balken, Prozent.
    const chip = page.getByTestId("status-chip");
    await expect(chip).toHaveAttribute("data-state", "processing");
    await expect(chip).toContainText("Transkription");
    await expect(chip).toContainText("42 %");
    // Die Fortschrittszeile beschriftet beide Aktionen sichtbar.
    await expect(pause).toContainText("Pausieren");
    await expect(stop).toContainText("Stoppen");
  });
});
