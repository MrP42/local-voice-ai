import { useEffect, useState } from "react";
import { commands, type LlmModelConfig } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";

/**
 * Schnellmodus eines Modells. `angeboten` nur, wenn der Katalog des Anbieters ihn für dieses Modell
 * nennt. Die Einstellung gehört zum Modell und gilt überall, wo es läuft.
 */
export function useSchnellmodus(model: LlmModelConfig | null | undefined): {
  angeboten: boolean;
  an: boolean;
  setzen: (an: boolean) => void;
} {
  const { refreshSettings } = useSettings();
  const connectionId = model?.connection_id;
  const remoteId = model?.remote_id;
  const schluessel = `${connectionId}:${remoteId}`;
  const [angebot, setAngebot] = useState<string | null>(null);

  useEffect(() => {
    if (!connectionId || !remoteId) return;
    let aktuell = true;
    commands
      .llmModelOffersFast(connectionId, remoteId)
      .then((ja) => {
        if (aktuell) setAngebot(ja === true ? schluessel : null);
      })
      .catch(() => {
        if (aktuell) setAngebot(null);
      });
    return () => {
      aktuell = false;
    };
  }, [connectionId, remoteId, schluessel]);

  return {
    angeboten: !!model && angebot === schluessel,
    an: !!model?.fast,
    setzen: (an) => {
      if (!model) return;
      void commands
        .llmUpsertModel({ ...model, fast: an })
        .then(() => refreshSettings())
        .catch(() => undefined);
    },
  };
}
