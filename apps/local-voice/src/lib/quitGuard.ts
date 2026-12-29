import { emit, listen } from "@tauri-apps/api/event";
import { exit } from "@tauri-apps/plugin-process";
import type { TFunction } from "i18next";
import { toast } from "sonner";
import { saveBeforeLeave } from "@/components/settings/meetings/notes/leaveGuard";

/**
 * Beenden über das Symbol im Infobereich: Der Kern fragt (`beenden.rs`), hier
 * werden offene Entwürfe gesichert. Scheitert das, bleibt die App offen
 * (lva#1360).
 */
export function installQuitGuard(t: TFunction): () => void {
  const unlisten = listen("app-quit-requested", async () => {
    const gesichert = await saveBeforeLeave();
    if (!gesichert) {
      toast.error(t("meetings.enhanced.quitBlocked"), {
        id: "beenden-ungesichert",
        duration: 30_000,
        action: {
          label: t("meetings.enhanced.quitAnyway"),
          onClick: () => void exit(0),
        },
      });
    }
    await emit("app-quit-ready", gesichert);
  });
  return () => {
    void unlisten.then((fn) => fn());
  };
}
