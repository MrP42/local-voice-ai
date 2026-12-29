import type { Locator, Page } from "@playwright/test";

/**
 * Zeilen der Übersicht/Liste (`meeting-row`) mit genau diesem Titel. Seit Y6
 * (lva#1028) steht der Titel zusätzlich unter „Zuletzt“ in der Modulleiste
 * (`recent-meeting-row`) und seit lva#1211 unter dem Projekt: ein bloßes
 * `getByText(titel)` trifft deshalb mehrere Elemente (lva#1259).
 *
 * Verglichen wird nur die Titelzeile, nicht Dateiname oder Suchausschnitt.
 * Bewusst ohne `.first()`: steht eine Besprechung doppelt in der Liste, werden
 * Klick und Sichtbarkeitsprüfung rot.
 */
export const meetingRow = (page: Page, title: string): Locator =>
  page.getByTestId("meeting-row").filter({
    has: page
      .locator("p.font-medium")
      .and(page.getByText(title, { exact: true })),
  });
