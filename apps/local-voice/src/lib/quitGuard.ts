import { emit, listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import i18n from "@/i18n";
import {
  hatOffeneEntwuerfe,
  saveBeforeLeave,
} from "@/components/settings/meetings/notes/leaveGuard";

/** Kennung der Meldung nach gescheitertem Sichern. */
const MELDUNG = "beenden-ungesichert";

/** Der Versuch, für den gerade gesichert wird. */
let aktiv: number | null = null;

/** Der letzte Versuch, der nicht sichern konnte. */
let ungesichert: { nummer: number; grund: string; gezeigt: boolean } | null =
  null;

function meldungSchliessen(): void {
  if (ungesichert?.gezeigt) toast.dismiss(MELDUNG);
  ungesichert = null;
}

/**
 * Nach jeder neuen Eingabe aufrufen, die verloren gehen kann: „Ohne Sichern
 * beenden“ galt nur dem Stand, zu dem die Meldung erschien (lva#1375).
 */
export function verzichtEntwerten(): void {
  if (!ungesichert) return;
  const { nummer } = ungesichert;
  meldungSchliessen();
  void emit("app-quit-invalidated", { nummer });
}

/**
 * Beenden über das Symbol im Infobereich (`beenden.rs`). Hier wird nur
 * gesichert, gemeldet und um den Verzicht gebeten; ob die App endet, entscheidet
 * allein der Kern. Alles trägt die Nummer des Versuchs.
 *
 * - `app-quit-requested` n: sichern, dann genau eine `app-quit-ready`
 * - `app-quit-held` n: Antwort „nicht gesichert“ angenommen, Meldung zeigen
 * - `app-quit-released` n: Versuch vorbei, die App bleibt offen
 *
 * Geht `released` verloren, sagt `commands.quitAttempt()`, ob der Versuch noch läuft.
 */
export function installQuitGuard(): () => void {
  const hoerer = [
    listen<number>("app-quit-requested", async ({ payload: nummer }) => {
      meldungSchliessen();
      aktiv = nummer;
      // Eingaben während des Sicherns zählen als ungesichert.
      const gesichert = (await saveBeforeLeave()) && !hatOffeneEntwuerfe();
      // Inzwischen zurückgenommen oder überholt: das Ergebnis gilt niemandem mehr.
      if (aktiv !== nummer) return;
      aktiv = null;
      if (!gesichert) {
        const grund = i18n.t("meetings.enhanced.quitBlocked");
        ungesichert = { nummer, grund, gezeigt: false };
      }
      await emit("app-quit-ready", { nummer, gesichert });
    }),
    listen<number>("app-quit-held", ({ payload: nummer }) => {
      if (ungesichert?.nummer !== nummer) return;
      ungesichert.gezeigt = true;
      toast.error(ungesichert.grund, {
        id: MELDUNG,
        duration: 30_000,
        action: {
          label: i18n.t("meetings.enhanced.quitAnyway"),
          onClick: () => {
            if (ungesichert?.nummer !== nummer) return;
            void emit("app-quit-discard", { nummer });
          },
        },
      });
    }),
    listen<number>("app-quit-released", ({ payload: nummer }) => {
      if (aktiv === nummer) aktiv = null;
      if (ungesichert?.nummer === nummer) meldungSchliessen();
    }),
  ];
  return () => {
    hoerer.forEach((h) => void h.then((fn) => fn()));
  };
}
