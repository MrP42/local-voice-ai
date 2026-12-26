/**
 * Der eine Store für `state.json` im laufenden Programm (lva#530 I1, Codex
 * Runde 5 Nachtrag): Vorlesen (TtsSettings), Bibliothek (Anhängen, Zusammenführen,
 * Fassungen) und „Sprecher ersetzen“ schreiben alle über DIESELBE Kette, damit
 * kein fremder Schreiber eine gesicherte Rohfassung (`einfuegungen`) mit einem
 * älteren Stand überschreibt.
 *
 * Ein-/Ausgabe geht über Tauri, die Sicht auf die offene Seite hängt das
 * Vorlesen ein (`bindPageStateLive`). Ohne Vorlesen ist keine Seite offen.
 * Die Logik selbst steht in `pageState.ts` (ohne Tauri, per Node getestet).
 */
import { belegHolen } from "./seitenText";
import { commands } from "@/bindings";
import i18n from "@/i18n";
import {
  createPageStateStore,
  type PageStateLive,
  type PageStateStore,
  type RescueKind,
} from "./pageState";
import type { PasteLogEntry } from "./pasteLog";

const NO_VIEW: PageStateLive = {
  isLive: () => false,
  build: () => {
    throw new Error("keine offene Seite");
  },
};

let view: PageStateLive = NO_VIEW;
let commitListener: ((page: string, entries: PasteLogEntry[]) => void) | null =
  null;
let rescueListener: ((page: string, kind: RescueKind) => void) | null = null;
let store: PageStateStore | null = null;

/** Der Store des Programms; wird beim ersten Zugriff angelegt. */
export function getPageStateStore(): PageStateStore {
  store ??= createPageStateStore({
    io: {
      // Nach jedem Laden und Speichern holt die Oberfläche den Beleg des
      // gespeicherten Stands (lva#1242): Mit ihm darf Seitentext an Ziele
      // außerhalb dieses Rechners, wenn Rust ihn im Stand wiederfindet.
      load: async (page) => {
        const loaded = await commands.pageStateLoad(page).catch(() => null);
        if (!loaded || loaded.status !== "ok") return null;
        await belegHolen(page);
        return loaded.data ?? "";
      },
      save: async (page, json) => {
        const saved = await commands
          .pageStateSave(page, json)
          .catch(() => null);
        if (saved === null || saved.status !== "ok") return false;
        await belegHolen(page);
        return true;
      },
      // Ein verdrängter, nicht gespeicherter Stand wird eine eigene Fassung
      // (KI-Dokument der Seite, wie die übernommene alte Zusammenfassung); die
      // Seitendatei bleibt unberührt.
      saveCopy: async (page, text) => {
        const imported = await commands
          .bookAiDocumentImport(page, i18n.t("tts.pageUnsavedCopyTitle"), text)
          .catch(() => null);
        return imported !== null && imported.status === "ok";
      },
    },
    live: {
      isLive: (page) => view.isLive(page),
      build: () => view.build(),
    },
    onCommit: (page, entries) => commitListener?.(page, entries),
    onRescue: (page, kind) => rescueListener?.(page, kind),
  });
  return store;
}

/**
 * Das Vorlesen meldet die offene Seite an. Gibt die Abmeldung zurück (nur
 * die eigene Anmeldung wird gelöst, eine neuere bleibt bestehen).
 */
export function bindPageStateLive(
  next: PageStateLive,
  onCommit: (page: string, entries: PasteLogEntry[]) => void,
  onRescue?: (page: string, kind: RescueKind) => void,
): () => void {
  view = next;
  commitListener = onCommit;
  rescueListener = onRescue ?? null;
  return () => {
    if (view !== next) return;
    view = NO_VIEW;
    commitListener = null;
    rescueListener = null;
  };
}
