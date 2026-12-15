// Satz-Zeitleiste (lva#1208) als Ebene für die Abbildung Text ↔ Hörzeit
// (lva#1209). Rein, ohne Tauri: in node --test prüfbar.

export interface TimelineRow {
  start_ms: number;
  end_ms: number;
  text_start: number;
  text_end: number;
}

export interface TimelineLike {
  page_id: string;
  entries: TimelineRow[];
}

export interface Point {
  chars: number;
  ms: number;
}

/**
 * Stützpunkte aus der Zeitleiste, nur wenn sie zur angezeigten Seite gehört
 * und deren Länge nicht überschreitet. Je Satz Anfang und Ende, monoton.
 */
export function timelinePoints(
  timeline: TimelineLike | null | undefined,
  pageId: string | null | undefined,
  textLength: number,
): Point[] {
  if (!timeline || !pageId || timeline.page_id !== pageId) return [];
  const out: Point[] = [];
  for (const e of timeline.entries) {
    if (
      !(e.end_ms > e.start_ms) ||
      !(e.text_end > e.text_start) ||
      e.text_end > textLength
    )
      return [];
    const prev = out[out.length - 1];
    if (prev && (e.text_start < prev.chars || e.start_ms < prev.ms)) return [];
    out.push({ chars: e.text_start, ms: e.start_ms });
    out.push({ chars: e.text_end, ms: e.end_ms });
  }
  return out;
}

/** Liegt `ms` in einem Satz der Zeitleiste (Stelle sicher statt geschätzt)? */
export function coveredBy(points: Point[], ms: number): boolean {
  for (let i = 0; i + 1 < points.length; i += 2)
    if (ms >= points[i].ms && ms < points[i + 1].ms) return true;
  return false;
}

/** Zeichenstelle → Hörzeit, nur innerhalb eines Satzes der Zeitleiste. */
export function charsToMsExact(points: Point[], chars: number): number | null {
  for (let i = 0; i + 1 < points.length; i += 2) {
    const a = points[i];
    const b = points[i + 1];
    if (chars >= a.chars && chars < b.chars)
      return Math.round(
        a.ms + ((chars - a.chars) / (b.chars - a.chars)) * (b.ms - a.ms),
      );
  }
  return null;
}

/** Hörzeit → Zeichenstelle, nur innerhalb eines Satzes der Zeitleiste. */
export function msToCharsExact(points: Point[], ms: number): number | null {
  for (let i = 0; i + 1 < points.length; i += 2) {
    const a = points[i];
    const b = points[i + 1];
    if (ms >= a.ms && ms < b.ms)
      return Math.round(
        a.chars + ((ms - a.ms) / (b.ms - a.ms)) * (b.chars - a.chars),
      );
  }
  return null;
}

/** Ausschnitt eines Fortschrittsdatensatzes, den der Abgleich braucht. */
export interface StandLike {
  offset: number;
  updated: number;
  unit?: "chars" | "ms";
  /** Gesetzt, wenn die Stelle in normalisierten Zeichen zählt (iPhone). */
  source_hash?: string;
}

/** Mindestabstand, damit nicht zwei fast gleichzeitige Stände pendeln. */
export const BRIDGE_SLACK_MS = 1000;

/**
 * Wechsel zwischen Lesen und Hören über Geräte (lva#1209): ist der Lesestand
 * jünger als der Hörstand, wird der Hörstand an die passende Satzzeit gesetzt
 * und umgekehrt. Das iPhone liest und schreibt dann wie bisher nur den
 * Hörstand. Nur innerhalb eines Satzes der Zeitleiste; das Ergebnis trägt den
 * Zeitstempel der Quelle, damit es nie als jüngerer Stand zurückwirkt.
 */
export function bridgeProgress(
  text: StandLike | null,
  audio: StandLike | null,
  points: Point[],
): { target: "text" | "audio"; offset: number; updated: number } | null {
  if (!points.length || !text) return null;
  // Lesestand in iPhone-Koordinaten: andere Zeichen als die Zeitleiste.
  if (text.source_hash || (text.unit ?? "chars") !== "chars") return null;
  if (audio && (audio.unit ?? "chars") !== "ms") return null;
  const audioAt = audio?.updated ?? 0;
  if (text.updated > audioAt + BRIDGE_SLACK_MS) {
    const ms = charsToMsExact(points, text.offset);
    if (ms == null || (audio && Math.abs(audio.offset - ms) < 1000))
      return null;
    return { target: "audio", offset: ms, updated: text.updated };
  }
  if (audio && audio.updated > text.updated + BRIDGE_SLACK_MS) {
    const chars = msToCharsExact(points, audio.offset);
    if (chars == null || Math.abs(text.offset - chars) < 20) return null;
    return { target: "text", offset: chars, updated: audio.updated };
  }
  return null;
}
