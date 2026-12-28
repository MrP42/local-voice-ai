// lva#1256 (Befund 2): Beenden erst, wenn alle offenen Texte bestätigt sind.
// Der Kern hält „Beenden“ an (beenden.rs) und fragt hier nach: die Nummer der
// Anfrage kommt mit und geht mit der Antwort zurück. Ohne Bestätigung beendet er
// nie von selbst. Dasselbe Sichern läuft vor dem Installieren eines Updates,
// denn auch das beendet die App. Ab dem Sichern sind Eingaben gesperrt.
import { listen } from "@tauri-apps/api/event";
import { platform } from "@tauri-apps/plugin-os";
import { toast } from "sonner";

import { commands } from "@/bindings";
import { flushAllNotes } from "@/components/settings/meetings/notes/useNotesAutosave";
import i18n from "@/i18n";
import { sperreEingaben, type Sperre } from "@/lib/eingabeSperre";
import {
  mutationenOffen,
  mutationenStand,
  schliesseMutationenAb,
  verwirfMutationen,
  warteAufMutationen,
} from "@/lib/mutationen";
import { dokumentAblage } from "@/lib/reader/dokumentAblageApp";
import { appAblage } from "@/lib/reader/korrekturAblageApp";
import { getPageStateStore } from "@/lib/reader/pageStore";
import { useSettingsStore } from "@/stores/settingsStore";

/** So lange darf das Sichern dauern; der Kern wartet etwas länger (beenden.rs).
 *  Dauert das Umschreiben eines langen Diktats länger, gilt dieser Versuch als
 *  nicht gesichert: Die Person sieht den Hinweis, das Diktat läuft weiter, und
 *  „Erneut versuchen“ sichert sein Ergebnis mit. Eine Frist erst ab Diktat-Ende
 *  liefe in die Frist des Kerns. */
export const SICHERN_FRIST_MS = 7000;

/** So lange wartet das Sichern auf Verwerfbares (die Zwischenablage antwortet
 *  in Millisekunden); danach wird es fallen gelassen. */
const VERWERFEN_NACH_MS = 1500;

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

/** Dem Ergebnis einer Mutation Zeit geben, sich in der Ansicht anzuwenden. */
const ANWENDEN_MS = 50;

const einDurchgang = async (frist: number): Promise<boolean> => {
  // Zuerst die Ansichten: sie reihen ihr gebündeltes Sichern sofort ein, erst
  // dann warten die Ketten auf ihre Bestätigung.
  const ansichten = [...sicherer.keys()].map((s) => s().catch(() => false));
  const ergebnisse = await Promise.all([
    ...ansichten,
    getPageStateStore().flush(),
    appAblage.schreibeAlles(frist),
    dokumentAblage.schreibeAlles(frist),
    flushAllNotes(frist),
  ]);
  return ergebnisse.every(Boolean);
};

const nochOffen = () =>
  appAblage.ausstehend() ||
  dokumentAblage.ausstehend() ||
  [...sicherer.values()].some((offen) => offen());

/**
 * Alles Offene sichern; `true` erst, wenn alles bestätigt ist. Laufende
 * Mutationen werden abgewartet und ihr Ergebnis noch mitgesichert.
 */
export async function sichereOffenes(
  frist = SICHERN_FRIST_MS,
): Promise<boolean> {
  let vorbei = false;
  const alle = (async () => {
    while (!vorbei) {
      schliesseMutationenAb();
      const stand = mutationenStand();
      if (!(await einDurchgang(frist))) return false;
      if (mutationenOffen() || mutationenStand() !== stand) {
        const verwerfen = setTimeout(verwirfMutationen, VERWERFEN_NACH_MS);
        await warteAufMutationen();
        clearTimeout(verwerfen);
        await new Promise((r) => setTimeout(r, ANWENDEN_MS));
        continue;
      }
      // Nachzügler (Effekt des letzten Bildes, ein spätes Ergebnis): noch ein
      // Durchgang, sonst gälte als gesichert, was noch nicht geschrieben ist.
      await new Promise((r) => setTimeout(r, 0));
      if (!nochOffen() && !mutationenOffen()) return true;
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

/** Die Eingabesperre je Anfrage: der Abbruch einer Anfrage hebt nur ihre auf. */
const sperren = new Map<number, Sperre>();

const gibFrei = (nr: number) => {
  sperren.get(nr)?.frei();
  sperren.delete(nr);
};

/** Eine Anfrage beantworten. Jede neue Nummer sichert neu, auch während eine
 *  ältere noch sichert; beantwortet wird nur die aktuelle. */
async function beendenVersuchen(nr: number): Promise<void> {
  if (nr <= aktuelleNr) return;
  aktuelleNr = nr;
  schliesseMeldung();
  setzeVerlustfrage(null);
  const sperre = sperreEingaben();
  sperren.set(nr, sperre);
  const ok = await sichereOffenes();
  // Überholt, oder im Dialog des Kerns abgebrochen: nichts zu beantworten.
  if (nr !== aktuelleNr || !sperren.has(nr)) {
    gibFrei(nr);
    return;
  }
  let angenommen: boolean;
  try {
    angenommen = await commands.beendenAntworten(nr, ok);
  } catch {
    // Die Antwort kam nicht an: der Kern beendet nicht, die Person entscheidet.
    gibFrei(nr);
    zeigeHinweis(nr);
    return;
  }
  // Angenommen und gesichert: die Sperre bleibt, bis die App endet.
  if (ok && angenommen) {
    sperre.gesichert();
    return;
  }
  gibFrei(nr);
  // Überholt und gesichert: der Kern fragt selbst nach.
  if (!ok && nr === aktuelleNr) zeigeHinweis(nr);
}

/** Ist Strg+Q schon selbst belegt (Aufnahme, Vorlesen …)? Dann gehört die
 *  Taste dieser Belegung; der Hörer im Kern bekommt sie ebenfalls. */
const strgQBelegt = (): boolean =>
  Object.values(useSettingsStore.getState().settings?.bindings ?? {}).some(
    (belegung) => {
      const teile = (belegung?.current_binding ?? "")
        .toLowerCase()
        .split("+")
        .map((t) => t.trim().replace(/_(left|right)$|^(left|right) /, ""))
        .map((t) => (t === "control" ? "ctrl" : t));
      return (
        teile.length === 2 && teile.includes("ctrl") && teile.includes("q")
      );
    },
  );

/** Auf die Nachfrage des Kerns hören (einmal je Hauptfenster). */
export function installBeendenBruecke(): () => void {
  let weg = false;
  const angefragt = listen<number>(
    "app-beenden-angefragt",
    (e) => void beendenVersuchen(e.payload),
  );
  // Im Dialog des Kerns abgebrochen: die Sperre genau dieser Anfrage aufheben,
  // nicht die eines laufenden Updates.
  const abgebrochen = listen<number>("app-beenden-abgebrochen", (e) => {
    gibFrei(e.payload);
    if (e.payload !== aktuelleNr) return;
    schliesseMeldung();
    setzeVerlustfrage(null);
  });
  // Strg+Q (Windows, Linux): das rahmenlose Fenster hat kein Hauptmenü, das den
  // Beschleuniger tragen könnte; unter macOS übernimmt ihn das Menü (beenden.rs).
  const taste = (e: KeyboardEvent) => {
    // Nicht AltGr (meldet Strg+Alt; AltGr+Q ist auf deutschen Tastaturen „@“).
    if (!e.ctrlKey || e.altKey || e.metaKey || e.shiftKey || e.repeat) return;
    if (e.key.toLowerCase() !== "q") return;
    // Erst nach den übrigen Hörern: eine Tastenbelegungs-Aufnahme beansprucht
    // die Kombination für sich.
    setTimeout(() => {
      if (e.defaultPrevented) return;
      if (document.querySelector("[data-shortcut-recording]")) return;
      if (strgQBelegt()) return;
      void commands.beendenErneut().catch(() => undefined);
    }, 0);
  };
  const mitTaste = platform() !== "macos";
  if (mitTaste) window.addEventListener("keydown", taste);
  // Eine Anfrage, die vor dem Anmelden kam (Start, Neuladen), nachholen.
  void angefragt
    .then(async () => {
      const nr = await commands.beendenOffen();
      if (!weg && typeof nr === "number") void beendenVersuchen(nr);
    })
    .catch(() => undefined);
  return () => {
    weg = true;
    if (mitTaste) window.removeEventListener("keydown", taste);
    for (const un of [angefragt, abgebrochen])
      void un.then((off) => off()).catch(() => undefined);
  };
}
