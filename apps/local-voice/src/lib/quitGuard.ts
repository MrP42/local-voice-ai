import { emit, listen } from "@tauri-apps/api/event";
import { exit } from "@tauri-apps/plugin-process";
import { toast } from "sonner";
import i18n from "@/i18n";
import { saveBeforeLeave } from "@/components/settings/meetings/notes/leaveGuard";

/**
 * Beenden über das Symbol im Infobereich: Der Kern fragt (`beenden.rs`), hier
 * werden offene Entwürfe gesichert. Scheitert das, bleibt die App offen
 * (lva#1360). Die Antwort trägt die Nummer der Frage, damit eine verspätete
 * keine spätere Frage beantwortet.
 */
export function installQuitGuard(): () => void {
  const unlisten = listen<number>("app-quit-requested", async (event) => {
    const gesichert = await saveBeforeLeave();
    if (!gesichert) {
      toast.error(i18n.t("meetings.enhanced.quitBlocked"), {
        id: "beenden-ungesichert",
        duration: 30_000,
        action: {
          label: i18n.t("meetings.enhanced.quitAnyway"),
          onClick: () => void exit(0),
        },
      });
    }
    await emit("app-quit-ready", { nummer: event.payload, gesichert });
  });
  return () => {
    void unlisten.then((fn) => fn());
  };
}
