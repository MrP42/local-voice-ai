import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import { FolderOpen } from "lucide-react";
import { toast } from "sonner";
import { fehlerText, klassenName } from "@/lib/projekte";
import { useVoiceCallStore } from "@/stores/voiceCallStore";
import { useProjekteStand } from "../projekte/useProjekte";
import { Dialog } from "../ui/Dialog";
import "../projekte/projektbereich.css";

/**
 * „In Projekt verschieben…“ (lva#1242 X6): Bestätigung für das Kontextmenü (Tastatur) und das Ziehen. Die
 * Zuordnung lässt sich nicht zurücknehmen, darum geschieht sie nie ohne diesen Schritt.
 */
export const InProjektDialog: React.FC<{
  gespraech: { id: string; title: string };
  /** Beim Ziehen das Ziel; aus dem Menü ist nichts vorbelegt. */
  vorwahl: string | null;
  onClose: () => void;
}> = ({ gespraech, vorwahl, onClose }) => {
  const { t } = useTranslation();
  const { projekte } = useProjekteStand();
  const hauptgespraech = useVoiceCallStore(
    (s) => s.mainConversationId === gespraech.id,
  );
  const [wahl, setWahl] = useState(vorwahl);
  const [busy, setBusy] = useState(false);
  const [fehler, setFehler] = useState<string | null>(null);
  const ziel = projekte.find((p) => p.id === wahl);

  const verschieben = async () => {
    if (!ziel || busy) return;
    setBusy(true);
    setFehler(null);
    try {
      await useVoiceCallStore.getState().moveToProject(gespraech.id, ziel.id);
      toast.success(
        t("projektRaum.verschieben.erfolg", { projekt: ziel.title }),
      );
      onClose();
    } catch (x) {
      setFehler(fehlerText(x, t));
      setBusy(false);
    }
  };

  return (
    <Dialog
      contentFades={false}
      open
      onOpenChange={(o) => !o && !busy && onClose()}
      title={t("projektRaum.verschieben.titel", { title: gespraech.title })}
      closeLabel={t("projektBereich.abbrechen")}
      footer={
        <>
          <button
            type="button"
            className="pb-btn pb-btn--pri"
            data-testid="verschieben-bestaetigen"
            disabled={!ziel || busy}
            onClick={() => void verschieben()}
          >
            {t("projektRaum.verschieben.bestaetigen")}
          </button>
          <button
            type="button"
            className="pb-btn"
            disabled={busy}
            onClick={onClose}
          >
            {t("projektBereich.abbrechen")}
          </button>
        </>
      }
    >
      <div
        className="pb-dlg"
        data-testid="verschieben-dialog"
        style={{ display: "grid", gap: 12 }}
      >
        {projekte.length === 0 ? (
          <p className="pb-note" style={{ margin: 0 }}>
            {t("projektRaum.verschieben.keine")}
          </p>
        ) : (
          <fieldset className="m-0 p-0 border-0 min-w-0">
            <legend className="sr-only">
              {t("projektRaum.verschieben.projekt")}
            </legend>
            {projekte.map((p) => (
              <label
                key={p.id}
                data-testid="verschieben-projekt"
                className={`flex items-center gap-2 min-h-[44px] px-2 rounded-md cursor-pointer text-sm ${wahl === p.id ? "bg-logo-primary/15" : "hover:bg-mid-gray/10"}`}
              >
                <input
                  type="radio"
                  name="verschieben-projekt"
                  checked={wahl === p.id}
                  onChange={() => setWahl(p.id)}
                />
                <FolderOpen className="w-4 h-4 shrink-0" aria-hidden="true" />
                <span className="flex-1 min-w-0 truncate">{p.title}</span>
                <span className="pb-chip">{klassenName(p.dataClass, t)}</span>
              </label>
            ))}
          </fieldset>
        )}
        <p className="pb-note" style={{ margin: 0 }}>
          {t("projektRaum.verschieben.folgen")}
        </p>
        {hauptgespraech && (
          <p className="pb-note" style={{ margin: 0 }}>
            {t("projektRaum.verschieben.hauptgespraech")}
          </p>
        )}
        {fehler && (
          <p
            role="alert"
            className="pb-banner pb-banner--warn"
            style={{ margin: 0 }}
          >
            {fehler}
          </p>
        )}
      </div>
    </Dialog>
  );
};
