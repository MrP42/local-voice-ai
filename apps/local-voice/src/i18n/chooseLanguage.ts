import { toast } from "sonner";
import i18n from "@/i18n";
import { commands } from "@/bindings";
import { richtlinienText } from "@/lib/firmenrichtlinie";
import { useSettingsStore } from "@/stores/settingsStore";
import { setChoicePending, useLanguageChoice } from "./languageChoice";

const save = async (code: string): Promise<unknown> => {
  try {
    const result = await commands.changeAppLanguageSetting(code);
    return result.status === "error" ? result.error : null;
  } catch (thrown) {
    return thrown ?? "unknown";
  }
};

/**
 * Speichert die gewählte Sprache und stellt die Oberfläche erst um, wenn der Kern das Schreiben
 * bestätigt hat (lva#1265). Solange eine Wahl läuft, gilt keine zweite; Auswahl und Hinweis sind
 * dann gesperrt. `false`: nicht gespeichert, die bisherige Sprache gilt weiter.
 */
export const chooseLanguage = async (code: string): Promise<boolean> => {
  if (useLanguageChoice.getState().pending) return false;
  setChoicePending(true);
  const error = await save(code);
  if (error === null) {
    useSettingsStore.setState(({ settings }) =>
      settings ? { settings: { ...settings, app_language: code } } : {},
    );
    await i18n.changeLanguage(code);
  }
  setChoicePending(false);
  if (error === null) return true;
  console.error("Failed to save the app language:", error);
  toast.error(
    richtlinienText((key) => i18n.t(key), error) ??
      i18n.t("appLanguage.saveFailed"),
  );
  return false;
};
