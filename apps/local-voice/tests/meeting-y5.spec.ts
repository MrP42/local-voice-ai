import { test, expect, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import {
  calls,
  emitMeeting,
  installRecMock,
  openRecordings,
  pickMeeting,
} from "./recLayoutMock";

const installY5 = async (page: Page, recording = true) => {
  await installRecMock(page, { recording });
  await page.addInitScript(() => {
    (window as any).__settings.meeting_notice = { enabled: true };
  });
  await page.addInitScript(() => {
    const w = window as any;
    w.__meetings = w.__meetings.map((meeting: any, i: number) => ({
      ...meeting,
      title: `Synthetische Aufnahme Y5 ${i + 1}`,
    }));
    w.__segments = w.__segments.map((segment: any, i: number) => ({
      ...segment,
      text: `Synthetischer Satz Y5 ${i + 1}.`,
    }));
    const inner = w.__TAURI_INTERNALS__.invoke;
    w.__TAURI_INTERNALS__.invoke = async (
      cmd: string,
      args: Record<string, unknown> = {},
    ) => {
      if (cmd === "get_available_microphones") {
        w.__calls.push({ cmd, args });
        return [{ name: "Synthetisches Mikrofon Y5", is_default: false }];
      }
      return inner(cmd, args);
    };
  });
};

const openLive = async (page: Page, width: number) => {
  await openRecordings(page, width, 900);
  await expect(page.getByTestId("rec-detail-head")).toBeVisible();
  await emitMeeting(page, {
    kind: "segments",
    meeting_id: "m1",
    appended: Array.from({ length: 60 }, (_, i) => ({
      segment_index: i,
      channel: i % 2,
      speaker_index: null,
      text: `Synthetischer Live-Satz Y5 ${i + 1}.`,
      start_ms: i * 5000,
      end_ms: i * 5000 + 4000,
    })),
  });
};

// Gegenprobe: Y4 hat rec-live im Dokumentfluss, den Teilnehmerhinweis vor
// dem Kopf und kein Kapselmenue. Die Live-Zeilen haben keine Vorlaeufig-Marke.
for (const width of [1440, 390]) {
  test(`Y5: Kapsel, Menue, Pause und Teilnehmerhinweis (${width})`, async ({
    page,
  }) => {
    await installY5(page);
    await openLive(page, width);
    const capsule = page.getByTestId("rec-live");
    await expect(
      page.getByTestId("play-dock-area").getByTestId("rec-live"),
    ).toBeVisible();
    await expect(capsule.getByTestId("rec-levels")).toBeVisible();
    await expect(
      capsule.getByTestId("recording-notice-open"),
    ).toBeVisible();
    await expect(page.getByTestId("recording-notice-open")).toHaveCount(1);
    const menu = capsule.getByTestId("recording-options");
    await menu.focus();
    await page.keyboard.press("Enter");
    await expect(
      page.getByRole("menuitemcheckbox", { name: /Automatische KI-Notizen/ }),
    ).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(menu).toBeFocused();
    await capsule.evaluate((el) => el.setAttribute("data-y5-same", "yes"));
    await page.setViewportSize({
      width: width === 390 ? 1440 : 390,
      height: 900,
    });
    await expect(capsule).toHaveAttribute("data-y5-same", "yes");
    await expect(menu).toBeFocused();
    await menu.click();
    await page
      .getByRole("menuitemcheckbox", { name: /Synthetisches Mikrofon Y5/ })
      .click();
    await expect
      .poll(async () => (await calls(page, "set_selected_microphone")).length)
      .toBe(1);
    expect((await calls(page, "set_selected_microphone"))[0].args).toEqual({
      deviceName: "Synthetisches Mikrofon Y5",
    });
    await expect(capsule).toHaveAttribute("data-state", "recording");
    expect(await calls(page, "meetings_stop")).toHaveLength(0);
    await menu.click();
    await page
      .getByRole("menuitemcheckbox", { name: /Automatische KI-Notizen/ })
      .click();
    await expect
      .poll(
        async () =>
          (await calls(page, "change_meeting_auto_enhance_setting")).length,
      )
      .toBe(1);
    expect(
      (await calls(page, "change_meeting_auto_enhance_setting"))[0].args,
    ).toEqual({ enabled: false });
    await capsule.getByTestId("rec-pause").click();
    await expect
      .poll(async () => (await calls(page, "meetings_pause")).length)
      .toBe(1);
    await emitMeeting(page, {
      kind: "state",
      meeting_id: "m1",
      status: "recording",
      paused: true,
    });
    await expect(capsule.getByTestId("rec-resume")).toBeVisible();
    await pickMeeting(page, "m2");
    await expect(capsule).toBeVisible();
    await capsule.getByTestId("rec-resume").click();
    await expect
      .poll(async () => (await calls(page, "meetings_resume")).length)
      .toBe(1);
    await capsule.getByTestId("rec-stop").click();
    await expect(capsule).toHaveCount(0);
    await expect(page.getByTestId("recording-notice-open")).toHaveCount(0);
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    ).toBe(true);
  });

  test(`Y5: Warnungen ueber dem Blatt und an der Kapsel (${width})`, async ({
    page,
  }) => {
    await installY5(page);
    await openLive(page, width);
    await emitMeeting(page, {
      kind: "health",
      meeting_id: "m1",
      channel: 0,
      state: "silent",
    });
    await expect(page.getByTestId("health-warning")).toHaveCount(1);
    await expect(
      page.getByTestId("rec-live").getByTestId("rec-warning-link"),
    ).toBeVisible();
    await page.getByTestId("rec-warning-link").click();
    await expect(page.getByTestId("recording-notices")).toBeFocused();
    expect(
      await page
        .getByTestId("recording-notices")
        .evaluate(
          (el) =>
            !!(
              el.compareDocumentPosition(
                document.querySelector('[data-testid="rec-content"]')!,
              ) & Node.DOCUMENT_POSITION_FOLLOWING
            ),
        ),
    ).toBe(true);
    await emitMeeting(page, {
      kind: "health",
      meeting_id: "m2",
      channel: 0,
      state: "recovered",
    });
    await expect(page.getByTestId("health-warning")).toHaveCount(1);
    await emitMeeting(page, {
      kind: "health",
      meeting_id: "m1",
      channel: 0,
      state: "recovered",
    });
    await expect(page.getByTestId("rec-warning-link")).toHaveCount(0);
    await emitMeeting(page, {
      kind: "error",
      meeting_id: "m2",
      message: "delta_store_failed",
    });
    await expect(page.getByTestId("rec-warning-link")).toHaveCount(0);
    await emitMeeting(page, {
      kind: "error",
      meeting_id: "m1",
      message: "delta_store_failed",
    });
    await expect(page.getByTestId("rec-warning-link")).toBeVisible();
    await emitMeeting(page, {
      kind: "segments",
      meeting_id: "m1",
      appended: [],
    });
    await expect(page.getByTestId("rec-warning-link")).toHaveCount(0);
    await emitMeeting(page, {
      kind: "error",
      meeting_id: "m1",
      message: "delta_store_lost:60000:80000",
    });
    await expect(page.getByTestId("rec-warning-link")).toBeVisible();
    await emitMeeting(page, {
      kind: "segments",
      meeting_id: "m1",
      appended: [],
    });
    await expect(page.getByTestId("rec-warning-link")).toBeVisible();
  });

  test(`Y5: letzte Live-Zeile grau, Zum Neuesten setzt Folgen fort (${width})`, async ({
    page,
  }) => {
    await installY5(page);
    await openLive(page, width);
    const provisional = page.getByTestId("live-provisional");
    await expect(provisional).toHaveCount(1);
    await expect(provisional).toContainText("Vorläufig");
    await expect(provisional).toHaveClass(/text-text\/60/);
    // Auch nach bewusst ausgeschaltetem Mitscrollen schaltet der Sprung
    // das Folgen wieder ein, statt nur einmal den Scrollwert zu setzen.
    await page.getByTestId("autoscroll-toggle").uncheck();
    const scroll = page.getByTestId("transcript-scroll");
    await scroll.evaluate((el) => {
      el.scrollTop = 0;
      el.dispatchEvent(new Event("scroll"));
    });
    await page
      .getByRole("button", { name: "Zum Neuesten", exact: true })
      .click();
    await expect
      .poll(() =>
        scroll.evaluate(
          (el) => el.scrollHeight - el.scrollTop - el.clientHeight,
        ),
      )
      .toBeLessThan(24);
    await expect(page.getByTestId("follow-live")).toHaveCount(0);
    await expect(page.getByTestId("autoscroll-toggle")).toBeChecked();
    await emitMeeting(page, {
      kind: "state",
      meeting_id: "m1",
      status: "ready",
      paused: false,
    });
    await expect(provisional).toHaveCount(0);
    await expect(page.getByTestId("rec-live")).toHaveCount(0);
  });
}

test("Y5: Leerlauf bietet Aufnahmeoptionen ohne Kapsel", async ({ page }) => {
  await installY5(page, false);
  await openRecordings(page, 390, 900);
  await expect(page.getByTestId("rec-live")).toHaveCount(0);
  await page.getByTestId("recording-options").click();
  await expect(
    page.getByRole("menuitemcheckbox", { name: /Automatische KI-Notizen/ }),
  ).toBeVisible();
});

test("Vorschau Y5", async ({ browser, baseURL }) => {
  test.skip(
    process.env.LV_Y5_PREVIEW !== "1",
    "Nur durch scripts/vorschau-y5.mjs",
  );
  const dir = process.env.LV_SHOT_DIR!;
  mkdirSync(dir, { recursive: true });
  for (const width of [1440, 390]) {
    for (const theme of ["light", "dark"] as const) {
      const context = await browser.newContext({ baseURL });
      const page = await context.newPage();
      try {
        await installY5(page);
        await page.addInitScript((theme) => {
          (window as any).__settings.theme = theme;
        }, theme);
        await openLive(page, width);
        const suffix = `${width}-${theme === "light" ? "hell" : "dunkel"}.png`;
        await expect(page.getByTestId("live-provisional")).toBeVisible();
        await page.screenshot({ path: join(dir, `y5-kapsel-${suffix}`) });
        await page.getByTestId("recording-options").click();
        await page.screenshot({ path: join(dir, `y5-menue-${suffix}`) });
        await page.keyboard.press("Escape");
        await emitMeeting(page, {
          kind: "health",
          meeting_id: "m1",
          channel: 0,
          state: "silent",
        });
        await expect(page.getByTestId("rec-warning-link")).toBeVisible();
        await page.screenshot({ path: join(dir, `y5-warnung-${suffix}`) });
      } finally {
        await context.close();
      }
    }
  }
});
