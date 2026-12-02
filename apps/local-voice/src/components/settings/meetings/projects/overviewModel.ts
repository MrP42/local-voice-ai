type Dated = { started_at: number | null; created_at: number };

const PROJECT_COLORS = ["#0078d4", "#986f0b", "#498205", "#8764b8"];

/** Farbe folgt der ID, nicht der veraenderlichen Reihenfolge der Projekte. */
export function projectColor(id: string, stored?: string | null): string {
  if (stored) return stored;
  const hash = Array.from(id).reduce((sum, char) => (sum * 31 + char.charCodeAt(0)) >>> 0, 0);
  return PROJECT_COLORS[hash % PROJECT_COLORS.length];
}

const timestamp = (item: Dated) => item.started_at ?? item.created_at;
const day = (date: Date) => new Date(date.getFullYear(), date.getMonth(), date.getDate());

/** Lokale Kalendertage; weder UTC-Grenzen noch feste 24 Stunden bei Zeitumstellung. */
export function groupByDay<T extends Dated>(items: T[]): { date: Date; items: T[] }[] {
  const groups = new Map<number, { date: Date; items: T[] }>();
  for (const item of [...items].sort((a, b) => timestamp(b) - timestamp(a))) {
    const date = day(new Date(timestamp(item) * 1000));
    const key = date.getTime();
    if (!groups.has(key)) groups.set(key, { date, items: [] });
    groups.get(key)!.items.push(item);
  }
  return [...groups.values()];
}

export function relativeDay(date: Date, now = new Date()): "today" | "yesterday" | null {
  const today = day(now);
  if (day(date).getTime() === today.getTime()) return "today";
  today.setDate(today.getDate() - 1);
  if (day(date).getTime() === today.getTime()) return "yesterday";
  return null;
}
