import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type Meeting, type MeetingSearchItem } from "@/bindings";
import {
  COMMAND_DEBOUNCE_MS,
  COMMAND_KEY_MAC,
  COMMAND_RECENT_LIMIT,
  COMMAND_SEARCH_LIMIT,
  isCommandKey,
  isCommandKeyRepeat,
} from "./commandModel";

/** Testkennung des Such-Knopfs der Liste (Rückfallziel für den Fokus). */
export const COMMAND_TRIGGER_TESTID = "command-search-open";

/** Sichtbarer Tastenhinweis: „Strg+K“ bzw. „⌘K“ auf dem Mac. */
export const useCommandKeyLabel = () => {
  const { t } = useTranslation();
  return COMMAND_KEY_MAC ? "⌘K" : t("meetings.command.key");
};

const visible = (el: HTMLElement | null): el is HTMLElement =>
  !!el && el.isConnected && el.getClientRects().length > 0;

/**
 * lva#1029 (Y7): offen/zu des Felds „Suche und Befehle“, Strg+K (⌘K) und die
 * Rückkehr des Fokus. `active`: die Seite ist sichtbar.
 *
 * Fokus beim Schließen: Hat das Ausgeführte ihn woandershin gesetzt (Suchzeile im
 * Transkript, Fragen-Feld, Dialog), bleibt er dort. Sonst geht er zum Auslöser
 * zurück (Such-Knopf, zuletzt fokussierte Stelle) und, ist der weg, zum Such-Knopf.
 */
export function useCommandSearch(active: boolean) {
  const [wanted, setWanted] = useState(false);
  const open = wanted && active;
  const opener = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!active) setWanted(false);
  }, [active]);

  const openSearch = useCallback(() => {
    const current = document.activeElement;
    opener.current =
      current instanceof HTMLElement && current !== document.body
        ? current
        : null;
    setWanted(true);
  }, []);
  const closeSearch = useCallback(() => setWanted(false), []);

  useEffect(() => {
    if (!active || open) return;
    const onKey = (event: KeyboardEvent) => {
      // lva#1061: gehalten öffnet nichts erneut, die Wiederholung wird verbraucht.
      if (isCommandKeyRepeat(event)) {
        event.preventDefault();
        return;
      }
      if (!isCommandKey(event)) return;
      event.preventDefault();
      openSearch();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [active, open, openSearch]);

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
    // Nach dem Zeichnen: was der Befehl fokussiert (Feld, Dialog), steht dann schon.
    const timer = window.setTimeout(() => {
      const focused = document.activeElement;
      if (focused && focused !== document.body && focused.isConnected) return;
      if (visible(target)) {
        target.focus({ preventScroll: true });
        if (document.activeElement === target) return;
      }
      const fallback = document.querySelector<HTMLElement>(
        `[data-testid="${COMMAND_TRIGGER_TESTID}"]`,
      );
      if (visible(fallback)) fallback.focus({ preventScroll: true });
    }, 0);
    return () => window.clearTimeout(timer);
  }, [open]);

  return { open, openSearch, closeSearch };
}

export type CommandSearchState = ReturnType<typeof useCommandSearch>;

const NO_FILTER = {
  folder_id: null,
  from: null,
  to: null,
  source: null,
  has_notes: null,
  person_id: null,
  unfiled: null,
};

export type ResultStatus = "idle" | "loading" | "done" | "error";

export interface CommandResults {
  /** Die Eingabe, zu der `items` gehören (getrimmt). */
  query: string;
  items: MeetingSearchItem[];
  status: ResultStatus;
  /** Die Trefferliste wurde gekappt (Allerweltswort). */
  truncated: boolean;
}

const IDLE: CommandResults = {
  query: "",
  items: [],
  status: "idle",
  truncated: false,
};

/**
 * Treffer zur Eingabe aus der bestehenden Listensuche (`meetings_search`, ohne
 * Filter). Entprellt; jede neue Eingabe macht eine laufende Anfrage ungültig, eine
 * späte Antwort wird verworfen. Bis die neue Antwort da ist, bleiben die alten
 * Treffer stehen (kein Flackern), der Zustand ist „loading“.
 */
export function useCommandResults(query: string): CommandResults {
  const [state, setState] = useState<CommandResults>(IDLE);
  const seq = useRef(0);
  useEffect(() => {
    const text = query.trim();
    const request = ++seq.current;
    if (text === "") {
      setState(IDLE);
      return;
    }
    setState((prev) =>
      prev.status === "loading" ? prev : { ...prev, status: "loading" },
    );
    const timer = window.setTimeout(() => {
      void (async () => {
        let next: CommandResults;
        try {
          const result = await commands.meetingsSearch(
            text,
            NO_FILTER,
            0,
            COMMAND_SEARCH_LIMIT,
          );
          next =
            result.status === "ok"
              ? {
                  query: text,
                  items: result.data?.items ?? [],
                  status: "done",
                  truncated: result.data?.truncated ?? false,
                }
              : { query: text, items: [], status: "error", truncated: false };
        } catch {
          next = { query: text, items: [], status: "error", truncated: false };
        }
        if (request === seq.current) setState(next);
      })();
    }, COMMAND_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [query]);
  return state;
}

/** Die letzten Aufnahmen (neueste zuerst) für „Zuletzt“; Fehler: leer. */
export function useRecentMeetings(): Meeting[] {
  const [recent, setRecent] = useState<Meeting[]>([]);
  useEffect(() => {
    let cancelled = false;
    void commands
      .meetingsList(0, COMMAND_RECENT_LIMIT)
      .then((result) => {
        if (cancelled || result.status !== "ok") return;
        setRecent((result.data ?? []).slice(0, COMMAND_RECENT_LIMIT));
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);
  return recent;
}
