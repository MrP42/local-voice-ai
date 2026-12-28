import { create } from "zustand";

/**
 * Laufende Sprachwahl (lva#1265). Es gibt höchstens eine; `epoch` steigt bei Beginn und Ende.
 * Wer die Einstellungen liest, merkt sich `epoch` davor und verwirft die gelesene Sprache, wenn
 * sie sich inzwischen geändert hat: Der gelesene Wert kann dann älter sein als die Wahl.
 */
export const useLanguageChoice = create<{ pending: boolean; epoch: number }>(
  () => ({ pending: false, epoch: 0 }),
);

export const languageEpoch = () => useLanguageChoice.getState().epoch;

export const setChoicePending = (pending: boolean) =>
  useLanguageChoice.setState(({ epoch }) => ({ pending, epoch: epoch + 1 }));
