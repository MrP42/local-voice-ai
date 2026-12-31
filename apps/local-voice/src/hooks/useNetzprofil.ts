import type { ComplianceProfile } from "@/bindings";
import { useComplianceStore } from "@/stores/complianceStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { useSettings } from "./useSettings";

/**
 * Geltendes Regelwerk für Wege ins Netz. `undefined` heißt unbekannt (lädt,
 * Ladefehler, wechselt gerade) und zählt wie „Nur lokal“.
 */
export function useNetzprofil(): ComplianceProfile | undefined {
  const { settings, isLoading } = useSettings();
  const wechselt = useComplianceStore((s) => s.profilWechselt);
  return isLoading || wechselt ? undefined : settings?.compliance_profile;
}

/** Darf unter diesem Regelwerk etwas ins Netz? Unbekannt heißt nein. */
export const erlaubtNetz = (profil: ComplianceProfile | undefined): boolean =>
  profil !== undefined && profil !== "local_only";

/**
 * Derselbe Stand ohne React, für die Prüfung direkt nach einem `await`: Der
 * Wechsel gilt sofort, nicht erst nach dem nächsten Zeichnen.
 */
export function netzprofilJetzt(): ComplianceProfile | undefined {
  const { settings, isLoading } = useSettingsStore.getState();
  return isLoading || useComplianceStore.getState().profilWechselt
    ? undefined
    : settings?.compliance_profile;
}
