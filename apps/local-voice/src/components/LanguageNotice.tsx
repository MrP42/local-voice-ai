import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import {
  MessageBar,
  MessageBarActions,
  MessageBarBody,
  MessageBarTitle,
} from "@fluentui/react-components";
import { Button } from "./ui/Button";
import { useSettings } from "@/hooks/useSettings";
import { chooseLanguage } from "@/i18n/chooseLanguage";
import { useLanguageChoice } from "@/i18n/languageChoice";
import {
  RELEASED_LANGUAGES,
  isReleased,
  resolveLanguage,
  uiLanguage,
} from "@/i18n/languages";

const ACK_KEY = "lva.languageNotice.ack";

const wasAcknowledged = () => {
  try {
    return window.localStorage.getItem(ACK_KEY) === "1";
  } catch {
    return false;
  }
};

const rememberAcknowledged = () => {
  try {
    window.localStorage.setItem(ACK_KEY, "1");
  } catch {
    /* Ohne Speicher gilt die Bestätigung bis zum nächsten Start. */
  }
};

/**
 * Einmaliger Hinweis (lva#1265): Die gespeicherte Sprache ist noch nicht freigegeben, die
 * Oberfläche läuft auf Englisch. Der Text steht in jeder freigegebenen Sprache. Nur ein
 * ausdrücklicher Wechsel ändert die gespeicherte Einstellung.
 */
export const LanguageNotice: React.FC = () => {
  const { t, i18n } = useTranslation();
  const { settings } = useSettings();
  const [done, setDone] = useState(wasAcknowledged);
  const pending = useLanguageChoice((s) => s.pending);

  // Maßgeblich ist die gespeicherte Sprache, ohne sie die des Systems (`i18n.language`).
  const preferred = resolveLanguage(settings?.app_language) ?? i18n.language;
  if (done || !settings || isReleased(preferred)) return null;

  const shown = uiLanguage(preferred);
  const languages = [...RELEASED_LANGUAGES].sort(
    (a, b) => Number(b.code === shown) - Number(a.code === shown),
  );
  const acknowledge = () => {
    rememberAcknowledged();
    setDone(true);
  };
  const switchTo = async (code: string) => {
    // Erst schreiben, dann merken: scheitert das Speichern, bleibt der Hinweis stehen.
    if (await chooseLanguage(code)) acknowledge();
  };

  return (
    <MessageBar
      intent="info"
      layout="multiline"
      className="shrink-0"
      data-testid="language-notice"
    >
      <MessageBarBody>
        {languages.map(({ code }) => {
          const text = i18n.getFixedT(code);
          return (
            <div key={code} lang={code} className="whitespace-normal">
              <MessageBarTitle>{text("languageNotice.title")}</MessageBarTitle>{" "}
              {text("languageNotice.body")}
            </div>
          );
        })}
      </MessageBarBody>
      <MessageBarActions>
        {languages
          .filter(({ code }) => code !== shown)
          .map(({ code }) => (
            <Button
              key={code}
              type="button"
              size="sm"
              lang={code}
              disabled={pending}
              onClick={() => void switchTo(code)}
            >
              {i18n.getFixedT(code)("languageNotice.switch")}
            </Button>
          ))}
        <Button
          type="button"
          size="sm"
          disabled={pending}
          onClick={acknowledge}
        >
          {t("languageNotice.keep")}
        </Button>
      </MessageBarActions>
    </MessageBar>
  );
};
