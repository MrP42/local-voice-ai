// lva#1256: EINE Schreibkette je KI-Dokument für die ganze App. Ein
// gescheitertes Sichern bleibt unter seinem eigenen Dokument vorgemerkt, auch
// wenn danach ein anderes bearbeitet und gesichert wird, und das Beenden gilt
// erst als gesichert, wenn alle Ketten sauber sind.
import { toast } from "sonner";

import { commands } from "@/bindings";
import { kiErrorText } from "@/components/settings/tts/kidocs/kiDocs";
import i18n from "@/i18n";

import { schreibKetten } from "./korrekturAblage";

export type DokumentSchluessel = { seite: string; id: string };

type Gespeichert = (schluessel: DokumentSchluessel, wert: string) => void;

const hoerer = new Set<Gespeichert>();

export const dokumentAblage = schreibKetten<DokumentSchluessel>(
  (k) => JSON.stringify([k.seite, k.id]),
  async (k, wert) => {
    const r = await commands.bookAiDocumentUpdate(k.seite, k.id, null, wert);
    return r.status === "ok" ? { ok: true } : { ok: false, fehler: r.error };
  },
  {
    gespeichert: (k, wert) => {
      for (const h of hoerer) h(k, wert);
    },
    // Eine Meldung je Dokument, solange die Wiederholungen scheitern.
    fehler: (k, meldung) =>
      toast.error(kiErrorText(meldung, i18n.t.bind(i18n)), {
        id: `tts-dokument-ablage-${k.id}`,
      }),
  },
);

/** Meldet jedes gelungene Schreiben; gibt die Abmeldung zurück. */
export const beiDokumentGespeichert = (h: Gespeichert): (() => void) => {
  hoerer.add(h);
  return () => {
    hoerer.delete(h);
  };
};

if (typeof window !== "undefined") {
  const sofort = () => dokumentAblage.jetzt();
  window.addEventListener("pagehide", sofort);
  window.addEventListener("beforeunload", sofort);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") sofort();
  });
}
