import { create } from "zustand";
import { invoke } from "@tauri-apps/api/core";
import type { SuiteProjekt } from "../bindings";

/**
 * Symbol und Farbe eines Projekts (lva#1418). Der Kern speichert nur Schlüssel,
 * Bilder und Farbwerte stehen hier: so passt jede Farbe zu hell und dunkel, und
 * ein unbekannter Schlüssel (neuere Version) fällt auf den Standard zurück.
 */
export interface Aussehen {
  symbol: string | null;
  farbe: string | null;
}

/** Farbschlüssel; die Werte je Design stehen in `projektAussehen.css`. */
export const PROJEKT_FARBEN = [
  "blau",
  "petrol",
  "gruen",
  "gold",
  "orange",
  "rot",
  "violett",
  "grau",
] as const;

const AUTO_FARBEN = ["blau", "gold", "gruen", "violett"] as const;

/** Fensterereignis des Kerns nach jedem Speichern, in allen Fenstern. */
export const AUSSEHEN_EREIGNIS = "projekt-aussehen-geaendert";

/** Ohne Wahl folgt die Farbe der Kennung, nicht der Reihenfolge der Projekte. */
export function autoFarbe(id: string): string {
  const hash = Array.from(id).reduce(
    (sum, char) => (sum * 31 + char.charCodeAt(0)) >>> 0,
    0,
  );
  return AUTO_FARBEN[hash % AUTO_FARBEN.length];
}

export const farbWert = (schluessel: string): string =>
  `var(--projekt-farbe-${schluessel})`;

export const bekannteFarbe = (farbe: string): boolean =>
  (PROJEKT_FARBEN as readonly string[]).includes(farbe);

/** Gewählte Farbe, sonst `rueckfall` (alte Ordnerfarbe), sonst automatisch. */
export function projektFarbe(
  id: string,
  farbe: string | null,
  rueckfall?: string | null,
): string {
  if (farbe && bekannteFarbe(farbe)) return farbWert(farbe);
  return rueckfall || farbWert(autoFarbe(id));
}

/** Felder, die der Kern an Projekten und Ordnern mitliefert (lva#1418). */
export const aussehenVon = (p: object | null | undefined): Aussehen => {
  const { symbol, farbe } = (p ?? {}) as Partial<Aussehen>;
  return { symbol: symbol ?? null, farbe: farbe ?? null };
};

interface Ziel extends Aussehen {
  id: string;
  title: string;
}

interface Stand {
  /**
   * Seit dem Start geänderte Projekte. Sie gelten vor den geladenen Listen:
   * nach dem Speichern wird bewusst keine Projektliste neu geladen, das würde
   * den Versandschutz laufender Chats neu prüfen lassen. Gefüllt wird nur aus
   * dem Ereignis des Kerns: es kommt in der Reihenfolge des Speicherns an, die
   * Antwort eines Befehls kann einen neueren Stand überholen.
   */
  werte: Record<string, Aussehen>;
  ziel: Ziel | null;
  setzen: (id: string, a: Aussehen) => void;
  bearbeiten: (p: Pick<SuiteProjekt, "id" | "title">, a: Aussehen) => void;
  schliessen: () => void;
}

export const useAussehenStand = create<Stand>((set) => ({
  werte: {},
  ziel: null,
  setzen: (id, { symbol, farbe }) =>
    set((s) => ({ werte: { ...s.werte, [id]: { symbol, farbe } } })),
  bearbeiten: (p, a) =>
    set((s) => ({
      ziel: { id: p.id, title: p.title, ...(s.werte[p.id] ?? a) },
    })),
  schliessen: () => set({ ziel: null }),
}));

/** Dialog „Symbol und Farbe“ für ein Projekt öffnen. */
export const bearbeiteAussehen = (
  p: Pick<SuiteProjekt, "id" | "title">,
  a: Aussehen = aussehenVon(p),
) => useAussehenStand.getState().bearbeiten(p, a);

/** Geltendes Aussehen: seit dem Start geändert, sonst wie geladen. */
export const useAussehen = (id: string, geladen: Aussehen): Aussehen =>
  useAussehenStand((s) => s.werte[id]) ?? geladen;

/** Speichern; `null` setzt auf den Standard zurück. Wirft den Fehlertext des Kerns. */
export const speichereAussehen = (id: string, { symbol, farbe }: Aussehen) =>
  invoke("projekt_aussehen_setzen", { id, symbol, farbe });
