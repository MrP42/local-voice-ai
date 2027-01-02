import { test, expect, type Locator, type Page } from "@playwright/test";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { calls, installTauriMock } from "./calendarMock";
import { PROGRESS, emitMeeting, openRecordings } from "./recLayoutMock";
import {
  confirmStartDialog,
  emitOnly,
  finishImport,
  holdImport,
  installLiveMock,
  setQueueDeferred,
  setQueueLimit,
  setQueueMemory,
  seg,
  setQueueRecording,
} from "./recLiveMock";
import { geheZu } from "./profilmenue";

// U7 (Issue #64): Import-Warteschlange gegen die Tauri-Attrappe. Waehrend eine
// Transkription laeuft, lassen sich weitere Dateien importieren (Symbol, Ablage,
// mehrere auf einmal): sie bekommen sofort eine Besprechung mit Status "wartet"
// und ihren Platz, werden in der Reihenfolge des Hinzufuegens abgearbeitet und
// lassen sich nach vorn ziehen, herausnehmen und stoppen. Die Attrappe spielt die
// Warteschlange des Backends nach (recLiveMock); die Regeln selbst (Reihenfolge,
// Gleichzeitigkeit, Speicher-Tor, Aufnahme-Vorrang, Neustart) prueft Rust.

test.use({ timezoneId: "Europe/Berlin", locale: "de-DE" });

const SHOT_DIR = path.resolve(
  process.cwd(),
  "../../koordination/aufnahmen-ui/screens",
);
/** Nachher-Bilder nur auf Wunsch (LVA_SCREENSHOTS=1), sonst schreibt jeder Lauf sie neu. */
const shoot = async (page: Page, name: string) => {
  if (!process.env.LVA_SCREENSHOTS) return;
  await page.waitForTimeout(250);
  await page.screenshot({
    path: path.join(SHOT_DIR, `${name}.png`),
    animations: "disabled",
  });
};

test.beforeEach(async ({ page }) => {
  await installLiveMock(page);
});

const rowOf = (page: Page, id: string) =>
  page.locator(`[data-meeting-id="${id}"]`);

const chipOf = (page: Page, id: string) =>
  rowOf(page, id).getByTestId("queue-chip");

/** Seit #1024 (Bedienspalte entfällt) steht der Platz der gewählten Datei in
 *  der Fortschrittszeile (lva#1025), Vorziehen/Entfernen in deren Liste. */
const line = (page: Page) => page.getByTestId("progress-line");
const placeOf = (page: Page) => line(page).getByTestId("progress-line-place");
/** Was früher in der Bedienspalte stand, muss ganz zu lesen sein: sichtbar,
 *  im Bild, mit vollem Wortlaut und nicht abgeschnitten. */
const expectPlace = async (page: Page, place: string, reason: string) => {
  await expect(placeOf(page)).toHaveText(`${place} · ${reason}`);
  await expect(placeOf(page)).toBeVisible();
  await expect(placeOf(page)).toBeInViewport({ ratio: 1 });
  expect(
    await placeOf(page).evaluate(
      (el) =>
        el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight,
    ),
    "Platz und Grund sind abgeschnitten",
  ).toBe(true);
};
const SLOT = "Eine andere Transkription läuft. Diese Datei ist danach dran.";
const queueItem = async (page: Page, id: string) => {
  const toggle = line(page).getByTestId("progress-line-queue");
  if ((await toggle.getAttribute("aria-expanded")) !== "true")
    await toggle.click();
  return line(page).locator(
    `[data-testid="progress-line-queue-item"][data-meeting-id="${id}"]`,
  );
};

const snapshot = (page: Page) =>
  page.evaluate(() => (window as any).__queueSnapshot());

const pick = (page: Page, path: string) =>
  page.evaluate((p) => ((window as any).__pick = p), path);

/** Eine Datei ueber das Symbol importieren (Dateiwahl, Einwilligung). */
const importOne = async (page: Page, path: string) => {
  await pick(page, path);
  await page.getByTestId("import-open").click();
  await expect(page.getByTestId("import-dialog")).toContainText(
    path.split("/").pop()!,
  );
  await confirmStartDialog(page);
  await expect(page.getByTestId("import-dialog")).toHaveCount(0);
};

/** Datei-Ablage, wie Tauri sie meldet (physische Pixel; Playwright hat Faktor 1). */
const dropAt = (page: Page, x: number, y: number, paths: string[]) =>
  page.evaluate(
    ({ x, y, paths }) =>
      (window as any).__emit("tauri://drag-drop", {
        paths,
        position: { x, y },
      }),
    { x, y, paths },
  );

const centerOf = async (locator: Locator) => {
  const b = (await locator.boundingBox())!;
  return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
};

/** Drei Importe: A laeuft, B und C warten (A haelt, bis der Test es beendet). */
const startWithThree = async (page: Page) => {
  await openRecordings(page, 1366, 768);
  await holdImport(page);
  await importOne(page, "C:/Audio/Datei A.m4a");
  await expect(rowOf(page, "m-imp1")).toBeVisible();
  await expect
    .poll(async () => (await snapshot(page)).running)
    .toEqual(["m-imp1"]);
  const inside = await centerOf(page.getByTestId("rec-content"));
  await dropAt(page, inside.x, inside.y, [
    "C:/Audio/Datei B.m4a",
    "C:/Audio/Datei C.m4a",
  ]);
  const dialog = page.getByTestId("import-dialog");
  await expect(dialog).toContainText("Datei B.m4a");
  await expect(dialog).toContainText("Datei C.m4a");
  // Der Einwilligungsknopf ist NICHT gesperrt, obwohl A noch transkribiert wird.
  await expect(page.getByTestId("import-confirm")).toBeEnabled();
  await confirmStartDialog(page);
  await expect(dialog).toHaveCount(0);
};

// ---------------------------------------------------------------------------
// Hinzufuegen waehrend eine Transkription laeuft
// ---------------------------------------------------------------------------

test("waehrend A transkribiert: zwei weitere Dateien in einem Zug -> wartend mit Platz, Einwilligung und Symbol bleiben bedienbar", async ({
  page,
}) => {
  await startWithThree(page);

  // In der Reihenfolge der Angabe eingereiht, jede mit Einwilligung.
  const imports = await calls(page, "meetings_import_file");
  expect(imports.map((c) => c.args)).toEqual([
    {
      path: "C:/Audio/Datei A.m4a",
      consentConfirmed: true,
      targetMeetingId: null,
    },
    {
      path: "C:/Audio/Datei B.m4a",
      consentConfirmed: true,
      targetMeetingId: null,
    },
    {
      path: "C:/Audio/Datei C.m4a",
      consentConfirmed: true,
      targetMeetingId: null,
    },
  ]);
  // A laeuft, B und C haben sofort ihre Besprechung mit Status "wartet".
  await expect(rowOf(page, "m-imp2")).toBeVisible();
  await expect(rowOf(page, "m-imp3")).toBeVisible();
  await expect(chipOf(page, "m-imp2")).toHaveText("Wartet · Platz 1 von 2");
  await expect(chipOf(page, "m-imp3")).toHaveText("Wartet · Platz 2 von 2");
  await expect(chipOf(page, "m-imp1")).toHaveCount(0);

  // Die laufende Datei zeigt wie bisher ihren Fortschritt (P8a).
  await emitMeeting(page, { ...PROGRESS, meeting_id: "m-imp1" });
  await expect(rowOf(page, "m-imp1").getByTestId("job-bar")).toBeVisible();

  // Die wartende Datei: im Kopf steht derselbe Platz, in der Bedienspalte der Grund.
  await rowOf(page, "m-imp2").click();
  await expect(page.getByTestId("status-chip")).toHaveAttribute(
    "data-state",
    "queued",
  );
  await expect(page.getByTestId("status-chip")).toHaveText(
    "Wartet · Platz 1 von 2",
  );
  await expectPlace(page, "Wartet · Platz 1 von 2", SLOT);
  // Platz 1: nach vorn ziehen ist nichts mehr zu tun.
  await expect(
    (await queueItem(page, "m-imp2")).getByTestId("progress-line-queue-front"),
  ).toBeDisabled();
  await shoot(page, "nach-u7-warteschlange");

  // Weiter importieren geht jederzeit: Symbol frei, der Dialog laesst sich bestaetigen.
  await expect(page.getByTestId("import-open")).toBeEnabled();
  await importOne(page, "C:/Audio/Datei D.m4a");
  await expect(chipOf(page, "m-imp4")).toHaveText("Wartet · Platz 3 von 3");
});

test("Reihenfolge des Hinzufuegens: jede Datei beginnt erst, wenn die davor fertig ist", async ({
  page,
}) => {
  await startWithThree(page);
  expect((await snapshot(page)).waiting).toEqual(["m-imp2", "m-imp3"]);

  await finishImport(page, "m-imp1");
  await expect
    .poll(async () => (await snapshot(page)).running)
    .toEqual(["m-imp2"]);
  await expect(chipOf(page, "m-imp2")).toHaveCount(0);
  await expect(chipOf(page, "m-imp3")).toHaveText("Wartet · Platz 1 von 1");

  await finishImport(page, "m-imp2");
  await expect
    .poll(async () => (await snapshot(page)).running)
    .toEqual(["m-imp3"]);
  await finishImport(page, "m-imp3");
  await expect
    .poll(async () => await snapshot(page))
    .toMatchObject({ running: [], waiting: [], blocked: null });
  for (const id of ["m-imp1", "m-imp2", "m-imp3"]) {
    await expect(rowOf(page, id)).not.toContainText("Wartet");
    await expect(rowOf(page, id).getByTestId("row-status")).toHaveCount(0);
  }
});

// ---------------------------------------------------------------------------
// Nach vorn ziehen, herausnehmen, stoppen
// ---------------------------------------------------------------------------

/** Kontextmenue einer Zeile oeffnen und einen Eintrag waehlen (per JS-Klick: das Menue schliesst bei Scroll). */
const chooseRowMenu = async (page: Page, id: string, label: string) => {
  await rowOf(page, id).click({ button: "right" });
  const menu = page.getByRole("menu");
  await expect(menu).toBeVisible();
  await menu
    .getByRole("menuitem", { name: label, exact: true })
    .evaluate((el) => (el as HTMLElement).click());
};

test("Kontextmenue: nach vorn ziehen und aus der Warteschlange nehmen", async ({
  page,
}) => {
  await startWithThree(page);
  await importOne(page, "C:/Audio/Datei D.m4a");
  expect((await snapshot(page)).waiting).toEqual([
    "m-imp2",
    "m-imp3",
    "m-imp4",
  ]);

  // D nach vorn: D wird Platz 1, die anderen ruecken nach.
  await chooseRowMenu(page, "m-imp4", "Nach vorn ziehen");
  await expect
    .poll(async () => (await snapshot(page)).waiting)
    .toEqual(["m-imp4", "m-imp2", "m-imp3"]);
  await expect(chipOf(page, "m-imp4")).toHaveText("Wartet · Platz 1 von 3");
  await expect(chipOf(page, "m-imp2")).toHaveText("Wartet · Platz 2 von 3");
  expect((await calls(page, "meetings_queue_to_front"))[0].args).toEqual({
    meetingId: "m-imp4",
  });

  // Platz 1 hat keinen Eintrag "Nach vorn ziehen" mehr, der Rest des Menues bleibt.
  await rowOf(page, "m-imp4").click({ button: "right" });
  await expect(
    page.getByRole("menuitem", { name: "Nach vorn ziehen", exact: true }),
  ).toBeDisabled();
  await page.keyboard.press("Escape");

  // B herausnehmen: die Datei wird abgebrochen, der Rest behaelt die Reihenfolge.
  await chooseRowMenu(page, "m-imp2", "Aus der Warteschlange nehmen");
  await expect
    .poll(async () => (await snapshot(page)).waiting)
    .toEqual(["m-imp4", "m-imp3"]);
  await expect(rowOf(page, "m-imp2")).toContainText("Abgebrochen");
  await expect(chipOf(page, "m-imp2")).toHaveCount(0);
  await expect(chipOf(page, "m-imp3")).toHaveText("Wartet · Platz 2 von 2");

  // A endet: D (vorgezogen) beginnt, B nie.
  await finishImport(page, "m-imp1");
  await expect
    .poll(async () => (await snapshot(page)).running)
    .toEqual(["m-imp4"]);
  expect((await snapshot(page)).waiting).toEqual(["m-imp3"]);
});

test("Bedienspalte einer wartenden Datei: nach vorn ziehen und entfernen mit Symbolen", async ({
  page,
}) => {
  await startWithThree(page);
  await rowOf(page, "m-imp3").click();
  await expectPlace(page, "Wartet · Platz 2 von 2", SLOT);
  const item = await queueItem(page, "m-imp3");
  await item.getByTestId("progress-line-queue-front").click();
  await expectPlace(page, "Wartet · Platz 1 von 2", SLOT);
  await expect(page.getByTestId("status-chip")).toHaveText(
    "Wartet · Platz 1 von 2",
  );
  await expect(item.getByTestId("progress-line-queue-front")).toBeDisabled();

  await item.getByTestId("progress-line-queue-remove").click();
  await expect(placeOf(page)).toHaveCount(0);
  await expect(page.getByTestId("status-chip")).toHaveAttribute(
    "data-state",
    "cancelled",
  );
  expect((await snapshot(page)).waiting).toEqual(["m-imp2"]);
});

test('herausgenommene Datei: "Wieder einreihen" stellt sie hinten an und sie laeuft wieder mit', async ({
  page,
}) => {
  await startWithThree(page);
  await chooseRowMenu(page, "m-imp2", "Aus der Warteschlange nehmen");
  await expect(rowOf(page, "m-imp2")).toContainText("Abgebrochen");
  await rowOf(page, "m-imp2").click();
  const panel = page.getByTestId("cancelled-panel");
  await expect(panel).toContainText("Aus der Warteschlange genommen");
  await panel.getByTestId("job-continue").click();
  expect((await calls(page, "meetings_continue"))[0].args).toEqual({
    meetingId: "m-imp2",
  });
  // Hinten angestellt: hinter C, nicht an ihrer alten Stelle.
  await expect
    .poll(async () => (await snapshot(page)).waiting)
    .toEqual(["m-imp3", "m-imp2"]);
  await expect(chipOf(page, "m-imp2")).toHaveText("Wartet · Platz 2 von 2");
  await expect(chipOf(page, "m-imp2")).toBeVisible();
  // m-imp2 ist geöffnet: ihr Platz steht auch im Kopf.
  await expect(page.getByTestId("status-chip")).toHaveText(
    "Wartet · Platz 2 von 2",
  );
  await finishImport(page, "m-imp1");
  await expect
    .poll(async () => (await snapshot(page)).running)
    .toEqual(["m-imp3"]);
});

test("Stopp einer laufenden Datei: nur sie endet als abgebrochen, die naechste beginnt", async ({
  page,
}) => {
  await startWithThree(page);
  await rowOf(page, "m-imp1").click();
  await emitMeeting(page, { ...PROGRESS, meeting_id: "m-imp1" });
  await line(page).getByTestId("progress-line-stop").click();
  await page.getByTestId("job-stop-confirm").click();
  await expect(rowOf(page, "m-imp1")).toContainText("Abgebrochen");
  await expect
    .poll(async () => (await snapshot(page)).running)
    .toEqual(["m-imp2"]);
  // B und C: B laeuft jetzt, C ist dran.
  await expect(chipOf(page, "m-imp3")).toHaveText("Wartet · Platz 1 von 1");
  expect(await calls(page, "meetings_job_stop")).toHaveLength(1);
});

// ---------------------------------------------------------------------------
// Warum die Schlange steht
// ---------------------------------------------------------------------------

test("Aufnahme hat Vorrang: laufende Importe stehen angehalten, wartende beginnen nicht; danach geht es weiter", async ({
  page,
}) => {
  await startWithThree(page);
  await emitMeeting(page, { ...PROGRESS, meeting_id: "m-imp1" });
  await setQueueRecording(page, true);
  // Der laufende Import steht am naechsten Block still (Pause) und sagt warum.
  await emitMeeting(page, {
    ...PROGRESS,
    meeting_id: "m-imp1",
    state: "paused",
  });
  await expect(rowOf(page, "m-imp1").getByTestId("job-bar-note")).toHaveText(
    "Angehalten – eine Aufnahme läuft",
  );
  await rowOf(page, "m-imp2").click();
  await expectPlace(
    page,
    "Wartet · Platz 1 von 2",
    "Eine Aufnahme läuft und hat Vorrang. Danach geht es automatisch weiter.",
  );
  await expect(chipOf(page, "m-imp2")).toHaveAttribute(
    "data-reason",
    "recording",
  );
  // Nichts Neues beginnt, auch wenn ein Lauf endet.
  await finishImport(page, "m-imp1");
  expect((await snapshot(page)).running).toEqual([]);

  await setQueueRecording(page, false);
  await expect
    .poll(async () => (await snapshot(page)).running)
    .toEqual(["m-imp2"]);
  await expect(placeOf(page)).toHaveCount(0);
});

test("ohne Arbeitsspeicher fuer einen weiteren Lauf: die naechste Datei wartet mit dem Hinweis, bis Speicher frei ist", async ({
  page,
}) => {
  await openRecordings(page, 1366, 768);
  await holdImport(page);
  await setQueueLimit(page, 2);
  await setQueueMemory(page, true);
  await importOne(page, "C:/Audio/Datei A.m4a");
  await importOne(page, "C:/Audio/Datei B.m4a");
  await expect
    .poll(async () => await snapshot(page))
    .toMatchObject({
      running: ["m-imp1"],
      waiting: ["m-imp2"],
      blocked: "memory",
    });
  await rowOf(page, "m-imp2").click();
  await expectPlace(
    page,
    "Wartet · Platz 1 von 1",
    "Wartet auf Arbeitsspeicher: für eine weitere gleichzeitige Transkription ist nicht genug frei.",
  );
  await expect(chipOf(page, "m-imp2")).toHaveAttribute("data-reason", "memory");
  await shoot(page, "nach-u7-wartet-auf-speicher");
  // Es ist frei: die zweite Datei beginnt gleichzeitig (Limit 2).
  await setQueueMemory(page, false);
  await expect
    .poll(async () => (await snapshot(page)).running)
    .toEqual(["m-imp1", "m-imp2"]);
  await expect(chipOf(page, "m-imp2")).toHaveCount(0);
});

test("fertige Datei ohne einen einzigen Abschnitt: Hinweis \"Keine Sprache erkannt\" mit Knopf Mikrofon waehlen, keine Fehlerkarte (lva#688)", async ({
  page,
}) => {
  await openRecordings(page, 1366, 768);
  await importOne(page, "C:/Audio/Stille.m4a");
  await expect
    .poll(async () => (await snapshot(page)).running)
    .toEqual([]);
  await rowOf(page, "m-imp1").click();
  await expect(page.getByTestId("no-speech")).toHaveCount(0);
  await emitMeeting(page, { kind: "no_speech", meeting_id: "m-imp1" });
  await expect(page.getByTestId("no-speech")).toContainText(
    "Keine Sprache erkannt",
  );
  await expect(page.getByTestId("no-speech-choose-mic")).toHaveText(
    "Mikrofon wählen",
  );
  // Text kommt: Hinweis verschwindet.
  await emitOnly(page, "m-imp1", [seg(0, "Hallo")]);
  await expect(page.getByTestId("no-speech")).toHaveCount(0);
});

test("zurueckgestellte Datei: \"wartet auf Speicher\" mit Versuchszaehler statt Vorbereitung, abbrechbar; nach 5 Versuchen gemeinsamer Platz (lva#684)", async ({
  page,
}) => {
  await startWithThree(page);
  await setQueueDeferred(page, "m-imp2", 2);
  await rowOf(page, "m-imp2").click();
  await expectPlace(
    page,
    "Wartet · Platz 1 von 2",
    "Wartet auf Speicher: für eine weitere gleichzeitige Transkription war nicht genug frei (Versuch 2/5). Die Datei wird automatisch erneut versucht; „Aus der Warteschlange nehmen“ bricht sie ab.",
  );
  await expect(chipOf(page, "m-imp2")).toHaveAttribute("data-deferred", "2");
  await expect(rowOf(page, "m-imp2")).not.toContainText("Vorbereitung");
  await setQueueDeferred(page, "m-imp2", 3, "slot");
  await expectPlace(
    page,
    "Wartet · Platz 1 von 2",
    "Wartet auf freien Platz: ein anderer Auftrag belegt den zweiten Platz (Versuch 3/5). Die Datei wird automatisch erneut versucht.",
  );
  await setQueueDeferred(page, "m-imp2", 5);
  await expectPlace(
    page,
    "Wartet · Platz 1 von 2",
    "Wartet auf den gemeinsamen Platz: nach 5 Versuchen ohne freien Speicher beginnt die Datei, sobald die laufende Transkription fertig ist.",
  );
  await expect(placeOf(page)).not.toContainText("{{");
  // Abbrechen entfernt den Eintrag aus der Warteschlange.
  await (await queueItem(page, "m-imp2"))
    .getByTestId("progress-line-queue-remove")
    .click();
  await expect
    .poll(async () => (await snapshot(page)).waiting)
    .not.toContain("m-imp2");
  await expect(placeOf(page)).toHaveCount(0);
});

test("Hydrierung: nach dem Wechsel der Seite und zurueck zeigen die wartenden Dateien weiter ihren Platz", async ({
  page,
}) => {
  await startWithThree(page);
  await geheZu(page, "Einstellungen");
  await expect(page.getByTestId("rec-content")).toHaveCount(0);
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Gespräche", exact: true })
    .click();
  await expect(chipOf(page, "m-imp2")).toHaveText("Wartet · Platz 1 von 2");
  await expect(chipOf(page, "m-imp3")).toHaveText("Wartet · Platz 2 von 2");
});

test("schmales Fenster (480): Platz und Bedienspalte der wartenden Datei ohne Seiten-Scroll", async ({
  page,
}) => {
  await openRecordings(page, 480, 800);
  await holdImport(page);
  // Im schmalen Fenster sitzt das Symbol in der Aufnahmezeile; sie heißt nur
  // ohne geöffnete Besprechung `rec-strip` (RecWorkspace).
  for (const name of ["A", "B"]) {
    await pick(page, `C:/Audio/Datei ${name}.m4a`);
    await page.getByTestId("import-open").click();
    await confirmStartDialog(page);
    await expect(page.getByTestId("import-dialog")).toHaveCount(0);
  }
  await expect
    .poll(async () => await snapshot(page))
    .toMatchObject({ running: ["m-imp1"], waiting: ["m-imp2"] });
  // Die zuletzt importierte (wartende) Datei ist gewaehlt.
  await expectPlace(page, "Wartet · Platz 1 von 1", SLOT);
  await expect(page.getByTestId("status-chip")).toHaveAttribute(
    "data-state",
    "queued",
  );
  const overflow = await page.evaluate(() => ({
    v: document.scrollingElement!.scrollHeight - window.innerHeight,
    h: document.scrollingElement!.scrollWidth - window.innerWidth,
  }));
  expect(overflow.v).toBeLessThanOrEqual(1);
  expect(overflow.h).toBeLessThanOrEqual(1);
  await shoot(page, "nach-u7-warteschlange-480");
});

// ---------------------------------------------------------------------------
// Einstellung
// ---------------------------------------------------------------------------

// Ausserhalb des Vite-Wurzelverzeichnisses schreiben: eine neue Datei unter
// apps/local-voice loest sonst einen Neuladen der Seite aus (leere Bilder).
// Danach nach docs/vorschau/gleichzeitige-transkriptionen kopieren.
const VORSCHAU =
  process.env.LVA_VORSCHAU ??
  path.join(os.tmpdir(), "lva-vorschau", "gleichzeitige-transkriptionen");

const openParallelSetting = async (
  page: Page,
  width = 1280,
  height = 1000,
  adjust?: (page: Page) => Promise<void>,
) => {
  // Eigene Seite im selben Kontext: nach vorn holen, sonst malt Chromium sie
  // als Hintergrund-Tab nicht (leere Bilder).
  await page.bringToFront();
  await installTauriMock(page, "main");
  // Nach der Attrappe, damit sie deren Zustand ueberschreibt.
  if (adjust) await adjust(page);
  await page.setViewportSize({ width, height });
  await page.goto("/");
  await geheZu(page, "Einstellungen");
  const title = page.getByText("Gleichzeitige Transkriptionen", {
    exact: true,
  });
  await expect(title).toBeVisible();
  return {
    title,
    // Fluent-Auswahlliste: der Zeilentitel nennt sie, der Wert steht darin.
    dropdown: page.getByRole("combobox", {
      name: "Gleichzeitige Transkriptionen",
    }),
  };
};

test('Einstellung "Gleichzeitige Transkriptionen": Automatisch nach Hardware ist Standard, feste Zahl waehlbar', async ({
  page,
}) => {
  // Eigene Seite ohne Aufnahmen-Attrappe: die Einstellungen der Gruppe Besprechungen.
  const fresh = await page.context().newPage();
  const { dropdown } = await openParallelSetting(fresh);
  await expect(dropdown).toHaveText(
    "Automatisch – 4 auf diesem PC (empfohlen)",
  );
  await dropdown.click();
  // Automatisch plus 1 bis 4.
  await expect(fresh.getByRole("option")).toHaveText([
    "Automatisch – 4 auf diesem PC (empfohlen)",
    "1 gleichzeitig",
    "2 gleichzeitig",
    "3 gleichzeitig",
    "4 gleichzeitig",
  ]);
  await fresh
    .getByRole("option", { name: "2 gleichzeitig", exact: true })
    .click();
  await expect
    .poll(
      async () =>
        (await calls(fresh, "change_meeting_import_parallel_setting")).length,
    )
    .toBe(1);
  expect(
    (await calls(fresh, "change_meeting_import_parallel_setting"))[0].args,
  ).toEqual({ value: 2 });
  await expect(dropdown).toHaveText("2 gleichzeitig");
  // Zurueck auf Automatisch schreibt 0.
  await dropdown.click();
  await fresh.getByRole("option", { name: /^Automatisch/ }).click();
  await expect
    .poll(async () =>
      (await calls(fresh, "change_meeting_import_parallel_setting")).map(
        (c) => c.args,
      ),
    )
    .toEqual([{ value: 2 }, { value: 0 }]);
  await fresh.close();
});

test('Einstellung "Gleichzeitige Transkriptionen": Herleitung sichtbar, ehrlich und linksbuendig', async ({
  page,
}) => {
  const fresh = await page.context().newPage();
  await openParallelSetting(fresh);
  const box = fresh.getByTestId("parallel-explanation");
  await expect(box).toBeVisible();
  // Obergrenze der App, nicht die Kerne: die Hardware wuerde mehr erlauben.
  await expect(box).toContainText(
    "Empfehlung für diesen PC: 4 gleichzeitig – Obergrenze der App. Die Hardware würde mehr erlauben.",
  );
  const items = box.locator("li");
  await expect(items).toHaveText([
    "Prozessorkerne: 32 → 8 (ein Lauf je vier Kerne)",
    /^Arbeitsspeicher: 64 GB → 18 \(die Hälfte nach der Systemreserve, je Lauf 1,6 GB\)$/,
    "Grafikspeicher: 24 GB → 12 (je Lauf 1,9 GB)",
    "Transkriptionsmodell: 0,7 GB",
    "Jeder weitere Lauf lädt das Modell noch einmal: etwa 1,6 GB Arbeitsspeicher und 1,9 GB Grafikspeicher je Lauf.",
    /wartet auf Arbeitsspeicher/,
    /nur ein weiteres Modell/,
    /Aufnahme hat Vorrang/,
    /Hörbuch-Teile/,
  ]);
  expect(await box.evaluate((el) => getComputedStyle(el).textAlign)).toBe(
    "left",
  );
  await fresh.close();
});

test('Einstellung "Gleichzeitige Transkriptionen": begrenzender Faktor wird genannt, ohne Messung bleibt Automatisch waehlbar', async ({
  page,
}) => {
  const fresh = await page.context().newPage();
  const { dropdown } = await openParallelSetting(fresh, 1280, 1000, (p) =>
    p.addInitScript(() => {
      const w = window as any;
      w.__parallelRec = {
        ...w.__parallelRec,
        recommended: 2,
        limited_by: "cpu",
        by_cpu: 2,
        cpus: 8,
        gpu_model: false,
        by_vram: null,
        vram_per_run_mb: null,
      };
    }),
  );
  await expect(dropdown).toHaveText(
    "Automatisch – 2 auf diesem PC (empfohlen)",
  );
  const box = fresh.getByTestId("parallel-explanation");
  await expect(box).toContainText(
    "Empfehlung für diesen PC: 2 gleichzeitig, begrenzt durch die Prozessorkerne.",
  );
  await expect(box).toContainText(
    "Grafikspeicher: zählt nicht, das Modell rechnet auf dem Prozessor",
  );
  await fresh.close();

  const none = await page.context().newPage();
  const unmeasured = await openParallelSetting(none, 1280, 1000, (p) =>
    p.addInitScript(() => ((window as any).__parallelRec = null)),
  );
  await expect(unmeasured.dropdown).toHaveText("Automatisch (empfohlen)");
  await expect(none.getByTestId("parallel-explanation")).toHaveCount(0);
  await none.close();
});

// Vorschaubilder fuer die Abnahme (LVA_SCREENSHOTS=1): 390 und 1440 px, hell und
// dunkel, Liste geoeffnet und Herleitung. Touchziele per boundingBox, bei 390
// >= 44 px; die Masse gehen nach touchziele.txt.
for (const theme of ["light", "dark"] as const) {
  for (const width of [390, 1440]) {
    test(`Vorschau Gleichzeitige Transkriptionen ${width} ${theme}`, async ({
      browser,
    }) => {
      // Eigener Kontext (eigenes Fenster): kein Hintergrund-Tab, der nicht gemalt wird.
      const context = await browser.newContext({
        locale: "de-DE",
        timezoneId: "Europe/Berlin",
      });
      const fresh = await context.newPage();
      const name = `${width}-${theme === "light" ? "hell" : "dunkel"}`;
      const { title, dropdown } = await openParallelSetting(
        fresh,
        width,
        width === 390 ? 844 : 900,
        (p) =>
          p.addInitScript((t) => ((window as any).__settings.theme = t), theme),
      );
      await title.scrollIntoViewIfNeeded();
      const overflow = await fresh.evaluate(
        () =>
          document.documentElement.scrollWidth -
          document.documentElement.clientWidth,
      );
      expect(overflow).toBeLessThanOrEqual(0);
      const measured: string[] = [];
      const box = (await dropdown.boundingBox())!;
      measured.push(`Auswahl ${box.width.toFixed(0)}x${box.height.toFixed(0)}`);
      // Schmal (< 640 px): Touchziel 44 px; breit: Fluent-Standardhoehe.
      expect(box.height).toBeGreaterThanOrEqual(width === 390 ? 44 : 30);
      // Auch ein einzeiliger Ausloeser (unter Segoe UI bricht der lange Text
      // nicht um): der Knopf selbst, nicht nur der Rahmen, hat 44 px.
      if (width === 390) {
        const single = (await fresh
          .getByRole("combobox", { name: "Transkriptionssprache" })
          .boundingBox())!;
        measured.push(
          `Auswahl einzeilig (Transkriptionssprache) ${single.width.toFixed(0)}x${single.height.toFixed(0)}`,
        );
        expect(single.height, "Touchziel einzeilig").toBeGreaterThanOrEqual(44);
      }
      await dropdown.click();
      const options = fresh.getByRole("option");
      await expect(options).toHaveCount(5);
      for (const option of await options.all()) {
        const b = (await option.boundingBox())!;
        measured.push(
          `${(await option.textContent())?.trim()} ${b.width.toFixed(0)}x${b.height.toFixed(0)}`,
        );
        if (width === 390)
          expect(b.height, "Touchziel").toBeGreaterThanOrEqual(44);
      }
      if (process.env.LVA_SCREENSHOTS) {
        fs.mkdirSync(VORSCHAU, { recursive: true });
        await fresh.waitForTimeout(250);
        await fresh.screenshot({
          path: path.join(VORSCHAU, `liste-${name}.png`),
          animations: "disabled",
        });
        fs.writeFileSync(
          path.join(VORSCHAU, `touchziele-${name}.txt`),
          measured.join("\n") + "\n",
        );
      }
      await fresh.keyboard.press("Escape");
      await expect(options).toHaveCount(0);
      // Herleitung vollstaendig sichtbar: nach dem Scrollen liegt sie ganz im Fenster.
      const explanation = fresh.getByTestId("parallel-explanation");
      // Nur den Inhaltsbereich scrollen (scrollIntoView verschoebe auch den Rahmen).
      await explanation.evaluate((el) => {
        let box: HTMLElement | null = el.parentElement;
        while (box && !/(auto|scroll)/.test(getComputedStyle(box).overflowY))
          box = box.parentElement;
        if (!box) return;
        const r = el.getBoundingClientRect();
        const c = box.getBoundingClientRect();
        box.scrollTop += r.bottom - c.bottom + 16;
      });
      const e = (await explanation.boundingBox())!;
      const viewport = fresh.viewportSize()!;
      expect(e.x).toBeGreaterThanOrEqual(0);
      expect(e.x + e.width).toBeLessThanOrEqual(viewport.width);
      // Unterkante ueber der Statusleiste (halbe Pixel aus der Skalierung erlaubt).
      const bar = (await fresh.locator(".lv-statusbar").boundingBox())!;
      expect(e.y + e.height).toBeLessThanOrEqual(bar.y + 1);
      if (process.env.LVA_SCREENSHOTS) {
        await fresh.waitForTimeout(250);
        await fresh.screenshot({
          path: path.join(VORSCHAU, `begruendung-${name}.png`),
          animations: "disabled",
        });
        console.log(
          "DBG",
          name,
          JSON.stringify(
            await fresh.evaluate(() => {
              const out: unknown[] = [];
              let e: Element | null = document.querySelector(
                '[data-testid="parallel-explanation"]',
              );
              while (e) {
                const st = getComputedStyle(e);
                out.push([
                  e.tagName,
                  e.className.toString().slice(0, 40),
                  st.overflowY,
                  (e as HTMLElement).scrollTop,
                  Math.round(e.getBoundingClientRect().top),
                ]);
                e = e.parentElement;
              }
              return out;
            }),
          ),
        );
      }
      await context.close();
    });
  }
}
