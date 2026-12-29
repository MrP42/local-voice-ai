import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { LlmConnection } from "@/bindings";
import type { AboNutzung } from "@/lib/llm/aboNutzung";

export const istAbo = (c: LlmConnection): boolean =>
  c.kind === "claude_cli" || c.kind === "codex_cli";

export interface AboStand {
  connection: LlmConnection;
  nutzung: AboNutzung;
}

/**
 * Nutzung der Abos, solange `aktiv`. `frisch` umgeht den Zwischenspeicher des Kerns (nach einem
 * erreichten Limit). Eine Verbindung ohne Antwort fehlt in der Liste.
 */
export function useAboNutzung(
  connections: LlmConnection[],
  aktiv: boolean,
  frisch = false,
): { staende: AboStand[]; laedt: boolean } {
  const [staende, setStaende] = useState<AboStand[]>([]);
  const [laedt, setLaedt] = useState(false);
  const abos = connections
    .filter((c) => c.enabled !== false && istAbo(c))
    // Claude vor ChatGPT, wie in der Modellliste.
    .sort((a, b) => a.kind.localeCompare(b.kind));
  const schluessel = JSON.stringify(abos.map((c) => [c.id, c.label]));

  useEffect(() => {
    if (!aktiv || abos.length === 0) {
      setStaende([]);
      setLaedt(false);
      return;
    }
    let aktuell = true;
    setLaedt(true);
    void Promise.all(
      abos.map((connection) =>
        invoke<AboNutzung | null>("llm_abo_nutzung", {
          connectionId: connection.id,
          frisch,
        })
          .then((nutzung) =>
            nutzung && Array.isArray(nutzung.fenster)
              ? [{ connection, nutzung }]
              : [],
          )
          .catch((): AboStand[] => []),
      ),
    ).then((liste) => {
      if (!aktuell) return;
      setStaende(liste.flat());
      setLaedt(false);
    });
    return () => {
      aktuell = false;
    };
    // `schluessel` steht für den Inhalt von `abos` (die Liste entsteht bei jedem Rendern neu).
  }, [schluessel, aktiv, frisch]);

  return { staende, laedt };
}
