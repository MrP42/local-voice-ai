// Projekt-Einstellungen von überall öffnen (lva#1242 X3): der Raumkopf und der Modellhinweis im
// Gespräch nutzen denselben Dialog. `abschnitt` springt direkt zu einem Teil (die Modellwahl).
import { create } from "zustand";

export type RaumAbschnitt = "modell";

interface RaumEinstellungenState {
  offen: { projektId: string; abschnitt: RaumAbschnitt | null } | null;
  oeffnen: (projektId: string, abschnitt?: RaumAbschnitt | null) => void;
  schliessen: () => void;
}

export const useRaumEinstellungen = create<RaumEinstellungenState>((set) => ({
  offen: null,
  oeffnen: (projektId, abschnitt = null) =>
    set({ offen: { projektId, abschnitt } }),
  schliessen: () => set({ offen: null }),
}));
