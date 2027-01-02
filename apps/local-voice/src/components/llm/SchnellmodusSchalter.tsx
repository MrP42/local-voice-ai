import React from "react";
import { useTranslation } from "react-i18next";
import { Switch, useId } from "@fluentui/react-components";
import type { LlmModelConfig } from "@/bindings";
import { useSchnellmodus } from "./useSchnellmodus";

/** Schalter für den Schnellmodus unter einer Modellwahl; ohne Angebot des Anbieters nichts. */
export const SchnellmodusSchalter: React.FC<{
  model: LlmModelConfig | null | undefined;
}> = ({ model }) => {
  const { t } = useTranslation();
  const hinweis = useId("schnellmodus");
  const { angeboten, an, setzen } = useSchnellmodus(model);
  if (!angeboten) return null;
  return (
    <div className="flex flex-col" data-testid="schnellmodus">
      <Switch
        checked={an}
        onChange={(_e, d) => setzen(d.checked)}
        label={t("settings.llm.model.fast")}
        aria-describedby={hinweis}
      />
      <span id={hinweis} className="-mt-1 ps-[52px] text-xs text-text-muted">
        {t("settings.llm.model.fastHint")}
      </span>
    </div>
  );
};
