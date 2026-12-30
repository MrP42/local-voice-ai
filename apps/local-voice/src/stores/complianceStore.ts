import { create } from "zustand";
import {
  commands,
  type Assessment,
  type ComplianceProfile,
  type ShieldStatus,
} from "@/bindings";
import { useSettingsStore } from "./settingsStore";

/** Ereignis, nach dem Schild und Modellauswahl neu fragen (Regelwerk,
 * Verbindung oder aktives Modell geändert). */
export const COMPLIANCE_CHANGED = "lv-compliance-changed";

export const notifyComplianceChanged = () =>
  window.dispatchEvent(new CustomEvent(COMPLIANCE_CHANGED));

interface ComplianceStore {
  status: ShieldStatus | null;
  /** Bewertung je freigegebenem Modell (`LlmModelConfig.id`). */
  byModel: Record<string, Assessment>;
  /** Vom Beginn eines Profilwechsels bis zum neu gelesenen Stand; scheitert
   * das Lesen, bleibt es dabei (siehe `useNetzprofil`). */
  profilWechselt: boolean;
  refresh: () => Promise<void>;
  setProfile: (profile: ComplianceProfile) => Promise<boolean>;
  setTrainingOptOut: (
    connectionId: string,
    optOut: boolean,
  ) => Promise<boolean>;
}

/** Zählt Profilwechsel: nur der jüngste gibt wieder frei. */
let wechsel = 0;

export const useComplianceStore = create<ComplianceStore>()((set, get) => ({
  status: null,
  byModel: {},
  profilWechselt: false,

  refresh: async () => {
    try {
      const [status, models] = await Promise.all([
        commands.complianceStatus(),
        commands.complianceAssessModels(),
      ]);
      const byModel: Record<string, Assessment> = {};
      for (const m of models ?? []) byModel[m.model_id] = m.assessment;
      set({ status: status ?? null, byModel });
    } catch {
      // Ohne Backend (Browser-Test) bleibt das Schild unbekannt.
    }
  },

  setProfile: async (profile) => {
    const mein = ++wechsel;
    set({ profilWechselt: true });
    try {
      const result = await commands.complianceSetProfile(profile);
      return result.status === "ok";
    } finally {
      // Nur ein neu gelesener Stand hebt die Sperre auf, nie der alte.
      const alt = useSettingsStore.getState().settings;
      await useSettingsStore.getState().refreshSettings();
      const gelesen = useSettingsStore.getState().settings !== alt;
      if (mein === wechsel && gelesen) set({ profilWechselt: false });
      await get().refresh();
      notifyComplianceChanged();
    }
  },

  setTrainingOptOut: async (connectionId, optOut) => {
    const result = await commands.complianceSetTrainingOptOut(
      connectionId,
      optOut,
    );
    await get().refresh();
    notifyComplianceChanged();
    return result.status === "ok";
  },
}));
