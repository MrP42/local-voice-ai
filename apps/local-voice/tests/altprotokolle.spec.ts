import { test, expect, type Page } from "@playwright/test";
import { setup } from "./introTourMock";
import { geheZu } from "./profilmenue";

// Alte Protokolle (lva#1412): melden, was geschah, nach sieben Tagen fragen,
// nur nach ausdrücklicher Bestätigung löschen.

type Stand = {
  fertig: boolean;
  gesichert: number;
  fehler: string[];
  sicherungen: { id: string; zeit: number; bytes: number; behalten: boolean }[];
  faellig: string[];
};
const LEER: Stand = {
  fertig: true,
  gesichert: 0,
  fehler: [],
  sicherungen: [],
  faellig: [],
};
const sicherung = (id: string) => ({
  id,
  zeit: 1_798_000_000,
  bytes: 1000,
  behalten: false,
});
const FAELLIG: Stand = {
  ...LEER,
  sicherungen: [sicherung("a"), sicherung("b"), sicherung("jung")],
  faellig: ["a", "b"],
};

/** Der Kern mit diesem Stand; `__befehle` merkt sich jeden ändernden Aufruf. */
const starten = async (page: Page, stand: Stand, scheitert = false) => {
  await setup(page, { onboardingCompleted: true });
  await page.addInitScript(
    ([stand, scheitert]) => {
      const w = window as unknown as {
        __befehle: [string, unknown][];
        __TAURI_INTERNALS__: {
          invoke: (c: string, a?: Record<string, unknown>) => Promise<unknown>;
        };
      };
      let s = stand as Stand;
      w.__befehle = [];
      const echt = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
        if (cmd === "altprotokolle_stand") return s;
        if (cmd === "plugin:dialog|open") return "D:\\Ablage";
        if (!cmd.startsWith("altprotokolle_")) return echt(cmd, args);
        w.__befehle.push([cmd, args]);
        if (scheitert) throw "datei";
        const ids = (args?.ids ?? []) as string[];
        if (cmd === "altprotokolle_wiederherstellen")
          return s.sicherungen.length;
        s = {
          ...s,
          faellig: s.faellig.filter((id) => !ids.includes(id)),
          sicherungen:
            cmd === "altprotokolle_loeschen"
              ? s.sicherungen.filter((x) => !ids.includes(x.id))
              : s.sicherungen,
        };
        return null;
      };
    },
    [stand, scheitert] as const,
  );
  await page.goto("/");
};
const befehle = (page: Page) =>
  page.evaluate(
    () => (window as unknown as { __befehle: [string, unknown][] }).__befehle,
  );
const frage = (page: Page) =>
  page.getByRole("alertdialog", { name: "Alte Protokolle endgültig löschen?" });
const bestaetigung = (page: Page) =>
  page.getByRole("alertdialog", { name: "Wirklich endgültig löschen?" });

test("ohne alte Protokolle bleibt alles still", async ({ page }) => {
  await starten(page, LEER);
  await geheZu(page, "Einstellungen");
  await page.getByRole("tab", { name: "Allgemein" }).click();
  await expect(page.getByTestId("altprotokolle")).toHaveCount(0);
  await expect(frage(page)).toHaveCount(0);
  await expect(page.getByText(/alte(s|n)? Protokoll/)).toHaveCount(0);
});

test("nach dem Sichern sagt die App, was geschah", async ({ page }) => {
  await starten(page, {
    ...LEER,
    gesichert: 2,
    sicherungen: [sicherung("a"), sicherung("b")],
  });
  await expect(
    page.getByText("2 alte Protokolle konnten diktierten Text enthalten.", {
      exact: false,
    }),
  ).toBeVisible();
  await expect(frage(page)).toHaveCount(0);
});

test("bleibt Klartext liegen, warnt die App mit Grund", async ({ page }) => {
  await starten(page, { ...LEER, gesichert: 1, fehler: ["schluessel"] });
  await expect(
    page.getByText("Nicht alle alten Protokolle ließen sich sichern.", {
      exact: false,
    }),
  ).toBeVisible();
  await expect(
    page.getByText("Verschlüsseln oder Entschlüsseln", { exact: false }),
  ).toBeVisible();
});

test("gelöscht wird erst nach der zweiten Bestätigung und nur das Gefragte", async ({
  page,
}) => {
  await starten(page, FAELLIG);
  await expect(frage(page)).toContainText("2 alte Protokolle");
  await frage(page).getByRole("button", { name: "Löschen …" }).click();
  await bestaetigung(page).getByRole("button", { name: "Zurück" }).click();
  expect(await befehle(page)).toEqual([]);
  await frage(page).getByRole("button", { name: "Löschen …" }).click();
  await bestaetigung(page)
    .getByRole("button", { name: "Endgültig löschen" })
    .click();
  await expect(frage(page)).toHaveCount(0);
  await expect(bestaetigung(page)).toHaveCount(0);
  expect(await befehle(page)).toEqual([
    ["altprotokolle_loeschen", { ids: ["a", "b"] }],
  ]);
});

test("Behalten und Später löschen nichts", async ({ page }) => {
  await starten(page, FAELLIG);
  await frage(page).getByRole("button", { name: "Später entscheiden" }).click();
  await expect(frage(page)).toHaveCount(0);
  expect(await befehle(page)).toEqual([]);
  await page.reload();
  await frage(page).getByRole("button", { name: "Behalten" }).click();
  await expect(frage(page)).toHaveCount(0);
  expect(await befehle(page)).toEqual([
    ["altprotokolle_behalten", { ids: ["a", "b"] }],
  ]);
});

test("scheitert das Löschen, sagt die App es und fragt weiter", async ({
  page,
}) => {
  await starten(page, FAELLIG, true);
  await frage(page).getByRole("button", { name: "Löschen …" }).click();
  await bestaetigung(page)
    .getByRole("button", { name: "Endgültig löschen" })
    .click();
  await expect(
    page.getByText("Nicht alle Sicherungen ließen sich löschen.", {
      exact: false,
    }),
  ).toBeVisible();
  await expect(frage(page)).toBeVisible();
});

test("in den Einstellungen lassen sich Sicherungen lesen und löschen", async ({
  page,
}) => {
  await starten(page, { ...FAELLIG, faellig: [] });
  await geheZu(page, "Einstellungen");
  await page.getByRole("tab", { name: "Allgemein" }).click();
  await expect(
    page.getByText("3 alte Protokolle, verschlüsselt gesichert"),
  ).toBeVisible();
  const bereich = page.getByTestId("altprotokolle");
  await bereich
    .getByRole("button", { name: "Als Klartext speichern …" })
    .click();
  await expect(
    page.getByText("Die Sicherungen bleiben erhalten.", { exact: false }),
  ).toBeVisible();
  await bereich.getByRole("button", { name: "Löschen …" }).click();
  await bestaetigung(page)
    .getByRole("button", { name: "Endgültig löschen" })
    .click();
  await expect(bereich).toHaveCount(0);
  expect(await befehle(page)).toEqual([
    ["altprotokolle_wiederherstellen", { ziel: "D:\\Ablage" }],
    ["altprotokolle_loeschen", { ids: ["a", "b", "jung"] }],
  ]);
});
