import { test, expect, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { installRecMock, openRecordings, pickMeeting } from "./recLayoutMock";

// lva#1344 (U1): „Aufnahmen importieren“ gegen eine Attrappe der K1-Befehle.
// Nur erfundene Daten. Bilder zusätzlich mit LV_1344_SHOTS=<Ordner>.
const shots = process.env.LV_1344_SHOTS ?? "";

const install = async (
  page: Page,
  o: { quellen?: boolean; theme?: string } = {},
) => {
  await installRecMock(page);
  await page.addInitScript(
    ({ quellen, theme }) => {
      const w = window as any;
      w.__settings.theme = theme;
      const heute = new Date();
      const zeit = (tage: number, h: number, m: number) =>
        new Date(
          heute.getFullYear(),
          heute.getMonth(),
          heute.getDate() - tage,
          h,
          m,
        ).getTime();
      const ordner = "C:\\Beispiel\\OneDrive\\Aufnahmen\\iPhone";
      const a = (
        name: string,
        beginn: number,
        min: number,
        zustand = "neu",
        mehr = {},
      ) => ({
        quelle_id: "q1",
        pfad: `${ordner}\\${name}`,
        name,
        groesse: min * 480_000,
        beginn_ms: beginn,
        zeitquelle: "metadaten",
        dauer_ms: zustand === "nur_online" ? null : min * 60_000,
        sha256: zustand === "nur_online" ? null : name.padEnd(64, "0"),
        zustand,
        meeting_id: null,
        titel: null,
        ...mehr,
      });
      w.__quellen = quellen
        ? [
            {
              id: "q1",
              pfad: ordner,
              name: "iPhone",
              projekt_id: null,
              automatisch: false,
              ab_ms: null,
              dauerbestaetigt_ms: null,
            },
          ]
        : [];
      w.__aufnahmen = [
        a("Neue Aufnahme 40.m4a", zeit(0, 0, 2), 78),
        a("Neue Aufnahme 41.m4a", zeit(0, 1, 32), 24),
        a("Gedanken Projektplan.m4a", zeit(1, 17, 45), 6),
        a("Abstimmung.m4a", zeit(1, 14, 0), 52, "vorhanden", {
          meeting_id: "m1",
          titel: "Jour fixe Vertrieb KW 40",
        }),
        a("Neue Aufnahme 38.m4a", zeit(11, 9, 15), 41, "nur_online"),
        a("Neue Aufnahme 37.m4a", zeit(11, 8, 10), 2, "papierkorb"),
      ];
      w.__gruppen = [[w.__aufnahmen[0].pfad, w.__aufnahmen[1].pfad]];
      w.__fehler = {};
      const inner = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any) => {
        if (
          !cmd.startsWith("meeting_sources_") &&
          cmd !== "meetings_clipboard_read" &&
          cmd !== "meetings_import_text" &&
          cmd !== "meeting_consent_basis"
        )
          return inner(cmd, args);
        w.__calls.push({ cmd, args });
        if (w.__fehler[cmd]) throw w.__fehler[cmd];
        switch (cmd) {
          case "meeting_sources_list":
            return w.__quellen;
          case "meeting_sources_save": {
            const q = { ...args.quelle, id: `q${w.__quellen.length + 1}` };
            w.__quellen = [...w.__quellen, q];
            return q;
          }
          case "meeting_sources_remove":
            w.__quellen = w.__quellen.filter((q: any) => q.id !== args.id);
            return null;
          case "meeting_sources_scan":
            return { aufnahmen: w.__aufnahmen, gruppen: w.__gruppen };
          case "meeting_sources_check":
            return {
              aufnahmen: args.pfade.map((pfad: string) => ({
                ...w.__aufnahmen[2],
                quelle_id: null,
                pfad,
                name: pfad.split("\\").pop(),
                sha256: pfad.padEnd(64, "0"),
                ...w.__geprueft?.[pfad],
              })),
              gruppen: [],
            };
          case "meeting_sources_import": {
            const geladen = args.auswahl.map((x: any) => x.pfad);
            w.__aufnahmen = w.__aufnahmen.map((x: any) =>
              geladen.includes(x.pfad)
                ? { ...x, zustand: "in_warteschlange", meeting_id: "m1" }
                : x,
            );
            w.__gruppen = [];
            return geladen.map((_: string, i: number) => `neu-${i}`);
          }
          case "meeting_sources_auto_set": {
            const q = w.__quellen.find((x: any) => x.id === args.id);
            const neu = { ...q, automatisch: args.an };
            w.__quellen = w.__quellen.map((x: any) =>
              x.id === args.id ? neu : x,
            );
            return neu;
          }
          case "meeting_sources_auto_status":
            return w.__auto ?? [];
          case "meetings_clipboard_read":
            return w.__ablage;
          case "meeting_consent_basis":
            return w.__ordnerbestaetigung ?? null;
          case "meetings_import_text":
            return "m1";
          case "meeting_sources_cancel":
            return true;
        }
      };
    },
    { quellen: o.quellen ?? true, theme: o.theme ?? "light" },
  );
};

const aufrufe = (page: Page, cmd: string) =>
  page.evaluate(
    (c) =>
      (window as any).__calls
        .filter((x: any) => x.cmd === c)
        .map((x: any) => x.args),
    cmd,
  );

const oeffnen = async (page: Page) => {
  await page.getByTestId("projects-import").click();
  await expect(page.getByTestId("import-center")).toBeVisible();
};

const zeile = (page: Page, name: string) =>
  page.getByTestId("import-center-row").filter({ hasText: name });

test("Knopf nennt die Zahl neuer Aufnahmen und steht neben „Neue Besprechung“", async ({
  page,
}) => {
  await install(page);
  await openRecordings(page, 1440, 900);
  await expect(page.getByTestId("projects-import-count")).toHaveText("3");
  await expect(
    page.getByRole("button", { name: "Importieren, 3 neue Aufnahmen" }),
  ).toBeVisible();
});

test("zeigt Vorhandenes an und lädt nur Neues, Termin als eine Besprechung", async ({
  page,
}) => {
  await install(page);
  await openRecordings(page, 1440, 900);
  await oeffnen(page);
  const laden = page.getByTestId("import-center-load");
  await expect(laden).toHaveText("3 Aufnahmen als 2 Gespräche laden");
  await expect(laden).toBeDisabled();
  await expect(zeile(page, "Abstimmung")).toHaveCount(0);

  await page.getByRole("tab", { name: "Alle" }).click();
  const da = zeile(page, "Abstimmung");
  await expect(da).toContainText("Schon vorhanden");
  await expect(da).toContainText("Jour fixe Vertrieb KW 40");
  await expect(da.getByRole("checkbox")).toBeDisabled();
  await expect(
    zeile(page, "Neue Aufnahme 38").getByRole("checkbox"),
  ).toBeDisabled();

  await page.getByTestId("import-center-consent").check();
  await laden.click();
  await expect(page.getByTestId("import-center")).toBeHidden();
  const args = await aufrufe(page, "meeting_sources_import");
  expect(
    args.map((x: any) => [x.zusammen, x.auswahl.length, x.consentConfirmed]),
  ).toEqual([
    [true, 2, true],
    [false, 1, true],
  ]);
  expect(args[0].auswahl[0].pfad).toContain("Aufnahme 40");
  await expect(page.getByTestId("projects-import-count")).toHaveCount(0);
});

test("Gruppe trennen und eigene Auswahl zusammenlegen", async ({ page }) => {
  await install(page);
  await openRecordings(page, 1440, 900);
  await oeffnen(page);
  const laden = page.getByTestId("import-center-load");
  await page.getByRole("button", { name: "Einzeln laden" }).click();
  await expect(laden).toHaveText("3 Aufnahmen laden");
  await page.getByTestId("import-center-merge").click();
  await expect(laden).toHaveText("3 Aufnahmen als 1 Gespräch laden");
  await expect(page.getByTestId("import-center-group")).toContainText(
    "Von dir zusammengelegt",
  );
  await page.getByTestId("import-center-all").click();
  await expect(laden).toHaveText("Laden");
  await expect(laden).toBeDisabled();
});

test("Fehler beim Laden: Dialog bleibt offen und die Liste wird neu geprüft", async ({
  page,
}) => {
  await install(page);
  await openRecordings(page, 1440, 900);
  await oeffnen(page);
  await page.getByTestId("import-center-consent").check();
  await page.evaluate(() => {
    (window as any).__fehler.meeting_sources_import = "bestand_geaendert";
  });
  const vorher = (await aufrufe(page, "meeting_sources_scan")).length;
  await page.getByTestId("import-center-load").click();
  await expect(page.getByTestId("import-center-error")).toContainText(
    "inzwischen geändert",
  );
  expect((await aufrufe(page, "meeting_sources_scan")).length).toBe(vorher + 1);
  await expect(page.getByTestId("import-center-load")).toBeEnabled();
});

test("Erster Start: Ordner auswählen trägt ihn ein und prüft", async ({
  page,
}) => {
  await install(page, { quellen: false });
  await openRecordings(page, 1440, 900);
  await expect(page.getByTestId("projects-import-count")).toHaveCount(0);
  expect(await aufrufe(page, "meeting_sources_scan")).toEqual([]);
  await oeffnen(page);
  await page.evaluate(() => {
    (window as any).__pick = "C:\\Beispiel\\OneDrive\\iPhone";
  });
  await page.getByTestId("import-center-add-folder").click();
  await expect(page.getByTestId("import-center-row")).toHaveCount(4);
  const [{ quelle }] = await aufrufe(page, "meeting_sources_save");
  expect(quelle).toMatchObject({ id: "", name: "iPhone", automatisch: false });
  await page.getByTestId("import-center-manage").click();
  await page.getByRole("button", { name: "Ordner iPhone entfernen" }).click();
  await expect(page.getByTestId("import-center-row")).toHaveCount(0);
});

test("gewählte Dateien werden geprüft; Untertitel gehen den bisherigen Weg", async ({
  page,
}) => {
  await install(page, { quellen: false });
  await openRecordings(page, 1440, 900);
  await oeffnen(page);
  await page.evaluate(() => {
    (window as any).__pick = ["C:\\Beispiel\\Interview.mp3"];
  });
  await page.getByTestId("import-center-files").click();
  await expect(
    zeile(page, "Interview.mp3").getByRole("checkbox"),
  ).toBeChecked();
  await page.evaluate(() => {
    (window as any).__pick = ["C:\\Beispiel\\Interview.vtt"];
  });
  await page.getByTestId("import-center-files").click();
  await expect(page.getByTestId("import-center")).toBeHidden();
  await expect(page.getByTestId("import-dialog")).toContainText(
    "Interview.vtt",
  );
});

const DA = "C:\\Beispiel\\Abstimmung.m4a";
const NEU = "C:\\Beispiel\\Interview.mp3";
const TEXT = "C:\\Beispiel\\Notiz.txt";

/** Dateien auf die Arbeitsfläche ziehen, wie es Tauri meldet. */
const ziehen = async (page: Page, pfade: string[]) => {
  const box = (await page
    .locator("[data-rec-dropzone]")
    .first()
    .boundingBox())!;
  await page.evaluate(
    ([paths, x, y]) =>
      (window as any).__emit("tauri://drag-drop", {
        paths,
        position: { x, y },
      }),
    [pfade, box.x + box.width / 2, box.y + box.height / 2] as const,
  );
};

test("Hineinziehen bei geschlossenem Fenster: Vorhandenes wird erkannt", async ({
  page,
}) => {
  await install(page, { quellen: false });
  await openRecordings(page, 1440, 900);
  await page.evaluate((pfad) => {
    (window as any).__geprueft = {
      [pfad]: { zustand: "vorhanden", meeting_id: "m1", titel: "Jour fixe" },
    };
  }, DA);
  await ziehen(page, [DA, NEU, TEXT]);
  await expect(page.getByTestId("import-center")).toBeVisible();
  await expect(page.getByTestId("import-dialog")).toBeHidden();
  await expect(
    zeile(page, "Interview.mp3").getByRole("checkbox"),
  ).toBeChecked();
  await expect(page.getByTestId("import-center-texts")).toContainText(
    "1 Textdatei folgt",
  );
  await page.getByRole("tab", { name: "Alle" }).click();
  await expect(zeile(page, "Abstimmung")).toContainText("Schon vorhanden");
  // Der Text geht nicht verloren: er folgt nach dem Schließen auf dem alten Weg.
  await page.getByRole("button", { name: "Abbrechen", exact: true }).click();
  await expect(page.getByTestId("import-dialog")).toContainText("Notiz.txt");
  await expect(page.getByTestId("import-dialog")).not.toContainText(
    "Interview.mp3",
  );
  expect(await aufrufe(page, "meetings_import_file")).toEqual([]);
});

test("Hineinziehen nur neuer Dateien führt in den bisherigen Dialog", async ({
  page,
}) => {
  await install(page, { quellen: false });
  await openRecordings(page, 1440, 900);
  await ziehen(page, [NEU]);
  await expect(page.getByTestId("import-dialog")).toContainText(
    "Interview.mp3",
  );
  await expect(page.getByTestId("import-center")).toBeHidden();
});

test("gleicher Inhalt in Ordner und Datei steht einmal da und lädt einmal", async ({
  page,
}) => {
  await install(page);
  await openRecordings(page, 1440, 900);
  await oeffnen(page);
  await page.getByTestId("import-center-all").click();
  await page.evaluate((pfad) => {
    const w = window as any;
    w.__geprueft = { [pfad]: { sha256: w.__aufnahmen[2].sha256 } };
    w.__pick = [pfad];
  }, NEU);
  await page.getByTestId("import-center-files").click();
  await expect(
    zeile(page, "Gedanken Projektplan").getByRole("checkbox"),
  ).toBeChecked();
  await expect(zeile(page, "Interview.mp3")).toHaveCount(0);
  const laden = page.getByTestId("import-center-load");
  await expect(laden).toHaveText("1 Aufnahme laden");
});

test("ein Verdacht ist nicht vorgewählt, lässt sich aber ankreuzen", async ({
  page,
}) => {
  await install(page);
  await openRecordings(page, 1440, 900);
  await page.evaluate(() => {
    const w = window as any;
    w.__aufnahmen = [
      { ...w.__aufnahmen[2], zustand: "vermutlich_vorhanden", titel: "Plan" },
    ];
    w.__gruppen = [];
  });
  await oeffnen(page);
  const kasten = zeile(page, "Gedanken").getByRole("checkbox");
  await expect(zeile(page, "Gedanken")).toContainText("Vermutlich vorhanden");
  await expect(kasten).not.toBeChecked();
  await expect(page.getByTestId("import-center-all")).toBeDisabled();
  await kasten.check();
  await page.getByTestId("import-center-consent").check();
  await page.getByTestId("import-center-load").click();
  await expect(page.getByTestId("import-center")).toBeHidden();
  expect(
    (await aufrufe(page, "meeting_sources_import"))[0].auswahl,
  ).toHaveLength(1);
});

test("Zwischenablage: Text wird ein Gespräch, kopierte Dateien werden geprüft", async ({
  page,
}) => {
  await install(page, { quellen: false });
  await openRecordings(page, 1440, 900);
  await oeffnen(page);
  const ablage = (inhalt: unknown) =>
    page.evaluate((x) => {
      (window as any).__ablage = x;
    }, inhalt);
  const knopf = page.getByTestId("import-center-paste");
  await ablage({ paths: [], text: null });
  await knopf.click();
  await expect(page.getByTestId("import-center-error")).toContainText(
    "weder Text noch Dateien",
  );
  await ablage({ paths: ["C:\\Beispiel\\Interview.mp3"], text: null });
  await knopf.click();
  await expect(
    zeile(page, "Interview.mp3").getByRole("checkbox"),
  ).toBeChecked();

  await ablage({ paths: [], text: " Anna: Guten Tag.\nBernd: Hallo. " });
  await knopf.click();
  await expect(page.getByTestId("import-center-paste-text")).toHaveValue(
    "Anna: Guten Tag.\nBernd: Hallo.",
  );
  const anlegen = page.getByTestId("import-center-paste-create");
  await expect(anlegen).toBeDisabled();
  await page.getByTestId("import-center-paste-title").fill("Kurzes Gespräch");
  await page.getByTestId("import-center-consent").check();
  await anlegen.click();
  await expect(page.getByTestId("import-center")).toBeHidden();
  expect(await aufrufe(page, "meetings_import_text")).toEqual([
    {
      title: "Kurzes Gespräch",
      text: "Anna: Guten Tag.\nBernd: Hallo.",
      consentConfirmed: true,
    },
  ]);
});

test("Automatik: einschalten nur mit Bestätigung, Stand sichtbar, ausschalten", async ({
  page,
}) => {
  await install(page);
  await openRecordings(page, 1440, 900);
  await oeffnen(page);
  const schalter = page.getByRole("switch", {
    name: "Neue Aufnahmen aus iPhone automatisch laden",
  });
  await expect(schalter).not.toBeChecked();
  await schalter.click();
  const dialog = page.getByTestId("import-auto");
  await expect(page.getByTestId("import-auto-new")).toBeChecked();
  await expect(dialog).toContainText("Auch die 4 neuen Aufnahmen laden");
  const ein = page.getByTestId("import-auto-confirm");
  await expect(ein).toBeDisabled();
  await page.getByTestId("import-auto-all").check();
  await page.getByTestId("import-auto-consent").check();
  await page.evaluate(() => {
    (window as any).__auto = [
      {
        quelle_id: "q1",
        geprueft_ms: 1,
        geladen: 2,
        nur_online: 1,
        nicht_lesbar: 0,
        fehler: null,
      },
    ];
  });
  await ein.click();
  await expect(schalter).toBeChecked();
  await expect(page.getByTestId("import-center")).toContainText(
    "Lädt neue Aufnahmen von selbst · 2 geladen · 1 nur online",
  );
  await schalter.click();
  await expect(schalter).not.toBeChecked();
  expect(await aufrufe(page, "meeting_sources_auto_set")).toEqual([
    { id: "q1", an: true, bestandLaden: true, bestaetigt: true },
    { id: "q1", an: false, bestandLaden: false, bestaetigt: false },
  ]);
});

test("Details nennen die Dauerbestätigung für den Ordner", async ({ page }) => {
  await install(page);
  await openRecordings(page, 1440, 900);
  await page.evaluate(() => {
    (window as any).__ordnerbestaetigung = {
      quelle_id: "q1",
      quelle_name: "iPhone",
      bestaetigt_ms: 1,
    };
  });
  await pickMeeting(page, "m2");
  await page.getByTestId("date-chip").click();
  await expect(page.getByTestId("details-consent")).toContainText(
    "dauerhaft bestätigt für den Ordner „iPhone“",
  );
});

for (const [theme, name] of [
  ["light", "hell"],
  ["dark", "dunkel"],
] as const)
  for (const breite of [1440, 390])
    test(`ohne waagerechten Überlauf: ${breite} ${name}`, async ({ page }) => {
      await install(page, { theme });
      await openRecordings(page, 1440, 900);
      await oeffnen(page);
      await page.setViewportSize({ width: breite, height: 900 });
      await page.waitForTimeout(300);
      const passt = () =>
        page.evaluate(() => {
          const d = document.querySelector('[role="dialog"]')!;
          return (
            document.documentElement.scrollWidth <= innerWidth &&
            [d, ...d.querySelectorAll("*")].every(
              (e) =>
                e.scrollWidth <= e.clientWidth + 1 ||
                !/auto|scroll/.test(getComputedStyle(e).overflowX),
            ) &&
            d.getBoundingClientRect().right <= innerWidth
          );
        });
      expect(await passt()).toBe(true);
      // Der Knopftext ist ganz zu lesen.
      expect(
        await page
          .getByTestId("import-center-load")
          .evaluate((e) => e.scrollWidth <= e.clientWidth + 1),
      ).toBe(true);
      if (shots) {
        mkdirSync(shots, { recursive: true });
        await page.screenshot({
          path: join(shots, `app-liste-${breite}-${name}.png`),
        });
      }
      await page.getByRole("tab", { name: "Alle" }).click();
      expect(await passt()).toBe(true);
      if (shots)
        await page.screenshot({
          path: join(shots, `app-alle-${breite}-${name}.png`),
        });

      await page.getByTestId("import-center-auto").click({ force: true });
      await expect(page.getByTestId("import-auto")).toBeVisible();
      expect(await passt()).toBe(true);
      if (shots)
        await page.screenshot({
          path: join(shots, `app-automatik-${breite}-${name}.png`),
        });
      await page.keyboard.press("Escape");
      await page.evaluate(() => {
        (window as any).__ablage = {
          paths: [],
          text: "Anna: Guten Tag zusammen.\nBernd: Hallo, wir beginnen mit dem Zeitplan.",
        };
      });
      await page.getByTestId("import-center-paste").click();
      await expect(
        page.getByTestId("import-center-paste-create"),
      ).toBeVisible();
      expect(await passt()).toBe(true);
      if (shots)
        await page.screenshot({
          path: join(shots, `app-text-${breite}-${name}.png`),
        });
    });
