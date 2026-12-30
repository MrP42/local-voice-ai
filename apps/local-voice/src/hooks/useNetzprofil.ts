import type { ComplianceProfile } from "@/bindings";
import { useComplianceStore } from "@/stores/complianceStore";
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
