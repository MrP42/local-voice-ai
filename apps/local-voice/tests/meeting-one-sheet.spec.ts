import { test, expect } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { calls, emitMeeting, installRecMock, openRecordings, pickMeeting } from "./recLayoutMock";

// lva#1024: Gegenprobe ist die bisherige Ansicht: kein Reiter Meine Notizen,
// eine rechte Bedienspalte und kein Menueeintrag zum Oeffnen der Wiedergabe.
for (const width of [1440, 390]) {
  for (const enabled of [true, false]) {
    // Gegenprobe: Der bisherige Knopf sitzt in rec-live, ausserhalb des Blatts.
    test(`Teilnehmerhinweis vor dem Blattkopf, Funktion ${enabled ? "an" : "aus"} (${width})`, async ({ page }) => {
      await installRecMock(page, { recording: true });
      await page.addInitScript((enabled) => {
        (window as any).__settings.meeting_notice = { enabled };
      }, enabled);
      await openRecordings(page, width, 900);
      const noticeId = enabled ? "recording-notice-open" : "recording-chat-notice-copy";
      const notice = page.getByTestId("rec-content").getByTestId(noticeId);
      await expect(notice).toBeVisible();
      await expect(page.getByTestId(noticeId)).toHaveCount(1);
      await expect(page.getByTestId("rec-live").getByTestId(noticeId)).toHaveCount(0);
      expect(await notice.evaluate((el) => !!(el.compareDocumentPosition(
        document.querySelector('[data-testid="rec-detail-head"]')!,
      ) & Node.DOCUMENT_POSITION_FOLLOWING))).toBe(true);
      // Reiterwechsel, Pause und die Auswahl einer alten Aufnahme lassen den
      // Hinweis zur laufenden Aufnahme erreichbar; niemals Nachweise an m2.
      await page.getByTestId("rec-detail-head").getByRole("tab", { name: "Meine Notizen", exact: true }).click();
      await emitMeeting(page, { kind: "state", meeting_id: "m1", status: "recording", paused: true });
      await expect(notice).toBeVisible();
      const statusBefore = (await calls(page, "meeting_notice_status")).length;
      await pickMeeting(page, "m2");
      await expect(notice).toBeVisible();
      if (enabled) {
        await expect.poll(async () => (await calls(page, "meeting_notice_status")).length).toBeGreaterThan(statusBefore);
        const status = await calls(page, "meeting_notice_status");
        expect(status[status.length - 1].args.meetingId).toBe("m1");
      }
      await emitMeeting(page, { kind: "state", meeting_id: "m1", status: "ready", paused: false });
      await expect(page.getByTestId(noticeId)).toHaveCount(0);
    });
  }

  // Gegenprobe: Der Provider aus #505 schickt die Karte in den verborgenen
  // alten Notizbereich; der vorbereitete Blatt-Slot bleibt dann leer.
  test(`Vorbereitung oben in Meine Notizen, Zustand bleibt erhalten (${width})`, async ({ page }) => {
    await installRecMock(page);
    await page.addInitScript(() => {
      const w = window as any;
      w.__settings.meeting_prep_enabled = true;
      w.__suggest = {
        key: "ics-test:termin-test:1790589600000",
        source_id: "ics-test", uid: "termin-test", title: "Synthetischer Termin",
        starts_at: 1790589600000, ends_at: 1790593200000,
        all_day: false, cancelled: false, location: null, join_url: null,
        description: null, attendees: [],
      };
      w.__prep = {
        points: [{
          text: "Synthetische offene Frage?", kind: "question",
          source: { meeting_id: "m1", title: "Synthetische Quelle", at: 1790000000 },
        }],
        mode: "rules", meetings: 1, summarizable: false,
      };
    });
    await openRecordings(page, width, 900);
    await pickMeeting(page, "m2");
    const tabs = page.getByTestId("rec-detail-head").getByRole("tab");
    await tabs.nth(1).click();
    const pane = page.getByTestId("mid-panel-notes");
    const slot = pane.getByTestId("meeting-prep-slot");
    const card = slot.getByTestId("prep-card");
    await expect(card).toBeVisible();
    await expect(page.getByTestId("prep-card")).toHaveCount(1);
    await expect(slot).toHaveAttribute("aria-live", "polite");
    await expect(card).toContainText("Synthetische offene Frage?");
    const before = await pane.getByTestId("my-notes").boundingBox();
    const cardBox = (await card.boundingBox())!;
    const paneBox = (await pane.boundingBox())!;
    expect(Math.abs(cardBox.y - paneBox.y - 8)).toBeLessThanOrEqual(1);
    await page.getByTestId("prep-toggle").click();
    expect(await pane.getByTestId("my-notes").boundingBox()).toEqual(before);
    await page.getByTestId("prep-toggle").click();
    await pane.locator("textarea").first().fill("Synthetischer Entwurf");
    await expect(card).toHaveAttribute("data-expanded", "false");
    await card.evaluate((el) => el.setAttribute("data-y2-prep", "same"));
    await tabs.nth(0).click();
    await expect(card).toBeHidden();
    await page.setViewportSize({ width: width === 390 ? 1440 : 390, height: 900 });
    await tabs.nth(1).click();
    await expect(card).toBeVisible();
    await expect(card).toHaveAttribute("data-y2-prep", "same");
    await expect(card).toHaveAttribute("data-expanded", "false");
    await expect(pane.locator("textarea").first()).toHaveValue("Synthetischer Entwurf");
    const requests = await calls(page, "meeting_prep_get");
    expect(requests.length).toBeGreaterThan(0);
    expect(requests.every((call) => call.args.eventKey === "ics-test:termin-test:1790589600000" && call.args.trigger === "view")).toBe(true);
    await page.getByTestId("prep-toggle").click();
    await page.getByTestId("prep-source").click();
    await expect(page.getByTestId("mid-panel-transcript")).toBeVisible();
    await expect(page.getByTestId("meeting-title")).toHaveText("Jour fixe Vertrieb KW 40");
  });

  test(`ein Blatt: Reiter, Entwurf und Tastatur (${width})`, async ({ page }) => {
    await installRecMock(page);
    await openRecordings(page, width, 900);
    await pickMeeting(page, "m2");
    await expect(page.getByTestId("meeting-one-sheet")).toBeVisible();
    await expect(page.getByTestId("rec-controls")).toHaveCount(0);
    await expect(page.getByTestId("resize-split")).toHaveCount(0);
    await expect(page.getByTestId("rec-actions")).toHaveCount(0);
    await expect(page.getByTestId("rec-player")).toBeHidden();
    const tabs = page.getByTestId("rec-detail-head").getByRole("tab");
    await expect(tabs).toHaveText(["Transkript", "Meine Notizen", "Protokoll"]);
    await tabs.nth(0).focus();
    await page.keyboard.press("ArrowRight");
    await expect(tabs.nth(1)).toBeFocused();
    await expect(tabs.nth(1)).toHaveAttribute("aria-selected", "true");
    await page.getByTestId("my-notes").locator("textarea").first().fill("Synthetischer Entwurf Y2");
    const starter = page.getByTestId("my-notes").locator("textarea").first();
    // Derselbe Editor bleibt beim Reiter- und Breitenwechsel eingehaengt.
    await starter.evaluate((el) => { el.setAttribute("data-y2-editor", "same"); });
    await tabs.nth(2).click();
    await expect(page.getByTestId("mid-panel-minutes")).toBeVisible();
    await page.getByRole("tab", { name: "KI-Notizen", exact: true }).click();
    await expect(page.getByTestId("prov-area-ai")).toBeVisible();
    await page.setViewportSize({ width: width === 390 ? 1440 : 390, height: 900 });
    await tabs.nth(1).click();
    await expect(starter).toHaveValue("Synthetischer Entwurf Y2");
    await expect(starter).toHaveAttribute("data-y2-editor", "same");
    await tabs.nth(1).focus();
    await page.keyboard.press("Home");
    await expect(tabs.nth(0)).toBeFocused();
    await page.keyboard.press("End");
    await expect(tabs.nth(2)).toBeFocused();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    const measure = await page.getByTestId("rec-detail-head").evaluate((el) => el.parentElement!.getBoundingClientRect().width);
    expect(measure).toBeLessThanOrEqual(820);
  });

  test(`Mehr: Wiedergabe oeffnen, Escape und Fragen (${width})`, async ({ page }) => {
    await installRecMock(page);
    await openRecordings(page, width, 900);
    await pickMeeting(page, "m2");
    const menu = page.getByTestId("meeting-menu");
    await menu.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("menu-playback")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(menu).toBeFocused();
    await menu.click();
    await page.getByTestId("menu-playback").click();
    await expect(page.getByTestId("play-dock")).toBeVisible();
    await expect(page.getByTestId("play-dock")).toHaveAttribute("data-playing", "false");
    await page.getByRole("button", { name: "Wiedergabe schließen" }).click();
    await expect(page.getByTestId("play-dock")).toHaveCount(0);
    await page.keyboard.press("Control+j");
    const ask = page.getByRole("dialog", { name: "Fragen stellen" });
    await expect(ask).toBeVisible();
    await ask.getByRole("textbox", { name: "Frage", exact: true }).fill("Synthetische Frage Y2");
    await ask.getByRole("textbox", { name: "Frage", exact: true }).evaluate((el) => el.setAttribute("data-y2-question", "same"));
    await page.keyboard.press("Escape");
    await expect(ask).toHaveCount(0);
    await page.getByTestId("status-ask").click();
    await expect(ask.getByRole("textbox", { name: "Frage", exact: true })).toHaveValue("Synthetische Frage Y2");
    await expect(ask.getByRole("textbox", { name: "Frage", exact: true })).toHaveAttribute("data-y2-question", "same");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  });
}

test("Mehr: Wiedergabe ohne Audio gesperrt", async ({ page }) => {
  await installRecMock(page);
  await openRecordings(page, 1440, 900);
  await pickMeeting(page, "m4");
  await page.getByTestId("meeting-menu").click();
  await expect(page.getByTestId("menu-playback")).toBeDisabled();
});

test("Vorschau Y2", async ({ browser, baseURL }) => {
  test.skip(process.env.LV_Y2_PREVIEW !== "1", "Nur durch scripts/vorschau-y2.mjs");
  const dir = process.env.LV_SHOT_DIR!;
  mkdirSync(dir, { recursive: true });
  for (const width of [1440, 390]) {
    for (const theme of ["light", "dark"] as const) {
      const context = await browser.newContext({ baseURL });
      const page = await context.newPage();
      try {
      await installRecMock(page);
      await page.addInitScript((theme) => { (window as any).__settings.theme = theme; }, theme);
      await openRecordings(page, width, 900);
      await pickMeeting(page, "m2");
      await page.getByTestId("rec-detail-head").getByRole("tab", { name: "Protokoll", exact: true }).click();
      await expect(page.getByTestId("minutes-doc")).toBeVisible();
      await page.screenshot({ path: join(dir, `y2-blatt-${width}-${theme === "light" ? "hell" : "dunkel"}.png`) });
      } finally {
        await context.close();
      }
    }
  }
});
