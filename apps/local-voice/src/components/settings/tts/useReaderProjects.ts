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
  // Nur die jüngste Listenantwort zählt, und keine, solange noch eine neue
  // Reihenfolge gespeichert wird: eine alte Antwort darf sie nicht überschreiben.
  const loadSeq = useRef(0);
  const writing = useRef(0);
  const reload = useCallback(async () => {
    const n = ++loadSeq.current;
    const result = await commands.meetingFoldersList().catch(() => null);
    if (n !== loadSeq.current || writing.current > 0) return;
    if (result?.status === "ok") setFolders(() => result.data ?? []);
  }, [setFolders]);
  // Tauschvorgänge laufen nacheinander, jeder auf dem Stand des vorigen.
  const chain = useRef<Promise<void>>(Promise.resolve());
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
    (projectId: string, direction: -1 | 1) => {
      const step = async () => {
        // Getauscht wird mit dem sichtbaren Nachbarn; Ordner ohne sichtbares
        // Projekt bleiben, wo sie sind. Alles aus dem jüngsten Stand.
        const current = foldersRef.current;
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
        const next = swappedOrder(
          current.map((f) => f.id),
          ofProject.get(projectId)?.id ?? "",
          neighbor ? ofProject.get(neighbor)?.id : undefined,
        );
        if (!next) return;
        setFolders((prev) =>
          next
            .map((id) => prev.find((f) => f.id === id))
            .filter((f): f is Folder => f !== undefined),
        );
        writing.current += 1;
        try {
          const result = await commands.meetingFoldersReorder(next);
          if (result.status !== "ok")
            toast.error(folderErrorText(result.error, t));
        } finally {
          writing.current -= 1;
        }
      };
      chain.current = chain.current.then(step, step).then(() => {
        // Erst nach dem letzten Tausch neu laden und den anderen melden.
        if (writing.current > 0) return;
        meldeProjekte("projekte");
        void reload();
      });
      return chain.current;
    },
    [projekte, setFolders, reload, t],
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
