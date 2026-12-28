import type { TFunction } from "i18next";
import type { ContextMenuItem } from "../search/FolderChips";

/**
 * Umbenennen und Sortieren im Kontextmenü eines Projekts: dieselben Einträge in
 * „Gespräche“ und im Vorlesen. `index`/`count` beziehen sich auf die
 * sortierbaren Projekte; `index < 0`: dieses Projekt hat keinen Platz darin.
 */
export const projectEditItems = (
  t: TFunction,
  {
    index,
    count,
    onRename,
    onMove,
  }: {
    index: number;
    count: number;
    onRename: () => void;
    onMove: (direction: -1 | 1) => void;
  },
): ContextMenuItem[] => [
  { label: t("meetings.projects.rename"), onSelect: onRename },
  ...(index > 0
    ? [{ label: t("meetings.projects.moveUp"), onSelect: () => onMove(-1) }]
    : []),
  ...(index >= 0 && index < count - 1
    ? [{ label: t("meetings.projects.moveDown"), onSelect: () => onMove(1) }]
    : []),
];
