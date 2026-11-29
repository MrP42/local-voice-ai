import type { ScopeFilter } from "@/bindings";

/**
 * lva#1025: Umfang des Fragen-Felds aus den Chat-Umfängen, die es schon gibt.
 * „Diese Aufnahme“ = Chat der Besprechung (`ChatScope.meeting`), „Projekt“ =
 * globaler Chat mit dem Ordner der Besprechung, „Alle“ = globaler Chat ohne
 * Eingrenzung. Reine Funktionen ohne React und Tauri.
 */
export type AskScopeKind = "meeting" | "project" | "all";

/** Leere Eingrenzung (gleich `EMPTY_SCOPE` der Scope-Chips, hier ohne React-Import). */
const EMPTY: ScopeFilter = {
  meeting_ids: null,
  folder_id: null,
  person: null,
  person_id: null,
  from: null,
  to: null,
  event_uid: null,
};

const isEmptyBut = (filter: ScopeFilter, folderId: string | null) =>
  (filter.meeting_ids === null || filter.meeting_ids.length === 0) &&
  filter.folder_id === folderId &&
  filter.person === null &&
  filter.person_id === null &&
  filter.from === null &&
  filter.to === null &&
  filter.event_uid === null;

/**
 * Welcher Umfang gilt? `null` (Chat der Besprechung) = „Diese Aufnahme“. Eine
 * andere Eingrenzung (Person, Auswahl, Zeitraum, fremdes Projekt) ist keiner der
 * drei Knöpfe: dann `null`, die Chips des Chats zeigen sie.
 */
export const askScopeOf = (
  filter: ScopeFilter | null,
  projectId: string | null,
): AskScopeKind | null => {
  if (filter === null) return "meeting";
  if (isEmptyBut(filter, null)) return "all";
  if (projectId !== null && isEmptyBut(filter, projectId)) return "project";
  return null;
};

/** Eingrenzung zu einem Knopf (`null` = Chat der Besprechung). */
export const askFilterFor = (
  kind: AskScopeKind,
  projectId: string | null,
): ScopeFilter | null => {
  if (kind === "meeting") return null;
  if (kind === "project" && projectId !== null)
    return { ...EMPTY, folder_id: projectId };
  return { ...EMPTY };
};

/**
 * Das Projekt der Besprechung für „Projekt“: das in der Liste gewählte, wenn die
 * Besprechung darin liegt, sonst ihr erstes; ohne Projekt keins.
 */
export const askProjectOf = (
  folderIds: string[],
  selection: string | null,
): string | null => {
  if (folderIds.length === 0) return null;
  if (selection !== null && folderIds.includes(selection)) return selection;
  return folderIds[0];
};
