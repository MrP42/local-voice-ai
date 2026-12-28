import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { commands, type Folder, type SuiteProjekt } from "@/bindings";
import { fehlerText } from "@/lib/projekte";
import { meldeProjekte, useProjekteMeldung } from "@/lib/projekteBus";
import { useMeetingsChanged } from "@/lib/meetingsBus";
import { folderErrorText } from "../meetings/search/FolderChips";
import { projectColor } from "../meetings/projects/overviewModel";
import { swappedOrder } from "../meetings/projects/projectModel";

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
  const [folders, setFolders] = useState<Folder[]>([]);
  const reload = useCallback(async () => {
    const result = await commands.meetingFoldersList().catch(() => null);
    if (result?.status === "ok") setFolders(result.data ?? []);
  }, []);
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
      // Projekt bleiben, wo sie sind.
      const neighbor = movable[movable.indexOf(projectId) + direction];
      const next = swappedOrder(
        folders.map((f) => f.id),
        folderOf.get(projectId)?.id ?? "",
        neighbor ? folderOf.get(neighbor)?.id : undefined,
      );
      if (!next) return;
      setFolders((prev) =>
        next
          .map((id) => prev.find((f) => f.id === id))
          .filter((f): f is Folder => f !== undefined),
      );
      const result = await commands.meetingFoldersReorder(next);
      if (result.status !== "ok") toast.error(folderErrorText(result.error, t));
      meldeProjekte("projekte");
    },
    [movable, folders, folderOf, t],
  );

  /** `null` = gespeichert, sonst der Fehlertext für die Eingabezeile. */
  const rename = useCallback(
    async (projectId: string, name: string): Promise<string | null> => {
      const result = await commands.projektUmbenennen(projectId, name);
      if (result.status !== "ok") {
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
