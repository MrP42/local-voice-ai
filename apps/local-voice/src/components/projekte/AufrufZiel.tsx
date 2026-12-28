import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type AufrufZiele,
  type LlmConnection,
  type LlmModelConfig,
} from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { modelLabel } from "@/lib/modelNames";
import { auspacken } from "@/lib/projekte";
import { useSettingsStore } from "@/stores/settingsStore";

export type AufrufArt = keyof AufrufZiele;

/**
 * Der Satz zum tatsächlichen Ziel eines Aufrufs; `null`, solange es nicht bekannt ist oder keine Art
 * gefragt ist. Der Kern bestimmt das Ziel (`projekt_ziele`), die Oberfläche zeigt es nur.
 */
export function useAufrufZiel(art: AufrufArt | null): string | null {
  const { t } = useTranslation();
  const { getSetting } = useSettings();
  const settings = useSettingsStore((s) => s.settings);
  const [ziele, setZiele] = useState<AufrufZiele | null>(null);
  const gefragt = art !== null;

  useEffect(() => {
    if (!gefragt) return;
    let aktiv = true;
    void (async () => {
      try {
        const z = auspacken(await commands.projektZiele());
        if (aktiv) setZiele(z ?? null);
      } catch {
        if (aktiv) setZiele(null);
      }
    })();
    return () => {
      aktiv = false;
    };
  }, [settings, gefragt]);

  const ziel = art ? ziele?.[art] : undefined;
  if (!ziel) return null;
  const modelle = (getSetting("llm_models") ?? []) as LlmModelConfig[];
  const verbindungen = (getSetting("llm_connections") ?? []) as LlmConnection[];
  const m = modelle.find((x) => x.id === ziel.modell);
  if (!m) return t("projekte.ziel.ohne");
  return t(ziel.lokal ? "projekte.ziel.lokal" : "projekte.ziel.cloud", {
    name: modelLabel(m.remote_id, m.label),
    anbieter: verbindungen.find((c) => c.id === m.connection_id)?.label ?? "",
  });
}

/**
 * Hinweis vor Recherche und Dokument (lva#1242, Entscheid c): Das Raummodell gilt dort nicht, also
 * steht vor dem Aufruf, wohin er geht.
 */
export const AufrufZielHinweis: React.FC<{
  art: AufrufArt;
  className?: string;
}> = ({ art, className = "text-xs text-text/70" }) => {
  const { t } = useTranslation();
  const ziel = useAufrufZiel(art);
  return (
    <div className={className} data-testid="aufruf-ziel" data-art={art}>
      {ziel && <p className="m-0 font-medium">{ziel}</p>}
      <p className="m-0">{t("projekte.ziel.raummodell")}</p>
    </div>
  );
};
