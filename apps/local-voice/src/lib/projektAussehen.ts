import { useEffect } from "react";
import { create } from "zustand";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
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

const OHNE_WAHL: Aussehen = { symbol: null, farbe: null };
const GELADEN = new WeakMap<object, Aussehen>();

/**
 * Felder, die der Kern an Projekten und Ordnern mitliefert (lva#1418). Je
 * geladenem Objekt immer dasselbe Ergebnis: daran erkennt `useAussehen`, dass
 * eine Liste neu geladen wurde.
 */
export const aussehenVon = (p: object | null | undefined): Aussehen => {
  if (!p) return OHNE_WAHL;
  let a = GELADEN.get(p);
  if (!a) {
    const { symbol, farbe } = p as Partial<Aussehen>;
    a = { symbol: symbol ?? null, farbe: farbe ?? null };
    GELADEN.set(p, a);
  }
  return a;
};

const gleich = (a: Aussehen | undefined, b: Aussehen) =>
  a?.symbol === b.symbol && a.farbe === b.farbe;

interface Ziel extends Aussehen {
  id: string;
  title: string;
}

interface Stand {
  /**
   * Vom Kern bestätigter Stand je Projekt. Er gilt vor den geladenen Listen:
   * nach dem Speichern wird bewusst keine Projektliste neu geladen, das würde
   * den Versandschutz laufender Chats neu prüfen lassen. Gefüllt aus dem
   * Ereignis des Kerns und aus `nachlesen`, nie aus der Antwort des Speicherns:
   * die kann einen neueren Stand überholen.
   */
  werte: Record<string, Aussehen>;
  /** Das Fenster hört auf Ereignisse; erst danach lohnt das Nachlesen. */
  bereit: boolean;
  ziel: Ziel | null;
  setzen: (id: string, a: Aussehen) => void;
  bearbeiten: (p: Pick<SuiteProjekt, "id" | "title">, a: Aussehen) => void;
  schliessen: () => void;
}

export const useAussehenStand = create<Stand>((set) => ({
  werte: {},
  bereit: false,
  ziel: null,
  setzen: (id, { symbol, farbe }) =>
    set((s) =>
      gleich(s.werte[id], { symbol, farbe })
        ? s
        : { werte: { ...s.werte, [id]: { symbol, farbe } } },
    ),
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

/** Zähler je Projekt: ein Ereignis oder ein neueres Lesen entwertet ältere. */
const folge = new Map<string, number>();
const weiter = (id: string) => {
  const n = (folge.get(id) ?? 0) + 1;
  folge.set(id, n);
  return n;
};
const vorgemerkt = new Set<string>();

/**
 * Aktuellen Stand eines Projekts gezielt beim Kern lesen. Nötig, weil
 * Ereignisse verloren gehen können. Trifft währenddessen ein Ereignis ein,
 * gilt das Ereignis.
 */
export function nachlesen(id: string): void {
  if (vorgemerkt.has(id)) return;
  vorgemerkt.add(id);
  // Mehrere Zeilen desselben Projekts fragen im selben Zug nur einmal.
  queueMicrotask(async () => {
    vorgemerkt.delete(id);
    const n = weiter(id);
    try {
      const a = await invoke<Aussehen | null>("projekt_aussehen_lesen", { id });
      if (a && folge.get(id) === n)
        useAussehenStand.getState().setzen(id, aussehenVon(a));
    } catch {
      // Projekt inzwischen gelöscht oder Datei gerade nicht lesbar: der
      // bisherige Stand bleibt stehen.
    }
  });
}

/** Auf Änderungen aus allen Fenstern hören; liefert das Abmelden zurück. */
export function hoereAufAussehen(): () => void {
  const ab = listen<Aussehen & { id: string }>(AUSSEHEN_EREIGNIS, (e) => {
    weiter(e.payload.id);
    useAussehenStand.getState().setzen(e.payload.id, e.payload);
  });
  const bereit = () => useAussehenStand.setState({ bereit: true });
  ab.then(bereit, bereit);
  return () => void ab.then((f) => f()).catch(() => undefined);
}

/**
 * Geltendes Aussehen: bestätigter Stand, sonst wie geladen. Liest nach, wenn
 * das Projekt noch nicht bestätigt ist oder eine neu geladene Liste etwas
 * anderes sagt als der bestätigte Stand.
 */
export function useAussehen(id: string, geladen: Aussehen): Aussehen {
  const wert = useAussehenStand((s) => s.werte[id]);
  const bereit = useAussehenStand((s) => s.bereit);
  useEffect(() => {
    if (bereit && !gleich(useAussehenStand.getState().werte[id], geladen))
      nachlesen(id);
  }, [bereit, id, geladen]);
  return wert ?? geladen;
}

/** Alte Ordnerfarbe nur ohne Projekt, sonst wichen Gespräche und Start ab. */
export const ordnerRueckfall = (f: {
  projekt_id?: string | null;
  color?: string | null;
}): string | null => (f.projekt_id ? null : (f.color ?? null));

/** Speichern; `null` setzt auf den Standard zurück. Wirft den Fehlertext des Kerns. */
export const speichereAussehen = (id: string, { symbol, farbe }: Aussehen) =>
  invoke("projekt_aussehen_setzen", { id, symbol, farbe });
