import type { TFunction } from "i18next";
import { toast } from "sonner";
import { commands } from "@/bindings";
import { notifyMeetingsChanged } from "@/lib/meetingsBus";

/** Y9: Entwuerfe bleiben beim Verschieben erhalten, auch fuer Rueckgaengig. */
export async function trashMeeting(id: string, t: TFunction): Promise<boolean> {
  try {
    const result = await commands.meetingsTrash(id);
    if (result.status === "error") throw new Error();
    notifyMeetingsChanged();
    toast.success(t("meetings.trash.moved"), {
      duration: 10000,
      action: {
        label: t("meetings.trash.undo"),
        onClick: () => {
          void restore();
        },
      },
    });
    return true;
  } catch {
    toast.error(t("meetings.trash.failed"));
    return false;
  }

  async function restore() {
    try {
      const result = await commands.meetingsRestore(id);
      if (result.status === "error") throw new Error();
      notifyMeetingsChanged();
      toast.success(t("meetings.trash.restored"));
    } catch {
      toast.error(t("meetings.trash.failed"));
    }
  }
}
