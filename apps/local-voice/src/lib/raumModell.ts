// Modellwahl je Raum (lva#1242 X3): der Stand kommt vom Kern (`projekt_modell`), der auch das Versandtor
// speist. Die Oberflaeche entscheidet nichts selbst, sie zeigt ihn und schreibt die Wahl der Person.
import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { create } from "zustand";
import { commands, type RaumModellSicht } from "@/bindings";
import { useSettingsStore } from "@/stores/settingsStore";
import { useVoiceCallStore } from "@/stores/voiceCallStore";
import { auspacken } from "./projekte";
import { useProjekteMeldung } from "./projekteBus";
import { useProjektRaum } from "./projektRaum";

export interface RaumModellStand {
  /** `null`: noch nicht geladen oder nicht lesbar. */
  sicht: RaumModellSicht | null;
  /** Rohtext des Backends (`<code>: <Text>`), wenn Lesen oder Schreiben scheiterte. */
  fehler: string | null;
}

interface RaumModellState {
  staende: Record<string, RaumModellStand>;
  laden: (projektId: string) => Promise<void>;
  /** `modell: null` hebt die Wahl des Raums auf (Standard der App). */
  setzen: (
    projektId: string,
    modell: string | null,
    effort: string | null,
  ) => Promise<boolean>;
  /**
   * Cloud-Ziel nur für dieses Gespräch erlauben (Codex 1336): flüchtig im Kern, gebunden an Gespräch,
   * Raum, Zweck, aufgelöstes Ziel und Raumklasse; speichert keine Raumwahl. `gespraech: null` gilt für
   * das Gespräch, das die Startansicht des Raums mit der nächsten Frage beginnt.
   */
  erlauben: (
    projektId: string,
    gespraech: string | null,
    modell: string,
  ) => Promise<boolean>;
}

/** Nur die Antwort des neuesten Aufrufs je Raum zählt (Laden und Speichern teilen sich den Zähler). */
const folge: Record<string, number> = {};
const naechste = (id: string) => (folge[id] = (folge[id] ?? 0) + 1);

const roh = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** Ablehnungen des Versandtors, die eine neue Modellwahl erledigt. */
const MODELL_HINWEISE: readonly string[] = [
  "projekt.klasse_ziel",
  "projekt.kein_modell",
  "projekt.ziel_compliance",
  "projekt.ziel_fenster",
  "projekt.ziel_lokal",
  "projekt.modell_unlesbar",
  "projekt.modell_fehlt",
  "projekt.cloud_bestaetigen",
];
const veralteteHinweiseSchliessen = () => {
  const s = useVoiceCallStore.getState();
  if (s.projektHinweis && MODELL_HINWEISE.includes(s.projektHinweis.code))
    s.dismissProjektHinweis();
};

export const useRaumModellStore = create<RaumModellState>((set) => {
  const schreibe = (id: string, stand: RaumModellStand) =>
    set((s) => ({ staende: { ...s.staende, [id]: stand } }));
  return {
    staende: {},
    laden: async (id) => {
      const n = naechste(id);
      try {
        const sicht = auspacken(await commands.projektModell(id));
        if (folge[id] === n)
          schreibe(id, { sicht: sicht ?? null, fehler: null });
      } catch (e) {
        if (folge[id] === n) schreibe(id, { sicht: null, fehler: roh(e) });
      }
    },
    erlauben: async (id, gespraech, modell) => {
      const n = naechste(id);
      try {
        // Befehl des Kerns aus der Fixrunde 1336 (Codex); bis zum Neuerzeugen der Bindings direkt.
        const sicht = await invoke<RaumModellSicht | null>(
          "projekt_modell_erlauben",
          { id, gespraech, zweck: "chat", modell },
        );
        if (folge[id] === n)
          schreibe(id, { sicht: sicht ?? null, fehler: null });
        veralteteHinweiseSchliessen();
        return true;
      } catch (e) {
        // Nichts erlaubt: der bisherige Stand bleibt sichtbar, dazu die Meldung.
        if (folge[id] === n)
          set((s) => ({
            staende: {
              ...s.staende,
              [id]: { sicht: s.staende[id]?.sicht ?? null, fehler: roh(e) },
            },
          }));
        return false;
      }
    },
    setzen: async (id, modell, effort) => {
      const n = naechste(id);
      try {
        const sicht = auspacken(
          await commands.projektModellSetzen(id, modell, effort),
        );
        if (folge[id] === n)
          schreibe(id, { sicht: sicht ?? null, fehler: null });
        veralteteHinweiseSchliessen();
        return true;
      } catch (e) {
        // Nichts gespeichert: der bisherige Stand bleibt sichtbar, dazu die Meldung.
        if (folge[id] === n)
          set((s) => ({
            staende: {
              ...s.staende,
              [id]: { sicht: s.staende[id]?.sicht ?? null, fehler: roh(e) },
            },
          }));
        return false;
      }
    },
  };
});

/** Der Raum, für den gerade eine Modellwahl gilt: der offene Projektraum, sonst das Projektgespräch. */
export function useKontextProjekt(): string | null {
  const raum = useProjektRaum((s) => s.raumId);
  const gespraech = useVoiceCallStore((s) => s.projectId);
  return raum ?? gespraech ?? null;
}

/** Stand aus dem Speicher (ohne Laden). */
export function useRaumModell(
  projektId: string | null,
): RaumModellStand | null {
  return useRaumModellStore((s) =>
    projektId ? (s.staende[projektId] ?? null) : null,
  );
}

/**
 * Lädt den Stand des Raums und hält ihn frisch: bei Wechsel des Raums, geänderten Einstellungen
 * (Modelle, Verbindungen, Standard), geänderten Projekten und neuen Hinweisen des Versandtors.
 * Einmal je Seite aufrufen.
 */
export function useRaumModellLaden(projektId: string | null): void {
  const settings = useSettingsStore((s) => s.settings);
  const hinweis = useVoiceCallStore((s) => s.projektHinweis);
  const laden = useRaumModellStore((s) => s.laden);
  useEffect(() => {
    if (projektId) void laden(projektId);
  }, [projektId, settings, hinweis, laden]);
  useProjekteMeldung("projekte", () => {
    if (projektId) void laden(projektId);
  });
}
