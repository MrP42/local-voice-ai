// lva#1256: Der Kern hat nur EINEN Platz für die Übersetzung, und sein Abbruch
// trifft, was gerade läuft (kein Ziel je Kennung). Diese Merkliste sagt, für
// welche Auswahl die Oberfläche noch auf eine Übersetzung wartet, aus dem
// Vorlesen und aus der Bibliothek.
import { commands } from "@/bindings";

import { stromKennung } from "./stromKennung";

const laeufe = new Map<symbol, string>();

/** `ttsTranslate`, vermerkt, solange der Aufruf läuft. */
export async function uebersetze(original: string, lang: string) {
  const lauf = Symbol();
  laeufe.set(lauf, stromKennung(original, lang));
  try {
    return await commands.ttsTranslate(original, lang);
  } finally {
    laeufe.delete(lauf);
  }
}

/** Ende bestätigt oder ausdrücklich aufgegeben, obwohl der Aufruf noch hängt. */
export function vergissUebersetzung(kennung: string): void {
  for (const [lauf, k] of laeufe) if (k === kennung) laeufe.delete(lauf);
}

/** Wartet noch ein Aufruf einer anderen Auswahl? `eigene` wird nur dann
 *  berechnet (die Kennung liest den ganzen Text). */
export function andereUebersetzungLaeuft(eigene: () => string): boolean {
  if (laeufe.size === 0) return false;
  const kennung = eigene();
  return [...laeufe.values()].some((k) => k !== kennung);
}
