import type { ChunkSource, MeetingSearchItem } from "@/bindings";

/**
 * lva#1029 (Y7): reine Logik des Felds „Suche und Befehle“ (Strg+K): Tastenerkennung,
 * Gruppen der Treffer aus der bestehenden Listensuche (`meetings_search`) und das
 * Filtern der Befehle. Ohne React und Tauri.
 */

const IS_MAC =
  typeof navigator !== "undefined" &&
  /Mac|iPhone|iPad/.test(navigator.platform);

export const COMMAND_KEY_MAC = IS_MAC;

/** Tastenkürzel für `aria-keyshortcuts`. */
export const COMMAND_KEY_ARIA = IS_MAC ? "Meta+K" : "Control+K";

/** Wartezeit nach dem letzten Tastendruck, bevor gesucht wird (ms). */
export const COMMAND_DEBOUNCE_MS = 200;

/** Höchstzahl der Treffer je Anfrage (eine Seite der Listensuche). */
export const COMMAND_SEARCH_LIMIT = 20;

/** Zahl der Einträge unter „Zuletzt“. */
export const COMMAND_RECENT_LIMIT = 5;

export const isCommandCombo = (event: KeyboardEvent): boolean => {
  if (event.isComposing || event.keyCode === 229) return false;
  if (event.shiftKey || event.altKey) return false;
  if (!(IS_MAC ? event.metaKey : event.ctrlKey)) return false;
  if (IS_MAC ? event.ctrlKey : event.metaKey) return false;
  return event.key.toLowerCase() === "k";
};

/**
 * Ist das ein Druck auf Strg+K (macOS ⌘K)? Wie `isAskKey`/`isFindKey`: nicht bei
 * Umschalt/Alt, nicht beim Halten, nicht mitten in einer IME-Eingabe (auch `keyCode`
 * 229), nicht, wenn schon jemand die Taste verbraucht hat, und nie, solange ein
 * sichtbarer modaler Dialog offen ist.
 */
export const isCommandKey = (event: KeyboardEvent): boolean => {
  if (event.defaultPrevented || event.repeat) return false;
  if (!isCommandCombo(event)) return false;
  return !Array.from(document.querySelectorAll('[aria-modal="true"]')).some(
    (modal) => modal.getClientRects().length > 0,
  );
};

/**
 * lva#1061: Strg+K im offenen Feld schließt nach denselben Regeln, nach denen es öffnet
 * (ohne Umschalt/Alt/weitere Modifikatortaste, nicht in einer IME-Eingabe); eine
 * Wiederholung (Taste gehalten) schließt nicht, wird aber verbraucht.
 */
export const isCommandCloseKey = (event: KeyboardEvent): boolean =>
  !event.repeat && isCommandCombo(event);

/**
 * Wiederholung von Strg+K (Taste gehalten) bei geschlossenem Feld: verbrauchen, damit der
 * Browser nicht reagiert, aber nichts öffnen. Mit offenem fremdem Dialog gehört ihm die Taste.
 */
export const isCommandKeyRepeat = (event: KeyboardEvent): boolean =>
  event.repeat &&
  !event.defaultPrevented &&
  isCommandCombo(event) &&
  !Array.from(document.querySelectorAll('[aria-modal="true"]')).some(
    (modal) => modal.getClientRects().length > 0,
  );

/** Gruppe eines Treffers: wo das Suchwort steht. */
export type HitGroup = "title" | "notes" | "transcript" | "slides";

/** Reihenfolge der Treffergruppen im Feld. */
export const HIT_GROUPS: readonly HitGroup[] = [
  "title",
  "notes",
  "transcript",
  "slides",
];

/** Treffer ohne Angabe der Fundstelle (reine Filterliste) zählen zum Titel. */
export const groupOf = (source: ChunkSource | null): HitGroup => {
  switch (source) {
    case "transcript":
      return "transcript";
    case "user_notes":
    case "ai_notes":
      return "notes";
    case "slide":
      return "slides";
    default:
      return "title";
  }
};

/** Treffer nach Gruppe, in der Reihenfolge der Antwort (beste zuerst). */
export const groupHits = (
  items: readonly MeetingSearchItem[],
): { group: HitGroup; items: MeetingSearchItem[] }[] =>
  HIT_GROUPS.map((group) => ({
    group,
    items: items.filter((item) => groupOf(item.hit_source) === group),
  })).filter((entry) => entry.items.length > 0);

/** Klein, ohne diakritische Zeichen (ä → a), Leerraum zusammengefasst. */
export const fold = (text: string): string =>
  text
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase()
    .replace(/\s+/g, " ")
    .trim();

/** Passt ein Befehl zur Eingabe? Jedes Wort der Eingabe muss im Text vorkommen. */
export const matchesQuery = (text: string, query: string): boolean => {
  const words = fold(query).split(" ").filter(Boolean);
  if (words.length === 0) return true;
  const hay = fold(text);
  return words.every((word) => hay.includes(word));
};

export type TextPart = { text: string; marked: boolean };

const ENTITIES: Record<string, string> = {
  "&amp;": "&",
  "&lt;": "<",
  "&gt;": ">",
  "&quot;": '"',
  "&#39;": "'",
};

/**
 * Zerlegt das Snippet der Listensuche (maskiertes HTML, nur `<mark>` echt) in
 * Textteile. Gerendert wird als React-Text, nie als HTML.
 */
export const snippetParts = (snippet: string): TextPart[] => {
  const parts: TextPart[] = [];
  let marked = false;
  for (const piece of snippet.split(/(<mark>|<\/mark>)/)) {
    if (piece === "<mark>") marked = true;
    else if (piece === "</mark>") marked = false;
    else if (piece !== "")
      parts.push({
        text: piece.replace(/&(amp|lt|gt|quot|#39);/g, (m) => ENTITIES[m] ?? m),
        marked,
      });
  }
  return parts;
};

/** Text eines Snippets ohne Markierungen. */
export const snippetText = (snippet: string): string =>
  snippetParts(snippet)
    .map((part) => part.text)
    .join("");

const escapeRegExp = (text: string) =>
  text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/**
 * Hebt die Wörter der Eingabe in einem Text hervor (Titel; Groß-/Kleinschreibung
 * egal). Ohne Eingabe ein einziger, unmarkierter Teil.
 */
export const highlightParts = (text: string, query: string): TextPart[] => {
  const words = query
    .trim()
    .split(/\s+/)
    .filter((w) => w.length > 0)
    .sort((a, b) => b.length - a.length)
    .map(escapeRegExp);
  if (words.length === 0) return [{ text, marked: false }];
  const pattern = new RegExp(`(${words.join("|")})`, "giu");
  const whole = new RegExp(`^(?:${words.join("|")})$`, "iu");
  return text
    .split(pattern)
    .filter((piece) => piece !== "")
    .map((piece) => ({ text: piece, marked: whole.test(piece) }));
};

/** Nächster Index beim Blättern mit Pfeil auf/ab (umlaufend). */
export const stepIndex = (current: number, delta: 1 | -1, count: number) => {
  if (count <= 0) return -1;
  if (current < 0) return delta === 1 ? 0 : count - 1;
  return (current + delta + count) % count;
};
