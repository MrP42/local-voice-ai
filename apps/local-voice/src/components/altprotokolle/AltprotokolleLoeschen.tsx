import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { commands } from "@/bindings";
import { useAltprotokollBefehl } from "@/lib/altprotokolle";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";

/** Die ausdrückliche Bestätigung vor dem endgültigen Löschen. `ids` sind genau
 *  die Sicherungen, die gezeigt wurden; später dazugekommene bleiben. */
export const AltprotokolleLoeschen: React.FC<{
  ids: string[] | null;
  onSchliessen: () => void;
}> = ({ ids, onSchliessen }) => {
  const { t } = useTranslation();
  const { laeuft, ausfuehren } = useAltprotokollBefehl();
  const loeschen = async () => {
    if (!ids) return;
    const fehler = await ausfuehren(() => commands.altprotokolleLoeschen(ids));
    if (fehler) toast.error(t("altprotokolle.loeschenFehler"));
    else toast.success(t("altprotokolle.geloescht"));
    onSchliessen();
  };
  return (
    <Dialog
      open={ids !== null}
      alert
      className="max-w-md"
      title={t("altprotokolle.bestaetigenTitel")}
      description={t("altprotokolle.bestaetigenText", {
        count: ids?.length ?? 0,
      })}
      closeLabel={t("altprotokolle.zurueck")}
      showCloseButton={false}
      contentFades={false}
      onOpenChange={onSchliessen}
      footer={
        <>
          <Button
            variant="danger"
            disabled={laeuft}
            onClick={() => void loeschen()}
          >
            {t("altprotokolle.endgueltig")}
          </Button>
          <Button variant="secondary" disabled={laeuft} onClick={onSchliessen}>
            {t("altprotokolle.zurueck")}
          </Button>
        </>
      }
    >
      {null}
    </Dialog>
  );
};
