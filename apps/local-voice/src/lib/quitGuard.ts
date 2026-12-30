import { emit, listen } from "@tauri-apps/api/event";
import { exit } from "@tauri-apps/plugin-process";
import { toast } from "sonner";
import i18n from "@/i18n";
import { saveBeforeLeave } from "@/components/settings/meetings/notes/leaveGuard";
import {
  oberflaecheFreigeben,
  oberflaecheSperren,
} from "@/lib/sicherungssperre";
import { useVoiceCallStore } from "@/stores/voiceCallStore";

/** Zählt Versuche: nur der jüngste darf die Sperre aufheben oder auflegen. */
let versuch = 0;

/**
 * Der eine Weg, vor dem Ende der App alles zu sichern (Beenden und Installieren eines Updates): KI-Notizen und
 * Sprachgespräch zugleich, jedes mit eigener Frist unter der des Kerns. Was hängt oder scheitert, hält das andere
 * nicht auf. Währenddessen ist die Oberfläche gesperrt.
 *
 * `null` heißt gesichert: der Anruf ist beendet, die Sperre bleibt, bis die App endet oder `sicherungZuruecknehmen`
 * kommt. Sonst der Hinweis, was offen blieb: Sperre aufgehoben, der Anruf läuft weiter (lva#1367).
 */
export async function sichernVorEnde(): Promise<string | null> {
  const nr = ++versuch;
  oberflaecheSperren();
  const { sichern } = useVoiceCallStore.getState();
  const [notizen, gespraech] = await Promise.all([
    saveBeforeLeave().catch(() => false),
    sichern().catch(() => false),
  ]);
  // Überholt: ein neuer Versuch läuft oder dieser ist zurückgenommen, seine Antwort zählt nicht mehr.
  if (nr !== versuch) return i18n.t("voiceCall.fehler.beenden_offen");
  // Erst jetzt auflegen: scheitern die KI-Notizen, läuft der Anruf weiter.
  if (notizen && gespraech && useVoiceCallStore.getState().gesichertAuflegen())
    return null;
  sicherungZuruecknehmen();
  const offen = notizen ? [] : [i18n.t("meetings.enhanced.quitBlocked")];
  // Ohne Auflegen trotz guter Notizen ist im Gespräch wieder etwas offen.
  if (notizen || !gespraech)
    offen.push(i18n.t("voiceCall.fehler.beenden_offen"));
  return offen.join(" ");
}

/** Die App bleibt offen: Sperre aufheben. */
export function sicherungZuruecknehmen(): void {
  versuch++;
  oberflaecheFreigeben();
  useVoiceCallStore.getState().entsperren();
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
