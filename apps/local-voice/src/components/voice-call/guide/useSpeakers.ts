import { useEffect, useState } from "react";
import { commands } from "@/bindings";

/**
 * Namen der Sprecher, die die Vorlese-Pipeline per Marker `<Name>` schaltet
 * (`tts_provider_speakers`, dieselbe Liste wie der Editor). Einmal je Sitzung
 * geladen; ohne Anbieter mit Stimmwechsel leer.
 */
let cache: Promise<string[]> | null = null;

export function loadSpeakers(): Promise<string[]> {
  cache ??= commands
    .ttsProviderSpeakers()
    .then((r) => {
      if (r.status !== "ok" || !Array.isArray(r.data)) throw new Error("tts");
      return r.data.map((s) => s.name);
    })
    .catch(() => {
      // Kern noch nicht bereit: nicht dauerhaft leer merken, später neu fragen.
      cache = null;
      return [] as string[];
    });
  return cache;
}

/**
 * `noetig`: erst fragen, wenn es etwas zu zerlegen gibt (lva#1259). Die Seite des
 * Gesprächs bleibt eingehängt; ohne Zeilen soll sie den Kern nicht nach
 * Anbieter-Sprechern fragen, etwa während mit Fish vorgelesen wird.
 */
export function useSpeakers(noetig = true): string[] {
  const [names, setNames] = useState<string[]>([]);
  useEffect(() => {
    if (!noetig) return;
    let alive = true;
    void loadSpeakers().then((n) => alive && setNames(n));
    return () => {
      alive = false;
    };
  }, [noetig]);
  return names;
}
