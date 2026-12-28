// lva#1256: Jede neu geladene Ansicht meldet sich beim Kern an. Damit verfallen
// Startabsichten aus der Zeit davor, auch wenn ihr Aufruf erst später ankommt.
import { commands } from "@/bindings";

let laufend: Promise<number> | null = null;

/** Nummer dieser Ansicht; die Anmeldung geschieht einmal je Laden. */
export const uiSitzung = (): Promise<number> => {
  laufend ??= commands.ttsUiLoaded().then(
    (n) => (typeof n === "number" ? n : 0),
    () => {
      laufend = null;
      return 0;
    },
  );
  return laufend;
};
