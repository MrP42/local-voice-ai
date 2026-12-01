import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  buildFindIndex,
  createFindStore,
  FIND_KEY_MAC,
  isFindKey,
  isFindKeyRepeat,
  modalOpen,
  type FindLine,
} from "./transcriptFind";

/** Wartezeit nach dem letzten Tastendruck, bevor markiert wird (ms). */
export const FIND_DEBOUNCE_MS = 120;

/** Editor mit eigener Suchleiste (Strg+F/Strg+H in `tts/editor/EditorMenu`). */
const EDITOR_WITH_FIND = '[data-testid="editor-menu"]';

const editorWithFindOpen = (): boolean =>
  Array.from(document.querySelectorAll(EDITOR_WITH_FIND)).some(
    (editor) => editor.getClientRects().length > 0,
  );

/** Wo Esc jemand anderem gehört, wenn der Fokus dort liegt. */
const ESC_OWNERS =
  'input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="dialog"], [role="menu"], [role="listbox"], [role="combobox"]';

/** Sichtbares Popover, Menü oder Liste (ohne das schwebende Fragen-Feld, das Esc nur im Feld hat). */
const overlayOpen = (): boolean =>
  Array.from(
    document.querySelectorAll(
      '[role="dialog"]:not([data-testid="ask-float"]), [role="menu"], [role="listbox"]',
    ),
  ).some((el) => el.getClientRects().length > 0);

/** Testkennung des Suchsymbols im Reiterband (Rückfallziel für den Fokus). */
export const FIND_TRIGGER_TESTID = "transcript-find-toggle";

/** Sichtbarer Tastenhinweis: „Strg+F“ bzw. „⌘F“ auf dem Mac. */
export const useFindKeyLabel = () => {
  const { t } = useTranslation();
  return FIND_KEY_MAC ? "⌘F" : t("meetings.find.key");
};

interface Options {
  lines: readonly FindLine[];
  /** Die Seite ist sichtbar, eine Aufnahme geöffnet und hat ein Transkript. */
  active: boolean;
  /** Zum Reiter Transkript wechseln (Strg+F oder Symbol aus einem anderen Reiter). */
  showTranscript: () => void;
}

/**
 * lva#1030 (Y8): Suche im Transkript. Offen/zu, der Auslöser (zu ihm kehrt der Fokus beim
 * Schließen zurück) und Strg+F (⌘F) liegen hier; Anfrage, Treffer und aktueller Treffer im
 * Store (`createFindStore`), den Suchzeile und Zeilen einzeln lesen. Die Seite selbst
 * zeichnet beim Tippen und Springen nicht neu.
 */
export function useTranscriptFind({ lines, active, showTranscript }: Options) {
  const [wanted, setWanted] = useState(false);
  const open = wanted && active;
  const store = useMemo(createFindStore, []);
  // Zuletzt getippter Text, damit die Suchzeile beim Wiederöffnen damit beginnt.
  const lastQuery = useRef("");
  // Erhöht sich bei jedem Öffnen bzw. Strg+F: das Feld nimmt den Fokus.
  const [focusNonce, setFocusNonce] = useState(0);
  const opener = useRef<HTMLElement | null>(null);
  const showRef = useRef(showTranscript);
  showRef.current = showTranscript;
  const openRef = useRef(open);
  openRef.current = open;

  // Seite verdeckt, kein Transkript mehr (Neu-Transkription): die Suche ist zu.
  useEffect(() => {
    if (!active) setWanted(false);
  }, [active]);

  // Der Suchstrom hängt nur am Text und entsteht erst, wenn die Suche offen ist;
  // geschlossen hat der Store keinen, es gibt dann keine Markierung.
  const index = useMemo(
    () => (open ? buildFindIndex(lines) : null),
    [open, lines],
  );
  useEffect(() => store.setIndex(index), [store, index]);

  const openFind = useCallback(() => {
    // Steht der Fokus schon in der Suchzeile (Strg+F bei offener Suche), bleibt der
    // Auslöser, den sie beim Öffnen hatte.
    const focused = document.activeElement;
    if (!(
      focused instanceof Element && focused.closest("[data-transcript-find]")
    ))
      opener.current =
        focused instanceof HTMLElement && focused !== document.body
          ? focused
          : null;
    showRef.current();
    if (openRef.current) store.reveal();
    setWanted(true);
    setFocusNonce((n) => n + 1);
  }, [store]);
  // lva#1029: von außen mit einem Suchtext öffnen (Suche und Befehle); die
  // Suchzeile übernimmt ihn, auch wenn sie schon offen ist.
  const [seed, setSeed] = useState(0);
  const openFindWith = useCallback(
    (text: string) => {
      lastQuery.current = text;
      setSeed((n) => n + 1);
      openFind();
    },
    [openFind],
  );
  const closeFind = useCallback(() => setWanted(false), []);
  const toggleFind = useCallback(() => {
    if (openRef.current) closeFind();
    else openFind();
  }, [openFind, closeFind]);

  // Strg+F (⌘F): öffnet die Suche bzw. holt den Fokus ins Feld; aus einem anderen
  // Reiter zuerst zum Transkript. Nur solange diese Seite sichtbar ist.
  useEffect(() => {
    if (!active) return;
    const onKey = (event: KeyboardEvent) => {
      const repeat = isFindKeyRepeat(event);
      if (!repeat && !isFindKey(event)) return;
      // Ist ein Texteditor mit eigener Suchleiste offen (Protokoll bearbeiten,
      // `EditorMenu`), gehört ihm Strg+F; ein Reiterwechsel würde ihn zudem schließen.
      if (editorWithFindOpen()) return;
      event.preventDefault();
      // lva#1061: gehalten wird die Taste verbraucht, die Suche aber nicht erneut geöffnet.
      if (!repeat) openFind();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [active, openFind]);

  // lva#1061: Esc schließt die Suche für die ganze Transkriptansicht, nicht nur aus dem
  // Feld: auch nach einem Klick ins Transkript oder einem Fokuswechsel auf Reiter und
  // Knöpfe. Vorrang haben Modale, Editoren mit eigener Suche, Menüs und das Fragen-Feld
  // (sie verbrauchen Esc selbst oder liegen im Weg), Eingabefelder außerhalb der Suchzeile
  // und eine laufende IME-Eingabe. Am Dokument, nach den Handlern der Elemente darunter.
  // Ein offenes Popover, Menü oder eine Liste hat Vorrang, unabhängig davon, wohin der Fokus
  // gewandert ist (Tab aus dem Popover heraus): ob eines offen ist, wird beim Eintreffen der
  // Taste festgehalten (Aufnahmephase), bevor dessen eigener Handler es schließt.
  useEffect(() => {
    if (!active || !open) return;
    const popoverOwned = new WeakSet<Event>();
    const onCapture = (event: KeyboardEvent) => {
      if (event.key === "Escape" && overlayOpen()) popoverOwned.add(event);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (event.isComposing || event.keyCode === 229) return;
      if (popoverOwned.has(event)) return;
      if (modalOpen() || editorWithFindOpen()) return;
      const target = event.target;
      if (target instanceof Element && target.closest(ESC_OWNERS)) return;
      event.preventDefault();
      closeFind();
    };
    document.addEventListener("keydown", onCapture, true);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onCapture, true);
      document.removeEventListener("keydown", onKey);
    };
  }, [active, open, closeFind]);

  // Beim Schließen zurück zum Auslöser; ist er weg oder unsichtbar, zum Suchsymbol.
  const wasOpen = useRef(false);
  useEffect(() => {
    if (open) {
      wasOpen.current = true;
      return;
    }
    if (!wasOpen.current) return;
    wasOpen.current = false;
    const target = opener.current;
    opener.current = null;
    // Nur wenn der Fokus mit der Suchzeile verschwunden ist (sonst liegt er schon woanders).
    const focused = document.activeElement;
    if (focused && focused !== document.body) return;
    if (target?.isConnected && target.getClientRects().length > 0) {
      target.focus({ preventScroll: true });
      if (document.activeElement === target) return;
    }
    document
      .querySelector<HTMLElement>(`[data-testid="${FIND_TRIGGER_TESTID}"]`)
      ?.focus({ preventScroll: true });
  }, [open]);

  return {
    open,
    store,
    lastQuery,
    focusNonce,
    seed,
    openFind,
    openFindWith,
    closeFind,
    toggleFind,
  };
}

export type TranscriptFind = ReturnType<typeof useTranscriptFind>;
