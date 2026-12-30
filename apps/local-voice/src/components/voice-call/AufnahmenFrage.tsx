import { useTranslation } from "react-i18next";
import { useVoiceCallStore } from "@/stores/voiceCallStore";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";

/** Die Fragen, bevor ein Beitrag verloren gehen könnte. */
export const AufnahmenFrage: React.FC = () => (
  <>
    <NichtErkannt />
    <NichtGespeichert />
  </>
);

/**
 * Beim Auflegen ist noch nicht alles gespeichert (lva#1376): erneut versuchen, ausdrücklich ohne Sichern auflegen oder
 * weitersprechen. Ist schon aufgelegt (Seite verlassen), bleibt nur der neue Versuch.
 */
const NichtGespeichert: React.FC = () => {
  const { t } = useTranslation();
  const frage = useVoiceCallStore((s) => s.speichernFrage);
  const { speichernErneut, speichernTrotzdem, speichernZurueck } =
    useVoiceCallStore.getState();
  return (
    <Dialog
      open={frage !== null}
      alert
      className="max-w-md"
      title={t("voiceCall.speichern.titel")}
      description={t("voiceCall.speichern.text")}
      closeLabel={t("voiceCall.aufnahmen.zurueck")}
      showCloseButton={false}
      contentFades={false}
      onOpenChange={speichernZurueck}
      footer={
        <>
          <Button
            variant="primary"
            disabled={frage?.laeuft}
            onClick={() => void speichernErneut()}
          >
            {t("voiceCall.speichern.erneut")}
          </Button>
          {!frage?.aufgelegt && (
            <Button variant="secondary" onClick={speichernTrotzdem}>
              {t("voiceCall.speichern.trotzdem")}
            </Button>
          )}
          <Button variant="secondary" onClick={speichernZurueck}>
            {t("voiceCall.aufnahmen.zurueck")}
          </Button>
        </>
      }
    >
      {null}
    </Dialog>
  );
};

/**
 * Ein Sprachbeitrag ließ sich nicht erkennen und hält deshalb das Ende der App oder das Auflegen auf (lva#1367). Der
 * Ton liegt nur im Arbeitsspeicher: noch einmal erkennen, verwerfen oder erst einmal weitermachen.
 */
const NichtErkannt: React.FC = () => {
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
