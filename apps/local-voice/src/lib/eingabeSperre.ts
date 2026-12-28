// lva#1256: Ab dem Sichern vor dem Beenden (oder dem Neustart nach einem Update)
// nimmt das Fenster keine Eingaben mehr an, bis die App endet oder der Vorgang
// abgebrochen wird. Was danach noch getippt würde, stünde nirgends.
// Jede Sperre hat ihre eigene Marke: aufheben kann sie nur, wer sie gesetzt hat.
import i18n from "@/i18n";

/** Tastatur und Zwischenablage auch an den Hörern von `window`/`document` vorbei:
 *  `inert` sperrt nur Fokus und Zeiger. */
const EREIGNISSE = [
  "keydown",
  "keypress",
  "keyup",
  "beforeinput",
  "paste",
  "cut",
  "drop",
  "contextmenu",
] as const;

/** Der Hinweis erscheint erst, wenn das Sichern spürbar dauert. */
const HINWEIS_NACH_MS = 400;

export type Sperre = {
  /** Diese Sperre aufheben, und nur diese. */
  frei: () => void;
  /** Gesichert: für diese Sperre braucht es keinen Hinweis mehr; sie bleibt. */
  gesichert: () => void;
};

/** Je Marke: ist gesichert, was sie schützt? */
const marken = new Map<symbol, boolean>();
let hinweis: HTMLElement | null = null;
let uhr: ReturnType<typeof setTimeout> | undefined;
let fokusVorher: HTMLElement | null = null;

const schlucke = (e: Event) => {
  e.preventDefault();
  e.stopImmediatePropagation();
};

/** Neben dem `body`, damit der Hinweis nicht selbst `inert` ist. */
const zeigeHinweis = () => {
  hinweis = document.createElement("div");
  hinweis.setAttribute("role", "status");
  hinweis.setAttribute("data-testid", "eingabe-sperre");
  hinweis.className =
    "fixed inset-0 z-[2147483647] flex items-center justify-center bg-black/30";
  const text = document.createElement("span");
  text.className =
    "rounded-md bg-background px-4 py-2 text-sm text-text shadow-lg";
  text.textContent = i18n.t("quit.saving");
  hinweis.append(text);
  document.documentElement.append(hinweis);
};

const sperren = () => {
  const aktiv = document.activeElement;
  fokusVorher =
    aktiv instanceof HTMLElement && aktiv !== document.body ? aktiv : null;
  document.body.inert = true;
  for (const name of EREIGNISSE) window.addEventListener(name, schlucke, true);
};

/** Der Hinweis steht, solange eine Sperre noch auf ihre Sicherung wartet. Ist
 *  alles gesichert, geht er; die Sperre bleibt (etwa während der Installation,
 *  deren Fortschritt sichtbar bleiben soll). */
const pruefeHinweis = () => {
  if ([...marken.values()].some((gesichert) => !gesichert)) {
    if (!hinweis && uhr === undefined)
      uhr = setTimeout(() => {
        uhr = undefined;
        zeigeHinweis();
      }, HINWEIS_NACH_MS);
    return;
  }
  clearTimeout(uhr);
  uhr = undefined;
  hinweis?.remove();
  hinweis = null;
};

const entsperren = () => {
  document.body.inert = false;
  for (const name of EREIGNISSE)
    window.removeEventListener(name, schlucke, true);
  if (fokusVorher?.isConnected) fokusVorher.focus();
  fokusVorher = null;
};

/** Eingaben sperren; die Rückgabe wirkt nur auf diese Sperre. */
export function sperreEingaben(): Sperre {
  const marke = Symbol();
  if (marken.size === 0) sperren();
  marken.set(marke, false);
  pruefeHinweis();
  return {
    frei: () => {
      if (!marken.delete(marke)) return;
      pruefeHinweis();
      if (marken.size === 0) entsperren();
    },
    gesichert: () => {
      if (!marken.has(marke)) return;
      marken.set(marke, true);
      pruefeHinweis();
    },
  };
}

export const eingabenGesperrt = () => marken.size > 0;
