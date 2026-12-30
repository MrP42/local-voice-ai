import { useTranslation } from "react-i18next";
import { useVoiceCallStore } from "@/stores/voiceCallStore";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";

/**
 * Ein Sprachbeitrag ließ sich nicht erkennen und hält deshalb das Ende der App auf (lva#1367). Der Ton liegt nur im
 * Arbeitsspeicher: noch einmal erkennen, verwerfen oder erst einmal weitermachen.
 */
export const AufnahmenFrage: React.FC = () => {
  const { t } = useTranslation();
  const frage = useVoiceCallStore((s) => s.aufnahmenFrage);
  const { aufnahmenErkennen, aufnahmenVerwerfen, aufnahmenZurueck } =
    useVoiceCallStore.getState();
  const anzahl = frage?.anzahl ?? 0;
  return (
    <Dialog
      open={frage !== null}
      alert
      className="max-w-md"
      title={`${t("voiceCall.aufnahmen.titel")}${anzahl > 1 ? ` (${anzahl})` : ""}`}
      description={t("voiceCall.aufnahmen.text")}
      closeLabel={t("voiceCall.aufnahmen.zurueck")}
      showCloseButton={false}
      contentFades={false}
      onOpenChange={aufnahmenZurueck}
      footer={
        <>
          <Button
            variant="primary"
            disabled={frage?.laeuft}
            onClick={() => void aufnahmenErkennen()}
          >
            {t("voiceCall.aufnahmen.erneut")}
          </Button>
          <Button variant="secondary" onClick={aufnahmenVerwerfen}>
            {t("voiceCall.aufnahmen.verwerfen")}
          </Button>
          <Button variant="secondary" onClick={aufnahmenZurueck}>
            {t("voiceCall.aufnahmen.zurueck")}
          </Button>
        </>
      }
    >
      {null}
    </Dialog>
  );
};
