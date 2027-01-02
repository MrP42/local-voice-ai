import { create } from "zustand";
import { useShallow } from "zustand/react/shallow";
import { listen } from "@tauri-apps/api/event";
import { commands, type Aussehen, type SuiteProjekt } from "../bindings";
import { auspacken } from "./projekte";

export type { Aussehen };

/**
 * Symbol und Farbe eines Projekts (lva#1418). Der Kern speichert nur Schlüssel,
 * Bilder und Farbwerte stehen hier: so passt jede Farbe zu hell und dunkel, und
 * ein unbekannter Schlüssel (neuere Version) fällt auf den Standard zurück.
 */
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
   * Stand des Kerns je Projekt, aus dem Gesamtabgleich und aus Ereignissen, nie
   * aus der Antwort des Speicherns: die kann einen neueren Stand überholen. Nach
   * dem Speichern wird bewusst keine Projektliste neu geladen, das würde den
   * Versandschutz laufender Chats neu prüfen lassen.
   */
  werte: Record<string, Aussehen>;
  /** Nach dem ersten Abgleich gilt nur noch `werte`; wer fehlt, hat keine Wahl. */
  abgeglichen: boolean;
  /**
   * Noch nicht angezeigte Fehlertexte zur unlesbaren Datei, einer je Störung.
   * Erst die Anzeige leert sie, damit ein sofort folgender erfolgreicher Abgleich die Meldung
   * nicht verschluckt.
   */
  lesefehler: string[];
  ziel: Ziel | null;
  bearbeiten: (p: Pick<SuiteProjekt, "id" | "title">, a: Aussehen) => void;
  schliessen: () => void;
}

const geltend = (s: Stand, id: string, geladen: Aussehen): Aussehen =>
  s.werte[id] ?? (s.abgeglichen ? aussehenVon(null) : geladen);

export const useAussehenStand = create<Stand>((set) => ({
  werte: {},
  abgeglichen: false,
  lesefehler: [],
  ziel: null,
  bearbeiten: (p, a) =>
    set((s) => ({
      ziel: { id: p.id, title: p.title, ...geltend(s, p.id, a) },
    })),
  schliessen: () => set({ ziel: null }),
}));

/** Dialog „Symbol und Farbe“ für ein Projekt öffnen. */
export const bearbeiteAussehen = (
  p: Pick<SuiteProjekt, "id" | "title">,
  a: Aussehen = aussehenVon(p),
) => useAussehenStand.getState().bearbeiten(p, a);

/** Geltendes Aussehen; `geladen` zählt nur bis zum ersten Abgleich. */
export const useAussehen = (id: string, geladen: Aussehen): Aussehen =>
  useAussehenStand(useShallow((s) => geltend(s, id, geladen)));

/** Datei beschädigt oder aus einer neueren Version: Standard zeigen und melden. */
const UNLESBAR = /^projekte\.aussehen\.(unlesbar|version)\b/;

/** Ereignisse, die während eines laufenden Abgleichs eintreffen. */
let inzwischen: Record<string, Aussehen> = {};
let laeuft = false;
let nochmal = false;
/** Zuletzt gemeldete Störung; ein erfolgreiches Lesen beendet sie. */
let defekt: string | null = null;

/**
 * Symbol und Farbe aller Projekte beim Kern lesen. Nötig, weil Ereignisse
 * verloren gehen können. Es läuft höchstens ein Abgleich; wer währenddessen
 * einen verlangt, bekommt danach einen frischen. Ereignisse während des Lesens
 * gelten vor dem gelesenen Stand. Andere Fehler lassen den Stand stehen, der
 * nächste Takt versucht es wieder.
 */
export async function gleicheAussehenAb(): Promise<void> {
  if (laeuft) {
    nochmal = true;
    return;
  }
  laeuft = true;
  do {
    nochmal = false;
    inzwischen = {};
    try {
      const alle = auspacken(await commands.projekteAussehenLesen());
      defekt = null;
      if (alle)
        useAussehenStand.setState({
          werte: { ...alle, ...inzwischen } as Record<string, Aussehen>,
          abgeglichen: true,
        });
    } catch (x) {
      const roh = x instanceof Error ? x.message : String(x);
      if (!UNLESBAR.test(roh)) continue;
      useAussehenStand.setState({ werte: inzwischen, abgeglichen: true });
      // Einmal je Störung melden, nicht bei jedem Takt.
      if (defekt !== roh)
        useAussehenStand.setState((s) => ({
          lesefehler: [...s.lesefehler, roh],
        }));
      defekt = roh;
    }
  } while (nochmal);
  laeuft = false;
}

/** Ruhiger Takt für den Abgleich, solange das Fenster sichtbar ist. */
export const ABGLEICH_TAKT_MS = 60_000;

/**
 * Auf Änderungen aus allen Fenstern hören und den Stand abgleichen: nach der
 * Anmeldung, bei Fokus und im Takt. Liefert das Abmelden zurück.
 */
export function hoereAufAussehen(): () => void {
  let aktiv = true;
  let ab: (() => void) | null = null;
  let meldetAn = false;
  const anmelden = async () => {
    if (ab || meldetAn) return;
    meldetAn = true;
    try {
      const ende = await listen<Aussehen & { id: string }>(
        AUSSEHEN_EREIGNIS,
        (e) => {
          if (!aktiv) return;
          const { id } = e.payload;
          const a = aussehenVon(e.payload);
          inzwischen[id] = a;
          useAussehenStand.setState((s) => ({
            werte: { ...s.werte, [id]: a },
          }));
        },
      );
      // Inzwischen abgemeldet: der späte Erfolg zählt nicht mehr.
      if (!aktiv) return ende();
      ab = ende;
      void gleicheAussehenAb();
    } catch {
      // Ohne Ereignisse halten Fokus und Takt den Stand aktuell; beide
      // versuchen auch die Anmeldung erneut.
    } finally {
      meldetAn = false;
    }
  };
  const sichtbar = () => {
    if (document.visibilityState !== "visible") return;
    void anmelden();
    void gleicheAussehenAb();
  };
  void anmelden();
  const takt = setInterval(sichtbar, ABGLEICH_TAKT_MS);
  window.addEventListener("focus", sichtbar);
  return () => {
    aktiv = false;
    clearInterval(takt);
    window.removeEventListener("focus", sichtbar);
    ab?.();
  };
}

/** Alte Ordnerfarbe nur ohne Projekt, sonst wichen Gespräche und Start ab. */
export const ordnerRueckfall = (f: {
  projekt_id?: string | null;
  color?: string | null;
}): string | null => (f.projekt_id ? null : (f.color ?? null));

/** Speichern; `null` setzt auf den Standard zurück. Wirft den Fehlertext des Kerns. */
export const speichereAussehen = async (
  id: string,
  { symbol, farbe }: Aussehen,
) => auspacken(await commands.projektAussehenSetzen(id, symbol, farbe));
