import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { TFunction } from "i18next";

/**
 * lva#1344: der eine Zugang zu den Aufnahmequellen des Backends (Paket K1).
 * Namen und Felder stehen nur hier; sobald `bindings.ts` die Befehle enthält,
 * wird allein diese Datei umgestellt.
 */

export interface Quelle {
  id: string;
  pfad: string;
  name: string;
  projekt_id: string | null;
  automatisch: boolean;
  ab_ms: number | null;
  dauerbestaetigt_ms: number | null;
}

export type Zustand =
  | "neu"
  | "vorhanden"
  | "papierkorb"
  | "in_warteschlange"
  | "nur_online"
  | "nicht_lesbar"
  | "vermutlich_vorhanden";

export interface Aufnahme {
  quelle_id: string | null;
  pfad: string;
  name: string;
  groesse: number | null;
  beginn_ms: number | null;
  zeitquelle: "metadaten" | "aenderungszeit" | null;
  dauer_ms: number | null;
  sha256: string | null;
  zustand: Zustand;
  meeting_id: string | null;
  titel: string | null;
}

export interface Bestand {
  aufnahmen: Aufnahme[];
  /** Vorschläge zum Zusammenlegen als Pfadlisten. */
  gruppen: string[][];
}

export interface Auswahl {
  pfad: string;
  sha256: string;
}

export interface Fortschritt {
  auftrag: string;
  phase: "bestand" | "hash" | "kopie";
  fertig: number;
  gesamt: number;
  bloecke: number;
}

export const quellenApi = {
  liste: async () =>
    (await invoke<Quelle[] | null>("meeting_sources_list")) ?? [],
  speichern: (quelle: Quelle) =>
    invoke<Quelle>("meeting_sources_save", { quelle }),
  entfernen: (id: string) => invoke<null>("meeting_sources_remove", { id }),
  bestand: (auftrag: string, ids: string[]) =>
    invoke<Bestand>("meeting_sources_scan", { auftrag, ids }),
  pruefen: (auftrag: string, pfade: string[]) =>
    invoke<Bestand>("meeting_sources_check", { auftrag, pfade }),
  abbrechen: (auftrag: string) =>
    invoke<boolean>("meeting_sources_cancel", { auftrag }),
  laden: (
    auftrag: string,
    auswahl: Auswahl[],
    projektId: string | null,
    zusammen: boolean,
    consentConfirmed: boolean,
  ) =>
    invoke<string[]>("meeting_sources_import", {
      auftrag,
      auswahl,
      projektId,
      zusammen,
      consentConfirmed,
    }),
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
