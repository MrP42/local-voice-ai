import React, {
  useEffect,
  useId,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, ChevronUp, Search, X } from "lucide-react";
import { FIND_DEBOUNCE_MS, type TranscriptFind } from "./useTranscriptFind";
import { escapeOwnedByOverlay } from "./transcriptFind";

const FOCUS =
  "focus:outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-1 focus-visible:outline-logo-primary";
const ICON_BUTTON = `inline-flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-md text-text/70 transition-colors hover:bg-mid-gray/15 hover:text-text disabled:cursor-default disabled:opacity-40 disabled:hover:bg-transparent ${FOCUS}`;

/**
 * lva#1030 (Y8): schmale Suchzeile über dem Transkript. Markiert Treffer im Text statt zu
 * filtern; „2 von 5“ bzw. „Keine Treffer“ (höflich angesagt), Enter/Umschalt+Enter und die
 * Pfeilknöpfe springen umlaufend, Esc schließt. Getippte Zeichen bleiben im Feld und
 * lösen keine anderen Kürzel aus (Strg/⌘-Kürzel wie Strg+J dürfen weiter).
 */
export const FindBar: React.FC<{
  find: TranscriptFind;
  /** Die scrollende Fläche des Transkripts: dort rollt der aktuelle Treffer hin. */
  scrollRef: React.RefObject<HTMLElement | null>;
}> = ({ find, scrollRef }) => {
  const { t } = useTranslation();
  const inputRef = useRef<HTMLInputElement>(null);
  const hintId = useId();
  const { focusNonce, lastQuery, store } = find;
  const search = store.search;
  const state = useSyncExternalStore(store.subscribe, store.get);
  const total = state.result.hits.length;
  // Getippter Text bleibt hier; markiert wird erst nach einer kurzen Pause (entprellt),
  // auch bei tausenden Zeilen also eine Suche je Tippfolge. Leeren wirkt sofort.
  const [query, setQuery] = useState(() => lastQuery.current);
  // lva#1029: ein von außen gesetzter Suchtext (Suche und Befehle) ersetzt die Eingabe.
  useEffect(() => {
    if (find.seed > 0) setQuery(lastQuery.current);
  }, [find.seed, lastQuery]);
  useEffect(() => {
    lastQuery.current = query;
    if (query.trim() === "") {
      search("");
      return;
    }
    const timer = window.setTimeout(() => search(query), FIND_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [query, search, lastQuery]);

  useEffect(() => {
    const input = inputRef.current;
    if (!input) return;
    input.focus({ preventScroll: true });
    input.select();
  }, [focusNonce]);

  // Der aktuelle Treffer rollt in die Mitte der Fläche (nach dem Zeichnen der Zeilen,
  // die im selben Durchgang neu markiert wurden): nie unter Kopf, Wiedergabe-Leiste
  // oder Statuszeile, die außerhalb der Fläche liegen; `scroll-margin` hält Abstand.
  useEffect(() => {
    if (state.current < 0) return;
    scrollRef.current
      ?.querySelector<HTMLElement>('[data-find-current="true"]')
      ?.scrollIntoView({ block: "center" });
  }, [state.reveal, state.current, scrollRef]);

  const status = !state.result.searched
    ? ""
    : total === 0
      ? t("meetings.find.none")
      : t("meetings.find.position", {
          n: state.current + 1,
          total,
        });

  const onKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === "Escape") {
      // lva#1061: ein offenes Popover, Menü oder Modal hat Vorrang; sein Handler schließt es.
      if (escapeOwnedByOverlay(event.nativeEvent)) return;
      event.preventDefault();
      event.stopPropagation();
      find.closeFind();
      return;
    }
    if (event.target !== inputRef.current) return;
    if (event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      // Die Treffer gehören noch zur vorigen Anfrage: erst markieren, dann springen.
      if (query !== store.get().query) search(query);
      else store.step(event.shiftKey ? -1 : 1);
      return;
    }
    // Tippen gehört dem Feld: keine Ein-Tasten-Kürzel der Seite; Strg/⌘/Alt-Kürzel
    // (Strg+J, Strg+F) laufen weiter.
    if (!event.ctrlKey && !event.metaKey && !event.altKey) {
      event.stopPropagation();
    }
  };

  return (
    <div
      role="search"
      aria-label={t("meetings.find.region")}
      data-transcript-find=""
      data-testid="transcript-find"
      onKeyDown={onKeyDown}
      className="flex min-w-0 shrink-0 items-center gap-0.5 rounded-md border border-mid-gray/40 bg-background ps-2 pe-0.5 focus-within:border-logo-primary"
    >
      <Search
        width={16}
        height={16}
        aria-hidden="true"
        className="shrink-0 text-text/60"
      />
      <input
        ref={inputRef}
        type="text"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
        placeholder={t("meetings.find.placeholder")}
        aria-label={t("meetings.find.input")}
        aria-describedby={hintId}
        autoComplete="off"
        spellCheck={false}
        data-testid="transcript-find-input"
        className="h-8 min-w-0 flex-1 bg-transparent px-1.5 text-sm text-text placeholder:text-text/60 focus:outline-none"
      />
      <span id={hintId} className="sr-only">
        {t("meetings.find.hint")}
      </span>
      <span
        role="status"
        aria-live="polite"
        data-testid="transcript-find-status"
        className="shrink-0 px-1 text-xs tabular-nums text-text/70 empty:hidden"
      >
        {status}
      </span>
      <button
        type="button"
        onClick={() => store.step(-1)}
        disabled={total === 0}
        aria-label={t("meetings.find.prev")}
        title={t("meetings.find.prev")}
        data-testid="transcript-find-prev"
        className={ICON_BUTTON}
      >
        <ChevronUp width={16} height={16} aria-hidden="true" />
      </button>
      <button
        type="button"
        onClick={() => store.step(1)}
        disabled={total === 0}
        aria-label={t("meetings.find.next")}
        title={t("meetings.find.next")}
        data-testid="transcript-find-next"
        className={ICON_BUTTON}
      >
        <ChevronDown width={16} height={16} aria-hidden="true" />
      </button>
      <button
        type="button"
        onClick={find.closeFind}
        aria-label={t("meetings.find.close")}
        title={t("meetings.find.close")}
        data-testid="transcript-find-close"
        className={ICON_BUTTON}
      >
        <X width={16} height={16} aria-hidden="true" />
      </button>
    </div>
  );
};

/** Suchsymbol rechts im Reiterband: öffnet bzw. schließt die Suche. */
export const FindToggle: React.FC<{
  open: boolean;
  onToggle: () => void;
  keyLabel: string;
  keyAria: string;
  testId: string;
}> = ({ open, onToggle, keyLabel, keyAria, testId }) => {
  const { t } = useTranslation();
  const label = t("meetings.find.open");
  return (
    <button
      type="button"
      onClick={onToggle}
      aria-label={label}
      title={`${label} (${keyLabel})`}
      aria-expanded={open}
      aria-keyshortcuts={keyAria}
      data-testid={testId}
      className={`inline-flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md transition-colors hover:bg-mid-gray/15 hover:text-text ${FOCUS} ${
        open ? "bg-logo-primary/15 text-text" : "text-text/70"
      }`}
    >
      <Search width={16} height={16} aria-hidden="true" />
    </button>
  );
};
