/** Zeitstempel, aus dem JavaScript ein Datum bilden kann (sonst wirft toISOString). */
export const gueltigeZeit = (ms: number | null | undefined): ms is number =>
  !!ms && ms > 0 && !Number.isNaN(new Date(ms).getTime());

/**
 * Kürzestes eindeutiges Datum für eine Zeile in einer Leiste: heute die
 * Uhrzeit, in den letzten sechs Tagen der Wochentag, sonst das Datum.
 */
export function kurzDatum(at: number, now: number, locale: string): string {
  const mitternacht = new Date(now);
  mitternacht.setHours(0, 0, 0, 0);
  const heute = mitternacht.getTime();
  // Kalendertage statt 24-Stunden-Schritte: stimmt auch bei Zeitumstellung.
  const wochenGrenze = new Date(heute);
  wochenGrenze.setDate(wochenGrenze.getDate() - 6);
  const options: Intl.DateTimeFormatOptions =
    at >= heute
      ? { hour: "2-digit", minute: "2-digit" }
      : at >= wochenGrenze.getTime()
        ? { weekday: "short" }
        : { day: "2-digit", month: "2-digit", year: "2-digit" };
  return new Date(at).toLocaleString(locale, options);
}
