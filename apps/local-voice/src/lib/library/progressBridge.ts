/**
 * Lesen ↔ Hören über Geräte (lva#1209). Das iPhone kennt nur den Hörstand,
 * der PC liest den Text. Ändert sich einer der beiden Stände eines Buchs mit
 * Satz-Zeitleiste (lva#1208), schreibt dieser Abgleich den anderen an die
 * passende Satzstelle. So startet das iPhone dort, wo am PC gelesen wurde,
 * und „Weiterlesen“ am PC dort, wo am iPhone gehört wurde.
 */
import { commands, type LibraryBook } from "@/bindings";
import { audioKeyOf, editionsOf, textKeyOf } from "./editions";
import {
  CHANGED_EVENT,
  HYDRATED_EVENT,
  loadProgress,
  saveProgress,
  setLocal,
} from "./progress";
import { bridgeProgress, timelinePoints, type Point } from "./timelineSync";

const DEBOUNCE_MS = 1500;

interface Pair {
  bookId: string;
  editionId: string;
  pageId: string;
  textKey: string;
  audioKey: string;
}

/** Fassungen mit Text und Hörbuch: nur dort gibt es etwas abzugleichen. */
export function pairsOf(books: LibraryBook[]): Pair[] {
  const out: Pair[] = [];
  for (const book of books)
    for (const e of editionsOf(book)) {
      const textKey = textKeyOf(e);
      if (!e.text || !e.audio || !textKey) continue;
      out.push({
        bookId: book.id,
        editionId: e.id,
        pageId: e.text.page_id,
        textKey,
        audioKey: audioKeyOf(book, e),
      });
    }
  return out;
}

async function pointsOf(p: Pair): Promise<Point[]> {
  try {
    const r = await commands.libraryTimeline(p.bookId, p.editionId);
    if (r.status !== "ok") return [];
    // Die Grenzen prüft das Backend gegen die Seite; hier nur die Form.
    return timelinePoints(r.data, p.pageId, Number.MAX_SAFE_INTEGER);
  } catch {
    return [];
  }
}

/** Einmal abgleichen: nur Paare, deren Schlüssel sich geändert haben (`null` = alle). */
export async function bridgeOnce(changed: Set<string> | null): Promise<number> {
  let books: LibraryBook[];
  try {
    const r = await commands.libraryList();
    if (r.status !== "ok" || !Array.isArray(r.data)) return 0;
    books = r.data;
  } catch {
    return 0;
  }
  let written = 0;
  for (const p of pairsOf(books)) {
    if (changed && !changed.has(p.textKey) && !changed.has(p.audioKey))
      continue;
    const text = loadProgress(p.textKey);
    const audio = loadProgress(p.audioKey);
    if (!text) continue;
    const points = await pointsOf(p);
    const step = bridgeProgress(text, audio, points);
    if (!step) continue;
    const key = step.target === "audio" ? p.audioKey : p.textKey;
    const base = step.target === "audio" ? audio : text;
    saveProgress(key, {
      offset: step.offset,
      length: base?.length ?? 0,
      heard: base?.heard ?? [],
      read: base?.read ?? [],
      finished: base?.finished,
      unit: step.target === "audio" ? "ms" : "chars",
      updated: step.updated,
    });
    // „Weiterlesen“ im Reader liest die gemerkte Stelle, nicht den
    // Fortschritt: sie mitsetzen (ohne Textanker, siehe loadResumePoint).
    if (step.target === "text")
      setLocal(
        `tts.resume.${p.textKey.slice("text:".length)}`,
        JSON.stringify({ offset: step.offset, anchor: "" }),
      );
    written += 1;
  }
  return written;
}

let started = false;

/** Einmal beim Start: lauscht auf geänderte und übernommene Fortschritte. */
export function startProgressBridge(): void {
  if (started) return;
  started = true;
  let pending: Set<string> | null = new Set();
  let timer: number | undefined;
  /** Eigene Schreibvorgänge lösen keinen neuen Lauf aus. */
  let running = false;
  const schedule = (key: string | null) => {
    if (running) return;
    if (key == null) pending = null;
    else pending?.add(key);
    window.clearTimeout(timer);
    timer = window.setTimeout(() => {
      const keys = pending;
      pending = new Set();
      running = true;
      void bridgeOnce(keys)
        .catch(() => 0)
        .finally(() => {
          running = false;
        });
    }, DEBOUNCE_MS);
  };
  window.addEventListener(CHANGED_EVENT, (e) => {
    const key = (e as CustomEvent<{ key?: string }>).detail?.key;
    // Nur Lese- und Hörstände; Lesezeichen u. Ä. lösen keinen Lauf aus.
    if (
      typeof key === "string" &&
      (key.startsWith("text:") || key.startsWith("audio:"))
    )
      schedule(key);
  });
  window.addEventListener(HYDRATED_EVENT, () => schedule(null));
  // Einmal nach dem Start: auch ohne neue Meldung den Stand angleichen.
  schedule(null);
}
