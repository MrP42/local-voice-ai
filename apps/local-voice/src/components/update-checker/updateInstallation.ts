import { Resource } from "@tauri-apps/api/core";
import type { Update } from "@tauri-apps/plugin-updater";
import { listen } from "@tauri-apps/api/event";
import { commands } from "../../bindings";
import { waitForUpdateGate } from "./updatePolicy";

/** Ein Online-Update, wie das Fenster es zeigt und der Nutzer es bestätigt. */
export interface Angebot {
  version: string;
  /** Release-Notes (Markdown). */
  notes: string | null;
  /** Signatur des Pakets, sie steht für genau dessen Bytes; leer, wenn der Kern sie nicht nennt. */
  signatur: string;
}

/** Hält fest, was gefunden wurde: Das Update selbst wird danach geschlossen. */
export async function leseAngebot(update: Update): Promise<Angebot> {
  const result = await commands.updateAngebot(update.rid).catch(() => null);
  return {
    version: update.version,
    notes: update.body ?? null,
    signatur: result?.status === "ok" ? (result.data ?? "") : "",
  };
}

export const gleichesAngebot = (a: Angebot, b: Angebot): boolean =>
  a.version === b.version && a.notes === b.notes && a.signatur === b.signatur;

/** Lädt genau das bestätigte Paket über den Kern; der Aufrufer muss es schließen. */
export async function downloadUpdate(
  rid: number,
  signatur: string,
  fortschritt: (geladen: number, gesamt: number | null) => void,
): Promise<Resource> {
  const unlisten = await listen<{ geladen: number; gesamt: number | null }>(
    "lv-update-progress",
    ({ payload }) => fortschritt(payload.geladen, payload.gesamt),
  );
  try {
    const result = await commands.updateDownload(rid, signatur);
    if (result.status === "error") throw new Error(result.error);
    return new Resource(result.data);
  } finally {
    unlisten();
  }
}

/** So lange wartet ein Freigabeversuch höchstens auf den Kern. */
const FREIGABE_FRIST_MS = 5_000;
/** Nach dem Laden: So lange darf eine fremde Reservierung bestehen, ohne dass sie auffällt. */
const FREMDE_FRIST_MS = 10_000;

const warte = (ms: number) =>
  new Promise<null>((resolve) => {
    setTimeout(resolve, ms, null);
  });

/** Ergebnis oder `null` bei Fehler und nach Ablauf der Frist. */
const mitFrist = <T>(antwort: Promise<T>): Promise<T | null> =>
  Promise.race([antwort.catch(() => null), warte(FREIGABE_FRIST_MS)]);

/** Kennung der Reservierung, deren Freigabe aussteht (lva#1377). */
let offen: number | null = null;
const beobachter = new Set<() => void>();
const freigaben = new Map<number, Promise<boolean>>();
let eigene = 0;
/** Jüngste bekannte Kennung. Der Kern zählt hoch: Gibt es sie, bestehen ältere nicht mehr. */
let juengste = 0;

const setzeOffen = (versuch: number | null) => {
  if (offen === versuch) return;
  offen = versuch;
  beobachter.forEach((melde) => melde());
};
/** Betrifft nur diese Kennung: eine späte Antwort ändert nichts an einer neueren. */
const erledigt = (versuch: number) => {
  if (offen === versuch) setzeOffen(null);
};

/** Für `useSyncExternalStore`: die Reservierung, vor der gewarnt werden muss. */
export const offeneFreigabe = {
  abonnieren: (melde: () => void) => {
    beobachter.add(melde);
    return () => void beobachter.delete(melde);
  },
  lesen: () => offen,
};

/** Reservierung laut Kern; `undefined`, wenn er nicht antwortet. */
const reserviert = async (): Promise<number | null | undefined> => {
  const status = await mitFrist(commands.updateGateStatus());
  if (status?.status !== "ok") return undefined;
  const versuch = status.data?.reserviert ?? null;
  juengste = Math.max(juengste, versuch ?? 0);
  return versuch;
};

const freigeben = async (versuch: number): Promise<boolean> => {
  // Ein zweiter Versuch sofort: ein einzelner Aussetzer soll niemanden aufhalten.
  for (let i = 0; i < 2; i++) {
    const result = await mitFrist(commands.updateInstallAbort(versuch));
    if (
      result?.status === "ok" ||
      // Abgelaufen und neu vergeben, oder ihr Installer läuft und löst sie selbst.
      result?.error.code === "anderer_versuch" ||
      result?.error.code === "update_laeuft"
    ) {
      erledigt(versuch);
      return true;
    }
  }
  // Vielleicht kam nur die Antwort nicht an.
  const stand = await reserviert();
  // Ein alter Fehlschlag darf auch die Warnung vor einer neueren nie ersetzen.
  if (versuch < juengste || (stand !== undefined && stand !== versuch)) {
    erledigt(versuch);
    return true;
  }
  console.error("update_release_failed");
  setzeOffen(versuch);
  return false;
};

/**
 * Eigene Reservierung aufgeben und das Ergebnis prüfen. `false`: sie besteht noch, Aufnahme,
 * Vorlesen und Anruf bleiben gesperrt, und `offeneFreigabe` nennt sie.
 */
export function releaseUpdateInstallation(versuch: number): Promise<boolean> {
  let laufend = freigaben.get(versuch);
  if (!laufend) {
    laufend = freigeben(versuch).finally(() => freigaben.delete(versuch));
    freigaben.set(versuch, laufend);
  }
  return laufend;
}

/** Nach jeder Änderung der Sperre: Die Warnung endet, wenn der Kern sie nicht mehr kennt. */
export async function pruefeOffeneFreigabe(): Promise<void> {
  const versuch = offen;
  if (versuch === null) return;
  const stand = await reserviert();
  if (stand !== undefined && stand !== versuch) erledigt(versuch);
}

/**
 * Nach dem Laden der Seite: eine Reservierung, die niemand mehr weiterführt, sichtbar machen. Folgt
 * der Kennung, die der Kern jeweils meldet, bis keine mehr besteht oder die Warnung steht. Bleibt
 * eine Antwort aus, fragt sie weiter.
 */
export async function sucheVerwaisteReservierung(
  signal: AbortSignal,
): Promise<void> {
  let zuvor: number | null = null;
  while (!signal.aborted) {
    const versuch = await reserviert();
    // Die eigene und alles davor behandelt der Installationsweg dieses Fensters.
    if (signal.aborted || versuch === null || eigene >= (versuch ?? Infinity)) return;
    if (versuch !== undefined) {
      if (versuch === zuvor) {
        setzeOffen(versuch);
        return;
      }
      zuvor = versuch;
    }
    // Ein zweites Fenster sichert zwischen Reservieren und Installieren bis zu sieben Sekunden (lva#1367).
    await warte(FREMDE_FRIST_MS);
  }
}

/** Ergebnis ist die Kennung der Reservierung. Listener zuerst, dann atomar versuchen: auch ein fruehes Frei-Event geht nicht verloren. */
export async function beginUpdateInstallation(
  version: string,
  signal: AbortSignal,
): Promise<number> {
  if (offen !== null && !(await releaseUpdateInstallation(offen))) {
    throw new Error("update_freigabe");
  }
  let versuch = 0;
  await waitForUpdateGate(
    async () => {
      const result = await commands.updateInstallBegin(version);
      if (result.status === "ok") {
        versuch = result.data;
        eigene = versuch;
        juengste = Math.max(juengste, versuch);
        return "ok";
      }
      if (result.error.code !== "belegt") throw new Error(result.error.code);
      return "belegt";
    },
    (notify) =>
      listen<{ belegt: boolean }>("lv-update-gate", ({ payload }) => {
        if (!payload.belegt) notify();
      }),
    signal,
  );
  return versuch;
}
