/**
 * Sprachen der Oberfläche. Die verbindliche Quelle ist `languages.json`; React, i18n, das
 * Rust-Buildskript (Tray) und `scripts/check-translations.ts` lesen dieselbe Datei.
 *
 * Neue Sprache:
 * 1. Verzeichnis `src/i18n/locales/{code}/translation.json` anlegen.
 * 2. Eintrag in `languages.json` (Code, Name, Eigenname, Richtung, Priorität, `freigegeben`).
 * 3. `freigegeben: true` erst, wenn `pnpm check:translations` für sie grün ist.
 *
 * Zwei Werte, die nicht verwechselt werden dürfen:
 * - Präferenz (`resolveLanguage`, `i18n.language`): die gespeicherte bzw. vom System gemeldete
 *   Sprache. Datumsformate und fachliche Werte richten sich danach.
 * - wirksame Oberflächensprache (`uiLanguage`): Texte, `lang`, `dir`. Eine nicht freigegebene
 *   Präferenz wird hier Englisch, die gespeicherte Einstellung bleibt unverändert.
 */
import manifest from "./languages.json" with { type: "json" };

export interface LanguageEntry {
  code: string;
  name: string;
  nativeName: string;
  direction: "ltr" | "rtl";
  /** Kleiner steht in der Auswahl weiter oben. */
  priority?: number;
  freigegeben: boolean;
}

export const LANGUAGES = manifest as LanguageEntry[];

export const LANGUAGE_METADATA: Record<string, LanguageEntry> =
  Object.fromEntries(LANGUAGES.map((l) => [l.code, l]));

const byPriority = (a: LanguageEntry, b: LanguageEntry) =>
  (a.priority ?? Infinity) - (b.priority ?? Infinity) ||
  a.name.localeCompare(b.name);

/** Auswählbare Sprachen, in Anzeigereihenfolge. */
export const RELEASED_LANGUAGES = LANGUAGES.filter((l) => l.freigegeben).sort(
  byPriority,
);

const RELEASED = new Set(RELEASED_LANGUAGES.map((l) => l.code));

export const isReleased = (code: string): boolean => RELEASED.has(code);

/**
 * Die bekannte Sprache zu einem Code (auch mit Region oder Schrift), unabhängig von der
 * Freigabe. `null`, wenn die App die Sprache nicht kennt.
 */
export const resolveLanguage = (
  langCode: string | null | undefined,
): string | null => {
  if (!langCode) return null;

  const normalized = langCode.toLowerCase().replace(/_/g, "-");
  const subtags = normalized.split("-");
  const language = subtags[0];
  const isHant = subtags.includes("hant");
  const isHans = subtags.includes("hans");
  const isTraditionalRegion = ["tw", "hk", "mo"].some((region) =>
    subtags.includes(region),
  );
  const find = (wanted: string) =>
    LANGUAGES.find((l) => l.code.toLowerCase() === wanted)?.code;

  // Try exact match first
  const exact = find(normalized);
  if (exact) return exact;

  let fallback = language;
  if (language === "zh" && (isHant || (!isHans && isTraditionalRegion))) {
    fallback = "zh-tw";
  } else if (language === "yue") {
    // Cantonese uses Traditional Chinese unless explicitly tagged as Hans.
    fallback = isHans ? "zh" : "zh-tw";
  }
  return find(fallback) ?? null;
};

export const uiLanguage = (langCode: string | null | undefined): string => {
  const preferred = resolveLanguage(langCode);
  return preferred && isReleased(preferred) ? preferred : "en";
};
