import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../../../ui/Button";
import { Dialog } from "../../../ui/Dialog";
import type { Quelle } from "./api";

/**
 * „Neue automatisch laden“ einschalten (lva#1344, K2): was mit den schon
 * vorhandenen Aufnahmen geschieht, und die einmalige Bestätigung der Einwilligung.
 */
export const AutomatikDialog: React.FC<{
  quelle: Quelle | null;
  /** Aufnahmen im Ordner, die noch kein Gespräch sind. */
  neue: number;
  onClose: () => void;
  onConfirm: (bestandLaden: boolean) => void;
}> = ({ quelle, neue, onClose, onConfirm }) => {
  const { t } = useTranslation();
  const k = (key: string, options?: Record<string, unknown>) =>
    t(`meetings.importCenter.auto.${key}`, options);
  const [bestand, setBestand] = useState(false);
  const [bestaetigt, setBestaetigt] = useState(false);
  useEffect(() => {
    setBestand(false);
    setBestaetigt(false);
  }, [quelle?.id]);

  return (
    <Dialog
      open={quelle !== null}
      onOpenChange={(offen) => {
        if (!offen) onClose();
      }}
      title={k("title")}
      closeLabel={t("common.close")}
      contentFades={false}
      footer={
        <>
          <Button variant="secondary" onClick={onClose}>
            {t("meetings.consent.cancel")}
          </Button>
          <Button
            variant="primary"
            disabled={!bestaetigt}
            onClick={() => onConfirm(bestand && neue > 0)}
            data-testid="import-auto-confirm"
          >
            {k("turnOn")}
          </Button>
        </>
      }
    >
      <div className="impc impc-auto" data-testid="import-auto">
        <p>{k("body", { name: quelle?.name ?? "" })}</p>
        {neue > 0 && (
          <fieldset>
            <legend>{k("existing")}</legend>
            {[false, true].map((mit) => (
              <label key={String(mit)}>
                <input
                  type="radio"
                  name="import-auto-existing"
                  checked={bestand === mit}
                  onChange={() => setBestand(mit)}
                  data-testid={mit ? "import-auto-all" : "import-auto-new"}
                />
                <span>
                  {mit ? k("alsoExisting", { count: neue }) : k("onlyNew")}
                </span>
              </label>
            ))}
          </fieldset>
        )}
        <label>
          <input
            type="checkbox"
            checked={bestaetigt}
            onChange={(e) => setBestaetigt(e.target.checked)}
            data-testid="import-auto-consent"
          />
          <span>{k("consent")}</span>
        </label>
      </div>
    </Dialog>
  );
};
