import { test, expect, type Page } from "@playwright/test";
import { geheZu } from "./profilmenue";
import { installLiveMock } from "./recLiveMock";

// lva#1412: Alte Protokolle können getippte Diktate im Klartext enthalten. Die
// App fragt, erinnert und löscht nur Ausgewähltes nach zweiter Bestätigung.

type Datei = {
  id: number;
  name: string;
  ordner: string;
  groesse: number;
  geaendert: number;
  hindernis: string | null;
  entscheidung: "offen" | "spaeter" | "behalten";
  abgebrochen: boolean;
  lauf: boolean;
  draengt: boolean;
};
const LOKAL = "C:\\Users\\test\\AppData\\Local\\";
const datei = (id: number, name: string, mehr: Partial<Datei> = {}): Datei => ({
  id,
  name,
  ordner: `${LOKAL}de.wolffappliedai.localvoiceai\\logs`,
  groesse: 412_000,
  geaendert: Date.UTC(2026, 11, 20, 9, 30),
  hindernis: null,
  entscheidung: "offen",
  abgebrochen: false,
  lauf: false,
  draengt: true,
  ...mehr,
});
const ZWEI = [
  datei(0, "handy.log"),
  datei(1, "handy.log.vor-m3-2026-08-17", {
    ordner: `${LOKAL}de.wolffappliedai.sprechstift\\logs`,
  }),
];

interface Lage {
  dateien: Datei[];
  ungeprueft?: { pfad: string; grund: string }[];
  kann?: boolean;
  /** Antworten, die scheitern sollen. */
  fehler?: Record<string, string>;
  /** Diese Dateien lassen sich nicht löschen. */
  bleibt?: Record<string, string>;
}

/** Der Kern mit dieser Lage; der Stand übersteht wie dort einen Neustart. */
async function start(page: Page, lage: Lage) {
  await installLiveMock(page);
  await page.addInitScript((lage) => {
    const w = window as any;
    const KEY = "__altprotokolle";
    const kern = JSON.parse(sessionStorage.getItem(KEY) ?? "null") ?? {
      dateien: lage.dateien,
      befehle: [],
      nr: 0,
    };
    const merken = () => sessionStorage.setItem(KEY, JSON.stringify(kern));
    w.__draengt = () => kern.dateien.forEach((d: any) => (d.draengt = true));
    const stand = () => {
      kern.nr += 1;
      merken();
      return {
        liste: `liste-${kern.nr}`,
        dateien: kern.dateien,
        ungeprueft: lage.ungeprueft ?? [],
        fragen: kern.dateien.some(
          (d: any) => d.draengt && d.entscheidung === "offen",
        ),
        kann_loeschen: lage.kann ?? true,
        nachweis: kern.befehle.length ? "C:\\nachweis.jsonl" : null,
      };
    };
    const befehl = async (cmd: string, args: any) => {
      if (cmd === "altprotokolle_stand") return stand();
      kern.befehle.push([cmd, args]);
      merken();
      if (lage.fehler?.[cmd]) throw lage.fehler[cmd];
      if (args.liste !== `liste-${kern.nr}`) throw "veraltet";
      const setzen = (e: string) =>
        kern.dateien.forEach((d: any) => {
          if (args.ids.includes(d.id)) d.entscheidung = e;
        });
      if (cmd === "altprotokolle_behalten") setzen("behalten");
      if (cmd === "altprotokolle_spaeter") setzen("spaeter");
      if (cmd === "altprotokolle_loeschen") {
        // Hier fragt der Kern in einem Fenster des Systems nach.
        const ja = await new Promise<boolean>((r) => (w.__antwort = r));
        if (!ja) return null;
        const ids = args.ids;
        const gewaehlt = kern.dateien.filter((d: any) => ids.includes(d.id));
        const grund = (d: any) => lage.bleibt?.[d.name] ?? null;
        kern.dateien = kern.dateien.filter(
          (d: any) => !ids.includes(d.id) || grund(d),
        );
        merken();
        return gewaehlt.map((d: any) => ({
          name: d.name,
          ordner: d.ordner,
          grund: grund(d),
        }));
      }
      merken();
      return null;
    };
    const wrap = () => {
      const inner = w.__TAURI_INTERNALS__?.invoke;
      if (!inner || inner.__alt) return;
      const next = async (cmd: string, args: unknown) => {
        if (cmd === "get_log_dir_path") return "C:\\logs";
        return cmd.startsWith("altprotokolle_")
          ? befehl(cmd, args)
          : inner(cmd, args);
      };
      (next as any).__alt = true;
      w.__TAURI_INTERNALS__.invoke = next;
    };
    wrap();
    const timer = setInterval(wrap, 5);
    setTimeout(() => clearInterval(timer), 5000);
  }, lage);
  await page.goto("/");
}

/** Entscheidende Aufrufe ohne die wechselnde Liste. */
const befehle = (page: Page) =>
  page.evaluate(() =>
    (
      JSON.parse(sessionStorage.getItem("__altprotokolle") ?? "{}").befehle as [
        string,
        any,
      ][]
    ).map(([c, a]) => [c.replace("altprotokolle_", ""), a.ids ?? a.id]),
  );
const frage = (page: Page) =>
  page.getByRole("dialog", {
    name: "Alte Protokolle können diktierten Text enthalten",
  });
/** Das Systemfenster des Kerns beantworten. */
async function antworten(page: Page, ja: boolean) {
  await page.waitForFunction(() => (window as any).__antwort);
  await page.evaluate((ja) => {
    (window as any).__antwort(ja);
    (window as any).__antwort = null;
  }, ja);
}
const hinweis = (page: Page) => page.getByTestId("altprotokolle-hinweis");
const knopf = (page: Page, name: string) =>
  frage(page).getByRole("button", { name, exact: true });

async function bild(page: Page, name: string) {
  if (process.env.LVA_SHOTS)
    await page.screenshot({ path: `${process.env.LVA_SHOTS}/${name}.png` });
}

test("Alte Protokolle: gelöscht wird nur Ausgewähltes nach zweiter Bestätigung", async ({
  page,
}) => {
  await start(page, { dateien: ZWEI });
  await expect(frage(page)).toContainText("Löschen ist endgültig");
  for (const d of ZWEI) {
    await expect(frage(page)).toContainText(d.name);
    await expect(frage(page)).toContainText(d.ordner);
  }
  await expect(frage(page)).toContainText("412 KB, zuletzt geändert");
  // Nichts ist vorausgewählt.
  for (const box of await frage(page).getByRole("checkbox").all())
    await expect(box).not.toBeChecked();
  await expect(knopf(page, "Ausgewählte löschen …")).toBeDisabled();
  await expect(knopf(page, "Bewusst behalten")).toBeDisabled();
  await frage(page)
    .getByRole("checkbox", { name: /vor-m3/ })
    .check();
  await bild(page, "altprotokolle-frage");
  await knopf(page, "Ausgewählte löschen …").click();
  // Solange das Fenster des Kerns offen ist, entscheidet hier nichts.
  await expect(knopf(page, "Bewusst behalten")).toBeDisabled();
  await page.keyboard.press("Escape");
  await antworten(page, false);
  await expect(frage(page)).toContainText(ZWEI[1].name);
  expect(await befehle(page)).toEqual([["loeschen", [1]]]);

  await frage(page)
    .getByRole("checkbox", { name: /vor-m3/ })
    .check();
  await knopf(page, "Ausgewählte löschen …").click();
  await antworten(page, true);
  await expect(
    page.getByText("Ein altes Protokoll ist gelöscht."),
  ).toBeVisible();
  // Über die andere Datei ist noch nicht entschieden.
  await expect(frage(page)).toContainText(ZWEI[0].ordner);
  await expect(frage(page)).not.toContainText(ZWEI[1].name);
  expect(await befehle(page)).toEqual([
    ["loeschen", [1]],
    ["loeschen", [1]],
  ]);
});

test("Alte Protokolle: Schließen und Wegklicken zählen als Später, der Hinweis bleibt", async ({
  page,
}) => {
  const wege: ((p: Page) => Promise<void>)[] = [
    (p) => p.keyboard.press("Escape"),
    (p) => p.mouse.click(5, 300),
    (p) => knopf(p, "Später entscheiden").last().click(),
  ];
  await start(page, { dateien: ZWEI });
  for (const weg of wege) {
    await expect(frage(page)).toBeVisible();
    await page.evaluate(() => sessionStorage.removeItem("__altprotokolle"));
    await page.reload();
    await expect(frage(page)).toBeVisible();
    await weg(page);
    await expect(frage(page)).toHaveCount(0);
    await expect(hinweis(page)).toContainText("2 alte Protokolle");
    await expect.poll(() => befehle(page)).toEqual([["spaeter", [0, 1]]]);
    // Ein Neustart innerhalb der Frist fragt nicht, der Hinweis steht wieder da.
    await page.reload();
    await expect(hinweis(page)).toBeVisible();
    await expect(frage(page)).toHaveCount(0);
    await hinweis(page).getByRole("button").click();
    await expect(frage(page)).toBeVisible();
  }
  await knopf(page, "Später entscheiden").last().click();
  await bild(page, "altprotokolle-hinweis");
  // Erneutes Schließen verlängert die Frist nicht.
  expect(await befehle(page)).toEqual([["spaeter", [0, 1]]]);
});

test("Alte Protokolle: Behalten beendet Nachfrage und Hinweis, die Verwaltung bleibt", async ({
  page,
}) => {
  await start(page, { dateien: ZWEI });
  for (const box of await frage(page).getByRole("checkbox").all())
    await box.check();
  await knopf(page, "Bewusst behalten").click();
  await expect(frage(page)).toHaveCount(0);
  await expect(hinweis(page)).toHaveCount(0);
  expect(await befehle(page)).toEqual([["behalten", [0, 1]]]);
  await page.reload();
  await geheZu(page, "Einstellungen");
  await page.getByRole("tab", { name: "Allgemein", exact: true }).click();
  await expect(frage(page)).toHaveCount(0);
  const bereich = page.getByTestId("altprotokolle");
  await expect(bereich).toContainText("2 Dateien gefunden");
  await expect(bereich).toContainText("C:\\nachweis.jsonl");
  await bereich.scrollIntoViewIfNeeded();
  await bild(page, "altprotokolle-einstellungen");
  await bereich.getByRole("button", { name: /verwalten/ }).click();
  await expect(frage(page)).toContainText("Du hast entschieden");
  await page.keyboard.press("Escape");
  // Über nichts war mehr zu entscheiden.
  expect(await befehle(page)).toEqual([["behalten", [0, 1]]]);
});

test("Alte Protokolle: was nicht sicher ist, lässt sich nicht löschen, aber behalten", async ({
  page,
}) => {
  await start(page, {
    dateien: [ZWEI[0], datei(1, "handy.log.alt", { hindernis: "zusatz" })],
  });
  const boxen = frage(page).getByRole("checkbox");
  await expect(frage(page)).toContainText("An der Datei hängen weitere Daten.");
  await boxen.nth(0).check();
  await expect(knopf(page, "Ausgewählte löschen …")).toBeEnabled();
  await boxen.nth(1).check();
  await expect(knopf(page, "Ausgewählte löschen …")).toBeDisabled();
  await expect(knopf(page, "Bewusst behalten")).toBeEnabled();
  await knopf(page, "Ordner von handy.log.alt öffnen").click();
  expect(await befehle(page)).toEqual([["ordner", 1]]);
});

test("Alte Protokolle: ohne sicheres Löschen zeigt die App nur an", async ({
  page,
}) => {
  await start(page, { dateien: ZWEI, kann: false });
  await expect(frage(page)).toContainText("löscht die App die Dateien nicht");
  await expect(knopf(page, "Ausgewählte löschen …")).toHaveCount(0);
  await knopf(page, "Ordner von handy.log öffnen").click();
  expect(await befehle(page)).toEqual([["ordner", 0]]);
});

test("Alte Protokolle: bleibt eine Datei, sagt die App warum und fragt weiter", async ({
  page,
}) => {
  await start(page, {
    dateien: ZWEI,
    bleibt: { "handy.log": "benutzt" },
  });
  for (const box of await frage(page).getByRole("checkbox").all())
    await box.check();
  await knopf(page, "Ausgewählte löschen …").click();
  await antworten(page, true);
  await expect(page.getByText("Eine Datei ist geblieben.")).toBeVisible();
  await expect(
    page.getByText("handy.log: Ein anderes Programm oder Fenster", {
      exact: false,
    }),
  ).toBeVisible();
  await expect(frage(page)).toContainText(ZWEI[0].ordner);
});

test("Alte Protokolle: scheitert das Festhalten, wird nichts bestätigt", async ({
  page,
}) => {
  await start(page, {
    dateien: ZWEI,
    fehler: { altprotokolle_loeschen: "nachweis" },
  });
  await frage(page).getByRole("checkbox").first().check();
  await knopf(page, "Ausgewählte löschen …").click();
  await expect(
    page.getByText("Ohne Nachweis löscht die App nichts.", { exact: false }),
  ).toBeVisible();
  await expect(frage(page)).toBeVisible();
});

test("Alte Protokolle: ohne Funde still, ein ungeprüfter Ordner wird gemeldet", async ({
  page,
}) => {
  const pfad = "C:\\Users\\test\\AppData";
  await start(page, {
    dateien: [],
    ungeprueft: [{ pfad, grund: "verweis" }],
  });
  const meldung = page
    .locator("[data-sonner-toast]")
    .filter({ hasText: "Nicht jeder Ordner ließ sich" });
  await expect(meldung).toBeVisible();
  await expect(frage(page)).toHaveCount(0);
  await expect(hinweis(page)).toHaveCount(0);
  await geheZu(page, "Einstellungen");
  await page.getByRole("tab", { name: "Allgemein", exact: true }).click();
  await expect(page.getByTestId("altprotokolle")).toContainText(pfad);
});

test("Alte Protokolle: nichts gefunden, nichts zu sehen", async ({ page }) => {
  await start(page, { dateien: [] });
  await geheZu(page, "Einstellungen");
  await page.getByRole("tab", { name: "Allgemein", exact: true }).click();
  await expect(page.getByText("Log-Verzeichnis")).toBeVisible();
  await expect(page.getByTestId("altprotokolle")).toHaveCount(0);
  await expect(hinweis(page)).toHaveCount(0);
  await expect(frage(page)).toHaveCount(0);
});

// lva#1356: Eigene Protokolle, die die App nicht von selbst löscht.
const lauf = (id: number, mehr: Partial<Datei> = {}) =>
  datei(id, `local-voice-2027010200000${id}-7.log`, { lauf: true, ...mehr });
const laeufeFrage = (page: Page) =>
  page.getByRole("dialog", { name: "Protokolle früherer Starts" });

test("Eigene Protokolle: drängen sie, fragt die App ohne Warnung vor Diktat", async ({
  page,
}) => {
  await start(page, {
    dateien: [lauf(0), lauf(1), lauf(2, { hindernis: "geaendert" })],
  });
  const dialog = laeufeFrage(page);
  await expect(dialog).toContainText("Diktierten Text hat die App in keine");
  await expect(dialog).toContainText("hat sich inzwischen geändert");
  await expect(hinweis(page)).toContainText("3 Protokolle früherer Starts");
  await bild(page, "laeufe");
  await dialog.getByRole("checkbox").nth(0).check();
  await dialog.getByRole("button", { name: "Ausgewählte löschen …" }).click();
  await antworten(page, true);
  await expect(dialog.getByRole("checkbox")).toHaveCount(2);
  expect(await befehle(page)).toEqual([["loeschen", [0]]]);
});

test("Eigene Protokolle: wenige unvollständige stehen nur in der Verwaltung", async ({
  page,
}) => {
  await start(page, {
    dateien: [lauf(0, { draengt: false }), lauf(1, { draengt: false })],
  });
  await geheZu(page, "Einstellungen");
  await page.getByRole("tab", { name: "Allgemein", exact: true }).click();
  await expect(hinweis(page)).toHaveCount(0);
  await expect(laeufeFrage(page)).toHaveCount(0);
  await page.getByRole("button", { name: "Protokolle verwalten …" }).click();
  await expect(laeufeFrage(page).getByRole("checkbox")).toHaveCount(2);
});

test("Eigene Protokolle: neben alten bleibt die Warnung vor Diktat", async ({
  page,
}) => {
  await start(page, { dateien: [ZWEI[0], lauf(1)] });
  await expect(frage(page)).toContainText(
    "Protokoll eines früheren Starts, ohne diktierten Text.",
  );
  await expect(hinweis(page)).toContainText("können diktierten Text");
});

test("Eigene Protokolle: nach der Platzvergabe sieht die App sofort noch einmal nach", async ({
  page,
}) => {
  await start(page, { dateien: [lauf(0, { draengt: false })] });
  await geheZu(page, "Einstellungen");
  await expect(laeufeFrage(page)).toHaveCount(0);
  // Der Kern hat jetzt aufgeräumt und reserviert: Ab hier ist die Schwelle überschritten.
  await page.evaluate(() => {
    (window as any).__draengt();
    (window as any).__emit("protokoll-angelegt", null);
  });
  await expect(laeufeFrage(page)).toBeVisible();
});
