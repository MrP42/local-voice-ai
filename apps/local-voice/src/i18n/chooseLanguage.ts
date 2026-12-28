import { toast } from "sonner";
import i18n, { showLanguage } from "@/i18n";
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

// Die Oberfläche folgt jedem übernommenen Stand, gleich wer ihn gelesen hat. So können Auswahl,
// Hinweis und Oberfläche nicht auseinanderlaufen (lva#1265).
useSettingsStore.subscribe(({ settings }, { settings: before }) => {
  if (settings && settings.app_language !== before?.app_language)
    void showLanguage(settings.app_language);
});

/** Liest die Einstellungen neu; Auswahl, Hinweis und Oberfläche zeigen denselben Stand. */
export const showStoredLanguage = async () => {
  await useSettingsStore.getState().refreshSettings();
  await showLanguage(useSettingsStore.getState().settings?.app_language);
};

// Eine Wahl geht erst an den Kern, wenn die vorige beantwortet ist: Eine hängende frühere kann
// eine spätere so nicht überschreiben. Warten mehrere, gilt nur die letzte.
let lastAnswer: Promise<unknown> = Promise.resolve();
let lastChoice = 0;

/**
 * Speichert die gewählte Sprache. Gezeigt wird danach immer, was gespeichert ist, nie die Wahl
 * selbst: Der Abgleich kann inzwischen eine andere gebracht haben (lva#1265). Solange eine Wahl
 * läuft, gilt keine zweite; Auswahl und Hinweis sind dann gesperrt. `false`: nicht bestätigt.
 */
export const chooseLanguage = async (code: string): Promise<boolean> => {
  if (useLanguageChoice.getState().pending) return false;
  setChoicePending(true);
  const choice = ++lastChoice;
  const answer = lastAnswer.then(() =>
    choice === lastChoice ? save(code) : null,
  );
  lastAnswer = answer;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let error: unknown = NO_ANSWER;
  try {
    error = await Promise.race([
      answer,
      new Promise((resolve) => {
        timer = setTimeout(() => resolve(NO_ANSWER), ANSWER_TIMEOUT_MS);
      }),
    ]);
  } finally {
    clearTimeout(timer);
    setChoicePending(false);
  }
  const shown = showStoredLanguage();
  if (error !== NO_ANSWER) await shown;
  if (error === null) return true;
  console.error("Failed to save the app language:", error);
  if (error === NO_ANSWER) {
    toast.error(i18n.t("appLanguage.saveUnclear"));
    // Der Befehl läuft im Kern weiter; kommt er doch noch an, wird neu gelesen.
    void answer.then(showStoredLanguage);
    return false;
  }
  toast.error(
    richtlinienText((key) => i18n.t(key), error) ??
      i18n.t("appLanguage.saveFailed"),
  );
  return false;
};
