// lva#1256: „Trotzdem beenden“ verliert Text. Darum erst diese Warnung mit
// ausdrücklicher Bestätigung; sie gilt nur für den aktuellen Versuch.
import { useRef, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";

import { Button } from "@/components/ui/Button";
import { Dialog } from "@/components/ui/Dialog";
import { bestaetigeVerlust, brichVerlustAb, verlustfrage } from "@/lib/beenden";

export const BeendenVerlustfrage = () => {
  const { t } = useTranslation();
  const nr = useSyncExternalStore(verlustfrage.subscribe, verlustfrage.get);
  // Enter soll nicht beenden: der erste Fokus liegt auf „Abbrechen“.
  const abbrechen = useRef<HTMLButtonElement>(null);
  return (
    <Dialog
      alert
      open={nr !== null}
      onOpenChange={(open) => {
        if (!open) brichVerlustAb();
      }}
      title={t("quit.lossTitle")}
      closeLabel={t("common.cancel")}
      initialFocusRef={abbrechen}
      footer={
        <>
          <Button
            variant="danger"
            data-testid="beenden-verlust-ja"
            onClick={() => void bestaetigeVerlust()}
          >
            {t("quit.anyway")}
          </Button>
          <Button
            ref={abbrechen}
            variant="secondary"
            data-testid="beenden-verlust-nein"
            onClick={brichVerlustAb}
          >
            {t("common.cancel")}
          </Button>
        </>
      }
    >
      <p className="text-sm">{t("quit.lossText")}</p>
    </Dialog>
  );
};
