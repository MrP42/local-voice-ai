import type { TFunction } from "i18next";

/** Fehlercodes des Kerns in lesbaren Text. */
export function kiErrorText(code: string, t: TFunction): string {
  const known: Record<string, string> = {
    "book_ai:too_long": "tts.kiDocs.errors.tooLong",
    "book_ai:busy": "tts.kiDocs.errors.busy",
    "book_ai:empty_source": "tts.kiDocs.errors.empty",
    "book_ai:cancelled": "tts.kiDocs.errors.cancelled",
    "book_ai:outline_unreadable": "tts.kiDocs.errors.outlineUnreadable",
    "book_ai:empty_answer": "tts.kiDocs.errors.emptyAnswer",
    "book_ai:language_unknown": "tts.kiDocs.errors.languageUnknown",
    "book_ai:unsaved": "tts.kiDocs.errors.unsaved",
  };
  const key = known[code];
  return key ? t(key) : t("tts.kiDocs.errors.generic", { code });
}
