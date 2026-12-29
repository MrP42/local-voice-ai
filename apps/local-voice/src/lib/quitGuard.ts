import { emit, listen } from "@tauri-apps/api/event";
import { exit } from "@tauri-apps/plugin-process";
import { toast } from "sonner";
import i18n from "@/i18n";
import { saveBeforeLeave } from "@/components/settings/meetings/notes/leaveGuard";
import { useVoiceCallStore } from "@/stores/voiceCallStore";

/**
 * Der eine Weg, vor dem Ende der App alles zu sichern (Beenden und Installieren
 * eines Updates): KI-Notizen und Sprachgespräch zugleich, jedes mit eigener
 * Frist unter der des Kerns. Was hängt oder scheitert, hält das andere nicht
 * auf. `null` heißt gesichert, sonst der Hinweis, was offen blieb (lva#1367).
 */
export async function sichernVorEnde(): Promise<string | null> {
  const [notizen, gespraech] = await Promise.all([
    saveBeforeLeave().catch(() => false),
    useVoiceCallStore
      .getState()
      .vorBeenden()
      .catch(() => false),
  ]);
  const offen = [
    ...(notizen ? [] : [i18n.t("meetings.enhanced.quitBlocked")]),
    ...(gespraech ? [] : [i18n.t("voiceCall.fehler.beenden_offen")]),
  ];
  return offen.length > 0 ? offen.join(" ") : null;
}

/**
 * Beenden über das Symbol im Infobereich: Der Kern fragt (`beenden.rs`), hier
 * werden offene Entwürfe gesichert. Scheitert das, bleibt die App offen
 * (lva#1360). Die Antwort trägt die Nummer der Frage, damit eine verspätete
 * keine spätere Frage beantwortet.
 */
export function installQuitGuard(): () => void {
  const unlisten = listen<number>("app-quit-requested", async (event) => {
    // Genau eine Antwort je Frage: der Kern nimmt die erste.
    const offen = await sichernVorEnde();
    const gesichert = offen === null;
    if (!gesichert) {
      toast.error(offen, {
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
