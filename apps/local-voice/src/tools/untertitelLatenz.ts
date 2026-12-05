/** Opt-in-Prüfstand mit echtem Capture, ASR und eingestelltem lokalen Modell. */
import {
  commands,
  events,
  type UntertitelLatenz,
  type UntertitelQuelle,
} from "../bindings";
import { platform } from "@tauri-apps/plugin-os";

export async function pruefen(
  quelle: UntertitelQuelle = "mikrofon",
  ziele: string[] = ["en"],
  sekunden = 30,
  quellsprache: string | null = "de",
) {
  if (quelle === "systemton" && platform() !== "windows") {
    throw new Error("quelle_nicht_verfuegbar");
  }
  if (!Number.isFinite(sekunden) || sekunden < 1 || sekunden > 600) {
    throw new Error("Die Messdauer muss zwischen 1 und 600 Sekunden liegen.");
  }
  const werte = new Map<string, UntertitelLatenz>();
  const unlisten = await events.untertitelLatenz.listen(({ payload: e }) => {
    if (!e.strom.endsWith("/original")) {
      werte.set(`${e.strom}/${e.nr}/${e.sprache}`, e);
    }
  });
  let gestartet = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let fehler: string | undefined;
  let unlistenFehler: (() => void) | undefined;
  try {
    unlistenFehler = await events.untertitelFehler.listen(({ payload }) => {
      fehler = payload.code;
    });
    const start = await commands.untertitelStarten(quelle, ziele, quellsprache);
    if (start.status === "error") throw new Error(start.error);
    gestartet = true;
    await new Promise<void>((resolve) => {
      timer = setTimeout(resolve, sekunden * 1000);
    });
    if (fehler) throw new Error(fehler);
    const messungen = [...werte.values()];
    if (!messungen.length) {
      throw new Error(
        "Keine Messwerte. App mit LVA_UNTERTITEL_LATENZ=1 starten und vollständige Sätze mit Pausen sprechen.",
      );
    }
    const ms = messungen.map((e) => e.latenz_ms).sort((a, b) => a - b);
    const quantil = (p: number) =>
      ms[Math.min(ms.length - 1, Math.ceil(ms.length * p) - 1)];
    const bericht = {
      quelle,
      ziele,
      anzahl: ms.length,
      p50_ms: quantil(0.5),
      p95_ms: quantil(0.95),
      maximum_ms: ms[ms.length - 1],
      ziel_erreicht: ms.every((m) => m <= 1500),
      messungen,
    };
    console.table(messungen);
    return bericht;
  } finally {
    if (timer !== undefined) clearTimeout(timer);
    try {
      if (gestartet) await commands.untertitelStoppen();
    } finally {
      unlisten();
      unlistenFehler?.();
    }
  }
}
