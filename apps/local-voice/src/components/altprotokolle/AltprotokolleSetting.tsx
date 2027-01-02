import { useState } from "react";
import { useTranslation } from "react-i18next";
import { open } from "@tauri-apps/plugin-dialog";
import { toast } from "sonner";
import { commands } from "@/bindings";
import { useAltprotokollBefehl, useAltprotokolle } from "@/lib/altprotokolle";
import { Button } from "../ui/Button";
import { SettingContainer } from "../ui/SettingContainer";
import { AltprotokolleLoeschen } from "./AltprotokolleLoeschen";

/** Gesicherte alte Protokolle lesen oder löschen; ohne Sicherungen unsichtbar. */
export const AltprotokolleSetting: React.FC = () => {
  const { t } = useTranslation();
  const stand = useAltprotokolle();
  const { laeuft, ausfuehren } = useAltprotokollBefehl();
  const [loeschen, setLoeschen] = useState<string[] | null>(null);
  const ids = (stand?.sicherungen ?? []).map((s) => s.id);
  if (ids.length === 0 && loeschen === null) return null;

  const wiederherstellen = async () => {
    const ziel = await open({ directory: true, multiple: false }).catch(
      () => null,
    );
    if (typeof ziel !== "string") return;
    const fehler = await ausfuehren(() =>
      commands.altprotokolleWiederherstellen(ziel),
    );
    if (fehler)
      toast.error(t("altprotokolle.wiederherstellenFehler"), {
        description: t(`altprotokolle.grund.${fehler}`),
      });
    else toast.success(t("altprotokolle.wiederhergestellt"));
  };

  return (
    <>
      <SettingContainer
        title={t("altprotokolle.titel", { count: ids.length })}
        description={t("altprotokolle.beschreibung")}
        descriptionMode="inline"
        grouped
        layout="stacked"
      >
        <div className="flex flex-wrap gap-2" data-testid="altprotokolle">
          <Button disabled={laeuft} onClick={() => void wiederherstellen()}>
            {t("altprotokolle.wiederherstellen")}
          </Button>
          <Button
            variant="danger-ghost"
            disabled={laeuft}
            onClick={() => setLoeschen(ids)}
          >
            {t("altprotokolle.loeschen")}
          </Button>
        </div>
      </SettingContainer>
      <AltprotokolleLoeschen
        ids={loeschen}
        onSchliessen={() => setLoeschen(null)}
      />
    </>
  );
};
