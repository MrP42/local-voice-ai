import { toast } from "sonner";
import i18n from "@/i18n";
import { commands } from "@/bindings";
import { richtlinienText } from "@/lib/firmenrichtlinie";
import { useSettingsStore } from "@/stores/settingsStore";

/**
 * Speichert die gewählte Sprache und stellt die Oberfläche erst um, wenn der Kern das Schreiben
 * bestätigt hat (lva#1265). `false`: nicht gespeichert, die bisherige Sprache gilt weiter.
 */
export const chooseLanguage = async (code: string): Promise<boolean> => {
  let error: unknown = null;
  try {
    const result = await commands.changeAppLanguageSetting(code);
    if (result.status === "error") error = result.error;
  } catch (thrown) {
    error = thrown ?? "unknown";
  }
  if (error !== null) {
    console.error("Failed to save the app language:", error);
    toast.error(
      richtlinienText((key) => i18n.t(key), error) ??
        i18n.t("appLanguage.saveFailed"),
    );
    return false;
  }
  useSettingsStore.setState(({ settings }) =>
    settings ? { settings: { ...settings, app_language: code } } : {},
  );
  await i18n.changeLanguage(code);
  return true;
};
