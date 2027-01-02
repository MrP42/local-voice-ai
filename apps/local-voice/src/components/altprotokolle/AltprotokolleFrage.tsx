import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { commands } from "@/bindings";
import { useAltprotokollBefehl, useAltprotokolle } from "@/lib/altprotokolle";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { AltprotokolleLoeschen } from "./AltprotokolleLoeschen";

/**
 * Meldet je Start einmal, was mit alten Protokollen geschah, und fragt sieben
 * Tage nach dem Sichern, ob die Sicherungen weg können (lva#1412). „Später“
 * fragt beim nächsten Start wieder; gelöscht wird nur nach Bestätigung.
 */
export const AltprotokolleFrage: React.FC = () => {
  const { t, i18n } = useTranslation();
  const stand = useAltprotokolle();
  const { laeuft, ausfuehren } = useAltprotokollBefehl();
  const [spaeter, setSpaeter] = useState(false);
  const [loeschen, setLoeschen] = useState<string[] | null>(null);

  const gemeldet = useRef(false);
  useEffect(() => {
    if (!stand || gemeldet.current) return;
    gemeldet.current = true;
    const [grund] = stand.fehler;
    if (grund)
      toast.warning(t("altprotokolle.offen"), {
        id: "altprotokolle",
        description: t(`altprotokolle.grund.${grund}`),
        duration: 15000,
      });
    else if (stand.gesichert > 0)
      toast.info(t("altprotokolle.gesichert", { count: stand.gesichert }), {
        id: "altprotokolle",
        duration: 15000,
      });
  }, [stand, t]);

  const faellig = stand?.faellig ?? [];
  const seit = Math.min(
    ...(stand?.sicherungen ?? [])
      .filter((s) => faellig.includes(s.id))
      .map((s) => s.zeit),
  );
  const behalten = async () => {
    const fehler = await ausfuehren(() =>
      commands.altprotokolleBehalten(faellig),
    );
    if (fehler) toast.error(t("altprotokolle.behaltenFehler"));
  };

  return (
    <>
      <Dialog
        open={faellig.length > 0 && !spaeter && loeschen === null}
        alert
        className="max-w-lg"
        title={t("altprotokolle.frageTitel")}
        description={t("altprotokolle.frageText", {
          count: faellig.length,
          datum: Number.isFinite(seit)
            ? new Date(seit * 1000).toLocaleDateString(i18n.language)
            : "",
        })}
        closeLabel={t("altprotokolle.spaeter")}
        showCloseButton={false}
        contentFades={false}
        onOpenChange={() => setSpaeter(true)}
        footer={
          <>
            <Button
              variant="primary"
              disabled={laeuft}
              onClick={() => setLoeschen(faellig)}
            >
              {t("altprotokolle.loeschen")}
            </Button>
            <Button
              variant="secondary"
              disabled={laeuft}
              onClick={() => void behalten()}
            >
              {t("altprotokolle.behalten")}
            </Button>
            <Button variant="secondary" onClick={() => setSpaeter(true)}>
              {t("altprotokolle.spaeter")}
            </Button>
          </>
        }
      >
        {null}
      </Dialog>
      <AltprotokolleLoeschen
        ids={loeschen}
        onSchliessen={() => setLoeschen(null)}
      />
    </>
  );
};
