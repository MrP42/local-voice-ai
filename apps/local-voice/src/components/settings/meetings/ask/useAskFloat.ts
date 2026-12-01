import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { usePersistentState } from "../../../../hooks/usePersistentState";

const IS_MAC =
  typeof navigator !== "undefined" &&
  /Mac|iPhone|iPad/.test(navigator.platform);

/** Tastenkürzel des Fragen-Felds für `aria-keyshortcuts`. */
export const ASK_KEY_ARIA = IS_MAC ? "Meta+J" : "Control+J";

/** Sichtbarer Tastenhinweis: „Strg+J“ bzw. „⌘J“ auf dem Mac. */
export const useAskKeyLabel = () => {
  const { t } = useTranslation();
  return IS_MAC ? "⌘J" : t("meetings.ask.key");
};

/**
 * Ist das ein Druck auf Strg+J (macOS ⌘J)? Nicht bei gedrückter Umschalt- oder
 * Alt-Taste, nicht beim Halten (Wiederholung) und nicht mitten in einer
 * IME-Eingabe (auch `keyCode` 229, das manche IME ohne `isComposing` melden);
 * nie, solange ein modaler Dialog offen ist, egal wo der Fokus gerade liegt
 * (er kann bei offenem Modal kurz auf `<body>` fallen).
 */
export const isAskKey = (event: KeyboardEvent): boolean => {
  if (event.isComposing || event.keyCode === 229 || event.repeat) return false;
  if (event.shiftKey || event.altKey) return false;
  if (!(IS_MAC ? event.metaKey : event.ctrlKey)) return false;
  if (event.key.toLowerCase() !== "j") return false;
  return !Array.from(document.querySelectorAll('[aria-modal="true"]')).some(
    (modal) => modal.getClientRects().length > 0,
  );
};

export type AskSize = "compact" | "large";
const isAskSize = (v: unknown): v is AskSize =>
  v === "compact" || v === "large";

/** Testkennung des Knopfs in der Statuszeile (Rückfallziel für den Fokus). */
export const ASK_TRIGGER_TESTID = "status-ask";

/**
 * Zustand des schwebenden Fragen-Felds (lva#1025): offen/zu, Größe (bleibt über
 * Neustart), und der Auslöser, zu dem der Fokus beim Schließen zurückkehrt. `active`:
 * eine Aufnahme ist geöffnet; ohne sie ist das Feld zu.
 */
export function useAskFloat(active: boolean) {
  const [wanted, setWanted] = useState(false);
  const [size, setSize] = usePersistentState<AskSize>(
    "meetings.askSize",
    "compact",
    isAskSize,
  );
  const open = wanted && active;
  const openRef = useRef(open);
  openRef.current = open;
  const opener = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!active) setWanted(false);
  }, [active]);

  const openAsk = useCallback(() => {
    const current = document.activeElement;
    opener.current =
      current instanceof HTMLElement && current !== document.body
        ? current
        : null;
    setWanted(true);
  }, []);
  const closeAsk = useCallback(() => setWanted(false), []);
  const toggleAsk = useCallback(() => {
    if (openRef.current) setWanted(false);
    else openAsk();
  }, [openAsk]);
  const toggleSize = useCallback(
    () => setSize(size === "large" ? "compact" : "large"),
    [size, setSize],
  );

  // Beim Schließen zurück zum Auslöser (Knopf, Menü, zuletzt fokussierte Stelle);
  // ist er nicht mehr da oder unsichtbar, zum Knopf „Fragen“ der Statuszeile.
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
    if (target?.isConnected && target.getClientRects().length > 0) {
      target.focus({ preventScroll: true });
      if (document.activeElement === target) return;
    }
    document
      .querySelector<HTMLElement>(`[data-testid="${ASK_TRIGGER_TESTID}"]`)
      ?.focus({ preventScroll: true });
  }, [open]);

  return { open, size, openAsk, closeAsk, toggleAsk, toggleSize };
}
