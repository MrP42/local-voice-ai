import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { LlmConnection } from "@/bindings";
import { naechsterAblauf, type AboNutzung } from "@/lib/llm/aboNutzung";

export const istAbo = (c: LlmConnection): boolean =>
  c.kind === "claude_cli" || c.kind === "codex_cli";

export interface AboStand {
  connection: LlmConnection;
  nutzung: AboNutzung;
}

/** Längste Pause zwischen zwei Blicken auf die Uhr: Nach dem Ruhezustand stimmt ein langer Zeitgeber nicht mehr. */
const TAKT_MS = 30_000;

/**
 * Nutzung der Abos, solange `aktiv`. `frisch` umgeht den Zwischenspeicher des Kerns (nach einem
 * erreichten Limit). Eine Verbindung ohne Antwort fehlt in der Liste. Läuft ein Fenster ab, während die
 * Anzeige offen ist, entfällt es sofort (`jetzt`), und der Kern wird neu gefragt.
 */
export function useAboNutzung(
  connections: LlmConnection[],
  aktiv: boolean,
  frisch = false,
): { staende: AboStand[]; laedt: boolean; jetzt: number } {
  const [staende, setStaende] = useState<AboStand[]>([]);
  const [laedt, setLaedt] = useState(false);
  const [jetzt, setJetzt] = useState(() => Date.now());
  /** Zählt die Abfragen nach einem Ablauf. */
  const [abgelaufen, setAbgelaufen] = useState(0);
  const abos = connections
    .filter((c) => c.enabled !== false && istAbo(c))
    // Claude vor ChatGPT, wie in der Modellliste.
    .sort((a, b) => a.kind.localeCompare(b.kind));
  const schluessel = JSON.stringify(abos.map((c) => [c.id, c.label]));

  useEffect(() => {
    if (!aktiv || abos.length === 0) {
      setStaende([]);
      setLaedt(false);
      setAbgelaufen(0);
      return;
    }
    let aktuell = true;
    setLaedt(true);
    void Promise.all(
      abos.map((connection) =>
        invoke<AboNutzung | null>("llm_abo_nutzung", {
          connectionId: connection.id,
          // Der Zwischenspeicher des Kerns kennt nach einem Ablauf nur die alten Werte.
          frisch: frisch || abgelaufen > 0,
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
      setJetzt(Date.now());
      setLaedt(false);
    });
    return () => {
      aktuell = false;
    };
    // `schluessel` steht für den Inhalt von `abos` (die Liste entsteht bei jedem Rendern neu).
  }, [schluessel, aktiv, frisch, abgelaufen]);

  useEffect(() => {
    const ablauf = naechsterAblauf(
      staende.map((s) => s.nutzung),
      jetzt,
    );
    if (ablauf === null) return;
    const timer = setTimeout(
      () => {
        const nun = Date.now();
        setJetzt(nun);
        if (nun >= ablauf) setAbgelaufen((n) => n + 1);
      },
      Math.min(Math.max(ablauf - Date.now(), 0), TAKT_MS),
    );
    return () => clearTimeout(timer);
  }, [staende, jetzt]);

  return { staende, laedt, jetzt };
}
