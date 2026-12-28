import { commands, type LibraryBook, type TrashEntry } from "@/bindings";
import { pendingJobs } from "./books";
import { audioKeysOf, editionsOf } from "./editions";
import {
  KORREKTUR_FRIST_MS,
  appAblage,
  beiBuchAenderung,
  loescheSeite,
} from "@/lib/reader/korrekturAblageApp";
import {
  flushProgress,
  removeProgress,
  textProgressKey,
} from "./progress";

/**
 * Entfernen (Codex-Abnahme lva#221): zwei klar getrennte Wege.
 * - **Papierkorb:** Der Kern verschiebt den Buchordner (Eintrag, Cover,
 *   Hörbuch-Kopie) nach `library/.papierkorb`. Wiederherstellbar über den
 *   Papierkorb der Bibliothek, 30 Tage lang. Seit den Buch-Ordnern (lva#365
 *   P2b-2) gehen Text und Sprachfassungen im Buch-Ordner mit und kommen beim
 *   Wiederherstellen zurück; endgültiges Löschen trägt sie aus dem Vorlesen aus.
 * - **Endgültig:** sofort und ohne Rückweg, samt Text bzw. Transkript im
 *   Vorlesen, laufenden Aufträgen und Lesestellen.
 * Die Originaldateien auf dem Rechner berührt keiner der Wege.
 */

/** Wie lange der Hinweis mit „Rückgängig“ steht. */
export const UNDO_MS = 12_000;

export type RemoveScope = "trash" | "delete";

/** Alle Textseiten der Bücher, auch die der Nebenfassungen. */
const seitenDer = (books: LibraryBook[]) =>
  new Set(
    books.flatMap((b) => [
      b.text?.page_id,
      ...editionsOf(b).map((e) => e.text?.page_id),
    ]),
  );

async function inDenPapierkorb(books: LibraryBook[]): Promise<void> {
  const r = await commands.libraryTrash(books.map((b) => b.id));
  if (r.status !== "ok") throw new Error(r.error);
}

export async function trashBooks(books: LibraryBook[]): Promise<void> {
  // Erst schreiben: im Papierkorb ist eine Seite nicht mehr beschreibbar. Was
  // nicht durchgeht, bleibt als verwaist sichtbar (lva#1256).
  const seiten = seitenDer(books);
  await appAblage.schreibe((k) => seiten.has(k.seite), KORREKTUR_FRIST_MS);
  await beiBuchAenderung(() => inDenPapierkorb(books));
}

export async function restoreBooks(books: LibraryBook[]): Promise<void> {
  const r = await commands.libraryRestore(books.map((b) => b.id));
  if (r.status !== "ok") throw new Error(r.error);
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
 * Hörstelle sowie Text bzw. Transkript im Vorlesen samt Lesestelle.
 */
export async function purgeBooks(books: LibraryBook[]): Promise<void> {
  await beiBuchAenderung(() => endgueltig(books));
}

async function endgueltig(books: LibraryBook[]): Promise<void> {
  const r = await commands.libraryPurge(books.map((b) => b.id));
  // Bleibt das Buch im Papierkorb, bleibt auch sein Text.
  if (r.status !== "ok") throw new Error(r.error);
  for (const book of books) {
    for (const job of pendingJobs(book)) await commands.meetingsDelete(job);
    for (const key of audioKeysOf(book)) removeProgress(key);
    for (const e of editionsOf(book))
      if (e.text) removeProgress(textProgressKey(e.text.page_id));
    if (book.text) {
      removeProgress(textProgressKey(book.text.page_id));
      await loescheSeite(book.text.page_id);
    }
  }
  await flushProgress();
}

/** Sofort endgültig löschen (aus der Bibliothek heraus). */
export async function deleteBooks(books: LibraryBook[]): Promise<void> {
  // Eine Sicherung über beide Schritte: dazwischen wird nichts geschrieben.
  await beiBuchAenderung(async () => {
    await inDenPapierkorb(books);
    await endgueltig(books);
  });
}

/** Was länger als 30 Tage im Papierkorb liegt, wegräumen. */
export async function purgeStaleTrash(): Promise<void> {
  await beiBuchAenderung(() => commands.libraryPurge(null));
}

export function formatBytes(bytes: number, locale = "de"): string {
  const mb = bytes / (1024 * 1024);
  if (mb < 1) return `${Math.max(1, Math.round(bytes / 1024)).toLocaleString(locale)} KB`;
  if (mb >= 1024)
    return `${(mb / 1024).toLocaleString(locale, { maximumFractionDigits: 1 })} GB`;
  return `${mb.toLocaleString(locale, { maximumFractionDigits: mb < 10 ? 1 : 0 })} MB`;
}
