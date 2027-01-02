import { useCallback } from "react";
import { usePersistentState } from "./usePersistentState";

/**
 * Steht die Liste unter dem gewählten Ordner einer Leiste offen? Je Modul
 * gemerkt (auch über einen Neustart), damit ein bewusst zugeklappter Ordner zu
 * bleibt. Auch der aktive Ordner lässt sich schließen (Patrick, 31.12.2026;
 * ersetzt die Y6-Regel „ein zweiter Klick klappt nicht zu“).
 *
 * `modul` ist der Schlüssel der Leiste, z. B. "gespraeche" oder "vorlesen".
 */
export function useOrdnerListe(modul: string) {
  const [stand, setStand] = usePersistentState<"auf" | "zu">(
    `leiste.${modul}.liste`,
    "auf",
    (wert) => wert === "auf" || wert === "zu",
  );
  const offen = stand === "auf";
  const setOffen = useCallback(
    (auf: boolean) => setStand(auf ? "auf" : "zu"),
    [setStand],
  );
  const umschalten = useCallback(
    () => setStand(offen ? "zu" : "auf"),
    [offen, setStand],
  );
  return { offen, setOffen, umschalten };
}
