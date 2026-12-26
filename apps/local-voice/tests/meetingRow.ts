import type { Locator, Page } from "@playwright/test";

/**
 * Zeile einer Besprechung in der Übersicht/Liste (`meeting-row`). Seit Y6
 * (lva#1028) steht der Titel zusätzlich unter „Zuletzt“ in der Modulleiste
 * (`recent-meeting-row`) und seit lva#1211 unter dem Projekt: ein bloßes
 * `getByText(titel)` trifft deshalb mehrere Elemente (lva#1259).
 */
export const meetingRow = (page: Page, title: string): Locator =>
  page
    .getByTestId("meeting-row")
    .filter({ has: page.getByText(title, { exact: true }) })
    .first();

/** Alle Listenzeilen, deren Text den Titel enthält (für Sichtbarkeit und Anzahl
 *  in der Liste; die Leiste „Zuletzt“ zählt nicht mit). */
export const meetingRows = (page: Page, title: string): Locator =>
  page.getByTestId("meeting-row").filter({ hasText: title });
