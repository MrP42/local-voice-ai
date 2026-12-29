import {
  commands,
  type LibraryBook,
  type MergePreview,
  type MergeRequest,
} from "@/bindings";
import type { SplitGroup } from "./audioGroups";
import { assetUrl, pendingJobs, totalDuration, tracksOf } from "./books";
import { flushProgress, loadProgress, recordPosition } from "./progress";
import { primaryAudioKey } from "./editions";
import { mergedPosition, type MergeEntry } from "./position";
import { probeDuration } from "./probe";
import { findWork, ImportError } from "./importFile";
import { analyzeName } from "./audioGroups";
import { cleanTitle, guessFromFileName } from "./names.ts";
import i18n from "@/i18n";

/** Fehlercode des Kerns, solange das Zusammenführen gesperrt ist (lva#1297). */
export const MERGE_DISABLED = "library_merge_disabled";

/** Feste Fehlercodes des Kopierwegs (lva#1297); die Oberfläche übersetzt sie. */
const MERGE_CODES = [
  "library_merge_disabled",
  "library_merge_changed",
  "library_merge_busy",
  "library_merge_source",
  "library_merge_write",
] as const;
/**
 * Übergangsweise gesperrt, bis das Zusammenführen keine Dateien mehr verlieren
 * kann (lva#1297). Nur der Dev-Server der Oberflächentests kann die Sperre für
 * die Abläufe dahinter aufheben; der Kern lehnt in jedem Fall ab.
 */
export function mergeLocked(): boolean {
  const unlocked =
    import.meta.env?.DEV === true &&
    (globalThis as { __lvaMergeUnlocked?: boolean }).__lvaMergeUnlocked ===
      true;
  return !unlocked;
}

/** Wirft vor jeder Änderung, solange das Zusammenführen gesperrt ist. */
export function assertMergeAllowed(): void {
  if (mergeLocked()) throw new ImportError(i18n.t("library.merge.disabled"));
}

/** Meldung eines Kernfehlers; der Sperrcode wird übersetzt. */
export const mergeErrorText = (error: string): string =>
  (MERGE_CODES as readonly string[]).includes(error)
    ? i18n.t(`library.merge.code.${error.replace("library_merge_", "")}`)
    : error;

/**
 * Zusammenführen (lva#204): einzeln importierte Teile eines Hörbuchs werden
 * ein Buch mit Teileliste. Das Ziel ist ein vorhandenes Werk mit passendem
 * Titel und Autor, sonst das erste Buch der Folge.
 */

export interface MergePlan {
  /** Buch, das alle Teile bekommt. */
  target: LibraryBook;
  /** Das Ziel ist ein schon vorhandenes Werk (nicht Teil der Gruppe). */
  existing: boolean;
  /** Ein vorhandenes Hörbuch des Ziels wird dabei ersetzt. */
  replacesAudio: boolean;
  /** Quellbücher in Hörreihenfolge; sie verschwinden. */
  sources: LibraryBook[];
  /** Titel des Hörbuchs nach dem Zusammenführen. */
  title: string;
  /**
   * Was mit den Transkripten der Teile geschieht: `join` = zu einem Text
   * verbinden, `drop` = fallen weg (das Ziel hat einen Buchtext), `none` =
   * keine vorhanden.
   */
  transcripts: "join" | "drop" | "none";
}

const isTranscript = (b: LibraryBook) => b.text?.origin === "transcript";
const isDocument = (b: LibraryBook) => !!b.text && !isTranscript(b);

/** Teile in Hörreihenfolge, deren Audio im Ergebnis bleibt. */
const audioMembers = (plan: Pick<MergePlan, "target" | "sources" | "replacesAudio">) =>
  [...(!plan.replacesAudio && plan.target.audio ? [plan.target] : []), ...plan.sources];

function transcriptMode(
  plan: Pick<MergePlan, "target" | "sources" | "replacesAudio">,
): MergePlan["transcripts"] {
  const members = audioMembers(plan);
  if (!members.some(isTranscript)) return "none";
  return isDocument(plan.target) ? "drop" : "join";
}

/**
 * Werden Transkripte verbunden, darf keiner der Teile noch transkribieren:
 * sein Text käme sonst später ans Ende statt an seine Stelle.
 */
function assertIdle(books: LibraryBook[]) {
  if (!books.some(isTranscript)) return;
  const busy = books.find((b) => pendingJobs(b).length > 0);
  if (busy)
    throw new ImportError(
      i18n.t("library.merge.busy", { title: busy.title }),
    );
}

export async function planMerge(group: SplitGroup): Promise<MergePlan> {
  assertMergeAllowed();
  assertIdle(group.books);
  const ids = new Set(group.books.map((b) => b.id));
  const work = await findWork(group.title, group.authors);
  const existing = work && !ids.has(work.id) ? work : null;
  if (existing) {
    const base = {
      target: existing,
      existing: true,
      replacesAudio: !!existing.audio,
      sources: group.books,
      title: existing.title,
    };
    return { ...base, transcripts: transcriptMode(base) };
  }
  const [first, ...rest] = group.books;
  const base = {
    target: first,
    existing: false,
    replacesAudio: false,
    sources: rest,
    title: group.title,
  };
  return { ...base, transcripts: transcriptMode(base) };
}

const listeningOrder = (books: LibraryBook[]) =>
  books
    .map((book) => ({ book, a: analyzeName(book.title) }))
    .sort(
      (x, y) =>
        x.a.disc - y.a.disc ||
        x.a.track - y.a.track ||
        x.book.title.localeCompare(y.book.title, "de", { numeric: true }),
    )
    .map((x) => x.book);

/**
 * Von Hand gewählte Einträge zusammenführen (Mehrfachauswahl): Ziel ist das
 * Buch mit Buchtext, sonst das erste in Hörreihenfolge. Alle anderen brauchen ein Hörbuch; sie werden
 * dessen Teile. Wirft {@link ImportError} mit einer verständlichen Meldung.
 */
export function planManual(books: LibraryBook[]): {
  group: SplitGroup;
  plan: MergePlan;
} {
  assertMergeAllowed();
  if (books.length < 2) throw new ImportError(i18n.t("library.merge.needTwo"));
  const documents = books.filter(isDocument);
  if (documents.length > 1)
    throw new ImportError(
      i18n.t("library.merge.twoTexts", {
        a: documents[0].title,
        b: documents[1].title,
      }),
    );
  assertIdle(books);
  const ordered = listeningOrder(books);
  const doc = documents[0] ?? null;
  // Ohne Buchtext ist der erste Teil das Ziel (Hörreihenfolge = Zeitachse);
  // Reihenfolge lässt sich in der Rückfrage noch ändern.
  const target = doc ?? ordered.find((b) => b.audio) ?? ordered[0];
  const silent = books.find((b) => b !== target && !b.audio);
  if (silent)
    throw new ImportError(
      i18n.t("library.merge.noAudio", { title: silent.title }),
    );
  const audio = ordered.filter((b) => b.audio);
  const stem = analyzeName(target.title).stem || target.title;
  // „Autor - Titel“ wie beim Import trennen; der Titel trägt keinen Autor.
  const title = doc
    ? doc.title
    : cleanTitle(guessFromFileName(`${stem}.mp3`).title || stem);
  const group: SplitGroup = {
    key: `manual:${books.map((b) => b.id).join(",")}`,
    title,
    authors: target.authors.length
      ? target.authors
      : (books.find((b) => b.authors.length)?.authors ?? []),
    books: doc ? audio.filter((b) => b !== doc) : audio,
  };
  const base = doc
    ? {
        target: doc,
        existing: true,
        // Hat das Buch schon ein Hörbuch, kommen die anderen als Teile dazu.
        replacesAudio: false,
        sources: group.books,
        title,
      }
    : {
        target,
        existing: false,
        replacesAudio: false,
        sources: audio.filter((b) => b !== target),
        title,
      };
  // Ohne Buchtext beginnt das Hörbuch mit dem Ziel: es steht vorn.
  if (!doc) group.books = [target, ...base.sources];
  return { group, plan: { ...base, transcripts: transcriptMode(base) } };
}

/** Teile in neuer Reihenfolge (Rückfrage: Hoch/Runter). */
export function reorder(
  group: SplitGroup,
  plan: MergePlan,
  from: number,
  to: number,
): { group: SplitGroup; plan: MergePlan } {
  const books = [...group.books];
  if (to < 0 || to >= books.length) return { group, plan };
  const [moved] = books.splice(from, 1);
  books.splice(to, 0, moved);
  if (plan.existing)
    return { group: { ...group, books }, plan: { ...plan, sources: books } };
  const [target, ...sources] = books;
  const next = { ...plan, target, sources };
  return {
    group: { ...group, books },
    plan: { ...next, transcripts: transcriptMode(next) },
  };
}

/** Teile (Dateien) eines Buchs. */
export const partCount = (book: LibraryBook) => tracksOf(book.audio).length;

/**
 * Auftrag an den Kern (lva#1297): ein **neues** Buch aus Kopien der Teile in
 * dieser Reihenfolge. Die Quellen bleiben unverändert. Hat das Ziel einen
 * Buchtext, übernimmt das neue Buch eine Kopie davon; sonst verbindet der Kern
 * die Transkripte der Teile.
 */
export function mergeRequest(group: SplitGroup, plan: MergePlan): MergeRequest {
  const text = plan.existing && isDocument(plan.target) ? plan.target : null;
  // Das Textbuch steht genau einmal vorn, auch ohne eigenes Hörbuch; danach
  // die Hörbuchteile in Hörreihenfolge.
  const sources = text
    ? [text, ...group.books.filter((b) => b.id !== text.id)]
    : plan.existing
      ? group.books
      : [plan.target, ...plan.sources];
  return {
    sources: sources.map((b) => ({ id: b.id, folder: null })),
    text_from: text?.id ?? null,
    title: plan.title,
  };
}

/** Vorschau des Kerns: Reihenfolge, Textwahl und alles, was nicht übernommen wird. */
export async function previewMerge(
  group: SplitGroup,
  plan: MergePlan,
): Promise<MergePreview> {
  assertMergeAllowed();
  const r = await commands.libraryMergePreview(mergeRequest(group, plan));
  if (r.status !== "ok") throw new ImportError(mergeErrorText(r.error));
  return r.data;
}

/** Dauern je Teil: gespeichert, sonst aus der Datei ermittelt (`null` = unbekannt). */
async function durationsOf(book: LibraryBook): Promise<(number | null)[]> {
  const tracks = tracksOf(book.audio);
  const paths = book.audio_paths ?? [];
  const out: (number | null)[] = [];
  for (let i = 0; i < tracks.length; i++) {
    const known = tracks[i].duration_ms;
    if (known != null && known > 0) {
      out.push(known);
      continue;
    }
    const url = assetUrl(paths[i]);
    out.push(url ? await probeDuration(url) : null);
  }
  return out;
}

/**
 * Zusammenführen als Kopie (lva#1297): Der Kern legt mit dem Prüfwert der
 * Vorschau ein neues Buch an und lehnt ab, wenn sich die Auswahl seither
 * geändert hat. Hier wird nichts gelöscht, keine Seite, kein Auftrag und kein
 * Fortschritt. Nur die gemeinsame Hörstelle bekommt das neue Buch.
 */
export async function mergeGroup(
  group: SplitGroup,
  plan: MergePlan,
  preview: MergePreview,
): Promise<LibraryBook> {
  assertMergeAllowed();
  const req = mergeRequest(group, plan);
  const entries: MergeEntry[] = [];
  for (const { id } of req.sources) {
    const book = group.books.find((b) => b.id === id) ?? plan.target;
    entries.push({
      durations: await durationsOf(book),
      progress: loadProgress(primaryAudioKey(book)),
    });
  }
  const position = mergedPosition(entries);
  const made = await commands.libraryMergeCopy(req, preview.token);
  if (made.status !== "ok") throw new ImportError(mergeErrorText(made.error));
  const result = made.data;
  if (position) {
    recordPosition(primaryAudioKey(result), {
      to: position.ms,
      length: totalDuration(result.audio) ?? 0,
      unit: "ms",
    });
    await flushProgress();
  }
  return result;
}
