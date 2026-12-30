import {
  commands,
  type LibraryBook,
  type PurgeChoice,
  type TrashEntry,
} from "@/bindings";
import { pendingJobs } from "./books";
import { audioKeysOf, editionsOf } from "./editions";
import {
  flushProgress,
  removeProgress,
  textProgressKey,
} from "./progress";

/**
 * Entfernen (Codex-Abnahme lva#221): zwei klar getrennte Wege.
 * - **Papierkorb:** Der Kern verschiebt den Buchordner (Eintrag, Cover,
 *   Hörbuch-Kopie) nach `library/.papierkorb`. Wiederherstellbar über den
 *   Papierkorb der Bibliothek, bis die Person ihn dort endgültig löscht
 *   (nichts läuft von selbst ab, lva#1312). Seit den Buch-Ordnern (lva#365
 *   P2b-2) gehen Text und Sprachfassungen im Buch-Ordner mit und kommen beim
 *   Wiederherstellen zurück; endgültiges Löschen trägt sie aus dem Vorlesen aus.
 * - **Endgültig:** sofort und ohne Rückweg, samt Text bzw. Transkript im
 *   Vorlesen, laufenden Aufträgen und Lesestellen.
 * Die Originaldateien auf dem Rechner berührt keiner der Wege.
 */

/** Wie lange der Hinweis mit „Rückgängig“ steht. */
export const UNDO_MS = 12_000;

export type RemoveScope = "trash" | "delete";

/** Legt die Bücher in den Papierkorb. Liefert je Buch die Kennung des Ordners, der
 * dorthin ging; an sie bindet sofortiges endgültiges Löschen (lva#1312). */
export async function trashBooks(books: LibraryBook[]): Promise<PurgeChoice[]> {
  const r = await commands.libraryTrash(books.map((b) => b.id));
  if (r.status !== "ok") throw new Error(r.error);
  return r.data;
}

/** Lässt der Datenträger der Bibliothek endgültiges Löschen zu? (lva#1312) */
export async function purgeSupported(): Promise<boolean> {
  const r = await commands.libraryPurgeSupported();
  return r.status === "ok" ? r.data : false;
}

/** Holt die Bücher zurück. `back`: die Kennungen, die wirklich zurückkamen
 * (übersprungene fehlen, lva#1313); `rescued`: die Orte, an die ein Ordner ohne
 * Buchdaten gerettet wurde, der im Weg lag (lva#1274 B1a). */
export async function restoreBooks(
  books: LibraryBook[],
): Promise<{ back: string[]; rescued: string[] }> {
  const r = await commands.libraryRestore(books.map((b) => b.id));
  if (r.status !== "ok") throw new Error(r.error);
  return { back: r.data.books.map((b) => b.id), rescued: r.data.rescued };
}

export async function listTrash(): Promise<TrashEntry[]> {
  const r = await commands.libraryTrashList();
  return r.status === "ok" ? r.data : [];
}

/** Belegter Platz der Bücher in Bytes (unbekannt: 0). */
export async function sizesOf(books: LibraryBook[]): Promise<number> {
  if (!books.length) return 0;
  const r = await commands.librarySizes(books.map((b) => b.id));
  return r.status === "ok" ? r.data.reduce((a, b) => a + b, 0) : 0;
}

/**
 * Endgültig löschen, was schon im Papierkorb liegt: Ordner, Aufträge,
 * Hörstelle sowie Text bzw. Transkript im Vorlesen samt Lesestelle. Jede Wahl
 * ist an die Ordnerkennung gebunden, die die Person gesehen hat (`picks`); ein
 * anderer Ordner unter demselben Namen wird nie gelöscht (lva#1312).
 *
 * Die Seiten trägt das Backend mit der bestätigten Löschung aus. Hier wird nur
 * für die Bücher aufgeräumt, deren Löschung das Backend als abgeschlossen meldet,
 * und nie eine Seite nach Kennung gelöscht: Sie könnte inzwischen zu einem
 * anderen Buch gehören (lva#1312 A3). Liefert die gelöschten Kennungen.
 */
export async function purgeBooks(
  books: LibraryBook[],
  picks: PurgeChoice[],
): Promise<string[]> {
  const folder = new Map(picks.map((p) => [p.id, p.folder]));
  const deleted: string[] = [];
  let failure: string | null = null;
  // Einzeln: scheitert ein Buch, wird für die schon gelöschten trotzdem aufgeräumt.
  for (const book of books) {
    const r = await commands.libraryPurge([
      { id: book.id, folder: folder.get(book.id) ?? null },
    ]);
    // Bleibt das Buch im Papierkorb, bleibt auch sein Text.
    if (r.status !== "ok") {
      failure = r.error;
      break;
    }
    if (!r.data.includes(book.id)) continue;
    deleted.push(book.id);
    for (const job of pendingJobs(book)) await commands.meetingsDelete(job);
    for (const key of audioKeysOf(book)) removeProgress(key);
    for (const e of editionsOf(book))
      if (e.text) removeProgress(textProgressKey(e.text.page_id));
    if (book.text) removeProgress(textProgressKey(book.text.page_id));
  }
  await flushProgress();
  if (failure !== null) throw new Error(failure);
  return deleted;
}

/** Sofort endgültig löschen (aus der Bibliothek heraus). */
export async function deleteBooks(books: LibraryBook[]): Promise<string[]> {
  return purgeBooks(books, await trashBooks(books));
}

export function formatBytes(bytes: number, locale = "de"): string {
  const mb = bytes / (1024 * 1024);
  if (mb < 1) return `${Math.max(1, Math.round(bytes / 1024)).toLocaleString(locale)} KB`;
  if (mb >= 1024)
    return `${(mb / 1024).toLocaleString(locale, { maximumFractionDigits: 1 })} GB`;
  return `${mb.toLocaleString(locale, { maximumFractionDigits: mb < 10 ? 1 : 0 })} MB`;
}
