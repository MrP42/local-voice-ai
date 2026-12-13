// Buch-Ordner im Vorlesen (lva#365, P1): ordnet die flache Seitenliste in
// Bücher (je Buch alle Seiten seiner Fassungen) und lose Texte. Reine
// Abbildung ohne React und Tauri, damit `node --experimental-strip-types
// --test` sie prüfen kann. Noch kein Datenumbau: die Zuordnung kommt aus
// `buch.json` (Haupttext und Fassungen verweisen per `page_id` auf Seiten).

export interface FolderPage {
  id: string;
}

interface TextRef {
  page_id: string;
}

export interface FolderBook {
  id: string;
  title: string;
  text?: TextRef | null;
  editions?: { lang: string; text?: TextRef | null }[] | null;
}

export interface BookFolder {
  bookId: string;
  title: string;
  /** Seiten des Buchs in der Reihenfolge der Seitenliste. */
  pageIds: string[];
}

export interface PageFolders {
  books: BookFolder[];
  /** Seiten ohne Buch, in der Reihenfolge der Seitenliste. */
  loose: string[];
}

/** Seiten-IDs eines Buchs: Haupttext und alle Fassungen, ohne Doppel. */
export const bookPageIds = (book: FolderBook): string[] => {
  const ids = [
    book.text?.page_id,
    ...(book.editions ?? []).map((e) => e.text?.page_id),
  ];
  return [...new Set(ids.filter((id): id is string => !!id))];
};

/**
 * Teilt die Seiten in Buch-Ordner und lose Texte. Bücher ohne vorhandene Seite
 * (reines Hörbuch, Seite gelöscht) erscheinen nicht. Gehört eine Seite zu
 * mehreren Büchern, gewinnt das erste in der Bibliotheksreihenfolge.
 */
export const groupPages = (
  pages: FolderPage[],
  books: FolderBook[],
): PageFolders => {
  const order = new Map(pages.map((p, i) => [p.id, i]));
  const owner = new Map<string, string>();
  for (const book of books) {
    for (const id of bookPageIds(book)) {
      if (order.has(id) && !owner.has(id)) owner.set(id, book.id);
    }
  }
  const folders: BookFolder[] = [];
  for (const book of books) {
    const pageIds = bookPageIds(book)
      .filter((id) => owner.get(id) === book.id)
      .sort((a, b) => (order.get(a) ?? 0) - (order.get(b) ?? 0));
    if (pageIds.length > 0) {
      folders.push({ bookId: book.id, title: book.title, pageIds });
    }
  }
  const loose = pages.map((p) => p.id).filter((id) => !owner.has(id));
  return { books: folders, loose };
};

/** Buch-Ordner, in dem die Seite liegt (oder `null` für einen losen Text). */
export const folderOf = (folders: PageFolders, pageId: string): string | null =>
  folders.books.find((b) => b.pageIds.includes(pageId))?.bookId ?? null;

/**
 * Auswahl in der Ordnerleiste: alle Seiten, alle Bücher, lose Texte oder ein
 * Buch. „Bücher“ (lva#435) zeigt die Seiten aller Bücher und klappt die
 * einzelnen Bücher in der Leiste auf; sonst bleiben sie verborgen.
 */
export const FOLDER_ALL = "all";
export const FOLDER_BOOKS = "books";
export const FOLDER_TEXTS = "texts";
const BOOK_PREFIX = "book:";
export const bookFolderKey = (bookId: string) => `${BOOK_PREFIX}${bookId}`;

/** Stehen die einzelnen Bücher in der Leiste (Bücher oder ein Buch gewählt)? */
export const showsBooks = (key: string): boolean =>
  key === FOLDER_BOOKS || key.startsWith(BOOK_PREFIX);

/**
 * Projekte im Vorlesen (wie in „Gespräche“): ein App-Projekt (Raum, lva#826)
 * zeigt die Seiten, die ihm zugeordnet sind; „Ohne Projekt“ die eigenen Texte
 * in keinem Projekt. Projekt-IDs kommen aus `projekteListe` (ULIDs).
 */
export const FOLDER_NO_PROJECT = "ohne-projekt";
const PROJECT_PREFIX = "projekt:";
export const projectFolderKey = (projectId: string) =>
  `${PROJECT_PREFIX}${projectId}`;
/** Projekt-ID einer Auswahl oder `null`, wenn kein Projekt gewählt ist. */
export const projectIdOf = (key: string): string | null =>
  key.startsWith(PROJECT_PREFIX) ? key.slice(PROJECT_PREFIX.length) : null;

/** Seiten je Projekt (Projekt-ID → Seiten-IDs). */
export type ProjectPages = Map<string, Set<string>>;

/**
 * Ist die gespeicherte Auswahl noch gültig? Sonst „Texte“ (FOLDER_ALL).
 * Projekte: `projectIds` = die bekannten Projekte; `null` (noch nicht
 * geladen) lässt eine Projektauswahl stehen, statt sie beim Start zu verlieren.
 * Seit lva#784 verwaltet die Bibliothek die Bücher: „Bücher“ und „Ohne Buch“
 * gibt es im Vorlesen nicht mehr, alte Auswahlen landen bei den Texten. Ein
 * Buch-Ordner bleibt gültig, solange ein Buch aus der Bibliothek offen ist.
 */
export const resolveFolder = (
  folders: PageFolders,
  key: string,
  projectIds: string[] | null = [],
): string => {
  if (key === FOLDER_NO_PROJECT) return key;
  const project = projectIdOf(key);
  if (project !== null) {
    return projectIds === null || projectIds.includes(project)
      ? key
      : FOLDER_ALL;
  }
  return folders.books.some((b) => bookFolderKey(b.bookId) === key)
    ? key
    : FOLDER_ALL;
};

/** Seiten-IDs, die die Liste für die Auswahl zeigt (Reihenfolge der Seitenliste). */
export const pagesInFolder = (
  folders: PageFolders,
  key: string,
  allIds: string[],
  projectPages: ProjectPages = new Map(),
): string[] => {
  const project = projectIdOf(key);
  if (project !== null) {
    const ids = projectPages.get(project) ?? new Set<string>();
    return allIds.filter((id) => ids.has(id));
  }
  if (key === FOLDER_NO_PROJECT) {
    const loose = new Set(folders.loose);
    const filed = new Set<string>();
    for (const ids of projectPages.values()) ids.forEach((id) => filed.add(id));
    return allIds.filter((id) => loose.has(id) && !filed.has(id));
  }
  // lva#784: Buchseiten erscheinen nur im Ordner ihres Buchs (geöffnet aus
  // der Bibliothek), sonst zeigt Vorlesen die eigenen Texte.
  const book = folders.books.find((b) => bookFolderKey(b.bookId) === key);
  if (book) return book.pageIds;
  const loose = new Set(folders.loose);
  return allIds.filter((id) => loose.has(id));
};

/** Sprache je Seite aus den Fassungen der Bücher („de“, „en“ …). */
export const pageLanguages = (books: FolderBook[]): Map<string, string> => {
  const out = new Map<string, string>();
  for (const book of books) {
    for (const e of book.editions ?? []) {
      const id = e.text?.page_id;
      if (id && !out.has(id)) out.set(id, e.lang);
    }
  }
  return out;
};

/**
 * Ordner, in den die Auswahl der offenen Seite folgen muss, oder `null`.
 * Nur auf der Grundlage abgeschlossener Bücherdaten aufrufen: mit veralteten
 * Büchern landet eine neue Buchseite sonst unter „Ohne Buch“.
 */
export function followFolder(
  folders: PageFolders,
  visibleIds: string[],
  allIds: string[],
  activePage: string,
): string | null {
  if (!activePage || !allIds.includes(activePage)) return null;
  if (visibleIds.includes(activePage)) return null;
  const owner = folderOf(folders, activePage);
  return owner ? bookFolderKey(owner) : FOLDER_ALL;
}

/** Seiten, deren Titel oder Vorschau den Suchtext enthält (ohne Groß/klein). */
export const searchPages = (
  pages: { id: string; title: string; preview?: string | null }[],
  query: string,
): string[] => {
  const q = query.trim().toLocaleLowerCase();
  if (q === "") return pages.map((p) => p.id);
  return pages
    .filter(
      (p) =>
        p.title.toLocaleLowerCase().includes(q) ||
        (p.preview ?? "").toLocaleLowerCase().includes(q),
    )
    .map((p) => p.id);
};

/** Die zuletzt bearbeiteten Seiten (neueste zuerst), höchstens `limit`. */
export const recentPages = (
  pages: { id: string; modified_ms?: number | null }[],
  limit = 5,
): string[] =>
  pages
    .filter((p) => (p.modified_ms ?? 0) > 0)
    .sort((a, b) => (b.modified_ms ?? 0) - (a.modified_ms ?? 0))
    .slice(0, limit)
    .map((p) => p.id);
