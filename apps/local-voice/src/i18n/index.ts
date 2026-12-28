import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import { locale } from "@tauri-apps/plugin-os";
import {
  LANGUAGE_METADATA,
  RELEASED_LANGUAGES,
  resolveLanguage,
} from "./languages";
import { commands } from "@/bindings";
import {
  getLanguageDirection,
  updateDocumentDirection,
  updateDocumentLanguage,
} from "@/lib/utils/rtl";

// Auto-discover translation files using Vite's glob import
const localeModules = import.meta.glob<{ default: Record<string, unknown> }>(
  "./locales/*/translation.json",
  { eager: true },
);

// Nur freigegebene Sprachen (languages.json) werden geladen. Für alle anderen liefert
// i18next den englischen Text, `i18n.language` bleibt die Präferenz (Datumsformate usw.).
const resources: Record<string, { translation: Record<string, unknown> }> = {};
for (const [path, module] of Object.entries(localeModules)) {
  const langCode = path.match(/\.\/locales\/(.+)\/translation\.json/)?.[1];
  if (langCode && LANGUAGE_METADATA[langCode]?.freigegeben) {
    resources[langCode] = { translation: module.default };
  }
}

/** Die auswählbaren Sprachen. */
export const SUPPORTED_LANGUAGES = RELEASED_LANGUAGES;

export type SupportedLanguageCode = string;

// Initialize i18n with English as default
// Language will be synced from settings after init
i18n.use(initReactI18next).init({
  resources,
  lng: "en",
  fallbackLng: "en",
  // Kein Umweg über die Basissprache: "zh-TW" fällt auf Englisch, nicht auf "zh".
  load: "currentOnly",
  interpolation: {
    escapeValue: false, // React already escapes values
  },
  react: {
    useSuspense: false, // Disable suspense for SSR compatibility
  },
});

// Only the latest language counts, whether read here or handed over (lva#1265).
let syncRun = 0;

/** Zeigt die Sprache aus den gelesenen Einstellungen; ohne gespeicherte gilt die des Systems. */
export const showLanguage = async (stored: string | undefined) => {
  if (!stored) return syncLanguageFromSettings();
  ++syncRun;
  const preferred = resolveLanguage(stored);
  if (preferred && preferred !== i18n.language)
    await i18n.changeLanguage(preferred);
};

// Sync language from app settings
export const syncLanguageFromSettings = async () => {
  const run = ++syncRun;
  const outdated = () => run !== syncRun;
  try {
    const result = await commands.getAppSettings();
    if (outdated()) return;
    if (result.status === "ok" && result.data.app_language) {
      const preferred = resolveLanguage(result.data.app_language);
      if (preferred && preferred !== i18n.language) {
        await i18n.changeLanguage(preferred);
      }
    } else {
      // Fall back to system locale detection if no saved preference
      const systemLocale = await locale();
      if (outdated()) return;
      const preferred = resolveLanguage(systemLocale);
      if (preferred && preferred !== i18n.language) {
        await i18n.changeLanguage(preferred);
      }
    }
  } catch (e) {
    console.warn("Failed to sync language from settings:", e);
  }
};

// Run language sync on init
syncLanguageFromSettings();

// Listen for language changes to update HTML dir and lang attributes
i18n.on("languageChanged", (lng) => {
  const dir = getLanguageDirection(lng);
  updateDocumentDirection(dir);
  updateDocumentLanguage(lng);
});

// Re-export RTL utilities for convenience
export { getLanguageDirection, isRTLLanguage } from "@/lib/utils/rtl";

export default i18n;
