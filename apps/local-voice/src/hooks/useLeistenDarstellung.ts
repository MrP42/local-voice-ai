import { usePersistentState } from "./usePersistentState";

/**
 * Wie ausführlich eine Leiste ihre Einträge zeigt (lva#1419):
 * - kompakt: Titel und Datum in einer Zeile
 * - standard: dazu eine Zeile mit den wichtigsten Angaben
 * - detailliert: dazu mehr vom Inhalt
 */
export const DARSTELLUNGEN = ["kompakt", "standard", "detailliert"] as const;
export type Darstellung = (typeof DARSTELLUNGEN)[number];

const istDarstellung = (wert: string): wert is Darstellung =>
  (DARSTELLUNGEN as readonly string[]).includes(wert);

/** Je Modul unabhängig gemerkt; `modul` wie bei `useOrdnerListe`. */
export function useLeistenDarstellung(
  modul: string,
  vorgabe: Darstellung,
): [Darstellung, (wert: Darstellung) => void] {
  return usePersistentState<Darstellung>(
    `leiste.${modul}.darstellung`,
    vorgabe,
    istDarstellung,
  );
}
