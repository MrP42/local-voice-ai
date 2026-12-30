import { listen } from "@tauri-apps/api/event";
import type { TFunction } from "i18next";
import {
  commands,
  type Auswahl,
  type Aufnahmequelle,
} from "../../../../bindings";

export type {
  Aufnahme,
  AutoStand,
  Auswahl,
  Bestand,
  Aufnahmequelle as Quelle,
  Zustand,
} from "../../../../bindings";

/** lva#1344: der eine Zugang der Oberfläche zu Aufnahmequellen und Import. */

export interface Fortschritt {
  auftrag: string;
  phase: "bestand" | "hash" | "kopie";
  fertig: number;
  gesamt: number;
  bloecke: number;
}

type Ergebnis<T> =
  { status: "ok"; data: T } | { status: "error"; error: string };

/** Fehlercodes des Backends kommen als Ausnahme an, siehe `fehlercode`. */
const wert = async <T>(aufruf: Promise<Ergebnis<T>>): Promise<T> => {
  const ergebnis = await aufruf;
  if (ergebnis.status === "error") throw ergebnis.error;
  return ergebnis.data;
};

export const quellenApi = {
  liste: async () => (await wert(commands.meetingSourcesList())) ?? [],
  speichern: (quelle: Aufnahmequelle) =>
    wert(commands.meetingSourcesSave(quelle)),
  entfernen: (id: string) => wert(commands.meetingSourcesRemove(id)),
  bestand: (auftrag: string, ids: string[]) =>
    wert(commands.meetingSourcesScan(auftrag, ids)),
  pruefen: (auftrag: string, pfade: string[]) =>
    wert(commands.meetingSourcesCheck(auftrag, pfade)),
  abbrechen: (auftrag: string) => commands.meetingSourcesCancel(auftrag),
  laden: (
    auftrag: string,
    auswahl: Auswahl[],
    projektId: string | null,
    zusammen: boolean,
    consentConfirmed: boolean,
  ) =>
    wert(
      commands.meetingSourcesImport(
        auftrag,
        auswahl,
        projektId,
        zusammen,
        consentConfirmed,
      ),
    ),
  automatik: (
    id: string,
    an: boolean,
    bestandLaden = false,
    bestaetigt = false,
  ) => wert(commands.meetingSourcesAutoSet(id, an, bestandLaden, bestaetigt)),
  autoStand: async () => (await commands.meetingSourcesAutoStatus()) ?? [],
  beiAutomatik: (callback: () => void) =>
    listen<string[]>("meeting-sources-auto", () => callback()),
  zwischenablage: () => wert(commands.meetingsClipboardRead()),
  textAnlegen: (title: string, text: string, consentConfirmed: boolean) =>
    wert(commands.meetingsImportText(title, text, consentConfirmed)),
  beiFortschritt: (callback: (f: Fortschritt) => void) =>
    listen<Fortschritt>("meeting-sources-progress", (e) => callback(e.payload)),
};

export const fehlercode = (error: unknown): string =>
  (typeof error === "string"
    ? error
    : error instanceof Error
      ? error.message
      : ""
  )
    .split(":")[0]
    .trim();

/** Codes mit eigenem Text; alle übrigen bekommen den allgemeinen Text. */
const FEHLER = new Set([
  "beschaeftigt",
  "bestand_geaendert",
  "nicht_lesbar",
  "nur_online",
  "ordner_im_ablauf",
  "ordner_zu_gross",
  "pfad_ungueltig",
  "projekt_fehlt",
  "quelle_fehlt",
  "quelle_ungueltig",
  "zeit_ungueltig",
  "kopie",
  "meetings_unavailable",
]);

export const fehlertext = (error: unknown, t: TFunction): string => {
  const code = fehlercode(error);
  return FEHLER.has(code)
    ? t(`meetings.importCenter.errors.${code}`)
    : t("meetings.importCenter.errors.unknown", { code: code || "–" });
};
