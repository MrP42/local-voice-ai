import { create } from "zustand";

/** Läuft gerade eine Sprachwahl (lva#1265)? Auswahl und Hinweis sind solange gesperrt. */
export const useLanguageChoice = create<{ pending: boolean }>(() => ({
  pending: false,
}));

export const setChoicePending = (pending: boolean) =>
  useLanguageChoice.setState({ pending });
