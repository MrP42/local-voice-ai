import { commands, type Folder } from "@/bindings";
import { meldeProjekte } from "./projekteBus";

/**
 * Eine Warteschlange für die Reihenfolge der Projekte (lva#1242, Codex 1337).
 *
 * „Gespräche“ und „Vorlesen“ sortieren dieselben Ordner, und `meeting_folders_reorder` schreibt
 * jedes Mal die ganze Reihenfolge. Rechnet jede Stelle aus ihrem eigenen Stand, überschreiben zwei
 * Tausche vom selben Ausgangsstand einander. Deshalb laufen alle Tausche hier nacheinander, und
 * jeder rechnet aus der frisch gelesenen Liste, nachdem der vorige gespeichert ist.
 *
 * Für Listenantworten: `standDerReihenfolge()` vor dem Laden merken und danach mit
 * `listeNochGueltig()` prüfen. Eine Antwort, die vor oder während eines Tauschs gelesen wurde,
 * ist alt und darf die Anzeige nicht zurücksetzen; nach dem letzten Tausch meldet die
 * Warteschlange „projekte“, und alle laden neu.
 */
export type TauschErgebnis =
  | { status: "ok"; folders: Folder[] }
  | { status: "error"; error: string }
  | { status: "unveraendert" };

let kette: Promise<unknown> = Promise.resolve();
let offen = 0;
let stand = 0;

export const standDerReihenfolge = () => stand;

export const listeNochGueltig = (gemerkt: number) =>
  offen === 0 && gemerkt === stand;

/**
 * Stellt einen Tausch hinten an. `berechne` bekommt die frisch gelesenen Ordner und liefert die
 * neue Reihenfolge der Kennungen oder `null`, wenn sich nichts ändert. `vorab` zeigt die neue
 * Reihenfolge sofort an, bevor sie gespeichert ist.
 */
export const reihenfolgeTauschen = (
  berechne: (folders: Folder[]) => string[] | null,
  vorab?: (folders: Folder[]) => void,
): Promise<TauschErgebnis> => {
  offen += 1;
  stand += 1;
  const schritt = async (): Promise<TauschErgebnis> => {
    const liste = await commands
      .meetingFoldersList()
      .catch((e: unknown) => ({ status: "error" as const, error: String(e) }));
    if (liste.status !== "ok") return { status: "error", error: liste.error };
    const folders = liste.data ?? [];
    const next = berechne(folders);
    if (!next) return { status: "unveraendert" };
    const geordnet = next
      .map((id) => folders.find((f) => f.id === id))
      .filter((f): f is Folder => f !== undefined);
    vorab?.(geordnet);
    const result = await commands
      .meetingFoldersReorder(next)
      .catch((e: unknown) => ({ status: "error" as const, error: String(e) }));
    return result.status === "ok"
      ? { status: "ok", folders: geordnet }
      : { status: "error", error: result.error };
  };
  const lauf = kette.then(schritt, schritt);
  kette = lauf.finally(() => {
    offen -= 1;
    stand += 1;
    // Erst nach dem letzten Tausch neu laden lassen, mit dem gespeicherten Stand.
    if (offen === 0) meldeProjekte("projekte");
  });
  return lauf;
};
