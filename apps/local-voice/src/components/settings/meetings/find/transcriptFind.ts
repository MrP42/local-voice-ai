/**
 * lva#1030 (Y8): Suche im Transkript einer geöffneten Aufnahme (Strg+F).
 *
 * Gesucht wird nur im gesprochenen Text der Zeilen (keine Zeitmarken, keine Sprecher),
 * gefaltet wie die Suche im Buch (`lib/reader/bookSearch`): klein, ohne Diakritika
 * („fuhrungskrafte“ findet „Führungskräfte“), ß → ss usw. Der Suchstrom entsteht aus
 * den Daten (eine Zeile = ein Block), nicht aus dem DOM, einmal je Transkript; jede
 * Anfrage ist danach nur noch ein `indexOf` über einen String. Ein Treffer bleibt in
 * seiner Zeile: eine Wortfolge über das Zeilenende hinweg zählt nicht.
 */
import {
  buildSearchIndex,
  foldText,
  MIN_QUERY,
  type SearchIndex,
} from "../../../../lib/reader/bookSearch.ts";
import type { ReaderBlock } from "../../../../lib/reader/readerDoc.ts";

const IS_MAC =
  typeof navigator !== "undefined" &&
  /Mac|iPhone|iPad/.test(navigator.platform);

/** Tastenkürzel der Suche für `aria-keyshortcuts`. */
export const FIND_KEY_ARIA = IS_MAC ? "Meta+F" : "Control+F";

/** Ist die Plattform ein Mac (Tastenhinweis „⌘F“ statt „Strg+F“)? */
export const FIND_KEY_MAC = IS_MAC;

/** Offener, sichtbarer modaler Dialog? Dann gehören ihm alle Tasten. */
export const modalOpen = (): boolean =>
  Array.from(document.querySelectorAll('[aria-modal="true"]')).some(
    (modal) => modal.getClientRects().length > 0,
  );

/** Sichtbares Popover, Menü oder Liste (ohne das schwebende Fragen-Feld, das Esc nur im Feld hat). */
const overlayOpen = (): boolean =>
  Array.from(
    document.querySelectorAll(
      '[role="dialog"]:not([data-testid="ask-float"]), [role="menu"], [role="listbox"]',
    ),
  ).some((el) => el.getClientRects().length > 0);

const overlayEsc = new WeakSet<Event>();

/**
 * lva#1061: Aufnahmephase am Dokument. Hält fest, ob beim Eintreffen von Esc ein Popover,
 * Menü, eine Liste oder ein Modal offen war, bevor deren eigener Handler es schließt (React
 * entfernt es sonst noch zwischen zwei Listenern). Gilt für Suchzeile und Dokument-Handler.
 */
export const markEscapeOwnership = (event: KeyboardEvent): void => {
  if (event.key === "Escape" && (overlayOpen() || modalOpen()))
    overlayEsc.add(event);
};

/** Gehört dieses Esc einem offenen Popover, Menü, einer Liste oder einem Modal? */
export const escapeOwnedByOverlay = (event: Event): boolean =>
  overlayEsc.has(event);

const isFindCombo = (event: KeyboardEvent): boolean => {
  if (event.defaultPrevented) return false;
  if (event.isComposing || event.keyCode === 229) return false;
  if (event.shiftKey || event.altKey) return false;
  if (!(IS_MAC ? event.metaKey : event.ctrlKey)) return false;
  if (IS_MAC ? event.ctrlKey : event.metaKey) return false;
  if (event.key.toLowerCase() !== "f") return false;
  return !modalOpen();
};

/**
 * Ist das ein Druck auf Strg+F (macOS ⌘F)? Wie `isAskKey`: nicht mit Umschalt oder Alt,
 * nicht beim Halten (Wiederholung), nicht mitten in einer IME-Eingabe (auch `keyCode`
 * 229), nicht wenn jemand die Taste schon verbraucht hat, und nie, solange ein
 * sichtbarer modaler Dialog offen ist, egal wo der Fokus liegt.
 */
export const isFindKey = (event: KeyboardEvent): boolean =>
  !event.repeat && isFindCombo(event);

/**
 * lva#1061: Wiederholung von Strg+F (Taste gehalten). Sie öffnet nichts noch einmal, muss
 * aber verbraucht werden, sonst reagiert bei gehaltener Kombination die Suche des Browsers.
 */
export const isFindKeyRepeat = (event: KeyboardEvent): boolean =>
  event.repeat && isFindCombo(event);

/** Eine Zeile des Transkripts, wie die Suche sie braucht. */
export interface FindLine {
  segment_index: number;
  text: string;
}

/** Ein Treffer: Zeile, Offsets im Text der Zeile (UTF-16) und laufende Nummer. */
export interface FindHit {
  segment: number;
  start: number;
  end: number;
  ordinal: number;
}

export interface FindResult {
  hits: FindHit[];
  /** Treffer je Zeile (`segment_index`), in Reihenfolge. */
  byLine: Map<number, FindHit[]>;
  /** Wurde gesucht (Anfrage lang genug)? */
  searched: boolean;
}

export const EMPTY_FIND: FindResult = {
  hits: [],
  byLine: new Map(),
  searched: false,
};

export interface FindIndex {
  search: SearchIndex;
  /** Je Block (= Zeile) ihr `segment_index`. */
  lines: number[];
}

/** Den Suchstrom aus den Zeilen bauen (einmal je Transkript). */
export function buildFindIndex(lines: readonly FindLine[]): FindIndex {
  const blocks: ReaderBlock[] = lines.map((line) => ({
    kind: "paragraph",
    continues: false,
    marked: false,
    runs: [{ text: line.text, start: 0, end: line.text.length }],
    start: 0,
    end: line.text.length,
  }));
  return {
    search: buildSearchIndex(blocks),
    lines: lines.map((line) => line.segment_index),
  };
}

const TRAILING = /^[\udc00-\udfff]$|^\p{M}$/u;

/** Alle Treffer der Anfrage, in Reihenfolge des Transkripts. */
export function findInTranscript(index: FindIndex, query: string): FindResult {
  const needle = foldText(query);
  if (needle.length < MIN_QUERY) return EMPTY_FIND;
  const { folded, shownAt, shown, start, end, block } = index.search;
  const hits: FindHit[] = [];
  const byLine = new Map<number, FindHit[]>();
  for (
    let at = folded.indexOf(needle);
    at !== -1;
    at = folded.indexOf(needle, at + needle.length)
  ) {
    const s0 = shownAt[at];
    let s1 = shownAt[at + needle.length - 1] + 1;
    // Ersatzpaare (Emoji) und Kombinationszeichen hinter dem Grundzeichen mitnehmen.
    while (s1 < shown.length && TRAILING.test(shown[s1])) s1++;
    const b = block[s0];
    if (block[s1 - 1] !== b) continue;
    const segment = index.lines[b];
    const hit: FindHit = {
      segment,
      start: start[s0],
      end: end[s1 - 1],
      ordinal: hits.length,
    };
    hits.push(hit);
    const list = byLine.get(segment);
    if (list) list.push(hit);
    else byLine.set(segment, [hit]);
  }
  return { hits, byLine, searched: true };
}

export interface FindState {
  /** Anfrage, nach der markiert ist. */
  query: string;
  result: FindResult;
  /** Laufende Nummer des aktuellen Treffers, -1 ohne Treffer. */
  current: number;
  /** Erhöht sich, wenn der aktuelle Treffer in den Blick rollen soll. */
  reveal: number;
}

/**
 * Zustand der Treffer außerhalb von React (wie `playback.ts`): jede Zeile liest nur ihre
 * eigenen Treffer (`hitsOf`, `currentIn`) und zeichnet nur neu, wenn sich die ändern.
 * Ein Sprung oder eine neue Anfrage zeichnet so nicht tausende Zeilen neu.
 */
export function createFindStore() {
  let index: FindIndex | null = null;
  let state: FindState = {
    query: "",
    result: EMPTY_FIND,
    current: -1,
    reveal: 0,
  };
  const listeners = new Set<() => void>();
  const emit = (next: FindState) => {
    state = next;
    for (const listener of listeners) listener();
  };
  const compute = (query: string) =>
    index ? findInTranscript(index, query) : EMPTY_FIND;
  return {
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    get: () => state,
    /** Neuer Suchstrom (Transkript geändert) bzw. `null`: Suche zu, keine Markierung. */
    setIndex(next: FindIndex | null) {
      if (next === index) return;
      const opening = index === null && next !== null;
      index = next;
      const result = compute(state.query);
      const total = result.hits.length;
      emit({
        ...state,
        result,
        current: total ? Math.min(Math.max(state.current, 0), total - 1) : -1,
        reveal: opening ? state.reveal + 1 : state.reveal,
      });
    },
    /** Nach dieser Anfrage markieren; der erste Treffer wird der aktuelle. */
    search(query: string) {
      if (query === state.query) return;
      const result = compute(query);
      emit({
        query,
        result,
        current: result.hits.length ? 0 : -1,
        reveal: state.reveal + 1,
      });
    },
    /** Zum nächsten (1) bzw. vorigen (-1) Treffer, umlaufend. */
    step(delta: 1 | -1) {
      const total = state.result.hits.length;
      if (!total) return;
      emit({
        ...state,
        current: (Math.max(state.current, 0) + delta + total) % total,
        reveal: state.reveal + 1,
      });
    },
    /** Den aktuellen Treffer wieder in den Blick rollen. */
    reveal() {
      emit({ ...state, reveal: state.reveal + 1 });
    },
    hitsOf: (segment: number) => state.result.byLine.get(segment),
    currentIn(segment: number) {
      const hit = state.result.hits[state.current];
      return hit && hit.segment === segment ? state.current : -1;
    },
  };
}

export type FindStore = ReturnType<typeof createFindStore>;
