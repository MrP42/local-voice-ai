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
