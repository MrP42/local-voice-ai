import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { commands, type Folder, type SuiteProjekt } from "@/bindings";
import { fehlerText } from "@/lib/projekte";
import { meldeProjekte, useProjekteMeldung } from "@/lib/projekteBus";
import { useMeetingsChanged } from "@/lib/meetingsBus";
import { folderErrorText } from "../meetings/search/FolderChips";
import { projectColor } from "../meetings/projects/overviewModel";
import { swappedOrder } from "../meetings/projects/projectModel";
import {
  listeNochGueltig,
  reihenfolgeTauschen,
  standDerReihenfolge,
} from "@/lib/ordnerReihenfolge";

/**
 * Die Projekte im Vorlesen, so wie „Gespräche“ sie zeigt (lva#1242): Reihenfolge
 * und Farbe kommen vom Besprechungsordner, der auf das Projekt zeigt
 * (lva#1211). Projekte ohne Ordner stehen dahinter, ohne Farbe und ohne Platz
 * in der Reihenfolge. Umbenennen wirkt im Backend auf Projekt und Ordner.
 */
export function useReaderProjects(
  projekte: SuiteProjekt[],
  neuLaden: () => Promise<void>,
  active: boolean,
) {
  const { t } = useTranslation();
  const [folders, setFoldersState] = useState<Folder[]>([]);
  // Stand für schnell hintereinander getauschte Zeilen (Alt+Pfeil gehalten).
  const foldersRef = useRef<Folder[]>([]);
  const setFolders = useCallback((next: (prev: Folder[]) => Folder[]) => {
    foldersRef.current = next(foldersRef.current);
    setFoldersState(foldersRef.current);
  }, []);
  // Nur die jüngste Listenantwort zählt, und keine, die vor oder während eines
  // Tauschs gelesen wurde (auch aus „Gespräche“): sie wäre alt (Codex 1337).
  const loadSeq = useRef(0);
  const geladen = useRef(false);
  const reload = useCallback(async () => {
    const n = ++loadSeq.current;
    const gemerkt = standDerReihenfolge();
    const result = await commands.meetingFoldersList().catch(() => null);
    if (n !== loadSeq.current || result?.status !== "ok") return;
    // Vor dem ersten Stand zählt jede Liste: besser alt als leer.
    if (geladen.current && !listeNochGueltig(gemerkt)) return;
    geladen.current = true;
    setFolders(() => result.data ?? []);
  }, [setFolders]);
  // `projekte` wechselt nach jedem Laden der Liste; das gleicht vorher Ordner
  // und Projekte an (ein neues Projekt hat dann seinen Ordner).
  useEffect(() => {
    if (active) void reload();
  }, [active, projekte, reload]);
  useMeetingsChanged(() => void reload());
  useProjekteMeldung("projekte", () => void reload());

  const folderOf = useMemo(() => {
    const out = new Map<string, Folder>();
    for (const f of folders) {
      if (f.projekt_id && !out.has(f.projekt_id)) out.set(f.projekt_id, f);
    }
    return out;
  }, [folders]);

  const sorted = useMemo(() => {
    const rank = (p: SuiteProjekt) => {
      const folder = folderOf.get(p.id);
      return folder ? folders.indexOf(folder) : folders.length;
    };
    return [...projekte].sort((a, b) => rank(a) - rank(b));
  }, [projekte, folders, folderOf]);

  /** Projekte mit Ordner: nur sie lassen sich sortieren. */
  const movable = useMemo(
    () => sorted.filter((p) => folderOf.has(p.id)).map((p) => p.id),
    [sorted, folderOf],
  );

  const colorOf = useCallback(
    (projectId: string) => {
      const folder = folderOf.get(projectId);
      return folder ? projectColor(folder.id, folder.color) : undefined;
    },
    [folderOf],
  );

  const move = useCallback(
    async (projectId: string, direction: -1 | 1) => {
      // Getauscht wird mit dem sichtbaren Nachbarn; Ordner ohne sichtbares
      // Projekt bleiben, wo sie sind. Gerechnet wird in der gemeinsamen
      // Warteschlange aus dem frisch gelesenen Stand (Codex 1337).
      const result = await reihenfolgeTauschen(
        (current) => {
          const ofProject = new Map<string, Folder>();
          for (const f of current) {
            if (f.projekt_id && !ofProject.has(f.projekt_id))
              ofProject.set(f.projekt_id, f);
          }
          const rank = (id: string) => {
            const folder = ofProject.get(id);
            return folder ? current.indexOf(folder) : current.length;
          };
          const order = projekte
            .map((p) => p.id)
            .filter((id) => ofProject.has(id))
            .sort((a, b) => rank(a) - rank(b));
          const neighbor = order[order.indexOf(projectId) + direction];
          return swappedOrder(
            current.map((f) => f.id),
            ofProject.get(projectId)?.id ?? "",
            neighbor ? ofProject.get(neighbor)?.id : undefined,
          );
        },
        (next) => setFolders(() => next),
      );
      if (result.status === "error")
        toast.error(folderErrorText(result.error, t));
    },
    [projekte, setFolders, t],
  );

  /** `null` = gespeichert, sonst der Fehlertext für die Eingabezeile. */
  const rename = useCallback(
    async (projectId: string, name: string): Promise<string | null> => {
      const result = await commands.projektUmbenennen(projectId, name);
      if (result.status !== "ok") {
        // Offene Umbenennung: die Anzeige oben in der Leiste lädt sie (Codex 1337).
        if (result.error.startsWith("projekte.conflict"))
          meldeProjekte("projekte");
        return result.error.startsWith("folder_")
          ? folderErrorText(result.error, t)
          : fehlerText(result.error, t);
      }
      meldeProjekte("projekte");
      await Promise.all([neuLaden(), reload()]);
      return null;
    },
    [neuLaden, reload, t],
  );

  return { projekte: sorted, movable, colorOf, move, rename };
}
