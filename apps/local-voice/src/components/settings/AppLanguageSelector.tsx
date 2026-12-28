import React from "react";
import { useTranslation } from "react-i18next";
import { Dropdown, type DropdownOption } from "../ui/Dropdown";
import { SettingContainer } from "../ui/SettingContainer";
import { SUPPORTED_LANGUAGES, type SupportedLanguageCode } from "../../i18n";
import {
  LANGUAGE_METADATA,
  isReleased,
  resolveLanguage,
} from "@/i18n/languages";
import { useSettings } from "@/hooks/useSettings";

interface AppLanguageSelectorProps {
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
}

export const AppLanguageSelector: React.FC<AppLanguageSelectorProps> =
  React.memo(({ descriptionMode = "tooltip", grouped = false }) => {
    const { t, i18n } = useTranslation();
    const { settings, updateSetting } = useSettings();

    const currentLanguage = (resolveLanguage(settings?.app_language) ||
      i18n.language) as SupportedLanguageCode;

    const languageOptions: DropdownOption[] = SUPPORTED_LANGUAGES.map(
      (lang) => ({
        value: lang.code,
        label: `${lang.nativeName} (${lang.name})`,
      }),
    );

    // Eine gespeicherte, nicht freigegebene Sprache bleibt sichtbar (lva#1265): nicht
    // wählbar, und nur eine ausdrückliche andere Wahl ersetzt sie.
    const stored = LANGUAGE_METADATA[currentLanguage];
    if (stored && !isReleased(stored.code))
      languageOptions.unshift({
        value: stored.code,
        label: t("appLanguage.notReleased", {
          language: `${stored.nativeName} (${stored.name})`,
        }),
        disabled: true,
      });

    const handleLanguageChange = (langCode: string) => {
      i18n.changeLanguage(langCode);
      updateSetting("app_language", langCode);
    };

    return (
      <SettingContainer
        title={t("appLanguage.title")}
        description={t("appLanguage.description")}
        descriptionMode={descriptionMode}
        grouped={grouped}
      >
        <Dropdown
          options={languageOptions}
          selectedValue={currentLanguage}
          onSelect={handleLanguageChange}
        />
      </SettingContainer>
    );
  });

AppLanguageSelector.displayName = "AppLanguageSelector";
