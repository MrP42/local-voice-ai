const TAG_MS = 86_400_000;

/**
 * Kürzestes eindeutiges Datum für eine Zeile in einer Leiste: heute die
 * Uhrzeit, in den letzten sechs Tagen der Wochentag, sonst das Datum.
 */
export function kurzDatum(at: number, now: number, locale: string): string {
  const mitternacht = new Date(now);
  mitternacht.setHours(0, 0, 0, 0);
  const heute = mitternacht.getTime();
  const options: Intl.DateTimeFormatOptions =
    at >= heute
      ? { hour: "2-digit", minute: "2-digit" }
      : at >= heute - 6 * TAG_MS
        ? { weekday: "short" }
        : { day: "2-digit", month: "2-digit", year: "2-digit" };
  return new Date(at).toLocaleString(locale, options);
}
