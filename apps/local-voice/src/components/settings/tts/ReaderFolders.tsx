import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Library, Plus, Search, X } from "lucide-react";
import {
  commands,
  type LibraryBook,
  type PageInfo,
  type SuiteProjekt,
} from "@/bindings";
import { auspacken, fehlerText } from "@/lib/projekte";
import { meldeProjekte, oeffneProjekt } from "@/lib/projekteBus";
import { BookCover } from "../../library/BookCover";
import { Select } from "../../ui/Select";
import { ContextMenu } from "../meetings/search/FolderChips";
import { ProjectRow } from "../meetings/projects/ProjectRow";
import { UmbenennungsKonflikte } from "./UmbenennungsKonflikte";
import { projectEditItems } from "../meetings/projects/projectMenu";
import { relativeTime } from "./WorkspaceSidebars";
import {
  FOLDER_ALL,
  FOLDER_NO_PROJECT,
  bookFolderKey,
  projectFolderKey,
  projectIdOf,
  type PageFolders,
} from "@/lib/reader/folders";

/** Neue Projekte aus dem Vorlesen: Schutzklasse wie im Chat vorbelegt. */
const NEW_PROJECT_CLASS = "PERSONAL";

/**
 * Leiste im Vorlesen, aufgebaut wie in „Gespräche“: Suche, „Alle Texte“, Weg
 * zur Bibliothek, Projekte mit Zählern, „Ohne Projekt“, „Neues Projekt“ und
 * „Zuletzt“. Die Zeilen sind dieselbe Komponente wie dort (`ProjectRow`), mit
 * Umbenennen, Sortieren, Farbe und Kontextmenü (lva#1242). Die
 * Seiten der gewählten Zeile stehen aufgeklappt darunter (`list`), sofern die
 * Spalte breit genug ist; im Umbruch-Layout steht statt der Leiste eine
 * Auswahl und die Seiten folgen darunter.
 *
 * Seit lva#784 verwaltet die Bibliothek die Bücher: ein Buch steht hier nur,
 * solange es aus der Bibliothek offen ist.
 */
export const ReaderFolders: React.FC<{
  folders: PageFolders;
  books: LibraryBook[];
  selection: string;
  onSelect: (key: string) => void;
  projekte: SuiteProjekt[];
  /** Sortierbare Projekte (mit Besprechungsordner) in ihrer Reihenfolge. */
  movableProjects: string[];
  projectColorOf: (projectId: string) => string | undefined;
  onMoveProject: (projectId: string, direction: -1 | 1) => void;
  /** `null` = gespeichert, sonst der Fehlertext. */
  onRenameProject: (projectId: string, name: string) => Promise<string | null>;
  /** „Neue Seite hier“ in der Zeile `key` (Projekt, „Alle“, „Ohne Projekt“). */
  onNewPageHere: (key: string) => void;
  /** Zahl der Seiten einer Auswahl (dieselbe Abbildung wie die Liste). */
  countOf: (key: string) => number;
  query: string;
  onQuery: (query: string) => void;
  /** Seiten der gewählten Zeile; `null`: zugeklappt oder schmal. */
  list?: React.ReactNode;
  listOpen?: boolean;
  pages: PageInfo[];
  recentIds: string[];
  activeId: string;
  onOpenPage: (id: string) => void;
  /** Eine Seite wird gezogen (lva#1242): Projekte sind dann Ablageziele. */
  dragging?: boolean;
  /** Das Ziel unter dem Zeiger (Ordnerschlüssel). */
  dropKey?: string | null;
}> = ({
  folders,
  books,
  selection,
  onSelect,
  projekte,
  movableProjects,
  projectColorOf,
  onMoveProject,
  onRenameProject,
  onNewPageHere,
  countOf,
  query,
  onQuery,
  list,
  listOpen = true,
  pages,
  recentIds,
  activeId,
  onOpenPage,
  dragging = false,
  dropKey = null,
}) => {
  const { t, i18n } = useTranslation();
  const [creating, setCreating] = useState(false);
  // Offene Umbenennung mit Nummer: ein spätes Ende schließt nur die eigene
  // Eingabe, nicht eine inzwischen neu geöffnete derselben Zeile (Codex 1337).
  const [renaming, setRenaming] = useState<{ id: string; nr: number } | null>(
    null,
  );
  const renameNr = useRef(0);
  const renamingId = renaming?.id ?? null;
  const setRenamingId = (id: string | null) =>
    setRenaming(id ? { id, nr: ++renameNr.current } : null);
  const [projectMenu, setProjectMenu] = useState<{
    x: number;
    y: number;
    project: SuiteProjekt;
  } | null>(null);
  // Menü der Zeilen „Alle Texte“ und „Ohne Projekt“ (nur „Neue Seite hier“).
  const [plainMenu, setPlainMenu] = useState<{
    x: number;
    y: number;
    key: string;
    name: string;
  } | null>(null);
  const open = folders.books.find((f) => bookFolderKey(f.bookId) === selection);
  const openBook = open ? books.find((b) => b.id === open.bookId) : undefined;
  const searching = query.trim() !== "";
  // Ohne Platz für die verschachtelte Liste gibt es kein Suchfeld: ein
  // stehender Suchtext würde sonst die Liste unsichtbar ersetzen.
  const narrow = list == null;
  useEffect(() => {
    if (narrow && query) onQuery("");
  }, [narrow, query, onQuery]);
  const toLibrary = () =>
    window.dispatchEvent(
      new CustomEvent("lv-navigate", { detail: { section: "library" } }),
    );

  const nested = (key: string) =>
    !searching && selection === key && listOpen && list ? list : null;

  const row = (
    key: string,
    kind: "all" | "project" | "none",
    name: string,
    extra?: Partial<React.ComponentProps<typeof ProjectRow>>,
  ) => (
    <React.Fragment key={key}>
      <ProjectRow
        id={key}
        folderKey={key}
        kind={kind}
        name={name}
        count={countOf(key)}
        selected={!searching && selection === key}
        open={listOpen && list != null}
        tall
        dropTarget={kind === "project"}
        dropActive={dragging && kind === "project" && dropKey === key}
        onActivate={() => {
          if (query) onQuery("");
          onSelect(key);
        }}
        {...extra}
      />
      {nested(key)}
    </React.Fragment>
  );

  // Umbruch-Layout (≤ 1100 px): die Seitenliste ist dort ein flaches Regal
  // über dem Text; statt der ganzen Leiste steht dann eine Auswahl.
  const options = [
    {
      value: FOLDER_ALL,
      label: `${t("tts.folders.allTexts")} (${countOf(FOLDER_ALL)})`,
    },
    ...(open
      ? [
          {
            value: bookFolderKey(open.bookId),
            label: `${open.title} (${open.pageIds.length})`,
          },
        ]
      : []),
    ...projekte.map((p) => ({
      value: projectFolderKey(p.id),
      label: `${p.title} (${countOf(projectFolderKey(p.id))})`,
    })),
    {
      value: FOLDER_NO_PROJECT,
      label: `${t("tts.folders.noProject")} (${countOf(FOLDER_NO_PROJECT)})`,
    },
  ];
  const compact = (
    <div
      className="reader-folders__compact items-center gap-2 pb-1 text-sm"
      data-testid="reader-folders-compact"
    >
      <span className="shrink-0 text-xs font-semibold text-text/60">
        {t("tts.folders.label")}
      </span>
      <Select
        value={selection}
        options={options}
        onChange={(value) => value && onSelect(value)}
        ariaLabel={t("tts.folders.label")}
        className="min-w-0 flex-1"
        menuPortal
        isClearable={false}
      />
      {/* Auch im Umbruch-Layout führt ein Weg zur Bibliothek (lva#784). */}
      <button
        type="button"
        onClick={toLibrary}
        aria-label={t("tts.folders.booksInLibrary")}
        title={t("tts.folders.booksInLibrary")}
        className="flex h-[44px] w-[44px] shrink-0 items-center justify-center rounded-md text-text/70 transition-colors hover:bg-mid-gray/15 hover:text-text focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-logo-primary"
        data-testid="reader-folders-compact-library"
      >
        <Library width={18} height={18} aria-hidden="true" />
      </button>
    </div>
  );

  const startRename = (id: string) => {
    setCreating(false);
    setRenamingId(id);
  };
  // Der erste Klick wählt die Zeile; klappt dabei die Liste darüber zu, trifft
  // der zweite Klick eines Doppelklicks etwas anderes. Er gilt trotzdem der
  // zuerst angeklickten Projektzeile.
  const clickedRow = useRef<string | null>(null);
  const projectAt = (target: EventTarget) =>
    projectIdOf(
      (target as Element).closest<HTMLElement>("[data-project-id]")?.dataset
        .projectId ?? "",
    );
  const moveOf = (id: string) =>
    movableProjects.includes(id)
      ? (direction: -1 | 1) => onMoveProject(id, direction)
      : undefined;
  const plain = (key: string, kind: "all" | "none", name: string) =>
    row(key, kind, name, {
      onContextMenu: (x, y) => setPlainMenu({ x, y, key, name }),
    });
  const newHere = (key: string) => ({
    label: t("tts.folders.newPageHere"),
    onSelect: () => onNewPageHere(key),
  });

  const pageById = new Map(pages.map((p) => [p.id, p]));
  const recent = recentIds
    .map((id) => pageById.get(id))
    .filter((p): p is PageInfo => !!p);

  return (
    <>
      {compact}
      <nav
        aria-label={t("tts.folders.label")}
        data-testid="reader-folders"
        className="reader-folders__full space-y-0.5 pb-2 mb-1"
        onClickCapture={(e) => {
          if (e.detail === 1) clickedRow.current = projectAt(e.target);
          else if (
            e.detail > 1 &&
            clickedRow.current &&
            projectAt(e.target) !== clickedRow.current
          )
            e.stopPropagation();
        }}
        onDoubleClickCapture={(e) => {
          const id = clickedRow.current;
          if (!id || projectAt(e.target) === id) return;
          e.stopPropagation();
          startRename(id);
        }}
      >
        <UmbenennungsKonflikte />
        {list != null && (
          <div className="relative mb-1">
            <Search
              width={16}
              height={16}
              aria-hidden="true"
              className="pointer-events-none absolute start-2 top-1/2 -translate-y-1/2 text-text/60"
            />
            <input
              type="search"
              value={query}
              onChange={(e) => onQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape" && query) {
                  e.preventDefault();
                  e.stopPropagation();
                  onQuery("");
                }
              }}
              placeholder={t("tts.folders.search")}
              aria-label={t("tts.folders.search")}
              data-testid="reader-folders-search"
              className="h-9 w-full rounded-lg border border-mid-gray/30 bg-background ps-8 pe-8 text-sm text-text placeholder:text-text/60 focus-visible:border-logo-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60 [&::-webkit-search-cancel-button]:hidden"
            />
            {query && (
              <button
                type="button"
                onClick={() => onQuery("")}
                aria-label={t("tts.folders.searchClear")}
                title={t("tts.folders.searchClear")}
                className="absolute end-1 top-1/2 flex h-7 w-7 -translate-y-1/2 items-center justify-center rounded-md text-text/60 hover:bg-mid-gray/15 hover:text-text"
              >
                <X width={14} height={14} aria-hidden="true" />
              </button>
            )}
          </div>
        )}

        {searching && list != null && (
          <section data-testid="reader-search-hits">
            <h3 className="px-2 pb-1 pt-2 text-xs font-semibold text-text/70">
              {t("tts.folders.hits")}
            </h3>
            {list}
          </section>
        )}

        {plain(FOLDER_ALL, "all", t("tts.folders.allTexts"))}
        <button
          type="button"
          onClick={toLibrary}
          className="flex w-full min-h-[44px] items-center gap-1.5 rounded-lg px-2 text-start text-sm text-text/80 transition-colors hover:bg-mid-gray/10 hover:text-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60"
          data-testid="reader-folders-library"
        >
          <span className="w-[14px] shrink-0" aria-hidden="true" />
          <Library
            width={16}
            height={16}
            aria-hidden="true"
            className="shrink-0 text-text/60"
          />
          <span className="min-w-0 flex-1 truncate">
            {t("tts.folders.booksInLibrary")}
          </span>
        </button>
        {open &&
          row(bookFolderKey(open.bookId), "project", open.title, {
            icon: openBook ? (
              <span className="block w-4 shrink-0" aria-hidden="true">
                <BookCover book={openBook} size="xs" />
              </span>
            ) : (
              <Library
                width={16}
                height={16}
                aria-hidden="true"
                className="shrink-0 text-text/60"
              />
            ),
          })}

        <h3 className="px-2 pb-1 pt-4 text-xs font-semibold text-text/70">
          {t("tts.folders.projects")}
        </h3>
        {projekte.map((p) =>
          row(projectFolderKey(p.id), "project", p.title, {
            color: projectColorOf(p.id),
            editing: renamingId === p.id,
            onRenameStart: () => startRename(p.id),
            onCommit: async (name) => {
              const nr = renaming?.nr;
              const failed = await onRenameProject(p.id, name);
              // Nur diese Eingabe schließen, nicht eine inzwischen andere.
              if (!failed) setRenaming((cur) => (cur?.nr === nr ? null : cur));
              return failed;
            },
            onCancel: () => setRenamingId(null),
            onMove: moveOf(p.id),
            onContextMenu: (x, y) => setProjectMenu({ x, y, project: p }),
          }),
        )}
        {creating && (
          <ProjectRow
            id="__new"
            kind="project"
            name=""
            count={null}
            selected={false}
            open={false}
            tall
            dropTarget={false}
            dropActive={false}
            editing
            onActivate={() => {}}
            onCommit={async (name) => {
              try {
                const p = auspacken(
                  await commands.projektAnlegen(name, NEW_PROJECT_CLASS, false),
                );
                setCreating(false);
                meldeProjekte("projekte");
                onSelect(projectFolderKey(p.id));
                return null;
              } catch (e) {
                return fehlerText(e, t);
              }
            }}
            onCancel={() => setCreating(false)}
          />
        )}
        {plain(FOLDER_NO_PROJECT, "none", t("tts.folders.noProject"))}
        <button
          type="button"
          data-testid="reader-project-add"
          onClick={() => {
            setRenamingId(null);
            setCreating(true);
          }}
          className="flex w-full min-h-[44px] items-center gap-1.5 rounded-lg px-2 text-start text-sm text-text/80 transition-colors hover:bg-mid-gray/10 hover:text-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60"
        >
          <span className="w-[14px] shrink-0" aria-hidden="true" />
          <Plus
            width={16}
            height={16}
            aria-hidden="true"
            className="shrink-0"
          />
          <span className="min-w-0 flex-1 truncate">
            {t("tts.folders.newProject")}
          </span>
        </button>

        {recent.length > 0 && (
          <section data-testid="reader-recent">
            <h3 className="px-2 pb-1 pt-4 text-xs font-semibold text-text/70">
              {t("tts.folders.recent")}
            </h3>
            {recent.map((p) => (
              <button
                key={p.id}
                type="button"
                data-testid="reader-recent-row"
                data-page-id={p.id}
                aria-current={p.id === activeId ? "true" : undefined}
                onClick={() => onOpenPage(p.id)}
                className={`block w-full rounded-lg px-2 py-1.5 text-start transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60 ${
                  p.id === activeId
                    ? "bg-logo-primary/15"
                    : "hover:bg-mid-gray/10"
                }`}
              >
                <span className="block truncate text-[13px] font-semibold text-text">
                  {p.title}
                </span>
                <span className="block text-xs text-text/70">
                  {relativeTime(p.modified_ms ?? 0, i18n.language)}
                </span>
              </button>
            ))}
          </section>
        )}
      </nav>
      {projectMenu && (
        <ContextMenu
          x={projectMenu.x}
          y={projectMenu.y}
          label={projectMenu.project.title}
          onClose={() => setProjectMenu(null)}
          items={[
            newHere(projectFolderKey(projectMenu.project.id)),
            {
              label: t("tts.folders.openRoom"),
              onSelect: () => oeffneProjekt(projectMenu.project.id),
            },
            ...projectEditItems(t, {
              index: movableProjects.indexOf(projectMenu.project.id),
              count: movableProjects.length,
              onRename: () => startRename(projectMenu.project.id),
              onMove: (dir) => onMoveProject(projectMenu.project.id, dir),
            }),
          ]}
        />
      )}
      {plainMenu && (
        <ContextMenu
          x={plainMenu.x}
          y={plainMenu.y}
          label={plainMenu.name}
          onClose={() => setPlainMenu(null)}
          items={[newHere(plainMenu.key)]}
        />
      )}
    </>
  );
};
