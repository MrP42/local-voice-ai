// lva#1256: EINE Schreibkette je KI-Dokument für die ganze App. Ein
// gescheitertes Sichern bleibt unter seinem eigenen Dokument vorgemerkt, auch
// wenn danach ein anderes bearbeitet und gesichert wird, und das Beenden gilt
// erst als gesichert, wenn alle Ketten sauber sind.
import { toast } from "sonner";

import { commands } from "@/bindings";
import { kiErrorText } from "@/components/settings/tts/kidocs/kiFehler";
import i18n from "@/i18n";

import { leseMitVorrang, schreibKetten } from "./korrekturAblage";

export type DokumentSchluessel = { seite: string; id: string };

type Gespeichert = (schluessel: DokumentSchluessel, wert: string) => void;

const hoerer = new Set<Gespeichert>();

/** Dokument oder Seite gibt es im Kern nicht mehr (`book_ai/store.rs`,
 *  `library_layout::meldung_fehlt`): dieses Schreiben gelingt nie. Alles andere
 *  (voller Datenträger, verschobene Seite) wird wiederholt. */
const gibtEsNichtMehr = (fehler: string) =>
  fehler === "book_ai:document_missing" ||
  fehler.startsWith("Seite nicht gefunden:");

export const dokumentAblage = schreibKetten<DokumentSchluessel>(
  (k) => JSON.stringify([k.seite, k.id]),
  async (k, wert) => {
    const r = await commands.bookAiDocumentUpdate(k.seite, k.id, null, wert);
    return r.status === "ok"
      ? { ok: true }
      : {
          ok: false,
          fehler: r.error,
          endgueltig: gibtEsNichtMehr(r.error),
        };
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
    // Der Text geht nicht still verloren: er lässt sich noch kopieren.
    entfallen: (k, wert) => {
      toast.error(i18n.t("tts.kiDocs.gone"), {
        id: `tts-dokument-ablage-${k.id}`,
        duration: Number.POSITIVE_INFINITY,
        action: {
          label: i18n.t("tts.kiDocs.goneCopy"),
          onClick: () => void navigator.clipboard?.writeText(wert),
        },
      });
    },
  },
);

/** Neuester Text eines KI-Dokuments: Ungeschriebenes vor dem Kern. */
export const leseDokument = async (
  k: DokumentSchluessel,
): Promise<string | null> =>
  leseMitVorrang(dokumentAblage, k, async () => {
    const r = await commands.bookAiDocumentText(k.seite, k.id);
    return r.status === "ok" ? r.data : null;
  });

/** Vor einem Weg, der im Kern liest (Export): erst schreiben. `false`, wenn
 *  danach noch etwas offen ist. */
export const sichereDokument = async (
  k: DokumentSchluessel,
): Promise<boolean> => {
  if (dokumentAblage.offen(k) === null) return true;
  await dokumentAblage.schreibeAlles(7000);
  return dokumentAblage.offen(k) === null;
};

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
