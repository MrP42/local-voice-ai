// lva#1256: Ein Übersetzungsstart wird dem Kern angekündigt und dauerhaft
// festgehalten, BEVOR der Aufruf selbst abgeht. Ohne festgehaltene Absicht
// beginnt nichts; ein Abbruch entwertet genau sie.
import { commands } from "@/bindings";
import i18n from "@/i18n";

import type { OffenerStart } from "./offeneStarts";
import { uiSitzung } from "./sitzung";

/** Wie der Kern: der Start wurde zurückgenommen. */
export const ABGEBROCHEN = "transform_cancelled";

/** Der Stand hat sich zwischen Abfrage und Absicht bewegt: neu abfragen. */
const VERALTET = "translation_state_outdated";
const VERSUCHE = 3;

export type Absicht = { ok: true } | { ok: false; fehler: string };

/** Kennungen des Kerns für einen überholten Start in Worte fassen. */
export const startFehler = (fehler: string): string =>
  [
    VERALTET,
    "translation_view_outdated",
    "translation_start_without_intent",
  ].includes(fehler)
    ? i18n.t("tts.translationStatus.startOutdated")
    : fehler;

export async function beantrageStart(start: OffenerStart): Promise<Absicht> {
  const sitzung = await uiSitzung();
  let fehler = "";
  for (let versuch = 0; versuch < VERSUCHE; versuch += 1) {
    const basis = await commands.ttsCorrectionBase(
      start.seite,
      start.original,
      start.lang,
    );
    if (basis.status === "error") return { ok: false, fehler: basis.error };
    // Inzwischen abgebrochen: auch eine neue Absicht darf nicht mehr ran.
    if (start.widerrufen) return { ok: false, fehler: ABGEBROCHEN };
    // Vor der Absicht vermerken: geht nur ihre Antwort verloren, bleibt der
    // Stand bekannt, auf dem sie aufbaut.
    start.erwartet = basis.data?.stand ?? 0;
    const r = await commands.ttsTranslateIntent(
      start.seite,
      start.original,
      start.lang,
      start.jobId,
      start.erwartet,
      sitzung,
    );
    if (start.widerrufen) return { ok: false, fehler: ABGEBROCHEN };
    if (r.status === "ok") return { ok: true };
    fehler = r.error;
    if (fehler !== VERALTET) break;
  }
  return { ok: false, fehler: startFehler(fehler) };
}
