import { toast } from "sonner";
import i18n, { syncLanguageFromSettings } from "@/i18n";
import { commands } from "@/bindings";
import { richtlinienText } from "@/lib/firmenrichtlinie";
import { useSettingsStore } from "@/stores/settingsStore";
import { setChoicePending, useLanguageChoice } from "./languageChoice";

/** So lange wartet eine Wahl auf den Kern, danach ist die Auswahl wieder frei. */
const ANSWER_TIMEOUT_MS = 10_000;
const NO_ANSWER = Symbol("no answer");

const save = async (code: string): Promise<unknown> => {
  try {
    const result = await commands.changeAppLanguageSetting(code);
    return result.status === "error" ? result.error : null;
  } catch (thrown) {
    return thrown ?? "unknown";
  }
};

/** Auswahl, Hinweis und Oberfläche auf den gespeicherten Stand bringen. */
const showStoredLanguage = async () => {
  await useSettingsStore.getState().refreshSettings();
  await syncLanguageFromSettings();
};

/**
 * Speichert die gewählte Sprache und stellt die Oberfläche erst um, wenn der Kern das Schreiben
 * bestätigt hat (lva#1265). Solange eine Wahl läuft, gilt keine zweite; Auswahl und Hinweis sind
 * dann gesperrt. `false`: nicht bestätigt, es gilt der gespeicherte Stand.
 */
export const chooseLanguage = async (code: string): Promise<boolean> => {
  if (useLanguageChoice.getState().pending) return false;
  setChoicePending(true);
  const answer = save(code);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let error: unknown = NO_ANSWER;
  try {
    error = await Promise.race([
      answer,
      new Promise((resolve) => {
        timer = setTimeout(() => resolve(NO_ANSWER), ANSWER_TIMEOUT_MS);
      }),
    ]);
    if (error === null) {
      useSettingsStore.setState(({ settings }) =>
        settings ? { settings: { ...settings, app_language: code } } : {},
      );
      await i18n.changeLanguage(code);
    }
  } finally {
    clearTimeout(timer);
    setChoicePending(false);
  }
  if (error === null) return true;
  console.error("Failed to save the app language:", error);
  if (error === NO_ANSWER) {
    toast.error(i18n.t("appLanguage.saveUnclear"));
    // Der Befehl läuft im Kern weiter. Kommt er doch noch an, gilt, was dann gespeichert ist.
    void answer.then(showStoredLanguage);
    return false;
  }
  toast.error(
    richtlinienText((key) => i18n.t(key), error) ??
      i18n.t("appLanguage.saveFailed"),
  );
  return false;
};
