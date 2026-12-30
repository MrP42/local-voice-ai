import { Resource } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { commands } from "../../bindings";
import { waitForUpdateGate } from "./updatePolicy";

/** Lädt über den Kern; das Paket muss der Aufrufer schließen. */
export async function downloadUpdate(
  rid: number,
  fortschritt: (geladen: number, gesamt: number | null) => void,
): Promise<Resource> {
  const unlisten = await listen<{ geladen: number; gesamt: number | null }>(
    "lv-update-progress",
    ({ payload }) => fortschritt(payload.geladen, payload.gesamt),
  );
  try {
    const result = await commands.updateDownload(rid);
    if (result.status === "error") throw new Error(result.error);
    return new Resource(result.data);
  } finally {
    unlisten();
  }
}

/** Eine Freigabe der Installationssperre ist gescheitert und steht noch aus. */
let freigabeOffen = false;
let freigabe: Promise<boolean> | null = null;

const freigeben = async (): Promise<boolean> => {
  // Ein zweiter Versuch sofort: ein einzelner Aussetzer soll niemanden aufhalten.
  for (let versuch = 0; versuch < 2; versuch++) {
    const result = await commands.updateInstallAbort().catch(() => null);
    if (result?.status === "ok") {
      freigabeOffen = false;
      return true;
    }
  }
  console.error("update_release_failed");
  freigabeOffen = true;
  return false;
};

/**
 * Installationssperre im Kern lösen und das Ergebnis prüfen (lva#1377). `false`:
 * sie besteht noch, Aufnahme, Vorlesen und Anruf bleiben gesperrt.
 */
export function releaseUpdateInstallation(): Promise<boolean> {
  freigabe ??= freigeben().finally(() => {
    freigabe = null;
  });
  return freigabe;
}

/** Wie oben, aber nur, wenn eine Freigabe aussteht: nie die Sperre einer neuen Installation. */
export const retryPendingRelease = async (): Promise<boolean> =>
  !freigabeOffen || releaseUpdateInstallation();

/** Listener zuerst, dann atomar versuchen: auch ein fruehes Frei-Event geht nicht verloren. */
export async function beginUpdateInstallation(
  version: string,
  signal: AbortSignal,
): Promise<void> {
  if (!(await retryPendingRelease())) throw new Error("update_freigabe");
  return waitForUpdateGate(
    async () => {
      const result = await commands.updateInstallBegin(version);
      if (result.status === "ok") return "ok";
      if (result.error.code !== "belegt") throw new Error(result.error.code);
      return "belegt";
    },
    (notify) =>
      listen<{ belegt: boolean }>("lv-update-gate", ({ payload }) => {
        if (!payload.belegt) notify();
      }),
    signal,
  );
}
