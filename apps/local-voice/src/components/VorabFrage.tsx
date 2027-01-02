import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { X } from "lucide-react";
import {
  MessageBar,
  MessageBarActions,
  MessageBarBody,
  MessageBarTitle,
} from "@fluentui/react-components";
import { commands } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { Button } from "./ui/Button";

/**
 * Einmalige Frage (lva#1476): Steht die Vorab-Erzeugung der Terminvorbereitung aus dem Altbestand
 * auf „an“, pausiert sie im Kern, bis die Person zustimmt. Ein Band statt eines Dialogs, damit es
 * weder über „Neu in dieser Version“ liegt noch eine Aufnahme unterbricht. Wer den Schalter in den
 * Einstellungen selbst einschaltet, hat zugestimmt und sieht die Frage nicht. Schließen ohne
 * Antwort ruft nichts auf: Es bleibt pausiert, und die Frage kommt beim nächsten Start wieder.
 */
export const VorabFrage: React.FC = () => {
  const { t } = useTranslation();
  const { settings, isUpdating, refreshSettings } = useSettings();
  const [laeuft, setLaeuft] = useState(false);
  const [geschlossen, setGeschlossen] = useState(false);

  const offen =
    !geschlossen &&
    settings?.meeting_prep_enabled === true &&
    settings.meeting_prep_prefetch === true &&
    settings.meeting_prep_prefetch_bestaetigt !== true &&
    !isUpdating("meeting_prep_prefetch");
  if (!offen) return null;

  const antworten = async (erlaubt: boolean) => {
    setLaeuft(true);
    try {
      const r = await commands.changeMeetingPrepPrefetchSetting(erlaubt);
      if (r.status === "error") throw new Error(r.error);
      // Gespeichert ist es auch, wenn das Neulesen scheitert: dann hier schließen, statt die
      // beantwortete Frage stehen zu lassen.
      if (!(await refreshSettings())) setGeschlossen(true);
    } catch (error) {
      console.error("Antwort zur Vorab-Erzeugung nicht gespeichert:", error);
      toast.error(t("meetings.prep.ask.failed"));
    } finally {
      setLaeuft(false);
    }
  };

  return (
    <MessageBar
      intent="info"
      layout="multiline"
      className="shrink-0"
      data-testid="prefetch-ask"
    >
      <MessageBarBody>
        <div className="whitespace-normal">
          <MessageBarTitle>{t("meetings.prep.ask.title")}</MessageBarTitle>{" "}
          {t("meetings.prep.ask.body")}
        </div>
      </MessageBarBody>
      <MessageBarActions
        containerAction={
          <Button
            type="button"
            size="sm"
            variant="ghost"
            disabled={laeuft}
            aria-label={t("meetings.prep.ask.later")}
            title={t("meetings.prep.ask.later")}
            onClick={() => setGeschlossen(true)}
          >
            <X size={16} aria-hidden="true" />
          </Button>
        }
      >
        <Button
          type="button"
          size="sm"
          variant="secondary"
          disabled={laeuft}
          onClick={() => void antworten(true)}
        >
          {t("meetings.prep.ask.yes")}
        </Button>
        <Button
          type="button"
          size="sm"
          variant="secondary"
          disabled={laeuft}
          onClick={() => void antworten(false)}
        >
          {t("meetings.prep.ask.no")}
        </Button>
      </MessageBarActions>
    </MessageBar>
  );
};
