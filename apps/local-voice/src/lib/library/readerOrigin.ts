import { useSyncExternalStore } from "react";

/**
 * Leser als Teil der Bibliothek (lva#1011, Patrick 29.11.: „wie in der iOS App
 * in die Bibliothek integriert“). Öffnet die Bibliothek ein Buch im Leser,
 * merkt sie sich hier das Buch: die Seitenleiste bleibt auf „Bibliothek“, der
 * Leser zeigt „‹ Bibliothek · Titel“ statt der Vorlesen-Seitenliste, und
 * „Zurück“ führt zur Buchseite. Wer eine Seite außerhalb des Buchs öffnet
 * oder „Vorlesen“ in der Seitenleiste wählt, verlässt diesen Modus.
 */
export interface ReaderOrigin {
  bookId: string;
  title: string;
  /** Seiten des Buchs (alle Fassungen): nur sie gelten als „im Buch“. */
  pageIds: readonly string[];
}

let current: ReaderOrigin | null = null;
const listeners = new Set<() => void>();

const notify = () => {
  for (const listener of listeners) listener();
};

export function setReaderOrigin(origin: ReaderOrigin | null): void {
  if (current === origin) return;
  current = origin;
  notify();
}

export function getReaderOrigin(): ReaderOrigin | null {
  return current;
}

/** Gehört die Seite zum Buch, aus dem der Leser geöffnet wurde? */
export function originCovers(
  origin: ReaderOrigin | null,
  pageId: string | null | undefined,
): boolean {
  return !!origin && !!pageId && origin.pageIds.includes(pageId);
}

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};

export function useReaderOrigin(): ReaderOrigin | null {
  return useSyncExternalStore(subscribe, getReaderOrigin, getReaderOrigin);
}

/**
 * Was der Leser für ein Bibliotheksbuch gerade vorliest (lva#1011): Grundlage
 * der Wiedergabeleiste in der Bibliothek, wie der Mini-Player unter iOS. Der
 * Leser (Vorlesen-Komponente, bleibt eingehängt) meldet den Stand und nimmt
 * Play/Pause über {@link toggleReaderPlayback} entgegen.
 */
export interface ReaderNowPlaying {
  bookId: string;
  title: string;
  speaking: boolean;
  /** „Satz 12 von 340“ o. Ä., vom Leser formatiert. */
  detail: string | null;
}

let nowPlaying: ReaderNowPlaying | null = null;
let readerEnded = false;
let toggle: (() => void) | null = null;
const playingListeners = new Set<() => void>();

const samePlaying = (a: ReaderNowPlaying | null, b: ReaderNowPlaying | null) =>
  a === b ||
  (!!a &&
    !!b &&
    a.bookId === b.bookId &&
    a.title === b.title &&
    a.speaking === b.speaking &&
    a.detail === b.detail);

export function publishReaderNowPlaying(
  next: ReaderNowPlaying | null,
  onToggle: (() => void) | null,
): void {
  toggle = onToggle;
  const clearEnded = next !== null && readerEnded;
  if (next !== null) readerEnded = false;
  if (samePlaying(nowPlaying, next) && !clearEnded) return;
  nowPlaying = next;
  for (const listener of playingListeners) listener();
}

export function toggleReaderPlayback(): void {
  toggle?.();
}

const subscribePlaying = (listener: () => void) => {
  playingListeners.add(listener);
  return () => {
    playingListeners.delete(listener);
  };
};
const getPlaying = () => nowPlaying;

export function useReaderNowPlaying(): ReaderNowPlaying | null {
  return useSyncExternalStore(subscribePlaying, getPlaying, getPlaying);
}

/** Erst nach der Entscheidung über das automatische Weiterlesen melden. */
export function publishReaderEnded(): void {
  readerEnded = true;
  for (const listener of playingListeners) listener();
}

const getEnded = () => readerEnded;
export function useReaderEnded(): boolean {
  return useSyncExternalStore(subscribePlaying, getEnded, getEnded);
}

/**
 * „← Bibliothek“ im Leser (lva#1011, Codex-Review #1021): die Bibliothek soll
 * die Buchseite des gelesenen Buchs zeigen, nicht die Übersicht oder ein
 * zuvor geöffnetes anderes Buch. Der Wunsch bleibt stehen, bis die
 * Bibliothek ihn abholt – auch wenn sie erst danach eingehängt wird.
 */
let pendingBook: string | null = null;
const pendingListeners = new Set<() => void>();

export function requestLibraryBook(bookId: string | null): void {
  if (pendingBook === bookId) return;
  pendingBook = bookId;
  for (const listener of pendingListeners) listener();
}

const subscribePending = (listener: () => void) => {
  pendingListeners.add(listener);
  return () => {
    pendingListeners.delete(listener);
  };
};
const getPending = () => pendingBook;

export function usePendingLibraryBook(): string | null {
  return useSyncExternalStore(subscribePending, getPending, getPending);
}
