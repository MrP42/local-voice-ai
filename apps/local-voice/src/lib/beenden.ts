// lva#1256 (Befund 2): Beenden erst, wenn alle offenen Texte bestätigt sind.
// Der Kern hält „Beenden“ aus dem Infobereich an (beenden.rs) und fragt hier
// nach; die Antwort geht mit `beendenAntworten` zurück. Dasselbe Sichern läuft
// vor dem Installieren eines Updates, denn auch das beendet die App.
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";

import { commands } from "@/bindings";
import i18n from "@/i18n";
import { appAblage } from "@/lib/reader/korrekturAblageApp";
import { getPageStateStore } from "@/lib/reader/pageStore";

/** So lange darf das Sichern dauern; der Kern wartet etwas länger (beenden.rs). */
export const SICHERN_FRIST_MS = 7000;

/** Sichert Ausstehendes einer Ansicht; `false`, wenn es nicht gelang. */
type Sicherer = () => Promise<boolean>;
const sicherer = new Set<Sicherer>();

/** Weitere ausstehende Schreibvorgänge anmelden (z. B. den Seitenstand). */
export const meldeSicherer = (s: Sicherer): (() => void) => {
  sicherer.add(s);
  return () => {
    sicherer.delete(s);
  };
};

/** Alles Offene sichern; `true` erst, wenn alles bestätigt ist. */
export async function sichereOffenes(
  frist = SICHERN_FRIST_MS,
): Promise<boolean> {
  // Zuerst die Ansichten: sie reihen ihr gebündeltes Sichern sofort ein, erst
  // dann wartet der Seitenspeicher auf seine Kette.
  const ansichten = [...sicherer].map((s) => s().catch(() => false));
  const alle = Promise.all([
    ...ansichten,
    getPageStateStore().flush(),
    appAblage.schreibeAlles(frist),
  ]).then((ergebnisse) => ergebnisse.every(Boolean));
  let zeit: ReturnType<typeof setTimeout> | undefined;
  const ablauf = new Promise<boolean>((resolve) => {
    zeit = setTimeout(() => resolve(false), frist);
  });
  try {
    return await Promise.race([alle, ablauf]);
  } finally {
    clearTimeout(zeit);
  }
}

let meldung: string | number | undefined;

let laufend: Promise<void> | null = null;
/** Ein Versuch zur Zeit: eine zweite Nachfrage hängt sich an den laufenden. */
const beendenVersuchen = (): Promise<void> =>
  (laufend ??= einVersuch().finally(() => {
    laufend = null;
  }));

const einVersuch = async (): Promise<void> => {
  if (meldung !== undefined) toast.dismiss(meldung);
  meldung = undefined;
  if (await sichereOffenes()) {
    await commands.beendenAntworten(true);
    return;
  }
  // Nicht beenden: der Kern hebt seine Frist auf und zeigt das Fenster.
  await commands.beendenAntworten(false);
  meldung = toast.error(i18n.t("quit.unsaved"), {
    description: i18n.t("quit.unsavedDetail"),
    duration: Number.POSITIVE_INFINITY,
    // Zwei Knöpfe unter dem Text, sonst bliebe für ihn keine Breite.
    classNames: { toast: "flex-wrap justify-end", content: "basis-[calc(100%-2.5rem)]" },
    action: {
      label: i18n.t("quit.retry"),
      onClick: () => void beendenVersuchen(),
    },
    // Ohne diesen Ausweg ließe sich die App bei vollem Datenträger nie beenden.
    cancel: {
      label: i18n.t("quit.anyway"),
      onClick: () => void commands.beendenAntworten(true),
    },
  });
};

/** Auf die Nachfrage des Kerns hören (einmal je Hauptfenster). */
export function installBeendenBruecke(): () => void {
  const un = listen("app-beenden-angefragt", () => void beendenVersuchen());
  return () => void un.then((off) => off()).catch(() => undefined);
}
