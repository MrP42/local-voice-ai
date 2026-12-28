// lva#1256 (Befund 2): Beenden erst, wenn alle offenen Texte bestätigt sind.
// Der Kern hält „Beenden“ an (beenden.rs) und fragt hier nach: die Nummer der
// Anfrage kommt mit und geht mit der Antwort zurück. Ohne Bestätigung beendet er
// nie von selbst. Dasselbe Sichern läuft vor dem Installieren eines Updates,
// denn auch das beendet die App. Ab dem Sichern sind Eingaben gesperrt.
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";

import { commands } from "@/bindings";
import { flushAllNotes } from "@/components/settings/meetings/notes/useNotesAutosave";
import i18n from "@/i18n";
import { gibEingabenFrei, sperreEingaben } from "@/lib/eingabeSperre";
import { appAblage } from "@/lib/reader/korrekturAblageApp";
import { getPageStateStore } from "@/lib/reader/pageStore";

/** So lange darf das Sichern dauern; der Kern wartet etwas länger (beenden.rs). */
export const SICHERN_FRIST_MS = 7000;

/** Sichert Ausstehendes einer Ansicht; `false`, wenn es nicht gelang. */
type Sicherer = () => Promise<boolean>;
/** Je Sicherer: ist (inzwischen wieder) etwas offen? */
const sicherer = new Map<Sicherer, () => boolean>();

/** Weitere ausstehende Schreibvorgänge anmelden (z. B. den Seitenstand). */
export const meldeSicherer = (
  s: Sicherer,
  offen: () => boolean = () => false,
): (() => void) => {
  sicherer.set(s, offen);
  return () => {
    sicherer.delete(s);
  };
};

const einDurchgang = async (frist: number): Promise<boolean> => {
  // Zuerst die Ansichten: sie reihen ihr gebündeltes Sichern sofort ein, erst
  // dann wartet der Seitenspeicher auf seine Kette.
  const ansichten = [...sicherer.keys()].map((s) => s().catch(() => false));
  const ergebnisse = await Promise.all([
    ...ansichten,
    getPageStateStore().flush(),
    appAblage.schreibeAlles(frist),
    flushAllNotes(frist),
  ]);
  return ergebnisse.every(Boolean);
};

const nochOffen = () =>
  appAblage.ausstehend() || [...sicherer.values()].some((offen) => offen());

/** Alles Offene sichern; `true` erst, wenn alles bestätigt ist. */
export async function sichereOffenes(
  frist = SICHERN_FRIST_MS,
): Promise<boolean> {
  let vorbei = false;
  const alle = (async () => {
    while (!vorbei) {
      if (!(await einDurchgang(frist))) return false;
      // Nachzügler (Effekt des letzten Bildes, ein spätes Ergebnis): noch ein
      // Durchgang, sonst gälte als gesichert, was noch nicht geschrieben ist.
      await new Promise((r) => setTimeout(r, 0));
      if (!nochOffen()) return true;
    }
    return false;
  })().catch(() => false);
  let zeit: ReturnType<typeof setTimeout> | undefined;
  const ablauf = new Promise<boolean>((resolve) => {
    zeit = setTimeout(() => resolve(false), frist);
  });
  try {
    return await Promise.race([alle, ablauf]);
  } finally {
    vorbei = true;
    clearTimeout(zeit);
  }
}

/**
 * Eingaben sperren und alles sichern. Bei `false` ist schon wieder freigegeben;
 * bei `true` bleibt die Sperre, bis die App endet oder `freigeben` gerufen wird.
 */
export async function sichereGesperrt(): Promise<{
  ok: boolean;
  freigeben: () => void;
}> {
  const freigeben = sperreEingaben();
  const ok = await sichereOffenes();
  if (!ok) freigeben();
  return { ok, freigeben };
}

/** Der aktuelle Versuch; ältere werden nicht mehr beantwortet. */
let aktuelleNr = 0;
let meldung: string | number | undefined;

/** Offene Verlustwarnung zu „Trotzdem beenden“: die Nummer ihres Versuchs. */
let verlustNr: number | null = null;
const beobachter = new Set<() => void>();
const setzeVerlustfrage = (nr: number | null) => {
  verlustNr = nr;
  for (const b of [...beobachter]) b();
};

export const verlustfrage = {
  subscribe: (b: () => void) => {
    beobachter.add(b);
    return () => {
      beobachter.delete(b);
    };
  },
  get: () => verlustNr,
};

const schliesseMeldung = () => {
  if (meldung !== undefined) toast.dismiss(meldung);
  meldung = undefined;
};

const zeigeHinweis = (nr: number) => {
  schliesseMeldung();
  meldung = toast.error(i18n.t("quit.unsaved"), {
    description: i18n.t("quit.unsavedDetail"),
    duration: Number.POSITIVE_INFINITY,
    // Zwei Knöpfe unter dem Text, sonst bliebe für ihn keine Breite.
    classNames: {
      toast: "flex-wrap justify-end",
      content: "basis-[calc(100%-2.5rem)]",
    },
    action: {
      label: i18n.t("quit.retry"),
      // Neue Anfrage beim Kern, mit neuer Nummer und neuer Frist.
      onClick: () =>
        void commands.beendenErneut().catch(() => zeigeHinweis(nr)),
    },
    // Ohne diesen Ausweg ließe sich die App bei vollem Datenträger nie beenden.
    cancel: {
      label: i18n.t("quit.anyway"),
      onClick: () => setzeVerlustfrage(nr),
    },
  });
};

/** Verlustwarnung bestätigt: beenden, sofern es noch derselbe Versuch ist. */
export async function bestaetigeVerlust(): Promise<void> {
  const nr = verlustNr;
  setzeVerlustfrage(null);
  if (nr === null || nr !== aktuelleNr) return;
  try {
    await commands.beendenTrotzdem(nr);
  } catch {
    zeigeHinweis(nr);
  }
}

/** Verlustwarnung abgebrochen: der Hinweis bleibt erreichbar. */
export function brichVerlustAb(): void {
  const nr = verlustNr;
  if (nr === null) return;
  setzeVerlustfrage(null);
  if (nr === aktuelleNr) zeigeHinweis(nr);
}

/** Eine Anfrage beantworten. Jede neue Nummer sichert neu, auch während eine
 *  ältere noch sichert; beantwortet wird nur die aktuelle. */
async function beendenVersuchen(nr: number): Promise<void> {
  if (nr <= aktuelleNr) return;
  aktuelleNr = nr;
  schliesseMeldung();
  setzeVerlustfrage(null);
  const { ok, freigeben } = await sichereGesperrt();
  if (nr !== aktuelleNr) {
    freigeben();
    return;
  }
  let angenommen: boolean;
  try {
    angenommen = await commands.beendenAntworten(nr, ok);
  } catch {
    // Die Antwort kam nicht an: der Kern beendet nicht, die Person entscheidet.
    freigeben();
    zeigeHinweis(nr);
    return;
  }
  // Angenommen und gesichert: die Sperre bleibt, bis die App endet.
  if (ok && angenommen) return;
  freigeben();
  // Überholt und gesichert: der Kern fragt selbst nach.
  if (!ok && nr === aktuelleNr) zeigeHinweis(nr);
}

/** Auf die Nachfrage des Kerns hören (einmal je Hauptfenster). */
export function installBeendenBruecke(): () => void {
  let weg = false;
  const angefragt = listen<number>(
    "app-beenden-angefragt",
    (e) => void beendenVersuchen(e.payload),
  );
  // Im Dialog des Kerns abgebrochen: Eingaben wieder frei.
  const abgebrochen = listen("app-beenden-abgebrochen", () => {
    gibEingabenFrei();
    schliesseMeldung();
    setzeVerlustfrage(null);
  });
  // Eine Anfrage, die vor dem Anmelden kam (Start, Neuladen), nachholen.
  void angefragt
    .then(async () => {
      const nr = await commands.beendenOffen();
      if (!weg && typeof nr === "number") void beendenVersuchen(nr);
    })
    .catch(() => undefined);
  return () => {
    weg = true;
    for (const un of [angefragt, abgebrochen])
      void un.then((off) => off()).catch(() => undefined);
  };
}
