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

/** Ergebnis ist die Kennung der Reservierung. Listener zuerst, dann atomar versuchen: auch ein fruehes Frei-Event geht nicht verloren. */
export async function beginUpdateInstallation(
  version: string,
  signal: AbortSignal,
): Promise<number> {
  let versuch = 0;
  await waitForUpdateGate(
    async () => {
      const result = await commands.updateInstallBegin(version);
      if (result.status === "ok") {
        versuch = result.data;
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
