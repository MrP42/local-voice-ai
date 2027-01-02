import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  commands,
  type AltprotokollGrund,
  type AltprotokollStand,
} from "@/bindings";

/** Alte Protokolle, die im Klartext Diktate enthalten konnten und jetzt
 *  verschlüsselt gesichert sind (lva#1412). */

const GEAENDERT = "lv-altprotokolle";

/** Der Stand des Kerns; `null`, solange er noch sucht oder nicht lesbar ist. */
export function useAltprotokolle(): AltprotokollStand | null {
  const [stand, setStand] = useState<AltprotokollStand | null>(null);
  useEffect(() => {
    let weg = false;
    const lesen = () =>
      void commands.altprotokolleStand().then(
        (r) => {
          if (!weg && r?.status === "ok" && r.data?.fertig) setStand(r.data);
        },
        () => undefined,
      );
    const un = listen("altprotokolle-stand", lesen);
    window.addEventListener(GEAENDERT, lesen);
    lesen();
    return () => {
      weg = true;
      window.removeEventListener(GEAENDERT, lesen);
      void un.then((f) => f());
    };
  }, []);
  return stand;
}

/** Führt einen Befehl aus und lässt alle Anzeigen neu lesen; liefert den Grund
 *  des Scheiterns. */
export function useAltprotokollBefehl() {
  const [laeuft, setLaeuft] = useState(false);
  const ausfuehren = useCallback(
    async (
      befehl: () => Promise<
        | { status: "ok"; data: unknown }
        | { status: "error"; error: AltprotokollGrund }
      >,
    ): Promise<AltprotokollGrund | null> => {
      setLaeuft(true);
      try {
        const r = await befehl();
        return r.status === "ok" ? null : r.error;
      } catch {
        return "datei";
      } finally {
        setLaeuft(false);
        window.dispatchEvent(new Event(GEAENDERT));
      }
    },
    [],
  );
  return { laeuft, ausfuehren };
}
