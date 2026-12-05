import type { TFunction } from "i18next";
import { toast } from "sonner";
import { commands } from "@/bindings";
import { notifyMeetingsChanged } from "@/lib/meetingsBus";
import { flushNotesFor } from "./notes/useNotesAutosave";

const pending = new Set<string>();

/** Y9: erst eigene Notizen sichern, dann verschieben; kein Entwurf wird verworfen. */
export async function trashMeeting(id: string, t: TFunction): Promise<boolean> {
  if (pending.has(id)) return false;
  pending.add(id);
  try {
    if (!(await flushNotesFor(id))) {
      toast.error(t("meetings.trash.notesFailed"));
      return false;
    }
    const result = await commands.meetingsTrash(id);
    if (result.status === "error") throw new Error("trash_failed");
    notifyMeetingsChanged();
    toast.success(t("meetings.trash.moved"), {
      id: `meeting-trash-${id}`,
      duration: 10000,
      action: {
        label: t("meetings.trash.undo"),
        onClick: () => {
          void (async () => {
            try {
              const restored = await commands.meetingsRestore(id);
              if (restored.status === "error") throw new Error("restore_failed");
              notifyMeetingsChanged();
              toast.success(t("meetings.trash.restored"));
            } catch {
              toast.error(t("meetings.trash.restoreFailed"));
            }
          })();
        },
      },
    });
    // Nach dem Entfernen der Zeile/des Menueausloesers ein sichtbares Ziel
    // waehlen; in der schmalen Ansicht ist die Modulleiste in der Schublade.
    requestAnimationFrame(() => {
      for (const id of ["meeting-trash-open", "sessions-open", "sessions-expand"]) {
        const target = document.querySelector<HTMLElement>(`[data-testid="${id}"]`);
        if (target?.getClientRects().length) {
          target.focus({ preventScroll: true });
          break;
        }
      }
    });
    return true;
  } catch {
    toast.error(t("meetings.trash.moveFailed"));
    return false;
  } finally {
    pending.delete(id);
  }
}
